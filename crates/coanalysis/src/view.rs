//! The edited view of one item (`PROTOCOL.md` sections 6 and 7.5).
//!
//! A [`View`] is all a method gets. Its fields are private, it holds the edited
//! text and neighbours of the item's two pages only, and its word counts leave
//! those two pages out. It has no way back to the corpus. [`Views`], which can
//! build one for any item, is for the runner and the leak checks.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use rayon::prelude::*;

use crate::corpus::{Corpus, PageIx};
use crate::eligible::LinkGraph;
use crate::matching::Item;
use crate::meaning::{Failed, Model, Vectors};
use crate::methods::ItemView;
use crate::names::fold_tokens;
use crate::text::{text_tokens, Texts, UnitKind, SHORTEST_WORD};

/// How much is taken from an item (section 7.5). Only [`Level::L3`] decides
/// anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Nothing removed.
    L0,
    /// A linked pair is out of `Γ`, and body wikilinks between its pages are
    /// plain labels. An unlinked pair is unchanged.
    L1,
    /// [`Level::L1`], and the removal blocks for the other page are removed.
    L2,
    /// [`Level::L2`], and for an unlinked pair section 5 in full.
    L3,
}

impl Level {
    /// Every level, in order.
    pub const ALL: [Self; 4] = [Self::L0, Self::L1, Self::L2, Self::L3];
}

/// What of an edited body is read (`PROTOCOL-debian.md` section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reading {
    /// All that is left.
    Whole,
    /// Without units found on [`TEMPLATE_PAGES`] or more pages.
    NoTemplates,
    /// Without the page's own names.
    NoOwnNames,
}

/// Pages on which a unit must stand to be a template.
pub const TEMPLATE_PAGES: usize = 20;

/// For each page, whether each unit is a template.
fn templates(texts: &Texts) -> Vec<Vec<bool>> {
    let words = |page: usize, unit: usize| texts.page(page).words(unit);
    let mut pages: HashMap<&[String], BTreeSet<usize>> = HashMap::new();
    for page in 0..texts.len() {
        for unit in 0..texts.page(page).units().len() {
            pages.entry(words(page, unit)).or_default().insert(page);
        }
    }
    (0..texts.len())
        .map(|page| {
            (0..texts.page(page).units().len())
                .map(|unit| pages[words(page, unit)].len() >= TEMPLATE_PAGES)
                .collect()
        })
        .collect()
}

/// Word counts over the unedited public bodies.
#[derive(Debug, Clone, Default)]
struct WordCounts {
    /// Pages whose text holds each token.
    pages_with: HashMap<String, u32>,
    /// Distinct tokens of each page, sorted.
    distinct: Vec<Vec<String>>,
    /// Tokens of each page's text.
    lengths: Vec<u64>,
    total: u64,
    /// Pages counted.
    pages: usize,
}

impl WordCounts {
    fn new(texts: &Texts) -> Self {
        let (distinct, lengths): (Vec<Vec<String>>, Vec<u64>) = (0..texts.len())
            .into_par_iter()
            .map(|page| {
                let text = texts.page(page);
                let mut words: Vec<String> = (0..text.units().len())
                    .flat_map(|unit| text.words(unit).iter().cloned())
                    .collect();
                let length = words.len() as u64;
                words.sort_unstable();
                words.dedup();
                (words, length)
            })
            .unzip();
        let mut pages_with = HashMap::new();
        for word in distinct.iter().flatten() {
            if let Some(count) = pages_with.get_mut(word) {
                *count += 1;
            } else {
                pages_with.insert(word.clone(), 1);
            }
        }
        Self {
            pages_with,
            total: lengths.iter().sum(),
            pages: lengths.len(),
            distinct,
            lengths,
        }
    }

    /// The counts without some pages, as if they had never been in the corpus.
    fn without(&self, left_out: &[bool]) -> Self {
        let mut counts = self.clone();
        for page in (0..left_out.len()).filter(|&page| left_out[page]) {
            for word in std::mem::take(&mut counts.distinct[page]) {
                let left = counts.pages_with.get_mut(&word).expect("a counted word");
                *left -= 1;
                if *left == 0 {
                    counts.pages_with.remove(&word);
                }
            }
            counts.total -= std::mem::take(&mut counts.lengths[page]);
            counts.pages -= 1;
        }
        counts
    }
}

/// One page of a [`View`].
struct End {
    page: PageIx,
    neighbours: Vec<PageIx>,
    /// The same as 32-bit indices, for [`ItemView`].
    indices: Vec<u32>,
    text: Vec<String>,
    title_tokens: Vec<String>,
    names_other: bool,
}

/// What a method may see of one item: the edited view `V` of section 6.
///
/// Every function that takes a page takes one of the two pages of the item.
pub struct View<'s> {
    ends: [End; 2],
    counts: &'s WordCounts,
}

impl View<'_> {
    fn end(&self, page: PageIx) -> &End {
        self.ends
            .iter()
            .find(|e| e.page == page)
            .expect("a view shows only the two pages of its item")
    }

    /// The two pages of the item, in its order.
    #[must_use]
    pub fn pages(&self) -> [PageIx; 2] {
        [self.ends[0].page, self.ends[1].page]
    }

    /// `d(p)`: number of neighbours in `Γ` without the hidden pairs.
    ///
    /// # Panics
    /// If `page` is not a page of the item.
    #[must_use]
    pub fn degree(&self, page: PageIx) -> usize {
        self.neighbours(page).len()
    }

    /// `Nb(p)`: the neighbours in `Γ` without the hidden pairs, sorted.
    ///
    /// # Panics
    /// If `page` is not a page of the item.
    #[must_use]
    pub fn neighbours(&self, page: PageIx) -> &[PageIx] {
        &self.end(page).neighbours
    }

    /// The text of the edited body: folded tokens of two or more characters, in
    /// body order, with repeats.
    ///
    /// # Panics
    /// If `page` is not a page of the item.
    #[must_use]
    pub fn text(&self, page: PageIx) -> &[String] {
        &self.end(page).text
    }

    /// The distinct folded tokens, of two or more characters, of the page's own
    /// title and aliases, sorted: the query of keyword search.
    ///
    /// # Panics
    /// If `page` is not a page of the item.
    #[must_use]
    pub fn title_tokens(&self, page: PageIx) -> &[String] {
        &self.end(page).title_tokens
    }

    /// Whether a remaining unit of `page` names the other page: one half of the
    /// method NM. Always `false` at levels L2 and L3.
    ///
    /// # Panics
    /// If `page` is not a page of the item.
    #[must_use]
    pub fn names_other(&self, page: PageIx) -> bool {
        self.end(page).names_other
    }

    /// `df(t)`: the pages whose unedited body holds the folded token, the two
    /// pages of the item not counted.
    #[must_use]
    pub fn doc_freq(&self, token: &str) -> u32 {
        let all = self.counts.pages_with.get(token).copied().unwrap_or(0);
        let own = self.pages().into_iter().filter(|&page| {
            self.counts.distinct[page]
                .binary_search_by(|t| t.as_str().cmp(token))
                .is_ok()
        });
        all - own.map(|_| 1).sum::<u32>()
    }

    /// Mean number of text tokens of the unedited bodies, the two pages of the
    /// item not counted. 0 if there is no other page.
    #[must_use]
    pub fn avgdl(&self) -> f64 {
        let [p, q] = self.pages();
        let total = self.counts.total - self.counts.lengths[p] - self.counts.lengths[q];
        match self.pages_counted() {
            0 => 0.0,
            pages => total as f64 / f64::from(pages),
        }
    }

    /// `M`: the pages behind [`View::doc_freq`] and [`View::avgdl`], all but the
    /// two of the item.
    ///
    /// # Panics
    /// If the corpus has 2³² pages or more.
    #[must_use]
    pub fn pages_counted(&self) -> u32 {
        u32::try_from(self.counts.pages - 2).expect("fewer than 2^32 pages")
    }
}

/// The methods' window on a view: all of it, and nothing else.
impl ItemView for View<'_> {
    fn degree(&self, p: u32) -> u32 {
        self.end(p as PageIx).indices.len() as u32
    }

    fn neighbours(&self, p: u32) -> &[u32] {
        &self.end(p as PageIx).indices
    }

    fn text(&self, p: u32) -> &[String] {
        self.text(p as PageIx)
    }

    fn title_tokens(&self, p: u32) -> &[String] {
        self.title_tokens(p as PageIx)
    }

    fn doc_freq(&self, token: &str) -> u32 {
        self.doc_freq(token)
    }

    fn avgdl(&self) -> f64 {
        self.avgdl()
    }

    fn pages_counted(&self) -> u32 {
        self.pages_counted()
    }

    fn names_other(&self, p: u32) -> bool {
        self.names_other(p as PageIx)
    }
}

impl fmt::Debug for View<'_> {
    /// Sizes only: the text is private (section 12).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("pages", &self.pages())
            .field("degrees", &self.pages().map(|p| self.degree(p)))
            .field("tokens", &self.pages().map(|p| self.text(p).len()))
            .finish_non_exhaustive()
    }
}

/// A unit left in an edited body, for the leak checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptUnit<'s> {
    /// Its position in the unedited body.
    pub unit: usize,
    /// Where it starts in the unedited body.
    pub start: usize,
    /// Its text as written.
    pub raw: &'s str,
    /// The kind of its line.
    pub kind: UnitKind,
}

impl KeptUnit<'_> {
    /// The bytes of the unedited body it covers.
    #[must_use]
    pub fn range(&self) -> std::ops::Range<usize> {
        self.start..self.start + self.raw.len()
    }
}

/// Builds the view of any item. Not for methods: it holds the unedited corpus.
#[derive(Debug)]
pub struct Views<'s> {
    corpus: &'s Corpus,
    texts: &'s Texts,
    graph: &'s LinkGraph,
    counts: WordCounts,
    title_tokens: Vec<Vec<String>>,
    /// Pages left out of the corpus altogether (section 11).
    left_out: Vec<bool>,
    templates: Arc<Vec<Vec<bool>>>,
    /// The embeddings, once made.
    vectors: Option<Arc<Vectors>>,
}

impl<'s> Views<'s> {
    /// Count the words of the unedited corpus. The three arguments must describe
    /// the same corpus.
    #[must_use]
    pub fn new(corpus: &'s Corpus, texts: &'s Texts, graph: &'s LinkGraph) -> Self {
        let title_tokens = corpus
            .pages
            .par_iter()
            .map(|page| {
                let mut tokens: Vec<String> = std::iter::once(&page.title)
                    .chain(&page.aliases)
                    .flat_map(|name| fold_tokens(name))
                    .filter(|t| t.len() >= SHORTEST_WORD)
                    .collect();
                tokens.sort_unstable();
                tokens.dedup();
                tokens
            })
            .collect();
        Self {
            corpus,
            texts,
            graph,
            counts: WordCounts::new(texts),
            title_tokens,
            left_out: vec![false; texts.len()],
            templates: Arc::new(templates(texts)),
            vectors: None,
        }
    }

    /// The views of the corpus without some pages (section 11): they are no
    /// neighbours, and `df`, `avgdl` and `M` do not count them. Page numbers and
    /// the edits of items stay as they are.
    ///
    /// # Panics
    /// If `left_out` does not hold one entry per page. A view of an item on a
    /// page left out panics too.
    #[must_use]
    pub fn without(&self, left_out: &[bool]) -> Self {
        assert_eq!(left_out.len(), self.texts.len(), "one entry per page");
        Self {
            corpus: self.corpus,
            texts: self.texts,
            graph: self.graph,
            counts: self.counts.without(left_out),
            title_tokens: self.title_tokens.clone(),
            left_out: left_out.to_vec(),
            templates: Arc::clone(&self.templates),
            vectors: self.vectors.clone(),
        }
    }

    /// The unedited corpus.
    #[must_use]
    pub fn corpus(&self) -> &'s Corpus {
        self.corpus
    }

    /// The unedited texts.
    #[must_use]
    pub fn texts(&self) -> &'s Texts {
        self.texts
    }

    /// The distinct units removed from each end at a level, sorted. At L3 these
    /// are the item's own [`crate::matching::Removal::units`].
    #[must_use]
    pub fn removed_units(&self, item: &Item, level: Level) -> [Vec<usize>; 2] {
        match level {
            Level::L0 | Level::L1 => [Vec::new(), Vec::new()],
            Level::L2 => [(item.a, item.b), (item.b, item.a)].map(|(page, other)| {
                let text = self.texts.page(page);
                text.removed_by(&text.blocks(other))
            }),
            Level::L3 => item.removals.each_ref().map(|r| r.units.clone()),
        }
    }

    /// The units left in each end at a level, in body order: input of the leak
    /// checks of section 7.
    #[must_use]
    pub fn kept_units(&self, item: &Item, level: Level) -> [Vec<KeptUnit<'s>>; 2] {
        let removed = self.removed_units(item, level);
        [0, 1].map(|end| {
            let page = item.pages()[end];
            let body = &self.corpus.pages[page].body;
            self.texts
                .page(page)
                .units()
                .iter()
                .enumerate()
                .filter(|(unit, _)| !removed[end].contains(unit))
                .map(|(unit, u)| KeptUnit {
                    unit,
                    start: u.range.start,
                    raw: &body[u.range.clone()],
                    kind: u.kind,
                })
                .collect()
        })
    }

    /// Whether a kept unit is read.
    fn reads(&self, page: PageIx, unit: usize, reading: Reading) -> bool {
        reading != Reading::NoTemplates || !self.templates[page][unit]
    }

    /// A unit without the names of its page.
    fn without_own_names(&self, page: PageIx, raw: &str) -> String {
        let mut own: Vec<_> = self
            .texts
            .names()
            .matches(raw)
            .into_iter()
            .filter(|(_, named)| *named == page)
            .map(|(place, _)| place)
            .collect();
        own.sort_unstable_by_key(|place| (place.start, place.end));
        let (mut out, mut from) = (String::new(), 0);
        for place in own {
            if place.start > from {
                out.push_str(&raw[from..place.start]);
                out.push(' ');
            }
            from = from.max(place.end);
        }
        out.push_str(&raw[from..]);
        out
    }

    /// The text of each end as the model gets it: the units read, one a line.
    #[must_use]
    pub fn model_texts(&self, item: &Item, level: Level, reading: Reading) -> [String; 2] {
        let kept = self.kept_units(item, level);
        [0, 1].map(|end| {
            let page = item.pages()[end];
            let units = kept[end]
                .iter()
                .filter(|u| self.reads(page, u.unit, reading));
            let lines: Vec<String> = units
                .map(|u| match reading {
                    Reading::NoOwnNames => self.without_own_names(page, u.raw),
                    _ => u.raw.to_owned(),
                })
                .collect();
            lines.join("\n")
        })
    }

    /// Embed every text that the items will need: all levels, and at L3 all
    /// readings. Scores nothing. Gives the number of texts and [`Vectors::digest`].
    ///
    /// # Errors
    /// [`Failed`] if the model does.
    pub fn embed(&mut self, items: &[Item], model: &Model) -> Result<(usize, String), Failed> {
        let readings = Level::ALL.map(|level| (level, Reading::Whole));
        let more = [Reading::NoTemplates, Reading::NoOwnNames].map(|r| (Level::L3, r));
        let texts: BTreeSet<String> = items
            .par_iter()
            .flat_map_iter(|item| {
                let all = readings.iter().chain(&more);
                all.flat_map(|&(level, r)| self.model_texts(item, level, r))
                    .collect::<Vec<_>>()
            })
            .collect();
        let vectors = Vectors::new(model, texts)?;
        let count = (vectors.len(), vectors.digest());
        self.vectors = Some(Arc::new(vectors));
        Ok(count)
    }

    /// The cosine of the two texts; 0 before [`Views::embed`].
    #[must_use]
    pub fn meaning(&self, item: &Item, level: Level, reading: Reading) -> f64 {
        self.vectors.as_ref().map_or(0.0, |vectors| {
            let [a, b] = self.model_texts(item, level, reading);
            vectors.cosine(&a, &b)
        })
    }

    /// The view of an item at a level.
    #[must_use]
    pub fn view(&self, item: &Item, level: Level) -> View<'_> {
        self.view_as(item, level, Reading::Whole)
    }

    /// The same with only part of the text read.
    #[must_use]
    pub fn view_as(&self, item: &Item, level: Level, reading: Reading) -> View<'_> {
        let removed = self.removed_units(item, level);
        let ends = [0, 1].map(|end| {
            let page = item.pages()[end];
            let other = item.pages()[1 - end];
            let removed = &removed[end];
            let text = self.texts.page(page);
            let kept = |unit: &usize| removed.binary_search(unit).is_err();
            let hidden: &[PageIx] = match level {
                Level::L3 => &item.removals[end].neighbours,
                Level::L1 | Level::L2 if item.linked => std::slice::from_ref(&other),
                Level::L0 | Level::L1 | Level::L2 => &[],
            };
            // From L1 on, a wikilink between linked pages is only its label.
            let links_count = level == Level::L0 || !item.linked;
            assert!(!self.left_out[page], "a view needs its two pages");
            let neighbours: Vec<PageIx> = self
                .graph
                .neighbours(page)
                .iter()
                .copied()
                .filter(|&q| !hidden.contains(&q) && !self.left_out[q])
                .collect();
            End {
                page,
                indices: neighbours.iter().map(|&q| q as u32).collect(),
                neighbours,
                text: (0..text.units().len())
                    .filter(kept)
                    .filter(|&unit| self.reads(page, unit, reading))
                    .flat_map(|unit| match reading {
                        Reading::NoOwnNames => {
                            let body = &self.corpus.pages[page].body;
                            let raw = &body[text.units()[unit].range.clone()];
                            text_tokens(&self.without_own_names(page, raw))
                        }
                        _ => text.words(unit).to_vec(),
                    })
                    .collect(),
                title_tokens: self.title_tokens[page].clone(),
                names_other: text
                    .naming(other)
                    .iter()
                    .any(|n| kept(&n.unit) && (n.by_name || links_count)),
            }
        });
        View {
            ends,
            counts: &self.counts,
        }
    }
}
