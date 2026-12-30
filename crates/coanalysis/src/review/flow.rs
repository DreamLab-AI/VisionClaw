//! The steps of a review and their order (`PROTOCOL-BLIND-REVIEW.md` section 11).
//!
//! 1. [`Review::prepare`]: `listing` is public, then the list is made and checked.
//! 2. [`Review::start`]: `reviewing` is public, with the digest of the list, then the
//!    packs are written.
//! 3. [`Review::collect`]: a reviewer's file is checked and kept.
//! 4. [`Review::score`]: once, when every reviewer has handed in.
//!
//! [`Review::give_up`] ends a review that cannot be finished.
//!
//! # What is written
//!
//! All of it below `coanalysis-blind-1` in the private folder, readable by its owner
//! alone:
//!
//! | Path | Holds |
//! |---|---|
//! | `review.json` | the freeze, the counts and the checks |
//! | `list.json` | the items as shown, in the order of their numbers |
//! | `key/key.json` | arms, page ids and reviewers of each item: for no reviewer |
//! | `packs/R1.html` | the file for a reviewer |
//! | `collected/R1.json` | what that reviewer handed in last |
//! | `result/private/items.jsonl` | each item with its verdicts and outcome |
//! | `result/private/revisions.jsonl` | changes of mind |
//! | `result/public/` | the report |

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::draw::{draw, master, Counts, Drawn, Key, Plan, Shown, Sizes};
use super::freeze::{check_table, seen_digest, Decisions, ReviewFreeze, Which};
use super::leak::{self, Checks};
use super::opening::Openings;
use super::pack::{code, Pack};
use super::report::{self, Report};
use super::verdict::{Filled, Outcome};
use super::{Error, QUESTION};
use crate::corpus::Snapshot;
use crate::hex;
use crate::run::review_log::{may_finish, may_list, Line, Log, State, RESULTS};
use crate::run::{FreezeError, Private, REGISTERED_SNAPSHOT, SYNTHETIC_MARK};
use crate::seeds::Seeds;
use crate::text::Texts;

/// What came of a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// It is done.
    Done,
    /// A line was written into the log of the checkout. Commit it, push it, and take
    /// the step again: nothing else was done.
    PushFirst(State),
    /// The checks failed, by these names. Nobody may be shown an item.
    ChecksFailed(Vec<&'static str>),
}

/// Why a review is given up. Fixed words, so that nothing private gets into the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenUp {
    /// A reviewer cannot finish.
    ReviewerLeft,
    /// Somebody learnt what the key says, or the reviewers talked.
    NotBlind,
    /// Items, answers or key are lost or were changed.
    DataLost,
    /// The owner ends it.
    OwnerEndsIt,
}

impl GivenUp {
    /// Every reason.
    pub const ALL: [Self; 4] = [
        Self::ReviewerLeft,
        Self::NotBlind,
        Self::DataLost,
        Self::OwnerEndsIt,
    ];

    /// The words of the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ReviewerLeft => "reviewer-left",
            Self::NotBlind => "not-blind",
            Self::DataLost => "data-lost",
            Self::OwnerEndsIt => "owner-ends-it",
        }
    }
}

/// What `review.json` holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct About {
    freeze: ReviewFreeze,
    synthetic: bool,
    replicates: usize,
    counts: Counts,
    checks: Checks,
}

/// The snapshot of a review.
#[derive(Debug)]
pub struct Subject {
    snapshot: Snapshot,
    synthetic: bool,
    sizes: Sizes,
}

impl Subject {
    /// The real corpus, at the registered size.
    ///
    /// # Errors
    /// [`Error::Load`], or [`Error::Refused`] for a made-up vault.
    pub fn real(root: &Path) -> Result<Self, Error> {
        if root.join(SYNTHETIC_MARK).is_file() {
            return Err(Error::Refused("this is a made-up vault: use --rehearsal"));
        }
        Ok(Self {
            snapshot: Snapshot::load(root).map_err(|e| Error::Load(e.to_string()))?,
            synthetic: false,
            sizes: Sizes::default(),
        })
    }

    /// A made-up vault, which holds the file [`SYNTHETIC_MARK`].
    ///
    /// # Errors
    /// [`Error::Load`], or [`Error::Refused`] for any other vault.
    pub fn rehearsal(root: &Path, sizes: Sizes) -> Result<Self, Error> {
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
            sizes,
        })
    }

    /// The snapshot digest.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.snapshot.input_digest
    }

    /// The public pages.
    #[must_use]
    pub fn corpus(&self) -> &crate::corpus::Corpus {
        &self.snapshot.corpus
    }

    /// Draw the list and check it, without a log or files.
    ///
    /// # Errors
    /// As [`draw()`].
    pub fn list(&self, freeze: &ReviewFreeze, seen: &[[String; 2]]) -> Result<Made, Error> {
        // A made-up vault keeps its list when the code changes.
        let master = if self.synthetic {
            master("rehearsal", "rehearsal")
        } else {
            master(&freeze.rules_commit, &freeze.code)
        };
        let recovery = if self.synthetic {
            Some(Seeds::rehearsal())
        } else {
            (freeze.snapshot == REGISTERED_SNAPSHOT).then(Seeds::default)
        };
        let drawn = draw(
            &self.snapshot,
            &Plan {
                master,
                recovery,
                seen,
                sizes: self.sizes,
                reviewers: freeze.decisions.reviewers,
            },
        )?;
        let checks = self.check(&drawn, &Seeds::new(master));
        Ok(Made {
            drawn,
            checks,
            master,
        })
    }

    /// Section 7, on the items as they are.
    #[must_use]
    pub fn check(&self, drawn: &Drawn, seeds: &Seeds) -> Checks {
        let corpus = &self.snapshot.corpus;
        let texts = Texts::new(corpus);
        let openings = Openings::new(corpus, &texts);
        let pages = corpus.pages.len() as u32;
        let found = leak::classifier(pages, &drawn.checked, seeds, self.sizes.replicates);
        Checks {
            not_the_opening: leak::not_the_opening(&drawn.shown, &drawn.key, &openings),
            names: leak::names(&drawn.shown, &drawn.key, corpus, &texts),
            auc: found.map(|(auc, _)| auc),
            upper: found.map(|(_, upper)| upper),
        }
    }
}

/// A list with its checks.
#[derive(Debug)]
pub struct Made {
    /// The list and its key.
    pub drawn: Drawn,
    /// What the checks found.
    pub checks: Checks,
    /// The master seed.
    pub master: u64,
}

/// A review in its private folder.
#[derive(Debug, Clone)]
pub struct Review {
    folder: PathBuf,
}

fn write(path: &Path, text: &str) -> Result<(), Error> {
    let io = |e| Error::Io(path.to_path_buf(), e);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    std::fs::write(path, text).map_err(io)
}

fn read(path: &Path) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|e| Error::Io(path.to_path_buf(), e))
}

fn pretty<T: Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).expect("plain data") + "\n"
}

fn parsed<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let bad = |_| Error::Input("a file of the private folder cannot be read back");
    serde_json::from_str(&read(path)?).map_err(bad)
}

/// SHA-256 over the texts of the list and its key.
fn list_digest(list: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    for text in [list, key] {
        hasher.update((text.len() as u64).to_be_bytes());
        hasher.update(text);
    }
    hex(&hasher.finalize())
}

/// What a prepared review holds.
struct Prepared {
    about: About,
    shown: Vec<Shown>,
    key: Vec<Key>,
    digest: String,
}

impl Prepared {
    fn seeds(&self) -> Seeds {
        let freeze = &self.about.freeze;
        Seeds::new(if self.about.synthetic {
            master("rehearsal", "rehearsal")
        } else {
            master(&freeze.rules_commit, &freeze.code)
        })
    }

    fn pack(&self, at: u8) -> Pack {
        let about = &self.about;
        Pack::new(
            &self.shown,
            &self.key,
            at,
            &self.seeds(),
            about.freeze.decisions.outside_sources,
            about.synthetic,
        )
    }

    fn line(&self, state: State) -> Line {
        let freeze = &self.about.freeze;
        Line {
            list: Some(self.digest.clone()),
            ..Line::new(QUESTION, &freeze.snapshot, &freeze.digest(), state)
        }
    }

    /// The log is of the right sort, and the review may go on.
    fn may_finish(&self, log: &mut Log) -> Result<(), Error> {
        self.right_log(log)?;
        let freeze = &self.about.freeze;
        may_finish(
            &log.lines()?,
            &freeze.snapshot,
            &freeze.digest(),
            &self.digest,
        )?;
        let now = ReviewFreeze::compute(
            &freeze.snapshot,
            &freeze.rules_commit,
            &[],
            &freeze.decisions,
        )?;
        Ok(now.may_finish(freeze)?)
    }

    fn right_log(&self, log: &Log) -> Result<(), Error> {
        if self.about.synthetic == log.is_public() {
            return Err(Error::Refused(
                "made-up data and the public log do not go together",
            ));
        }
        Ok(())
    }
}

impl Review {
    /// Use the private folder `folder`, made if it is missing. It must lie outside
    /// every git work tree and outside `snapshot`.
    ///
    /// # Errors
    /// [`Error::Refused`] or [`Error::Io`].
    pub fn open(folder: &Path, snapshot: Option<&Path>) -> Result<Self, Error> {
        Private::open(folder, snapshot).map_err(|_| {
            Error::Refused("the private folder must be outside git and outside the snapshot")
        })?;
        let io = |e| Error::Io(folder.to_path_buf(), e);
        Ok(Self {
            folder: folder.canonicalize().map_err(io)?.join(QUESTION),
        })
    }

    /// Where the files of the review are.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The file for reviewer `at`, counted from 0.
    #[must_use]
    pub fn pack_file(&self, at: u8) -> PathBuf {
        self.folder.join("packs").join(format!("{}.html", code(at)))
    }

    fn prepared(&self) -> Result<Prepared, Error> {
        if !self.folder.join("review.json").is_file() {
            return Err(Error::Refused("no list was prepared in this folder"));
        }
        let (list, key) = (
            self.folder.join("list.json"),
            self.folder.join("key/key.json"),
        );
        Ok(Prepared {
            about: parsed(&self.folder.join("review.json"))?,
            shown: parsed(&list)?,
            key: parsed(&key)?,
            digest: list_digest(&read(&list)?, &read(&key)?),
        })
    }

    /// Make the list, once `listing` is public.
    ///
    /// # Errors
    /// Any [`Error`]. Nothing is kept then.
    pub fn prepare(
        &self,
        subject: &Subject,
        freeze: &ReviewFreeze,
        seen: &[[String; 2]],
        log: &mut Log,
    ) -> Result<Step, Error> {
        if subject.synthetic == log.is_public() {
            return Err(Error::Refused(
                "made-up data and the public log do not go together",
            ));
        }
        if freeze.snapshot != subject.digest() {
            return Err(FreezeError::Differs("snapshot").into());
        }
        if freeze.seen != seen_digest(seen) {
            return Err(FreezeError::Differs("list of pairs seen before").into());
        }
        if !subject.synthetic {
            let recovery = freeze.snapshot == REGISTERED_SNAPSHOT;
            if recovery != (freeze.decisions.snapshot == Which::Recovery) {
                return Err(Error::Refused("the snapshot is not the one decided on"));
            }
            let path = format!("{RESULTS}/FREEZE.json");
            if log.published(&path)?.as_ref() != Some(&freeze.to_json()) {
                let why = "it is not on the remote branch as computed here";
                return Err(FreezeError::Missing(why.into()).into());
            }
            let table = log.published(&format!("{RESULTS}/synthetic-tests.md"))?;
            check_table(&table.unwrap_or_default(), &freeze.code)?;
        }
        if self.folder.exists() {
            return Err(Error::Refused("this folder holds a list already"));
        }
        let digest = freeze.digest();
        may_list(&log.lines()?, &freeze.snapshot, &digest)?;
        let line = |state| Line::new(QUESTION, &freeze.snapshot, &digest, state);
        if !log.on_remote(&line(State::Listing))? {
            return Ok(Step::PushFirst(State::Listing));
        }
        let failed = |log: &mut Log, reasons: Vec<&'static str>| {
            let mut line = line(State::ChecksFailed);
            line.reason = Some(reasons.join("; "));
            log.on_remote(&line)?;
            Ok(Step::ChecksFailed(reasons))
        };
        let made = match subject.list(freeze, seen) {
            Err(Error::TooFew(what)) => return failed(log, vec![what]),
            other => other?,
        };
        let failures = made.checks.failures();
        if !failures.is_empty() {
            return failed(log, failures);
        }
        self.keep(subject, freeze, &made)?;
        Ok(Step::Done)
    }

    /// Write the files of a list, all or none.
    fn keep(&self, subject: &Subject, freeze: &ReviewFreeze, made: &Made) -> Result<(), Error> {
        let partial = self.folder.with_extension("partial");
        let io = |e| Error::Io(partial.clone(), e);
        if partial.exists() {
            std::fs::remove_dir_all(&partial).map_err(io)?;
        }
        std::fs::create_dir_all(partial.join("key")).map_err(io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(&partial, mode).map_err(io)?;
        }
        let about = About {
            freeze: freeze.clone(),
            synthetic: subject.synthetic,
            replicates: subject.sizes.replicates,
            counts: made.drawn.counts,
            checks: made.checks.clone(),
        };
        write(&partial.join("list.json"), &pretty(&made.drawn.shown))?;
        write(&partial.join("key/key.json"), &pretty(&made.drawn.key))?;
        write(&partial.join("review.json"), &pretty(&about))?;
        std::fs::rename(&partial, &self.folder).map_err(io)
    }

    /// Write the packs, once `reviewing` is public.
    ///
    /// # Errors
    /// Any [`Error`].
    pub fn start(&self, log: &mut Log) -> Result<Step, Error> {
        let prepared = self.prepared()?;
        prepared.right_log(log)?;
        let freeze = &prepared.about.freeze;
        let lines = log.lines()?;
        let listed = |l: &Line| l.state == State::Listing && l.freeze == freeze.digest();
        if !lines.iter().any(listed) {
            return Err(Error::Refused("the log does not allow this list"));
        }
        let begun = lines
            .iter()
            .any(|l| l.state == State::Reviewing && l.snapshot == freeze.snapshot);
        if begun {
            prepared.may_finish(log)?;
        } else {
            may_list(&lines, &freeze.snapshot, &freeze.digest())?;
        }
        if !log.on_remote(&prepared.line(State::Reviewing))? {
            return Ok(Step::PushFirst(State::Reviewing));
        }
        for at in 0..freeze.decisions.reviewers {
            write(&self.pack_file(at), &prepared.pack(at).to_html())?;
        }
        Ok(Step::Done)
    }

    fn collected(&self, at: u8) -> PathBuf {
        self.folder
            .join("collected")
            .join(format!("{}.json", code(at)))
    }

    /// Check a file that a reviewer handed in and keep it. Handing in part of the
    /// answers and more later is fine. Returns the reviewer's code, how many first
    /// verdicts there are, and of how many items.
    ///
    /// # Errors
    /// [`Error::Input`] if the file is not acceptable; then nothing changes.
    pub fn collect(&self, file: &Path, log: &mut Log) -> Result<(String, usize, usize), Error> {
        let prepared = self.prepared()?;
        prepared.may_finish(log)?;
        let filled: Filled = serde_json::from_str(&read(file)?)
            .map_err(|_| Error::Input("the file is not one that a pack saved"))?;
        let reviewers = 0..prepared.about.freeze.decisions.reviewers;
        let at = reviewers
            .into_iter()
            .find(|&at| code(at) == filled.reviewer)
            .ok_or(Error::Input("there is no such reviewer"))?;
        let kept = self.collected(at);
        let before: Option<Filled> = kept.is_file().then(|| parsed(&kept)).transpose()?;
        let pack = prepared.pack(at);
        filled.check(&pack, before.as_ref())?;
        write(&kept, &pretty(&filled))?;
        Ok((filled.reviewer, filled.verdicts.len(), pack.items.len()))
    }

    /// Work out the result, once, and write the report. The line `complete` and the
    /// public files are left in the checkout for a person to commit and push.
    ///
    /// # Errors
    /// [`Error::Refused`] while a reviewer has handed in nothing or if there is a
    /// result already, or any other [`Error`].
    pub fn score(&self, log: &mut Log) -> Result<Report, Error> {
        let prepared = self.prepared()?;
        prepared.may_finish(log)?;
        let result = self.folder.join("result");
        if result.exists() {
            return Err(Error::Refused("this review was scored already"));
        }
        let reviewers = prepared.about.freeze.decisions.reviewers;
        let mut filled = Vec::new();
        for at in 0..reviewers {
            let path = self.collected(at);
            if !path.is_file() {
                return Err(Error::Refused("a reviewer has handed in nothing"));
            }
            let one: Filled = parsed(&path)?;
            one.check(&prepared.pack(at), None)?;
            filled.push(one);
        }
        let about = &prepared.about;
        let report = report::make(&report::Input {
            freeze: &about.freeze,
            synthetic: about.synthetic,
            replicates: about.replicates,
            counts: about.counts,
            checks: &about.checks,
            key: &prepared.key,
            filled: &filled,
            seeds: &prepared.seeds(),
        })?;
        let partial = self.folder.join("result.partial");
        write(
            &partial.join("private/items.jsonl"),
            &items(&prepared.key, &filled),
        )?;
        write(
            &partial.join("private/revisions.jsonl"),
            &revisions(&filled),
        )?;
        write(&partial.join("public/report.json"), &pretty(&report))?;
        write(&partial.join("public/report.md"), &report.markdown())?;
        std::fs::rename(&partial, &result).map_err(|e| Error::Io(partial.clone(), e))?;
        let public = log.root().join(RESULTS);
        for name in ["report.json", "report.md"] {
            write(
                &public.join(name),
                &read(&result.join("public").join(name))?,
            )?;
        }
        log.on_remote(&prepared.line(State::Complete))?;
        Ok(report)
    }

    /// Log that the review is given up. There is no result then, and no second
    /// review of this question on this snapshot.
    ///
    /// # Errors
    /// [`Error::Refused`] if packs were not given out or there is a result.
    pub fn give_up(&self, why: GivenUp, log: &mut Log) -> Result<Step, Error> {
        let prepared = self.prepared()?;
        prepared.right_log(log)?;
        let freeze = &prepared.about.freeze;
        // Not `may_finish`: a list that was changed is one of the reasons.
        let last = log
            .lines()?
            .into_iter()
            .rfind(|l| l.snapshot == freeze.snapshot);
        let mut line = prepared.line(State::Void);
        match last {
            Some(l) if l.state == State::Reviewing => line.list = l.list,
            _ => return Err(Error::Refused("no review is open")),
        }
        line.reason = Some(why.name().to_owned());
        Ok(if log.on_remote(&line)? {
            Step::Done
        } else {
            Step::PushFirst(State::Void)
        })
    }
}

/// One line per item: the key, both first verdicts and what they make of it.
fn items(key: &[Key], filled: &[Filled]) -> String {
    let first: Vec<_> = filled.iter().map(Filled::first).collect();
    let mut text = String::new();
    for item in key {
        let verdicts = item
            .reviewers
            .map(|at| first[usize::from(at)].get(&item.number).copied());
        let outcome = Outcome::of(verdicts.map(|v| v.map(|v| v.answer)));
        let line = json!({"item": item, "verdicts": verdicts, "outcome": outcome});
        text.push_str(&format!("{line}\n"));
    }
    text
}

fn revisions(filled: &[Filled]) -> String {
    let mut text = String::new();
    for one in filled {
        for revision in &one.revisions {
            let line = json!({"reviewer": one.reviewer, "revision": revision});
            text.push_str(&format!("{line}\n"));
        }
    }
    text
}

/// Read a file of pairs seen before: one JSON list of two page ids per line. An
/// empty file says that there are none.
///
/// # Errors
/// [`Error::Input`] or [`Error::Io`].
pub fn read_seen(path: &Path) -> Result<Vec<[String; 2]>, Error> {
    let bad = |_| Error::Input("a line of the pairs seen before is not a list of two page ids");
    read(path)?
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(bad))
        .collect()
}

/// The decisions as committed beside the results, for a real review.
///
/// # Errors
/// [`Error::Refused`] if the owner's decisions are not on the remote.
pub fn published_decisions(log: &mut Log) -> Result<Decisions, Error> {
    let text = log.published(&format!("{RESULTS}/DECISIONS.json"))?;
    let missing = "the OWNER DECISIONS are not on the remote branch, so nothing real may start";
    Decisions::parse(&text.ok_or(Error::Refused(missing))?)
}
