//! The *content* plant (`PROTOCOL.md` section 7.4): three content words of the
//! other page in the unit after a gap, without its name. A known blind spot of
//! both checks.
//!
//! It reports how far `A_KW` and `A_TS` move, so it computes method scores. The
//! protocol allows it on the synthetic vault only.
//!
//! # Readings
//!
//! * A content word is a token of four or more characters in the other page's
//!   edited text, in no more than a tenth of the other bodies, and in none of its
//!   title or aliases.
//! * The unit after a gap is the first one kept after it. The words go to its
//!   start. An item without such a unit, or without three such words, is not
//!   planted.
//! * The planted unit may still spell a name by chance, which 7.3 then finds; the
//!   number of items found is reported.

use rayon::prelude::*;
use serde::Serialize;

use super::{below, choose, Edited, Effort, SHARES};
use crate::gapclf::{self, Example, CONTEXT, LIMIT};
use crate::methods::{keyword_search, text_similarity, ItemView};
use crate::residue;
use crate::run::hide_small;
use crate::scores::Scores;
use crate::seeds::{plant_purpose, Seeds};
use crate::stats::{self, Kind, Ranking, Score};
use crate::view::{Level, View};

/// Words planted in one item.
const WORDS: usize = 3;
/// Shortest content word.
const SHORTEST: usize = 4;

/// An edited view with words added to the text of one page.
struct Planted<'v> {
    view: &'v View<'v>,
    page: u32,
    text: Vec<String>,
}

impl ItemView for Planted<'_> {
    fn degree(&self, p: u32) -> u32 {
        ItemView::degree(self.view, p)
    }
    fn neighbours(&self, p: u32) -> &[u32] {
        ItemView::neighbours(self.view, p)
    }
    fn text(&self, p: u32) -> &[String] {
        if p == self.page {
            &self.text
        } else {
            ItemView::text(self.view, p)
        }
    }
    fn title_tokens(&self, p: u32) -> &[String] {
        ItemView::title_tokens(self.view, p)
    }
    fn doc_freq(&self, token: &str) -> u32 {
        self.view.doc_freq(token)
    }
    fn avgdl(&self) -> f64 {
        self.view.avgdl()
    }
    fn pages_counted(&self) -> u32 {
        self.view.pages_counted()
    }
    fn names_other(&self, p: u32) -> bool {
        ItemView::names_other(self.view, p)
    }
}

/// One place for a plant in an item.
#[derive(Debug, Clone)]
struct Place {
    end: usize,
    /// Its gap, in the order of the page's gaps.
    gap: usize,
    /// The unit after the gap.
    unit: usize,
    words: Vec<String>,
}

/// One strength of the plant, over all seeds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContentRow {
    /// Strength in per cent of the linked items with a gap.
    pub percent: usize,
    /// Items asked for.
    pub wanted: usize,
    /// Items planted in each seed.
    #[serde(serialize_with = "hide_small")]
    pub planted: usize,
    /// Seeds.
    pub seeds: usize,
    /// Mean change of `A_KW` at L3.
    pub change_kw: f64,
    /// Mean change of `A_TS` at L3.
    pub change_ts: f64,
    /// Seeds in which the gap classifier's upper end reached the limit.
    pub gap_check_caught: usize,
    /// Mean over seeds of the items in which the search found a name.
    pub names_found: f64,
}

/// One seed: `A_KW` and `A_TS`, whether 7.2 reached its limit, and the items in
/// which 7.3 found a name.
struct Outcome {
    aucs: [f64; 2],
    caught: bool,
    named: usize,
}

/// The unlinked and linked scores' AUC.
fn auc(kinds: &[Kind], scores: &[Score]) -> Result<f64, stats::Error> {
    let parts = Ranking::try_new(scores)?.auc(kinds, &vec![1; kinds.len()]);
    parts.auc().ok_or(stats::Error::MissingKind(Kind::Linked))
}

/// Where three words can go in an item, one entry per gap that allows it.
fn places(edited: &Edited<'_>, i: usize) -> Vec<Place> {
    let item = &edited.items[i];
    let view = edited.views.view(item, Level::L3);
    let rare = view.pages_counted() / 10;
    let mut found = Vec::new();
    for end in [0, 1] {
        let (page, other) = (item.pages()[end], item.pages()[1 - end]);
        let removed = &item.removals[end].units;
        if removed.is_empty() {
            continue;
        }
        let mut words = view.text(other).to_vec();
        words.sort_unstable();
        words.dedup();
        words.retain(|w| {
            w.len() >= SHORTEST
                && view.doc_freq(w) <= rare
                && view.title_tokens(other).binary_search(w).is_err()
        });
        if words.len() < WORDS {
            continue;
        }
        let units = edited.ground.texts().page(page).units().len();
        for (gap, run) in removed.chunk_by(|a, b| a + 1 == *b).enumerate() {
            // The run is maximal, so the unit after it is kept if there is one.
            let unit = run[run.len() - 1] + 1;
            if unit < units {
                found.push(Place {
                    end,
                    gap,
                    unit,
                    words: words.clone(),
                });
            }
        }
    }
    found
}

/// Plant at every strength and report. `scores` are those of the unplanted items.
///
/// # Errors
/// If the sample lacks linked or unlinked items.
pub fn rows(
    edited: &Edited<'_>,
    scores: &Scores,
    seeds: &Seeds,
    effort: &Effort,
) -> Result<Vec<ContentRow>, stats::Error> {
    let examples = edited.gap_texts.examples(edited.items);
    let kinds: Vec<Kind> = examples.iter().map(|e| e.kind).collect();
    let has_gap = |e: &Example| e.gaps.pages.iter().any(|p| !p.gaps.is_empty());
    let with_gap = (0..examples.len())
        .filter(|&i| kinds[i] == Kind::Linked && has_gap(&examples[i]))
        .count();
    let candidates: Vec<(usize, Vec<Place>)> = (0..examples.len())
        .into_par_iter()
        .filter(|&i| kinds[i] == Kind::Linked && has_gap(&examples[i]))
        .map(|i| (i, places(edited, i)))
        .filter(|(_, places)| !places.is_empty())
        .collect();
    let base: Vec<[Score; 2]> = scores.at(Level::L3).iter().map(|s| [s[3], s[4]]).collect();
    let both = |scores: &[[Score; 2]]| -> Result<[f64; 2], stats::Error> {
        let of = |m: usize| scores.iter().map(|s| s[m]).collect::<Vec<_>>();
        Ok([auc(&kinds, &of(0))?, auc(&kinds, &of(1))?])
    };
    let before = both(&base)?;
    SHARES
        .iter()
        .map(|&percent| {
            let wanted = with_gap * percent / 100;
            let runs: Vec<Outcome> = (0..effort.seeds)
                .into_par_iter()
                .map(|k| {
                    let mut rng = seeds.generator(&plant_purpose("content", k));
                    let mut chosen: Vec<(usize, Place)> = Vec::new();
                    for (i, mut places) in choose(candidates.clone(), wanted, &mut rng) {
                        let mut place = places.swap_remove(below(&mut rng, places.len()));
                        place.words = choose(place.words, WORDS, &mut rng);
                        chosen.push((i, place));
                    }
                    let (scores, caught, named) =
                        plant(edited, &examples, &base, &chosen, seeds, effort)?;
                    Ok(Outcome {
                        aucs: both(&scores)?,
                        caught,
                        named,
                    })
                })
                .collect::<Result<_, stats::Error>>()?;
            let mean = |of: &dyn Fn(&Outcome) -> f64| {
                runs.iter().map(of).sum::<f64>() / runs.len().max(1) as f64
            };
            Ok(ContentRow {
                percent,
                wanted,
                planted: wanted.min(candidates.len()),
                seeds: effort.seeds,
                change_kw: mean(&|run| run.aucs[0] - before[0]),
                change_ts: mean(&|run| run.aucs[1] - before[1]),
                gap_check_caught: runs.iter().filter(|run| run.caught).count(),
                names_found: mean(&|run| run.named as f64),
            })
        })
        .collect()
}

/// Plant the chosen places. Gives KW and TS of every item, whether 7.2 reached
/// its limit, and in how many planted items 7.3 found a name.
fn plant(
    edited: &Edited<'_>,
    examples: &[Example],
    base: &[[Score; 2]],
    chosen: &[(usize, Place)],
    seeds: &Seeds,
    effort: &Effort,
) -> Result<(Vec<[Score; 2]>, bool, usize), stats::Error> {
    let mut scores = base.to_vec();
    let mut planted = examples.to_vec();
    let mut named = 0;
    let texts = edited.ground.texts();
    for (i, place) in chosen {
        let item = &edited.items[*i];
        let (page, other) = (item.pages()[place.end], item.pages()[1 - place.end]);
        let view = edited.views.view(item, Level::L3);
        // KW and TS count words, so their place in the text does not matter.
        let seen = Planted {
            page: page as u32,
            text: view
                .text(page)
                .iter()
                .chain(&place.words)
                .cloned()
                .collect(),
            view: &view,
        };
        let (p, q) = (item.a as u32, item.b as u32);
        scores[*i] = [keyword_search(&seen, p, q)?, text_similarity(&seen, p, q)?];
        let after = &mut planted[*i].gaps.pages[place.end].gaps[place.gap].after;
        after.splice(0..0, place.words.iter().cloned());
        after.truncate(CONTEXT);
        let unit = &texts.page(page).units()[place.unit];
        let raw = &edited.corpus().pages[page].body[unit.range.clone()];
        let unit = format!("{} {raw}", place.words.join(" "));
        let resolver = &edited.corpus().resolver;
        let whole = std::iter::once(0..unit.len());
        let found = residue::search(&unit, whole, other, texts.names(), resolver);
        named += usize::from(!found.is_clean());
    }
    let caught = gapclf::check(edited.pages(), &planted, seeds, effort.replicates)
        .map_or(true, |report| report.interval.upper >= LIMIT);
    Ok((scores, caught, named))
}
