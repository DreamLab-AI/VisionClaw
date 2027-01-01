//! The kit tried on made-up vaults and on drawn outcomes (`PROTOCOL-FUSION.md` section
//! 6). Every vault is written to disk, loaded, drawn, checked and scored as a real
//! snapshot would be.

use super::flow::Subject;
use super::freeze::FusionFreeze;
use super::measure::{Comparison, Label, Link, Mark, Ratio, PRIMARY};
use super::power::{trials, Setting};
use super::recovery::{Scale, Scored};
use crate::run::synthetic::write_with;
use crate::screen::seen::Seen;
use crate::screen::Error;
use crate::seeds::Seeds;
use crate::synth::{Size, Spec};

/// A row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Links that follow both shared neighbours and shared words: a gain.
    Gain,
    /// Links that follow communities alone: fusing with a method of words does harm, and
    /// no gain without a mark may show at either length.
    Harm,
    /// Links that follow degree and domain alone: nothing to find.
    NoSignal,
    /// Links that follow communities a little, and words about the linked page that survive
    /// hiding: the fused list seems to gain, and the gain carries the mark.
    Leak,
    /// Drawn outcomes: no gain.
    DrawnNone,
    /// Drawn outcomes: a true gain of exactly the least worth having.
    DrawnLeast,
    /// Drawn outcomes: a gain of half as many finds again.
    DrawnGain,
    /// Drawn outcomes: three finds for every four of the better part.
    DrawnHarm,
}

impl Row {
    /// Every row.
    pub const ALL: [Self; 8] = [
        Self::Gain,
        Self::Harm,
        Self::NoSignal,
        Self::Leak,
        Self::DrawnNone,
        Self::DrawnLeast,
        Self::DrawnGain,
        Self::DrawnHarm,
    ];

    /// Its name on the command line.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Gain => "gain",
            Self::Harm => "harm",
            Self::NoSignal => "no-signal",
            Self::Leak => "leak",
            Self::DrawnNone => "drawn-no-gain",
            Self::DrawnLeast => "drawn-least-gain",
            Self::DrawnGain => "drawn-gain",
            Self::DrawnHarm => "drawn-harm",
        }
    }

    /// Its vault, if it has one.
    #[must_use]
    pub fn spec(self, size: Size) -> Option<Spec> {
        let mut spec = Spec::planted(size);
        match self {
            Self::Gain => {
                // Topics of few pages, and bodies full of their words.
                spec.topic_size = 20;
                spec.words.topic_share = 0.6;
            }
            Self::Harm => {
                spec.links.community = 0.5;
                spec.links.topic = 0.0;
            }
            Self::NoSignal => spec = Spec::no_signal(size),
            Self::Leak => {
                spec.links.topic = 0.0;
                spec.naming = Spec::wording_follow_on(size).naming;
            }
            _ => return None,
        }
        if self != Self::Leak {
            // As the real corpus has: some bodies name the linked page.
            spec.naming.share = 0.3;
        }
        Some(spec)
    }

    /// Pages of its vault in the registered table; 0 for the rows without one.
    #[must_use]
    pub fn pages(self) -> usize {
        self.spec(Size::Full).map_or(0, |spec| spec.size.pages())
    }
}

/// How much is computed.
#[derive(Debug, Clone, Copy)]
pub struct Effort {
    /// Size of the vaults.
    pub size: Size,
    /// Scale of the test on them.
    pub scale: Scale,
    /// Drawn tests per row without a vault.
    pub trials: u32,
}

impl Effort {
    /// What the freeze asks for.
    #[must_use]
    pub fn registered() -> Self {
        Self {
            size: Size::Full,
            scale: Scale::Registered,
            trials: 2_000,
        }
    }

    /// For quick tests.
    #[must_use]
    pub fn small() -> Self {
        Self {
            size: Size::Small,
            scale: Scale::Small,
            trials: 100,
        }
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

/// A made-up vault, drawn, checked and scored. `fresh` is the master seed of the vault
/// and of every draw; without it they have the seeds of the tests.
///
/// # Errors
/// If the vault cannot be written, loaded or scored.
pub fn score(
    spec: &Spec,
    scale: Scale,
    fresh: Option<u64>,
) -> Result<(Vec<String>, Scored), Error> {
    let dir = tempfile::tempdir().map_err(|e| Error::Io(std::env::temp_dir(), e))?;
    let vault = fresh.map_or_else(Seeds::default, Seeds::new);
    write_with(spec, dir.path(), &vault).map_err(|e| Error::Io(dir.path().to_path_buf(), e))?;
    let subject = Subject::rehearsal(dir.path(), None, scale)?;
    let seen = Seen::none();
    let freeze = FusionFreeze::compute(subject.digest(), &seen, None, None)?;
    let seeds = Seeds::new(fresh.unwrap_or(freeze.master()));
    subject.with_draw(&seeds, &seen, |drawn| {
        let failures = drawn.check(&seeds);
        let failures = failures.iter().map(|f| format!("{f:?}")).collect();
        Ok((failures, drawn.score(&seeds)?))
    })
}

/// A comparison in words. The label is given for every one, as if each were registered:
/// the vaults are made up, and a gain where none was planted must show at any length.
fn in_words(of: &Comparison, links: &[Link], scale: Scale) -> String {
    let sizes = scale.sizes();
    let marks: Vec<&str> = of.marks.iter().map(|mark| mark.text()).collect();
    let marks = if marks.is_empty() {
        String::new()
    } else {
        format!(" [{}]", marks.join("; "))
    };
    let [one, two] = of.parts;
    let [over_one, over_two, over_control] = of.ratios(links).map(Ratio::text);
    format!(
        "{} at {}: {} found, {} {}, {} {}, shuffled {:.0}; without loss of text {}, {} and {}: \
         {}{marks}; ratio {over_one} over {}, {over_two} over {}, {over_control} over shuffled",
        of.list.name(),
        sizes.lengths[of.length],
        of.finds,
        one.part.name(),
        one.finds,
        two.part.name(),
        two.finds,
        of.control.finds,
        of.clean[0],
        of.clean[1],
        of.clean[2],
        of.label.text(),
        one.part.name(),
        two.part.name(),
    )
}

/// Run one row, with the seeds of [`score`].
///
/// # Errors
/// As [`score`].
pub fn run(row: Row, effort: &Effort, fresh: Option<u64>) -> Result<Outcome, Error> {
    let mut figures = Vec::new();
    let mut pages = 0;
    if let Some(spec) = row.spec(effort.size) {
        pages = spec.size.pages();
        let (failures, scored) = score(&spec, effort.scale, fresh)?;
        figures.push((
            format!("leak checks failed: {failures:?}"),
            Some(failures.is_empty()),
        ));
        let lists = &scored.lists;
        let whole = lists.links.iter().filter(|l| l.no_text_lost).count();
        figures.push((
            format!(
                "{} links hidden, {whole} without loss of text; smallest pool {}",
                lists.links.len(),
                lists.smallest_pool
            ),
            None,
        ));
        for of in &scored.comparisons {
            figures.push((in_words(of, &lists.links, effort.scale), expected(row, of)));
        }
    } else {
        drawn(row, effort, fresh, &mut figures);
    }
    Ok(Outcome {
        row,
        pages,
        passes: figures.iter().all(|(_, holds)| *holds != Some(false)),
        figures,
    })
}

/// Whether a comparison came out as planted; `None` if nothing is asked of it. A gain
/// that carries no mark, of whatever size and at either length, is wrong wherever none
/// was planted.
fn expected(row: Row, of: &Comparison) -> Option<bool> {
    let worded = of.label.is_gain() && of.marks.contains(&Mark::LeftoverWording);
    match row {
        Row::Gain => of.is_primary().then(|| of.counts()),
        Row::Harm if of.length == PRIMARY => Some(of.label == Label::Worse),
        Row::Harm | Row::NoSignal => Some(!of.is_unmarked_gain()),
        Row::Leak if of.is_primary() => Some(worded),
        Row::Leak => Some(!of.is_unmarked_gain()),
        _ => None,
    }
}

/// The rows of drawn outcomes, at the longer length.
fn drawn(row: Row, effort: &Effort, fresh: Option<u64>, figures: &mut Vec<(String, Option<bool>)>) {
    let ratio = match row {
        Row::DrawnNone => 1.0,
        Row::DrawnLeast => super::measure::RATIO,
        Row::DrawnGain => 1.5,
        _ => 0.75,
    };
    let sizes = Scale::Registered.sizes();
    let setting = Setting {
        hidden: 19_500,
        places: sizes.lengths[PRIMARY],
        rounds: sizes.rounds,
        per_hundred: 4.0,
        weaker: 0.8,
        ratio,
        // No gain comes from anything but the words, and none from leftover ones.
        control: 0.0,
        clean: 1.0,
    };
    let seeds = fresh.map_or_else(Seeds::rehearsal, Seeds::new);
    let found = trials(&setting, &sizes, effort.trials, &seeds);
    // Without a gain, 2.5% are allowed for both sorts of error, and four standard errors of
    // the trials are added. A true gain of exactly the minimum is estimated above it in
    // about half of tests, which is the price of a claim on the estimate.
    let at_most = |allowed: f64| {
        allowed + 4.0 * (allowed * (1.0 - allowed) / f64::from(effort.trials)).sqrt()
    };
    let mut say = |what: &str, share: f64, holds: Option<bool>| {
        figures.push((format!("{what}: {:.1}%", 100.0 * share), holds));
    };
    let (better, least) = (found.better(), found.share(Label::WorthHaving));
    let (none, worse) = (found.share(Label::NoGain), found.share(Label::Worse));
    match row {
        Row::DrawnNone => {
            say("called better", better, Some(better <= at_most(0.025)));
            say("called worse", worse, Some(worse <= at_most(0.025)));
            say(
                "called better by the minimum gain",
                least,
                Some(least <= at_most(0.025)),
            );
            say("called no gain shown", none, None);
        }
        Row::DrawnLeast => {
            say(
                "called better by the minimum gain",
                least,
                Some((0.4..=0.6).contains(&least)),
            );
            say("called better", better, Some(better >= 0.95));
            say("called no gain shown", none, None);
        }
        Row::DrawnGain => {
            say("called better", better, Some(better >= 0.95));
            say(
                "called better by the minimum gain",
                least,
                Some(least >= 0.8),
            );
        }
        _ => {
            say("called worse", worse, Some(worse >= 0.8));
            say("called better", better, Some(better == 0.0));
        }
    }
}

/// The outcomes as a Markdown table.
#[must_use]
pub fn table(outcomes: &[Outcome]) -> String {
    let mut text = String::from("| Row | Pages | Found | Passes |\n|---|---|---|---|\n");
    for of in outcomes {
        let figures = of.figures.iter().map(|(figure, holds)| match holds {
            Some(true) => format!("{figure} (as planted)"),
            Some(false) => format!("**{figure} (NOT as planted)**"),
            None => figure.clone(),
        });
        let figures: Vec<String> = figures.collect();
        let passes = if of.passes { "yes" } else { "**no**" };
        text.push_str(&format!(
            "| {} | {} | {} | {passes} |\n",
            of.row.name(),
            of.pages,
            figures.join("<br>")
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::super::{FUSED, LISTS};
    use super::*;

    #[test]
    fn drawn_outcomes_come_out_as_planted() {
        for row in Row::ALL.into_iter().filter(|row| row.pages() == 0) {
            let outcome = run(row, &Effort::small(), None).unwrap();
            assert!(outcome.passes, "{outcome:?}");
            assert!(outcome.figures.iter().any(|(_, holds)| holds.is_some()));
        }
    }

    /// A gain where none was planted fails its row at either length, unless it is marked.
    #[test]
    fn a_false_gain_fails_its_row_at_both_lengths() {
        // The fused lists find 200 links and nothing else does. The
        // control finds the same links, or none.
        let all = |control: f64| {
            let link = |i: u32| {
                let mut found = [[false; 2]; LISTS];
                for list in FUSED {
                    found[list as usize] = [i < 200; 2];
                }
                Link {
                    pages: [2 * i, 2 * i + 1],
                    round: i as usize % 20,
                    no_text_lost: true,
                    in_pool: true,
                    found,
                    shuffled: [[if i < 200 { control } else { 0.0 }; 2]; 2],
                }
            };
            let links: Vec<Link> = (0..10_000).map(link).collect();
            Comparison::all(&links, 50, None)
        };
        for of in all(0.0) {
            for row in [Row::Harm, Row::NoSignal, Row::Leak] {
                assert_eq!(expected(row, &of), Some(false), "{row:?} {of:?}");
            }
            assert_eq!(expected(Row::Gain, &of), of.is_primary().then_some(true));
        }
        for of in all(1.0).iter().filter(|of| of.length != PRIMARY) {
            assert_eq!(expected(Row::Harm, of), Some(true), "{of:?}");
        }
    }

    #[test]
    fn a_vault_without_a_signal_gives_no_gain() {
        let outcome = run(Row::NoSignal, &Effort::small(), None).unwrap();
        assert!(outcome.passes, "{outcome:?}");
    }
}
