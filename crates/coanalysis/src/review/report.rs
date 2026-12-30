//! The result and its public report (`PROTOCOL-BLIND-REVIEW.md` sections 8 to 10).
//!
//! Labels are made from exact figures. What is printed is less: a count of 1 to 4,
//! or one that would give such a count away, is held back by the rules of
//! [`crate::run::Count`]; shares that stand for one are left out; and every figure
//! has two decimals.

use std::fmt::Write as _;

use serde::Serialize;

use super::draw::{Counts, Key};
use super::freeze::{Decisions, ReviewFreeze};
use super::leak::{Checks, LIMIT};
use super::measure::{
    Agreement, Estimate, Judged, Label, Resampled, FEWEST_RIGHT, LEAST_AC1, LEAST_KNOWN,
    LEAST_SHARED, MOST_MISSING, MOST_RANDOM,
};
use super::verdict::{Answer, Filled, Outcome};
use super::{Arm, Error};
use crate::run::{is_small, that_add_up, Count};
use crate::seeds::Seeds;
use crate::stats::Interval;
use visionclaw_candidate::SYNTHETIC_LABEL;

/// What the result is made from.
pub struct Input<'a> {
    /// The freeze.
    pub freeze: &'a ReviewFreeze,
    /// Whether the corpus is made up.
    pub synthetic: bool,
    /// Bootstrap replicates.
    pub replicates: usize,
    /// Figures of the draw.
    pub counts: Counts,
    /// The checks before the review.
    pub checks: &'a Checks,
    /// The key.
    pub key: &'a [Key],
    /// The answers of each reviewer, in order.
    pub filled: &'a [Filled],
    /// The seeds of the review.
    pub seeds: &'a Seeds,
}

/// Why no method gets a label but "undecided" (section 9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Problem {
    /// A reviewer called too few of the recorded links right.
    KnownRefused,
    /// A reviewer called too many of the random pairs right.
    RandomAccepted,
    /// The reviewers agree too little.
    Disagreement,
    /// Too few candidates were called right by either to judge agreement.
    TooFewRight,
    /// Too many verdicts are missing in some arm.
    Missing,
}

impl Problem {
    /// As the report prints it.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::KnownRefused => "a reviewer called too few of the recorded links right",
            Self::RandomAccepted => "a reviewer called too many of the random pairs right",
            Self::Disagreement => "the reviewers agree too little",
            Self::TooFewRight => "too few candidates were called right to judge agreement",
            Self::Missing => "too many verdicts are missing",
        }
    }
}

/// What follows from a result (section 10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Next {
    /// Some method holds up.
    MayGoOn,
    /// None holds up, and not all fail.
    NothingShown,
    /// Every method fails.
    Stops,
    /// The review cannot be relied on.
    NoAnswer,
}

impl Next {
    fn text(self) -> &'static str {
        match self {
            Self::MayGoOn => "work on missing links may go on.",
            Self::NothingShown => {
                "no method holds up, so work on missing links rests. Only the owner can take it up \
                 again, with a dated entry that says why."
            }
            Self::Stops => "every method fails, so work on missing links stops.",
            Self::NoAnswer => {
                "the question is not answered. It is not asked again on this snapshot; the owner \
                 decides whether another registration is worth reviewers' time."
            }
        }
    }
}

/// A figure as printed: a value, or nothing where it would give a count away.
type Figure = Option<f64>;

/// One method.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Method {
    /// Its name.
    pub method: &'static str,
    /// The label.
    pub label: Label,
    /// The gain over the simplest method.
    pub over_simplest: Printed,
    /// The gain over random pairs.
    pub over_random: Printed,
}

/// An estimate as printed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Printed {
    /// The value.
    pub value: Figure,
    /// Its interval.
    pub interval: Interval,
}

/// One arm.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArmRow {
    /// Its name.
    pub arm: &'static str,
    /// Its items. A pair that two methods propose counts in both.
    pub items: usize,
    /// Items by outcome, in the order of [`Outcome::ALL`].
    pub outcomes: Vec<Count>,
    /// The share that counts as valid, with a 95% interval.
    pub valid: Printed,
    /// Verdicts by answer, in the order of [`Answer::ALL`]; the missing ones last.
    pub answers: Vec<Count>,
    /// Open chains among the items, and how many of them are valid.
    pub chains: [Count; 2],
}

/// The public report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The label of made-up data.
    pub synthetic: Option<&'static str>,
    /// The freeze.
    pub freeze: ReviewFreeze,
    /// Its digest.
    pub freeze_digest: String,
    /// Items in the list.
    pub items: usize,
    /// Figures of the draw, as printed.
    pub draw: Vec<(&'static str, Count)>,
    /// The checks before the review.
    pub checks: Checks,
    /// Why the labels are withheld; empty if they are not.
    pub problems: Vec<Problem>,
    /// The methods.
    pub methods: Vec<Method>,
    /// The arms.
    pub arms: Vec<ArmRow>,
    /// Agreement on the methods' candidates. The number called right by either is
    /// printed by the rule for small counts.
    pub agreement: Option<PrintedAgreement>,
    /// Changes of mind.
    pub revisions: Count,
    /// What follows (section 10).
    pub next: Next,
}

/// [`Agreement`] as printed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PrintedAgreement {
    /// Candidates with two verdicts.
    pub items: Count,
    /// Called right by either.
    pub either: Count,
    /// Raw agreement.
    pub raw: Figure,
    /// AC1.
    pub ac1: Figure,
    /// Agreement on those called right by either.
    pub shared: Figure,
}

fn rounded(value: f64) -> f64 {
    // Adding 0 takes the sign from a zero.
    (value * 100.0).round() / 100.0 + 0.0
}

/// Whether a share of `count` in `whole` stands for 1 to 4 items, or leaves so few.
fn gives_away(count: usize, whole: usize) -> bool {
    is_small(count) || is_small(whole - count)
}

fn printed(estimate: Estimate, hide: bool) -> Printed {
    Printed {
        value: (!hide).then(|| rounded(estimate.value)),
        interval: Interval {
            lower: rounded(estimate.interval.lower),
            upper: rounded(estimate.interval.upper),
        },
    }
}

/// One item with its two answers.
struct Item<'a> {
    key: &'a Key,
    answers: [Option<Answer>; 2],
}

impl Item<'_> {
    fn is_of(&self, arm: Arm) -> bool {
        self.key.arms.contains(&arm)
    }

    fn outcome(&self) -> Outcome {
        Outcome::of(self.answers)
    }

    fn is_candidate(&self) -> bool {
        Arm::BY_METHOD.iter().any(|&arm| self.is_of(arm))
    }
}

/// The share of an arm's items that reviewer `at` called right; missing answers do
/// not count.
fn called_right(items: &[Item<'_>], at: u8, arm: Arm) -> Option<f64> {
    let answers: Vec<Answer> = items
        .iter()
        .filter(|item| item.is_of(arm))
        .flat_map(|item| item.key.reviewers.into_iter().zip(item.answers))
        .filter_map(|(reviewer, answer)| answer.filter(|_| reviewer == at))
        .collect();
    let right = answers.iter().filter(|a| a.is_right()).count();
    (!answers.is_empty()).then(|| right as f64 / answers.len() as f64)
}

fn problems(items: &[Item<'_>], reviewers: u8, agreement: Option<&Agreement>) -> Vec<Problem> {
    let mut found = Vec::new();
    let any = |test: &dyn Fn(u8) -> bool| (0..reviewers).any(test);
    if any(&|at| called_right(items, at, Arm::KnownTrue).is_none_or(|s| s < LEAST_KNOWN)) {
        found.push(Problem::KnownRefused);
    }
    if any(&|at| called_right(items, at, Arm::Random).is_none_or(|s| s > MOST_RANDOM)) {
        found.push(Problem::RandomAccepted);
    }
    match agreement {
        Some(a) if a.either >= FEWEST_RIGHT => {
            if a.ac1 < LEAST_AC1 || a.shared.is_none_or(|s| s < LEAST_SHARED) {
                found.push(Problem::Disagreement);
            }
        }
        _ => found.push(Problem::TooFewRight),
    }
    let missing = |arm: Arm| {
        let of: Vec<_> = items.iter().filter(|item| item.is_of(arm)).collect();
        let gone = of.iter().filter(|i| i.outcome() == Outcome::Missing);
        gone.count() as f64 > MOST_MISSING * of.len() as f64
    };
    if Arm::ALL.into_iter().any(missing) {
        found.push(Problem::Missing);
    }
    found
}

/// Make the result from the first verdicts.
///
/// # Errors
/// [`Error::Input`] if an arm is empty, or [`Error::Stats`].
pub fn make(input: &Input<'_>) -> Result<Report, Error> {
    let first: Vec<_> = input.filled.iter().map(Filled::first).collect();
    let items: Vec<Item<'_>> = input
        .key
        .iter()
        .map(|key| {
            let answer = |at: u8| Some(first[usize::from(at)].get(&key.number)?.answer);
            Item {
                key,
                answers: key.reviewers.map(answer),
            }
        })
        .collect();
    let decisions = &input.freeze.decisions;
    let is_valid = |item: &Item<'_>| item.outcome().is_valid(decisions.outside_sources);

    let verdicts: Vec<[bool; 2]> = items
        .iter()
        .filter(|item| item.is_candidate())
        .filter_map(|item| match item.answers {
            [Some(a), Some(b)] => Some([a.is_right(), b.is_right()]),
            _ => None,
        })
        .collect();
    let agreement = Agreement::of(&verdicts);
    let problems = problems(&items, decisions.reviewers, agreement.as_ref());

    let judged: Vec<Judged> = items
        .iter()
        .map(|item| Judged {
            pages: item.key.pages,
            arms: item.key.arms(),
            valid: is_valid(item),
        })
        .collect();
    let pages = input.counts.pages as u32;
    let drawn = Resampled::new(pages, &judged, input.seeds, input.replicates)
        .map_err(|_| Error::Input("an arm of the list is empty"))?;

    let count = |arm: Arm, test: &dyn Fn(&Item<'_>) -> bool| {
        items.iter().filter(|i| i.is_of(arm) && test(i)).count()
    };
    let hidden = |arm| gives_away(count(arm, &is_valid), count(arm, &|_| true));
    let margin = decisions.margin();
    let mut methods = Vec::new();
    for method in Arm::METHODS {
        let simplest = drawn.gain(method, Arm::Nl)?;
        let random = drawn.gain(method, Arm::Random)?;
        let label = if problems.is_empty() {
            Label::of(simplest.interval, random.interval, margin)
        } else {
            Label::Undecided
        };
        let hide = |other| hidden(method) || hidden(other);
        methods.push(Method {
            method: method.name(),
            label,
            over_simplest: printed(simplest, hide(Arm::Nl)),
            over_random: printed(random, hide(Arm::Random)),
        });
    }

    let mut arms = Vec::new();
    for arm in Arm::ALL {
        let outcomes = Outcome::ALL.map(|o| count(arm, &|i| i.outcome() == o));
        let mut answers: Vec<usize> = Answer::ALL
            .iter()
            .map(|&a| {
                let given = items.iter().filter(|i| i.is_of(arm));
                given
                    .flat_map(|i| i.answers)
                    .filter(|&x| x == Some(a))
                    .count()
            })
            .collect();
        let all = count(arm, &|_| true);
        answers.push(2 * all - answers.iter().sum::<usize>());
        // Two verdicts make one outcome, so a count of 6 verdicts can stand for 3
        // items. Where an outcome is held back, no verdict count is printed.
        let answers = if outcomes.iter().any(|&n| is_small(n)) {
            vec![Count::HeldBack; answers.len()]
        } else {
            that_add_up(&answers).0
        };
        let chains = count(arm, &|i| i.key.chain);
        let valid_chains = count(arm, &|i| i.key.chain && is_valid(i));
        // A valid chain is a chain and a valid item: neither whole may give it away.
        let valid_chains = if gives_away(chains, all)
            || is_small(count(arm, &is_valid).saturating_sub(valid_chains))
        {
            Count::HeldBack
        } else {
            Count::part(valid_chains, chains)
        };
        arms.push(ArmRow {
            arm: arm.name(),
            items: all,
            outcomes: that_add_up(&outcomes).0,
            valid: printed(drawn.share(arm)?, hidden(arm)),
            answers,
            chains: [Count::part(chains, all), valid_chains],
        });
    }
    let next = if !problems.is_empty() {
        Next::NoAnswer
    } else if methods.iter().all(|m| m.label == Label::Fails) {
        Next::Stops
    } else if methods.iter().any(|m| m.label == Label::HoldsUp) {
        Next::MayGoOn
    } else {
        Next::NothingShown
    };
    let c = &input.counts;
    let draw = vec![
        ("Public pages", Count::new(c.pages)),
        (
            "Pages with words enough to show",
            Count::part(c.usable_pages, c.pages),
        ),
        ("Pairs that the methods rank", Count::new(c.candidate_pairs)),
        (
            "Recorded links that could be drawn",
            Count::new(c.eligible_links),
        ),
        ("Pairs left out as seen before", Count::new(c.seen_before)),
        ("Matched pairs in the third check", Count::new(c.checked)),
    ];
    let revised = input.filled.iter().map(|f| f.revisions.len()).sum();
    Ok(Report {
        synthetic: input.synthetic.then_some(SYNTHETIC_LABEL),
        freeze: input.freeze.clone(),
        freeze_digest: input.freeze.digest(),
        items: items.len(),
        draw,
        checks: input.checks.clone(),
        problems,
        methods,
        arms,
        agreement: agreement.map(|a| print_agreement(&a)),
        revisions: Count::new(revised),
        next,
    })
}

fn print_agreement(a: &Agreement) -> PrintedAgreement {
    let differ = ((1.0 - a.raw) * a.items as f64).round() as usize;
    let hide = gives_away(differ, a.items) || gives_away(a.either, a.items);
    let hide_shared = hide || gives_away(a.either - differ, a.either);
    PrintedAgreement {
        items: Count::new(a.items),
        either: Count::part(a.either, a.items),
        raw: (!hide_shared).then(|| rounded(a.raw)),
        ac1: (!hide_shared).then(|| rounded(a.ac1)),
        shared: a.shared.filter(|_| !hide_shared).map(rounded),
    }
}

fn figure(value: Figure) -> String {
    value.map_or_else(|| "held back".to_owned(), |v| format!("{v:.2}"))
}

fn estimate(p: Printed) -> String {
    let Interval { lower, upper } = p.interval;
    format!("{} [{lower:.2}, {upper:.2}]", figure(p.value))
}

fn row(cells: impl IntoIterator<Item = String>) -> String {
    let cells: Vec<String> = cells.into_iter().collect();
    format!("| {} |\n", cells.join(" | "))
}

fn yes(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

impl Report {
    /// The label of a method.
    #[must_use]
    pub fn label(&self, arm: Arm) -> Option<Label> {
        let found = self.methods.iter().find(|m| m.method == arm.name())?;
        Some(found.label)
    }

    /// The report as Markdown.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut text = String::from("# Blind review of missing links: `coanalysis-blind-1`\n\n");
        if let Some(label) = self.synthetic {
            let _ = writeln!(text, "**{label}.**\n");
        }
        let Decisions {
            reviewers,
            owner_reviews,
            outside_sources,
            ..
        } = self.freeze.decisions;
        let margin = self.freeze.decisions.margin();
        let _ = write!(
            text,
            "People judged pairs of pages without knowing which method had proposed them. Rules: \
             `PROTOCOL-BLIND-REVIEW.md`. Nothing here passes a method under ADR-2276 point 3: \
             these are the simple methods that another one would have to beat.\n\n\
             Counts of 1 to 4 are printed as <5, and figures that would give such a count away are \
             held back. Every figure has two decimals; labels were made before rounding.\n\n\
             {} items; {reviewers} reviewers, two for each item; the owner {}; outside sources {}.\n\n\
             ## Labels (section 9)\n\n\
             Intervals at 98.75%; margin {margin:.2}.\n\n",
            self.items,
            if owner_reviews {
                "was one of them"
            } else {
                "was not one of them"
            },
            if outside_sources {
                "were allowed"
            } else {
                "were not allowed, so nothing is confirmed and \"valid\" is judgement alone"
            },
        );
        if !self.problems.is_empty() {
            text.push_str("**The review cannot be relied on, so no method gets a label:**\n\n");
            for problem in &self.problems {
                let _ = writeln!(text, "- {}", problem.text());
            }
            text.push('\n');
        }
        text.push_str("| Method | Gain over NL | Gain over random | Label |\n|---|---|---|---|\n");
        for m in &self.methods {
            text.push_str(&row([
                m.method.to_owned(),
                estimate(m.over_simplest),
                estimate(m.over_random),
                format!("**{}**", m.label.name()),
            ]));
        }
        let _ = write!(
            text,
            "\n**Stop rule (section 10):** {}\n\n",
            self.next.text()
        );
        self.arms_as_markdown(&mut text);
        self.rest_as_markdown(&mut text);
        text
    }

    fn arms_as_markdown(&self, text: &mut String) {
        text.push_str(
            "## Arms (section 8)\n\nA pair that two methods propose counts in both. The interval \
             of the valid share is at 95%.\n\n\
             | Arm | Items | Confirmed (D3) | Right, no source (D4) | Follows (D2) | Not valid | \
             Missing | Valid share |\n|---|---|---|---|---|---|---|---|\n",
        );
        for arm in &self.arms {
            let head = [arm.arm.to_owned(), arm.items.to_string()];
            let counts = arm.outcomes.iter().map(ToString::to_string);
            let share = [estimate(arm.valid)];
            text.push_str(&row(head.into_iter().chain(counts).chain(share)));
        }
        text.push_str(
            "\nVerdicts, two for each item:\n\n| Arm | Known elsewhere | Right, no source | \
             Follows | Same thing | Wrong | Cannot tell | Missing |\n|---|---|---|---|---|---|---|---|\n",
        );
        for arm in &self.arms {
            let counts = arm.answers.iter().map(ToString::to_string);
            text.push_str(&row([arm.arm.to_owned()].into_iter().chain(counts)));
        }
        text.push_str(
            "\nOpen chains, kind (e): items whose pages are of two domains and share a neighbour. \
             No label rests on them.\n\n| Arm | Open chains | Valid |\n|---|---|---|\n",
        );
        for arm in &self.arms {
            let counts = arm.chains.iter().map(ToString::to_string);
            text.push_str(&row([arm.arm.to_owned()].into_iter().chain(counts)));
        }
    }

    fn rest_as_markdown(&self, text: &mut String) {
        text.push_str("\n## Agreement (section 8)\n\n");
        if let Some(a) = &self.agreement {
            let _ = write!(
                text,
                "On the candidates of the five methods.\n\n| Figure | Value | Needed |\n|---|---|---|\n\
                 | Candidates with two verdicts | {} | – |\n\
                 | Called right by either | {} | {FEWEST_RIGHT} |\n\
                 | Raw agreement | {} | – |\n\
                 | Gwet's AC1 | {} | {LEAST_AC1:.2} |\n\
                 | Of those called right by either, by both | {} | {LEAST_SHARED:.2} |\n",
                a.items,
                a.either,
                figure(a.raw),
                figure(a.ac1),
                figure(a.shared),
            );
        }
        let checks = &self.checks;
        let number = |v: Option<f64>| v.map_or_else(|| "none".to_owned(), |v| format!("{v:.4}"));
        let _ = write!(
            text,
            "\nChanges of mind recorded, not used: {}.\n\n\
             ## Checks before the review (section 7)\n\n\
             | Check | Result | Passed |\n|---|---|---|\n\
             | Same page, same words | {} sides differ | {} |\n\
             | Names | {} sides name the other page | {} |\n\
             | Form and words | AUC {}, upper end {}; must be below {LIMIT:.2} | {} |\n\n\
             ## Draw (sections 3 to 5)\n\n| Figure | Count |\n|---|---|\n",
            self.revisions,
            checks.not_the_opening,
            yes(checks.not_the_opening == 0),
            checks.names,
            yes(checks.names == 0),
            number(checks.auc),
            number(checks.upper),
            yes(checks.upper.is_some_and(|u| u < LIMIT)),
        );
        for (what, count) in &self.draw {
            let _ = writeln!(text, "| {what} | {count} |");
        }
        let f = &self.freeze;
        let _ = write!(
            text,
            "\n## Freeze\n\n| Part | Value |\n|---|---|\n| Freeze digest | `{}` |\n\
             | Commit of the rules | `{}` |\n| Rules | `{}` |\n| Code | `{}` |\n| Snapshot | `{}` |\n",
            self.freeze_digest, f.rules_commit, f.rules, f.code, f.snapshot,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::verdict::Verdict;
    use super::super::QUESTION;
    use super::*;

    const EACH: usize = 40;

    /// Every arm with 40 items of its own; of the arm at `a` in [`Arm::ALL`] the
    /// first `right[a]` are called right by both, with a source.
    fn report(right: [usize; 7], decisions: Decisions, reviewers: u8) -> Report {
        let mut key = Vec::new();
        let mut filled: Vec<Filled> = (0..reviewers)
            .map(|at| Filled {
                format: QUESTION.into(),
                pack: String::new(),
                reviewer: super::super::pack::code(at),
                items: Vec::new(),
                verdicts: Vec::new(),
                revisions: Vec::new(),
            })
            .collect();
        for (a, arm) in Arm::ALL.into_iter().enumerate() {
            for i in 0..EACH {
                let number = key.len() + 1;
                let page = 2 * number as u32;
                key.push(Key {
                    number,
                    pages: [page, page + 1],
                    ids: [String::new(), String::new()],
                    arms: vec![arm],
                    chain: false,
                    reviewers: [0, 1],
                });
                for one in &mut filled {
                    one.verdicts.push(Verdict {
                        number,
                        answer: if i < right[a] {
                            Answer::KnownElsewhere
                        } else {
                            Answer::Wrong
                        },
                        source: "a book".into(),
                        consulted: true,
                        note: String::new(),
                        seconds: 1,
                        at: String::new(),
                    });
                }
            }
        }
        let freeze = ReviewFreeze::compute("made up", "rehearsal", &[], &decisions).unwrap();
        make(&Input {
            freeze: &freeze,
            synthetic: true,
            replicates: 999,
            counts: Counts {
                pages: 1_000,
                ..Counts::default()
            },
            checks: &Checks {
                not_the_opening: 0,
                names: 0,
                auc: Some(0.5),
                upper: Some(0.51),
            },
            key: &key,
            filled: &filled,
            seeds: &Seeds::rehearsal(),
        })
        .unwrap()
    }

    #[test]
    fn small_counts_and_what_gives_them_away_are_held_back() {
        for n in 0..=EACH {
            // SN has the count that is tried; NL and the controls have harmless ones.
            let made = report([n, 20, 20, 20, 10, 0, 40], Decisions::made_up(), 2);
            let small = (1..5).contains(&n) || (1..5).contains(&(EACH - n));
            let arm = &made.arms[0];
            assert_eq!(arm.valid.value.is_none(), small, "{n}");
            assert_eq!(made.methods[0].over_simplest.value.is_none(), small, "{n}");
            assert_eq!(made.methods[0].over_random.value.is_none(), small, "{n}");
            for counts in [&arm.outcomes, &arm.answers] {
                let shown: Vec<String> = counts.iter().map(ToString::to_string).collect();
                for count in 1..5 {
                    assert!(!shown.contains(&count.to_string()), "{n}: {shown:?}");
                }
                if small {
                    let numbers = shown
                        .iter()
                        .filter(|c| c.parse().is_ok_and(|n: usize| n > 0));
                    assert_eq!(numbers.count(), 0, "{n}: the rest gives it away: {shown:?}");
                }
            }
        }
    }

    #[test]
    fn labels_follow_the_rule_and_every_gate_stops_them() {
        let good = [32, 32, 32, 32, 4, 0, 36];
        let made = report(good, Decisions::made_up(), 2);
        assert_eq!(made.problems, []);
        assert_eq!(made.label(Arm::Sn), Some(Label::HoldsUp));
        assert_eq!(made.next, Next::MayGoOn);
        for (right, problem) in [
            ([32, 32, 32, 32, 4, 0, 19], Problem::KnownRefused),
            ([32, 32, 32, 32, 4, 9, 36], Problem::RandomAccepted),
            ([5, 5, 5, 5, 5, 0, 36], Problem::TooFewRight),
        ] {
            let made = report(right, Decisions::made_up(), 2);
            assert_eq!(made.problems, [problem]);
            assert!(made.methods.iter().all(|m| m.label == Label::Undecided));
            assert_eq!(made.next, Next::NoAnswer);
            assert!(made.markdown().contains(problem.text()));
        }
        // At the limits themselves the review counts.
        let made = report([32, 32, 32, 32, 4, 8, 20], Decisions::made_up(), 2);
        assert_eq!(made.problems, []);
        let made = report([0, 0, 0, 0, 40, 0, 36], Decisions::made_up(), 2);
        assert_eq!(made.next, Next::Stops);
        let same = report([20, 20, 20, 20, 20, 0, 36], Decisions::made_up(), 2);
        assert_eq!((same.problems.len(), same.next), (0, Next::NothingShown));
        assert!(made.markdown().contains(SYNTHETIC_LABEL));
    }

    #[test]
    fn a_reviewer_without_an_item_of_a_control_arm_is_no_yardstick() {
        // The third reviewer is on no team here.
        let decisions = Decisions {
            reviewers: 3,
            ..Decisions::made_up()
        };
        let made = report([32, 32, 32, 32, 4, 0, 36], decisions, 3);
        assert!(made.problems.contains(&Problem::KnownRefused));
    }
}
