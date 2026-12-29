//! Units of text, names, and which unit names which page (`PROTOCOL.md`
//! section 3).
//!
//! * [`split_units`] cuts a body into [`Unit`]s.
//! * [`read_unit`] reads one as the protocol reads text: a wikilink as its label;
//!   [`Passage`] does so for a whole paragraph.
//! * [`NameTable`] holds every page's names, abbreviations included.
//! * [`Texts`] puts them together for a corpus: for each page, its units and the
//!   units that name each other page. This is the *remover* of section 7.3.
//!
//! # Readings of section 3
//!
//! The text leaves these open. Each is reported for the protocol's Deviations.
//!
//! * A unit never ends inside a wikilink, so that every link lies in one unit.
//! * The word before a full stop is what follows the last white space, without
//!   leading punctuation; a number may hold `.` and `,`.
//! * Headings, bullets and table rows are split at sentence ends like any line.
//!   A bullet starts with `-`, `*` or `+`; a numbered item is not a bullet. A
//!   table row starts with `|`.
//! * A `slug` value or `resource` tail that is only another spelling of a
//!   case-matched title, stem or alias of the same page is matched with case, as
//!   that name. Otherwise the slug of every short capital title would make the
//!   case rule void.
//! * An abbreviation stands *straight after* a name when only white space,
//!   emphasis marks or closing quotes lie between.
//! * That holds too for a name that ends in signs of its own, such as `Zorb (Old)`
//!   in `Zorb (Old) (ZO)`: they must stand there as the name has them.
//! * A title, alias or stem of the form `X (Y)` gives the names `X` and `Y` besides,
//!   and so do `X` and `Y` if they have that form. `Y` is an abbreviation if it
//!   has 2 to 8 characters and two capitals.
//! * A name may run from one unit into the next within a paragraph
//!   ([`Unit::paragraph`]). Every unit it touches names the page.

mod read;
mod table;
mod units;

use std::collections::BTreeMap;
use std::ops::Range;

use rayon::prelude::*;

pub use read::{read_unit, without_urls, LinkAt, Passage, Reading};
pub(crate) use table::file_stem;
pub use table::{NameTable, PageNames};
pub use units::{following_unit, paragraphs, split_units, Unit, UnitKind};

use crate::corpus::{Corpus, PageIx};
use crate::names::{fold_tokens, fold_tokens_at};

/// Fewest characters of a token of a page's text (section 6).
pub const SHORTEST_WORD: usize = 2;

/// Folded tokens of two or more characters, with URLs dropped: a page's text in
/// section 6, given what a reader sees ([`Reading::text`]).
#[must_use]
pub fn text_tokens(reading: &str) -> Vec<String> {
    let mut tokens = fold_tokens(&without_urls(reading));
    tokens.retain(|t| t.len() >= SHORTEST_WORD);
    tokens
}

/// What stands for a name in [`masked_tokens`] (section 7.2). No folded token has
/// capitals, so it can be mistaken for none.
pub const PAGE_NAME: &str = "PAGENAME";

/// The folded tokens of each unit of a paragraph, one-character ones included,
/// with every name of any public page replaced by one [`PAGE_NAME`] in each unit it
/// touches (section 7.2).
///
/// A name is a name match, or the label of a wikilink that resolves to a public
/// page, which section 3 makes a name in that link. Names that share a
/// character are replaced together by one token, so that no part of either is
/// left.
#[must_use]
pub fn masked_tokens(passage: &Passage, names: &NameTable) -> Vec<Vec<String>> {
    let reading = &passage.reading;
    let mut places: Vec<Range<usize>> = names
        .matches(&reading.text)
        .into_iter()
        .map(|(place, _)| place)
        .collect();
    places.extend(
        reading
            .links
            .iter()
            .filter(|link| link.page.is_some() && !link.range.is_empty())
            .map(|link| link.range.clone()),
    );
    places.sort_unstable_by_key(|place| (place.start, place.end));
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(places.len());
    for place in places {
        match merged.last_mut() {
            Some(last) if place.start < last.end => last.end = last.end.max(place.end),
            _ => merged.push(place),
        }
    }
    let mut out = vec![Vec::new(); passage.unit_texts().count()];
    let mut masks = merged.into_iter().peekable();
    // The last unit in which the mask in front has been written.
    let mut written = None;
    for (at, token) in fold_tokens_at(&reading.text) {
        while masks.next_if(|mask| mask.end <= at.start).is_some() {
            written = None;
        }
        let unit = passage.touched(&at).start;
        if masks.peek().is_none_or(|mask| mask.start >= at.end) {
            out[unit].push(token);
        } else if written != Some(unit) {
            out[unit].push(PAGE_NAME.to_owned());
            written = Some(unit);
        }
    }
    out
}

/// A unit that names a page, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Naming {
    /// Position of the unit in [`PageText::units`].
    pub unit: usize,
    /// It has a name match. If not, only a wikilink names the page.
    pub by_name: bool,
}

/// One page's body: units, words and the pages it names.
#[derive(Debug, Clone)]
pub struct PageText {
    units: Vec<Unit>,
    words: Vec<Vec<String>>,
    naming: BTreeMap<PageIx, Vec<Naming>>,
}

impl PageText {
    /// The units in body order.
    #[must_use]
    pub fn units(&self) -> &[Unit] {
        &self.units
    }

    /// The text tokens (section 6) of one unit.
    pub(crate) fn words(&self, unit: usize) -> &[String] {
        &self.words[unit]
    }

    /// The units that name `page`, in body order.
    #[must_use]
    pub fn naming(&self, page: PageIx) -> &[Naming] {
        self.naming.get(&page).map_or(&[], Vec::as_slice)
    }

    /// The naming units of the removal blocks for `page`, one block each.
    #[must_use]
    pub fn blocks(&self, page: PageIx) -> Vec<usize> {
        self.naming(page).iter().map(|n| n.unit).collect()
    }

    /// The distinct units that the blocks of these naming units remove, sorted.
    #[must_use]
    pub fn removed_by(&self, naming_units: &[usize]) -> Vec<usize> {
        let mut units: Vec<usize> = naming_units
            .iter()
            .flat_map(|&u| std::iter::once(u).chain(following_unit(&self.units, u)))
            .collect();
        units.sort_unstable();
        units.dedup();
        units
    }

    /// Whether removing this many units takes more than half the body
    /// (section 4.3, exclusion 4). A body without units never loses half.
    #[must_use]
    pub fn loses_over_half(&self, removed: usize) -> bool {
        2 * removed > self.units.len()
    }
}

/// The texts of every page of a corpus and the names found in them.
#[derive(Debug, Clone)]
pub struct Texts {
    names: NameTable,
    pages: Vec<PageText>,
}

impl Texts {
    /// Split every body, collect the names and find which unit names which page.
    #[must_use]
    pub fn new(corpus: &Corpus) -> Self {
        let units: Vec<Vec<Unit>> = corpus
            .pages
            .par_iter()
            .map(|p| split_units(&p.body))
            .collect();
        let names = NameTable::new(corpus, &units);
        let pages = units
            .into_par_iter()
            .enumerate()
            .map(|(page, units)| page_text(corpus, &names, page, units))
            .collect();
        Self { names, pages }
    }

    /// The names of every page.
    #[must_use]
    pub fn names(&self) -> &NameTable {
        &self.names
    }

    /// The text of one page.
    ///
    /// # Panics
    /// If the corpus has no such page.
    #[must_use]
    pub fn page(&self, page: PageIx) -> &PageText {
        &self.pages[page]
    }

    /// Number of pages.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// Whether the corpus has no page.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }
}

/// Find who is named in one body. Names are matched over whole paragraphs, and a
/// match makes every unit it touches a naming unit.
fn page_text(corpus: &Corpus, names: &NameTable, page: PageIx, units: Vec<Unit>) -> PageText {
    let body = &corpus.pages[page].body;
    let mut naming: BTreeMap<PageIx, Vec<Naming>> = BTreeMap::new();
    let mut words = Vec::with_capacity(units.len());
    for paragraph in paragraphs(&units) {
        let passage = Passage::new(body, paragraph, &corpus.resolver);
        let first = words.len();
        // By unit and page, whether a name match names it.
        let mut named: BTreeMap<(usize, PageIx), bool> = BTreeMap::new();
        for link in &passage.reading.links {
            if let Some(other) = link.page {
                for unit in passage.touched(&link.range) {
                    named.insert((first + unit, other), false);
                }
            }
        }
        for (place, other) in names.matches(&passage.reading.text) {
            for unit in passage.touched(&place) {
                named.insert((first + unit, other), true);
            }
        }
        for ((unit, other), by_name) in named {
            if other != page {
                naming
                    .entry(other)
                    .or_default()
                    .push(Naming { unit, by_name });
            }
        }
        words.extend(passage.unit_texts().map(text_tokens));
    }
    PageText {
        units,
        words,
        naming,
    }
}
