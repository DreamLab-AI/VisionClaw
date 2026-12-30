//! What a model is shown of a page (`PROTOCOL-MODEL-SCREEN.md` section 5): its title,
//! its domain, and its body as the recovery test edits it, up to [`MOST_WORDS`] words.
//!
//! One function writes the text for every arm. It takes out what hiding removes for
//! the other page, lists of links, and lines that are markup; it leaves no mark where
//! something was.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::corpus::{Corpus, PageIx};
use crate::names::fold_tokens;
use crate::residue;
use crate::text::{read_unit, Texts, UnitKind};

/// Most words shown of a page.
pub const MOST_WORDS: usize = 600;
/// Fewest words a page must have left to be judged by.
pub const LEAST_WORDS: usize = 40;
/// A unit with a wikilink and at most this many words outside its wikilinks is a
/// list of links.
const WORDS_BESIDE_LINKS: usize = 3;
/// Headings, folded, whose whole section lists other pages.
const LISTS_OF_PAGES: [&str; 12] = [
    "backlink",
    "connection",
    "link",
    "reference",
    "related",
    "related concept",
    "related note",
    "related page",
    "related term",
    "related topic",
    "relationship",
    "see also",
];

/// A property such as `public:: true`, or a comment.
static MARKUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[-*+]\s+)?(?:[\w-]+::(?:\s|$)|<!--)").expect("a pattern"));

/// One page as shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    /// Its title.
    pub title: String,
    /// Its domain.
    pub domain: String,
    /// The text.
    pub text: String,
    /// Words that hiding took from it. Not shown.
    pub cut: usize,
}

impl Side {
    /// Words shown.
    #[must_use]
    pub fn words(&self) -> usize {
        self.text.split_whitespace().count()
    }
}

/// Words of `text` with the byte ranges of its links blanked.
fn words_beside(text: &str, links: &[std::ops::Range<usize>]) -> usize {
    let mut rest = text.to_owned();
    for link in links.iter().rev() {
        rest.replace_range(link.clone(), " ");
    }
    fold_tokens(&rest).len()
}

/// A page as shown when the units `removed`, sorted, are hidden.
#[must_use]
pub fn side(corpus: &Corpus, texts: &Texts, page: PageIx, removed: &[usize]) -> Side {
    let record = &corpus.pages[page];
    let mut lines: Vec<(usize, Vec<String>)> = Vec::new();
    let (mut cut, mut words) = (0, 0);
    // The level of a heading whose section is being left out.
    let mut leaving: Option<usize> = None;
    for (at, unit) in texts.page(page).units().iter().enumerate() {
        let raw = &record.body[unit.range.clone()];
        let reading = read_unit(raw, unit.kind, &corpus.resolver);
        let level = raw.bytes().take_while(|&b| b == b'#').count();
        if unit.kind == UnitKind::Heading && level > 0 {
            if leaving.is_some_and(|of| level <= of) {
                leaving = None;
            }
            let title = fold_tokens(&reading.text).join(" ");
            if leaving.is_none() && LISTS_OF_PAGES.contains(&title.as_str()) {
                leaving = Some(level);
            }
        }
        if removed.binary_search(&at).is_ok() {
            cut += reading.text.split_whitespace().count();
            continue;
        }
        let links: Vec<_> = reading.links.iter().map(|l| l.range.clone()).collect();
        let only_links =
            !links.is_empty() && words_beside(&reading.text, &links) <= WORDS_BESIDE_LINKS;
        if leaving.is_some() || only_links || MARKUP.is_match(raw) {
            continue;
        }
        for line in reading.text.lines() {
            let room = MOST_WORDS - words;
            let found: Vec<String> = line
                .split_whitespace()
                .take(room)
                .map(str::to_owned)
                .collect();
            words += found.len();
            match lines.last_mut() {
                // Sentences of one line stay on it; a fenced block keeps its lines.
                Some((of, last)) if *of == unit.line && unit.kind != UnitKind::Code => {
                    last.extend(found);
                }
                _ if found.is_empty() => {}
                _ => lines.push((unit.line, found)),
            }
        }
    }
    let lines: Vec<String> = lines
        .into_iter()
        .map(|(_, words)| words.join(" "))
        .collect();
    Side {
        title: record.title.clone(),
        domain: record.domain.clone().unwrap_or_default(),
        text: lines.join("\n"),
        cut,
    }
}

/// Whether the text of `side` still names the page `other`. The text is read as one
/// piece without the marks of its lines, so that a name split over two lines counts.
#[must_use]
pub fn names(side: &Side, other: PageIx, corpus: &Corpus, texts: &Texts) -> bool {
    let whole: Vec<&str> = side
        .text
        .lines()
        .map(|line| line.trim_start_matches(['-', '*', '+', '#', '|', '>', ' ']))
        .collect();
    let whole = whole.join(" ");
    let range = 0..whole.len();
    !residue::search(&whole, [range], other, texts.names(), &corpus.resolver).is_clean()
}

/// Whether the text holds markup that should have been taken out.
#[must_use]
pub fn has_markup(side: &Side) -> bool {
    side.text.contains("[[")
        || side.text.contains("]]")
        || side.text.contains("urn:")
        || side.text.lines().any(|line| MARKUP.is_match(line))
}
