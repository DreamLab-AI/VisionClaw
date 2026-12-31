//! The kit tried on made-up vaults and on drawn outcomes (`PROTOCOL-FUSION.md` section
//! 6). Every vault is written to disk, loaded, drawn, checked and scored as a real
//! snapshot would be.

use super::flow::Subject;
use super::freeze::FusionFreeze;
use super::measure::{Comparison, Label, Mark};
use super::power::{trials, Setting};
use super::recovery::{Scale, Scored};
use super::FUSED;
use crate::run::synthetic::write;
use crate::screen::seen::Seen;
use crate::screen::Error;
use crate::seeds::Seeds;
use crate::synth::{Size, Spec};

/// A row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// Links that follow both shared neighbours and shared words: a gain.
    Gain,
    /// Links that follow communities alone: fusing with a method of words does harm.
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

/// A made-up vault, drawn, checked and scored.
///
/// # Errors
/// If the vault cannot be written, loaded or scored.
pub fn score(spec: &Spec, scale: Scale) -> Result<(Vec<String>, Scored), Error> {
    let dir = tempfile::tempdir().map_err(|e| Error::Io(std::env::temp_dir(), e))?;
    write(spec, dir.path()).map_err(|e| Error::Io(dir.path().to_path_buf(), e))?;
    let subject = Subject::rehearsal(dir.path(), scale)?;
    let seen = Seen::none();
    let freeze = FusionFreeze::compute(subject.digest(), &seen, None, None)?;
    let seeds = Seeds::new(freeze.master());
    subject.with_draw(&seeds, &seen, |drawn| {
        let failures = drawn.check(&seeds);
        let failures = failures.iter().map(|f| format!("{f:?}")).collect();
        Ok((failures, drawn.score(&seeds)?))
    })
}

fn in_words(of: &Comparison, scale: Scale) -> String {
    let sizes = scale.sizes();
    let marks: Vec<&str> = of.marks.iter().map(|mark| mark.text()).collect();
    let marks = if marks.is_empty() {
        String::new()
    } else {
        format!(" [{}]", marks.join("; "))
    };
    let [one, two] = of.parts;
    format!(
        "{} at {}: {} found, {} {}, {} {}: {}{marks}",
        of.list.name(),
        sizes.lengths[of.length],
        of.finds,
        one.part.name(),
        one.finds,
        two.part.name(),
        two.finds,
        of.label.text()
    )
}

/// Run one row.
///
/// # Errors
/// As [`score`].
pub fn run(row: Row, effort: &Effort) -> Result<Outcome, Error> {
    let mut figures = Vec::new();
    let mut pages = 0;
    if let Some(spec) = row.spec(effort.size) {
        pages = spec.size.pages();
        let (failures, scored) = score(&spec, effort.scale)?;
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
            figures.push((in_words(of, effort.scale), expected(row, of)));
        }
    } else {
        drawn(row, effort, &mut figures);
    }
    Ok(Outcome {
        row,
        pages,
        passes: figures.iter().all(|(_, holds)| *holds != Some(false)),
        figures,
    })
}

fn is_marked(of: &Comparison) -> bool {
    of.marks.contains(&Mark::LeftoverWording)
}

/// Whether a comparison came out as planted; `None` if nothing is asked of it.
fn expected(row: Row, of: &Comparison) -> Option<bool> {
    let primary = of.list == FUSED[0];
    match row {
        Row::Gain => (primary && of.length == 1).then(|| of.counts()),
        Row::Harm => (of.length == 1).then_some(of.label == Label::Worse),
        Row::NoSignal => Some(!of.counts()),
        Row::Leak if primary && of.length == 1 => Some(of.label.is_gain() && is_marked(of)),
        Row::Leak => Some(!of.label.is_gain() || is_marked(of)),
        _ => None,
    }
}

/// The rows of drawn outcomes, at the longer length.
fn drawn(row: Row, effort: &Effort, figures: &mut Vec<(String, Option<bool>)>) {
    let ratio = match row {
        Row::DrawnNone => 1.0,
        Row::DrawnLeast => super::measure::RATIO,
        Row::DrawnGain => 1.5,
        _ => 0.75,
    };
    let sizes = Scale::Registered.sizes();
    let setting = Setting {
        hidden: 15_000,
        places: sizes.lengths[1],
        rounds: sizes.rounds,
        per_hundred: 4.0,
        weaker: 0.8,
        ratio,
    };
    let found = trials(&setting, &sizes, effort.trials);
    // 1.25% and 0.625% are allowed; four standard errors of the trials are added.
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
            say("called better", better, Some(better <= at_most(0.0125)));
            say("called worse", worse, Some(worse <= at_most(0.0125)));
            say("called no gain worth having", none, None);
        }
        Row::DrawnLeast => {
            say(
                "called better by the minimum gain",
                least,
                Some(least <= at_most(0.0125)),
            );
            say(
                "called no gain worth having",
                none,
                Some(none <= at_most(0.0125)),
            );
            say("called better", better, None);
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
    use super::*;

    #[test]
    fn drawn_outcomes_come_out_as_planted() {
        for row in Row::ALL.into_iter().filter(|row| row.pages() == 0) {
            let outcome = run(row, &Effort::small()).unwrap();
            assert!(outcome.passes, "{outcome:?}");
            assert!(outcome.figures.iter().any(|(_, holds)| holds.is_some()));
        }
    }

    #[test]
    fn a_vault_without_a_signal_gives_no_gain() {
        let outcome = run(Row::NoSignal, &Effort::small()).unwrap();
        assert!(outcome.passes, "{outcome:?}");
    }
}
