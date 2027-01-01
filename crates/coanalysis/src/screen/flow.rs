//! The steps of a screen and their order (`PROTOCOL-MODEL-SCREEN.md` section 10).
//!
//! 1. [`Screen::prepare`]: `listing` is public, then the list is made and checked.
//! 2. [`Screen::start`]: `asking` is public, with the digest of the list, then the
//!    requests are written.
//! 3. The bin `model-caller` makes the calls. It is no part of this module.
//! 4. [`Screen::collect`]: answers are checked and kept.
//! 5. [`Screen::score`]: once every call has its answer or has failed, the program
//!    itself makes `scoring` public, with the digest of all answers. Only then is the
//!    report made, and `complete` is pushed with it.
//!
//! [`Screen::give_up`] ends a screen that cannot be finished. If a report was made, it
//! is published with that line.
//!
//! # What is written
//!
//! Two folders, neither inside the other, both outside git. The first is for nobody
//! who asks or answers:
//!
//! | Path below `coanalysis-model-screen-1` | Holds |
//! |---|---|
//! | `screen.json` | the freeze, the counts and the checks |
//! | `list.json` | the pairs as shown, in the order of their numbers |
//! | `key.json` | arms and page ids of each pair |
//! | `calls.json` | which request is about which pair |
//! | `started` | that the requests were written, which happens once |
//! | `answers.jsonl` | every answer taken in |
//! | `result/private/items.jsonl` | each pair with what each call said |
//! | `result/public/` | the report |
//!
//! The second is the folder of the calls: `context.json` and `requests/` from
//! [`Screen::start`]; `answers/`, `streams/` and the log from the runner.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::calls::{self, digest, file, Answer, Call, Model, Pass, Reading, Request};
use super::check::Checks;
use super::draw::{draw, Counts, Drawn, Key, Plan, Shown, Sizes};
use super::freeze::{check_table, ScreenFreeze};
use super::report;
use super::runner::{is_breached, log_file, read_log};
use super::seen::Seen;
use super::{own, Error, QUESTION};
use crate::corpus::Snapshot;
use crate::run::screen_log::{may_go_on, may_list, Line, Log, State, FREEZE, REPORT, RULES, TESTS};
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
    /// The checks failed, by these names. No model may be asked.
    ChecksFailed(Vec<&'static str>),
}

/// Why a screen is given up. Fixed words, so that nothing private gets into the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenUp {
    /// The calls cannot be finished.
    CallsUnfinished,
    /// A model was given more than its request, or its context changed.
    ContextNotClean,
    /// Items, answers or key are lost or were changed.
    DataLost,
    /// The owner ends it.
    OwnerEndsIt,
}

impl GivenUp {
    /// Every reason.
    pub const ALL: [Self; 4] = [
        Self::CallsUnfinished,
        Self::ContextNotClean,
        Self::DataLost,
        Self::OwnerEndsIt,
    ];

    /// The words of the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::CallsUnfinished => "calls-unfinished",
            Self::ContextNotClean => "context-not-clean",
            Self::DataLost => "data-lost",
            Self::OwnerEndsIt => "owner-ends-it",
        }
    }
}

/// What `screen.json` holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct About {
    freeze: ScreenFreeze,
    synthetic: bool,
    sizes: Sizes,
    counts: Counts,
    checks: Checks,
}

/// The snapshot of a screen.
#[derive(Debug)]
pub struct Subject {
    snapshot: Snapshot,
    synthetic: bool,
    sizes: Sizes,
}

impl Subject {
    /// The real corpus: the snapshot of the recovery test, at the registered size.
    ///
    /// # Errors
    /// [`Error::Load`], or [`Error::Refused`] for any other vault.
    pub fn real(root: &Path) -> Result<Self, Error> {
        if root.join(SYNTHETIC_MARK).is_file() {
            return Err(Error::Refused("this is a made-up vault: use --rehearsal"));
        }
        let snapshot = Snapshot::load(root).map_err(|e| Error::Load(e.to_string()))?;
        if snapshot.input_digest != REGISTERED_SNAPSHOT {
            return Err(Error::Refused(
                "this is not the snapshot of the recovery test",
            ));
        }
        Ok(Self {
            snapshot,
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
    pub fn list(&self, freeze: &ScreenFreeze, seen: &Seen) -> Result<Made, Error> {
        let recovery = if self.synthetic {
            Seeds::rehearsal()
        } else {
            Seeds::default()
        };
        let plan = Plan {
            master: freeze.master(),
            recovery,
            seen: seen.pairs(),
            sizes: self.sizes,
        };
        let drawn = draw(&self.snapshot, &plan)?;
        let checks = self.check(&drawn.shown, &drawn.key);
        Ok(Made { drawn, checks })
    }

    /// Section 6, on the pairs as they are.
    #[must_use]
    pub fn check(&self, shown: &[Shown], key: &[Key]) -> Checks {
        let corpus = &self.snapshot.corpus;
        Checks::of(shown, key, corpus, &Texts::new(corpus))
    }
}

/// A list with its checks.
#[derive(Debug)]
pub struct Made {
    /// The list and its key.
    pub drawn: Drawn,
    /// What the checks found.
    pub checks: Checks,
}

/// A screen in its private folder.
#[derive(Debug, Clone)]
pub struct Screen {
    folder: PathBuf,
}

/// Write a file, and the folders it lies in, for this user alone.
pub(crate) fn write(path: &Path, text: &str) -> Result<(), Error> {
    let io = |e| Error::Io(path.to_path_buf(), e);
    if let Some(dir) = path.parent() {
        own::make_all(dir).map_err(io)?;
    }
    let mut file = own::file()
        .write(true)
        .truncate(true)
        .open(path)
        .map_err(io)?;
    file.write_all(text.as_bytes()).map_err(io)
}

pub(crate) fn read(path: &Path) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|e| Error::Io(path.to_path_buf(), e))
}

pub(crate) fn pretty<T: Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).expect("plain data") + "\n"
}

pub(crate) fn parsed<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let bad = |_| Error::Input("a file of the screen cannot be read back");
    serde_json::from_str(&read(path)?).map_err(bad)
}

/// The files that `asking` binds, in the order of their digest.
const BOUND: [&str; 4] = ["screen.json", "list.json", "key.json", "calls.json"];

/// An answer as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    model: Model,
    name: String,
    reply: Option<String>,
}

/// What a prepared screen holds.
struct Prepared {
    about: About,
    shown: Vec<Shown>,
    key: Vec<Key>,
    calls: Vec<Call>,
    digest: String,
}

impl Prepared {
    fn line(&self, state: State, calls: &str) -> Line {
        let freeze = &self.about.freeze;
        Line {
            list: Some(self.digest.clone()),
            calls: Some(calls.to_owned()),
            ..Line::new(QUESTION, &freeze.snapshot, &freeze.digest(), state)
        }
    }

    /// The digest that binds the one folder of the calls: its path and every request.
    fn calls_digest(&self, folder: &Path) -> String {
        let mut text = format!("{}\n", digest(&folder.to_string_lossy()));
        for call in &self.calls {
            let request = Request::new(call.pass, &self.shown[call.pair - 1]).to_json();
            let model = call.model.id();
            text.push_str(&format!("{model} {} {}\n", call.name, digest(&request)));
        }
        digest(&text)
    }

    /// The log is of the right sort, and the screen may go on.
    fn may_go_on(&self, log: &mut Log, calls: &str, answers: Option<&str>) -> Result<(), Error> {
        self.right_log(log)?;
        let freeze = &self.about.freeze;
        may_go_on(
            &log.lines()?,
            &freeze.digest(),
            &self.digest,
            calls,
            answers,
        )?;
        let now = ScreenFreeze::compute(&freeze.snapshot, &Seen::none(), &freeze.context, None)?;
        Ok(now.may_finish(freeze)?)
    }

    fn right_log(&self, log: &Log) -> Result<(), Error> {
        right_log(self.about.synthetic, log)
    }
}

pub(crate) fn right_log(synthetic: bool, log: &Log) -> Result<(), Error> {
    if synthetic == log.is_public() {
        return Err(Error::Refused(
            "made-up data and the public log do not go together",
        ));
    }
    Ok(())
}

impl Screen {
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

    /// Where the files of the screen are.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The folder of the calls, made if it is missing. The runner is given this folder
    /// alone, so neither may hold the other. Nobody but this user may look into it.
    fn calls_folder(&self, calls: &Path) -> Result<PathBuf, Error> {
        own::make_all(calls).map_err(|e| Error::Io(calls.to_path_buf(), e))?;
        let calls = outside(calls, None)?;
        let private = self.folder.parent().unwrap_or(&self.folder);
        if calls.starts_with(private) || private.starts_with(&calls) {
            return Err(Error::Refused(
                "the folder of the calls and the private folder must be apart",
            ));
        }
        is_private(&calls)?;
        Ok(calls)
    }

    fn prepared(&self) -> Result<Prepared, Error> {
        if !self.folder.join(BOUND[0]).is_file() {
            return Err(Error::Refused("no list was prepared in this folder"));
        }
        let texts: Vec<String> = BOUND
            .iter()
            .map(|name| read(&self.folder.join(name)))
            .collect::<Result<_, _>>()?;
        Ok(Prepared {
            about: parsed(&self.folder.join(BOUND[0]))?,
            shown: parsed(&self.folder.join(BOUND[1]))?,
            key: parsed(&self.folder.join(BOUND[2]))?,
            calls: parsed(&self.folder.join(BOUND[3]))?,
            digest: digest(&texts.iter().map(|t| digest(t) + "\n").collect::<String>()),
        })
    }

    /// Make the list, once `listing` is public.
    ///
    /// # Errors
    /// Any [`Error`]. Nothing is kept then.
    pub fn prepare(
        &self,
        subject: &Subject,
        freeze: &ScreenFreeze,
        seen: &Seen,
        log: &mut Log,
    ) -> Result<Step, Error> {
        right_log(subject.synthetic, log)?;
        if freeze.snapshot != subject.digest() {
            return Err(FreezeError::Differs("snapshot").into());
        }
        if freeze.seen != seen.digest() {
            return Err(FreezeError::Differs("list of pairs seen before").into());
        }
        if !subject.synthetic {
            is_public_freeze(freeze, seen, log)?;
        }
        if self.folder.exists() {
            return Err(Error::Refused("this folder holds a list already"));
        }
        let digest = freeze.digest();
        may_list(&log.lines()?, &digest)?;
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
    fn keep(&self, subject: &Subject, freeze: &ScreenFreeze, made: &Made) -> Result<(), Error> {
        let partial = self.folder.with_extension("partial");
        let io = |e| Error::Io(partial.clone(), e);
        if partial.exists() {
            std::fs::remove_dir_all(&partial).map_err(io)?;
        }
        std::fs::create_dir_all(&partial).map_err(io)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(&partial, mode).map_err(io)?;
        }
        let Drawn { shown, key, counts } = &made.drawn;
        let about = About {
            freeze: freeze.clone(),
            synthetic: subject.synthetic,
            sizes: subject.sizes,
            counts: counts.clone(),
            checks: made.checks.clone(),
        };
        let calls = calls::calls(key, &Seeds::new(freeze.master()));
        let texts = [pretty(&about), pretty(shown), pretty(key), pretty(&calls)];
        for (name, text) in BOUND.iter().zip(texts) {
            write(&partial.join(name), &text)?;
        }
        std::fs::rename(&partial, &self.folder).map_err(io)
    }

    /// Write the requests into the folder of the calls, once `asking` is public with the
    /// digest of that folder. It happens once, and no other folder is taken after that.
    /// Returns how many requests there are.
    ///
    /// # Errors
    /// [`Error::Refused`] if they were written before, or any other [`Error`].
    pub fn start(&self, calls: &Path, log: &mut Log) -> Result<(Step, usize), Error> {
        let calls = self.calls_folder(calls)?;
        let prepared = self.prepared()?;
        prepared.right_log(log)?;
        let freeze = &prepared.about.freeze;
        let bound = prepared.calls_digest(&calls);
        let lines = log.lines()?;
        let listed = |l: &Line| l.state == State::Listing && l.freeze == freeze.digest();
        if !lines.iter().any(listed) {
            return Err(Error::Refused("the log does not allow this list"));
        }
        if lines.iter().any(|l| l.state == State::Asking) {
            prepared.may_go_on(log, &bound, None)?;
        } else {
            may_list(&lines, &freeze.digest())?;
        }
        let started = self.folder.join("started");
        if started.exists() || calls.join("answers").exists() || log_file(&calls).exists() {
            return Err(Error::Refused(
                "the requests were written before: models are asked once",
            ));
        }
        let count = prepared.calls.len();
        if !log.on_remote(&prepared.line(State::Asking, &bound))? {
            return Ok((Step::PushFirst(State::Asking), count));
        }
        calls::write_requests(&calls, &prepared.calls, &prepared.shown)?;
        write(&calls.join("context.json"), &pretty(&freeze.context))?;
        write(&started, &(bound + "\n"))?;
        Ok((Step::Done, count))
    }

    fn answers(&self) -> PathBuf {
        self.folder.join("answers.jsonl")
    }

    fn kept(&self) -> Result<Vec<Kept>, Error> {
        if !self.answers().is_file() {
            return Ok(Vec::new());
        }
        read(&self.answers())?
            .lines()
            .map(serde_json::from_str)
            .collect::<Result<_, _>>()
            .map_err(|_| Error::Input("the kept answers cannot be read back"))
    }

    /// Check the answers that the runner has written and keep them. Some now and more
    /// later is fine; an answer once kept stays. Returns how many are kept, and of how
    /// many calls. It says nothing of what they hold.
    ///
    /// # Errors
    /// [`Error::Input`] if an answer is not of its request, not of the model asked, or
    /// not the one of the runner's log; then nothing changes.
    pub fn collect(&self, calls: &Path, log: &mut Log) -> Result<(usize, usize), Error> {
        let calls = self.calls_folder(calls)?;
        let prepared = self.prepared()?;
        prepared.may_go_on(log, &prepared.calls_digest(&calls), None)?;
        let now = self.checked(&prepared, &calls)?;
        let lines = now
            .iter()
            .map(|kept| serde_json::to_string(kept).expect("strings") + "\n");
        write(&self.answers(), &lines.collect::<String>())?;
        Ok((now.len(), prepared.calls.len()))
    }

    /// Every answer in the folder of the calls, checked against its request, its model,
    /// the runner's log and what was kept before.
    fn checked(&self, prepared: &Prepared, calls: &Path) -> Result<Vec<Kept>, Error> {
        let log = read_log(calls)?;
        if is_breached(&log) {
            return Err(Error::Refused(
                "a call was given more than its request: give the screen up, as \
                 context-not-clean",
            ));
        }
        let mut logged: BTreeMap<(String, String), String> = BTreeMap::new();
        for line in log {
            if let Some(answer) = line.answer {
                if logged.insert((line.model, line.name), answer).is_some() {
                    return Err(Error::Input("a call was answered twice"));
                }
            }
        }
        let before: BTreeMap<_, _> = self
            .kept()?
            .into_iter()
            .map(|kept| ((kept.model, kept.name), kept.reply))
            .collect();
        let mut now = Vec::new();
        for call in &prepared.calls {
            let place = (call.model, call.name.clone());
            let path = file(calls, "answers", call.model, &call.name);
            let reply = if path.is_file() {
                let text = read(&path)?;
                let answer: Answer = serde_json::from_str(&text)
                    .map_err(|_| Error::Input("an answer file cannot be read"))?;
                let request = Request::new(call.pass, &prepared.shown[call.pair - 1]);
                if answer.request != digest(&request.to_json()) {
                    return Err(Error::Input("an answer is to another request"));
                }
                if answer.model != call.model.id() {
                    return Err(Error::Input("an answer is of another model"));
                }
                let entry = (answer.model.clone(), call.name.clone());
                if logged.get(&entry) != Some(&digest(&text)) {
                    return Err(Error::Input("an answer is not the one of the log of calls"));
                }
                if before.get(&place).is_some_and(|old| *old != answer.reply) {
                    return Err(Error::Input("an answer differs from the one kept"));
                }
                answer.reply
            } else if before.contains_key(&place) {
                return Err(Error::Input(
                    "an answer that was kept is gone from the calls",
                ));
            } else {
                continue;
            };
            now.push(Kept {
                model: call.model,
                name: call.name.clone(),
                reply,
            });
        }
        Ok(now)
    }

    /// Work out the result, once every call has an answer or has failed.
    ///
    /// Every answer is first checked again against the folder of the calls. Then the
    /// line `scoring`, with the digest of all answers, is pushed, and only when the
    /// remote shows it is anything worked out; `complete` is pushed with the report at
    /// once. If that push fails, the same command publishes the same report later.
    ///
    /// # Errors
    /// [`Error::Refused`] while an answer is missing or if the screen is complete, or any
    /// other [`Error`].
    pub fn score(&self, calls: &Path, log: &mut Log) -> Result<(), Error> {
        let calls = self.calls_folder(calls)?;
        let prepared = self.prepared()?;
        let bound = prepared.calls_digest(&calls);
        let kept = self.kept()?;
        let (all, whole): (Vec<_>, Vec<_>) = (
            prepared.calls.iter().map(|c| (c.model, &c.name)).collect(),
            kept.iter().map(|k| (k.model, &k.name)).collect(),
        );
        if all != whole {
            return Err(Error::Refused(
                "calls are still open: there is no result before every call has ended",
            ));
        }
        if self.checked(&prepared, &calls)? != kept {
            return Err(Error::Input("the kept answers are not those of the calls"));
        }
        // The log of calls goes in, so that the raw output can be held against it later.
        let answers = [read(&self.answers())?, read(&log_file(&calls))?];
        let answers = digest(&answers.map(|text| digest(&text)).join("\n"));
        prepared.may_go_on(log, &bound, Some(&answers))?;
        let line = |state| Line {
            answers: Some(answers.clone()),
            ..prepared.line(state, &bound)
        };
        if self.result()?.is_none() {
            log.publish(&line(State::Scoring), &[])?;
            self.work_out(&prepared, &kept)?;
        }
        let files = self.result()?.ok_or(Error::Refused("the report is lost"))?;
        let complete = Line {
            report: Some(report_digest(&files)),
            ..line(State::Complete)
        };
        Ok(log.publish(&complete, &files)?)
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

    /// Make the report in the private folder.
    fn work_out(&self, prepared: &Prepared, kept: &[Kept]) -> Result<(), Error> {
        let readings: Readings = prepared
            .calls
            .iter()
            .zip(kept)
            .map(|(call, kept)| {
                let pair = &prepared.shown[call.pair - 1];
                let reading = calls::read(kept.reply.as_deref(), call.pass, pair);
                ((call.model, call.pass, call.pair), reading)
            })
            .collect();
        let about = &prepared.about;
        let report = report::make(&report::Input {
            freeze: &about.freeze,
            synthetic: about.synthetic,
            counts: &about.counts,
            checks: &about.checks,
            shown: &prepared.shown,
            key: &prepared.key,
            readings: &readings,
        });
        let partial = self.folder.join("result.partial");
        for (name, text) in [
            (
                "private/items.jsonl".to_owned(),
                items(&prepared.key, &readings),
            ),
            (format!("public/{REPORT}.json"), pretty(&report)),
            (format!("public/{REPORT}.md"), report.markdown()),
        ] {
            write(&partial.join(name), &text)?;
        }
        let result = self.folder.join("result");
        std::fs::rename(&partial, &result).map_err(|e| Error::Io(partial.clone(), e))
    }

    /// Push the line that the screen is given up. There is no second screen of this
    /// question. If a report was made, it is published with the line.
    ///
    /// # Errors
    /// [`Error::Refused`] if no screen is open, or if the push fails.
    pub fn give_up(&self, why: GivenUp, log: &mut Log) -> Result<(), Error> {
        let prepared = self.prepared()?;
        prepared.right_log(log)?;
        // Not `may_go_on`: a list that was changed is one of the reasons.
        let mut line = match log.lines()?.pop() {
            Some(l) if [State::Asking, State::Scoring].contains(&l.state) => l,
            _ => return Err(Error::Refused("no screen is open")),
        };
        let files = self.result()?.unwrap_or_default();
        line.state = State::Void;
        line.time = crate::run::now();
        line.report = (!files.is_empty()).then(|| report_digest(&files));
        line.reason = Some(why.name().to_owned());
        Ok(log.publish(&line, &files)?)
    }
}

/// SHA-256 of the first of the report's files, which is the JSON.
pub(crate) fn report_digest(files: &[(String, String)]) -> String {
    files
        .first()
        .map_or_else(String::new, |(_, text)| digest(text))
}

/// What every call came to.
pub type Readings = BTreeMap<(Model, Pass, usize), Reading>;

/// The folder, made if it is missing, if it lies outside git and `snapshot`.
pub(crate) fn outside(folder: &Path, snapshot: Option<&Path>) -> Result<PathBuf, Error> {
    Private::open(folder, snapshot)
        .map_err(|_| Error::Refused("a private folder must be outside git and the snapshot"))?;
    folder
        .canonicalize()
        .map_err(|e| Error::Io(folder.to_path_buf(), e))
}

/// See that the folder of the calls is of this user alone.
///
/// # Errors
/// [`Error::Io`] with the reason if it is not.
pub(super) fn is_private(calls: &Path) -> Result<(), Error> {
    let io = |e| Error::Io(calls.to_path_buf(), e);
    let folder = calls.canonicalize().map_err(io)?;
    own::check(&folder, own::user().map_err(io)?).map_err(io)
}

/// The freeze is on the remote as it is here, its seed holds, the code was not changed
/// since, the rules name these seen pairs, and the table of synthetic tests is of this code.
fn is_public_freeze(freeze: &ScreenFreeze, seen: &Seen, log: &mut Log) -> Result<(), Error> {
    if log.published(FREEZE)?.as_ref() != Some(&freeze.to_json()) {
        let why = "it is not on the remote branch as computed here";
        return Err(FreezeError::Missing(why.into()).into());
    }
    let seed = freeze.seed.as_ref().ok_or(Error::Refused(
        "a real screen needs its seed from the beacon",
    ))?;
    seed.check()?;
    if log.registered()?.as_ref() != Some(&seed.registered) {
        return Err(FreezeError::Differs("registering commit").into());
    }
    seen.is_named_in(&log.published(RULES)?.unwrap_or_default())?;
    let table = log.published(TESTS)?;
    Ok(check_table(&table.unwrap_or_default(), &freeze.code)?)
}

/// One line per pair: the key and what each call about it came to.
fn items(key: &[Key], readings: &Readings) -> String {
    let mut text = String::new();
    for item in key {
        let said: Vec<_> = readings
            .iter()
            .filter(|((_, _, pair), _)| *pair == item.number)
            .map(|((model, pass, _), reading)| json!([model, pass, reading]))
            .collect();
        text.push_str(&format!("{}\n", json!({"pair": item, "said": said})));
    }
    text
}
