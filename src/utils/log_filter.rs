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
use url::Url;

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

/// What the log says for an address that is none.
const UNREADABLE: &str = "(an address that cannot be read)";

/// `address` as the log may show it: the scheme, the host and the port. The rest can hold a
/// password or a key.
pub(crate) fn origin(address: &str) -> String {
    let url = Url::parse(address.trim()).ok();
    let shown = url.as_ref().and_then(|url| {
        let host = url.host_str().filter(|host| !host.is_empty())?;
        let port = url.port().map(|port| format!(":{port}"));
        Some(format!(
            "{}://{host}{}",
            url.scheme(),
            port.unwrap_or_default()
        ))
    });
    shown.unwrap_or_else(|| UNREADABLE.to_owned())
}

/// The addresses of the forum's relay and its API, as this server was given them.
static FORUM: LazyLock<Vec<String>> = LazyLock::new(|| {
    ["FORUM_RELAY_URL", "FORUM_API_URL"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .map(|address| address.trim().to_owned())
        .filter(|address| !address.is_empty())
        .collect()
});

/// An address in a line, up to a space or a quote. A password may hold a `'`.
/// It may follow a letter: the code of a colour ends in one.
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:wss?|https?)://(?:[^\s\x00-\x1f"<>`/?#]*@)?[^\s\x00-\x1f"'<>`]+"#)
        .expect("a fixed expression")
});

/// `line` with [`origin`] in place of each address, if it has one of `forum` in it: libraries
/// repeat the whole address in their errors, and the forum can answer with a redirect that
/// repeats it too. In any line, an address with an `@` is cut so: it stands after a user name or
/// a password, and one in a path or a query cuts the address as well.
fn without_addresses<'a>(line: Cow<'a, str>, forum: &[String]) -> Cow<'a, str> {
    cut(line, forum, false)
}

/// `text` with [`origin`] in place of every address: for the words of a library, the forum or
/// its relay that go into a reason, which is stored and shown.
pub(crate) fn origins_only(text: &str) -> String {
    cut(Cow::Borrowed(text), &FORUM, true).into_owned()
}

/// What a reason says where [`own_words`] has nothing to give.
pub(crate) const WORDS_LEFT_OUT: &str = "the words repeat a configured address and are left out";

/// The addresses of the forum's relay and its API that this server was given.
pub(crate) fn forum_addresses() -> &'static [String] {
    &FORUM
}

/// What another party said, for a reason: each address in it by its origin. `None` when it
/// still repeats a part of one of `addresses`. Give it all that was said: a part that is cut
/// is not recognised.
pub(crate) fn own_words(addresses: &[impl AsRef<str>], said: &str) -> Option<String> {
    let words = origins_only(said);
    let read = |text: &str| {
        let bytes = urlencoding::decode_binary(text.as_bytes()).into_owned();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let plain = read(&words.replace("\\/", "/"));
    let repeated = addresses.iter().any(|address| {
        let Ok(address) = Url::parse(address.as_ref()) else {
            return false;
        };
        let values = address
            .query()
            .into_iter()
            .flat_map(|query| query.split('&'));
        let values = values.map(|pair| pair.split_once('=').map_or(pair, |(_, value)| value));
        let secrets = values
            .chain(address.password())
            .filter(|part| part.len() >= 4);
        let names = [address.username(), address.path().trim_matches('/')];
        let names = names.into_iter().filter(|part| part.len() >= 8);
        let mut parts = secrets.chain(names).map(read);
        parts.any(|part| words.contains(&part) || plain.contains(&part))
    });
    (!repeated).then_some(words)
}

/// `text` as the log would show it: an address of the forum, or one with a user name or a
/// password, is cut wherever it came from. Other addresses, such as the names of classes, stay
/// in a text that has none of the forum's.
pub(crate) fn without_forum(text: &str) -> String {
    without_addresses(Cow::Borrowed(text), &FORUM).into_owned()
}

/// See [`without_addresses`]; `every` cuts each address, whatever else is in the line.
fn cut<'a>(line: Cow<'a, str>, forum: &[String], every: bool) -> Cow<'a, str> {
    let place = |url: &Url| Some((url.host_str()?.to_owned(), url.port_or_known_default()));
    let mut line = line;
    // One that is an address up to its end is found below, whatever follows it in the line.
    let whole = |address: &str| {
        origin(address) != UNREADABLE
            && ADDRESS
                .find(address)
                .is_some_and(|found| found.as_str() == address)
    };
    for address in forum.iter().filter(|address| !whole(address)) {
        // One that is no address is in quotes where its refusal repeats it, and can be a word.
        // After one with a space in it a path can follow, so the host needs its end.
        let (given, shown) = match origin(address) {
            shown if shown == UNREADABLE => (format!("'{address}'"), shown),
            shown => (
                address.trim_end_matches('/').to_owned(),
                format!("{shown}/"),
            ),
        };
        if line.contains(&given) {
            line = Cow::Owned(line.replace(&given, &shown));
        }
    }
    if !line.contains("://") {
        return line;
    }
    let forum: Vec<_> = forum
        .iter()
        .filter_map(|address| place(&Url::parse(address).ok()?))
        .collect();
    // What ends a sentence is not the address's.
    let address = |found: &str| {
        found
            .trim_end_matches(['.', ',', ';', ':', '!', '?', ')'])
            .len()
    };
    let of_forum = ADDRESS.find_iter(&line).any(|found| {
        let url = Url::parse(&found.as_str()[..address(found.as_str())]).ok();
        url.and_then(|url| place(&url))
            .is_some_and(|at| forum.contains(&at))
    });
    let shown = ADDRESS.replace_all(&line, |found: &Captures<'_>| {
        let (address, rest) = found[0].split_at(address(&found[0]));
        if every || of_forum || address.contains('@') {
            format!("{}{rest}", origin(address))
        } else {
            found[0].to_owned()
        }
    });
    Cow::Owned(shown.into_owned())
}

/// Where the log goes, without the addresses of the forum ([`origin`] stands for them) and
/// with the names taken out of the case ids. A class can have the name of a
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
        self.0.write_all(
            without_addresses(unnamed(&String::from_utf8_lossy(line)), &FORUM).as_bytes(),
        )?;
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
    fn an_address_is_shown_as_scheme_host_and_port() {
        for (address, shown) in [
            (
                "wss://user:pass@relay.example:4443/path?key=k#f",
                "wss://relay.example:4443",
            ),
            (" https://user@api.example/ ", "https://api.example"),
            ("http://u:p@127.1:8787/?key=k", "http://127.0.0.1:8787"),
            ("ws://[::1]:7000/x", "ws://[::1]:7000"),
            ("user:pass@relay.example/path", UNREADABLE),
            ("relay.example:4443/key", UNREADABLE),
            ("https://user:pass@", UNREADABLE),
            ("", UNREADABLE),
        ] {
            assert_eq!(origin(address), shown);
        }
    }

    #[test]
    fn a_line_shows_no_more_of_the_forum_than_its_origin() {
        let forum = [
            "wss://user:pass@relay.example/secret?key=k".to_owned(),
            "http://127.1:8787/secret path".to_owned(),
            "made-up secret".to_owned(),
        ];
        let told = |line: &str| without_addresses(Cow::Borrowed(line), &forum).into_owned();
        for (line, shown) in [
            ("relay wss://user:pass@relay.example/secret?key=k: refused", "relay wss://relay.example: refused"),
            ("Connected to 'WSS://relay.example:443/secret'", "Connected to 'wss://relay.example'"),
            (
                "GET http://127.0.0.1:8787/secret%20path/api?x=1: error for url (http://127.0.0.1:8787/secret%20path/api?x=1): refused",
                "GET http://127.0.0.1:8787: error for url (http://127.0.0.1:8787): refused",
            ),
            ("at http://127.1:8787/secret path/api now", "at http://127.0.0.1:8787 now"),
            (
                "GET http://127.0.0.1:8787/a answered 302, a redirect to https://else.example/?key=k; not followed",
                "GET http://127.0.0.1:8787 answered 302, a redirect to https://else.example; not followed",
            ),
            ("FORUM_API_URL 'made-up secret' is refused", "FORUM_API_URL (an address that cannot be read) is refused"),
            ("\u{1b}[2mhttps://user:pa'ss@other.example/x\u{1b}[0m", "\u{1b}[2mhttps://other.example\u{1b}[0m"),
        ] {
            assert_eq!(told(line), shown);
            assert_eq!(told(shown), shown);
        }
        for line in [
            "see https://docs.example/page?x=1, or http://127.0.0.1:4000/api",
            "the relay is ready",
        ] {
            assert_eq!(told(line), line);
        }
    }

    #[test]
    fn what_follows_the_forums_address_does_not_hide_its_host() {
        for (scheme, rest) in [
            ("https", "api/x"),
            ("wss", "api/x"),
            ("https", "/api/x"),
            ("wss", ""),
        ] {
            for given in [
                "forum.example",
                "forum.example/",
                "user:pass@forum.example/",
                "forum.example/a",
                "forum.example/a/",
                "forum.example/a b",
                "user:pass@forum.example:4443/a b/",
            ] {
                let forum = [format!("{scheme}://{given}")];
                // As the server joins them: without the last `/` of the address.
                let base = forum[0].trim_end_matches('/');
                let base = if rest.starts_with("api") {
                    format!("{base}/")
                } else {
                    base.to_owned()
                };
                let line = format!(
                    "GET {base}{rest} answered 302, a redirect to https://else.example/?key=k; not followed"
                );
                let host = given.rsplit('@').next().unwrap().split('/').next().unwrap();
                assert_eq!(
                    without_addresses(Cow::Borrowed(&line), &forum),
                    format!(
                        "GET {scheme}://{host} answered 302, a redirect to https://else.example; not followed"
                    )
                );
            }
        }
    }

    /// Each part that can be told from other words, as given and with its escapes read.
    #[test]
    fn words_that_repeat_a_part_of_an_address_are_none() {
        let address = "wss://made-up-user:p%40ss@relay.example/a-long-path?key=w%C3%B6rd";
        for said in [
            "blocked: not at /a-long-path",
            "user made-up-user is unknown",
            "bad password p@ss",
            "bad password p%40ss",
            "bad key w\u{f6}rd",
            r"see https:\/\/made-up-user:x@else.example\/",
            "see /login?next=https%3A%2F%2Felse.example%2Fa-long-path",
        ] {
            assert_eq!(
                own_words(&["https://else.example", address], said),
                None,
                "{said}"
            );
            assert_eq!(
                own_words(&["https://else.example"], said).as_deref(),
                Some(said)
            );
        }
        assert_eq!(
            own_words(&[address], &format!("not at {address}")).as_deref(),
            Some("not at wss://relay.example")
        );
    }

    #[test]
    fn a_reason_keeps_the_words_and_the_origin_of_each_address() {
        assert_eq!(
            origins_only(
                "blocked: 'wss://user:pass@relay.example/x?key=k' is not wss://127.1:7/, see https://help.example/auth."
            ),
            "blocked: 'wss://relay.example' is not wss://127.0.0.1:7, see https://help.example."
        );
        assert_eq!(origins_only("timeout: 5 of 6"), "timeout: 5 of 6");
    }

    #[test]
    fn the_writer_of_the_log_cuts_addresses() {
        let log = Lines::default();
        let guard = lines(&log, true);
        tracing::info!("GET https://user:pass@api.example/x?key=k: refused");
        drop(guard);
        let text = log.text();
        assert!(text.contains("GET https://api.example: refused"), "{text}");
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
