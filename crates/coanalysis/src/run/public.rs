//! The public report (`PROTOCOL.md` section 15): aggregates only.
//!
//! Nothing here can hold a page's name, title or text. Its only words from the
//! corpus are the vocabulary's relation keys, which the census published. Domains
//! and tools are numbered by falling number of pages.
//!
//! No figure here gives away a count printed as `<5`: see [`Count`] for counts, and
//! [`mean_to_show`] for shares and means.

use std::collections::BTreeMap;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::count::nested;
use super::{is_small, that_add_up, Count, Drawn, Freeze, Subject};
use crate::eligible::{Exclusion, LinkGraph};
use crate::gapclf::{self, LIMIT};
use crate::hex;
use crate::leaks::content::ContentRow;
use crate::leaks::{Blind, Failure, Form, GapRow, Leaks};
use crate::linksonly::Shuffled;
use crate::matching::{Item, Rejection};
use crate::residue::HitKind;
use crate::scores::{Estimate, Results, Subset, Top, BASELINE};
use crate::stats::{Interval, DELTA, TOP_K};

/// How far the run got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Scored.
    Complete,
    /// A leak check failed; nothing was scored.
    ChecksFailed,
    /// Too few pairs matched; nothing was scored.
    SampleTooSmall,
}

/// The sample, its exclusions and what could not be matched (sections 4 and 5).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SampleReport {
    /// Pages, `N`.
    pub pages: Count,
    /// Edges of `Γ`.
    pub linked_pairs: Count,
    /// Linked pairs by first reason for exclusion.
    pub excluded: BTreeMap<&'static str, Count>,
    /// Domain roots of the vocabulary that are no public page.
    pub roots_not_found: Count,
    /// Eligible linked pairs.
    pub eligible: Count,
    /// Matched: `n`.
    pub matched: Count,
    /// Tried and not matched.
    pub unmatched: Count,
    /// Never tried.
    pub reserved: Count,
    /// Rejected draws by reason.
    pub rejected_draws: BTreeMap<String, Count>,
    /// Most draws that a matched pair took.
    pub most_draws: u32,
    /// Items on the page with most.
    pub most_items_on_a_page: Count,
    /// Linked and unlinked pairs of the sample derivable under the wide rule.
    pub flagged: [Count; 2],
    /// Relations of all linked pairs, of the eligible and of the matched ones.
    pub relations: BTreeMap<String, [Count; 3]>,
    /// Unmatched pairs by relation.
    pub unmatched_by_relation: BTreeMap<String, Count>,
    /// Ends of unmatched pairs by domain number.
    pub unmatched_by_domain: BTreeMap<usize, Count>,
    /// Ends of unmatched pairs by number of blocks.
    pub unmatched_by_blocks: BTreeMap<String, Count>,
    /// Ends of unmatched pairs by `floor(log2 degree)`.
    pub unmatched_by_degree_band: BTreeMap<u32, Count>,
}

/// One row of the balance table, over the ends of linked and of unlinked pairs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BalanceRow {
    /// What is compared.
    pub what: &'static str,
    /// Its mean on linked and on unlinked pairs. `None` if it would give a count of
    /// 1 to 4 away.
    pub means: [Option<f64>; 2],
    /// Difference of the means over the root of the mean variance; `None` if
    /// nothing varies or a mean is not shown.
    pub standardised_difference: Option<f64>,
}

/// 7.1 and its plant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExactBalance {
    /// Matched pairs compared.
    pub pairs: Count,
    /// Mismatches.
    pub mismatches: Count,
    /// Whether it passed.
    pub passes: bool,
}

/// 7.2 on the sample.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GapCheck {
    /// The AUC and its 95% interval; `None` if the classifier gave no result.
    pub auc: Option<Estimate>,
    /// Why there is none.
    pub error: Option<String>,
    /// The upper end must be below this.
    pub limit: f64,
    /// Newton steps of each fold.
    pub steps: Vec<Option<usize>>,
    /// Whether it passed.
    pub passes: bool,
}

/// 7.3 on the sample.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NameSearch {
    /// Hits by kind.
    pub hits: BTreeMap<&'static str, Count>,
    /// Lower-case and mixed-case forms of names matched with case.
    pub other_case: Count,
    /// Pages whose title has a plural that the folds of section 3 do not undo: a
    /// blind spot of remover and search alike.
    pub plurals_not_undone: Count,
    /// Items for which NM is not 0 after hiding.
    pub still_naming: Count,
    /// Whether it passed.
    pub passes: bool,
}

/// A plant that must be caught in every item, at one strength.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EveryOne {
    /// The plant.
    pub plant: String,
    /// Items asked for in each seed.
    pub wanted: usize,
    /// Items planted, and those of them caught, over all seeds.
    #[serde(rename = "planted_and_caught")]
    pub counts: [Count; 2],
    /// Whether all must be caught. If not, the row shows a known blind spot.
    pub must: bool,
}

/// Section 7.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LeakReport {
    /// 7.1.
    pub balance: ExactBalance,
    /// 7.2.
    pub gap_classifier: GapCheck,
    /// 7.3.
    pub name_search: NameSearch,
    /// 7.4: *balance*, *name* and *blind*.
    pub plants_by_item: Vec<EveryOne>,
    /// 7.4: *place*, *words* and *number*.
    pub plants_in_gaps: Vec<GapRow>,
    /// What failed.
    pub failures: Vec<Failure>,
}

/// Results on a subset of the matches; none are given for fewer than five.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SubsetReport {
    /// Which.
    pub subset: String,
    /// Matches in it.
    pub matches: Count,
    /// AUC and gain, 95%.
    pub results: Option<Subset>,
}

/// The whole public report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Public {
    /// The fixed string `coanalysis-debian-1`.
    pub question: String,
    /// Whether this is a rehearsal on a synthetic vault.
    pub rehearsal: bool,
    /// How far the run got.
    pub outcome: Outcome,
    /// The freeze.
    pub freeze: Freeze,
    /// Its digest, as in the run log.
    pub freeze_digest: String,
    /// Bootstrap replicates, seeds per plant and chains per shuffle.
    pub repetitions: [usize; 3],
    /// `δ`.
    pub delta: f64,
    /// Sections 4 and 5.
    pub sample: SampleReport,
    /// Linked against unlinked pairs.
    pub balance: Vec<BalanceRow>,
    /// Section 7.
    pub leaks: Option<LeakReport>,
    /// The *content* plant, on synthetic vaults only.
    pub content: Option<Vec<ContentRow>>,
    /// Sections 2, 7.5, 9, 10 and 11.
    pub results: Option<Results>,
    /// Results by subset.
    pub subsets: Vec<SubsetReport>,
    /// Section 8.
    pub shuffles: Option<Shuffled>,
    /// Methods left as *recovers* or *undecided* after the marks.
    pub left: Vec<&'static str>,
    /// Distinct texts embedded.
    pub texts_embedded: Option<Count>,
    /// SHA-256 of their vectors.
    pub vectors: Option<String>,
    /// Cases of the second question.
    pub prerequisite_cases: Option<Count>,
    /// The second question; `None` if the cases are too few.
    pub prerequisites: Option<crate::footing::Report>,
    /// SHA-256 of each private file.
    pub private_files: BTreeMap<String, String>,
}

/// A name for a reason, as printed.
fn exclusion(reason: Exclusion) -> &'static str {
    match reason {
        Exclusion::Equivalent => "equivalent",
        Exclusion::DomainRoot => "domain_root",
        Exclusion::NestedName => "nested_name",
        Exclusion::OverHalf => "over_half",
        Exclusion::Derivable => "derivable",
    }
}

fn rejection(reason: Rejection) -> String {
    match reason {
        Rejection::SamePage => "same_page".into(),
        Rejection::SamePair => "same_pair".into(),
        Rejection::NotUnlinked => "not_unlinked".into(),
        Rejection::AlreadyUsed => "already_used".into(),
        Rejection::Excluded(reason) => format!("excluded_{}", exclusion(reason)),
        Rejection::NoPartner => "no_partner".into(),
        Rejection::SamePartner => "same_partner".into(),
        Rejection::Derivable => "derivable".into(),
        Rejection::TooManyBlocks => "too_many_blocks".into(),
        Rejection::TooFewBlocks => "too_few_blocks".into(),
        Rejection::UnitsDiffer => "units_differ".into(),
        Rejection::OverHalf => "over_half".into(),
    }
}

/// Blocks from which ends are counted together: a page with very many would show
/// in a row of its own.
const MANY_BLOCKS: usize = 8;

/// Counts by number of blocks, those from [`MANY_BLOCKS`] on together.
fn pool_blocks(counts: BTreeMap<usize, usize>) -> BTreeMap<String, usize> {
    let mut pooled = BTreeMap::new();
    for (blocks, count) in counts {
        let key = if blocks < MANY_BLOCKS {
            blocks.to_string()
        } else {
            format!("{MANY_BLOCKS} or more")
        };
        *pooled.entry(key).or_insert(0) += count;
    }
    pooled
}

/// What a figure of the balance table is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unit {
    /// 1 for items that have a property, 0 for the others.
    Share,
    /// The mean of whole numbers over the two ends of an item.
    Count,
    /// A figure that counts nothing.
    Real,
}

/// The mean of `n` items, unless it stands for a count of 1 to 4: mean times
/// items is the count, and one less the share is the share of the rest.
fn mean_to_show(mean: f64, n: usize, unit: Unit) -> Option<f64> {
    let total = mean * n as f64;
    let few = |count: f64| is_small(count.round() as usize);
    let hidden = match unit {
        Unit::Share => few(total) || few(n as f64 - total),
        Unit::Count => few(2.0 * total),
        Unit::Real => false,
    };
    (!hidden).then_some(mean)
}

/// Counts by some property of the ends of unmatched pairs, which sum to
/// `2 · unmatched`.
fn by_end<K: Ord>(counts: BTreeMap<K, usize>, unmatched: Count) -> BTreeMap<K, Count> {
    let values: Vec<usize> = counts.values().copied().collect();
    let shown = match unmatched {
        Count::Is(n) if !is_small(n) => that_add_up(&values).0,
        // Any of them would tell the number of pairs.
        _ => vec![Count::HeldBack; values.len()],
    };
    counts.into_keys().zip(shown).collect()
}

/// Domains numbered from 1 by falling number of pages.
fn domain_numbers(subject: &Subject) -> BTreeMap<Option<String>, usize> {
    let mut pages: BTreeMap<Option<String>, usize> = BTreeMap::new();
    for page in &subject.snapshot.corpus.pages {
        *pages.entry(page.domain.clone()).or_insert(0) += 1;
    }
    let mut order: Vec<(Option<String>, usize)> = pages.into_iter().collect();
    order.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let numbered = order.into_iter().zip(1..);
    numbered.map(|((domain, _), n)| (domain, n)).collect()
}

fn sample(subject: &Subject, drawn: &Drawn<'_>) -> SampleReport {
    let corpus = &subject.snapshot.corpus;
    let matching = &drawn.matching;
    let key = |r: usize| corpus.relations[r].key.clone();
    let mut relations: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    let mut count = |pairs: &mut dyn Iterator<Item = (usize, usize)>, column: usize| {
        for pair in pairs {
            let at = corpus.pairs.binary_search_by_key(&pair, |p| (p.a, p.b));
            let Ok(at) = at else { continue };
            let mut found: Vec<usize> = corpus.pairs[at]
                .relations
                .iter()
                .map(|r| r.relation)
                .collect();
            found.dedup();
            for relation in found {
                relations.entry(key(relation)).or_default()[column] += 1;
            }
        }
    };
    let linked = || matching.items.iter().filter(|i| i.linked);
    count(&mut drawn.ground.graph().edges().iter().copied(), 0);
    count(&mut drawn.eligible.pairs.iter().map(|p| p.pages), 1);
    count(&mut linked().map(|i| (i.a, i.b)), 2);
    let domains = domain_numbers(subject);
    let unmatched = matching.unmatched_counts(drawn.ground);
    let flagged = |linked: bool| {
        let items = matching.items.iter();
        let flagged = items.filter(|i| i.linked == linked && i.wide).count();
        Count::part(flagged, matching.pairs())
    };
    // `linked_pairs` is the sum of the excluded and the eligible, and `eligible`
    // that of the matched, the unmatched and the reserved. `matched` is always
    // shown: it is the size of everything that follows.
    let (missed, reserved) = (matching.unmatched.len(), matching.reserved.len());
    let (rest, eligible_too) = that_add_up(&[missed, reserved]);
    let eligible = drawn.eligible.pairs.len();
    let reasons = drawn.eligible.counts();
    let mut summands: Vec<usize> = reasons.values().copied().collect();
    if !eligible_too {
        // Then the excluded must not give it away: one more small summand makes
        // room for it.
        summands.push(1);
    }
    let (excluded, _) = that_add_up(&summands);
    let by_domain = unmatched.by_domain.into_iter();
    let by_domain = by_domain.map(|(domain, count)| (domains[&domain], count));
    SampleReport {
        pages: Count::new(corpus.pages.len()),
        linked_pairs: Count::new(drawn.ground.graph().edges().len()),
        excluded: reasons
            .keys()
            .map(|r| exclusion(*r))
            .zip(excluded)
            .collect(),
        roots_not_found: Count::new(drawn.ground.unresolved_roots()),
        eligible: if eligible_too {
            Count::new(eligible)
        } else {
            Count::HeldBack
        },
        matched: Count::new(matching.pairs()),
        unmatched: rest[0],
        reserved: rest[1],
        rejected_draws: matching
            .rejections
            .iter()
            .map(|(reason, &count)| (rejection(*reason), Count::new(count as usize)))
            .collect(),
        most_draws: matching.items.iter().map(|i| i.draw).max().unwrap_or(0),
        most_items_on_a_page: Count::new(matching.most_items_on_a_page()),
        flagged: [flagged(true), flagged(false)],
        relations: relations
            .into_iter()
            .map(|(key, counts)| {
                let mut shown = nested(counts);
                if Count::part(counts[2], matching.pairs()) == Count::HeldBack {
                    shown[2] = Count::HeldBack;
                }
                (key, shown)
            })
            .collect(),
        unmatched_by_relation: unmatched
            .by_relation
            .into_iter()
            .map(|(r, count)| (key(r), Count::new(count)))
            .collect(),
        unmatched_by_domain: by_end(by_domain.collect(), rest[0]),
        unmatched_by_blocks: by_end(pool_blocks(unmatched.by_blocks), rest[0]),
        unmatched_by_degree_band: by_end(unmatched.by_degree_band, rest[0]),
    }
}

/// The balance table: one figure per item, linked against unlinked.
fn balance(drawn: &Drawn<'_>) -> Vec<BalanceRow> {
    let corpus = drawn.ground.corpus();
    let graph: &LinkGraph = drawn.ground.graph();
    let texts = drawn.ground.texts();
    // Means over ends are half the sum over the two ends of an item.
    let ends = |of: &dyn Fn(usize) -> f64| (of(0) + of(1)) / 2.0;
    let share = |same: bool| f64::from(u8::from(same));
    type Figure<'f> = Box<dyn Fn(&Item) -> f64 + 'f>;
    let figures: Vec<(&'static str, Unit, Figure<'_>)> = vec![
        (
            "log(1 + degree)",
            Unit::Real,
            Box::new(|i| ends(&|e| (graph.degree(i.pages()[e]) as f64).ln_1p())),
        ),
        (
            "neighbours removed",
            Unit::Count,
            Box::new(|i| ends(&|e| i.removals[e].neighbours.len() as f64)),
        ),
        (
            "frontmatter keys removed",
            Unit::Count,
            Box::new(|i| ends(&|e| i.removals[e].keys.len() as f64)),
        ),
        (
            "blocks removed",
            Unit::Count,
            Box::new(|i| ends(&|e| i.removals[e].blocks.len() as f64)),
        ),
        (
            "units removed",
            Unit::Count,
            Box::new(|i| ends(&|e| i.removals[e].units.len() as f64)),
        ),
        (
            "tokens removed",
            Unit::Count,
            Box::new(|i| {
                ends(&|e| {
                    let units = &i.removals[e].units;
                    f64::from(drawn.gap_texts.tokens_in(i.pages()[e], units))
                })
            }),
        ),
        (
            "units in the body",
            Unit::Count,
            Box::new(|i| ends(&|e| texts.page(i.pages()[e]).units().len() as f64)),
        ),
        (
            "units naming the other page, before hiding",
            Unit::Count,
            Box::new(|i| ends(&|e| texts.page(i.pages()[e]).naming(i.pages()[1 - e]).len() as f64)),
        ),
        (
            "share that loses text",
            Unit::Share,
            Box::new(|i| share(!i.loses_no_text())),
        ),
        (
            "share within one domain",
            Unit::Share,
            Box::new(|i| share(corpus.pages[i.a].domain == corpus.pages[i.b].domain)),
        ),
        (
            "share with one tool",
            Unit::Share,
            Box::new(|i| share(corpus.pages[i.a].tool == corpus.pages[i.b].tool)),
        ),
        (
            "share derivable by the wide rule",
            Unit::Share,
            Box::new(|i| share(i.wide)),
        ),
    ];
    let items = &drawn.matching.items;
    let moments = |linked: bool, of: &dyn Fn(&Item) -> f64| {
        let chosen = items.iter().filter(|i| i.linked == linked);
        let values: Vec<f64> = chosen.map(of).collect();
        let n = values.len() as f64;
        let mean = values.iter().sum::<f64>() / n.max(1.0);
        let squares: f64 = values.iter().map(|x| (x - mean).powi(2)).sum();
        (mean, squares / (n - 1.0).max(1.0))
    };
    let mut rows: Vec<BalanceRow> = figures
        .iter()
        .map(|(what, unit, of)| {
            let ((one, var_one), (two, var_two)) = (moments(true, of), moments(false, of));
            let spread = ((var_one + var_two) / 2.0).sqrt();
            let pairs = drawn.matching.pairs();
            let means = [one, two].map(|mean| mean_to_show(mean, pairs, *unit));
            let shown = spread > 0.0 && means.iter().all(Option::is_some);
            BalanceRow {
                what,
                means,
                standardised_difference: shown.then(|| (one - two) / spread),
            }
        })
        .collect();
    // Section 5 defines this one over ends, not items.
    rows[0].standardised_difference = drawn.matching.degree_difference(graph);
    rows
}

fn form_name(form: Form) -> &'static str {
    match form {
        Form::Title => "name: title",
        Form::Alias => "name: alias",
        Form::Slug => "name: slug",
        Form::Wikilink => "name: wikilink with another label",
        Form::Abbreviation => "name: abbreviation",
        Form::Hyphenated => "name: hyphenated",
        Form::Plural => "name: plural",
        Form::Spelling => "name: UK/US spelling",
        Form::Broken => "name: broken across a line",
    }
}

/// Items planted and caught over all seeds. If fewer could be planted than were
/// asked for, their number is one of the corpus, and the total over the seeds
/// must not tell that it is 1 to 4.
fn plants(wanted: usize, planted: usize, planted_in_all: usize, caught: usize) -> [Count; 2] {
    if planted < wanted && is_small(planted) {
        [Count::HeldBack; 2]
    } else {
        [Count::new(planted_in_all), Count::new(caught)]
    }
}

impl LeakReport {
    fn new(leaks: &Leaks, failures: &[Failure]) -> Self {
        let balance = leaks.balance_plants.iter().map(|row| EveryOne {
            plant: "balance: one more unit".into(),
            wanted: row.wanted,
            counts: plants(row.wanted, row.planted, row.planted_in_all, row.caught),
            must: true,
        });
        let names = leaks.name_plants.iter().map(|row| EveryOne {
            plant: form_name(row.form).into(),
            wanted: row.wanted,
            counts: plants(row.wanted, row.planted, row.planted_in_all, row.caught),
            must: true,
        });
        let blind = leaks.blind_plants.iter().map(|row| EveryOne {
            plant: match row.plant {
                Blind::Misspelling => "blind: one-letter misspelling".into(),
                Blind::Paraphrase => "blind: paraphrase".into(),
            },
            wanted: row.wanted,
            counts: plants(row.wanted, row.planted, row.planted_in_all, row.caught),
            must: false,
        });
        let hits = [
            (HitKind::Folded, "without_case"),
            (HitKind::Cased, "with_case"),
            (HitKind::Wikilink, "wikilink"),
        ];
        let hit = |kind| leaks.residue.hits.get(&kind).copied().unwrap_or(0);
        Self {
            balance: ExactBalance {
                pairs: Count::new(leaks.balance.pairs),
                mismatches: Count::new(leaks.balance.mismatches.len()),
                passes: leaks.balance.passes(),
            },
            gap_classifier: GapCheck::new(&leaks.gap),
            name_search: NameSearch {
                hits: hits
                    .map(|(kind, name)| (name, Count::new(hit(kind))))
                    .into(),
                other_case: Count::new(leaks.residue.other_case),
                plurals_not_undone: Count::new(leaks.plurals_not_undone),
                still_naming: Count::new(leaks.still_naming),
                passes: leaks.residue.is_clean() && leaks.still_naming == 0,
            },
            plants_by_item: balance.chain(names).chain(blind).collect(),
            plants_in_gaps: leaks.gap_plants.clone(),
            failures: failures.to_vec(),
        }
    }
}

impl GapCheck {
    fn new(gap: &Result<gapclf::Report, gapclf::Error>) -> Self {
        let report = gap.as_ref().ok();
        Self {
            auc: report.map(|r| Estimate {
                value: r.auc,
                interval: Interval {
                    lower: r.interval.lower,
                    upper: r.interval.upper,
                },
            }),
            // An error names an item or its pages by number at most.
            error: gap.as_ref().err().map(ToString::to_string),
            limit: LIMIT,
            steps: report.map_or_else(Vec::new, |r| r.fit.steps.clone()),
            passes: report.is_some_and(|r| r.passes),
        }
    }
}

/// Hold back shares of the top `K` that stand for 1 to 4 linked pairs, with the
/// gains that would give them away.
fn hide_few_at_the_top(top: &mut [Top]) {
    // A tied group at the cut counts in part.
    let few = |share: f64, k: usize| {
        let pairs = share * k as f64;
        pairs > 0.0 && pairs < 5.0 - 1e-9
    };
    let hidden: Vec<bool> = top
        .iter()
        .map(|t| t.share.is_none_or(|e| few(e.value, TOP_K)))
        .collect();
    let baseline = top
        .iter()
        .zip(&hidden)
        .any(|(t, h)| *h && t.method == BASELINE);
    for (one, hidden) in top.iter_mut().zip(hidden) {
        if hidden {
            one.share = None;
        }
        if hidden || baseline {
            one.gain = None;
        }
        for (&k, share) in &mut one.others {
            *share = share.filter(|&share| !few(share, k));
        }
    }
}

impl Public {
    pub(super) fn new(freeze: &Freeze, subject: &Subject, drawn: &Drawn<'_>) -> Self {
        Self {
            question: freeze.question.clone(),
            rehearsal: !subject.is_registered(),
            outcome: Outcome::Complete,
            freeze: freeze.clone(),
            freeze_digest: freeze.digest(),
            repetitions: [
                subject.design.replicates,
                subject.design.leaks.seeds,
                subject.design.shuffles.chains.chains,
            ],
            delta: DELTA,
            sample: sample(subject, drawn),
            balance: balance(drawn),
            leaks: None,
            content: None,
            results: None,
            subsets: Vec::new(),
            shuffles: None,
            left: Vec::new(),
            texts_embedded: None,
            vectors: None,
            prerequisite_cases: None,
            prerequisites: None,
            private_files: BTreeMap::new(),
        }
    }

    pub(super) fn add_leaks(&mut self, leaks: &Leaks, failures: &[Failure]) {
        self.leaks = Some(LeakReport::new(leaks, failures));
    }

    pub(super) fn add_results(&mut self, results: Results, shuffled: Shuffled) {
        let mut results = results;
        let matched = match self.sample.matched {
            Count::Is(n) => n,
            Count::HeldBack => unreachable!("the number of matches is always shown"),
        };
        // `PROTOCOL-debian.md` section 4 (7): what is left is told, nothing stops.
        self.left = results.left(shuffled.trace);
        self.subsets = results
            .subsets
            .iter()
            .map(|(subset, matches, found)| {
                let relation = subset.strip_prefix("relation ");
                let matches = relation
                    .and_then(|key| self.sample.relations.get(key))
                    .map_or_else(|| Count::part(*matches, matched), |counts| counts[2]);
                SubsetReport {
                    subset: subset.clone(),
                    matches,
                    // An AUC is a fraction, and its denominator is a matter of the
                    // size.
                    results: found.clone().filter(|_| matches != Count::HeldBack),
                }
            })
            .collect();
        for tool in &mut results.held_out {
            if let Count::Is(matches) = tool.matches {
                tool.matches = Count::part(matches, matched);
            }
            if tool.matches == Count::HeldBack {
                tool.gain.clear();
            }
        }
        hide_few_at_the_top(&mut results.top);
        self.results = Some(results);
        self.shuffles = Some(shuffled);
    }

    pub(super) fn add_private_file(&mut self, name: &str, text: &str) {
        let digest = hex(&Sha256::digest(text.as_bytes()));
        self.private_files.insert(name.to_owned(), digest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_with_very_many_blocks_has_no_row_of_its_own() {
        let pooled = pool_blocks([(0, 90), (7, 6), (8, 4), (57, 2)].into());
        let expected = [("0", 90), ("7", 6), ("8 or more", 6)];
        assert_eq!(pooled, expected.map(|(k, n)| (k.to_owned(), n)).into());
    }

    #[test]
    fn a_mean_that_stands_for_a_few_is_not_shown() {
        let shown = |count: usize, unit| mean_to_show(count as f64 / 600.0, 600, unit).is_some();
        for few in 1..5 {
            assert!(!shown(few, Unit::Share) && !shown(600 - few, Unit::Share));
            // Over two ends the sum is twice the mean.
            assert!(mean_to_show(few as f64 / 1_200.0, 600, Unit::Count).is_none());
            assert!(shown(few, Unit::Real));
        }
        for enough in [0, 5, 300, 595, 600] {
            assert!(shown(enough, Unit::Share) && shown(enough, Unit::Count));
        }
    }

    #[test]
    fn a_share_of_the_top_that_stands_for_a_few_takes_its_gains_along() {
        let estimate = |value| Estimate {
            value,
            interval: Interval {
                lower: 0.0,
                upper: 1.0,
            },
        };
        let top = |share: f64| {
            [("NL", None), ("SN", Some(estimate(0.1)))].map(|(method, gain)| Top {
                method,
                share: Some(estimate(if method == BASELINE { share } else { 0.5 })),
                gain,
                others: [(50, Some(0.02)), (200, Some(0.5)), (500, Some(0.0))].into(),
            })
        };
        let mut shown = top(0.05);
        hide_few_at_the_top(&mut shown);
        assert!(shown[0].share.is_some() && shown[1].gain.is_some());
        let others: Vec<_> = shown[0].others.values().copied().collect();
        assert_eq!(others, [None, Some(0.5), Some(0.0)]);
        let mut hidden = top(0.04);
        hide_few_at_the_top(&mut hidden);
        assert!(hidden[0].share.is_none());
        // The gain and the other share would give it.
        assert!(hidden[1].share.is_some() && hidden[1].gain.is_none());
    }
}
