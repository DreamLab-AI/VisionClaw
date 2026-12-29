//! Search for names left after hiding (`PROTOCOL.md` section 7.3).
//!
//! A second implementation. From the remover it takes only the table of names
//! and the corpus's link resolver: the folds, the reading of wikilinks, the
//! token runs and the joining of neighbouring units are written again here, so
//! that one mistake is not made twice.
//!
//! The units left are joined where they stood side by side in one paragraph of the
//! unedited body, with a space between, and searched as one text. Units that a
//! removed one parted are not joined: no reader saw their words together.
//! `tests/hidden` compares the two folds on made-up text.

use std::collections::BTreeMap;
use std::ops::Range;

use aho_corasick::AhoCorasick;
use rayon::prelude::*;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::corpus::{PageIx, Resolver};
use crate::matching::Item;
use crate::text::{NameTable, PageNames};
use crate::view::{KeptUnit, Level, Views};

/// How a name was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HitKind {
    /// (i) A name matched without case.
    Folded,
    /// (ii) A name matched with case, an optional final `s` included.
    Cased,
    /// (iii) A wikilink that resolves to the other page, whatever its label.
    Wikilink,
}

/// What a search finds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Residue {
    /// Hits by kind. Any hit fails the check.
    pub hits: BTreeMap<HitKind, usize>,
    /// Other-case forms of case-matched names: counted, no failure.
    pub other_case: usize,
}

impl Residue {
    /// Whether nothing was hit.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.hits.is_empty()
    }

    fn add(&mut self, kind: HitKind, count: usize) {
        if count > 0 {
            *self.hits.entry(kind).or_insert(0) += count;
        }
    }

    fn merge(mut self, other: Self) -> Self {
        for (kind, count) in other.hits {
            self.add(kind, count);
        }
        self.other_case += other.other_case;
        self
    }
}

/// The UK and US spellings of section 3, in the order they are applied.
fn respell(token: String) -> String {
    let mut token = token;
    for (stem, american, endings) in [
        (
            "is",
            "iz",
            &["ed", "ing", "ation", "ations", "e", "es", "er", "ers"][..],
        ),
        ("ys", "yz", &["ed", "ing", "e", "es", "er", "ers"][..]),
    ] {
        let cut = endings
            .iter()
            .find_map(|end| Some((token.strip_suffix(end)?.strip_suffix(stem)?.len(), *end)));
        if let Some((kept, ending)) = cut {
            token.truncate(kept);
            token.push_str(american);
            token.push_str(ending);
        }
    }
    for (british, american) in [
        ("our", "or"),
        ("centre", "center"),
        ("metre", "meter"),
        ("programme", "program"),
        ("catalogue", "catalog"),
        ("modelling", "modeling"),
        ("labelling", "labeling"),
        ("defence", "defense"),
        ("licence", "license"),
        ("analogue", "analog"),
        ("grey", "gray"),
        ("behaviour", "behavior"),
    ] {
        token = token.replace(british, american);
    }
    token
}

/// The plural fold of section 3.
fn depluralise(mut token: String) -> String {
    let ends = |list: &[&str]| list.iter().any(|end| token.ends_with(end));
    let kept = token.len() < 4 || ends(&["ss", "us", "is", "ics", "ws"]);
    if kept || !token.ends_with('s') {
        return token;
    }
    if token.ends_with("ies") {
        token.truncate(token.len() - 3);
        token.push('y');
    } else if ends(&["ches", "shes", "xes", "sses", "zes"]) {
        token.truncate(token.len() - 2);
    } else {
        token.pop();
    }
    token
}

/// Cut a text into runs of characters that pass `keep`.
fn tokens(text: impl Iterator<Item = char>, keep: impl Fn(char) -> bool) -> Vec<String> {
    let mut out = vec![String::new()];
    for c in text {
        if keep(c) {
            out.last_mut().expect("never empty").push(c);
        } else if !out[out.len() - 1].is_empty() {
            out.push(String::new());
        }
    }
    out.retain(|token| !token.is_empty());
    out
}

/// The folded tokens of a text, as section 3 defines them.
///
/// Public so that a test can hold it against [`crate::names::fold_tokens`],
/// which the remover uses.
#[must_use]
pub fn fold_again(text: &str) -> Vec<String> {
    let plain = text
        .nfkd()
        .filter(|&c| !is_combining_mark(c))
        .flat_map(char::to_lowercase);
    tokens(plain, |c| c.is_ascii_lowercase() || c.is_ascii_digit())
        .into_iter()
        .map(|token| depluralise(respell(token)))
        .collect()
}

/// Names to look for in joined tokens.
struct Search {
    automaton: AhoCorasick,
}

impl Search {
    fn new(names: impl IntoIterator<Item = String>) -> Self {
        // Standard match semantics, which overlapping searches need.
        let automaton = AhoCorasick::new(names).expect("the names of one page fit an automaton");
        Self { automaton }
    }

    /// Distinct places where a name starts and ends on token boundaries.
    fn count(&self, tokens: &[String]) -> usize {
        let mut joined = String::new();
        let mut boundary = vec![true];
        for token in tokens {
            joined.push_str(token);
            boundary.resize(joined.len(), false);
            boundary.push(true);
        }
        let mut places: Vec<(usize, usize)> = self
            .automaton
            .find_overlapping_iter(&joined)
            .map(|m| (m.start(), m.end()))
            .filter(|&(start, end)| boundary[start] && boundary[end])
            .collect();
        places.sort_unstable();
        places.dedup();
        places.len()
    }
}

/// Searches texts for the names of one page.
struct Searcher {
    page: PageIx,
    folded: Search,
    cased: Search,
    any_case: Search,
}

/// Whether a line lets a name run on into the line before or after it: any line
/// but a heading, a bullet, a table row and a fence.
fn is_plain(line: &str) -> bool {
    let line = line.trim();
    let mut chars = line.chars();
    let mark = chars.next().unwrap_or(' ');
    let after = chars.as_str().trim_start_matches('#');
    let blank_next = |rest: &str| rest.chars().next().is_none_or(char::is_whitespace);
    let heading = mark == '#' && line.len() - after.len() <= 6 && blank_next(after);
    let bullet = matches!(mark, '-' | '*' | '+') && blank_next(chars.as_str());
    let fence = line.starts_with("```") || line.starts_with("~~~");
    !(heading || bullet || fence || mark == '|')
}

/// Whether the text between two pieces of `body` lets a name run through it:
/// white space within one line, or one line break between two plain lines.
fn runs_on(body: &str, between: Range<usize>) -> bool {
    let gap = &body[between.clone()];
    let mut breaks = gap.match_indices('\n').map(|(at, _)| between.start + at);
    let (first, second) = (breaks.next(), breaks.next());
    if !gap.trim().is_empty() || second.is_some() {
        return false;
    }
    first.is_none_or(|at| {
        let before = body[..at].rsplit('\n').next().unwrap_or_default();
        let after = body[at + 1..].split('\n').next().unwrap_or_default();
        is_plain(before) && is_plain(after)
    })
}

/// Read a unit as section 3 says: add its text to `text`, and give the pages its
/// wikilinks resolve to.
fn read_again(raw: &str, resolver: &Resolver, text: &mut String) -> Vec<PageIx> {
    if raw.starts_with("```") || raw.starts_with("~~~") {
        text.push_str(raw);
        return Vec::new();
    }
    let mut pages = Vec::new();
    let mut rest = raw;
    while let Some((before, link, after)) = rest.split_once("[[").and_then(|(before, tail)| {
        tail.split_once("]]")
            .map(|(link, after)| (before, link, after))
    }) {
        text.push_str(before);
        let (target, label) = match link.split_once('|') {
            Some((target, label)) => (target.trim(), Some(label.trim())),
            None => (link.trim(), None),
        };
        if target.is_empty() {
            // The loader does not read this as a link: it stands as written.
            text.push_str("[[");
            text.push_str(link);
            text.push_str("]]");
        } else {
            text.push_str(label.filter(|l| !l.is_empty()).unwrap_or(target));
            pages.extend(resolver.resolve(target, label).page());
        }
        rest = after;
    }
    text.push_str(rest);
    pages
}

impl Searcher {
    fn new(page: PageIx, names: &PageNames) -> Self {
        let with_s = |names: &mut dyn Iterator<Item = String>| -> Vec<String> {
            names.flat_map(|name| [format!("{name}s"), name]).collect()
        };
        Self {
            page,
            folded: Search::new(names.folded.iter().cloned()),
            cased: Search::new(with_s(&mut names.cased.iter().cloned())),
            any_case: Search::new(with_s(&mut names.cased.iter().map(|n| n.to_lowercase()))),
        }
    }

    /// Search one text, read and joined, with the pages its wikilinks lead to.
    fn text(&self, text: &str, pages: &[PageIx]) -> Residue {
        let written = tokens(text.chars(), char::is_alphanumeric);
        let lower: Vec<String> = written.iter().map(|t| t.to_lowercase()).collect();
        let cased = self.cased.count(&written);
        let mut residue = Residue {
            other_case: self.any_case.count(&lower).saturating_sub(cased),
            ..Residue::default()
        };
        residue.add(HitKind::Folded, self.folded.count(&fold_again(text)));
        residue.add(HitKind::Cased, cased);
        let links = pages.iter().filter(|&&p| p == self.page).count();
        residue.add(HitKind::Wikilink, links);
        residue
    }
}

/// Search what is left of a body for the names of `page` and for wikilinks to it.
/// `kept` are the units left, as bytes of `body`, in order. A fenced block is one
/// unit and starts with its fence.
#[must_use]
pub fn search(
    body: &str,
    kept: impl IntoIterator<Item = Range<usize>>,
    page: PageIx,
    names: &NameTable,
    resolver: &Resolver,
) -> Residue {
    let searcher = Searcher::new(page, names.page(page));
    let mut found = Residue::default();
    let (mut text, mut pages) = (String::new(), Vec::new());
    let mut end = None;
    for unit in kept {
        if end.is_some_and(|end| !runs_on(body, end..unit.start)) {
            found = found.merge(searcher.text(&text, &pages));
            text.clear();
            pages.clear();
        }
        text.push(' ');
        end = Some(unit.end);
        pages.extend(read_again(&body[unit], resolver, &mut text));
    }
    found.merge(searcher.text(&text, &pages))
}

/// The search over both bodies of every item at level L3. The check passes when
/// the sum [`Residue::is_clean`].
#[must_use]
pub fn check(items: &[Item], views: &Views<'_>, names: &NameTable, resolver: &Resolver) -> Residue {
    items
        .par_iter()
        .map(|item| {
            let kept = views.kept_units(item, Level::L3);
            [0, 1]
                .map(|end| {
                    let body = &views.corpus().pages[item.pages()[end]].body;
                    let units = kept[end].iter().map(KeptUnit::range);
                    search(body, units, item.pages()[1 - end], names, resolver)
                })
                .into_iter()
                .fold(Residue::default(), Residue::merge)
        })
        .reduce(Residue::default, Residue::merge)
}
