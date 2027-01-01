//! What is shown, looked at before any model is asked
//! (`PROTOCOL-MODEL-SCREEN.md` section 6).
//!
//! Three checks can stop the screen: a page that names the other, markup that was not
//! taken out, and a text over the limit. The rest is a table by arm: what a model
//! could tell the arms apart by. It stops nothing, because a model sees one pair in a
//! fresh context and never learns which arm a pair was from.

use serde::{Deserialize, Serialize};

use super::draw::{Key, Shown};
use super::shown::{has_markup, names, Side, MOST_WORDS};
use super::Arm;
use crate::corpus::Corpus;
use crate::text::Texts;

/// Figures of one arm.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    /// The arm.
    pub arm: Arm,
    /// Mean words shown of a page.
    pub words: f64,
    /// Mean words of a title.
    pub title_words: f64,
    /// Pairs in which hiding took text from a page.
    pub cut: usize,
    /// Pairs whose pages have one domain.
    pub same_domain: usize,
    /// Most pairs that hold one page.
    pub most_on_a_page: usize,
    /// How far words shown, lines shown and words of the titles tell its pairs from
    /// those of every other arm: areas under the curve, 0.5 being not at all.
    pub apart: [f64; 3],
}

/// What the checks found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checks {
    /// Sides that name the other page.
    pub names: usize,
    /// Sides with markup.
    pub markup: usize,
    /// Sides over [`MOST_WORDS`].
    pub too_long: usize,
    /// The table by arm, in the order of [`Arm::ALL`].
    pub forms: Vec<Form>,
}

impl Checks {
    /// Look at every pair as it is shown.
    #[must_use]
    pub fn of(shown: &[Shown], key: &[Key], corpus: &Corpus, texts: &Texts) -> Self {
        let sides = || {
            shown.iter().zip(key).flat_map(|(item, key)| {
                let [a, b] = key.pages.map(|page| page as usize);
                [(&item.a, b), (&item.b, a)]
            })
        };
        let count = |bad: &dyn Fn(&Side, usize) -> bool| {
            sides().filter(|(side, other)| bad(side, *other)).count()
        };
        Self {
            names: count(&|side, other| names(side, other, corpus, texts)),
            markup: count(&|side, _| has_markup(side)),
            too_long: count(&|side, _| side.words() > MOST_WORDS),
            forms: forms(shown, key),
        }
    }

    /// Why no model may be asked; empty if they may.
    #[must_use]
    pub fn failures(&self) -> Vec<&'static str> {
        [
            (self.names, "a page names the other"),
            (self.markup, "markup is shown"),
            (self.too_long, "a text is too long"),
        ]
        .into_iter()
        .filter_map(|(found, name)| (found > 0).then_some(name))
        .collect()
    }
}

/// The table by arm.
pub(super) fn forms(shown: &[Shown], key: &[Key]) -> Vec<Form> {
    Arm::ALL.map(|arm| form(arm, shown, key)).to_vec()
}

fn title_words(side: &Side) -> usize {
    side.title.split_whitespace().count()
}

/// The chance that a value of `one` is above one of `other`, ties counting half.
fn area(one: &[usize], other: &[usize]) -> f64 {
    let points: f64 = one
        .iter()
        .flat_map(|a| other.iter().map(move |b| a.cmp(b)))
        .map(|order| match order {
            std::cmp::Ordering::Greater => 1.0,
            std::cmp::Ordering::Equal => 0.5,
            std::cmp::Ordering::Less => 0.0,
        })
        .sum();
    points / (one.len() * other.len()).max(1) as f64
}

fn form(arm: Arm, shown: &[Shown], key: &[Key]) -> Form {
    let (of, others): (Vec<_>, Vec<_>) = shown
        .iter()
        .zip(key)
        .partition(|(_, key)| key.arms.contains(&arm));
    let sum = |f: &dyn Fn(&Side) -> usize| -> f64 {
        of.iter().map(|(i, _)| f(&i.a) + f(&i.b)).sum::<usize>() as f64
    };
    let sides = (2 * of.len()).max(1) as f64;
    let apart = |f: &dyn Fn(&Side) -> usize| {
        let values = |items: &[(&Shown, &Key)]| -> Vec<usize> {
            items.iter().map(|(i, _)| f(&i.a) + f(&i.b)).collect()
        };
        area(&values(&of), &values(&others))
    };
    let mut pages: Vec<u32> = of.iter().flat_map(|(_, key)| key.pages).collect();
    pages.sort_unstable();
    let most = pages.chunk_by(|a, b| a == b).map(<[u32]>::len).max();
    Form {
        arm,
        words: sum(&Side::words) / sides,
        title_words: sum(&title_words) / sides,
        cut: of.iter().filter(|(i, _)| i.a.cut + i.b.cut > 0).count(),
        same_domain: of.iter().filter(|(i, _)| i.a.domain == i.b.domain).count(),
        most_on_a_page: most.unwrap_or(0),
        apart: [
            apart(&Side::words),
            apart(&|side| side.text.lines().count()),
            apart(&title_words),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_area_is_half_for_like_and_one_for_larger() {
        assert_eq!(area(&[1, 2, 3], &[1, 2, 3]), 0.5);
        assert_eq!(area(&[4, 5], &[1, 2, 3]), 1.0);
    }
}
