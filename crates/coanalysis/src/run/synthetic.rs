//! The rows of `PROTOCOL.md` section 14 that need whole synthetic vaults.
//!
//! Every row reads its vaults with the real loader and goes through the code of
//! the registered run: the same draws, leak checks, scores, bootstrap and
//! shuffles, with the seeds of a rehearsal. The rows on graphs of six pages, hand
//! worked cases and coverage are tests of the crate.

use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use serde::Serialize;

use super::{Design, Drawn, Error, SYNTHETIC_MARK};
use crate::corpus::Snapshot;
use crate::eligible::Ground;
use crate::footing::{self, invented};
use crate::leaks::{self, content};
use crate::linksonly::shuffle_all;
use crate::scores::{primary, Input, Primary, Scores, FAMILY, NAMES};
use crate::seeds::Seeds;
use crate::stats::{self, AgainstShuffle, Kind, Ranking, Recovery};
use crate::synth::{self, Size, Spec};
use crate::text::Texts;

/// A row of section 14 that needs whole vaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Row {
    /// "No signal".
    NoSignal,
    /// "Planted signal".
    PlantedSignal,
    /// "Below δ".
    BelowDelta,
    /// "Wording only".
    WordingOnly,
    /// "Wording with follow-on", and the *content* plant of 7.4.
    WordingFollowOn,
    /// "Leaks".
    Leaks,
    /// "Ordinary-word abbreviation".
    OrdinaryAbbreviation,
    /// "Tool trace, links".
    ToolTraceLinks,
    /// "Tool trace, text".
    ToolTraceText,
    /// The second question on invented graphs (`PROTOCOL-debian.md` section 6).
    Prerequisites,
}

impl Row {
    /// All rows, in the order of section 14.
    pub const ALL: [Self; 10] = [
        Self::NoSignal,
        Self::PlantedSignal,
        Self::BelowDelta,
        Self::WordingOnly,
        Self::WordingFollowOn,
        Self::Leaks,
        Self::OrdinaryAbbreviation,
        Self::ToolTraceLinks,
        Self::ToolTraceText,
        Self::Prerequisites,
    ];

    /// Whether it is judged on many vaults.
    #[must_use]
    pub fn repeats(self) -> bool {
        matches!(
            self,
            Self::NoSignal | Self::PlantedSignal | Self::BelowDelta | Self::WordingOnly
        )
    }

    /// Its name on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::NoSignal => "no-signal",
            Self::PlantedSignal => "planted-signal",
            Self::BelowDelta => "below-delta",
            Self::WordingOnly => "wording-only",
            Self::WordingFollowOn => "wording-follow-on",
            Self::Leaks => "leaks",
            Self::OrdinaryAbbreviation => "ordinary-abbreviation",
            Self::ToolTraceLinks => "tool-trace-links",
            Self::ToolTraceText => "tool-trace-text",
            Self::Prerequisites => "prerequisites",
        }
    }

    /// The vault of the row; the leak plants need the gaps of the wording vault.
    #[must_use]
    pub fn spec(self, size: Size) -> Spec {
        match self {
            // The last has no vault of its own.
            Self::NoSignal | Self::Prerequisites => Spec::no_signal(size),
            Self::PlantedSignal => Spec::planted(size),
            Self::BelowDelta => Spec::below_delta(size),
            Self::WordingOnly | Self::Leaks => Spec::wording_only(size),
            Self::WordingFollowOn => Spec::wording_follow_on(size),
            Self::OrdinaryAbbreviation => Spec::ordinary_abbreviation(size),
            Self::ToolTraceLinks => Spec::tool_trace_links(size),
            Self::ToolTraceText => Spec::tool_trace_text(size),
        }
    }
}

/// How large the rows are. [`Effort::registered`] is what section 14 asks for.
#[derive(Debug, Clone)]
pub struct Effort {
    /// Size of each vault.
    pub size: Size,
    /// Vaults of the four rows that repeat.
    pub vaults: u32,
    /// Repetitions of everything else.
    pub design: Design,
}

impl Effort {
    /// Full vaults, 20 where a row repeats, and the registered design.
    #[must_use]
    pub fn registered() -> Self {
        Self {
            size: Size::Full,
            vaults: 20,
            design: Design::default(),
        }
    }
}

/// What a row measured.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    /// The row.
    pub row: Row,
    /// Pages of each vault.
    pub pages: usize,
    /// Vaults used.
    pub vaults: u32,
    /// Fewest matched pairs in any of them.
    pub fewest_pairs: usize,
    /// Each condition of the pass mark, with what was measured, and whether it
    /// holds. `None` for figures that are only reported.
    pub figures: Vec<(String, Option<bool>)>,
    /// Whether every condition holds.
    pub passes: bool,
}

/// Write a synthetic vault with the mark that a rehearsal asks for.
///
/// # Errors
/// As [`synth::write`].
pub fn write(spec: &Spec, dir: &Path) -> std::io::Result<()> {
    synth::write(spec, dir, &Seeds::default())?;
    std::fs::write(dir.join(SYNTHETIC_MARK), "")
}

/// Generate a vault in a scratch folder, load it, draw the sample and hand it on.
fn with_vault<T>(
    spec: &Spec,
    design: &Design,
    work: impl FnOnce(&Drawn<'_>, &Seeds) -> Result<T, Error>,
) -> Result<T, Error> {
    let scratch = tempfile::tempdir().map_err(|e| Error::Io(std::env::temp_dir(), e))?;
    let dir = scratch.path();
    write(spec, dir).map_err(|e| Error::Io(dir.to_path_buf(), e))?;
    let snapshot = Snapshot::load(dir).map_err(|e| Error::Load(e.to_string()))?;
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let seeds = Seeds::rehearsal();
    let mut drawn = Drawn::new(&ground, &seeds, design.sample_size);
    let embedded = drawn.views.embed(&drawn.matching.items, &design.model);
    embedded.map_err(Error::Model)?;
    work(&drawn, &seeds)
}

/// The primary family and the plain AUCs of one vault.
struct Scored {
    pairs: usize,
    primary: Vec<Primary>,
    /// By level, then by method in the order of [`NAMES`].
    aucs: [[f64; 6]; 4],
}

fn score(drawn: &Drawn<'_>, seeds: &Seeds, design: &Design) -> Result<Scored, Error> {
    let items = &drawn.matching.items;
    let scores = Scores::new(items, &drawn.views)?;
    let mut aucs = [[0.0; 6]; 4];
    let kinds: Vec<Kind> = items
        .iter()
        .map(|i| {
            if i.linked {
                Kind::Linked
            } else {
                Kind::Unlinked
            }
        })
        .collect();
    let once = vec![1; items.len()];
    for (level, found) in scores.levels.iter().enumerate() {
        for (m, auc) in aucs[level].iter_mut().enumerate() {
            let column: Vec<_> = found.iter().map(|s| s[m]).collect();
            let parts = Ranking::try_new(&column)?.auc(&kinds, &once);
            *auc = parts.auc().ok_or(stats::Error::MissingKind(Kind::Linked))?;
        }
    }
    let input = Input {
        corpus: drawn.ground.corpus(),
        views: &drawn.views,
        items,
        scores: &scores,
        seeds,
        replicates: design.replicates,
    };
    Ok(Scored {
        pairs: drawn.matching.pairs(),
        primary: primary(&input)?.0,
        aucs,
    })
}

/// Column of a method in [`NAMES`].
fn column(method: &str) -> usize {
    let at = NAMES.iter().position(|n| *n == method);
    at.expect("a method of the protocol")
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, n) = values.fold((0.0, 0.0), |(sum, n), x| (sum + x, n + 1.0));
    sum / n
}

/// Many vaults of one kind, scored.
struct Repeated(Vec<Scored>);

impl Repeated {
    fn new(spec: &Spec, effort: &Effort) -> Result<Self, Error> {
        let vaults = (0..effort.vaults).map(|k| {
            let spec = spec.clone().replicate(k);
            with_vault(&spec, &effort.design, |drawn, seeds| {
                score(drawn, seeds, &effort.design)
            })
        });
        vaults.collect::<Result<_, _>>().map(Self)
    }

    fn auc(&self, level: usize, method: &str) -> f64 {
        mean(self.0.iter().map(|s| s.aucs[level][column(method)]))
    }

    fn gain(&self, method: &str) -> f64 {
        self.auc(3, method) - self.auc(3, "NL")
    }

    fn labelled(&self, method: &str, label: Recovery) -> usize {
        let results = self.0.iter().flat_map(|s| &s.primary);
        results
            .filter(|p| p.method == method && p.label == label)
            .count()
    }

    fn fewest_pairs(&self) -> usize {
        self.0.iter().map(|s| s.pairs).min().unwrap_or(0)
    }
}

/// Collects conditions.
#[derive(Default)]
struct Figures(Vec<(String, Option<bool>)>);

impl Figures {
    fn must(&mut self, what: String, holds: bool) {
        self.0.push((what, Some(holds)));
    }

    fn note(&mut self, what: String) {
        self.0.push((what, None));
    }

    /// A mean AUC near 0.5.
    fn chance(&mut self, vaults: &Repeated, method: &str, within: f64) {
        let auc = vaults.auc(3, method);
        self.must(
            format!("mean A_{method} at L3 {auc:.4}, within {within} of 0.5"),
            (auc - 0.5).abs() <= within,
        );
    }

    fn labels(&mut self, vaults: &Repeated) {
        for method in FAMILY {
            let [recovers, fails, undecided] =
                [Recovery::Recovers, Recovery::Fails, Recovery::Undecided]
                    .map(|label| vaults.labelled(method, label));
            self.note(format!(
                "{method}: mean gain {:+.4}; recovers {recovers}, fails {fails}, undecided \
                 {undecided}",
                vaults.gain(method)
            ));
        }
    }
}

/// Run one row.
///
/// # Errors
/// If a vault cannot be written, read or scored. A row that misses its mark is not
/// an error.
pub fn run(row: Row, effort: &Effort) -> Result<Outcome, Error> {
    let size = effort.size;
    let design = &effort.design;
    let mut figures = Figures::default();
    let vaults = if row.repeats() { effort.vaults } else { 1 };
    let fewest_pairs = match row {
        Row::NoSignal | Row::PlantedSignal | Row::BelowDelta | Row::WordingOnly => {
            let scored = Repeated::new(&row.spec(size), effort)?;
            repeated(row, &scored, vaults as usize, &mut figures);
            scored.fewest_pairs()
        }
        Row::WordingFollowOn => follow_on(effort, &mut figures)?,
        Row::Leaks => with_vault(&row.spec(size), design, |drawn, seeds| {
            leak_plants(drawn, seeds, design, &mut figures);
            Ok(drawn.matching.pairs())
        })?,
        Row::OrdinaryAbbreviation => with_vault(&row.spec(size), design, |drawn, _| {
            let residue = crate::residue::check(
                &drawn.matching.items,
                &drawn.views,
                drawn.ground.texts().names(),
                &drawn.ground.corpus().resolver,
            );
            let hits: usize = residue.hits.values().sum();
            figures.must(format!("7.3 finds {hits} names"), residue.is_clean());
            figures.must(
                format!("{} other-case forms counted", residue.other_case),
                residue.other_case > 0,
            );
            Ok(drawn.matching.pairs())
        })?,
        Row::ToolTraceLinks => with_vault(&row.spec(size), design, |drawn, seeds| {
            tool_links(drawn, seeds, design, &mut figures)?;
            Ok(drawn.matching.pairs())
        })?,
        Row::Prerequisites => prerequisites(size.pages(), &mut figures)?,
        Row::ToolTraceText => with_vault(&row.spec(size), design, |drawn, seeds| {
            let scored = score(drawn, seeds, design)?;
            for p in &scored.primary {
                let text = format!(
                    "{}: A {:.4}, gain {:+.4} [{:+.4}, {:+.4}], {:?}",
                    p.method,
                    p.auc,
                    p.gain.value,
                    p.gain.interval.lower,
                    p.gain.interval.upper,
                    p.label
                );
                if p.method == "TS" || p.method == "EM" {
                    figures.must(text, p.label == Recovery::Fails);
                } else {
                    figures.note(text);
                }
            }
            figures.note(format!("A_TS at L0 {:.4}", scored.aucs[0][column("TS")]));
            Ok(scored.pairs)
        })?,
    };
    let passes = figures.0.iter().all(|(_, holds)| *holds != Some(false));
    Ok(Outcome {
        row,
        pages: size.pages(),
        vaults,
        fewest_pairs,
        figures: figures.0,
        passes,
    })
}

/// The second question on graphs without and with planted groups.
fn prerequisites(pages: usize, figures: &mut Figures) -> Result<usize, Error> {
    let seeds = Seeds::rehearsal();
    let mut fewest = usize::MAX;
    for (groups, what) in [(false, "by popularity alone"), (true, "planted groups")] {
        let mut rng = seeds.indexed("q2/invented", u64::from(groups));
        let net = invented::net(pages, groups, &mut rng);
        let cases = invented::cases(&net, footing::CASES, &mut rng);
        fewest = fewest.min(cases.len());
        let report = footing::Report::new(&net, &footing::rank_all(&net, &cases), &seeds)?;
        for one in std::iter::once(&report.main).chain(&report.controls) {
            let interval = one.difference.interval;
            figures.note(format!(
                "{what}, {}: footing {:.4}, difference {:+.4} [{:+.4}, {:+.4}]",
                one.what,
                one.first_three["footing"],
                one.difference.value,
                interval.lower,
                interval.upper
            ));
        }
        figures.must(
            format!("{what}: {:?}", report.label),
            (report.label == footing::Label::Holds) == groups,
        );
        if groups {
            let (hidden, left) = (
                report.main.first_three["footing"],
                invented::leaking(&net, &cases),
            );
            figures.must(
                format!("link left in: footing {left:.4} against {hidden:.4}"),
                left > hidden,
            );
        }
    }
    Ok(fewest)
}

/// The marks of the four rows with many vaults.
fn repeated(row: Row, scored: &Repeated, vaults: usize, figures: &mut Figures) {
    figures.labels(scored);
    match row {
        Row::NoSignal => {
            figures.chance(scored, "NL", 0.01);
            for method in FAMILY {
                figures.chance(scored, method, 0.015);
                let n = scored.labelled(method, Recovery::Recovers);
                figures.must(format!("{method} recovers in {n}, never allowed"), n == 0);
            }
        }
        Row::PlantedSignal => {
            for method in FAMILY {
                let n = scored.labelled(method, Recovery::Recovers);
                figures.must(
                    format!("{method} recovers in {n} of {vaults}, all needed"),
                    n == vaults,
                );
            }
        }
        Row::BelowDelta => {
            // 18 of 20, in proportion for a shorter check.
            let needed = (vaults * 18).div_ceil(20);
            for method in FAMILY {
                let n = scored.labelled(method, Recovery::Recovers);
                figures.must(format!("{method} recovers in {n}, never allowed"), n == 0);
                let n = scored.labelled(method, Recovery::Fails);
                figures.must(
                    format!("{method} fails in {n} of {vaults}, {needed} needed"),
                    n >= needed,
                );
            }
        }
        _ => {
            for method in ["NM", "KW"] {
                let auc = scored.auc(0, method);
                figures.must(
                    format!("mean A_{method} at L0 {auc:.4}, above 0.55"),
                    auc > 0.55,
                );
            }
            for method in ["KW", "TS", "EM"] {
                figures.chance(scored, method, 0.01);
            }
        }
    }
}

/// The follow-on vault beside the wording vault of the same pages and links, and
/// the content plant on the latter.
fn follow_on(effort: &Effort, figures: &mut Figures) -> Result<usize, Error> {
    let design = &effort.design;
    let (without, plants) =
        with_vault(&Spec::wording_only(effort.size), design, |drawn, seeds| {
            let scored = score(drawn, seeds, design)?;
            let scores = Scores::new(&drawn.matching.items, &drawn.views)?;
            let plants = content::rows(&drawn.edited(), &scores, seeds, &design.leaks)?;
            Ok((scored, plants))
        })?;
    let with = with_vault(
        &Spec::wording_follow_on(effort.size),
        design,
        |drawn, seeds| score(drawn, seeds, design),
    )?;
    for method in ["KW", "TS", "EM"] {
        let [a, b] = [&without, &with].map(|s| s.aucs[3][column(method)]);
        figures.note(format!(
            "A_{method} at L3 {a:.4} without and {b:.4} with follow-on, change {:+.4}",
            b - a
        ));
    }
    for plant in plants {
        figures.note(format!(
            "content plant at {}%: A_KW {:+.4}, A_TS {:+.4}; gap check reached its limit in {} of \
             {} seeds",
            plant.percent, plant.change_kw, plant.change_ts, plant.gap_check_caught, plant.seeds
        ));
    }
    Ok(without.pairs.min(with.pairs))
}

fn leak_plants(drawn: &Drawn<'_>, seeds: &Seeds, design: &Design, figures: &mut Figures) {
    let leaks = leaks::check(&drawn.edited(), seeds, &design.leaks);
    if let Ok(gap) = &leaks.gap {
        figures.note(format!(
            "unplanted: gap AUC {:.4}, upper end {:.4}",
            gap.auc, gap.interval.upper
        ));
    }
    for row in &leaks.balance_plants {
        figures.note(format!(
            "balance, {} items: {} of {} caught",
            row.wanted, row.caught, row.planted_in_all
        ));
    }
    for row in &leaks.gap_plants {
        let upper = row.upper.map_or_else(String::new, |[low, high]| {
            format!(", upper end {low:.3} to {high:.3}")
        });
        figures.note(format!(
            "{} at {}%{}: caught in {} of {} seeds{upper}",
            row.plant.name(),
            row.percent,
            row.real_percent
                .map_or_else(String::new, |real| format!(" (really {real:.1}%)")),
            row.caught,
            row.seeds
        ));
    }
    for row in &leaks.name_plants {
        figures.note(format!(
            "name as {:?}, {} items: {} of {} caught",
            row.form, row.wanted, row.caught, row.planted_in_all
        ));
    }
    for row in &leaks.blind_plants {
        figures.note(format!(
            "blind {:?}: {} of {} caught",
            row.plant, row.caught, row.planted_in_all
        ));
    }
    let failures = leaks.failures(&design.leaks);
    figures.must(format!("failures: {failures:?}"), failures.is_empty());
}

fn tool_links(
    drawn: &Drawn<'_>,
    seeds: &Seeds,
    design: &Design,
    figures: &mut Figures,
) -> Result<(), Error> {
    let (shuffled, _) = shuffle_all(
        drawn.ground,
        &drawn.eligible,
        &drawn.matching,
        seeds,
        &design.shuffles,
    )?;
    for one in &shuffled.shuffles {
        for (version, against) in [("all", &one.all), ("eligible", &one.eligible)] {
            let sn = &against.sn;
            let text = format!(
                "{} {version} links ({:?}): A_SN {:.4} against {:.4}, difference {:+.4} [{:+.4}, \
                 {:+.4}], {:?}",
                one.shuffle,
                one.mixing,
                sn.real,
                sn.shuffled_mean,
                sn.difference,
                sn.interval.lower,
                sn.interval.upper,
                sn.label
            );
            match one.shuffle {
                "S1" => figures.must(text, sn.label == Some(AgainstShuffle::Exceeds)),
                "S3" => figures.must(text, sn.label == Some(AgainstShuffle::Vanishes)),
                _ => figures.note(text),
            }
        }
    }
    figures.must("SN is marked a trace".into(), shuffled.trace);
    Ok(())
}

/// Run rows one after the other, telling `done` of each with its seconds.
///
/// # Errors
/// As [`run`].
pub fn run_all(
    rows: &[Row],
    effort: &Effort,
    mut done: impl FnMut(&Outcome, f64),
) -> Result<Vec<Outcome>, Error> {
    let run_one = |row: &Row| {
        let start = Instant::now();
        let outcome = run(*row, effort)?;
        done(&outcome, start.elapsed().as_secs_f64());
        Ok(outcome)
    };
    rows.iter().map(run_one).collect()
}

/// The outcomes as a Markdown table.
#[must_use]
pub fn table(outcomes: &[Outcome]) -> String {
    let mut text = String::from(
        "| Test | Vaults | Pages | Fewest pairs | Measured | Passes |\n|---|---|---|---|---|---|\n",
    );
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
            "| {} | {} | {} | {} | {} | {} |",
            o.row.name(),
            o.vaults,
            o.pages,
            o.fewest_pairs,
            figures.join("; "),
            if o.passes { "yes" } else { "**no**" }
        );
    }
    text
}
