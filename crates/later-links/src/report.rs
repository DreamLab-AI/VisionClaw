//! Labels and figures, from the scores and the key.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use coanalysis::stats::{Error, Interval, Level, REPLICATES};
use rand::Rng;
use rayon::prelude::*;
use serde::Serialize;

use crate::cases::{Answer, Question, Set};
use crate::score::{Listed, Scored, METHODS};
use crate::seeds::Seeds;

/// The smallest useful gain.
pub const USEFUL: f64 = 0.05;
/// How often check 1 swaps the true link.
const SWAPS: usize = 1_000;
/// How far check 1 may be from chance.
const CHANCE: f64 = 0.005;
/// What checks 2 and 3 must exceed.
const FOUND: f64 = 0.55;
const NL: usize = 0;
const TS: usize = 3;
const EM: usize = 4;

/// One case: its two ends as numbers and its A by method.
#[derive(Debug, Clone)]
struct Case {
    page: usize,
    truth: usize,
    a: [f64; 6],
}

/// A value with its interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Estimate {
    /// The value.
    pub value: f64,
    /// Its interval.
    pub interval: Interval,
}

/// The label of a gain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    /// Lower end above [`USEFUL`].
    Predicts,
    /// Upper end below [`USEFUL`].
    NoUsefulGain,
    /// Anything else.
    Undecided,
}

impl Label {
    fn of(gain: Interval) -> Self {
        if gain.lower > USEFUL {
            Self::Predicts
        } else if gain.upper < USEFUL {
            Self::NoUsefulGain
        } else {
            Self::Undecided
        }
    }
}

/// A of every method and its gains, over some cases.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Compared {
    /// Which cases.
    pub what: String,
    /// How many.
    pub cases: usize,
    /// Packages with a case, and packages needed.
    pub ends: [usize; 2],
    /// A, in the order of [`METHODS`].
    pub a: Vec<Estimate>,
    /// Gain over NL, from SN on.
    pub gain: Vec<Estimate>,
    /// A of EM less A of TS.
    pub meaning_over_text: Estimate,
}

/// One result of the family.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Primary {
    /// The method.
    pub method: &'static str,
    /// Its label.
    pub label: Label,
    /// The mark *may rest on migrations*.
    pub may_rest_on_migrations: bool,
    /// The mark *may only know the section*.
    pub may_only_know_the_section: bool,
}

/// One check.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    /// What it asks.
    pub what: String,
    /// What was measured.
    pub measured: String,
    /// Whether it passes.
    pub passes: bool,
}

/// The checks that need no look at the result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Checks(pub Vec<Check>);

impl Checks {
    /// Whether all pass.
    #[must_use]
    pub fn pass(&self) -> bool {
        self.0.iter().all(|c| c.passes)
    }
}

/// The whole result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The family's cases, at 99.17%.
    pub main: Compared,
    /// Labels and marks.
    pub primary: Vec<Primary>,
    /// Whether EM is *better*, *worse* or neither.
    pub meaning: &'static str,
    /// Everything else, at 95%.
    pub secondary: Vec<Compared>,
    /// Share of the new needs among the first ten, by method, with an interval.
    pub listed: Vec<Estimate>,
    /// Mean number of packages that could be suggested.
    pub allowed: f64,
}

/// The chance that member `at` scores above another, ties half, by method.
fn above(scores: &[[f64; 6]], at: usize) -> [f64; 6] {
    let mut a = [0.0; 6];
    for (m, a) in a.iter_mut().enumerate() {
        let mine = scores[at][m];
        for (_, other) in scores.iter().enumerate().filter(|(n, _)| *n != at) {
            *a += if mine > other[m] {
                1.0
            } else if mine == other[m] {
                0.5
            } else {
                0.0
            };
        }
        *a /= (scores.len() - 1) as f64;
    }
    a
}

/// Scores and answers put together.
pub struct Results<'a> {
    questions: &'a [Question],
    scored: &'a [Scored],
    answers: HashMap<(Set, usize), &'a Answer>,
    seeds: &'a Seeds,
}

impl<'a> Results<'a> {
    /// Put them together.
    ///
    /// # Panics
    /// If the scores are not those of the questions, in their order.
    #[must_use]
    pub fn new(
        questions: &'a [Question],
        scored: &'a [Scored],
        answers: &'a [Answer],
        seeds: &'a Seeds,
    ) -> Self {
        assert_eq!(questions.len(), scored.len(), "a score for every question");
        for (q, s) in questions.iter().zip(scored) {
            assert!(
                (q.set, q.id, &q.members) == (s.set, s.id, &s.members),
                "in one order"
            );
        }
        let answers = answers.iter().map(|a| ((a.set, a.id), a)).collect();
        Self {
            questions,
            scored,
            answers,
            seeds,
        }
    }

    fn cases(&self, set: Set, keep: impl Fn(&Answer) -> bool) -> Vec<Case> {
        let mut numbers: HashMap<&str, usize> = HashMap::new();
        let mut number = |name: &'a str| {
            let next = numbers.len();
            *numbers.entry(name).or_insert(next)
        };
        let mut out = Vec::new();
        for (q, s) in self
            .questions
            .iter()
            .zip(self.scored)
            .filter(|(q, _)| q.set == set)
        {
            let answer = self.answers[&(set, q.id)];
            if keep(answer) {
                let at = q.members.iter().position(|m| *m == answer.truth);
                out.push(Case {
                    page: number(&q.page),
                    truth: number(&answer.truth),
                    a: above(&s.scores, at.expect("the truth is a member")),
                });
            }
        }
        out
    }

    /// Weighted means over the cases, the packages at both ends drawn independently.
    fn bootstrap<const K: usize>(
        &self,
        ends: &[(usize, usize)],
        values: &[[f64; K]],
        level: Level,
    ) -> Result<[Estimate; K], Error> {
        assert!(!ends.is_empty(), "no case to draw");
        let index = |side: &dyn Fn(&(usize, usize)) -> usize| -> (Vec<usize>, usize) {
            let mut numbers = BTreeMap::new();
            let found = ends.iter().map(side).map(|p| {
                let next = numbers.len();
                *numbers.entry(p).or_insert(next)
            });
            let found = found.collect();
            (found, numbers.len())
        };
        let (pages, page_count) = index(&|e| e.0);
        let (truths, truth_count) = index(&|e| e.1);
        let draws: Vec<[f64; K]> = (0..REPLICATES)
            .into_par_iter()
            .map(|r| {
                let mut rng = self.seeds.indexed("bootstrap", r as u64);
                // Drawn again if no case is left, which only a tiny sample can do.
                loop {
                    let mut draw = |count: usize| {
                        let mut times = vec![0_u32; count];
                        for _ in 0..count {
                            times[rng.gen_range(0..count as u32) as usize] += 1;
                        }
                        times
                    };
                    let (by_page, by_truth) = (draw(page_count), draw(truth_count));
                    let (mut sum, mut total) = ([0.0; K], 0.0);
                    for (n, value) in values.iter().enumerate() {
                        let weight = f64::from(by_page[pages[n]] * by_truth[truths[n]]);
                        total += weight;
                        sum.iter_mut()
                            .zip(value)
                            .for_each(|(s, v)| *s += weight * v);
                    }
                    if total > 0.0 {
                        return sum.map(|s| s / total);
                    }
                }
            })
            .collect();
        let mut out = [None; K];
        for (k, slot) in out.iter_mut().enumerate() {
            let column: Vec<f64> = draws.iter().map(|d| d[k]).collect();
            *slot = Some(Estimate {
                value: values.iter().map(|v| v[k]).sum::<f64>() / values.len() as f64,
                interval: Interval::from_replicates(&column, level)?,
            });
        }
        Ok(out.map(|e| e.expect("every column is filled")))
    }

    fn compare(&self, what: &str, cases: &[Case], level: Level) -> Result<Compared, Error> {
        let ends: Vec<(usize, usize)> = cases.iter().map(|c| (c.page, c.truth)).collect();
        // A of six methods, five gains, and EM − TS, on the same draws.
        let values: Vec<[f64; 12]> = cases
            .iter()
            .map(|c| {
                std::array::from_fn(|k| match k {
                    0..=5 => c.a[k],
                    6..=10 => c.a[k - 5] - c.a[NL],
                    _ => c.a[EM] - c.a[TS],
                })
            })
            .collect();
        let all = self.bootstrap(&ends, &values, level)?;
        let distinct =
            |side: fn(&Case) -> usize| cases.iter().map(side).collect::<BTreeSet<_>>().len();
        Ok(Compared {
            what: what.to_owned(),
            cases: cases.len(),
            ends: [distinct(|c| c.page), distinct(|c| c.truth)],
            a: all[..6].to_vec(),
            gain: all[6..11].to_vec(),
            meaning_over_text: all[11],
        })
    }

    /// Checks 1 to 3. They tell nothing of the main result: check 1 forgets which member
    /// was the true link.
    ///
    /// # Errors
    /// If an interval cannot be made.
    pub fn checks(&self) -> Result<Checks, Error> {
        let main: Vec<&Scored> = self.scored.iter().filter(|s| s.set == Set::Main).collect();
        let sums: Vec<[f64; 6]> = (0..SWAPS)
            .into_par_iter()
            .map(|r| {
                let mut rng = self.seeds.indexed("swaps", r as u64);
                let mut sum = [0.0; 6];
                for s in &main {
                    let at = rng.gen_range(0..s.members.len() as u32) as usize;
                    sum.iter_mut()
                        .zip(above(&s.scores, at))
                        .for_each(|(s, a)| *s += a);
                }
                sum.map(|s| s / main.len() as f64)
            })
            .collect();
        let mut checks = Vec::new();
        for (m, method) in METHODS.iter().enumerate() {
            let mean = sums.iter().map(|s| s[m]).sum::<f64>() / SWAPS as f64;
            checks.push(Check {
                what: format!("1. Nothing to find: {method}, A within {CHANCE} of 0.5"),
                measured: format!("{mean:.4}"),
                passes: (mean - 0.5).abs() <= CHANCE,
            });
        }
        for (set, name, methods) in [
            (Set::KnownNeed, "2. A known need", &[1, 5][..]),
            (Set::Halves, "3. The other half", &[2, 3, 4]),
        ] {
            let cases = self.cases(set, |_| true);
            let found = self.compare(name, &cases, Level::SECONDARY)?;
            for &m in methods {
                let Estimate { value, interval } = found.a[m];
                checks.push(Check {
                    what: format!("{name}: {}, lower end above {FOUND}", METHODS[m]),
                    measured: format!("{value:.4} [{:.4}, {:.4}]", interval.lower, interval.upper),
                    passes: interval.lower > FOUND,
                });
            }
        }
        Ok(Checks(checks))
    }

    /// The result.
    ///
    /// # Errors
    /// If an interval cannot be made.
    ///
    /// # Panics
    /// If a package with a case has no list.
    pub fn report(&self, lists: &[Listed]) -> Result<Report, Error> {
        let family = Level::try_new(1, 120)?;
        let all = self.cases(Set::Main, |_| true);
        let main = self.compare("New needs", &all, family)?;
        let steady = self.cases(Set::Main, |a| !a.dropped_a_need);
        let steady = self.compare("Packages that dropped no need", &steady, family)?;
        let section = self.cases(Set::Section, |_| true);
        let section = self.compare("Controls from the same section", &section, family)?;
        let primary: Vec<Primary> = (0..5)
            .map(|g| {
                let label = Label::of(main.gain[g].interval);
                let marked = |among: &Compared| {
                    label == Label::Predicts && among.gain[g].interval.lower <= 0.0
                };
                Primary {
                    method: METHODS[g + 1],
                    label,
                    may_rest_on_migrations: marked(&steady),
                    may_only_know_the_section: marked(&section),
                }
            })
            .collect();
        let over = main.meaning_over_text.interval;
        let meaning = if over.lower > 0.0 {
            "better"
        } else if over.upper < 0.0 {
            "worse"
        } else {
            "no clear difference"
        };
        let mut gained: HashMap<&str, usize> = HashMap::new();
        for answer in self.answers.values().filter(|a| a.set == Set::Main) {
            *gained.entry(&answer.truth).or_insert(0) += 1;
        }
        let mut most: Vec<(usize, &str)> = gained.iter().map(|(b, n)| (*n, *b)).collect();
        most.sort_unstable_by(|x, y| y.0.cmp(&x.0).then(x.1.cmp(y.1)));
        most.truncate(10);
        let most: BTreeSet<&str> = most.into_iter().map(|(_, b)| b).collect();
        let mut secondary = vec![steady, section];
        for (what, cases) in [
            (
                "Different maintainers",
                self.cases(Set::Main, |a| !a.same_maintainer),
            ),
            (
                "Without the ten most gained",
                self.cases(Set::Main, |a| !most.contains(a.truth.as_str())),
            ),
            (
                "New recommendations and suggestions",
                self.cases(Set::Soft, |_| true),
            ),
        ] {
            if !cases.is_empty() {
                secondary.push(self.compare(what, &cases, Level::SECONDARY)?);
            }
        }
        let by_page: HashMap<&str, &Listed> = lists.iter().map(|l| (l.page.as_str(), l)).collect();
        let hits: Vec<[f64; 6]> = self
            .questions
            .iter()
            .filter(|q| q.set == Set::Main)
            .map(|q| {
                let truth = &self.answers[&(Set::Main, q.id)].truth;
                let list = by_page[q.page.as_str()];
                std::array::from_fn(|m| f64::from(u8::from(list.first[m].contains(truth))))
            })
            .collect();
        let ends: Vec<(usize, usize)> = all.iter().map(|c| (c.page, c.truth)).collect();
        Ok(Report {
            primary,
            meaning,
            secondary,
            listed: self.bootstrap(&ends, &hits, Level::SECONDARY)?.to_vec(),
            allowed: lists.iter().map(|l| l.allowed as f64).sum::<f64>() / lists.len() as f64,
            main,
        })
    }
}

fn estimate(e: &Estimate) -> String {
    format!(
        "{:+.3} [{:+.3}, {:+.3}]",
        e.value, e.interval.lower, e.interval.upper
    )
}

impl Checks {
    /// As a table.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = String::from("| Check | Measured | Passes |\n|---|---|---|\n");
        for c in &self.0 {
            let passes = if c.passes { "yes" } else { "**no**" };
            let _ = writeln!(out, "| {} | {} | {passes} |", c.what, c.measured);
        }
        out
    }
}

impl Report {
    /// As Markdown.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = String::from("## Result\n\n");
        let m = &self.main;
        let _ = writeln!(
            out,
            "{} new needs of {} packages for {} others. A of NL, popularity alone: {:.3}. Intervals 99.17%.\n",
            m.cases, m.ends[0], m.ends[1], m.a[NL].value
        );
        out.push_str(
            "| Method | A | Gain over popularity | Label | Mark |\n|---|---|---|---|---|\n",
        );
        for (g, p) in self.primary.iter().enumerate() {
            let label = match p.label {
                Label::Predicts => "predicts",
                Label::NoUsefulGain => "no useful gain",
                Label::Undecided => "undecided",
            };
            let mark = match (p.may_rest_on_migrations, p.may_only_know_the_section) {
                (false, false) => "none",
                (true, false) => "may rest on migrations",
                (false, true) => "may only know the section",
                (true, true) => "may rest on migrations; may only know the section",
            };
            let _ = writeln!(
                out,
                "| {} | {:.3} | {} | **{label}** | {mark} |",
                p.method,
                m.a[g + 1].value,
                estimate(&m.gain[g])
            );
        }
        let _ = writeln!(
            out,
            "\nEM against TS: {}: **{}**.\n\n## Deciding nothing\n",
            estimate(&m.meaning_over_text),
            self.meaning
        );
        out.push_str("Gains over popularity. The first two rows have 99.17% intervals and decide the marks; the others 95%.\n\n| Cases | Number | A of NL | SN | KW | TS | EM | footing | EM − TS |\n|---|---|---|---|---|---|---|---|---|\n");
        for c in &self.secondary {
            let gains: Vec<String> = c.gain.iter().map(estimate).collect();
            let _ = writeln!(
                out,
                "| {} | {} | {:.3} | {} | {} |",
                c.what,
                c.cases,
                c.a[NL].value,
                gains.join(" | "),
                estimate(&c.meaning_over_text)
            );
        }
        let _ = writeln!(
            out,
            "\nShare of the new needs in the first ten of all packages that could be suggested, {:.0} on average, 95%:\n\n| Method | In the first ten |\n|---|---|",
            self.allowed
        );
        for (method, e) in METHODS.iter().zip(&self.listed) {
            let [v, l, u] = [e.value, e.interval.lower, e.interval.upper].map(|x| 100.0 * x);
            let _ = writeln!(out, "| {method} | {v:.1}% [{l:.1}, {u:.1}] |");
        }
        out
    }
}
