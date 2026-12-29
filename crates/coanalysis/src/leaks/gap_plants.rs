//! The plants for the gap classifier: *place*, *words* and *number*
//! (`PROTOCOL.md` section 7.4).

use rand::Rng;
use rayon::prelude::*;
use serde::Serialize;

use super::{below, choose, Effort, SHARES};
use crate::gapclf::{self, Example, Gap, UnitType, CONTEXT, LIMIT};
use crate::run::{hide_small, is_small};
use crate::seeds::{plant_purpose, ChaCha20Rng, Seeds};
use crate::stats::Kind;

/// Made-up tokens of the *words* plant.
const PLANTED_WORDS: usize = 20;

/// A leak planted in the gaps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GapPlant {
    /// All gaps moved to the first unit.
    Place,
    /// One of 20 made-up tokens beside a gap.
    Words,
    /// One more unit removed: 7.1 decides, this is only reported.
    Number,
}

impl GapPlant {
    /// Every plant, in the order of section 7.4.
    pub const ALL: [Self; 3] = [Self::Place, Self::Words, Self::Number];

    /// Its name in seeds and reports.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Place => "place",
            Self::Words => "words",
            Self::Number => "number",
        }
    }

    /// Whether the check must catch it.
    #[must_use]
    pub fn decides(self) -> bool {
        self != Self::Number
    }

    /// Plant in one item that has a gap.
    fn apply(self, example: &mut Example, rng: &mut ChaCha20Rng) {
        let pages = &mut example.gaps.pages;
        if self == Self::Place {
            for gap in pages.iter_mut().flat_map(|p| &mut p.gaps) {
                gap.first_unit = 0;
            }
            return;
        }
        let page = pages
            .iter_mut()
            .find(|p| !p.gaps.is_empty())
            .expect("only items with a gap are planted");
        let gap: &mut Gap = &mut page.gaps[0];
        if self == Self::Words {
            let word = format!("zzplant{}", below(rng, PLANTED_WORDS));
            gap.after.insert(0, word);
            gap.after.truncate(CONTEXT);
        } else {
            gap.unit_types.push(UnitType::Prose);
            gap.tokens += rng.gen_range(3..25u32);
            // The unit is an added one, so the body grows with it.
            page.body_units += 1;
        }
    }
}

/// One plant at one strength.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GapRow {
    /// The plant.
    pub plant: GapPlant,
    /// Strength in per cent of linked items.
    pub percent: usize,
    /// Items asked for.
    pub wanted: usize,
    /// Items planted: all that have a gap, if those are fewer.
    #[serde(serialize_with = "hide_small")]
    pub planted: usize,
    /// The share really planted, in per cent of linked items. `None` if it would
    /// give a planted number of 1 to 4 away.
    pub real_percent: Option<f64>,
    /// Seeds in which the upper end reached the limit, or the fit failed.
    pub caught: usize,
    /// Seeds tried.
    pub seeds: usize,
    /// Lowest and highest AUC over the seeds that gave one.
    pub auc: Option<[f64; 2]>,
    /// Lowest and highest upper end over the same seeds.
    pub upper: Option<[f64; 2]>,
}

fn range(values: impl Iterator<Item = f64>) -> Option<[f64; 2]> {
    values.fold(None, |range, x| {
        let [low, high] = range.unwrap_or([x, x]);
        Some([low.min(x), high.max(x)])
    })
}

/// Every plant at every strength.
pub(super) fn rows(
    pages: u32,
    examples: &[Example],
    seeds: &Seeds,
    effort: &Effort,
) -> Vec<GapRow> {
    let is_linked = |e: &&Example| e.kind == Kind::Linked;
    let linked = examples.iter().filter(is_linked).count();
    let with_gap: Vec<usize> = (0..examples.len())
        .filter(|&i| {
            examples[i].kind == Kind::Linked
                && examples[i].gaps.pages.iter().any(|p| !p.gaps.is_empty())
        })
        .collect();
    let cells: Vec<(GapPlant, usize)> = GapPlant::ALL
        .into_iter()
        .flat_map(|plant| SHARES.map(|percent| (plant, percent)))
        .collect();
    cells
        .into_par_iter()
        .map(|(plant, percent)| {
            let wanted = linked * percent / 100;
            let runs: Vec<Option<(f64, f64)>> = (0..effort.seeds)
                .into_par_iter()
                .map(|k| {
                    let mut rng = seeds.generator(&plant_purpose(plant.name(), k));
                    let mut planted = examples.to_vec();
                    for i in choose(with_gap.clone(), wanted, &mut rng) {
                        plant.apply(&mut planted[i], &mut rng);
                    }
                    gapclf::check(pages, &planted, seeds, effort.replicates)
                        .ok()
                        .map(|report| (report.auc, report.interval.upper))
                })
                .collect();
            let planted = wanted.min(with_gap.len());
            GapRow {
                plant,
                percent,
                wanted,
                planted,
                real_percent: (!is_small(planted))
                    .then(|| 100.0 * planted as f64 / linked.max(1) as f64),
                caught: runs
                    .iter()
                    .filter(|run| run.is_none_or(|(_, upper)| upper >= LIMIT))
                    .count(),
                seeds: effort.seeds,
                auc: range(runs.iter().flatten().map(|run| run.0)),
                upper: range(runs.iter().flatten().map(|run| run.1)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gapclf::{features, ItemGaps, PageGaps};

    fn example() -> Example {
        let gap = |first_unit| Gap {
            first_unit,
            unit_types: vec![UnitType::Bullet],
            tokens: 5,
            before: vec!["one".into()],
            after: vec!["two".into(); CONTEXT],
        };
        Example {
            pages: [0, 1],
            kind: Kind::Linked,
            gaps: ItemGaps {
                pages: [
                    PageGaps::default(),
                    PageGaps {
                        body_units: 6,
                        gaps: vec![gap(2), gap(5)],
                    },
                ],
            },
        }
    }

    #[test]
    fn each_plant_changes_what_it_names_and_stays_a_possible_gap() {
        let mut rng = Seeds::default().generator("test/plants");
        let mut after = |plant: GapPlant| {
            let mut planted = example();
            plant.apply(&mut planted, &mut rng);
            assert!(features(&planted.gaps).is_some(), "{plant:?}");
            planted.gaps.pages[1].clone()
        };
        let old = example().gaps.pages[1].clone();
        let place = after(GapPlant::Place);
        assert!(place.gaps.iter().all(|g| g.first_unit == 0));
        assert_eq!(place.gaps[1].before, old.gaps[1].before);
        let words = after(GapPlant::Words);
        assert!(words.gaps[0].after[0].starts_with("zzplant"));
        assert_eq!(words.gaps[0].after.len(), CONTEXT);
        assert_eq!(words.gaps[1], old.gaps[1]);
        let number = after(GapPlant::Number);
        assert_eq!(number.gaps[0].unit_types.len(), 2);
        assert!((8..30).contains(&number.gaps[0].tokens));
    }
}
