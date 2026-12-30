//! The table of names (`PROTOCOL.md` section 3, *Names of `b`* and *Name match*).

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use rayon::prelude::*;

use super::read::Passage;
use super::units::paragraphs;
use super::Unit;
use crate::corpus::{Corpus, PageIx, PageRecord};
use crate::names::{fold_tokens, fold_tokens_at};

/// Shortest joined form of a name that is looked for.
const SHORTEST_NAME: usize = 2;

/// Words left out of the second form of the initials.
const SMALL_WORDS: [&str; 6] = ["of", "the", "and", "for", "in", "to"];

/// The names of one page in their joined forms, sorted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageNames {
    /// Matched without case: folded tokens, joined.
    pub folded: BTreeSet<String>,
    /// Matched with case and an optional final `s`: runs of letters and digits
    /// as written, joined. These are the abbreviations, and names of four
    /// characters or fewer all in capitals.
    pub cased: BTreeSet<String>,
    /// Those of the names above that are written with signs after their last
    /// letter or digit, such as a closing bracket, with these signs.
    tailed: BTreeSet<(String, String)>,
}

/// Runs of tokens over one joined string.
pub(super) struct Joined {
    text: String,
    bounds: Vec<usize>,
}

impl Joined {
    fn new<S: AsRef<str>>(tokens: impl IntoIterator<Item = S>) -> Self {
        let mut joined = Self {
            text: String::new(),
            bounds: vec![0],
        };
        for token in tokens {
            joined.text.push_str(token.as_ref());
            joined.bounds.push(joined.text.len());
        }
        joined
    }

    fn folded(text: &str) -> Self {
        Self::new(fold_tokens(text))
    }

    fn as_written(text: &str) -> Self {
        Self::new(runs(text))
    }

    /// Every run of whole tokens of at most `longest` bytes, each with the
    /// numbers of its first and last token.
    fn runs_at(&self, longest: usize) -> impl Iterator<Item = ([usize; 2], &str)> {
        self.bounds.iter().enumerate().flat_map(move |(i, &start)| {
            self.bounds[i + 1..]
                .iter()
                .take_while(move |&&end| end - start <= longest)
                .enumerate()
                .map(move |(more, &end)| ([i, i + more], &self.text[start..end]))
        })
    }

    /// Every run of whole tokens of at most `longest` bytes that ends with the last
    /// one.
    fn last_runs(&self, longest: usize) -> impl Iterator<Item = &str> {
        self.bounds[..self.bounds.len() - 1]
            .iter()
            .filter(move |&&start| self.text.len() - start <= longest)
            .map(|&start| &self.text[start..])
    }
}

/// The runs of letters and digits of a text, as written.
fn runs(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|run| !run.is_empty())
}

/// The bytes of each of those runs.
fn run_places(text: &str) -> Vec<Range<usize>> {
    let mut places: Vec<Range<usize>> = Vec::new();
    for (at, c) in text.char_indices().filter(|(_, c)| c.is_alphanumeric()) {
        match places.last_mut() {
            Some(last) if last.end == at => last.end += c.len_utf8(),
            _ => places.push(at..at + c.len_utf8()),
        }
    }
    places
}

fn joined_as_written(name: &str) -> String {
    runs(name).collect()
}

/// Whether a name is matched with case because it is short and in capitals.
fn is_short_capitals(name: &str) -> bool {
    let name = name.trim();
    name.chars().count() <= 4
        && name.contains(char::is_uppercase)
        && !name.contains(char::is_lowercase)
}

/// Abbreviations of kind (i): the initials of a title of three or more words.
fn initials(title: &str) -> Vec<String> {
    let words: Vec<&str> = runs(title).collect();
    if words.len() < 3 {
        return Vec::new();
    }
    let of = |words: &[&str]| -> String { words.iter().filter_map(|w| w.chars().next()).collect() };
    let main: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| !SMALL_WORDS.contains(&w.to_lowercase().as_str()))
        .collect();
    [of(&words), of(&main)]
        .into_iter()
        .flat_map(|own| [own.to_uppercase(), own])
        .collect()
}

fn long_enough(name: &str) -> bool {
    name.chars().count() >= SHORTEST_NAME
}

/// The parts `X` and `Y` of a name of the form `X (Y)`: `Y` stands in the bracket
/// that closes at the end of the name. Neither may lack letters and digits.
fn bracket_parts(name: &str) -> Option<[&str; 2]> {
    let inside = name.trim().strip_suffix(')')?;
    let mut closed = 0_usize;
    let open = inside.char_indices().rev().find_map(|(at, c)| match c {
        '(' if closed == 0 => Some(at),
        '(' => {
            closed -= 1;
            None
        }
        ')' => {
            closed += 1;
            None
        }
        _ => None,
    })?;
    let parts = [&inside[..open], &inside[open + 1..]].map(str::trim);
    let has_word = |part: &&str| part.contains(char::is_alphanumeric);
    parts.iter().all(has_word).then_some(parts)
}

/// Whether a string in brackets can be an abbreviation: 2 to 8 characters, at
/// least two of them capitals.
fn is_abbreviation(inner: &str) -> bool {
    (2..=8).contains(&inner.chars().count())
        && inner.chars().filter(|c| c.is_uppercase()).count() >= 2
        && long_enough(&joined_as_written(inner))
}

/// `text` without what may stand between a name and its bracket.
fn trim_to_name(text: &str) -> &str {
    text.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, '*' | '_' | '`' | '"' | '\'' | '”' | '’' | '»')
    })
}

/// The signs after the last letter or digit of a name, white space dropped.
fn tail(name: &str) -> String {
    let name = trim_to_name(name);
    let word_end = name.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
    name[word_end..].split_whitespace().collect()
}

impl PageNames {
    /// Add a title, alias or stem, and the parts of one of the form `X (Y)`.
    fn add_with_parts(&mut self, name: &str) {
        self.add(name);
        if let Some([base, inner]) = bracket_parts(name) {
            self.add_with_parts(base);
            if is_abbreviation(inner) {
                self.cased.insert(joined_as_written(inner));
            } else {
                self.add_with_parts(inner);
            }
        }
    }

    fn add(&mut self, name: &str) {
        let (set, joined) = if is_short_capitals(name) {
            (&mut self.cased, joined_as_written(name))
        } else {
            (&mut self.folded, fold_tokens(name).concat())
        };
        if long_enough(&joined) {
            let tail = tail(name);
            if !tail.is_empty() {
                self.tailed.insert((joined.clone(), tail));
            }
            set.insert(joined);
        }
    }

    /// All but the bracketed abbreviations.
    fn of(page: &PageRecord) -> Self {
        let mut names = Self::default();
        let stem = file_stem(&page.id);
        for name in [page.title.as_str(), stem]
            .into_iter()
            .chain(page.aliases.iter().map(String::as_str))
            .chain(page.loose_names.iter().map(String::as_str))
        {
            names.add_with_parts(name);
        }
        let respelt: BTreeSet<String> = names
            .cased
            .iter()
            .map(|n| fold_tokens(n).concat())
            .collect();
        for slug in [&page.slug, &page.resource_slug] {
            if !respelt.contains(&fold_tokens(slug).concat()) {
                names.add(slug);
            }
        }
        names
            .cased
            .extend(initials(&page.title).into_iter().filter(|n| long_enough(n)));
        names
    }
}

/// The file stem of a vault-relative page id.
pub(crate) fn file_stem(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

/// A bracketed string that would be an abbreviation of any page named straight
/// before it.
struct Bracketed {
    abbreviation: String,
    folded: Joined,
    as_written: Joined,
    /// The signs between the last letter or digit before it and the bracket. If
    /// there are any, they must belong to the name.
    tail: String,
    linked: Option<PageIx>,
}

/// The candidates for abbreviations of kind (ii) in one paragraph's text.
fn bracketed(reading: &super::Reading) -> Vec<Bracketed> {
    let text = &reading.text;
    text.match_indices('(')
        .filter_map(|(open, _)| {
            let inner = &text[open + 1..];
            let inner = &inner[..inner.find([')', '('])?];
            let closed = text[open + 1 + inner.len()..].starts_with(')');
            if !closed || !is_abbreviation(inner) {
                return None;
            }
            let before = trim_to_name(&text[..open]);
            let linked = reading
                .links
                .iter()
                .find(|l| l.range.end == before.len())
                .and_then(|l| l.page);
            Some(Bracketed {
                abbreviation: joined_as_written(inner),
                folded: Joined::folded(before),
                as_written: Joined::as_written(before),
                tail: tail(before),
                linked,
            })
        })
        .collect()
}

/// Every name of every page, and the pages that bear a given name.
#[derive(Debug, Clone, Default)]
pub struct NameTable {
    pages: Vec<PageNames>,
    folded: HashMap<String, Vec<PageIx>>,
    cased: HashMap<String, Vec<PageIx>>,
    longest_folded: usize,
    longest_cased: usize,
}

impl NameTable {
    /// Collect the names of every page. `units` holds each body's units.
    ///
    /// A bracketed abbreviation is itself a name, so one that follows it in
    /// brackets counts too: the search is repeated until it adds nothing.
    #[must_use]
    pub fn new(corpus: &Corpus, units: &[Vec<Unit>]) -> Self {
        let mut table = Self::default();
        for (page, record) in corpus.pages.iter().enumerate() {
            let names = PageNames::of(record);
            table.pages.push(PageNames {
                tailed: names.tailed,
                ..PageNames::default()
            });
            for name in names.folded {
                table.longest_folded = table.longest_folded.max(name.len());
                table.folded.entry(name.clone()).or_default().push(page);
                table.pages[page].folded.insert(name);
            }
            for name in names.cased {
                table.add_cased(page, name);
            }
        }
        let candidates: Vec<Bracketed> = corpus
            .pages
            .par_iter()
            .zip(units)
            .flat_map_iter(|(page, units)| {
                paragraphs(units).flat_map(|units| {
                    let raw = &page.body[units[0].range.start..units[units.len() - 1].range.end];
                    if raw.contains('(') {
                        bracketed(&Passage::new(&page.body, units, &corpus.resolver).reading)
                    } else {
                        Vec::new()
                    }
                })
            })
            .collect();
        loop {
            let mut added = false;
            for candidate in &candidates {
                let mut named: BTreeSet<PageIx> = candidate.linked.into_iter().collect();
                let ends_here = |run: &str, page: &PageIx| {
                    let as_written = (run.to_owned(), candidate.tail.clone());
                    candidate.tail.is_empty() || table.pages[*page].tailed.contains(&as_written)
                };
                for run in candidate.folded.last_runs(table.longest_folded) {
                    named.extend(table.bearing_folded(run).filter(|p| ends_here(run, p)));
                }
                for run in candidate.as_written.last_runs(table.longest_cased) {
                    named.extend(table.bearing_cased(run).filter(|p| ends_here(run, p)));
                }
                for page in named {
                    added |= table.add_cased(page, candidate.abbreviation.clone());
                }
            }
            if !added {
                return table;
            }
        }
    }

    fn add_cased(&mut self, page: PageIx, name: String) -> bool {
        // One byte more for the optional final `s`.
        self.longest_cased = self.longest_cased.max(name.len() + 1);
        let new = self.pages[page].cased.insert(name.clone());
        if new {
            self.cased.entry(name).or_default().push(page);
        }
        new
    }

    fn bearing_folded(&self, run: &str) -> impl Iterator<Item = PageIx> + '_ {
        self.folded.get(run).into_iter().flatten().copied()
    }

    fn bearing_cased(&self, run: &str) -> impl Iterator<Item = PageIx> + '_ {
        let singular = run.strip_suffix('s').and_then(|run| self.cased.get(run));
        let exact = self.cased.get(run);
        exact.into_iter().chain(singular).flatten().copied()
    }

    /// The names of one page.
    ///
    /// # Panics
    /// If the corpus has no such page.
    #[must_use]
    pub fn page(&self, page: PageIx) -> &PageNames {
        &self.pages[page]
    }

    /// Number of distinct joined names: matched without case, and with it.
    #[must_use]
    pub fn sizes(&self) -> (usize, usize) {
        (self.folded.len(), self.cased.len())
    }

    /// Every name match in a text read as section 3 says: the bytes it covers and
    /// the page named. A name of several pages gives a match for each.
    #[must_use]
    pub fn matches(&self, reading: &str) -> Vec<(Range<usize>, PageIx)> {
        let folded = fold_tokens_at(reading);
        let written = run_places(reading);
        let mut matches = Vec::new();
        for ([first, last], run) in
            Joined::new(folded.iter().map(|(_, token)| token)).runs_at(self.longest_folded)
        {
            let place = folded[first].0.start..folded[last].0.end;
            matches.extend(self.bearing_folded(run).map(|p| (place.clone(), p)));
        }
        for ([first, last], run) in Joined::as_written(reading).runs_at(self.longest_cased) {
            let place = written[first].start..written[last].end;
            matches.extend(self.bearing_cased(run).map(|p| (place.clone(), p)));
        }
        matches
    }
}
