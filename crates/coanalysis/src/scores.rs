//! Scores of every item and the results drawn from them (`PROTOCOL.md` sections
//! 2, 7.5, 9, 10 and 11).
//!
//! * [`Scores`] has the six methods on every item at every level.
//! * [`Results`] has the primary family with labels and marks, and the secondary
//!   results. Everything is decided at [`Level::L3`].
//!
//! # Readings
//!
//! * A subset of the sample always keeps whole matches: a linked pair with its
//!   unlinked one. A match is left out of the results *without flagged pairs* if
//!   either of its pairs is flagged.
//! * A match belongs to every relation of its linked pair, and to *same domain*
//!   or *different domains* by its linked pair. The unlinked pair has the same
//!   domains.
//! * Matches fewer than [`FEWEST_MATCHES`] give no figures.

use std::collections::{BTreeMap, BTreeSet};

use rayon::prelude::*;
use serde::Serialize;

use crate::corpus::{Corpus, PageIx};
use crate::gaps::kind_of;
use crate::matching::Item;
use crate::methods::score_all;
use crate::run::Count;
use crate::seeds::{Seeds, BOOTSTRAP};
use crate::stats::{
    self, Bootstrap, Interval, Level as Confidence, Measure, Method, Plan, Recovery, Sample, Score,
    DELTA, TOP_K,
};
use crate::view::{Level, Reading, Views};

/// The methods of the primary family, against [`BASELINE`].
pub const FAMILY: [&str; 4] = ["SN", "KW", "TS", "EM"];
/// Every method: those of [`crate::methods`], then the embeddings.
pub const NAMES: [&str; 6] = ["NL", "SN", "NM", "KW", "TS", "EM"];
/// The methods with results after hiding.
pub const SHOWN: [&str; 5] = ["NL", "SN", "KW", "TS", "EM"];
/// Most tools that are held out, by number of pages.
pub const TOOLS_HELD_OUT: usize = 10;
/// Gain of EM over TS from which it is *usefully better*.
pub const USEFULLY: f64 = 0.02;
/// The method that every gain is measured from.
pub const BASELINE: &str = "NL";
/// Pages a tool needs to be held out (section 11).
pub const TOOL_PAGES: usize = 100;
/// Matches a held-out tool needs to count for the mark (section 11).
pub const TOOL_MATCHES: usize = 500;
/// The other lengths of the top list, given without intervals (section 10).
pub const TOP_OTHERS: [usize; 3] = [50, 200, 500];
/// Matches below which a subset gives no figures: counts under 5 are not
/// published, so neither is what is computed from them (section 15).
pub const FEWEST_MATCHES: usize = 5;

/// The scores of one item, in the order of [`NAMES`].
pub type ItemScores = [Score; 6];

/// Every method on every item at every level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scores {
    /// By level, in the order of [`Level::ALL`], then item.
    pub levels: [Vec<ItemScores>; 4],
}

/// Score items at one level.
///
/// # Errors
/// [`stats::Error::ScoreNotFinite`], which no real text gives.
pub fn score_items(
    items: &[&Item],
    views: &Views<'_>,
    level: Level,
) -> Result<Vec<ItemScores>, stats::Error> {
    score_items_as(items, views, level, Reading::Whole)
}

/// The same with only part of the text read.
///
/// # Errors
/// As [`score_items`].
pub fn score_items_as(
    items: &[&Item],
    views: &Views<'_>,
    level: Level,
    reading: Reading,
) -> Result<Vec<ItemScores>, stats::Error> {
    items
        .par_iter()
        .map(|item| {
            let view = views.view_as(item, level, reading);
            let [nl, sn, nm, kw, ts] = score_all(&view, item.a as u32, item.b as u32)?;
            let em = Score::round(views.meaning(item, level, reading))?;
            Ok([nl, sn, nm, kw, ts, em])
        })
        .collect()
}

impl Scores {
    /// Score every item at every level.
    ///
    /// # Errors
    /// As [`score_items`].
    pub fn new(items: &[Item], views: &Views<'_>) -> Result<Self, stats::Error> {
        let items: Vec<&Item> = items.iter().collect();
        let [l0, l1, l2, l3] = Level::ALL.map(|level| score_items(&items, views, level));
        Ok(Self {
            levels: [l0?, l1?, l2?, l3?],
        })
    }

    /// The scores at one level.
    #[must_use]
    pub fn at(&self, level: Level) -> &[ItemScores] {
        &self.levels[level as usize]
    }
}

/// An estimate with its interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Estimate {
    /// The value on the sample.
    pub value: f64,
    /// Its bootstrap interval.
    pub interval: Interval,
}

/// A resampled sample: some items, some methods, `N` pages.
pub struct Card {
    sample: Sample,
    bootstrap: Bootstrap,
}

impl Card {
    /// Resample `items` with their scores. `pages` maps the corpus's page numbers
    /// to those that are drawn, `count` of them.
    ///
    /// # Errors
    /// As [`Sample::try_new`] and [`Sample::bootstrap`].
    pub fn new(
        count: usize,
        pages: impl Fn(PageIx) -> u32,
        items: &[&Item],
        scores: &[ItemScores],
        seeds: &Seeds,
        plan: &Plan,
    ) -> Result<Self, stats::Error> {
        let methods = NAMES
            .iter()
            .enumerate()
            .map(|(m, name)| Method {
                name: (*name).to_owned(),
                scores: scores.iter().map(|s| s[m]).collect(),
            })
            .collect();
        let items = items
            .iter()
            .map(|item| stats::Item {
                pages: item.pages().map(&pages),
                kind: kind_of(item),
            })
            .collect();
        let sample = Sample::try_new(count, items, methods)?;
        let bootstrap = sample.bootstrap(seeds, BOOTSTRAP, plan)?;
        Ok(Self { sample, bootstrap })
    }

    /// The value and interval of one method.
    ///
    /// # Errors
    /// If the method or measure is unknown or the replicates are too few.
    pub fn measure(
        &self,
        method: &str,
        measure: Measure,
        level: Confidence,
    ) -> Result<Estimate, stats::Error> {
        let replicates = self.bootstrap.replicates(method, measure)?;
        Ok(Estimate {
            value: self.sample.estimate(method, measure)?,
            interval: Interval::from_replicates(replicates, level)?,
        })
    }

    /// The gain of one method over another.
    ///
    /// # Errors
    /// As [`Card::measure`].
    pub fn gain(
        &self,
        method: &str,
        baseline: &str,
        measure: Measure,
        level: Confidence,
    ) -> Result<Estimate, stats::Error> {
        let replicates = self.bootstrap.gains(method, baseline, measure)?;
        Ok(Estimate {
            value: self.sample.estimate(method, measure)?
                - self.sample.estimate(baseline, measure)?,
            interval: Interval::from_replicates(&replicates, level)?,
        })
    }

    /// Replicates drawn again for a zero denominator.
    #[must_use]
    pub fn redrawn(&self) -> u64 {
        self.bootstrap.redrawn()
    }
}

/// One method of the primary family (section 2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Primary {
    /// The method.
    pub method: &'static str,
    /// `A_m`.
    pub auc: f64,
    /// `g_m`, 99%.
    pub gain: Estimate,
    /// `A_m − 0.5`, 99%.
    pub above_chance: Estimate,
    /// The label.
    pub label: Recovery,
    /// `g_m` on the pairs that lost no text, 99%: what the mark *leftover
    /// wording* rests on. `None` if there are too few.
    pub gain_no_text_lost: Option<Estimate>,
    /// The mark *may rest on leftover wording*.
    pub leftover_wording: bool,
    /// `g_m` without template units, 99%; `None` for SN, which reads no text.
    pub gain_no_templates: Option<Estimate>,
    /// The mark *may rest on templates*.
    pub templates: bool,
}

/// The label of the difference between EM and TS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Meaning {
    /// Lower end above [`USEFULLY`].
    UsefullyBetter,
    /// Lower end above 0.
    Better,
    /// Upper end below 0.
    Worse,
    /// Anything else.
    NoClearDifference,
}

impl Meaning {
    /// Label an interval.
    #[must_use]
    pub fn of(gain: Interval) -> Self {
        if gain.lower > USEFULLY {
            Self::UsefullyBetter
        } else if gain.lower > 0.0 {
            Self::Better
        } else if gain.upper < 0.0 {
            Self::Worse
        } else {
            Self::NoClearDifference
        }
    }
}

/// Results when only part of the text is read, 95%.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Partly {
    /// What is left out.
    pub without: &'static str,
    /// AUC and gain by method.
    pub results: Subset,
    /// `A_EM − A_TS`.
    pub meaning_over_text: Estimate,
}

/// Gains of the family on a subset, and each method's AUC, all at 95%.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Subset {
    /// `A_m` by method, NL included.
    pub auc: BTreeMap<&'static str, Estimate>,
    /// `g_m` by method.
    pub gain: BTreeMap<&'static str, Estimate>,
}

/// The top of one method's list (section 10).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Top {
    /// The method.
    pub method: &'static str,
    /// `P_m(100)`, 95%. `None` in a report if it stands for 1 to 4 pairs.
    pub share: Option<Estimate>,
    /// `P_m − P_NL`, 95%; `None` for NL itself, and with a share that is not shown.
    pub gain: Option<Estimate>,
    /// `P_m(K)` at the other lengths that the sample allows, `None` as above.
    pub others: BTreeMap<usize, Option<f64>>,
}

/// One tool held out (section 11). Tools are numbered from 1 by falling number
/// of pages.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HeldOut {
    /// Pages that carry it.
    pub pages: Count,
    /// Matches none of whose four pages carry it.
    pub matches: Count,
    /// `g_m` on them, 95%; empty if there are too few.
    pub gain: BTreeMap<&'static str, Estimate>,
    /// Whether it counts for the mark.
    pub counts: bool,
}

/// The results that need no shuffle.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Results {
    /// The family against NL.
    pub primary: Vec<Primary>,
    /// The fifth comparison, `A_EM − A_TS`, 99%, and its label.
    pub meaning_over_text: (Estimate, Meaning),
    /// Without templates, and without the pages' own names.
    pub partly: Vec<Partly>,
    /// Methods marked *tool-dependent*.
    pub tool_dependent: Vec<&'static str>,
    /// `A_m` at L3, 95%, for the methods compared.
    pub auc: BTreeMap<&'static str, Estimate>,
    /// Gains between methods, 95%.
    pub between: Vec<(&'static str, &'static str, Estimate)>,
    /// Named subsets of the matches, their sizes and results: the pairs that lost
    /// no text at either end; those without pairs derivable under the wide rule;
    /// same and different domain; each relation. Published through
    /// [`crate::run::Public`], which hides small counts.
    #[serde(skip)]
    pub subsets: Vec<(String, usize, Option<Subset>)>,
    /// AUC of all methods at L0, L1 and L2, 95%.
    pub levels: Vec<BTreeMap<&'static str, Estimate>>,
    /// The top lists.
    pub top: Vec<Top>,
    /// The tools held out.
    pub held_out: Vec<HeldOut>,
    /// Replicates of the main bootstrap drawn again.
    pub redrawn: u64,
}

/// What the results are computed from.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The unedited corpus.
    pub corpus: &'a Corpus,
    /// Builds the edited views.
    pub views: &'a Views<'a>,
    /// The sample: each linked pair followed by its unlinked one.
    pub items: &'a [Item],
    /// Their scores.
    pub scores: &'a Scores,
    /// The run's generators.
    pub seeds: &'a Seeds,
    /// Bootstrap replicates.
    pub replicates: usize,
}

impl Input<'_> {
    fn plan(&self, measures: &[Measure]) -> Plan {
        Plan {
            replicates: self.replicates,
            measures: measures.to_vec(),
        }
    }

    /// Resample the whole matches that pass, at one level, and count them. No
    /// sample if they are too few.
    fn card(
        &self,
        level: Level,
        measures: &[Measure],
        keep: impl Fn(&Item, &Item) -> bool,
    ) -> Result<(usize, Option<Card>), stats::Error> {
        self.card_of(self.scores.at(level), measures, keep)
    }

    /// The same for scores made in another way.
    fn card_of(
        &self,
        found: &[ItemScores],
        measures: &[Measure],
        keep: impl Fn(&Item, &Item) -> bool,
    ) -> Result<(usize, Option<Card>), stats::Error> {
        let (mut items, mut scores) = (Vec::new(), Vec::new());
        let found = found.chunks(2);
        for (pair, found) in self.items.chunks(2).zip(found) {
            if keep(&pair[0], &pair[1]) {
                items.extend(pair);
                scores.extend_from_slice(found);
            }
        }
        let matches = items.len() / 2;
        if matches < FEWEST_MATCHES {
            return Ok((matches, None));
        }
        let count = self.corpus.pages.len();
        let plan = self.plan(measures);
        let card = Card::new(count, |p| p as u32, &items, &scores, self.seeds, &plan)?;
        Ok((matches, Some(card)))
    }

    fn subset(
        &self,
        name: &str,
        keep: impl Fn(&Item, &Item) -> bool,
    ) -> Result<(String, usize, Option<Subset>), stats::Error> {
        let (matches, card) = self.card(Level::L3, &[Measure::Auc], keep)?;
        let subset = card
            .map(|card| {
                Ok::<_, stats::Error>(Subset {
                    auc: aucs(&card, &SHOWN)?,
                    gain: gains(&card)?,
                })
            })
            .transpose()?;
        Ok((name.to_owned(), matches, subset))
    }

    fn relations_of(&self, item: &Item) -> impl Iterator<Item = &str> + use<'_> {
        let pair = crate::eligible::page_pair(item.a, item.b);
        let pairs = &self.corpus.pairs;
        let at = pairs.binary_search_by_key(&pair, |p| (p.a, p.b));
        let relations = at.map_or(&[][..], |at| &pairs[at].relations[..]);
        relations
            .iter()
            .map(|r| self.corpus.relations[r.relation].key.as_str())
    }

    /// The whole sample at L3 with only part of the text read.
    fn partly(&self, reading: Reading) -> Result<Card, stats::Error> {
        let items: Vec<&Item> = self.items.iter().collect();
        let found = score_items_as(&items, self.views, Level::L3, reading)?;
        self.card_of(&found, &[Measure::Auc], |_, _| true)?
            .1
            .ok_or(NO_SAMPLE)
    }

    /// Section 11 for one tool.
    fn held_out(&self, via: &str, count: usize) -> Result<HeldOut, stats::Error> {
        let pages = &self.corpus.pages;
        let left_out: Vec<bool> = pages
            .iter()
            .map(|page| page.tool.as_ref().is_some_and(|tool| tool.via == via))
            .collect();
        let items: Vec<&Item> = self
            .items
            .chunks(2)
            .filter(|pair| {
                pair.iter()
                    .flat_map(Item::pages)
                    .all(|page| !left_out[page])
            })
            .flatten()
            .collect();
        let matches = items.len() / 2;
        let gain = if matches < FEWEST_MATCHES {
            BTreeMap::new()
        } else {
            let mut next = 0;
            let numbers: Vec<u32> = left_out
                .iter()
                .map(|&out| {
                    next += u32::from(!out);
                    next.wrapping_sub(1)
                })
                .collect();
            let scores = score_items(&items, &self.views.without(&left_out), Level::L3)?;
            gains(&Card::new(
                pages.len() - count,
                |page| numbers[page],
                &items,
                &scores,
                self.seeds,
                &self.plan(&[Measure::Auc]),
            )?)?
        };
        Ok(HeldOut {
            pages: Count::new(count),
            matches: Count::new(matches),
            gain,
            counts: matches >= TOOL_MATCHES,
        })
    }
}

fn aucs(
    card: &Card,
    methods: &[&'static str],
) -> Result<BTreeMap<&'static str, Estimate>, stats::Error> {
    methods
        .iter()
        .map(|&m| Ok((m, card.measure(m, Measure::Auc, Confidence::SECONDARY)?)))
        .collect()
}

fn gains(card: &Card) -> Result<BTreeMap<&'static str, Estimate>, stats::Error> {
    FAMILY
        .into_iter()
        .map(|m| {
            let gain = card.gain(m, BASELINE, Measure::Auc, Confidence::SECONDARY)?;
            Ok((m, gain))
        })
        .collect()
}

/// The tools on at least [`TOOL_PAGES`] pages, most pages first.
#[must_use]
pub fn large_tools(corpus: &Corpus) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for tool in corpus.pages.iter().filter_map(|page| page.tool.as_ref()) {
        *counts.entry(&tool.via).or_insert(0) += 1;
    }
    let mut tools: Vec<(String, usize)> = counts
        .into_iter()
        .filter(|&(_, count)| count >= TOOL_PAGES)
        .map(|(via, count)| (via.to_owned(), count))
        .collect();
    tools.sort_by_key(|tool| std::cmp::Reverse(tool.1));
    tools
}

impl Results {
    /// Compute everything that needs no shuffle.
    ///
    /// # Errors
    /// If the sample is empty or the replicates are too few for 99%.
    pub fn new(input: &Input<'_>) -> Result<Self, stats::Error> {
        let bare = input.partly(Reading::NoTemplates)?;
        let (primary, main) = primary_with(input, &bare)?;
        let nameless = input.partly(Reading::NoOwnNames)?;
        let partly = [("templates", &bare), ("own names", &nameless)]
            .into_iter()
            .map(|(without, card)| {
                Ok(Partly {
                    without,
                    results: Subset {
                        auc: aucs(card, &SHOWN)?,
                        gain: gains(card)?,
                    },
                    meaning_over_text: card.gain(
                        "EM",
                        "TS",
                        Measure::Auc,
                        Confidence::SECONDARY,
                    )?,
                })
            })
            .collect::<Result<_, stats::Error>>()?;
        let over = main.gain("EM", "TS", Measure::Auc, Confidence::FAMILY)?;
        let same_tool = |item: &Item| {
            let [a, b] = item.pages().map(|p| &input.corpus.pages[p].tool);
            a == b
        };
        let same_domain = |item: &Item| {
            let [a, b] = item.pages().map(|p| &input.corpus.pages[p].domain);
            a == b
        };
        let mut subsets = vec![
            input.subset("no text lost", |linked, _| linked.loses_no_text())?,
            input.subset("not derivable by the wide rule", |linked, unlinked| {
                !linked.wide && !unlinked.wide
            })?,
            input.subset("same domain", |linked, _| same_domain(linked))?,
            input.subset("different domains", |linked, _| !same_domain(linked))?,
            input.subset("different tools", |linked, unlinked| {
                !same_tool(linked) && !same_tool(unlinked)
            })?,
        ];
        let linked = input.items.iter().filter(|item| item.linked);
        let relations: BTreeSet<&str> = linked.flat_map(|i| input.relations_of(i)).collect();
        for key in relations {
            let name = format!("relation {key}");
            subsets.push(input.subset(&name, |linked, _| {
                input.relations_of(linked).any(|k| k == key)
            })?);
        }
        let held_out = large_tools(input.corpus)
            .iter()
            .take(TOOLS_HELD_OUT)
            .map(|(via, count)| input.held_out(via, *count))
            .collect::<Result<Vec<_>, _>>()?;
        let fails_without = |m: &str| {
            let counted = held_out.iter().filter(|tool| tool.counts);
            counted.into_iter().any(|t| t.gain[m].interval.lower <= 0.0)
        };
        let tool_dependent = primary
            .iter()
            .filter(|p| p.label == Recovery::Recovers && fails_without(p.method))
            .map(|p| p.method)
            .collect();
        let levels = [Level::L0, Level::L1, Level::L2]
            .into_iter()
            .map(|level| {
                let card = input.card(level, &[Measure::Auc], |_, _| true)?;
                aucs(&card.1.ok_or(NO_SAMPLE)?, &NAMES)
            })
            .collect::<Result<_, _>>()?;
        let between = [
            ("SN", "KW"),
            ("SN", "TS"),
            ("KW", "TS"),
            ("EM", "SN"),
            ("EM", "KW"),
        ]
        .into_iter()
        .map(|(m, over)| {
            let gain = main.gain(m, over, Measure::Auc, Confidence::SECONDARY)?;
            Ok((m, over, gain))
        })
        .collect::<Result<_, stats::Error>>()?;
        Ok(Self {
            tool_dependent,
            auc: aucs(&main, &SHOWN)?,
            between,
            subsets,
            levels,
            top: top(&main, input.items.len())?,
            held_out,
            redrawn: main.redrawn(),
            primary,
            meaning_over_text: (over, Meaning::of(over.interval)),
            partly,
        })
    }

    /// Whether a method is left after the marks of sections 2 and 8.3.
    /// `trace` is the mark of SN from the shuffles.
    #[must_use]
    pub fn left(&self, trace: bool) -> Vec<&'static str> {
        self.primary
            .iter()
            .filter(|p| p.label != Recovery::Fails)
            .filter(|p| !p.leftover_wording && !p.templates && !(trace && p.method == "SN"))
            .map(|p| p.method)
            .collect()
    }
}

/// An empty sample, which [`crate::matching::Matching::is_enough`] rules out.
const NO_SAMPLE: stats::Error = stats::Error::MissingKind(stats::Kind::Linked);

/// The primary family with its labels and the mark *leftover wording* (section
/// 2), and the resampled sample it comes from, with the top list if there is one.
///
/// # Errors
/// If the sample is empty or the replicates are too few for 99%.
pub fn primary(input: &Input<'_>) -> Result<(Vec<Primary>, Card), stats::Error> {
    primary_with(input, &input.partly(Reading::NoTemplates)?)
}

/// [`primary`], given the sample without templates.
fn primary_with(input: &Input<'_>, bare: &Card) -> Result<(Vec<Primary>, Card), stats::Error> {
    let measures: &[Measure] = if input.items.len() >= TOP_K {
        &[Measure::Auc, Measure::TopShare(TOP_K)]
    } else {
        &[Measure::Auc]
    };
    let (_, main) = input.card(Level::L3, measures, |_, _| true)?;
    let main = main.ok_or(NO_SAMPLE)?;
    let (_, untouched) = input.card(Level::L3, &[Measure::Auc], |linked, _| {
        linked.loses_no_text()
    })?;
    let primary = FAMILY
        .into_iter()
        .map(|method| {
            let level = Confidence::FAMILY;
            let gain = main.gain(method, BASELINE, Measure::Auc, level)?;
            let auc = main.measure(method, Measure::Auc, level)?;
            let above_chance = Estimate {
                value: auc.value - 0.5,
                interval: auc.interval.minus(0.5),
            };
            let label = Recovery::of(gain.interval, above_chance.interval, DELTA);
            let gain_no_text_lost = untouched
                .as_ref()
                .map(|card| card.gain(method, BASELINE, Measure::Auc, level))
                .transpose()?;
            let holds = gain_no_text_lost.is_some_and(|gain| gain.interval.lower > 0.0);
            let gain_no_templates = (method != "SN")
                .then(|| bare.gain(method, BASELINE, Measure::Auc, level))
                .transpose()?;
            let bare_holds = gain_no_templates.is_none_or(|gain| gain.interval.lower > 0.0);
            Ok(Primary {
                gain_no_templates,
                templates: label == Recovery::Recovers && !bare_holds,
                method,
                auc: auc.value,
                gain,
                above_chance,
                label,
                gain_no_text_lost,
                leftover_wording: method != "SN" && label == Recovery::Recovers && !holds,
            })
        })
        .collect::<Result<_, stats::Error>>()?;
    Ok((primary, main))
}

/// The top lists (section 10); empty for a sample of fewer than `K` items.
fn top(main: &Card, items: usize) -> Result<Vec<Top>, stats::Error> {
    if items < TOP_K {
        return Ok(Vec::new());
    }
    let measure = Measure::TopShare(TOP_K);
    SHOWN
        .into_iter()
        .map(|method| {
            Ok(Top {
                method,
                share: Some(main.measure(method, measure, Confidence::SECONDARY)?),
                gain: (method != BASELINE)
                    .then(|| main.gain(method, BASELINE, measure, Confidence::SECONDARY))
                    .transpose()?,
                others: TOP_OTHERS
                    .into_iter()
                    .filter(|&k| k <= items)
                    .map(|k| Ok((k, Some(main.sample.estimate(method, Measure::TopShare(k))?))))
                    .collect::<Result<_, stats::Error>>()?,
            })
        })
        .collect()
}
