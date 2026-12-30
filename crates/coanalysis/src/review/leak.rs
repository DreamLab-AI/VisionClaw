//! The checks of what is shown, before any verdict (`PROTOCOL-BLIND-REVIEW.md`
//! section 7).
//!
//! 1. *Same page, same words*: what a pack shows of a page is that page's opening
//!    and nothing else, for every arm.
//! 2. *Names*: the second search of `PROTOCOL.md` 7.3 finds the other page in none.
//! 3. *Form and words*: a classifier must not tell recorded links from their
//!    unlinked counterparts by what is shown.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use super::draw::{Checked, Key, Shown};
use super::opening::{Openings, Side, WORDS};
use crate::corpus::Corpus;
use crate::gapclf::{bucket, folds, page_groups, Features, Model, NUMERIC, PLACE};
use crate::names::fold_tokens;
use crate::residue;
use crate::seeds::Seeds;
use crate::stats::{
    self, page_counts, pair_weight, AucParts, Interval, Kind, Level, Ranking, Score,
};
use crate::text::Texts;

/// The upper end of the classifier's interval must be below this.
pub const LIMIT: f64 = 0.55;

/// What the checks found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checks {
    /// Sides of items that are not the opening of their page.
    pub not_the_opening: usize,
    /// Sides that name the other page.
    pub names: usize,
    /// The classifier's AUC, or `None` if it gave no result.
    pub auc: Option<f64>,
    /// The upper end of its 95% interval.
    pub upper: Option<f64>,
}

impl Checks {
    /// Why verdicts may not be asked for; empty if they may.
    #[must_use]
    pub fn failures(&self) -> Vec<&'static str> {
        let classifier = self.upper.is_none_or(|upper| upper >= LIMIT);
        [
            (self.not_the_opening > 0, "same page, same words"),
            (self.names > 0, "names"),
            (classifier, "form and words"),
        ]
        .into_iter()
        .filter_map(|(failed, name)| failed.then_some(name))
        .collect()
    }
}

/// Sides that are not what the page alone gives, or not of the fixed length.
#[must_use]
pub fn not_the_opening(shown: &[Shown], key: &[Key], openings: &Openings<'_>) -> usize {
    let wrong = |side: &Side, page: u32| {
        openings.side(page as usize).as_ref() != Some(side) || side.text.split(' ').count() != WORDS
    };
    shown
        .iter()
        .zip(key)
        .map(|(item, key)| {
            let [a, b] = key.pages;
            usize::from(wrong(&item.a, a)) + usize::from(wrong(&item.b, b))
        })
        .sum()
}

/// Sides in which the other page is named.
#[must_use]
pub fn names(shown: &[Shown], key: &[Key], corpus: &Corpus, texts: &Texts) -> usize {
    let named = |side: &Side, other: u32| {
        let whole = 0..side.text.len();
        let other = other as usize;
        !residue::search(&side.text, [whole], other, texts.names(), &corpus.resolver).is_clean()
    };
    shown
        .par_iter()
        .zip(key)
        .map(|(item, key)| {
            let [a, b] = key.pages;
            usize::from(named(&item.a, b)) + usize::from(named(&item.b, a))
        })
        .sum()
}

/// The features of one item: its form, and its folded words. Every feature is a sum
/// over the two sides, so that the subject two linked pages share is no feature.
fn features(sides: &[Side; 2]) -> Features {
    let mut numeric = [0.0; NUMERIC];
    let mut place = [0.0; PLACE];
    let mut words = Vec::new();
    for side in sides {
        let raw: Vec<&str> = side.text.split_whitespace().collect();
        let count = |f: &dyn Fn(&str) -> bool| raw.iter().filter(|w| f(w)).count() as f64;
        numeric[0] += side.text.chars().count() as f64;
        numeric[1] += raw.len() as f64;
        numeric[2] += side.title.chars().count() as f64;
        numeric[3] += side.title.split_whitespace().count() as f64;
        let ends = ['.', ',', ';', ':', '!', '?', ')', '"', '\u{2026}'];
        for (slot, end) in place.iter_mut().zip(ends) {
            *slot += count(&|w| w.ends_with(end)) / WORDS as f64;
        }
        let forms: [&dyn Fn(&str) -> bool; 8] = [
            &|w| w.starts_with(char::is_uppercase),
            &|w| w.contains(|c: char| c.is_ascii_digit()),
            &|w| w.chars().all(char::is_uppercase),
            &|w| w.contains('-'),
            &|w| w.starts_with(['(', '[', '"']),
            &|w| w.chars().all(|c| !c.is_alphanumeric()),
            &|w| w.chars().count() > 12,
            &|w| w.contains('\u{2026}') || w.contains("..."),
        ];
        for (slot, form) in place[ends.len()..].iter_mut().zip(forms) {
            *slot += count(form) / WORDS as f64;
        }
        let text = format!("{} {} {}", side.title, side.domain, side.text);
        let mut own: Vec<u32> = fold_tokens(&text).iter().map(|t| bucket(t)).collect();
        own.sort_unstable();
        own.dedup();
        words.extend(own);
    }
    words.sort_unstable();
    Features {
        numeric,
        place,
        words,
    }
}

/// A fold that was tested: its items, their kinds, and their order by score.
type Tested = (Vec<usize>, Vec<Kind>, Ranking);

/// The classifier's AUC and the upper end of its 95% interval, with the model,
/// folds and bootstrap of `PROTOCOL.md` 7.2. `None` if it does not converge or
/// nothing can be compared: then the check fails.
#[must_use]
pub fn classifier(
    pages: u32,
    checked: &[Checked],
    seeds: &Seeds,
    replicates: usize,
) -> Option<(f64, f64)> {
    let rows: Vec<Features> = checked.par_iter().map(|c| features(&c.sides)).collect();
    let pairs: Vec<[u32; 2]> = checked.iter().map(|c| c.pages.map(|p| p as u32)).collect();
    let kinds: Vec<Kind> = checked
        .iter()
        .map(|c| {
            if c.linked {
                Kind::Linked
            } else {
                Kind::Unlinked
            }
        })
        .collect();
    let tested: Vec<Option<Tested>> = folds(&pairs, &page_groups(pages, seeds))
        .into_par_iter()
        .filter(|fold| {
            let has = |kind| fold.test.iter().any(|&i| kinds[i] == kind);
            has(Kind::Linked) && has(Kind::Unlinked)
        })
        .map(|fold| {
            let train: Vec<&Features> = fold.train.iter().map(|&i| &rows[i]).collect();
            let of = |i: &usize| kinds[*i] == Kind::Linked;
            let labels: Vec<bool> = fold.train.iter().map(of).collect();
            let model = Model::fit(&train, &labels).ok()?;
            let predict = |&i: &usize| Score::round(model.predict(&rows[i]));
            let scores: Result<Vec<Score>, stats::Error> = fold.test.iter().map(predict).collect();
            let ranking = Ranking::try_new(&scores.ok()?).ok()?;
            let kinds = fold.test.iter().map(|&i| kinds[i]).collect();
            Some((fold.test, kinds, ranking))
        })
        .collect();
    let tested: Vec<_> = tested.into_iter().collect::<Option<_>>()?;
    let auc = |weight: &dyn Fn(usize) -> u64| {
        let parts = tested.iter().map(|(items, kinds, ranking)| {
            let weights: Vec<u64> = items.iter().map(|&i| weight(i)).collect();
            ranking.auc(kinds, &weights)
        });
        parts
            .fold(AucParts::default(), |sum, part| sum + part)
            .auc()
    };
    let point = auc(&|_| 1)?;
    let drawn: Vec<f64> = (0..replicates as u64)
        .into_par_iter()
        .map(|r| {
            let mut rng = seeds.indexed("blind/check", r);
            loop {
                let counts = page_counts(pages, &mut rng);
                if let Some(auc) = auc(&|i| pair_weight(pairs[i], &counts)) {
                    return auc;
                }
            }
        })
        .collect();
    let interval = Interval::from_replicates(&drawn, Level::SECONDARY).ok()?;
    Some((point, interval.upper))
}

/// Put a tell into this percentage of the recorded links, the leak of the synthetic
/// tests: the last word of one side becomes `marker`.
pub fn plant(checked: &mut [Checked], percent: usize, marker: &str) {
    let links = checked.iter_mut().filter(|c| c.linked);
    for (_, item) in links.enumerate().filter(|(at, _)| at % 100 < percent) {
        mark(&mut item.sides[0], marker);
    }
}

/// Replace the last word of a side.
pub fn mark(side: &mut Side, marker: &str) {
    let end = side.text.rfind(' ').map_or(0, |at| at + 1);
    side.text.replace_range(end.., marker);
}
