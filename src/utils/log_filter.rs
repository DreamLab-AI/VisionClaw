//! What the log leaves out, whatever `RUST_LOG` says of everything.

use std::borrow::Cow;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::io::{self, Write};
use std::sync::LazyLock;

use regex::{Captures, Regex};
use tracing::level_filters::LevelFilter;
use tracing::{Level, Metadata};
use tracing_subscriber::filter::{filter_fn, FilterFn};
use tracing_subscriber::fmt::MakeWriter;

/// Crates that log every message they pass on in full, from debug down: the words of a task
/// for an agent, decisions and what the relay sends.
const REPEAT_MESSAGES: [&str; 2] = ["nostr_relay_pool", "tungstenite"];

/// Whether `target` is `of` or a module in it.
fn is_in(target: &str, of: &str) -> bool {
    target
        .strip_prefix(of)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

/// Keeps the debug and trace lines of [`REPEAT_MESSAGES`] out of the log, except of those that
/// `rust_log` names. A level for everything, such as `RUST_LOG=trace`, names none. It only
/// takes lines away, so it goes beside the filter that `RUST_LOG` makes.
pub fn without_messages(rust_log: &str) -> FilterFn<impl Fn(&Metadata<'_>) -> bool> {
    let named = |of: &str| {
        rust_log.split(',').any(|directive| {
            let target = directive.split(['=', '[']).next().unwrap_or_default();
            is_in(target.trim(), of)
        })
    };
    let quiet: Vec<&str> = REPEAT_MESSAGES
        .into_iter()
        .filter(|of| !named(of))
        .collect();
    filter_fn(move |line| {
        *line.level() <= Level::INFO || !quiet.iter().any(|of| is_in(line.target(), of))
    })
    .with_max_level_hint(LevelFilter::TRACE)
}

/// The id of an elevation case: a prefix and the name of its class, or the title of its decision.
/// The name goes on up to a
/// character that ends an id in a log line. To list letters instead would miss those that Rust
/// knows and this expression does not. `\u{345}` is how `{:?}` writes some letters.
static CASE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(vc-(?:dec)?elev-)((?:\\u\{[0-9a-f]+\}|[^\s\x00-\x1f"'`\\/:,;()\[\]{}<>|?&=#])+)"#,
    )
    .expect("a fixed expression")
});

/// Made anew at every start, so that a log cannot be searched for a name by itself. Somebody who
/// reads the log and may also send requests can still ask for a name and compare the references.
static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);

/// `line` with a reference in place of the class in each case id. A case has one reference until
/// the server stops, so its lines can still be told from those of others.
pub(crate) fn unnamed(line: &str) -> Cow<'_, str> {
    CASE_ID.replace_all(line, |id: &Captures<'_>| {
        format!("{}#{:016x}", &id[1], KEY.hash_one(&id[2]))
    })
}

/// Where the log goes, with the names taken out of the case ids. A class can have the name of a
/// page that not everybody may see, and most lines are written before anybody can judge that.
pub fn without_case_names<M>(to: M) -> Unnamed<M> {
    Unnamed(to)
}

/// See [`without_case_names`]. It expects whole lines, as `tracing_subscriber::fmt` writes them.
pub struct Unnamed<W>(W);

impl<'a, M: MakeWriter<'a>> MakeWriter<'a> for Unnamed<M> {
    type Writer = Unnamed<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        Unnamed(self.0.make_writer())
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        Unnamed(self.0.make_writer_for(meta))
    }
}

impl<W: Write> Write for Unnamed<W> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        self.0
            .write_all(unnamed(&String::from_utf8_lossy(line)).as_bytes())?;
        Ok(line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tracing::subscriber::DefaultGuard;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::{fmt, EnvFilter};

    /// A log to read.
    #[derive(Clone, Default)]
    pub(crate) struct Lines(Arc<Mutex<Vec<u8>>>);

    impl Lines {
        pub(crate) fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    impl Write for Lines {
        fn write(&mut self, part: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(part)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// This thread logs to `to`, this server's lines of every level, until the guard is dropped.
    pub(crate) fn lines(to: &Lines, filtered: bool) -> DefaultGuard {
        let to = to.clone();
        let layer = fmt::layer().with_ansi(false);
        let log =
            tracing_subscriber::registry().with(EnvFilter::new("off,visionclaw_server=trace"));
        if filtered {
            let to = without_case_names(move || to.clone());
            log.with(layer.with_writer(to)).set_default()
        } else {
            log.with(layer.with_writer(move || to.clone()))
                .set_default()
        }
    }

    #[test]
    fn a_case_id_in_the_log_does_not_name_its_class() {
        for (line, name) in [
            ("case vc-elev-tide-table FAILED: no", "tide"),
            ("case vc-elev-tide-table--2: no", "tide"),
            ("case vc-elev-caf\u{e9}-m\u{fc}ller waits", "ller"),
            ("GET /api/broker/cases/vc-elev-caf%C3%A9/retry 200", "caf"),
            ("(\"vc-elev-3d-and-4d\", 'vc-elev-tide')", "tide"),
            // Letters newer than the tables of `regex`, and one that `{:?}` escapes.
            ("case vc-elev-a\u{88f}tide waits", "tide"),
            ("case vc-elev-a\u{c5c}tide waits", "tide"),
            (r#"id: "vc-elev-a\u{345}tide", next"#, "tide"),
        ] {
            let told = unnamed(line);
            assert!(!told.contains(name) && !told.contains("3d-and"), "{told}");
            assert!(told.contains("vc-elev-#"), "{told}");
        }
        assert!(unnamed("case vc-decelev-tide: a").starts_with("case vc-decelev-#"));
        assert!(!unnamed("case vc-decelev-tide: a").contains("tide"));
        assert!(unnamed("GET /cases/vc-elev-tide/retry 200").ends_with("/retry 200"));
        // Every letter that `slugify` keeps, as it is and as `{:?}` writes it.
        for c in (char::MIN..=char::MAX).filter(|c| c.is_alphanumeric()) {
            let id = format!("vc-elev-a{c}tide");
            for line in [format!("{id} x"), format!("{id:?} x")] {
                assert!(!unnamed(&line).contains("tide"), "{line}");
            }
        }
        let once = unnamed("case vc-elev-tide: a").into_owned();
        assert_eq!(unnamed(&once), once);
        for line in ["cases of vc-elev- unreadable", "vc-elevation", "tide"] {
            assert_eq!(unnamed(line), line);
        }
    }

    #[test]
    fn a_case_has_one_reference_and_no_other_case_has_it() {
        assert_eq!(unnamed("vc-elev-tide: a"), unnamed("vc-elev-tide: a"));
        assert_ne!(unnamed("vc-elev-tide"), unnamed("vc-elev-moon"));
        assert_ne!(unnamed("vc-elev-tide"), unnamed("vc-elev-tide--2"));
    }

    /// What stands between the bracket that `code` begins after and the one that closes it.
    fn in_brackets(code: &str) -> &str {
        let (mut depth, mut quoted) = (1, false);
        let mut chars = code.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => quoted = !quoted,
                // A bracket or a quote as a character, such as '('.
                '\'' if !quoted && code[at..].chars().nth(2) == Some('\'') => {
                    chars.next();
                    chars.next();
                }
                '(' if !quoted => depth += 1,
                ')' if !quoted => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return &code[..at];
            }
        }
        code
    }

    /// Reading the log calls missed one twice.
    #[test]
    fn no_log_call_has_the_words_of_a_decision() {
        let call = Regex::new(r"\b(?:info|warn|error|debug|trace|event)!\s*\(").unwrap();
        // The value, and not the word in a message about the ontology's reasoner.
        let text = Regex::new(r#"(?s)"(?:\\.|[^"\\])*""#).unwrap();
        let value = Regex::new(r"\breasoning\b").unwrap();
        let in_text = Regex::new(r"\{reasoning\b").unwrap();
        let has = |code: &str| {
            call.find_iter(code)
                .map(|c| in_brackets(&code[c.end()..]))
                .filter(|c| in_text.is_match(c) || value.is_match(&text.replace_all(c, "")))
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        for bad in [
            "info!(\n \"{} {}\",\n f(v.id),\n v.reasoning\n);",
            "warn!(\"{reasoning}\");",
            "log::error!(\"a ) \\\" {}\", x.trim_matches(')'), reasoning)",
        ] {
            assert_eq!(has(bad).len(), 1, "{bad}");
        }
        for good in [
            "info!(\"{}\", f(v.id)); let a = v.reasoning;",
            "info!(\"the reasoning took {}\", s.ontology_reasoning);",
        ] {
            assert!(has(good).is_empty(), "{good}");
        }

        let mut dirs = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        let (mut files, mut found) = (0, Vec::new());
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with(file!()) {
                    files += 1;
                    let code = std::fs::read_to_string(&path).unwrap();
                    found.extend(has(&code).into_iter().map(|c| (path.clone(), c)));
                }
            }
        }
        assert!(files > 100, "only {files} files were read");
        assert!(found.is_empty(), "{found:#?}");
    }

    /// The tests here make their own log, so this looks at the one the server makes.
    #[test]
    fn the_server_logs_through_the_filter() {
        let main = include_str!("../main.rs");
        assert_eq!(main.matches("fmt::layer()").count(), 1);
        let main: String = main.split_whitespace().collect();
        assert!(main.contains("log_filter::without_case_names(std::io::stdout"));
    }
}
