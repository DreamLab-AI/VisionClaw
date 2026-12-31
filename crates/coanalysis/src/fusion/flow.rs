//! The steps of the test and their order (`PROTOCOL-FUSION.md` section 7).
//!
//! 1. [`Fusion::prepare`]: `listing` is public, then the links to hide are drawn and
//!    checked. No score is computed.
//! 2. [`Fusion::score`]: the program makes `scoring` public, with the digest of the
//!    draw, and only then scores; `complete` is pushed with the report.
//!
//! [`Fusion::give_up`] ends a test that cannot be finished. There is no second one.
//!
//! The private folder, outside git, holds below `coanalysis-fusion-1`: `fusion.json`
//! (the freeze and the counts), `draw.jsonl` (the links to hide), `result/private/
//! links.jsonl` (what found each) and `result/public/` (the report).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::freeze::{check_table, is_registered, FusionFreeze};
use super::recovery::{Counts, Drawn, Scale, Scored};
use super::report::Report;
use super::{QUESTION, REGISTRATION, REPORT};
use crate::corpus::Snapshot;
use crate::eligible::Ground;
use crate::leaks::Failure;
use crate::run::screen_log::{may_list, may_score, Line, Log, State};
use crate::run::{now, FreezeError, REGISTERED_SNAPSHOT, SYNTHETIC_MARK};
use crate::screen::calls::digest;
use crate::screen::flow::{outside, parsed, pretty, read, report_digest, right_log, write};
use crate::screen::seen::Seen;
use crate::screen::Error;
use crate::seeds::Seeds;
use crate::text::Texts;

/// What came of [`Fusion::prepare`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// It is done.
    Done,
    /// The line `listing` was written into the log of the checkout. Commit it, push it,
    /// and take the step again: nothing else was done.
    PushFirst,
    /// The checks failed, by these names. Nothing may be scored.
    ChecksFailed(String),
}

/// Why a test is given up. Fixed words, so that nothing private gets into the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenUp {
    /// The program stops before it can give a report.
    ProgramFails,
    /// The snapshot, the draw or the report is lost or was changed.
    DataLost,
    /// The owner ends it.
    OwnerEndsIt,
}

impl GivenUp {
    /// Every reason.
    pub const ALL: [Self; 3] = [Self::ProgramFails, Self::DataLost, Self::OwnerEndsIt];

    /// The words of the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ProgramFails => "program-fails",
            Self::DataLost => "data-lost",
            Self::OwnerEndsIt => "owner-ends-it",
        }
    }
}

/// The snapshot of a test.
#[derive(Debug)]
pub struct Subject {
    snapshot: Snapshot,
    synthetic: bool,
    scale: Scale,
}

impl Subject {
    /// A real corpus, at the registered size: a new snapshot, for rules that are
    /// registered. Nothing is read otherwise.
    ///
    /// # Errors
    /// [`Error::Refused`] for a draft, for a made-up vault and for the snapshot that the
    /// recovery test has spent, or [`Error::Load`].
    pub fn real(root: &Path, rules: &str) -> Result<Self, Error> {
        is_registered(rules)?;
        if root.join(SYNTHETIC_MARK).is_file() {
            return Err(Error::Refused("this is a made-up vault: use --rehearsal"));
        }
        let snapshot = Snapshot::load(root).map_err(|e| Error::Load(e.to_string()))?;
        if snapshot.input_digest == REGISTERED_SNAPSHOT {
            return Err(Error::Refused(
                "this is the snapshot of the recovery test, which is spent",
            ));
        }
        Ok(Self {
            snapshot,
            synthetic: false,
            scale: Scale::Registered,
        })
    }

    /// A made-up vault, which holds the file [`SYNTHETIC_MARK`].
    ///
    /// # Errors
    /// [`Error::Load`], or [`Error::Refused`] for any other vault.
    pub fn rehearsal(root: &Path, scale: Scale) -> Result<Self, Error> {
        if !root.join(SYNTHETIC_MARK).is_file() {
            return Err(Error::Refused("a rehearsal needs a made-up vault"));
        }
        let snapshot = Snapshot::load(root).map_err(|e| Error::Load(e.to_string()))?;
        if snapshot.input_digest == REGISTERED_SNAPSHOT {
            return Err(Error::Refused("this is the registered real snapshot"));
        }
        Ok(Self {
            snapshot,
            synthetic: true,
            scale,
        })
    }

    /// The snapshot digest.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.snapshot.input_digest
    }

    /// Draw the links to hide and hand them to `then`.
    ///
    /// # Errors
    /// As [`Drawn::new`], or whatever `then` gives.
    pub fn with_draw<T>(
        &self,
        seeds: &Seeds,
        seen: &Seen,
        then: impl FnOnce(&Drawn<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let texts = Texts::new(&self.snapshot.corpus);
        let ground = Ground::new(&self.snapshot, &texts);
        then(&Drawn::new(
            &self.snapshot,
            &texts,
            &ground,
            seen,
            seeds,
            self.scale.sizes(),
        )?)
    }
}

/// What `fusion.json` holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct About {
    freeze: FusionFreeze,
    synthetic: bool,
    scale: Scale,
    counts: Counts,
}

/// A test in its private folder.
#[derive(Debug, Clone)]
pub struct Fusion {
    folder: PathBuf,
}

const ABOUT: &str = "fusion.json";
const DRAW: &str = "draw.jsonl";

fn right_subject(freeze: &FusionFreeze, subject: &Subject, seen: &Seen) -> Result<(), Error> {
    if freeze.snapshot != subject.digest() {
        return Err(FreezeError::Differs("snapshot").into());
    }
    if freeze.seen != seen.digest() {
        return Err(FreezeError::Differs("list of pairs seen before").into());
    }
    Ok(())
}

impl Fusion {
    /// Use the private folder `folder`, made if it is missing. It must lie outside
    /// every git work tree and outside `snapshot`.
    ///
    /// # Errors
    /// [`Error::Refused`] or [`Error::Io`].
    pub fn open(folder: &Path, snapshot: Option<&Path>) -> Result<Self, Error> {
        Ok(Self {
            folder: outside(folder, snapshot)?.join(QUESTION),
        })
    }

    /// Where its files are.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Draw the links to hide and check them, once `listing` is public.
    ///
    /// # Errors
    /// Any [`Error`]. Nothing is kept then.
    pub fn prepare(
        &self,
        subject: &Subject,
        freeze: &FusionFreeze,
        seen: &Seen,
        log: &mut Log,
    ) -> Result<Step, Error> {
        right_log(subject.synthetic, log)?;
        right_subject(freeze, subject, seen)?;
        if !subject.synthetic {
            is_public_freeze(freeze, seen, log)?;
        }
        if self.folder.exists() {
            return Err(Error::Refused("this folder holds a draw already"));
        }
        let bound = freeze.digest();
        may_list(&log.lines()?, &bound)?;
        let line = |state| Line::new(QUESTION, &freeze.snapshot, &bound, state);
        if !log.on_remote(&line(State::Listing))? {
            return Ok(Step::PushFirst);
        }
        let (seeds, sizes) = (Seeds::new(freeze.master()), subject.scale.sizes());
        let (counts, text, failures) = subject.with_draw(&seeds, seen, |drawn| {
            // Checks on too few pairs would say nothing.
            let failures = if drawn.counts.hidden < sizes.fewest_hidden {
                vec!["too few links to hide".to_owned()]
            } else {
                let failures = drawn.check(&seeds);
                failures.iter().map(name_of).collect()
            };
            Ok((drawn.counts.clone(), drawn.text(), failures))
        })?;
        if !failures.is_empty() {
            let reasons = failures.join("; ");
            let mut line = line(State::ChecksFailed);
            line.reason = Some(reasons.clone());
            log.on_remote(&line)?;
            return Ok(Step::ChecksFailed(reasons));
        }
        let about = About {
            freeze: freeze.clone(),
            synthetic: subject.synthetic,
            scale: subject.scale,
            counts,
        };
        let partial = self.folder.with_extension("partial");
        write(&partial.join(DRAW), &text)?;
        write(&partial.join(ABOUT), &pretty(&about))?;
        std::fs::rename(&partial, &self.folder).map_err(|e| Error::Io(partial.clone(), e))?;
        Ok(Step::Done)
    }

    fn about(&self) -> Result<About, Error> {
        if !self.folder.join(ABOUT).is_file() {
            return Err(Error::Refused("nothing was prepared in this folder"));
        }
        parsed(&self.folder.join(ABOUT))
    }

    /// Score the lists. `scoring` is pushed first, with the digest of the draw, and
    /// `complete` with the report. If the program stops on the way, the same command goes
    /// on: the same code, seed and draw can only give the same report.
    ///
    /// # Errors
    /// [`Error::Refused`] if nothing was prepared or the log forbids it, or any other
    /// [`Error`].
    pub fn score(&self, subject: &Subject, seen: &Seen, log: &mut Log) -> Result<(), Error> {
        let about = self.about()?;
        let freeze = &about.freeze;
        right_log(about.synthetic, log)?;
        if (subject.synthetic, subject.scale) != (about.synthetic, about.scale) {
            return Err(Error::Refused("the draw is of another sort of test"));
        }
        right_subject(freeze, subject, seen)?;
        let again = FusionFreeze::compute(
            subject.digest(),
            seen,
            freeze.seed.clone(),
            freeze.source.clone(),
        )?;
        if again != *freeze {
            return Err(FreezeError::Differs("code, rules or machine").into());
        }
        let text = read(&self.folder.join(DRAW))?;
        let (bound, draw) = (freeze.digest(), digest(&text));
        may_score(&log.lines()?, &bound, &draw)?;
        let line = |state| Line {
            list: Some(draw.clone()),
            ..Line::new(QUESTION, &freeze.snapshot, &bound, state)
        };
        if self.result()?.is_none() {
            let seeds = Seeds::new(freeze.master());
            let scored = subject.with_draw(&seeds, seen, |drawn| {
                if drawn.text() != text || drawn.counts != about.counts {
                    return Err(Error::Input("the draw is not the one that was checked"));
                }
                log.publish(&line(State::Scoring), &[])?;
                drawn.score(&seeds)
            })?;
            self.keep(&about, &scored)?;
        }
        let files = self.result()?.ok_or(Error::Refused("the report is lost"))?;
        let complete = Line {
            report: Some(report_digest(&files)),
            ..line(State::Complete)
        };
        Ok(log.publish(&complete, &files)?)
    }

    /// Write the result, all of it or nothing.
    fn keep(&self, about: &About, scored: &Scored) -> Result<(), Error> {
        let sizes = about.scale.sizes();
        let report = Report::new(
            &about.freeze,
            about.synthetic,
            &about.counts,
            scored,
            &sizes,
        );
        let links = scored.lists.links.iter();
        let links = links.map(|link| serde_json::to_string(link).expect("plain data") + "\n");
        let partial = self.folder.join("result.partial");
        write(
            &partial.join("private/links.jsonl"),
            &links.collect::<String>(),
        )?;
        write(
            &partial.join(format!("public/{REPORT}.json")),
            &pretty(&report),
        )?;
        write(
            &partial.join(format!("public/{REPORT}.md")),
            &report.markdown(),
        )?;
        std::fs::rename(&partial, self.folder.join("result"))
            .map_err(|e| Error::Io(partial.clone(), e))
    }

    /// The public files of the report, by name, if there is one.
    fn result(&self) -> Result<Option<Vec<(String, String)>>, Error> {
        let folder = self.folder.join("result");
        if !folder.exists() {
            return Ok(None);
        }
        let files = ["json", "md"].map(|end| {
            let name = format!("{REPORT}.{end}");
            read(&folder.join("public").join(&name)).map(|text| (name, text))
        });
        files.into_iter().collect::<Result<_, _>>().map(Some)
    }

    /// Push the line that the test is given up. If a report was made, it is published
    /// with the line.
    ///
    /// # Errors
    /// [`Error::Refused`] if no test is open, or if the push fails.
    pub fn give_up(&self, why: GivenUp, log: &mut Log) -> Result<(), Error> {
        // The folder may be what is lost.
        if let Ok(about) = self.about() {
            right_log(about.synthetic, log)?;
        }
        let mut line = match log.lines()?.pop() {
            Some(l) if [State::Listing, State::Scoring].contains(&l.state) => l,
            _ => return Err(Error::Refused("no test is open")),
        };
        let files = self.result()?.unwrap_or_default();
        line.state = State::Void;
        line.time = now();
        line.report = (!files.is_empty()).then(|| report_digest(&files));
        line.reason = Some(why.name().to_owned());
        Ok(log.publish(&line, &files)?)
    }
}

/// A failed check as the reports of the kit name it.
fn name_of(failure: &Failure) -> String {
    let name = serde_json::to_value(failure).expect("a word");
    name.as_str().unwrap_or_default().to_owned()
}

/// The rules are registered, the freeze is on the remote as it is here, its seed holds,
/// its source was chosen by the seed's round, the code was not changed since, the rules
/// name these seen pairs, and the table of synthetic tests is of this code.
fn is_public_freeze(freeze: &FusionFreeze, seen: &Seen, log: &mut Log) -> Result<(), Error> {
    let rules = log.published(REGISTRATION.rules)?.unwrap_or_default();
    is_registered(&rules)?;
    if log.published(REGISTRATION.freeze)?.as_ref() != Some(&freeze.to_json()) {
        let why = "it is not on the remote branch as computed here";
        return Err(FreezeError::Missing(why.into()).into());
    }
    let (Some(seed), Some(source)) = (&freeze.seed, &freeze.source) else {
        return Err(Error::Refused(
            "a real test needs its seed from the beacon and its source",
        ));
    };
    seed.check()?;
    if source.due != crate::run::utc(crate::screen::beacon::due(seed.beacon.round)) {
        return Err(FreezeError::Differs("second that chooses the source").into());
    }
    if log.registered()?.as_ref() != Some(&seed.registered) {
        return Err(FreezeError::Differs("registering commit").into());
    }
    seen.is_named_in(&rules)?;
    let table = log.published(REGISTRATION.tests)?;
    Ok(check_table(&table.unwrap_or_default(), &freeze.code)?)
}
