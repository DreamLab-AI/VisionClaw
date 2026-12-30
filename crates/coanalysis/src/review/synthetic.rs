//! The kit tried on made-up vaults with simulated reviewers
//! (`PROTOCOL-BLIND-REVIEW.md` section 12).
//!
//! Every row reads its vault with the real loader, draws and checks the list as a
//! real review would, writes the packs, has simulated reviewers fill them in, and
//! makes the report. The simulated reviewers know the truth of the made-up world and
//! err by set rates. They say nothing about people.

use std::fmt::Write as _;

use rand::Rng;

use super::draw::{Drawn, Key, Shown, Sizes};
use super::flow::{Made, Subject};
use super::freeze::{Decisions, ReviewFreeze};
use super::leak::{self, LIMIT};
use super::measure::Label;
use super::opening::Openings;
use super::pack::Pack;
use super::power::{self, Setting};
use super::report::{self, Problem, Report};
use super::verdict::{Answer, Filled, Verdict};
use super::{Arm, Error};
use crate::run::synthetic::write;
use crate::seeds::Seeds;
use crate::synth::{self, Size, Spec, Truth};
use crate::text::Texts;

/// A simulated reviewer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Simulated {
    /// Chance of calling a link right that is right.
    pub accuracy: f64,
    /// Chance of calling a link right that is false.
    pub leniency: f64,
    /// Share of items on which the reviewers lean the same way, as people do on easy
    /// and hard ones; on the others each errs alone.
    pub shared: f64,
    /// Chance of naming a source for a link called right.
    pub sources: f64,
    /// Share of the pack that is answered before the reviewer stops.
    pub finishes: f64,
}

impl Simulated {
    /// A careful reviewer.
    pub const CAREFUL: Self = Self {
        accuracy: 0.85,
        leniency: 0.05,
        shared: 0.5,
        sources: 0.8,
        finishes: 1.0,
    };

    /// Fill in a pack. `is_right` knows the truth of each item by its number; `panel`
    /// numbers the group of reviewers this one belongs to.
    #[must_use]
    pub fn fill(self, pack: &Pack, is_right: impl Fn(usize) -> bool, panel: u64) -> Filled {
        let mut filled = Filled::of(pack);
        let seeds = Seeds::rehearsal();
        let common = format!("blind/simulated/{panel}/all");
        let alone = format!("blind/simulated/{panel}/{}", pack.reviewer);
        let upto = (self.finishes * pack.items.len() as f64).round() as usize;
        for item in &pack.items[..upto] {
            let mut together = seeds.indexed(&common, item.number as u64);
            let mut own = seeds.indexed(&alone, item.number as u64);
            let lean = if together.gen::<f64>() < self.shared {
                together.gen::<f64>()
            } else {
                own.gen::<f64>()
            };
            let chance = if is_right(item.number) {
                self.accuracy
            } else {
                self.leniency
            };
            let has_source = own.gen::<f64>() < self.sources;
            let answer = if lean < chance {
                if has_source && pack.outside_sources {
                    Answer::KnownElsewhere
                } else {
                    Answer::RightNoSource
                }
            } else {
                match own.gen_range(0..10u32) {
                    0 => Answer::CannotTell,
                    1 => Answer::Follows,
                    2 => Answer::SameThing,
                    _ => Answer::Wrong,
                }
            };
            filled.verdicts.push(Verdict {
                number: item.number,
                answer,
                source: if answer == Answer::KnownElsewhere {
                    "a made-up source".to_owned()
                } else {
                    String::new()
                },
                consulted: answer == Answer::KnownElsewhere,
                note: String::new(),
                seconds: 60,
                at: String::new(),
            });
        }
        filled
    }
}

/// A row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Methods that beat the simplest one, and careful reviewers.
    Better,
    /// Links that follow degree and domain only.
    NoBetter,
    /// A reviewer who says yes too easily.
    Lenient,
    /// A reviewer who tosses a coin.
    Coin,
    /// A reviewer who says no to nearly all.
    Strict,
    /// Reviewers who err apart.
    Disagreeing,
    /// A reviewer who stops early.
    Unfinished,
    /// Leaks planted in what is shown.
    Leaks,
    /// Drawn outcomes without a vault: labels, coverage and power.
    Power,
}

impl Row {
    /// Every row.
    pub const ALL: [Self; 9] = [
        Self::Better,
        Self::NoBetter,
        Self::Lenient,
        Self::Coin,
        Self::Strict,
        Self::Disagreeing,
        Self::Unfinished,
        Self::Leaks,
        Self::Power,
    ];

    /// Its name on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Better => "better",
            Self::NoBetter => "no-better",
            Self::Lenient => "lenient-reviewer",
            Self::Coin => "coin-reviewer",
            Self::Strict => "strict-reviewer",
            Self::Disagreeing => "disagreeing-reviewers",
            Self::Unfinished => "unfinished",
            Self::Leaks => "leaks",
            Self::Power => "power",
        }
    }

    /// Pages of its vault in the registered table; 0 for the row without one.
    #[must_use]
    pub fn pages(self) -> usize {
        if self == Self::Power {
            0
        } else {
            Size::Full.pages()
        }
    }

    /// Its vault: a row of `PROTOCOL.md` section 14 with links withheld and some pages
    /// naming each other.
    #[must_use]
    pub fn spec(self, size: Size) -> Spec {
        let mut spec = if self == Self::NoBetter {
            Spec::no_signal(size)
        } else {
            Spec::planted(size)
        };
        spec.naming.share = 0.3;
        spec.with_withheld(size.pages() / 2)
    }
}

/// How much is computed.
#[derive(Debug, Clone, Copy)]
pub struct Effort {
    /// Size of the vaults.
    pub size: Size,
    /// Sizes of the review.
    pub sizes: Sizes,
    /// Simulated panels per row, and seeds per plant.
    pub panels: u32,
    /// Drawn reviews per setting of the row "power".
    pub trials: u32,
}

impl Effort {
    /// What the freeze asks for.
    #[must_use]
    pub fn registered() -> Self {
        Self {
            size: Size::Full,
            sizes: Sizes::default(),
            panels: 20,
            trials: 200,
        }
    }

    /// For quick tests.
    #[must_use]
    pub fn small() -> Self {
        Self {
            size: Size::Small,
            sizes: Sizes::small(),
            panels: 3,
            trials: 10,
        }
    }
}

/// A made-up vault with its truth and its list.
pub struct World {
    /// Keeps the vault on disk.
    pub dir: tempfile::TempDir,
    /// What was put into it.
    pub truth: Truth,
    /// The loaded vault.
    pub subject: Subject,
    /// The freeze.
    pub freeze: ReviewFreeze,
    /// The list with its checks.
    pub made: Made,
}

impl World {
    /// Write and load the vault of `spec` and draw its list.
    ///
    /// # Errors
    /// If the vault cannot be written or loaded, or the list cannot be filled.
    pub fn new(spec: &Spec, sizes: Sizes, decisions: &Decisions) -> Result<Self, Error> {
        let dir = tempfile::tempdir().map_err(|e| Error::Io(std::env::temp_dir(), e))?;
        let io = |e| Error::Io(dir.path().to_path_buf(), e);
        write(spec, dir.path()).map_err(io)?;
        // The same bytes again, for the truth alone.
        let second = tempfile::tempdir().map_err(io)?;
        let truth = synth::write(spec, second.path(), &Seeds::default()).map_err(io)?;
        let subject = Subject::rehearsal(dir.path(), sizes)?;
        let freeze = ReviewFreeze::compute(subject.digest(), "rehearsal", &[], decisions)?;
        let made = subject.list(&freeze, &[])?;
        Ok(Self {
            dir,
            truth,
            subject,
            freeze,
            made,
        })
    }

    /// Whether the link that an item proposes is right.
    #[must_use]
    pub fn is_right(&self, key: &[Key], number: usize) -> bool {
        let [p, q] = key[number - 1].pages;
        self.truth.is_right(p as usize, q as usize)
    }

    /// Have a panel judge the list, through the packs as written.
    ///
    /// # Errors
    /// If a pack does not read back, a file is refused or the report fails.
    pub fn judge(
        &self,
        reviewers: &[Simulated],
        panel: u64,
        sizes: Sizes,
    ) -> Result<Report, Error> {
        let Drawn { shown, key, .. } = &self.made.drawn;
        let seeds = Seeds::new(self.made.master);
        let mut filled = Vec::new();
        for (at, reviewer) in (0..).zip(reviewers) {
            let outside = self.freeze.decisions.outside_sources;
            let pack = Pack::new(shown, key, at, &seeds, outside, true);
            let read = Pack::from_html(&pack.to_html())?;
            let answers = reviewer.fill(&read, |n| self.is_right(key, n), panel);
            answers.check(&pack, None)?;
            filled.push(answers);
        }
        report::make(&report::Input {
            freeze: &self.freeze,
            synthetic: true,
            replicates: sizes.replicates,
            counts: self.made.drawn.counts,
            checks: &self.made.checks,
            key,
            filled: &filled,
            seeds: &seeds,
        })
    }
}

/// What a row measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The row.
    pub row: Row,
    /// Pages of its vault.
    pub pages: usize,
    /// Each figure, and whether it holds; `None` if it is only reported.
    pub figures: Vec<(String, Option<bool>)>,
    /// Whether all hold.
    pub passes: bool,
}

type Figures = Vec<(String, Option<bool>)>;

fn list_figures(world: &World, figures: &mut Figures) {
    let checks = &world.made.checks;
    let failures = checks.failures();
    figures.push((
        format!(
            "checks of the list: upper end {:.3}, failures {failures:?}",
            checks.upper.unwrap_or(f64::NAN)
        ),
        Some(failures.is_empty()),
    ));
    let key = &world.made.drawn.key;
    let share = |arm: Arm| {
        let of: Vec<_> = key.iter().filter(|k| k.arms.contains(&arm)).collect();
        let right = of.iter().filter(|k| world.is_right(key, k.number)).count();
        format!("{} {:.2}", arm.name(), right as f64 / of.len() as f64)
    };
    figures.push((
        format!(
            "{} items; truly right: {}",
            key.len(),
            Arm::ALL.map(share).join(", ")
        ),
        None,
    ));
}

/// Judge the list of a world by many panels and count the labels and problems.
fn panels(
    world: &World,
    reviewers: &[Simulated],
    effort: &Effort,
    figures: &mut Figures,
) -> Result<Vec<Report>, Error> {
    let reports: Vec<Report> = (0..u64::from(effort.panels))
        .map(|panel| world.judge(reviewers, panel, effort.sizes))
        .collect::<Result<_, _>>()?;
    for arm in Arm::METHODS {
        let of = |label| {
            reports
                .iter()
                .filter(|r| r.label(arm) == Some(label))
                .count()
        };
        let labels = [Label::HoldsUp, Label::Fails, Label::Undecided];
        let [holds, fails, undecided] = labels.map(of);
        figures.push((
            format!(
                "{}: holds up {holds}, fails {fails}, undecided {undecided}",
                arm.name()
            ),
            None,
        ));
    }
    Ok(reports)
}

/// Every panel must meet `problem`, and no method may get a label.
fn caught(reports: &[Report], problem: Problem, figures: &mut Figures) {
    let n = reports
        .iter()
        .filter(|r| r.problems.contains(&problem))
        .count();
    figures.push((
        format!(
            "\"{}\" in {n} of {}, all needed",
            problem.text(),
            reports.len()
        ),
        Some(n == reports.len()),
    ));
    let labelled = |r: &&Report| r.methods.iter().any(|m| m.label != Label::Undecided);
    let n = reports.iter().filter(labelled).count();
    figures.push((format!("a label given in {n}, never allowed"), Some(n == 0)));
}

fn leaks(world: &World, effort: &Effort, figures: &mut Figures) {
    let corpus = world.subject.corpus();
    let texts = Texts::new(corpus);
    let openings = Openings::new(corpus, &texts);
    let Drawn {
        shown,
        key,
        checked,
        ..
    } = &world.made.drawn;
    let known = |k: &&Key| k.arms.contains(&Arm::KnownTrue);
    let known: Vec<usize> = key.iter().filter(known).map(|k| k.number - 1).collect();
    for wanted in [1, 10, 50] {
        // A tell in the form: one word more on one side of a recorded link.
        let mut longer: Vec<Shown> = shown.clone();
        let mut named: Vec<Shown> = shown.clone();
        for &at in &known[..wanted] {
            longer[at].a.text.push_str(" more");
            let title = named[at].b.title.clone();
            leak::mark(&mut named[at].a, &title);
        }
        let n = leak::not_the_opening(&longer, key, &openings);
        figures.push((
            format!("one word more, {wanted} items: {n} caught"),
            Some(n == wanted),
        ));
        let n = leak::names(&named, key, corpus, &texts);
        figures.push((
            format!("the other page named, {wanted} items: {n} caught"),
            Some(n == wanted),
        ));
    }
    let pages = corpus.pages.len() as u32;
    let seeds = effort.panels.div_ceil(4);
    for percent in [5, 10, 20, 40] {
        let mut uppers = Vec::new();
        for k in 0..seeds {
            let mut planted = checked.clone();
            leak::plant(&mut planted, percent, "zqtell");
            let seeds = Seeds::new(u64::from(k));
            let found = leak::classifier(pages, &planted, &seeds, effort.sizes.replicates);
            uppers.push(found.map_or(1.0, |(_, upper)| upper));
        }
        let caught = uppers.iter().filter(|&&u| u >= LIMIT).count();
        let low = uppers.iter().copied().fold(1.0, f64::min);
        figures.push((
            format!(
                "a tell in {percent}% of the recorded links: caught in {caught} of {seeds}, \
                 lowest upper end {low:.3}"
            ),
            (percent >= 20).then_some(caught == uppers.len()),
        ));
    }
}

/// True shares tried in the row "power": simplest method, other methods.
const TRIED: [(f64, f64); 9] = [
    (0.05, 0.05),
    (0.05, 0.10),
    (0.05, 0.25),
    (0.05, 0.35),
    (0.15, 0.15),
    (0.15, 0.20),
    (0.15, 0.45),
    (0.15, 0.55),
    (0.15, 0.65),
];

fn drawn_outcomes(effort: &Effort, figures: &mut Figures) {
    let margin = Decisions::made_up().margin();
    let sizes = (effort.sizes.list, effort.sizes.controls);
    for (simplest, method) in TRIED {
        let setting = Setting {
            method,
            simplest,
            random: 0.03,
        };
        let found = power::trials(setting, sizes, margin, effort.trials, 999);
        let holds = 100.0 * found.holds_up;
        // At a true gain no larger than the margin the label must be rare: half of
        // the 1.25% of one comparison.
        let useful = method - simplest > margin + 1e-9;
        figures.push((
            format!(
                "NL {simplest:.2}, method {method:.2}: holds up {holds:.1}%, fails {:.1}%, width \
                 {:.2}, covered {:.3}",
                100.0 * found.fails,
                found.width,
                found.covered
            ),
            Some(found.covered >= 0.98 && (useful || found.holds_up <= 0.0125)),
        ));
    }
}

/// Run one row.
///
/// # Errors
/// If a vault or list cannot be made. A row that misses its mark is no error.
pub fn run(row: Row, effort: &Effort) -> Result<Outcome, Error> {
    let mut figures = Vec::new();
    if row == Row::Power {
        drawn_outcomes(effort, &mut figures);
    } else {
        let decisions = Decisions::made_up();
        let world = World::new(&row.spec(effort.size), effort.sizes, &decisions)?;
        list_figures(&world, &mut figures);
        judged(row, &world, effort, &mut figures)?;
    }
    Ok(Outcome {
        row,
        pages: if row == Row::Power {
            0
        } else {
            effort.size.pages()
        },
        passes: figures.iter().all(|(_, holds)| *holds != Some(false)),
        figures,
    })
}

fn judged(row: Row, world: &World, effort: &Effort, figures: &mut Figures) -> Result<(), Error> {
    let careful = Simulated::CAREFUL;
    let one = |other| [careful, other];
    let (reviewers, problem) = match row {
        Row::Better | Row::NoBetter => {
            let reports = panels(world, &[careful; 2], effort, figures)?;
            let clean = reports.iter().filter(|r| r.problems.is_empty()).count();
            let all = reports.len();
            // In the planted vault shared neighbours find mostly pairs of much linked
            // pages: their true gain is too small for a list of this size, and is
            // only reported above. In the other one, pages that name each other are
            // truly linked, so that method rightly holds up.
            let judged = if row == Row::Better {
                [Arm::Kw, Arm::Ts, Arm::Nm]
            } else {
                [Arm::Sn, Arm::Kw, Arm::Ts]
            };
            for arm in judged {
                let holds = |r: &&Report| r.label(arm) == Some(Label::HoldsUp);
                let n = reports.iter().filter(holds).count();
                let name = arm.name();
                figures.push(if row == Row::Better {
                    let text = format!("{name} holds up in {n} of {all}, all needed");
                    (text, Some(n == all))
                } else {
                    let text = format!("{name} holds up in {n}, never allowed");
                    (text, Some(n == 0))
                });
            }
            let text = format!("no problem found in {clean} of {all}");
            figures.push((text, (row == Row::Better).then_some(clean == all)));
            return Ok(());
        }
        Row::Leaks => {
            leaks(world, effort, figures);
            return Ok(());
        }
        Row::Lenient => {
            let lenient = Simulated {
                accuracy: 0.95,
                leniency: 0.6,
                ..careful
            };
            (one(lenient), Problem::RandomAccepted)
        }
        Row::Coin => {
            let coin = Simulated {
                accuracy: 0.5,
                leniency: 0.5,
                shared: 0.0,
                ..careful
            };
            (one(coin), Problem::RandomAccepted)
        }
        Row::Strict => {
            let strict = Simulated {
                accuracy: 0.2,
                leniency: 0.01,
                ..careful
            };
            (one(strict), Problem::KnownRefused)
        }
        Row::Disagreeing => {
            let apart = Simulated {
                accuracy: 0.6,
                leniency: 0.1,
                shared: 0.0,
                ..careful
            };
            ([apart; 2], Problem::Disagreement)
        }
        Row::Unfinished | Row::Power => {
            let stops = Simulated {
                finishes: 0.8,
                ..careful
            };
            (one(stops), Problem::Missing)
        }
    };
    let reports = panels(world, &reviewers, effort, figures)?;
    caught(&reports, problem, figures);
    Ok(())
}

/// The outcomes as a Markdown table.
#[must_use]
pub fn table(outcomes: &[Outcome]) -> String {
    let mut text = String::from("| Test | Pages | Measured | Passes |\n|---|---|---|---|\n");
    for o in outcomes {
        let figures: Vec<String> = o
            .figures
            .iter()
            .map(|(what, holds)| match holds {
                Some(false) => format!("**{what}: missed**"),
                _ => what.clone(),
            })
            .collect();
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} |",
            o.row.name(),
            o.pages,
            figures.join("; "),
            if o.passes { "yes" } else { "**no**" }
        );
    }
    text
}
