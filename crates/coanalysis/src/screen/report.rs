//! The result and its public report (`PROTOCOL-MODEL-SCREEN.md` sections 7 to 9).
//!
//! How many pairs a model said yes to names no page and is printed. A figure of the
//! corpus or of the lists from 1 to 4 is held back, by the rules of
//! [`crate::run::Count`].

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;

use super::calls::{Model, Pass, Reading};
use super::check::Checks;
use super::draw::{Counts, Key, Shown};
use super::flow::Readings;
use super::freeze::ScreenFreeze;
use super::measure::{count, gain, Gain, Judged, Label, MARGIN};
use super::{Arm, HEADLINE};
use crate::run::{that_add_up, Count};
use visionclaw_candidate::SYNTHETIC_LABEL;

/// Each model must say yes this much more often to known links than to random pairs.
pub const LEAST_DIFFERENCE: f64 = 0.25;
/// Each model may say yes to at most this share of the random pairs.
pub const MOST_RANDOM: f64 = 0.25;
/// Each model must give at least this share of the pairs asked about again the same
/// answer.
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
    /// A model says yes to too many random pairs.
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
            Self::RandomAccepted => "yes to too many random pairs",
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
    /// Its share of yes to random pairs.
    pub random: f64,
    /// Share of the pairs asked about again that got the same usable answer.
    pub same: f64,
    /// The largest share of unusable answers in an arm of a pass.
    pub unusable: f64,
    /// What failed.
    pub problems: Vec<Problem>,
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
    /// Its label, or nothing if a gate failed.
    pub label: Option<Label>,
    /// The gain of supported pairs over NL and over random pairs.
    pub gains: [Gain; 2],
    /// The same for the yes of each model alone.
    pub alone: Vec<(Model, [Gain; 2])>,
    /// The gain over NL by titles alone; SN has none.
    pub titles: Option<Gain>,
    /// Whether it may only repeat text similarity.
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
    pub titles: Option<Yes>,
    /// Supported among pairs from which hiding took text, and among the others.
    pub cut: [Yes; 2],
    /// Unusable answers of either model with the texts: failed, malformed, and with a
    /// quote that is not there.
    pub unusable: [usize; 3],
}

/// Yes to the pairs asked about again: at first, again, and in the second wording.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Repeat {
    /// The model.
    pub model: Model,
    /// The arm.
    pub arm: Arm,
    /// The three counts.
    pub yes: [Yes; 3],
}

/// How a list was filled, as published.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct List {
    /// The arm.
    pub arm: Arm,
    /// The place of its last pair in the order of the arm.
    pub last: Count,
    /// Pairs passed over: excluded, seen before, capped, too short, naming the other.
    pub passed_over: Vec<Count>,
    /// Pairs shared with each arm, in the order of [`Arm::ALL`].
    pub shared: Vec<Count>,
}

/// The public report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Always true.
    pub models_only: bool,
    /// [`HEADLINE`].
    pub headline: &'static str,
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
    /// Public pages, candidate pairs, eligible links and pairs left out as seen.
    pub corpus: [Count; 4],
    /// The checks.
    pub checks: Checks,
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
        let same = again.iter().filter(|key| {
            let of = |pass| self.reading(model, pass, key.number);
            let first = of(Pass::Full).filter(|r| r.is_usable());
            first.is_some() && first == of(Pass::Again)
        });
        let same = same.count() as f64 / again.len().max(1) as f64;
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
        // A share that is meant to be exactly at a limit must not miss it by rounding.
        let below = |value: f64, limit: f64| value < limit - 1e-9;
        let problems = [
            (below(known - random, LEAST_DIFFERENCE), Problem::Difference),
            (below(MOST_RANDOM, random), Problem::RandomAccepted),
            (below(same, LEAST_SAME), Problem::NotTheSame),
            (below(MOST_UNUSABLE, unusable), Problem::Unusable),
        ];
        Gates {
            model,
            known,
            random,
            same,
            unusable,
            problems: problems
                .into_iter()
                .filter_map(|(failed, problem)| failed.then_some(problem))
                .collect(),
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
        let titles = arm.has_titles_pass().then(|| {
            let yes = |pair| self.supported(Pass::Titles, pair);
            gain(&self.judged(Pass::Titles, yes), arm, Arm::Nl)
        });
        let each: Vec<[Gain; 2]> = alone.iter().map(|(_, gains)| *gains).collect();
        Method {
            arm,
            label: may_label.then(|| Label::of(both, &each)),
            gains: both,
            alone,
            titles,
            may_repeat_similarity: titles.is_some_and(|gain| gain.lower <= 0.0),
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
            titles: arm
                .has_titles_pass()
                .then(|| self.yes(&of, |pair| self.supported(Pass::Titles, pair))),
            cut: [self.yes(&cut, full), self.yes(&whole, full)],
            unusable,
        }
    }

    fn repeat(&self, model: Model, arm: Arm) -> Repeat {
        let of: Vec<&Key> = self.of(arm).into_iter().filter(|k| k.repeated).collect();
        let yes = |pass| self.yes(&of, |pair| self.says_yes(model, pass, pair));
        Repeat {
            model,
            arm,
            yes: [Pass::Full, Pass::Again, Pass::Reworded].map(yes),
        }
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
    let may_label = gates.iter().all(|gates| gates.problems.is_empty());
    let counts = input.counts;
    let repeats = Model::ALL
        .iter()
        .flat_map(|&model| Arm::ALL.map(|arm| (model, arm)))
        .map(|(model, arm)| table.repeat(model, arm));
    Report {
        models_only: true,
        headline: HEADLINE,
        question: input.freeze.question.clone(),
        synthetic: input.synthetic,
        freeze: input.freeze.clone(),
        freeze_digest: input.freeze.digest(),
        gates,
        methods: Arm::METHODS
            .map(|arm| table.method(arm, may_label))
            .to_vec(),
        arms: Arm::ALL.map(|arm| table.row(arm)).to_vec(),
        repeats: repeats.collect(),
        slope: [Arm::Random, Arm::KnownTrue]
            .map(|arm| (arm, table.slope(arm)))
            .to_vec(),
        lists: Arm::ALL.map(|arm| table.list(arm)).to_vec(),
        corpus: [
            counts.pages,
            counts.candidate_pairs,
            counts.eligible_links,
            counts.seen_before,
        ]
        .map(Count::new),
        checks: input.checks.clone(),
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

    /// What failed, for either model.
    #[must_use]
    pub fn problems(&self) -> Vec<Problem> {
        let mut all: Vec<_> = self.gates.iter().flat_map(|g| g.problems.clone()).collect();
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
            "| Model | Yes to known links | Yes to random pairs | Difference, at least \
             {LEAST_DIFFERENCE:.2}; random at most {MOST_RANDOM:.2} | Same answer again, at least \
             {LEAST_SAME:.2} | Most unusable in an arm, at most {MOST_UNUSABLE:.2} | Passed |\n\
             |---|---|---|---|---|---|---|"
        );
        for gates in &self.gates {
            let _ = write!(
                out,
                "\n| {} | {:.2} | {:.2} | {:+.2} | {:.2} | {:.2} | {} |",
                name(gates.model),
                gates.known,
                gates.random,
                gates.known - gates.random,
                gates.same,
                gates.unusable,
                if gates.problems.is_empty() {
                    "yes"
                } else {
                    "no"
                }
            );
        }
        out
    }

    fn figures(&self) -> String {
        let mut out = format!(
            "A gain is a difference of shares of supported pairs; in brackets its lower end \
             (one-sided 98.33%, pairs of one page counted together). The minimum gain is \
             {MARGIN:.2}. SN is the main comparison.\n\n\
             | Method | Label | Over NL | Over random | Opus alone | Sonnet alone | By titles, \
             over NL | Mark |\n|---|---|---|---|---|---|---|---|"
        );
        for method in &self.methods {
            let alone = |at: usize| {
                let [nl, random] = &method.alone[at].1;
                format!("{:+.2}, {:+.2}", nl.value, random.value)
            };
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} | {} | {} | {} | {} |",
                method.arm.name(),
                method.label.map_or("none", Label::text),
                gain_text(&method.gains[0]),
                gain_text(&method.gains[1]),
                alone(0),
                alone(1),
                method.titles.as_ref().map_or("–".to_owned(), gain_text),
                if method.may_repeat_similarity {
                    "**may only repeat text similarity**: counts for no decision"
                } else {
                    "–"
                }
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
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} | {} | {} | {} | {failed} / {malformed} / {quote} |",
                row.arm.name(),
                row.supported,
                row.each[0].1,
                row.each[1].1,
                row.titles.map_or("–".to_owned(), |yes| yes.to_string()),
                row.cut[0],
                row.cut[1],
            );
        }
        out.push_str(
            "\n\nThe pairs asked about again, by yes at first / again with the sides swapped / in \
             the second wording. The second wording decides nothing.\n\n| Arm | Opus | Sonnet | \
             Pairs |\n|---|---|---|---|",
        );
        let mut by_arm: BTreeMap<Arm, Vec<&Repeat>> = BTreeMap::new();
        for repeat in &self.repeats {
            by_arm.entry(repeat.arm).or_default().push(repeat);
        }
        for (arm, of) in by_arm {
            let yes = |r: &Repeat| r.yes.map(|y| y.yes.to_string()).join(" / ");
            let _ = write!(
                out,
                "\n| {} | {} | {} | {} |",
                arm.name(),
                yes(of[0]),
                yes(of[1]),
                of[0].yes[0].of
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
        let [pages, pairs, links, seen] = self.corpus;
        let mut out = format!(
            "{pages} public pages, {pairs} candidate pairs, {links} recorded links to draw known \
             ones from, {seen} pairs left out because the recovery test scored them or somebody \
             saw them before.\n\n| Arm | Place of its last pair | Excluded | Seen before | Page \
             at its limit | Too few words | Names the other page |"
        );
        for arm in Arm::ALL {
            let _ = write!(out, " Shared with {} |", arm.name());
        }
        out.push_str("\n|---|---|---|---|---|---|---|");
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
                       alike.\n\n| Arm | Words of a page | Words of a title | Pairs that lost \
                       text | Pairs within one domain | Most pairs on a page | By words | By lines \
                       | By titles |\n|---|---|---|---|---|---|---|---|---|"
            .to_owned();
        for form in &self.checks.forms {
            let of = self.arms.iter().find(|row| row.arm == form.arm);
            let of = of.map_or(0, |row| row.supported.of);
            let _ = write!(
                out,
                "\n| {} | {:.0} | {:.1} | {} | {} | {} | {:.2} | {:.2} | {:.2} |",
                form.arm.name(),
                form.words,
                form.title_words,
                Count::part(form.cut, of),
                Count::part(form.same_domain, of),
                Count::new(form.most_on_a_page),
                form.apart[0],
                form.apart[1],
                form.apart[2],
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
                    "commit `{}`, pushed {}; drand quicknet round {}, value `{}`, signature checked",
                    seed.registered.commit,
                    seed.registered.pushed,
                    seed.beacon.round,
                    seed.beacon.randomness
                )
            },
        );
        format!(
            "* Seed: {seed}\n* Rules `{}`\n* Code `{}`\n* Snapshot `{}`\n* Pairs somebody saw \
             before, by the list handed in: {}\n* Models: `{}`, each pair once in a context of \
             its own; provider Anthropic; temperature not settable; program version {}\n* Flags: \
             `{}`",
            freeze.rules,
            freeze.code,
            freeze.snapshot,
            Count::new(freeze.seen_pairs),
            freeze.context.models.join("`, `"),
            freeze.context.version,
            freeze.context.flags.join(" ")
        )
    }
}
