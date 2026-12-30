//! All the leak checks of `PROTOCOL.md` section 7 on one sample, with the plants
//! of 7.4.
//!
//! [`check`] runs 7.1, 7.2 and 7.3 on the real edited items, then plants leaks in
//! copies of them and counts how many are caught. No method score is computed
//! here. The *content* plant, which needs scores, is in [`content`] and is run on
//! synthetic vaults only.
//!
//! # Readings of section 7.4
//!
//! * Every strength and every form of a name starts the generator of
//!   `plant/<type>/<k>` afresh.
//! * *Place* moves the gaps and leaves the words beside them as they are, so that
//!   only the place can give the plant away.
//! * *Words* puts the token straight after the first gap of the item.
//! * *Name* puts the form into a paragraph of its own between two made-up words; the
//!   *broken* form is the title with one of its white spaces, drawn at random, made
//!   a line break. A form is planted only if section 3 makes it a name of the page: the folds do not
//!   undo every plural (`-ics`, `-ws`, `-us`, `-is`, words under four letters).
//!   Titles with such a plural are counted.

pub mod content;
mod gap_plants;
mod names;

use rayon::prelude::*;
use serde::Serialize;

use crate::balance::{self, Balance};
use crate::corpus::Corpus;
use crate::eligible::Ground;
use crate::gapclf::{self, Report};
use crate::gaps::GapTexts;
use crate::matching::Item;
use crate::residue::{self, Residue};
use crate::seeds::{plant_purpose, ChaCha20Rng, Seeds};
use crate::view::{Level, Views};

pub use gap_plants::{GapPlant, GapRow};
pub use names::{Blind, BlindRow, Form, FormRow};

/// Seeds per plant and strength (section 7.4).
pub const SEEDS: usize = 20;
/// Strengths of *place*, *words*, *number* and *content*, in per cent of the
/// linked items.
pub const SHARES: [usize; 4] = [5, 10, 20, 40];
/// Strengths of *balance* and *name*, in items.
pub const COUNTS: [usize; 3] = [1, 10, 100];
/// Items of each *blind* plant.
pub const BLIND_ITEMS: usize = 100;
/// The share, in per cent, from which a plant must be caught, and which must be
/// reachable for the check to be certified.
pub const CERTIFIED_SHARE: usize = 20;
/// Seeds, of [`SEEDS`], in which such a plant must be caught.
pub const MUST_CATCH: usize = 19;

/// How much of section 7.4 is computed. The registered values are
/// [`Effort::default`]; tests on small vaults take fewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effort {
    /// Seeds per plant and strength.
    pub seeds: usize,
    /// Seeds in which a plant must be caught.
    pub must_catch: usize,
    /// Bootstrap replicates of each run of the gap classifier.
    pub replicates: usize,
    /// Whether *place* and *words* decide. On the registered collection too few
    /// items have a gap (`PROTOCOL-debian.md` section 4 (8)).
    pub certifies: bool,
}

impl Default for Effort {
    fn default() -> Self {
        Self {
            seeds: SEEDS,
            must_catch: MUST_CATCH,
            replicates: crate::stats::REPLICATES,
            certifies: true,
        }
    }
}

/// The edited items and what the checks read about them.
#[derive(Debug, Clone, Copy)]
pub struct Edited<'a> {
    /// The unedited corpus and its links.
    pub ground: &'a Ground<'a>,
    /// Builds the edited bodies.
    pub views: &'a Views<'a>,
    /// Tokens of every unit.
    pub gap_texts: &'a GapTexts<'a>,
    /// The sample.
    pub items: &'a [Item],
}

impl<'a> Edited<'a> {
    fn corpus(&self) -> &'a Corpus {
        self.ground.corpus()
    }

    fn pages(&self) -> u32 {
        self.corpus().pages.len() as u32
    }
}

/// One strength of the *balance* plant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BalanceRow {
    /// Items asked for.
    pub wanted: usize,
    /// Items planted, in each seed.
    pub planted: usize,
    /// Items planted, over all seeds.
    pub planted_in_all: usize,
    /// Of those, items that the check reported.
    pub caught: usize,
}

/// Everything section 7 decides.
#[derive(Debug)]
pub struct Leaks {
    /// 7.1 on the sample.
    pub balance: Balance,
    /// 7.2 on the sample. An error fails the check.
    pub gap: Result<Report, gapclf::Error>,
    /// 7.3 on the sample.
    pub residue: Residue,
    /// Items for which the method NM is not 0 after hiding (section 6).
    pub still_naming: usize,
    /// 7.4, *balance*.
    pub balance_plants: Vec<BalanceRow>,
    /// 7.4, *place*, *words* and *number*.
    pub gap_plants: Vec<GapRow>,
    /// 7.4, *name*.
    pub name_plants: Vec<FormRow>,
    /// 7.4, *blind*.
    pub blind_plants: Vec<BlindRow>,
    /// Pages whose title has a plural that section 3 does not count as the name.
    pub plurals_not_undone: usize,
}

/// One reason for a failure. Any stops the run before a score (section 7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// 7.1: the removals differ.
    Balance,
    /// 7.2: the upper end is not below the limit, or no result.
    GapClassifier,
    /// 7.3: a name is left.
    RemainingName,
    /// Section 6: NM is not 0 for every item.
    StillNaming,
    /// 7.4: a *balance* plant was missed, or none could be made.
    BalancePlant,
    /// 7.4: *place* or *words* could not be planted in 20% of linked items.
    NotCertified,
    /// 7.4: *place* or *words* was missed too often.
    GapPlant,
    /// 7.4: a *name* plant was missed.
    NamePlant,
}

impl Leaks {
    /// Every failure, in the order of the checks.
    #[must_use]
    pub fn failures(&self, effort: &Effort) -> Vec<Failure> {
        let decides = |row: &&GapRow| {
            effort.certifies && row.plant.decides() && row.percent >= CERTIFIED_SHARE
        };
        let rows = || self.gap_plants.iter().filter(decides);
        [
            (!self.balance.passes(), Failure::Balance),
            (
                !self.gap.as_ref().is_ok_and(|report| report.passes),
                Failure::GapClassifier,
            ),
            (!self.residue.is_clean(), Failure::RemainingName),
            (self.still_naming > 0, Failure::StillNaming),
            (
                self.balance_plants
                    .iter()
                    .any(|row| row.planted == 0 || row.caught < row.planted_in_all),
                Failure::BalancePlant,
            ),
            (
                rows().any(|row| row.percent == CERTIFIED_SHARE && row.planted < row.wanted),
                Failure::NotCertified,
            ),
            (
                rows().any(|row| row.caught < effort.must_catch),
                Failure::GapPlant,
            ),
            (
                self.name_plants
                    .iter()
                    .any(|row| row.caught < row.planted_in_all),
                Failure::NamePlant,
            ),
        ]
        .into_iter()
        .filter_map(|(failed, failure)| failed.then_some(failure))
        .collect()
    }
}

/// `count` of `values`, or all if there are fewer, uniformly and in random
/// order, by a partial Fisher–Yates.
pub(crate) fn choose<T>(mut values: Vec<T>, count: usize, rng: &mut ChaCha20Rng) -> Vec<T> {
    let count = count.min(values.len());
    for i in 0..count {
        let j = i + below(rng, values.len() - i);
        values.swap(i, j);
    }
    values.truncate(count);
    values
}

/// A uniform draw from `0..bound` on a 32-bit value (section 12).
pub(crate) fn below(rng: &mut ChaCha20Rng, bound: usize) -> usize {
    use rand::Rng;
    let bound = u32::try_from(bound).expect("fewer than 2^32 candidates");
    rng.gen_range(0..bound) as usize
}

/// The *balance* plant: one more unit removed from one page of a linked pair.
fn balance_rows(edited: &Edited<'_>, seeds: &Seeds, effort: &Effort) -> Vec<BalanceRow> {
    // For each linked item, the ends that still have a unit to lose.
    let candidates: Vec<(usize, Vec<usize>)> = (0..edited.items.len())
        .filter(|&i| edited.items[i].linked)
        .map(|i| {
            let item = &edited.items[i];
            let ends = [0, 1].into_iter().filter(|&end| {
                let units = edited.ground.texts().page(item.pages()[end]).units().len();
                item.removals[end].units.len() < units
            });
            (i, ends.collect())
        })
        .filter(|(_, ends): &(usize, Vec<usize>)| !ends.is_empty())
        .collect();
    COUNTS
        .iter()
        .map(|&wanted| {
            let caught: Vec<(usize, usize)> = (0..effort.seeds)
                .into_par_iter()
                .map(|k| {
                    let mut rng = seeds.generator(&plant_purpose("balance", k));
                    let mut items = edited.items.to_vec();
                    let chosen = choose(candidates.clone(), wanted, &mut rng);
                    for (i, ends) in &chosen {
                        let end = ends[below(&mut rng, ends.len())];
                        let page = items[*i].pages()[end];
                        let units = &mut items[*i].removals[end].units;
                        let left: Vec<usize> = (0..edited.ground.texts().page(page).units().len())
                            .filter(|unit| units.binary_search(unit).is_err())
                            .collect();
                        units.push(left[below(&mut rng, left.len())]);
                        units.sort_unstable();
                    }
                    let found = balance::check(edited.ground, &items);
                    let reported =
                        |i: usize| found.mismatches.iter().any(|m| m.item == items[i].id);
                    let caught = chosen.iter().filter(|(i, _)| reported(*i)).count();
                    (chosen.len(), caught)
                })
                .collect();
            BalanceRow {
                wanted,
                planted: caught.first().map_or(0, |c| c.0),
                planted_in_all: caught.iter().map(|c| c.0).sum(),
                caught: caught.iter().map(|c| c.1).sum(),
            }
        })
        .collect()
}

/// Run sections 7.1 to 7.4 on a sample. The plants are made and counted even if a
/// check fails on the sample itself, so that a published failure is complete.
#[must_use]
pub fn check(edited: &Edited<'_>, seeds: &Seeds, effort: &Effort) -> Leaks {
    let examples = edited.gap_texts.examples(edited.items);
    let texts = edited.ground.texts();
    let forms = names::Forms::new(edited);
    let still_naming = |item: &&Item| {
        let view = edited.views.view(item, Level::L3);
        view.names_other(item.a) || view.names_other(item.b)
    };
    Leaks {
        balance: balance::check(edited.ground, edited.items),
        gap: gapclf::check(edited.pages(), &examples, seeds, effort.replicates),
        residue: residue::check(
            edited.items,
            edited.views,
            texts.names(),
            &edited.corpus().resolver,
        ),
        still_naming: edited.items.par_iter().filter(still_naming).count(),
        balance_plants: balance_rows(edited, seeds, effort),
        gap_plants: gap_plants::rows(edited.pages(), &examples, seeds, effort),
        name_plants: forms.rows(edited, seeds, effort),
        blind_plants: forms.blind_rows(edited, seeds, effort),
        plurals_not_undone: forms.plurals_not_undone(),
    }
}
