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

/// The id of an elevation case: a prefix and the name of its class. The name goes on up to a
/// character that ends an id in a log line. To list letters instead would miss those that Rust
/// knows and this expression does not. `\u{345}` is how `{:?}` writes some letters.
static CASE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"vc-elev-((?:\\u\{[0-9a-f]+\}|[^\s\x00-\x1f"'`\\/:,;()\[\]{}<>|?&=#])+)"#)
        .expect("a fixed expression")
});

/// Made anew at every start, so that a log cannot be searched for a name by itself. Somebody who
/// reads the log and may also send requests can still ask for a name and compare the references.
static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);

/// `line` with a reference in place of the class in each case id. A case has one reference until
/// the server stops, so its lines can still be told from those of others.
pub(crate) fn unnamed(line: &str) -> Cow<'_, str> {
    CASE_ID.replace_all(line, |id: &Captures<'_>| {
        format!("vc-elev-#{:016x}", KEY.hash_one(&id[1]))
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
        for line in ["cases of vc-elev- unreadable", "case vc-decelev-12", "tide"] {
            assert_eq!(unnamed(line), line);
        }
    }

    #[test]
    fn a_case_has_one_reference_and_no_other_case_has_it() {
        assert_eq!(unnamed("vc-elev-tide: a"), unnamed("vc-elev-tide: a"));
        assert_ne!(unnamed("vc-elev-tide"), unnamed("vc-elev-moon"));
        assert_ne!(unnamed("vc-elev-tide"), unnamed("vc-elev-tide--2"));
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
