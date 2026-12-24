//! Reading `.env` at the start of a program.

use dotenvy::Error;

/// Set what `.env` in the working directory, or the nearest one above it, sets and the environment
/// does not. No such file is fine. Reading ends at a line that cannot be understood, and what is
/// set below it stays unset: the text says so, by the line's number only, as it may hold a secret.
#[must_use]
pub fn load() -> Option<String> {
    let error = dotenvy::dotenv().err().filter(|e| !e.not_found())?;
    let Error::LineParse(unread, _) = error else {
        // Neither of the other two repeats what the file says.
        return Some(format!(".env cannot be read: {error}"));
    };
    let text = std::env::current_dir().ok().and_then(|dir| {
        let nearest = dir
            .ancestors()
            .map(|d| d.join(".env"))
            .find(|f| f.is_file());
        std::fs::read_to_string(nearest?).ok()
    });
    let number = text.and_then(|text| line_number(&text, &unread));
    let place = number.map_or("a line".to_string(), |n| format!("line {n}"));
    Some(format!(
        ".env: {place} cannot be understood, so it and everything below it is ignored"
    ))
}

/// The number of the line in `text` where `unread` begins. An open quotation mark makes that the
/// rest of the file.
fn line_number(text: &str, unread: &str) -> Option<usize> {
    let first = unread.trim().lines().next()?.trim();
    let at = text.lines().position(|line| line.trim() == first)?;
    Some(at + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_found_also_when_it_opens_a_quotation() {
        let text = "A=1\n\n  B C=secret\nD=\"open\nE=2\n";
        assert_eq!(line_number(text, "B C=secret"), Some(3));
        assert_eq!(line_number(text, "D=\"open\nE=2\n"), Some(4));
        assert_eq!(line_number(text, "not there"), None);
        assert_eq!(line_number(text, ""), None);
    }
}
