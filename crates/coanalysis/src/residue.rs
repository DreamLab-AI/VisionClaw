//! Search for names left after hiding (`PROTOCOL.md` section 7.3).
//!
//! A second implementation. From the remover it takes only the table of names
//! and the corpus's link resolver: the folds, the reading of wikilinks and the
//! token runs are written again here, so that one mistake is not made twice.
//! `tests/hidden` compares the two folds on made-up text.

use std::collections::BTreeMap;

use aho_corasick::AhoCorasick;
use rayon::prelude::*;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

use crate::corpus::{PageIx, Resolver};
use crate::matching::Item;
use crate::text::{NameTable, PageNames};
use crate::view::{Level, Views};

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

/// Searches units for the names of one page.
struct Searcher<'s> {
    page: PageIx,
    resolver: &'s Resolver,
    folded: Search,
    cased: Search,
    any_case: Search,
}

/// A unit as section 3 reads it, and the pages its wikilinks resolve to.
fn read_again(raw: &str, resolver: &Resolver) -> (String, Vec<PageIx>) {
    if raw.starts_with("```") || raw.starts_with("~~~") {
        return (raw.to_owned(), Vec::new());
    }
    let mut text = String::new();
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
    (text, pages)
}

impl<'s> Searcher<'s> {
    fn new(page: PageIx, names: &PageNames, resolver: &'s Resolver) -> Self {
        let with_s = |names: &mut dyn Iterator<Item = String>| -> Vec<String> {
            names.flat_map(|name| [format!("{name}s"), name]).collect()
        };
        Self {
            page,
            resolver,
            folded: Search::new(names.folded.iter().cloned()),
            cased: Search::new(with_s(&mut names.cased.iter().cloned())),
            any_case: Search::new(with_s(&mut names.cased.iter().map(|n| n.to_lowercase()))),
        }
    }

    fn unit(&self, raw: &str) -> Residue {
        let (text, pages) = read_again(raw, self.resolver);
        let written = tokens(text.chars(), char::is_alphanumeric);
        let lower: Vec<String> = written.iter().map(|t| t.to_lowercase()).collect();
        let cased = self.cased.count(&written);
        let mut residue = Residue {
            other_case: self.any_case.count(&lower).saturating_sub(cased),
            ..Residue::default()
        };
        residue.add(HitKind::Folded, self.folded.count(&fold_again(&text)));
        residue.add(HitKind::Cased, cased);
        let links = pages.iter().filter(|&&p| p == self.page).count();
        residue.add(HitKind::Wikilink, links);
        residue
    }
}

/// Search units, given as written, for the names of `page` and for wikilinks to
/// it. A fenced block is one unit and starts with its fence.
#[must_use]
pub fn search<'u>(
    units: impl IntoIterator<Item = &'u str>,
    page: PageIx,
    names: &NameTable,
    resolver: &Resolver,
) -> Residue {
    let searcher = Searcher::new(page, names.page(page), resolver);
    units
        .into_iter()
        .map(|raw| searcher.unit(raw))
        .fold(Residue::default(), Residue::merge)
}

/// The search over both bodies of every item at level L3. The check passes when
/// the sum [`Residue::is_clean`].
#[must_use]
pub fn check(items: &[Item], views: &Views<'_>, names: &NameTable, resolver: &Resolver) -> Residue {
    items
        .par_iter()
        .map(|item| {
            let [in_a, in_b] = views.kept_units(item, Level::L3);
            let search = |units: Vec<crate::view::KeptUnit<'_>>, other| {
                search(units.iter().map(|u| u.raw), other, names, resolver)
            };
            search(in_a, item.b).merge(search(in_b, item.a))
        })
        .reduce(Residue::default, Residue::merge)
}
