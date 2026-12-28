//! Reading a unit: wikilinks as labels, and text without URLs.

use std::ops::Range;
use std::sync::OnceLock;

use regex::Regex;
use vault_core::Wikilink;

use super::UnitKind;
use crate::corpus::{PageIx, Resolver};

/// The wikilinks of one line, found as the loader finds them.
pub(super) fn wikilinks(line: &str) -> Vec<(Range<usize>, Wikilink)> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = line[at..].find("[[").map(|i| at + i) {
        let Some(close) = line[open + 2..].find("]]").map(|i| open + 2 + i + 2) else {
            break;
        };
        if let Some(link) = Wikilink::parse(&line[open..close]) {
            found.push((open..close, link));
        }
        at = close;
    }
    found
}

/// A wikilink in a [`Reading`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkAt {
    /// Where its label stands in [`Reading::text`].
    pub range: Range<usize>,
    /// The public page it resolves to.
    pub page: Option<PageIx>,
}

/// A unit as section 3 reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The text as written, but each wikilink as its label, or its target if it
    /// has none.
    pub text: String,
    /// The wikilinks, in order. Fenced code has none: the loader reads none there.
    pub links: Vec<LinkAt>,
}

/// Read one unit (section 3, *Name match*).
#[must_use]
pub fn read_unit(raw: &str, kind: UnitKind, resolver: &Resolver) -> Reading {
    let mut reading = Reading {
        text: String::with_capacity(raw.len()),
        links: Vec::new(),
    };
    let mut done = 0;
    if kind != UnitKind::Code {
        for (range, link) in wikilinks(raw) {
            reading.text.push_str(&raw[done..range.start]);
            let start = reading.text.len();
            let label = link.alias.as_deref().filter(|label| !label.is_empty());
            reading.text.push_str(label.unwrap_or(&link.target));
            reading.links.push(LinkAt {
                range: start..reading.text.len(),
                page: resolver.resolve(&link.target, label).page(),
            });
            done = range.end;
        }
    }
    reading.text.push_str(&raw[done..]);
    reading
}

/// `text` with every URL replaced by a space (section 6). A URL is
/// `scheme://` or `www.` and what follows, up to white space, one of `<>"|]`,
/// or a closing bracket that the URL did not open.
#[must_use]
pub fn without_urls(text: &str) -> String {
    static URL: OnceLock<Regex> = OnceLock::new();
    let url = URL.get_or_init(|| {
        Regex::new(r#"(?i)\b(?:[a-z][a-z0-9+.\-]*://|www\.)[^\s<>"|\]]+"#)
            .expect("fixed pattern compiles")
    });
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for found in url.find_iter(text) {
        let mut open = 0_usize;
        let end = found
            .as_str()
            .char_indices()
            .find(|&(_, c)| match c {
                '(' => {
                    open += 1;
                    false
                }
                ')' if open == 0 => true,
                ')' => {
                    open -= 1;
                    false
                }
                _ => false,
            })
            .map_or(found.end(), |(i, _)| found.start() + i);
        out.push_str(&text[done..found.start()]);
        out.push(' ');
        done = end;
    }
    out.push_str(&text[done..]);
    out
}
