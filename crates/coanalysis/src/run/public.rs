//! The public report (`PROTOCOL.md` section 15): aggregates only.
//!
//! Nothing here can hold a page's name, title or text. Its only words from the
//! corpus are the vocabulary's relation keys, which the census published. Domains
//! and tools are numbered by falling number of pages.

use std::collections::BTreeMap;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Count, Drawn, Freeze, Subject};
use crate::eligible::{Exclusion, LinkGraph};
use crate::gapclf::{self, LIMIT};
use crate::hex;
use crate::leaks::content::ContentRow;
use crate::leaks::{Blind, Failure, Form, GapRow, Leaks};
use crate::linksonly::Shuffled;
use crate::matching::{Item, Rejection};
use crate::residue::HitKind;
use crate::scores::{Estimate, Results, Subset};
use crate::stats::{Interval, DELTA};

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
    pub unmatched_by_blocks: BTreeMap<usize, Count>,
    /// Ends of unmatched pairs by `floor(log2 degree)`.
    pub unmatched_by_degree_band: BTreeMap<u32, Count>,
}

/// One row of the balance table, over the ends of linked and of unlinked pairs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BalanceRow {
    /// What is compared.
    pub what: &'static str,
    /// Its mean on linked and on unlinked pairs.
    pub means: [f64; 2],
    /// Difference of the means over the root of the mean variance; `None` if
    /// nothing varies.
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
    /// Items planted, over all seeds.
    pub planted: Count,
    /// Items caught.
    pub caught: Count,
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

/// What the stop rule of section 2 says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stop {
    /// Methods left as *recovers* or *undecided* after the marks.
    pub left: Vec<&'static str>,
    /// Whether work on missing links stops before blind review.
    pub stops: bool,
}

/// The whole public report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Public {
    /// The fixed string `coanalysis-1`.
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
    /// The stop rule.
    pub stop: Option<Stop>,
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
        Count::new(items.filter(|i| i.linked == linked && i.wide).count())
    };
    SampleReport {
        pages: Count::new(corpus.pages.len()),
        linked_pairs: Count::new(drawn.ground.graph().edges().len()),
        excluded: drawn
            .eligible
            .counts()
            .into_iter()
            .map(|(reason, count)| (exclusion(reason), Count::new(count)))
            .collect(),
        roots_not_found: Count::new(drawn.ground.unresolved_roots()),
        eligible: Count::new(drawn.eligible.pairs.len()),
        matched: Count::new(matching.pairs()),
        unmatched: Count::new(matching.unmatched.len()),
        reserved: Count::new(matching.reserved.len()),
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
            .map(|(key, counts)| (key, counts.map(Count::new)))
            .collect(),
        unmatched_by_relation: unmatched
            .by_relation
            .into_iter()
            .map(|(r, count)| (key(r), Count::new(count)))
            .collect(),
        unmatched_by_domain: unmatched
            .by_domain
            .into_iter()
            .map(|(domain, count)| (domains[&domain], Count::new(count)))
            .collect(),
        unmatched_by_blocks: unmatched
            .by_blocks
            .into_iter()
            .map(|(blocks, count)| (blocks, Count::new(count)))
            .collect(),
        unmatched_by_degree_band: unmatched
            .by_degree_band
            .into_iter()
            .map(|(band, count)| (band, Count::new(count)))
            .collect(),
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
    let figures: Vec<(&'static str, Figure<'_>)> = vec![
        (
            "log(1 + degree)",
            Box::new(|i| ends(&|e| (graph.degree(i.pages()[e]) as f64).ln_1p())),
        ),
        (
            "neighbours removed",
            Box::new(|i| ends(&|e| i.removals[e].neighbours.len() as f64)),
        ),
        (
            "frontmatter keys removed",
            Box::new(|i| ends(&|e| i.removals[e].keys.len() as f64)),
        ),
        (
            "blocks removed",
            Box::new(|i| ends(&|e| i.removals[e].blocks.len() as f64)),
        ),
        (
            "units removed",
            Box::new(|i| ends(&|e| i.removals[e].units.len() as f64)),
        ),
        (
            "tokens removed",
            Box::new(|i| {
                ends(&|e| {
                    let units = &i.removals[e].units;
                    f64::from(drawn.gap_texts.tokens_in(i.pages()[e], units))
                })
            }),
        ),
        (
            "units in the body",
            Box::new(|i| ends(&|e| texts.page(i.pages()[e]).units().len() as f64)),
        ),
        (
            "units naming the other page, before hiding",
            Box::new(|i| ends(&|e| texts.page(i.pages()[e]).naming(i.pages()[1 - e]).len() as f64)),
        ),
        (
            "share that loses text",
            Box::new(|i| share(!i.loses_no_text())),
        ),
        (
            "share within one domain",
            Box::new(|i| share(corpus.pages[i.a].domain == corpus.pages[i.b].domain)),
        ),
        (
            "share with one tool",
            Box::new(|i| share(corpus.pages[i.a].tool == corpus.pages[i.b].tool)),
        ),
        (
            "share derivable by the wide rule",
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
        .map(|(what, of)| {
            let ((one, var_one), (two, var_two)) = (moments(true, of), moments(false, of));
            let spread = ((var_one + var_two) / 2.0).sqrt();
            BalanceRow {
                what,
                means: [one, two],
                standardised_difference: (spread > 0.0).then(|| (one - two) / spread),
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

impl LeakReport {
    fn new(leaks: &Leaks, failures: &[Failure]) -> Self {
        let balance = leaks.balance_plants.iter().map(|row| EveryOne {
            plant: "balance: one more unit".into(),
            wanted: row.wanted,
            planted: Count::new(row.planted_in_all),
            caught: Count::new(row.caught),
            must: true,
        });
        let names = leaks.name_plants.iter().map(|row| EveryOne {
            plant: form_name(row.form).into(),
            wanted: row.wanted,
            planted: Count::new(row.planted_in_all),
            caught: Count::new(row.caught),
            must: true,
        });
        let blind = leaks.blind_plants.iter().map(|row| EveryOne {
            plant: match row.plant {
                Blind::Misspelling => "blind: one-letter misspelling".into(),
                Blind::Paraphrase => "blind: paraphrase".into(),
            },
            wanted: row.wanted,
            planted: Count::new(row.planted_in_all),
            caught: Count::new(row.caught),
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
            // An error names items by number at most.
            error: gap.as_ref().err().map(ToString::to_string),
            limit: LIMIT,
            steps: report.map_or_else(Vec::new, |r| r.fit.steps.clone()),
            passes: report.is_some_and(|r| r.passes),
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
            stop: None,
            private_files: BTreeMap::new(),
        }
    }

    pub(super) fn add_leaks(&mut self, leaks: &Leaks, failures: &[Failure]) {
        self.leaks = Some(LeakReport::new(leaks, failures));
    }

    pub(super) fn add_results(&mut self, results: Results, shuffled: Shuffled) {
        let left = results.left(shuffled.trace);
        self.stop = Some(Stop {
            stops: left.is_empty(),
            left,
        });
        self.subsets = results
            .subsets
            .iter()
            .map(|(subset, matches, found)| SubsetReport {
                subset: subset.clone(),
                matches: Count::new(*matches),
                results: found.clone(),
            })
            .collect();
        self.results = Some(results);
        self.shuffles = Some(shuffled);
    }

    pub(super) fn add_private_file(&mut self, name: &str, text: &str) {
        let digest = hex(&Sha256::digest(text.as_bytes()));
        self.private_files.insert(name.to_owned(), digest);
    }
}
