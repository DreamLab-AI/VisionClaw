//! Reading `.env` at the start of a program.

use std::cell::Cell;
use std::io::Read;

/// Set what `.env` in the working directory, or the nearest one above it, sets and the environment
/// does not. No such file is fine. Reading ends at a line that cannot be understood, and what is
/// set below it stays unset: the text says so, by the line's number only, as it may hold a secret.
#[must_use]
pub fn load() -> Option<String> {
    let dir = std::env::current_dir().ok()?;
    let nearest = dir
        .ancestors()
        .map(|d| d.join(".env"))
        .find(|f| f.is_file());
    let text = match std::fs::read(nearest?) {
        Ok(text) => text,
        Err(error) => return Some(format!(".env cannot be read: {error}")),
    };
    let number = apply(&text, |name, value| {
        // `dotenvy` would also replace a variable that is there but not UTF-8.
        if std::env::var_os(name).is_none() {
            std::env::set_var(name, value);
        }
    })
    .err()?;
    Some(format!(
        ".env: line {number} cannot be understood, so it and everything below it is ignored"
    ))
}

/// Hand each variable of `text` to `set`, up to the first line that cannot be understood, whose
/// number is the error. A value with a NUL byte is one: `set_var` panics on it and prints it.
fn apply(text: &[u8], mut set: impl FnMut(&str, &str)) -> Result<(), usize> {
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let lines_read = Cell::new(0);
    let mut entries = dotenvy::from_read_iter(LineByLine {
        rest: text,
        lines_read: &lines_read,
    });
    loop {
        let before = lines_read.get();
        match entries.next() {
            None => return Ok(()),
            Some(Ok((name, value))) if !value.contains('\0') => set(&name, &value),
            Some(_) => {
                // An entry begins after what is empty or a comment, and may go on over more lines.
                let skipped = text
                    .split(|byte| *byte == b'\n')
                    .skip(before)
                    .take_while(|line| {
                        let line = line.trim_ascii();
                        line.is_empty() || line.starts_with(b"#")
                    });
                return Err(before + skipped.count() + 1);
            }
        }
    }
}

/// Gives a reader no more than one line at a time, so that `lines_read` says how far it has got.
struct LineByLine<'a> {
    rest: &'a [u8],
    lines_read: &'a Cell<usize>,
}

impl Read for LineByLine<'_> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let line = self.rest.iter().position(|byte| *byte == b'\n');
        let (now, later) = self
            .rest
            .split_at(line.map_or(self.rest.len(), |at| at + 1).min(into.len()));
        into[..now.len()].copy_from_slice(now);
        self.rest = later;
        if now.ends_with(b"\n") {
            self.lines_read.set(self.lines_read.get() + 1);
        }
        Ok(now.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &[u8]) -> (Vec<String>, Result<(), usize>) {
        let mut set = Vec::new();
        let end = apply(text, |name, value| set.push(format!("{name}={value}")));
        (set, end)
    }

    #[test]
    fn a_good_file_is_read_whole() {
        let long = "x".repeat(20_000);
        let text =
            format!("\u{feff}A=1\r\n\n# B=2\nexport C='two\nlines' # said\nD={long}\nE=${{A}}5");
        let (set, end) = read(text.as_bytes());
        let d = format!("D={long}");
        assert_eq!(set, ["A=1", "C=two\nlines", &d, "E=15"]);
        assert_eq!(end, Ok(()));
    }

    #[test]
    fn the_line_that_cannot_be_understood_is_told_by_its_number() {
        for (text, number) in [
            (&b"A=1\n\n # note\n  B C=secret\nD=2\n"[..], 4),
            // The same text, once within a value and once by itself.
            (b"A='\nB C\n'\nB C\n", 4),
            // An open quotation mark takes the rest of the file.
            (b"A=1\nD=\"open\nE=2\n", 2),
            (b"A=1\nB=two\0words\nC=3\n", 2),
            (b"A=1\nB=\xff\nC=3\n", 2),
            (b"A=1\nB C", 2),
        ] {
            let shown = String::from_utf8_lossy(text);
            let (set, end) = read(text);
            assert_eq!(end, Err(number), "{shown:?}");
            assert_eq!(set.len(), 1, "{shown:?}: what stands above it is set");
        }
    }
}
