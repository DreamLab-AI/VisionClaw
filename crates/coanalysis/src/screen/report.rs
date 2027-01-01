//! The result and its public report (`PROTOCOL-MODEL-SCREEN.md` sections 7 to 9).
//!
//! How many pairs a model said yes to names no page and is printed. Every figure of the
//! corpus or of the lists is a [`Count`], in the JSON as in the text: from 1 to 4 it is
//! held back, and so is any other that would give such a one away. A group of 1 to 4
//! pairs has no verdicts printed, as they would tell its size.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use super::calls::{Model, Pass, Reading};
use super::check::{Checks, Form};
use super::draw::{Counts, Key, Shown};
use super::flow::Readings;
use super::freeze::ScreenFreeze;
use super::measure::{count, gain, Gain, Judged, Label, MARGIN};
use super::{Arm, AUTHORS, HEADLINE};
use crate::run::{is_small, that_add_up, Count};
use visionclaw_candidate::SYNTHETIC_LABEL;

/// Each model must say yes this much more often to known links than to random pairs.
pub const LEAST_DIFFERENCE: f64 = 0.25;
/// At most this share of the random pairs may be counted right, by a yes of both models.
/// A pair counts only so, and so only what both let through can distort a gain.
pub const MOST_RANDOM: f64 = 0.25;
/// Each model must give at least this share of the pairs asked about again with the
/// sides swapped the same answer.
pub const LEAST_SAME: f64 = 0.80;
/// Largest share of unusable answers of a model, in any arm of a pass.
pub const MOST_UNUSABLE: f64 = 0.05;

/// The first lines of every report.
const WHAT_IT_IS: &str = "This is not the blind review of ADR-2276 and counts for none of its \
points: not point 3 (passing), 5 (share of false finds) or 8 (novelty). It cannot switch on the \
interface of ADR-2279. \"Supported\" means that two models of one maker, reading the corpus alone, \
said yes and quoted it. It does not mean true, new or known elsewhere.";
/// The stop rule.
const STOP_RULE: &str = "The screen can only order what is worth a review by people. No result of \
it is quoted as a precision, a false-find rate or a pass. Whatever the labels say, nothing is \
promoted by it.";

/// What the result is made from.
pub struct Input<'a> {
    /// The freeze.
    pub freeze: &'a ScreenFreeze,
    /// Whether the corpus is made up.
    pub synthetic: bool,
    /// Figures of the draw.
    pub counts: &'a Counts,
    /// The checks before the first call.
    pub checks: &'a Checks,
    /// The pairs as shown.
    pub shown: &'a [Shown],
    /// The key.
    pub key: &'a [Key],
    /// What every call came to.
    pub readings: &'a Readings,
}

/// Why no method gets a label (section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Problem {
    /// A model says yes to known links hardly more often than to random pairs.
    Difference,
    /// Both models say yes to too many random pairs.
    RandomAccepted,
    /// A model changes its answer too often when asked again.
    NotTheSame,
    /// Too many answers of a model cannot be used.
    Unusable,
}

impl Problem {
    /// As printed.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::Difference => "known links are told from random pairs too seldom",
            Self::RandomAccepted => "too many random pairs are counted right by both models",
            Self::NotTheSame => "another answer to the same pair too often",
            Self::Unusable => "too many unusable answers",
        }
    }
}

/// The gates of one model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Gates {
    /// The model.
    pub model: Model,
    /// Its share of yes to known links.
    pub known: f64,
    /// Its share of yes to random pairs. No gate of its own.
    pub random: f64,
    /// Share of the pairs asked about again with the sides swapped that got the same
    /// usable answer.
    pub same: f64,
    /// The same for the pairs asked about again as they were. It is no gate: beside
    /// `same` it tells an effect of the order from chance.
    pub same_order: f64,
    /// The largest share of unusable answers in an arm of a pass.
    pub unusable: f64,
    /// What failed.
    pub problems: Vec<Problem>,
}

/// The gate that both models meet together.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Joint {
    /// Share of the random pairs that are counted right.
    pub random: f64,
    /// Whether it is at most [`MOST_RANDOM`].
    pub passed: bool,
}

/// Yes, and of how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Yes {
    /// Pairs with yes.
    pub yes: usize,
    /// Pairs asked about.
    pub of: usize,
}

impl std::fmt::Display for Yes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.of == 0 {
            return f.write_str("none");
        }
        let share = self.yes as f64 / self.of as f64;
        write!(f, "{} of {} ({share:.2})", self.yes, self.of)
    }
}

/// One method.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Method {
    /// Its arm.
    pub arm: Arm,
    /// Its label; nothing if a gate failed, or if it may only repeat text similarity:
    /// a label beside the mark would be read as a result.
    pub label: Option<Label>,
    /// The gain of supported pairs over NL and over random pairs.
    pub gains: [Gain; 2],
    /// The same for the yes of each model alone.
    pub alone: Vec<(Model, [Gain; 2])>,
    /// The gain over NL by titles alone.
    pub titles: Gain,
    /// The mark: it may only repeat text similarity. One rule for every method.
    pub may_repeat_similarity: bool,
}

/// One arm.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    /// The arm.
    pub arm: Arm,
    /// Supported pairs: both models say yes.
    pub supported: Yes,
    /// Yes of each model.
    pub each: Vec<(Model, Yes)>,
    /// Supported by title alone.
    pub titles: Yes,
    /// Supported among pairs from which hiding took text, and among the others; nothing
    /// if either group is of 1 to 4 pairs.
    pub cut: Option<[Yes; 2]>,
    /// Unusable answers of either model with the texts: failed, malformed, and with a
    /// quote that is not there.
    pub unusable: [usize; 3],
}

/// Yes to the pairs asked about again: at first, with the sides swapped, in the same
/// order, and in the second wording.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Repeat {
    /// The model.
    pub model: Model,
    /// The arm.
    pub arm: Arm,
    /// The four counts; nothing if the number of pairs is not printed, as they would
    /// narrow it.
    pub yes: Option<[usize; 4]>,
    /// How many pairs of the arm were asked about again. As many are drawn from each
    /// arm, and readers know how many. If some that were drawn from another arm are in
    /// this one too, it is held back: it would say of how many shared pairs they are.
    pub pairs: Count,
}

/// How a list was filled, as published.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct List {
    /// The arm.
    pub arm: Arm,
    /// The place of its last pair in the order of the arm.
    pub last: Count,
    /// Pairs passed over: excluded, seen before, capped, too short, with markup, naming
    /// the other.
    pub passed_over: Vec<Count>,
    /// Pairs shared with each arm, in the order of [`Arm::ALL`].
    pub shared: Vec<Count>,
}

/// What was shown of an arm, as published: a [`Form`] whose counts are held back.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Look {
    /// The arm.
    pub arm: Arm,
    /// Mean words shown of a page.
    pub words: f64,
    /// Mean words of a title.
    pub title_words: f64,
    /// Mean text similarity of its pairs, by the unedited pages.
    pub similarity: f64,
    /// Pairs in which hiding took text from a page.
    pub cut: Count,
    /// Pairs whose pages have one domain.
    pub same_domain: Count,
    /// Most pairs that hold one page.
    pub most_on_a_page: Count,
    /// How far words, lines and words of the titles tell its pairs from the others.
    pub apart: [f64; 3],
}

/// `value` with so many decimals: more of them could give a count away.
fn rounded(value: f64, decimals: i32) -> f64 {
    let scale = 10f64.powi(decimals);
    (value * scale).round() / scale
}

impl Look {
    fn of(form: &Form, similarity: f64, pairs: usize) -> Self {
        Self {
            arm: form.arm,
            words: rounded(form.words, 0),
            title_words: rounded(form.title_words, 1),
            similarity: rounded(similarity, 3),
            cut: Count::part(form.cut, pairs),
            same_domain: Count::part(form.same_domain, pairs),
            most_on_a_page: Count::new(form.most_on_a_page),
            apart: form.apart.map(|area| rounded(area, 2)),
        }
    }
}

/// The public report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Always true.
    pub models_only: bool,
    /// [`HEADLINE`].
    pub headline: &'static str,
    /// [`AUTHORS`].
    pub authors: &'static str,
    /// The question.
    pub question: String,
    /// Whether the corpus is made up.
    pub synthetic: bool,
    /// The freeze.
    pub freeze: ScreenFreeze,
    /// Its digest.
    pub freeze_digest: String,
    /// The gates of each model.
    pub gates: Vec<Gates>,
    /// The gate of both together.
    pub joint: Joint,
    /// The methods.
    pub methods: Vec<Method>,
    /// The arms.
    pub arms: Vec<Row>,
    /// The pairs asked about again.
    pub repeats: Vec<Repeat>,
    /// Supported in the lower and upper half of text similarity, within random pairs
    /// and within known links.
    pub slope: Vec<(Arm, [Yes; 2])>,
    /// The lists.
    pub lists: Vec<List>,
    /// Public pages and candidate pairs. How many links there were to draw from and how
    /// many pairs were seen before is not said: beside the report of the recovery test
    /// it could tell how many pairs of the private list are not of that test.
    pub corpus: [Count; 2],
    /// What was shown, by arm. Each check of section 6 found nothing, or no model was
    /// asked.
    pub shown: Vec<Look>,
}

/// A share that is meant to be exactly at a limit must not miss it by rounding.
fn below(value: f64, limit: f64) -> bool {
    value < limit - 1e-9
}

struct Table<'a>(&'a Input<'a>);

impl Table<'_> {
    fn reading(&self, model: Model, pass: Pass, pair: usize) -> Option<Reading> {
        self.0.readings.get(&(model, pass, pair)).copied()
    }

    fn says_yes(&self, model: Model, pass: Pass, pair: usize) -> bool {
        self.reading(model, pass, pair).is_some_and(Reading::is_yes)
    }

    fn supported(&self, pass: Pass, pair: usize) -> bool {
        Model::ALL.iter().all(|&m| self.says_yes(m, pass, pair))
    }

    /// The pairs of a pass with an outcome each.
    fn judged(&self, pass: Pass, yes: impl Fn(usize) -> bool) -> Vec<Judged> {
        let asked = |key: &&Key| self.reading(Model::Opus, pass, key.number).is_some();
        let items = self.0.key.iter().filter(asked);
        items
            .map(|key| Judged {
                pages: key.pages,
                arms: key.arms(),
                yes: yes(key.number),
            })
            .collect()
    }

    fn gates(&self, model: Model) -> Gates {
        let items = self.judged(Pass::Full, |pair| self.says_yes(model, Pass::Full, pair));
        let share = |arm| {
            let (yes, all) = count(&items, arm);
            yes as f64 / all.max(1) as f64
        };
        let (known, random) = (share(Arm::KnownTrue), share(Arm::Random));
        let again: Vec<&Key> = self.0.key.iter().filter(|key| key.repeated).collect();
        let same = |pass| {
            let is = |key: &&&Key| {
                let of = |pass| self.reading(model, pass, key.number);
                let first = of(Pass::Full).filter(|r| r.is_usable());
                first.is_some() && first == of(pass)
            };
            again.iter().filter(is).count() as f64 / again.len().max(1) as f64
        };
        let (same, same_order) = (same(Pass::Again), same(Pass::SameOrder));
        let mut unusable: f64 = 0.0;
        for pass in [Pass::Full, Pass::Titles] {
            for arm in Arm::ALL {
                let of: Vec<Reading> = self
                    .0
                    .key
                    .iter()
                    .filter(|key| key.arms.contains(&arm))
                    .filter_map(|key| self.reading(model, pass, key.number))
                    .collect();
                let bad = of.iter().filter(|r| !r.is_usable()).count();
                unusable = unusable.max(bad as f64 / of.len().max(1) as f64);
            }
        }
        let problems = [
            (below(known - random, LEAST_DIFFERENCE), Problem::Difference),
            (below(same, LEAST_SAME), Problem::NotTheSame),
            (below(MOST_UNUSABLE, unusable), Problem::Unusable),
        ];
        Gates {
            model,
            known,
            random,
            same,
            same_order,
            unusable,
            problems: problems
                .into_iter()
                .filter_map(|(failed, problem)| failed.then_some(problem))
                .collect(),
        }
    }

    fn joint(&self) -> Joint {
        let (yes, all) = count(
            &self.judged(Pass::Full, |pair| self.supported(Pass::Full, pair)),
            Arm::Random,
        );
        let random = yes as f64 / all.max(1) as f64;
        Joint {
            random,
            passed: !below(MOST_RANDOM, random),
        }
    }

    fn method(&self, arm: Arm, may_label: bool) -> Method {
        let gains = |items: &[Judged]| [Arm::Nl, Arm::Random].map(|other| gain(items, arm, other));
        let both = gains(&self.judged(Pass::Full, |pair| self.supported(Pass::Full, pair)));
        let alone: Vec<_> = Model::ALL
            .iter()
            .map(|&model| {
                let yes = |pair| self.says_yes(model, Pass::Full, pair);
                (model, gains(&self.judged(Pass::Full, yes)))
            })
            .collect();
        let by_titles = |pair| self.supported(Pass::Titles, pair);
        let titles = gain(&self.judged(Pass::Titles, by_titles), arm, Arm::Nl);
        let marked = titles.lower <= 0.0;
        let each: Vec<[Gain; 2]> = alone.iter().map(|(_, gains)| *gains).collect();
        Method {
            arm,
            label: (may_label && !marked).then(|| Label::of(both, &each)),
            gains: both,
            alone,
            titles,
            may_repeat_similarity: marked,
        }
    }

    fn yes(&self, keys: &[&Key], says: impl Fn(usize) -> bool) -> Yes {
        Yes {
            yes: keys.iter().filter(|key| says(key.number)).count(),
            of: keys.len(),
        }
    }

    fn of(&self, arm: Arm) -> Vec<&Key> {
        let keys = self.0.key.iter();
        keys.filter(|key| key.arms.contains(&arm)).collect()
    }

    fn row(&self, arm: Arm) -> Row {
        let of = self.of(arm);
        let full = |pair| self.supported(Pass::Full, pair);
        let (cut, whole): (Vec<&Key>, Vec<&Key>) = of.iter().partition(|key| {
            let pair = &self.0.shown[key.number - 1];
            pair.a.cut + pair.b.cut > 0
        });
        let unusable = [Reading::Failed, Reading::Malformed, Reading::QuoteNotFound].map(|bad| {
            let is = |model, key: &&&Key| self.reading(model, Pass::Full, key.number) == Some(bad);
            let count = |&model: &Model| of.iter().filter(|key| is(model, key)).count();
            Model::ALL.iter().map(count).sum()
        });
        Row {
            arm,
            supported: self.yes(&of, full),
            each: Model::ALL
                .map(|m| (m, self.yes(&of, |pair| self.says_yes(m, Pass::Full, pair))))
                .to_vec(),
            titles: self.yes(&of, |pair| self.supported(Pass::Titles, pair)),
            cut: (!is_small(cut.len()) && !is_small(whole.len()))
                .then(|| [self.yes(&cut, full), self.yes(&whole, full)]),
            unusable,
        }
    }

    fn repeat(&self, model: Model, arm: Arm) -> Repeat {
        let of: Vec<&Key> = self.of(arm).into_iter().filter(|k| k.repeated).collect();
        let yes = |pass| self.yes(&of, |pair| self.says_yes(model, pass, pair)).yes;
        // As many are drawn from each arm; the rest came with other arms.
        let all = self.0.key.iter().filter(|key| key.repeated).count();
        let drawn = all / Arm::ALL.len();
        // Also if 5 or more came with others: beside the pairs shared with each arm the
        // sum could tell a `<5` among those.
        let pairs = if of.len() == drawn {
            Count::new(drawn)
        } else {
            Count::HeldBack
        };
        Repeat {
            model,
            arm,
            yes: pairs
                .is_printed()
                .then(|| [Pass::Full, Pass::Again, Pass::SameOrder, Pass::Reworded].map(yes)),
            pairs,
        }
    }

    fn look(&self, form: &Form) -> Look {
        let of = self.of(form.arm);
        let sum: f64 = of.iter().map(|key| key.similarity).sum();
        Look::of(form, sum / of.len().max(1) as f64, of.len())
    }

    fn slope(&self, arm: Arm) -> [Yes; 2] {
        let mut of = self.of(arm);
        of.sort_by(|a, b| {
            let by_score = a.similarity.total_cmp(&b.similarity);
            by_score.then(a.number.cmp(&b.number))
        });
        let (low, high) = of.split_at(of.len() / 2);
        [low, high].map(|half| self.yes(half, |pair| self.supported(Pass::Full, pair)))
    }

    fn list(&self, arm: Arm) -> List {
        let counts = &self.0.counts.arms;
        let filled = counts.iter().find(|(of, _)| *of == arm);
        let filled = filled.map(|(_, filled)| *filled).unwrap_or_default();
        let passed = [
            filled.excluded,
            filled.seen,
            filled.capped,
            filled.short,
            filled.markup,
            filled.named,
        ];
        // The size of an arm is known, so its last place gives the sum away.
        let (passed_over, sum_may_stand) = that_add_up(&passed);
        let shared = Arm::ALL.map(|other| {
            let both = self
                .of(arm)
                .iter()
                .filter(|k| k.arms.contains(&other))
                .count();
            Count::part(both, self.of(arm).len())
        });
        List {
            arm,
            last: if sum_may_stand {
                Count::new(filled.last)
            } else {
                Count::HeldBack
            },
            passed_over,
            shared: shared.to_vec(),
        }
    }
}

/// Work out the report.
#[must_use]
pub fn make(input: &Input<'_>) -> Report {
    let table = Table(input);
    let gates = Model::ALL.map(|model| table.gates(model)).to_vec();
    let joint = table.joint();
    let may_label = joint.passed && gates.iter().all(|gates| gates.problems.is_empty());
    let counts = input.counts;
    let repeats = Model::ALL
        .iter()
        .flat_map(|&model| Arm::ALL.map(|arm| (model, arm)))
        .map(|(model, arm)| table.repeat(model, arm));
    Report {
        models_only: true,
        headline: HEADLINE,
        authors: AUTHORS,
        question: input.freeze.question.clone(),
        synthetic: input.synthetic,
        freeze: input.freeze.clone(),
        freeze_digest: input.freeze.digest(),
        gates,
        joint,
        methods: Arm::METHODS
            .map(|arm| table.method(arm, may_label))
            .to_vec(),
        arms: Arm::ALL.map(|arm| table.row(arm)).to_vec(),
        repeats: repeats.collect(),
        slope: [Arm::Random, Arm::KnownTrue]
            .map(|arm| (arm, table.slope(arm)))
            .to_vec(),
        lists: Arm::ALL.map(|arm| table.list(arm)).to_vec(),
        corpus: [counts.pages, counts.candidate_pairs].map(Count::new),
        shown: input.checks.forms.iter().map(|f| table.look(f)).collect(),
    }
}

fn name(model: Model) -> &'static str {
    match model {
        Model::Opus => "Opus",
        Model::Sonnet => "Sonnet",
    }
}

fn gain_text(gain: &Gain) -> String {
    format!("{:+.2} (from {:+.2})", gain.value, gain.lower)
}

impl Report {
    /// The label of a method.
    #[must_use]
    pub fn label(&self, arm: Arm) -> Option<Label> {
        self.methods.iter().find(|m| m.arm == arm)?.label
    }

    /// What failed, for either model or for both together.
    #[must_use]
    pub fn problems(&self) -> Vec<Problem> {
        let mut all: Vec<_> = self.gates.iter().flat_map(|g| g.problems.clone()).collect();
        if !self.joint.passed {
            all.push(Problem::RandomAccepted);
        }
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The report as Markdown.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = format!("# {HEADLINE}\n\n");
        let mut line = |text: String| {
            let _ = writeln!(out, "{text}\n");
        };
        if self.synthetic {
            line(format!(
                "**{SYNTHETIC_LABEL}**: made-up pages, not the corpus."
            ));
        }
        line(format!("**{HEADLINE}** {WHAT_IT_IS}"));
        line(STOP_RULE.to_owned());
        line(format!("**Who made this.** {AUTHORS}"));
        line(format!(
            "Question `{}`. Rules, terms and limits: `PROTOCOL-MODEL-SCREEN.md`. Freeze `{}`.",
            self.question, self.freeze_digest
        ));
        line("## Gates".to_owned());
        line(self.gates_table());
        let failed = self.problems();
        if failed.is_empty() {
            line("## Result".to_owned());
            line(self.figures());
        } else {
            let why: Vec<&str> = failed.iter().map(|p| p.text()).collect();
            line(format!(
                "## Result\n\n**No label is given: {}.** The screen says nothing about any method.",
                why.join("; ")
            ));
        }
        line("## Lists".to_owned());
        line(self.lists_text());
        line("## What was shown".to_owned());
        line(self.shown_text());
        line("## Freeze".to_owned());
        line(self.freeze_text());
        if !failed.is_empty() {
            line("## Appendix: not reliable, a gate failed".to_owned());
            line(self.figures());
        }
        out.trim_end().to_owned() + "\n"
    }

    fn gates_table(&self) -> String {
        let mut out = format!(
            "| Model | Yes to known links | Yes to random pairs (no gate) | Difference, at least \
             {LEAST_DIFFERENCE:.2} | Same answer with the sides swapped, at least {LEAST_SAME:.2} \
             | Same answer in the same order (no gate) | Most unusable in an arm, at most \
             {MOST_UNUSABLE:.2} | Passed |\n|---|---|---|---|---|---|---|---|"
        );
        for gates in &self.gates {
            let _ = write!(
                out,
                "\n| {} | {:.2} | {:.2} | {:+.2} | {:.2} | {:.2} | {:.2} | {} |",
                name(gates.model),
                gates.known,
                gates.random,
                gates.known - gates.random,
                gates.same,
                gates.same_order,
                gates.unusable,
                if gates.problems.is_empty() {
                    "yes"
                } else {
                    "no"
                }
            );
        }
        let _ = write!(
            out,
            "\n\nRandom pairs counted right, by a yes of both models: {:.2}, at most \
             {MOST_RANDOM:.2}. Passed: {}.",
            self.joint.random,
            if self.joint.passed { "yes" } else { "no" }
        );
        out
    }

    fn figures(&self) -> String {
        let mut out = format!(
            "A gain is a difference of shares of supported pairs; in brackets its lower end \
             (one-sided 98.33%, pairs of one page counted together). The minimum gain is \
             {MARGIN:.2}. SN is the main comparison, as it reads links only. No method is free of \
             the models' liking for similar texts: one that shows no gain by titles alone has only \
             the mark for it, and no label.\n\n\
             | Method | Label or mark | Over NL | Over random | Opus alone | Sonnet alone | By \
             titles, over NL |\n|---|---|---|---|---|---|---|"
        );
        for method in &self.methods {
            let alone = |at: usize| {
                let [nl, random] = &method.alone[at].1;
                format!("{:+.2}, {:+.2}", nl.value, random.value)
            };
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} | {} | {} | {} |",
                method.arm.name(),
                match method.label {
                    Some(label) => label.text(),
                    None if method.may_repeat_similarity =>
                        "**may only repeat text similarity**: counts for no decision",
                    None => "none",
                },
                gain_text(&method.gains[0]),
                gain_text(&method.gains[1]),
                alone(0),
                alone(1),
                gain_text(&method.titles),
            );
        }
        out.push_str(
            "\n\n\"No direction shown\" is not evidence of no gain. Each share describes that list \
             of that length on this snapshot, and nothing below it.\n\n\
             | Arm | Supported | Opus yes | Sonnet yes | Supported by title | Supported, text \
             removed | Supported, none removed | Unusable: failed / malformed / quote not found |\n\
             |---|---|---|---|---|---|---|---|",
        );
        for row in &self.arms {
            let [failed, malformed, quote] = row.unusable;
            let held = || "held back".to_owned();
            let [cut, whole] = row
                .cut
                .map_or_else(|| [held(), held()], |both| both.map(|yes| yes.to_string()));
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} | {} | {cut} | {whole} | {failed} / {malformed} / {quote} |",
                row.arm.name(),
                row.supported,
                row.each[0].1,
                row.each[1].1,
                row.titles,
            );
        }
        out.push_str(
            "\n\nThe pairs asked about again, by yes at first / with the sides swapped / in the \
             same order / in the second wording. Only the swapped sides are a gate.\n\n| Arm | \
             Opus | Sonnet | Pairs |\n|---|---|---|---|",
        );
        let mut by_arm: BTreeMap<Arm, Vec<&Repeat>> = BTreeMap::new();
        for repeat in &self.repeats {
            by_arm.entry(repeat.arm).or_default().push(repeat);
        }
        for (arm, of) in by_arm {
            let yes = |r: &Repeat| {
                r.yes.map_or_else(
                    || Count::HeldBack.to_string(),
                    |yes| yes.map(|y| y.to_string()).join(" / "),
                )
            };
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} |",
                arm.name(),
                yes(of[0]),
                yes(of[1]),
                of[0].pairs
            );
        }
        out.push_str("\n\nSupported by text similarity, lower half and upper half:");
        for (arm, [low, high]) in &self.slope {
            let _ = write!(out, " {}: {low}, {high}.", arm.name());
        }
        out.push_str(
            " Within known links the recorded status is the same for all, so a rise there suggests \
             that the models follow similarity.",
        );
        out
    }

    fn lists_text(&self) -> String {
        let [pages, pairs] = self.corpus;
        let mut out = format!(
            "{pages} public pages, {pairs} candidate pairs.\n\n| Arm | Place of its last pair | \
             Excluded | Seen before | Page at its limit | Too few words | Markup in a text | Names \
             the other page |"
        );
        for arm in Arm::ALL {
            let _ = write!(out, " Shared with {} |", arm.name());
        }
        out.push_str("\n|---|---|---|---|---|---|---|---|");
        out.push_str(&"---|".repeat(Arm::ALL.len()));
        for list in &self.lists {
            let _ = write!(out, "\n| {} | {} |", list.arm.name(), list.last);
            for count in &list.passed_over {
                let _ = write!(out, " {count} |");
            }
            for (other, count) in Arm::ALL.iter().zip(&list.shared) {
                if *other == list.arm {
                    out.push_str(" – |");
                } else {
                    let _ = write!(out, " {count} |");
                }
            }
        }
        out
    }

    fn shown_text(&self) -> String {
        let mut out = "The last three columns say how far one figure alone tells the pairs of an \
                       arm from all others: 0.50 is not at all. The arms are not claimed to look \
                       alike.\n\n| Arm | Words of a page | Words of a title | Text similarity \
                       | Pairs that lost text | Pairs within one domain | Most pairs on a page | By \
                       words | By lines | By titles |\n|---|---|---|---|---|---|---|---|---|---|"
            .to_owned();
        for of in &self.shown {
            let _ = write!(
                out,
                "\n| {} | {:.0} | {:.1} | {:.3} | {} | {} | {} | {:.2} | {:.2} | {:.2} |",
                of.arm.name(),
                of.words,
                of.title_words,
                of.similarity,
                of.cut,
                of.same_domain,
                of.most_on_a_page,
                of.apart[0],
                of.apart[1],
                of.apart[2],
            );
        }
        out
    }

    fn freeze_text(&self) -> String {
        let freeze = &self.freeze;
        let seed = freeze.seed.as_ref().map_or_else(
            || "none: made-up data".to_owned(),
            |seed| {
                format!(
                    "commit `{}`, pushed {}, one of {} registering commits pushed to the branch \
                     by the freeze; drand quicknet round {}, value `{}`, signature checked",
                    seed.registered.commit,
                    seed.registered.pushed,
                    seed.registered.commits,
                    seed.beacon.round,
                    seed.beacon.randomness
                )
            },
        );
        format!(
            "* Seed: {seed}\n* Rules `{}`\n* Code `{}`\n* Snapshot `{}`\n* Pairs seen before, \
             salted digest: `{}`\n* Models: `{}`, each request in a context of its own; provider Anthropic; temperature not settable; program version {}\n* Flags: \
             `{}`",
            freeze.rules,
            freeze.code,
            freeze.snapshot,
            freeze.seen,
            freeze.context.models.join("`, `"),
            freeze.context.version,
            freeze.context.flags.join(" ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::draw::Filled;
    use super::super::runner::Context;
    use super::super::seen::Seen;
    use super::super::shown::Side;
    use super::super::Arms;
    use super::*;
    use crate::seeds::{ChaCha20Rng, Seeds};
    use rand::Rng;
    use serde_json::Value;

    const ARM: usize = 12;

    /// A screen of made-up figures, small ones among them.
    struct Made {
        shown: Vec<Shown>,
        key: Vec<Key>,
        counts: Counts,
        checks: Checks,
        readings: Readings,
    }

    /// `ARM` pairs in each arm, some of them in the next arm too, some with text cut.
    fn made(rng: &mut ChaCha20Rng, yes: impl Fn(&Key, Pass) -> bool) -> Made {
        let mut sets: Vec<Arms> = Vec::new();
        let mut open = 0;
        for arm in Arm::ALL {
            let shared = rng.gen_range(0..=6).min(open);
            let from = sets.len() - open;
            for set in &mut sets[from..from + shared] {
                *set = set.with(arm);
            }
            open = ARM - shared;
            sets.extend((0..open).map(|_| Arms::default().with(arm)));
        }
        let (lost, alike) = (rng.gen_range(0.0..0.6), rng.gen_range(0.4..1.0));
        let side = |domain: &str, cut| Side {
            title: "a title".into(),
            domain: domain.into(),
            text: "some words of a text".into(),
            cut,
        };
        let shown: Vec<Shown> = (1..=sets.len())
            .map(|number| Shown {
                number,
                a: side("x", usize::from(rng.gen::<f64>() < lost)),
                b: side(if rng.gen::<f64>() < alike { "x" } else { "y" }, 0),
            })
            .collect();
        let key: Vec<Key> = (sets.iter().enumerate())
            .map(|(at, set)| Key {
                number: at + 1,
                pages: [at as u32 / 3, 1_000 + at as u32],
                ids: ["p".into(), "q".into()],
                arms: Arm::ALL.into_iter().filter(|&arm| set.has(arm)).collect(),
                repeated: at % ARM < 2,
                similarity: rng.gen(),
            })
            .collect();
        let mut figure = || [0, 0, 1, 2, 3, 4, 5, 9, 40][rng.gen_range(0..9)];
        let arms = Arm::ALL.map(|arm| {
            let mut filled = Filled {
                last: 0,
                excluded: figure(),
                seen: figure(),
                capped: figure(),
                short: figure(),
                markup: figure(),
                named: figure(),
            };
            filled.last = ARM
                + filled.excluded
                + filled.seen
                + filled.capped
                + filled.short
                + filled.markup
                + filled.named;
            (arm, filled)
        });
        let mut readings = Readings::new();
        for of in &key {
            for model in Model::ALL {
                for pass in [Pass::Full, Pass::Titles].into_iter().chain(Pass::REPEATS) {
                    let reading = if yes(of, pass) {
                        Reading::Yes
                    } else {
                        Reading::No
                    };
                    readings.insert((model, pass, of.number), reading);
                }
            }
        }
        Made {
            checks: Checks {
                names: 0,
                markup: 0,
                too_long: 0,
                forms: super::super::check::forms(&shown, &key),
            },
            counts: Counts {
                pages: 9_000,
                candidate_pairs: 100_000,
                arms: arms.to_vec(),
            },
            shown,
            key,
            readings,
        }
    }

    impl Made {
        fn report(&self) -> Report {
            let freeze = ScreenFreeze::compute("s", &Seen::none(), &Context::none(), None);
            make(&Input {
                freeze: &freeze.unwrap(),
                synthetic: true,
                counts: &self.counts,
                checks: &self.checks,
                shown: &self.shown,
                key: &self.key,
                readings: &self.readings,
            })
        }
    }

    /// Whether a reader who knows that `parts` add up to `whole` learns that one of
    /// them is 1 to 4: it is printed, or it alone is missing. With more than one
    /// missing, `that_add_up` has a test of its own.
    fn gives_away(whole: &Value, parts: &[(Value, usize)]) -> bool {
        let printed_small = parts
            .iter()
            .any(|(v, _)| v.as_u64().is_some_and(|n| (1..5).contains(&n)));
        let missing: Vec<_> = parts.iter().filter(|(v, _)| !v.is_u64()).collect();
        printed_small || (whole.is_u64() && missing.len() == 1 && is_small(missing[0].1))
    }

    /// Every table of the report, in the JSON and in the text, against every sum that a
    /// reader can form from another table or from the rules.
    #[test]
    fn no_small_figure_of_a_list_can_be_read_or_worked_out() {
        let mut rng = Seeds::rehearsal().generator("screen/test/small");
        let (mut small, mut large) = (0, 0);
        // Rows of repeats: with none, 1 to 4, and more pairs that other arms brought.
        let mut brought = [0; 3];
        for round in 0..400 {
            let mut made = made(&mut rng, |key, _| round % 2 == 0 || key.number % 3 == 0);
            // The pairs to ask about again as they are really drawn, `each` from an arm.
            let each = [1, 5, 6][round % 3];
            let sets: Vec<Arms> = made.key.iter().map(Key::arms).collect();
            let seeds = Seeds::new(round as u64);
            let chosen = super::super::draw::repeated(&sets, each * Arm::ALL.len(), &seeds);
            let chosen = chosen.unwrap();
            for (at, key) in made.key.iter_mut().enumerate() {
                key.repeated = chosen.contains(&at);
            }
            let report = made.report();
            let json = serde_json::to_value(&report).unwrap();
            let unknown = Value::Null;
            let known = |n: usize| Value::from(n);
            for (at, arm) in Arm::ALL.into_iter().enumerate() {
                let of: Vec<&Key> = made.key.iter().filter(|k| k.arms.contains(&arm)).collect();
                assert_eq!(of.len(), ARM);
                let size = known(ARM);
                let lost = |k: &&&Key| made.shown[k.number - 1].a.cut > 0;
                let cut = of.iter().filter(lost).count();
                small += usize::from(is_small(cut));
                large += usize::from(!is_small(cut) && !is_small(ARM - cut));

                // Pairs that lost text: said in two tables.
                let look = &json["shown"][at];
                let row = &json["arms"][at];
                let groups = [&row["cut"][0]["of"], &row["cut"][1]["of"]];
                for (one, other) in [
                    (&look["cut"], &unknown),
                    (groups[0], groups[1]),
                    (&look["cut"], groups[1]),
                    (groups[0], &unknown),
                ] {
                    let parts = [(one.clone(), cut), (other.clone(), ARM - cut)];
                    assert!(!gives_away(&size, &parts), "{arm:?} {cut} {parts:?}");
                }
                if is_small(cut) || is_small(ARM - cut) {
                    assert!(
                        row["cut"].is_null(),
                        "no verdict on a group that is held back"
                    );
                }
                let shown = |k: &&&Key| {
                    let pair = &made.shown[k.number - 1];
                    pair.a.domain == pair.b.domain
                };
                let same = of.iter().filter(shown).count();
                let parts = [
                    (look["same_domain"].clone(), same),
                    (unknown.clone(), ARM - same),
                ];
                assert!(!gives_away(&size, &parts), "{parts:?}");

                // Pairs shared between arms.
                let list = &json["lists"][at];
                for (b, other) in Arm::ALL.into_iter().enumerate().filter(|&(b, _)| b != at) {
                    let both = of.iter().filter(|k| k.arms.contains(&other)).count();
                    let parts = [
                        (list["shared"][b].clone(), both),
                        (unknown.clone(), ARM - both),
                    ];
                    assert!(!gives_away(&size, &parts), "{parts:?}");
                }
                // Place of the last pair: the size of the arm and all that was passed over.
                let filled = made.counts.arms[at].1;
                let passed = [
                    filled.excluded,
                    filled.seen,
                    filled.capped,
                    filled.short,
                    filled.markup,
                    filled.named,
                ];
                let printed = list["passed_over"].as_array().unwrap().iter().cloned();
                let parts: Vec<_> = printed.zip(passed).collect();
                assert_eq!(parts.len(), passed.len());
                assert!(!gives_away(&list["last"], &parts), "{list}");

                // Pairs asked about again: `each`, which the rules say, and those that other
                // arms brought.
                let again = of.iter().filter(|k| k.repeated).count();
                let more = again - each;
                brought[usize::from(more > 0) + usize::from(more >= 5)] += 1;
                let cells = report
                    .markdown()
                    .split("The pairs asked about again")
                    .nth(1)
                    .and_then(|text| {
                        let start = format!("| {} |", arm.name());
                        let row = text.lines().find(|line| line.starts_with(&start))?;
                        Some(
                            row.split('|')
                                .map(|c| c.trim().to_owned())
                                .collect::<Vec<_>>(),
                        )
                    })
                    .unwrap();
                for (model, cell) in [at, at + Arm::ALL.len()].into_iter().zip(&cells[2..]) {
                    let repeat = &json["repeats"][model];
                    assert_eq!(repeat["arm"], json["arms"][at]["arm"]);
                    // So many pairs there are at least, by any figure of the row.
                    let yes = repeat["yes"].as_array().into_iter().flatten();
                    let in_text = cell.split(" / ").filter_map(|n| n.parse().ok());
                    let least = yes
                        .filter_map(Value::as_u64)
                        .chain(in_text)
                        .chain(repeat["pairs"].as_u64())
                        .max()
                        .unwrap_or(0) as usize;
                    // With a number held back or `<5` no other figure may bound it.
                    if !repeat["pairs"].is_u64() {
                        assert_eq!(least, 0, "{arm:?}: {again} of {each}: {repeat} {cell}");
                    }
                    // Each pair more is shared with another arm. If only so many can be,
                    // every `<5` among the shared ones must stay open.
                    for one in Arm::ALL.iter().filter(|&&other| other != arm) {
                        let with = |arm: &Arm| of.iter().filter(|k| k.arms.contains(arm)).count();
                        let others = Arm::ALL
                            .iter()
                            .filter(|&other| ![arm, *one].contains(other));
                        let most: usize = others
                            .map(with)
                            .map(|n| if is_small(n) { 4 } else { n })
                            .sum();
                        let bound = least.saturating_sub(each + most);
                        assert!(
                            !is_small(with(one)) || bound <= 1,
                            "{arm:?} {one:?}: {bound}"
                        );
                    }
                }
            }
            // Whatever else is a whole number from 1 to 4 must be a verdict.
            let mut found = Vec::new();
            whole_numbers(&json, "", &mut found);
            for (path, n) in found {
                let verdict = [".yes", ".unusable"].iter().any(|end| path.contains(end))
                    || path.starts_with(".freeze.");
                assert!(verdict || !is_small(n), "{path} is {n}");
            }
            // The text has the same figures: no cell of the tables of lists is 1 to 4.
            let text = report.markdown();
            let tables = text.split("## Lists").nth(1).unwrap();
            let tables = tables.split("## Freeze").next().unwrap();
            for cell in tables.split('|').map(str::trim) {
                assert!(!["1", "2", "3", "4"].contains(&cell), "{tables}");
            }
            let row = report.arms.iter().filter(|row| row.cut.is_none()).count();
            assert_eq!(
                text.matches("| held back | held back | 0 / 0 / 0 |")
                    .count(),
                row
            );
        }
        assert!(
            small > 100 && large > 100,
            "both cases were tried: {small}, {large}"
        );
        assert!(brought.iter().all(|&rows| rows > 50), "{brought:?}");
    }

    fn whole_numbers(value: &Value, path: &str, found: &mut Vec<(String, usize)>) {
        match value {
            Value::Object(parts) => {
                for (name, part) in parts {
                    whole_numbers(part, &format!("{path}.{name}"), found);
                }
            }
            Value::Array(parts) => {
                for part in parts {
                    whole_numbers(part, path, found);
                }
            }
            Value::Number(n) => found.extend(n.as_u64().map(|n| (path.to_owned(), n as usize))),
            _ => {}
        }
    }

    /// With the texts every pair of a method and every known link is supported.
    fn all_good(by_titles: bool) -> Report {
        let mut rng = Seeds::rehearsal().generator("screen/test/mark");
        made(&mut rng, |key, pass| {
            let good = key
                .arms
                .iter()
                .any(|arm| Arm::METHODS.contains(arm) || *arm == Arm::KnownTrue);
            let bad = key
                .arms
                .iter()
                .any(|arm| [Arm::Nl, Arm::Random].contains(arm));
            good && !bad && (by_titles || pass != Pass::Titles)
        })
        .report()
    }

    #[test]
    fn a_marked_method_shows_the_mark_and_no_label() {
        let report = all_good(false);
        assert_eq!(report.problems(), []);
        for method in &report.methods {
            assert!(
                method.may_repeat_similarity,
                "{:?}: one rule for all",
                method.arm
            );
            assert_eq!(method.label, None);
        }
        let text = report.markdown();
        for label in [
            Label::ClearsTheMinimum,
            Label::PointsUpward,
            Label::NoDirection,
        ] {
            assert!(!text.contains(label.text()), "{}", label.text());
        }
        assert_eq!(
            text.matches("**may only repeat text similarity**").count(),
            3
        );
        let unmarked = all_good(true);
        assert!(unmarked
            .methods
            .iter()
            .any(|m| m.label == Some(Label::ClearsTheMinimum)));
        assert!(!unmarked.markdown().contains("**may only repeat"));
    }

    /// Say `reading` to the first `n` random pairs that are no known links.
    fn accept(made: &mut Made, models: &[Model], n: usize) {
        let only =
            |key: &&Key| key.arms.contains(&Arm::Random) && !key.arms.contains(&Arm::KnownTrue);
        let pairs: Vec<usize> = made.key.iter().filter(only).map(|k| k.number).collect();
        assert!(pairs.len() >= n);
        for &pair in &pairs[..n] {
            for &model in models {
                for pass in [Pass::Full].into_iter().chain(Pass::REPEATS) {
                    made.readings.insert((model, pass, pair), Reading::Yes);
                }
            }
        }
    }

    fn only_known() -> Made {
        let mut rng = Seeds::rehearsal().generator("screen/test/joint");
        made(&mut rng, |key, _| {
            key.arms.contains(&Arm::KnownTrue) && !key.arms.contains(&Arm::Random)
        })
    }

    /// What one model alone lets through counts for nothing, so it fails no gate.
    #[test]
    fn random_pairs_fail_the_gate_only_if_both_models_accept_them() {
        let one = |n| {
            let mut made = only_known();
            for key in made.key.iter().filter(|k| k.arms.contains(&Arm::KnownTrue)) {
                // So that the difference of each model holds whatever is shared.
                if !key.arms.contains(&Arm::Random) {
                    assert!(made.readings[&(Model::Opus, Pass::Full, key.number)].is_yes());
                }
            }
            accept(&mut made, &[Model::Sonnet], n);
            made.report()
        };
        let both = |n| {
            let mut made = only_known();
            accept(&mut made, &Model::ALL, n);
            made.report()
        };
        let [lenient, at, over] = [one(4), both(3), both(4)];
        assert!(!lenient.problems().contains(&Problem::RandomAccepted));
        assert!(lenient.joint.random.abs() < 1e-9 && lenient.gates[1].random > MOST_RANDOM);
        assert!(at.joint.passed, "exactly at the limit");
        assert!(over.problems().contains(&Problem::RandomAccepted));
        assert!(over.methods.iter().all(|m| m.label.is_none()));
        assert!(over.markdown().contains("at most 0.25. Passed: no."));
    }

    #[test]
    fn only_the_swapped_order_is_a_gate() {
        for (pass, gate) in [
            (Pass::Again, true),
            (Pass::SameOrder, false),
            (Pass::Reworded, false),
        ] {
            let mut made = only_known();
            let repeated = made.key.iter().filter(|k| k.repeated).map(|k| k.number);
            for pair in repeated {
                let first = made.readings[&(Model::Opus, Pass::Full, pair)];
                let other = if first.is_yes() {
                    Reading::No
                } else {
                    Reading::Yes
                };
                made.readings.insert((Model::Opus, pass, pair), other);
            }
            let report = made.report();
            let failed = report.problems().contains(&Problem::NotTheSame);
            assert_eq!(failed, gate, "{pass:?}");
            let same = [report.gates[0].same, report.gates[0].same_order];
            let wanted = match pass {
                Pass::Again => [0.0, 1.0],
                Pass::SameOrder => [1.0, 0.0],
                _ => [1.0, 1.0],
            };
            assert_eq!(same, wanted, "{pass:?}: both are reported");
        }
    }

    #[test]
    fn the_head_says_who_made_it() {
        let report = all_good(true);
        let text = report.markdown();
        let head = text.split("## Gates").next().unwrap();
        assert!(head.contains(AUTHORS) && head.contains(HEADLINE));
        assert_eq!(serde_json::to_value(&report).unwrap()["authors"], AUTHORS);
    }
}
