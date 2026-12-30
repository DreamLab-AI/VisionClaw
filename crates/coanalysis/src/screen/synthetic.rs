//! The kit tried on made-up vaults with simulated models
//! (`PROTOCOL-MODEL-SCREEN.md` section 11).
//!
//! Every row reads its vault with the real loader, draws and checks the list as a
//! real screen would, writes a reply for every call, and reads the replies as a real
//! screen would. The simulated models know the truth of the made-up world and err by
//! set rates. They say nothing about real models.

use std::fmt::Write as _;

use rand::Rng;
use serde_json::json;

use super::calls::{calls, read, sides, Call, Model, Pass};
use super::draw::{Drawn, Key, Shown, Sizes};
use super::flow::{Made, Readings, Subject};
use super::freeze::ScreenFreeze;
use super::measure::{Label, MARGIN};
use super::power::{self, Setting};
use super::report::{self, Problem, Report};
use super::runner::Context;
use super::seen::Seen;
use super::shown::{Side, MOST_WORDS};
use super::{Arm, Error};
use crate::run::synthetic::write;
use crate::seeds::Seeds;
use crate::synth::{self, Size, Spec, Truth};

/// A simulated model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Simulated {
    /// Chance of yes to a pair whose link is right.
    pub accuracy: f64,
    /// Chance of yes to any other pair.
    pub leniency: f64,
    /// That chance for a pair in the upper half of text similarity, when texts are
    /// shown.
    pub leniency_if_similar: f64,
    /// Whether similar texts are all it goes by: then it says yes to a similar pair
    /// with `accuracy` and to any other with `leniency`, right or not.
    pub follows_similarity: bool,
    /// Share of pairs on which both models lean the same way.
    pub shared: f64,
    /// Chance of the other answer when asked again.
    pub changes: f64,
    /// Whether each quote has other marks, capitals and spaces than the text.
    pub inexact: bool,
    /// Chance that a yes comes with a quote that is not there.
    pub invents: f64,
    /// Chance that a reply is not the JSON asked for.
    pub rambles: f64,
}

impl Simulated {
    /// A careful model.
    pub const CAREFUL: Self = Self {
        accuracy: 0.85,
        leniency: 0.05,
        leniency_if_similar: 0.05,
        follows_similarity: false,
        shared: 0.5,
        changes: 0.05,
        inexact: false,
        invents: 0.01,
        rambles: 0.0,
    };

    /// The reply to one call. `right` says whether the link is right, `similar`
    /// whether the pair is in the upper half of text similarity.
    fn reply(
        &self,
        call: &Call,
        pair: &Shown,
        (right, similar): (bool, bool),
        panel: u64,
    ) -> String {
        let seeds = Seeds::rehearsal();
        let number = call.pair as u64;
        // One leaning for each pair, with and without the texts apart.
        let by = if call.pass == Pass::Titles {
            "titles"
        } else {
            "texts"
        };
        let mut together = seeds.indexed(&format!("screen/simulated/{panel}/{by}"), number);
        let own = format!("screen/simulated/{panel}/{by}/{}", call.model.id());
        let mut own = seeds.indexed(&own, number);
        let once = format!(
            "screen/simulated/{panel}/{}/{:?}",
            call.model.id(),
            call.pass
        );
        let mut once = seeds.indexed(&once, number);
        let lean = if together.gen::<f64>() < self.shared {
            together.gen::<f64>()
        } else {
            own.gen::<f64>()
        };
        let similar = similar && call.pass != Pass::Titles;
        let chance = match (self.follows_similarity, right) {
            (true, _) if similar => self.accuracy,
            (true, _) => self.leniency,
            (false, true) => self.accuracy,
            (false, false) if similar => self.leniency_if_similar,
            (false, false) => self.leniency,
        };
        let asked_again = Pass::REPEATS.contains(&call.pass);
        let changes = asked_again && once.gen::<f64>() < self.changes;
        let yes = (lean < chance) != changes;
        if once.gen::<f64>() < self.rambles {
            return "I would say that it depends.".to_owned();
        }
        let answer = if yes { "yes" } else { "no" };
        let relation = if yes { "the one needs the other" } else { "" };
        if call.pass == Pass::Titles {
            return json!({"answer": answer, "relation": relation}).to_string();
        }
        let invented = once.gen::<f64>() < self.invents;
        let quote = |side: &Side| {
            let words: Vec<&str> = side.text.split_whitespace().take(6).collect();
            match (yes, invented) {
                (false, _) => String::new(),
                (true, false) if self.inexact => {
                    format!("“{} …”", words.join("  ").to_uppercase())
                }
                (true, false) => words.join(" "),
                (true, true) => format!("{} and so on", words.join(" ")),
            }
        };
        let [a, b] = sides(call.pass, pair).map(quote);
        json!({"answer": answer, "relation": relation, "quote_a": a, "quote_b": b}).to_string()
    }
}

/// A row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Methods that beat the simplest one, and careful models.
    Better,
    /// The same lists with true shares of 0.10 and 0.40 and independent errors.
    Moderate,
    /// Links that follow degree and domain only.
    NoBetter,
    /// No method has a gain, but similar texts draw twice as many false yeses.
    UnevenFalseYes,
    /// No pair but the known links is right, and similar texts draw five times as many
    /// false yeses.
    SimilarFalseYes,
    /// Models that go by similar texts alone.
    FollowsSimilarity,
    /// Models that quote the right words with other marks, capitals and spaces.
    InexactQuotes,
    /// Two models that both say yes too easily, and to the same pairs.
    TwoLenient,
    /// One model that says yes too easily beside one that seldom says it.
    LenientAndStrict,
    /// A model that tosses a coin.
    Coin,
    /// A model that says no to nearly all.
    Strict,
    /// A model that changes its answer when asked again.
    Changeable,
    /// A model that invents quotes.
    Inventing,
    /// Leaks planted in what is shown.
    Leaks,
    /// Drawn outcomes without a vault: labels and coverage.
    Power,
}

impl Row {
    /// Every row.
    pub const ALL: [Self; 15] = [
        Self::Better,
        Self::Moderate,
        Self::NoBetter,
        Self::UnevenFalseYes,
        Self::SimilarFalseYes,
        Self::FollowsSimilarity,
        Self::InexactQuotes,
        Self::TwoLenient,
        Self::LenientAndStrict,
        Self::Coin,
        Self::Strict,
        Self::Changeable,
        Self::Inventing,
        Self::Leaks,
        Self::Power,
    ];

    /// Its name on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Better => "better",
            Self::Moderate => "moderate",
            Self::NoBetter => "no-better",
            Self::UnevenFalseYes => "uneven-false-yes",
            Self::SimilarFalseYes => "similar-false-yes",
            Self::FollowsSimilarity => "follows-similarity",
            Self::InexactQuotes => "inexact-quotes",
            Self::TwoLenient => "two-lenient-models",
            Self::LenientAndStrict => "lenient-and-strict",
            Self::Coin => "coin-model",
            Self::Strict => "strict-model",
            Self::Changeable => "changeable-model",
            Self::Inventing => "inventing-model",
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
        let mut spec = if matches!(self, Self::NoBetter | Self::UnevenFalseYes) {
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
    /// Sizes of the screen.
    pub sizes: Sizes,
    /// Simulated pairs of models per row.
    pub panels: u32,
    /// Drawn screens per setting of the row "power".
    pub trials: u32,
}

impl Effort {
    /// What the freeze asks for.
    #[must_use]
    pub fn registered() -> Self {
        Self {
            size: Size::Full,
            sizes: Sizes::default(),
            panels: 200,
            trials: 2_000,
        }
    }

    /// For quick tests.
    #[must_use]
    pub fn small() -> Self {
        Self {
            size: Size::Small,
            sizes: Sizes::small(),
            panels: 10,
            trials: 50,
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
    pub freeze: ScreenFreeze,
    /// The list with its checks.
    pub made: Made,
}

impl World {
    /// Write and load the vault of `spec` and draw its list.
    ///
    /// # Errors
    /// If the vault cannot be written or loaded, or the list cannot be filled.
    pub fn new(spec: &Spec, sizes: Sizes) -> Result<Self, Error> {
        let dir = tempfile::tempdir().map_err(|e| Error::Io(std::env::temp_dir(), e))?;
        let io = |e| Error::Io(dir.path().to_path_buf(), e);
        write(spec, dir.path()).map_err(io)?;
        // The same bytes again, for the truth alone.
        let second = tempfile::tempdir().map_err(io)?;
        let truth = synth::write(spec, second.path(), &Seeds::default()).map_err(io)?;
        let subject = Subject::rehearsal(dir.path(), sizes)?;
        let freeze =
            ScreenFreeze::compute(subject.digest(), &Seen::none(), &Context::none(), None)?;
        let made = subject.list(&freeze, &Seen::none())?;
        Ok(Self {
            dir,
            truth,
            subject,
            freeze,
            made,
        })
    }

    /// Whether the link that a pair proposes is right.
    #[must_use]
    pub fn is_right(&self, key: &Key) -> bool {
        let [p, q] = key.pages;
        self.truth.is_right(p as usize, q as usize)
    }

    /// Have two simulated models answer every call, and make the report.
    #[must_use]
    pub fn judge(
        &self,
        models: [Simulated; 2],
        panel: u64,
        right: &dyn Fn(&Key, u64) -> bool,
    ) -> Report {
        let Drawn { shown, key, counts } = &self.made.drawn;
        let mut similarity: Vec<f64> = key.iter().map(|k| k.similarity).collect();
        similarity.sort_by(f64::total_cmp);
        let middle = similarity[similarity.len() / 2];
        let readings: Readings = calls(key, &Seeds::new(self.freeze.master()))
            .iter()
            .map(|call| {
                let (pair, of) = (&shown[call.pair - 1], &key[call.pair - 1]);
                let model = models[usize::from(call.model == Model::Sonnet)];
                let truth = (right(of, panel), of.similarity >= middle);
                let reply = model.reply(call, pair, truth, panel);
                let reading = read(Some(&reply), call.pass, pair);
                ((call.model, call.pass, call.pair), reading)
            })
            .collect();
        report::make(&report::Input {
            freeze: &self.freeze,
            synthetic: true,
            counts,
            checks: &self.made.checks,
            shown,
            key,
            readings: &readings,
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
    let failures = world.made.checks.failures();
    figures.push((
        format!("checks of the list: failures {failures:?}"),
        Some(failures.is_empty()),
    ));
    let key = &world.made.drawn.key;
    let most = world.made.checks.forms.iter().map(|f| f.most_on_a_page);
    let most = most.max().unwrap_or(0);
    figures.push((
        format!("most pairs of a page in an arm: {most}"),
        Some(most <= Sizes::default().cap),
    ));
    let share = |arm: Arm| {
        let of: Vec<_> = key.iter().filter(|k| k.arms.contains(&arm)).collect();
        let right = of.iter().filter(|k| world.is_right(k)).count();
        format!("{} {:.2}", arm.name(), right as f64 / of.len() as f64)
    };
    let calls = calls(key, &Seeds::rehearsal()).len();
    figures.push((
        format!(
            "{} pairs, {calls} calls; truly right: {}",
            key.len(),
            Arm::ALL.map(share).join(", ")
        ),
        None,
    ));
}

/// The reports of many simulated pairs of models, and how often each method got each
/// label.
struct Panels {
    reports: Vec<Report>,
}

impl Panels {
    fn new(
        world: &World,
        models: [Simulated; 2],
        effort: &Effort,
        right: &(dyn Fn(&Key, u64) -> bool + Sync),
    ) -> Self {
        use rayon::prelude::*;
        let panels = 0..u64::from(effort.panels);
        Self {
            reports: panels
                .into_par_iter()
                .map(|panel| world.judge(models, panel, right))
                .collect(),
        }
    }

    fn count(&self, arm: Arm, least: Label) -> usize {
        let has = |r: &&Report| r.label(arm).is_some_and(|label| label >= least);
        self.reports.iter().filter(has).count()
    }

    fn labels(&self, figures: &mut Figures) {
        let all = self.reports.len();
        for arm in Arm::METHODS {
            let clears = self.count(arm, Label::ClearsTheMinimum);
            let upward = self.count(arm, Label::PointsUpward) - clears;
            let marked = |r: &&Report| {
                let of = r.methods.iter().find(|m| m.arm == arm);
                of.is_some_and(|m| m.may_repeat_similarity)
            };
            let marked = self.reports.iter().filter(marked).count();
            let name = arm.name();
            figures.push((
                format!(
                    "{name}: clears {clears}, points upward {upward}, marked instead {marked}, of \
                     {all}"
                ),
                None,
            ));
        }
    }

    /// At least `least` of 100 pass every gate.
    fn pass_the_gates(&self, least: usize, figures: &mut Figures) {
        let all = self.reports.len();
        let clean = |r: &&Report| r.problems().is_empty();
        let clean = self.reports.iter().filter(clean).count();
        figures.push((
            format!("every gate passed in {clean} of {all}, {least}% needed"),
            Some(100 * clean >= least * all),
        ));
    }

    /// The mean share of random pairs that each model says yes to, and that both do.
    fn random_yes(&self, figures: &mut Figures) {
        let mean = |of: &dyn Fn(&Report) -> f64| {
            self.reports.iter().map(of).sum::<f64>() / self.reports.len() as f64
        };
        figures.push((
            format!(
                "yes to random pairs: {:.2} and {:.2}, both {:.2}",
                mean(&|r| r.gates[0].random),
                mean(&|r| r.gates[1].random),
                mean(&|r| r.joint.random)
            ),
            None,
        ));
    }

    /// Every report must meet `problem`, and no method may get a label.
    fn caught(&self, problem: Problem, figures: &mut Figures) {
        let all = self.reports.len();
        let met = |r: &&Report| r.problems().contains(&problem);
        let met = self.reports.iter().filter(met).count();
        figures.push((
            format!("\"{}\" in {met} of {all}, all needed", problem.text()),
            Some(met == all),
        ));
        let labelled = |r: &&Report| r.methods.iter().any(|m| m.label.is_some());
        let n = self.reports.iter().filter(labelled).count();
        figures.push((format!("a label given in {n}, never allowed"), Some(n == 0)));
    }

    /// At least `least` of 100 must meet `problem`. A gate on 100 drawn pairs cannot stop
    /// every panel, so the number stopped and the labels given are reported.
    fn mostly_caught(&self, problem: Problem, least: usize, figures: &mut Figures) {
        let all = self.reports.len();
        let met = |r: &&Report| r.problems().contains(&problem);
        let met = self.reports.iter().filter(met).count();
        figures.push((
            format!("\"{}\" in {met} of {all}, {least}% needed", problem.text()),
            Some(100 * met >= least * all),
        ));
        let labelled = |r: &&Report| r.methods.iter().any(|m| m.label.is_some());
        let n = self.reports.iter().filter(labelled).count();
        figures.push((format!("a label given in {n}"), None));
    }

    /// No method may get a label that shows a gain in more than 1.7 of 100.
    fn seldom_shows_a_gain(&self, figures: &mut Figures) {
        for arm in Arm::METHODS {
            let n = self.count(arm, Label::PointsUpward);
            let most = (self.reports.len() * 17).div_ceil(1_000);
            figures.push((
                format!(
                    "{} with a label that shows a gain in {n}, at most {most} allowed",
                    arm.name()
                ),
                Some(n <= most),
            ));
        }
    }

    /// No method may clear the minimum in more than 1.7 of 100.
    fn seldom_clears(&self, figures: &mut Figures) {
        for arm in Arm::METHODS {
            let n = self.count(arm, Label::ClearsTheMinimum);
            let most = (self.reports.len() * 17).div_ceil(1_000);
            figures.push((
                format!("{} clears in {n}, at most {most} allowed", arm.name()),
                Some(n <= most),
            ));
        }
    }
}

fn leaks(world: &World, figures: &mut Figures) {
    let Drawn { shown, key, .. } = &world.made.drawn;
    for wanted in [1, 10] {
        let planted = |change: &dyn Fn(&mut Shown)| {
            let mut shown = shown.clone();
            shown.iter_mut().take(wanted).for_each(change);
            world.subject.check(&shown, key)
        };
        let split = planted(&|pair| {
            // The title over two bullets, as no search of single bullets finds it.
            let title = pair.b.title.replacen(' ', "\n- ", 1);
            pair.a.text.push_str(&format!("\n- {title}"));
        });
        let link = planted(&|pair| pair.b.text.push_str(" [[Somewhere]]"));
        let property = planted(&|pair| pair.b.text.push_str("\nsource:: tool"));
        let long = planted(&|pair| pair.a.text.push_str(&" word".repeat(MOST_WORDS)));
        for (what, found) in [
            ("a title split over two bullets", split.names),
            ("a wikilink", link.markup),
            ("a property", property.markup),
            ("a text over the limit", long.too_long),
        ] {
            figures.push((
                format!("{what}, {wanted} pairs: {found} caught"),
                Some(found == wanted),
            ));
        }
    }
    for form in &world.made.checks.forms {
        let [words, lines, titles] = form.apart;
        figures.push((
            format!(
                "{} told from the rest by words {words:.2}, lines {lines:.2}, titles {titles:.2}",
                form.arm.name()
            ),
            None,
        ));
    }
}

/// Shares tried in the row "power": simplest method, other methods.
const TRIED: [(f64, f64); 11] = [
    (0.05, 0.05),
    (0.05, 0.15),
    (0.05, 0.25),
    (0.05, 0.30),
    (0.05, 0.35),
    (0.15, 0.15),
    (0.15, 0.25),
    (0.15, 0.35),
    (0.15, 0.45),
    (0.30, 0.30),
    (0.30, 0.50),
];

fn drawn_outcomes(effort: &Effort, figures: &mut Figures) {
    for (simplest, method) in TRIED {
        let setting = Setting {
            method,
            simplest,
            random: 0.03,
        };
        let found = power::trials(setting, effort.sizes, effort.trials);
        let gain = method - simplest;
        // A label must be rare where it would be wrong. Nominal is 1.67 of 100; the
        // rest is room for the draw and for the approximation.
        let holds = found.covered >= 0.975
            && (gain > MARGIN + 1e-9 || found.clears <= 0.025)
            && (gain > 1e-9 || found.upward <= 0.025);
        figures.push((
            format!(
                "NL {simplest:.2}, method {method:.2}: clears {:.1}%, at least upward {:.1}%, \
                 lower end holds {:.1}%",
                100.0 * found.clears,
                100.0 * found.upward,
                100.0 * found.covered
            ),
            Some(holds),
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
        let world = World::new(&row.spec(effort.size), effort.sizes)?;
        list_figures(&world, &mut figures);
        judged(row, &world, effort, &mut figures);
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

fn judged(row: Row, world: &World, effort: &Effort, figures: &mut Figures) {
    let careful = Simulated::CAREFUL;
    let truly = |key: &Key, _: u64| world.is_right(key);
    let is_known = |key: &Key| key.arms.contains(&Arm::KnownTrue);
    let only_known = |key: &Key, _: u64| is_known(key);
    let caught = |other: Simulated, problem, figures: &mut Figures| {
        Panels::new(world, [careful, other], effort, &truly).caught(problem, figures);
    };
    match row {
        Row::Better => {
            let panels = Panels::new(world, [careful; 2], effort, &truly);
            panels.labels(figures);
            panels.pass_the_gates(95, figures);
            for arm in [Arm::Kw, Arm::Ts] {
                let n = panels.count(arm, Label::ClearsTheMinimum);
                let all = panels.reports.len();
                figures.push((
                    format!("{} clears in {n} of {all}, 95% needed", arm.name()),
                    Some(100 * n >= 95 * all),
                ));
            }
        }
        Row::Moderate => {
            let models = [Simulated {
                accuracy: 0.8,
                leniency: 0.1,
                leniency_if_similar: 0.1,
                shared: 0.0,
                ..careful
            }; 2];
            // Truth drawn anew for each panel: 0.40 of a method's pairs, 0.10 of others.
            let drawn = |key: &Key, panel: u64| {
                let share = if key.arms.iter().any(|arm| Arm::METHODS.contains(arm)) {
                    0.4
                } else {
                    0.1
                };
                let purpose = format!("screen/simulated/{panel}/truth");
                let mut rng = Seeds::rehearsal().indexed(&purpose, key.number as u64);
                is_known(key) || rng.gen::<f64>() < share
            };
            let panels = Panels::new(world, models, effort, &drawn);
            panels.labels(figures);
            panels.pass_the_gates(80, figures);
            let n = panels.count(Arm::Sn, Label::PointsUpward);
            figures.push((format!("SN points upward at least in {n}"), None));
        }
        Row::NoBetter => {
            let panels = Panels::new(world, [careful; 2], effort, &only_known);
            panels.labels(figures);
            panels.pass_the_gates(95, figures);
            panels.seldom_clears(figures);
        }
        Row::UnevenFalseYes => {
            let models = [Simulated {
                leniency: 0.1,
                leniency_if_similar: 0.2,
                shared: 1.0,
                ..careful
            }; 2];
            let panels = Panels::new(world, models, effort, &only_known);
            panels.labels(figures);
            panels.seldom_clears(figures);
            panels.seldom_shows_a_gain(figures);
        }
        Row::SimilarFalseYes => {
            let models = [Simulated {
                leniency_if_similar: 0.25,
                shared: 1.0,
                ..careful
            }; 2];
            let panels = Panels::new(world, models, effort, &only_known);
            panels.labels(figures);
            panels.seldom_shows_a_gain(figures);
        }
        Row::InexactQuotes => {
            let models = [Simulated {
                inexact: true,
                ..careful
            }; 2];
            let panels = Panels::new(world, models, effort, &truly);
            panels.pass_the_gates(95, figures);
        }
        Row::FollowsSimilarity => {
            let models = [Simulated {
                follows_similarity: true,
                ..careful
            }; 2];
            let panels = Panels::new(world, models, effort, &truly);
            panels.labels(figures);
            // What rests on similarity alone must get the mark and no label.
            panels.seldom_shows_a_gain(figures);
        }
        Row::TwoLenient => {
            let models = [Simulated {
                accuracy: 0.95,
                leniency: 0.4,
                leniency_if_similar: 0.4,
                shared: 1.0,
                ..careful
            }; 2];
            let panels = Panels::new(world, models, effort, &truly);
            panels.random_yes(figures);
            panels.mostly_caught(Problem::RandomAccepted, 95, figures);
        }
        Row::LenientAndStrict => {
            let lenient = Simulated {
                accuracy: 0.95,
                leniency: 0.4,
                leniency_if_similar: 0.4,
                ..careful
            };
            let strict = Simulated {
                accuracy: 0.6,
                leniency: 0.01,
                leniency_if_similar: 0.01,
                ..careful
            };
            // No pair but the known links is right, so no method has a gain.
            let panels = Panels::new(world, [lenient, strict], effort, &only_known);
            panels.random_yes(figures);
            panels.pass_the_gates(95, figures);
            panels.labels(figures);
            panels.seldom_shows_a_gain(figures);
        }
        Row::Coin => {
            let coin = Simulated {
                accuracy: 0.5,
                leniency: 0.5,
                leniency_if_similar: 0.5,
                shared: 0.0,
                ..careful
            };
            caught(coin, Problem::Difference, figures);
        }
        Row::Strict => {
            let strict = Simulated {
                accuracy: 0.08,
                leniency: 0.01,
                leniency_if_similar: 0.01,
                ..careful
            };
            caught(strict, Problem::Difference, figures);
        }
        Row::Changeable => {
            let changeable = Simulated {
                changes: 0.5,
                ..careful
            };
            caught(changeable, Problem::NotTheSame, figures);
        }
        Row::Inventing => {
            let inventing = Simulated {
                invents: 0.4,
                ..careful
            };
            caught(inventing, Problem::Unusable, figures);
        }
        Row::Leaks | Row::Power => leaks(world, figures),
    }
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
