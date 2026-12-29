//! The table of names (`PROTOCOL.md` section 3, *Names of `b`* and *Name match*).

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use rayon::prelude::*;

use super::read::read_unit;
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

    /// Every run of whole tokens of at most `longest` bytes.
    fn all_runs(&self, longest: usize) -> impl Iterator<Item = &str> {
        self.runs_at(longest).map(|(_, run)| run)
    }

    /// The same, each with the numbers of its first and last token.
    fn runs_at(&self, longest: usize) -> impl Iterator<Item = ([usize; 2], &str)> {
        self.bounds.iter().enumerate().flat_map(move |(i, &start)| {
            self.bounds[i + 1..]
                .iter()
                .take_while(move |&&end| end - start <= longest)
                .enumerate()
                .map(move |(more, &end)| ([i, i + more], &self.text[start..end]))
        })
    }

    /// Every run of whole tokens that ends with the last one.
    fn last_runs(&self) -> impl Iterator<Item = &str> {
        self.bounds[..self.bounds.len() - 1]
            .iter()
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

impl PageNames {
    fn add(&mut self, name: &str) {
        let (set, joined) = if is_short_capitals(name) {
            (&mut self.cased, joined_as_written(name))
        } else {
            (&mut self.folded, fold_tokens(name).concat())
        };
        if long_enough(&joined) {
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
        {
            names.add(name);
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
    linked: Option<PageIx>,
}

/// The candidates for abbreviations of kind (ii) in one unit's text.
fn bracketed(reading: &super::Reading) -> Vec<Bracketed> {
    let text = &reading.text;
    text.match_indices('(')
        .filter_map(|(open, _)| {
            let inner = &text[open + 1..];
            let inner = &inner[..inner.find([')', '('])?];
            let closed = text[open + 1 + inner.len()..].starts_with(')');
            let capitals = inner.chars().filter(|c| c.is_uppercase()).count();
            let abbreviation = joined_as_written(inner);
            if !closed
                || !(2..=8).contains(&inner.chars().count())
                || capitals < 2
                || !long_enough(&abbreviation)
            {
                return None;
            }
            let before = text[..open].trim_end_matches(|c: char| {
                c.is_whitespace() || matches!(c, '*' | '_' | '`' | '"' | '\'' | '”' | '’' | '»')
            });
            let linked = reading
                .links
                .iter()
                .find(|l| l.range.end == before.len())
                .and_then(|l| l.page);
            let named = before.ends_with(char::is_alphanumeric);
            let words = if named { before } else { "" };
            (named || linked.is_some()).then(|| Bracketed {
                abbreviation,
                folded: Joined::folded(words),
                as_written: Joined::as_written(words),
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
            table.pages.push(PageNames::default());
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
                units.iter().flat_map(|u| {
                    let raw = &page.body[u.range.clone()];
                    if raw.contains('(') {
                        bracketed(&read_unit(raw, u.kind, &corpus.resolver))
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
                for run in candidate.folded.last_runs() {
                    named.extend(table.bearing_folded(run));
                }
                for run in candidate.as_written.last_runs() {
                    named.extend(table.bearing_cased(run));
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

    /// The pages with a name match in a text read as section 3 says.
    #[must_use]
    pub fn pages_named_in(&self, reading: &str) -> BTreeSet<PageIx> {
        let mut pages = BTreeSet::new();
        for run in Joined::folded(reading).all_runs(self.longest_folded) {
            pages.extend(self.bearing_folded(run));
        }
        for run in Joined::as_written(reading).all_runs(self.longest_cased) {
            pages.extend(self.bearing_cased(run));
        }
        pages
    }

    /// Where the names of any page stand in a text read as section 3 says: the
    /// bytes of every name match, sorted. Matches may overlap.
    #[must_use]
    pub fn name_places(&self, reading: &str) -> Vec<Range<usize>> {
        let folded = fold_tokens_at(reading);
        let written = run_places(reading);
        let mut places = Vec::new();
        for ([first, last], run) in
            Joined::new(folded.iter().map(|(_, token)| token)).runs_at(self.longest_folded)
        {
            if self.folded.contains_key(run) {
                places.push(folded[first].0.start..folded[last].0.end);
            }
        }
        for ([first, last], run) in Joined::as_written(reading).runs_at(self.longest_cased) {
            if self.bearing_cased(run).next().is_some() {
                places.push(written[first].start..written[last].end);
            }
        }
        places.sort_unstable_by_key(|place| (place.start, place.end));
        places.dedup();
        places
    }
}
