//! What a reviewer is shown of a page: its title, its domain and its first words
//! (`PROTOCOL-BLIND-REVIEW.md` section 6).
//!
//! It is a function of the page alone. A pair is used only if nothing that hiding
//! removes lies within those words, so no cut can be seen, and what is shown of a
//! page is the same whatever arm it is shown for.

use serde::{Deserialize, Serialize};

use crate::corpus::{Corpus, PageIx};
use crate::text::{read_unit, Texts, UnitKind};

/// Words shown of each page.
pub const WORDS: usize = 80;

/// One page as shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    /// Its title.
    pub title: String,
    /// Its domain.
    pub domain: String,
    /// Its first [`WORDS`] words.
    pub text: String,
}

/// The first words of a page and how far into the body they reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    /// The words, a space between each two.
    pub text: String,
    /// The last unit of the body that gave a word.
    pub last_unit: usize,
}

impl Opening {
    /// The opening of a page, from its lines of prose and its bullets: a wikilink
    /// as its label, without marks of emphasis. `None` if they have too few words.
    #[must_use]
    pub fn of(corpus: &Corpus, texts: &Texts, page: PageIx) -> Option<Self> {
        let body = &corpus.pages[page].body;
        let mut words: Vec<String> = Vec::with_capacity(WORDS);
        for (at, unit) in texts.page(page).units().iter().enumerate() {
            if !matches!(unit.kind, UnitKind::Prose | UnitKind::Bullet) {
                continue;
            }
            let read = read_unit(&body[unit.range.clone()], unit.kind, &corpus.resolver).text;
            let found = read
                .split_whitespace()
                .map(|word| word.trim_matches(['*', '_', '`']))
                .filter(|word| !word.is_empty() && !matches!(*word, "-" | "+"));
            for word in found {
                words.push(word.to_owned());
                if words.len() == WORDS {
                    return Some(Self {
                        text: words.join(" "),
                        last_unit: at,
                    });
                }
            }
        }
        None
    }

    /// Whether none of these units of the body, sorted, lies within the opening.
    #[must_use]
    pub fn is_clear_of(&self, removed: &[usize]) -> bool {
        removed.first().is_none_or(|&unit| unit > self.last_unit)
    }
}

/// The openings of every page.
#[derive(Debug)]
pub struct Openings<'s> {
    corpus: &'s Corpus,
    of: Vec<Option<Opening>>,
}

impl<'s> Openings<'s> {
    /// Read the opening of every page.
    #[must_use]
    pub fn new(corpus: &'s Corpus, texts: &Texts) -> Self {
        let of = (0..corpus.pages.len())
            .map(|page| Opening::of(corpus, texts, page))
            .collect();
        Self { corpus, of }
    }

    /// The opening of a page, if it has words enough.
    #[must_use]
    pub fn get(&self, page: PageIx) -> Option<&Opening> {
        self.of[page].as_ref()
    }

    /// Pages with words enough.
    #[must_use]
    pub fn usable(&self) -> usize {
        self.of.iter().flatten().count()
    }

    /// A page as shown.
    #[must_use]
    pub fn side(&self, page: PageIx) -> Option<Side> {
        let record = &self.corpus.pages[page];
        Some(Side {
            title: record.title.clone(),
            domain: record.domain.clone().unwrap_or_default(),
            text: self.get(page)?.text.clone(),
        })
    }
}
