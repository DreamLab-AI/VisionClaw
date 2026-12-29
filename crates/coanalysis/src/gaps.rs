//! The gaps that hiding leaves in real items, as the gap classifier reads them
//! (`PROTOCOL.md` section 7.2).
//!
//! [`crate::gapclf`] knows nothing of the corpus. This module gives it plain
//! descriptions: where each run of removed units lay, what kind of units they
//! were, how many tokens went, and the words left on either side with every
//! page's name masked.

use rayon::prelude::*;

use crate::corpus::Corpus;
use crate::gapclf::{Example, Gap, ItemGaps, PageGaps, UnitType, CONTEXT};
use crate::matching::Item;
use crate::names::fold_tokens;
use crate::stats::Kind;
use crate::text::{masked_tokens, paragraphs, Passage, Texts, UnitKind};

/// One unit of a body for the classifier.
#[derive(Debug, Clone)]
struct UnitTokens {
    /// Folded tokens, names masked.
    masked: Vec<String>,
    /// Folded tokens as they stand.
    count: u32,
}

/// Every body's tokens, unit by unit, with the names of all pages masked.
#[derive(Debug)]
pub struct GapTexts<'s> {
    texts: &'s Texts,
    pages: Vec<Vec<UnitTokens>>,
}

fn unit_type(kind: UnitKind) -> UnitType {
    match kind {
        UnitKind::Heading => UnitType::Heading,
        UnitKind::Bullet => UnitType::Bullet,
        UnitKind::TableRow => UnitType::TableRow,
        UnitKind::Code => UnitType::Code,
        UnitKind::Prose => UnitType::Prose,
    }
}

/// Runs of consecutive numbers in a sorted list without repeats.
fn consecutive(units: &[usize]) -> impl Iterator<Item = &[usize]> {
    units.chunk_by(|a, b| a + 1 == *b)
}

impl<'s> GapTexts<'s> {
    /// Read every unit of every body. `texts` are those of `corpus`.
    #[must_use]
    pub fn new(corpus: &Corpus, texts: &'s Texts) -> Self {
        let pages = corpus
            .pages
            .par_iter()
            .enumerate()
            .map(|(page, record)| {
                paragraphs(texts.page(page).units())
                    .flat_map(|units| {
                        let passage = Passage::new(&record.body, units, &corpus.resolver);
                        let masked = masked_tokens(&passage, texts.names());
                        let counts = passage.unit_texts().map(|text| fold_tokens(text).len());
                        let counts: Vec<usize> = counts.collect();
                        masked.into_iter().zip(counts)
                    })
                    .map(|(masked, count)| UnitTokens {
                        masked,
                        count: count as u32,
                    })
                    .collect()
            })
            .collect();
        Self { texts, pages }
    }

    /// Folded tokens in some units of a page, names counted as written.
    ///
    /// # Panics
    /// If the page or a unit does not exist.
    #[must_use]
    pub fn tokens_in(&self, page: usize, units: &[usize]) -> u32 {
        units.iter().map(|&u| self.pages[page][u].count).sum()
    }

    /// The gaps of one page from which `removed` (sorted, distinct) is taken.
    fn page_gaps(&self, page: usize, removed: &[usize]) -> PageGaps {
        let units = self.texts.page(page).units();
        let tokens = &self.pages[page];
        let kept = |unit: &usize| removed.binary_search(unit).is_err();
        let gaps = consecutive(removed)
            .map(|run| {
                let (first, last) = (run[0], run[run.len() - 1]);
                let mut before: Vec<String> = (0..first)
                    .rev()
                    .filter(kept)
                    .flat_map(|unit| tokens[unit].masked.iter().rev())
                    .take(CONTEXT)
                    .cloned()
                    .collect();
                before.reverse();
                Gap {
                    first_unit: first as u32,
                    unit_types: run.iter().map(|&u| unit_type(units[u].kind)).collect(),
                    tokens: self.tokens_in(page, run),
                    before,
                    after: (last + 1..units.len())
                        .filter(kept)
                        .flat_map(|unit| &tokens[unit].masked)
                        .take(CONTEXT)
                        .cloned()
                        .collect(),
                }
            })
            .collect();
        PageGaps {
            body_units: units.len() as u32,
            gaps,
        }
    }

    /// What the classifier sees of an item at level L3.
    #[must_use]
    pub fn example(&self, item: &Item) -> Example {
        let [one, two] = &item.removals;
        Example {
            pages: item.pages().map(|p| p as u32),
            kind: kind_of(item),
            gaps: ItemGaps {
                pages: [
                    self.page_gaps(item.a, &one.units),
                    self.page_gaps(item.b, &two.units),
                ],
            },
        }
    }

    /// The same for every item, in order.
    #[must_use]
    pub fn examples(&self, items: &[Item]) -> Vec<Example> {
        items.par_iter().map(|item| self.example(item)).collect()
    }
}

/// Linked or unlinked, as the statistics name it.
#[must_use]
pub fn kind_of(item: &Item) -> Kind {
    if item.linked {
        Kind::Linked
    } else {
        Kind::Unlinked
    }
}
