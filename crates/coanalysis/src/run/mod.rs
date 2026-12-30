//! The runner (`PROTOCOL.md` section 12): every stage of the registered run, in
//! its order, and the rules that let it happen once.
//!
//! [`execute`] is the one path through the stages. The registered run and a
//! rehearsal differ only in the [`Ledger`]'s remote (git, or a plain folder), in
//! the seeds and in the *content* plant. [`Subject`] keeps the two apart: the
//! registered snapshot can be run only with the registered seeds, sizes and a git
//! remote, and nothing else can be run with those seeds.
//!
//! # What is written, and when
//!
//! Until the results exist, the private folder holds `coanalysis-debian-1.partial` with
//! one file, `stage`, the name of the last stage begun. No score is written before
//! the last one is computed. Then all output is written there and the directory is
//! renamed once: to `coanalysis-debian-1`, or to `coanalysis-debian-1.checks-failed-<freeze>`.
//! A crash after the `scoring` line leaves `coanalysis-debian-1.crashed-<number>` with the
//! file `stage` alone: since a rerun is allowed, output already written is deleted,
//! and only then is the crash logged. A process that is killed cannot do that; then
//! `coanalysis crashed` does ([`log_crash`]), without which there is no rerun.
//!
//! # Where to run it
//!
//! In a clone made for the run, which nobody else touches, detached from the shell:
//! a hangup or a time limit after `scoring` would use the one rerun. `coanalysis`
//! without arguments prints the commands. The runner refuses to write to the log if
//! the clone is not as it left it (see [`Git`]).

mod count;
mod freeze;
mod ledger;
mod markdown;
mod private;
mod public;
pub mod synthetic;
mod time;

use std::cell::Cell;
use std::fmt;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use crate::corpus::Snapshot;
use crate::eligible::{Eligible, Ground};
use crate::footing;
use crate::gaps::GapTexts;
use crate::leaks::{self, content, Edited, Failure, Leaks};
use crate::linksonly;
use crate::matching::{Matching, SAMPLE_SIZE, SMALLEST_SAMPLE};
use crate::meaning::{self, Model};
use crate::scores::{Input, Results, Scores};
use crate::seeds::{Seeds, MATCH, SAMPLE};
use crate::stats::{self, REPLICATES};
use crate::text::Texts;
use crate::view::Views;

pub use count::Count;
pub(crate) use count::{hide_small, is_small, that_add_up};
pub use freeze::{
    check_synthetic_tests, crates_dir, synthetic_tests_text, Freeze, FreezeError,
    REGISTERED_SNAPSHOT, TOOLCHAIN,
};
pub use ledger::{
    Folder, Git, Ledger, LedgerError, LogLine, Remote, State, LOG_PATH, PUBLIC_BRANCH,
    PUBLIC_REMOTE, RESULTS_PATH, SYNTHETIC_TESTS_PATH,
};
pub use markdown::markdown;
pub use public::{Outcome, Public};

/// Name of the output directory, and the question of the log (section 12).
pub const QUESTION: &str = "coanalysis-debian-1";

/// Sizes of a run. The registered ones are [`Design::default`].
#[derive(Debug, Clone, PartialEq)]
pub struct Design {
    /// Linked pairs to match (section 4.4).
    pub sample_size: usize,
    /// Fewest matched pairs with which scoring may begin.
    pub smallest_sample: usize,
    /// Bootstrap replicates of the scores.
    pub replicates: usize,
    /// Section 7.
    pub leaks: leaks::Effort,
    /// Section 8.
    pub shuffles: linksonly::Effort,
    /// What makes the embeddings.
    pub model: Model,
}

impl Default for Design {
    fn default() -> Self {
        Self {
            sample_size: SAMPLE_SIZE,
            smallest_sample: SMALLEST_SAMPLE,
            replicates: REPLICATES,
            leaks: leaks::Effort::default(),
            shuffles: linksonly::Effort::default(),
            model: Model::StandIn,
        }
    }
}

impl Design {
    /// A short run for tests on small vaults: every stage, few repetitions.
    #[must_use]
    pub fn small() -> Self {
        Self {
            sample_size: 1_000,
            smallest_sample: 50,
            replicates: 199,
            leaks: leaks::Effort {
                seeds: 2,
                must_catch: 0,
                replicates: 99,
                certifies: true,
            },
            shuffles: linksonly::Effort {
                draws: 500,
                replicates: 199,
                chains: crate::shuffle::Plan {
                    chains: 8,
                    ..crate::shuffle::Plan::default()
                },
            },
            model: Model::StandIn,
        }
    }
}

/// What is run: a snapshot with the design and seeds it may have.
#[derive(Debug)]
pub struct Subject {
    snapshot: Snapshot,
    /// The snapshot's folder, for the private manifest.
    root: PathBuf,
    design: Design,
    seeds: Seeds,
}

/// The file that marks a vault as synthetic. A rehearsal refuses any other.
pub const SYNTHETIC_MARK: &str = "SYNTHETIC";

impl Subject {
    /// The registered snapshot, with the registered design and seeds.
    ///
    /// # Errors
    /// [`Error::NotRegistered`] for any other input digest.
    pub fn registered(root: &Path, model: Model) -> Result<Self, Error> {
        let snapshot = Snapshot::load(root).map_err(|e| Error::Load(e.to_string()))?;
        if snapshot.input_digest != REGISTERED_SNAPSHOT {
            return Err(Error::NotRegistered);
        }
        Ok(Self {
            snapshot,
            root: root.to_path_buf(),
            design: Design {
                model,
                leaks: leaks::Effort {
                    certifies: false,
                    ..leaks::Effort::default()
                },
                ..Design::default()
            },
            seeds: Seeds::default(),
        })
    }

    /// A synthetic vault, with the seeds of a rehearsal. Its folder must hold a
    /// file named [`SYNTHETIC_MARK`], so that a changed copy of the corpus is not
    /// taken for one.
    ///
    /// # Errors
    /// [`Error::Registered`] for the registered snapshot, [`Error::NotSynthetic`]
    /// without the mark.
    pub fn rehearsal(root: &Path, design: Design) -> Result<Self, Error> {
        if !root.join(SYNTHETIC_MARK).is_file() {
            return Err(Error::NotSynthetic);
        }
        let snapshot = Snapshot::load(root).map_err(|e| Error::Load(e.to_string()))?;
        if snapshot.input_digest == REGISTERED_SNAPSHOT {
            return Err(Error::Registered);
        }
        Ok(Self {
            snapshot,
            root: root.to_path_buf(),
            design,
            seeds: Seeds::rehearsal(),
        })
    }

    /// The snapshot digest.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.snapshot.input_digest
    }

    /// Whether this is the registered run.
    #[must_use]
    pub fn is_registered(&self) -> bool {
        self.seeds.are_registered()
    }
}

/// Why a run did not finish.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The snapshot does not load.
    Load(String),
    /// The snapshot is not the registered one.
    NotRegistered,
    /// A rehearsal was pointed at the registered snapshot.
    Registered,
    /// A rehearsal was pointed at a folder without the synthetic mark.
    NotSynthetic,
    /// The registered snapshot needs a git remote.
    NeedsGit,
    /// The private folder cannot be used.
    PrivateFolder(String),
    /// The code, toolchain or snapshot is not the frozen one.
    Freeze(FreezeError),
    /// The run log forbids it, or git failed.
    Ledger(LedgerError),
    /// Reading or writing output.
    Io(PathBuf, std::io::Error),
    /// The statistics could not be computed.
    Stats(stats::Error),
    /// The registered run needs the registered model.
    NotTheModel,
    /// The embeddings could not be made.
    Model(meaning::Failed),
    /// Section 8 could not be computed.
    Shuffles(linksonly::Error),
    /// The run stopped after scoring began, at this stage. It is logged.
    Crashed {
        /// The last stage begun.
        stage: &'static str,
        /// The cause.
        cause: Box<Error>,
    },
    /// The same, but the crash is not in the log.
    CrashNotLogged {
        /// The last stage begun.
        stage: &'static str,
        /// The cause; `None` for a panic.
        cause: Option<Box<Error>>,
        /// Why it is not logged.
        log: Box<Error>,
    },
    /// Nothing was scored, but the remote may hold the `scoring` line.
    ScoringUnresolved(LedgerError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(e) => write!(f, "the snapshot does not load: {e}"),
            Self::NotRegistered => write!(f, "this is not the registered snapshot"),
            Self::Registered => write!(f, "a rehearsal may not use the registered snapshot"),
            Self::NotSynthetic => write!(
                f,
                "a rehearsal needs a synthetic vault: a folder with a file {SYNTHETIC_MARK}"
            ),
            Self::NeedsGit => write!(f, "the registered run needs its git remote"),
            Self::PrivateFolder(why) => write!(f, "the private folder cannot be used: {why}"),
            Self::Freeze(e) => e.fmt(f),
            Self::Ledger(e) => e.fmt(f),
            Self::Io(path, e) => write!(f, "{}: {e}", path.display()),
            Self::Stats(e) => e.fmt(f),
            Self::Shuffles(e) => e.fmt(f),
            Self::Model(e) => e.fmt(f),
            Self::NotTheModel => write!(f, "the registered run needs --model <address>"),
            Self::Crashed { stage, cause } => {
                write!(f, "crashed at stage {stage} after scoring began: {cause}")
            }
            Self::CrashNotLogged { stage, cause, log } => {
                write!(f, "crashed at stage {stage} after scoring began: ")?;
                match cause {
                    Some(cause) => cause.fmt(f)?,
                    None => f.write_str("a panic")?,
                }
                write!(
                    f,
                    "\nThe crash is not in the log; add it with `coanalysis crashed`: {log}"
                )
            }
            Self::ScoringUnresolved(e) => write!(
                f,
                "nothing was scored, but {e}\nIf the log there holds `scoring` for this run, end it \
                 with `coanalysis crashed`; if not, remove the unfinished private folder"
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<LedgerError> for Error {
    fn from(e: LedgerError) -> Self {
        Self::Ledger(e)
    }
}

impl From<FreezeError> for Error {
    fn from(e: FreezeError) -> Self {
        Self::Freeze(e)
    }
}

impl From<stats::Error> for Error {
    fn from(e: stats::Error) -> Self {
        Self::Stats(e)
    }
}

impl From<linksonly::Error> for Error {
    fn from(e: linksonly::Error) -> Self {
        Self::Shuffles(e)
    }
}

/// The private folder of a run.
#[derive(Debug, Clone)]
pub struct Private {
    folder: PathBuf,
}

impl Private {
    /// Use a folder, made if it is missing. It must be outside every git work
    /// tree and outside `snapshot`.
    ///
    /// # Errors
    /// [`Error::PrivateFolder`] or [`Error::Io`].
    pub fn open(folder: &Path, snapshot: Option<&Path>) -> Result<Self, Error> {
        let io = |e| Error::Io(folder.to_path_buf(), e);
        std::fs::create_dir_all(folder).map_err(io)?;
        let folder = folder.canonicalize().map_err(io)?;
        if folder.ancestors().any(|d| d.join(".git").exists()) {
            return Err(Error::PrivateFolder("it is inside a git work tree".into()));
        }
        let inside = snapshot
            .and_then(|s| s.canonicalize().ok())
            .is_some_and(|s| folder.starts_with(s));
        if inside {
            return Err(Error::PrivateFolder("it is inside the snapshot".into()));
        }
        Ok(Self { folder })
    }

    /// The one temporary directory.
    #[must_use]
    pub fn partial(&self) -> PathBuf {
        self.folder.join(format!("{QUESTION}.partial"))
    }

    /// The finished output.
    #[must_use]
    pub fn finished(&self) -> PathBuf {
        self.folder.join(QUESTION)
    }

    /// The name of the last stage begun, if a run was left unfinished.
    #[must_use]
    pub fn last_stage(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.partial().join("stage")).ok()?;
        Some(text.trim().to_owned())
    }

    /// Refuse a folder with the output of an earlier run, then begin a new one.
    fn begin(&self) -> Result<Stages, Error> {
        for (path, advice) in [
            (
                self.partial(),
                "an unfinished run is there; if scoring had begun, log it with `coanalysis crashed`, \
                 else remove it",
            ),
            (
                self.finished(),
                "a finished run is there; if it is not in the log, use `coanalysis publish`",
            ),
        ] {
            if path.exists() {
                return Err(Error::PrivateFolder(format!("{advice}: {}", path.display())));
            }
        }
        let partial = self.partial();
        std::fs::create_dir(&partial).map_err(|e| Error::Io(partial.clone(), e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(&partial, mode).map_err(|e| Error::Io(partial.clone(), e))?;
        }
        Ok(Stages {
            partial,
            last: Cell::new("start"),
        })
    }

    fn rename_partial(&self, to: &Path) -> Result<(), Error> {
        std::fs::rename(self.partial(), to).map_err(|e| Error::Io(to.to_path_buf(), e))
    }

    /// Delete the output of an unfinished run. The file `stage` stays.
    fn drop_output(&self) -> Result<(), Error> {
        for name in ["public", "private"] {
            let dir = self.partial().join(name);
            if dir.exists() {
                std::fs::remove_dir_all(&dir).map_err(|e| Error::Io(dir, e))?;
            }
        }
        Ok(())
    }

    /// Put away what a crashed run left, under the first free number.
    fn set_crashed_aside(&self) -> Result<(), Error> {
        let free = (1..)
            .map(|n| self.folder.join(format!("{QUESTION}.crashed-{n}")))
            .find(|path| !path.exists());
        self.rename_partial(&free.expect("numbers do not run out"))
    }
}

/// Tells which stage is running: on standard error and in the file `stage`.
#[derive(Debug)]
struct Stages {
    partial: PathBuf,
    last: Cell<&'static str>,
}

impl Stages {
    fn begin(&self, stage: &'static str) -> Result<(), Error> {
        eprintln!("coanalysis: {stage}");
        self.last.set(stage);
        let path = self.partial.join("stage");
        std::fs::write(&path, format!("{stage}\n")).map_err(|e| Error::Io(path, e))
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// Scored, reported and logged as `complete`.
    Complete,
    /// Stopped with nothing scored, reported and logged as `checks-failed`.
    ChecksFailed(Vec<Failure>),
    /// Stopped with nothing scored: too few pairs matched (section 4.4). Logged as
    /// `checks-failed` too, the log having no state of its own for it.
    SampleTooSmall,
}

/// The sample and all that is known before a score exists.
struct Drawn<'a> {
    ground: &'a Ground<'a>,
    eligible: Eligible,
    matching: Matching,
    views: Views<'a>,
    gap_texts: GapTexts<'a>,
}

impl<'a> Drawn<'a> {
    /// Sections 4 to 6: which pairs are eligible, the sample, its unlinked pairs
    /// and the views of their pages.
    fn new(ground: &'a Ground<'a>, seeds: &Seeds, sample_size: usize) -> Self {
        let (corpus, texts) = (ground.corpus(), ground.texts());
        let eligible = ground.eligible();
        let matching = Matching::run(
            ground,
            &eligible,
            seeds.generator(SAMPLE),
            seeds.generator(MATCH),
            sample_size,
        );
        Self {
            views: Views::new(corpus, texts, ground.graph()),
            gap_texts: GapTexts::new(corpus, texts),
            ground,
            eligible,
            matching,
        }
    }

    fn edited(&self) -> Edited<'_> {
        Edited {
            ground: self.ground,
            views: &self.views,
            gap_texts: &self.gap_texts,
            items: &self.matching.items,
        }
    }
}

/// Run every stage on `subject`, with output in `private` and the log kept by
/// `ledger`.
///
/// # Errors
/// Any [`Error`]. After the `scoring` line is pushed, a failure or panic is logged
/// as `crashed` before it is returned or goes on.
pub fn execute<R: Remote>(
    subject: &Subject,
    private: &Private,
    ledger: &mut Ledger<R>,
) -> Result<Ending, Error> {
    if subject.is_registered() && !ledger.is_git() {
        return Err(Error::NeedsGit);
    }
    if ledger.freeze().snapshot != subject.digest() {
        return Err(FreezeError::Differs("snapshot").into());
    }
    ledger.prepare()?;
    let stages = private.begin()?;
    let scoring = Cell::new(false);
    let work = AssertUnwindSafe(|| staged(subject, private, ledger, &stages, &scoring));
    let outcome = catch_unwind(work);
    if !private.partial().exists() {
        // Renamed: the output is whole, whatever went wrong after that.
        return outcome.unwrap_or_else(|panic| resume_unwind(panic));
    }
    let stage = stages.last.get();
    if let Ok(Err(Error::Ledger(LedgerError::Unresolved(why)))) = &outcome {
        if !scoring.get() {
            // The folder stays, so that `coanalysis crashed` can close the run.
            let unresolved = LedgerError::Unresolved(why.clone());
            return Err(Error::ScoringUnresolved(unresolved));
        }
    }
    let status = match &outcome {
        Ok(Ok(_)) => return Err(Error::PrivateFolder("the output was not renamed".into())),
        Ok(Err(_)) => "error (exit status 1)",
        Err(_) => "panic (exit status 101)",
    };
    if scoring.get() {
        let logged = private
            .drop_output()
            .and_then(|()| Ok(ledger.crashed(status, stage)?));
        if let Err(log) = logged {
            return Err(Error::CrashNotLogged {
                stage,
                cause: outcome.ok().and_then(Result::err).map(Box::new),
                log: Box::new(log),
            });
        }
        if let Err(error) = private.set_crashed_aside() {
            eprintln!("coanalysis: the crash is logged; rename its folder by hand: {error}");
        }
    } else {
        let partial = private.partial();
        std::fs::remove_dir_all(&partial).map_err(|e| Error::Io(partial, e))?;
    }
    match outcome {
        Ok(Err(cause)) if scoring.get() => Err(Error::Crashed {
            stage,
            cause: Box::new(cause),
        }),
        Ok(ending) => ending,
        Err(panic) => resume_unwind(panic),
    }
}

/// The stages of section 12, in order: draw and edit, leak checks, `scoring`,
/// scores, shuffles, report.
fn staged<R: Remote>(
    subject: &Subject,
    private: &Private,
    ledger: &mut Ledger<R>,
    stages: &Stages,
    scoring: &Cell<bool>,
) -> Result<Ending, Error> {
    let Subject {
        snapshot,
        design,
        seeds,
        ..
    } = subject;
    stages.begin("draw and edit")?;
    let corpus = &snapshot.corpus;
    let texts = Texts::new(corpus);
    let ground = Ground::new(snapshot, &texts);
    let mut drawn = Drawn::new(&ground, seeds, design.sample_size);
    let mut report = Public::new(ledger.freeze(), subject, &drawn);
    let failed = |ledger: &mut Ledger<R>, report: &Public, leaks: Option<&Leaks>, ending| {
        let files = private::Files::new(subject, &drawn, leaks, None);
        write_output(&private.partial(), &files?, report, subject.is_registered())?;
        let short = &ledger.freeze().digest()[..12];
        let name = format!("{QUESTION}.checks-failed-{short}");
        let to = private.folder.join(name);
        let published = format!("{RESULTS_PATH}/checks-failed-{short}");
        private.rename_partial(&to)?;
        ledger.checks_failed(&to.join("public"), &published)?;
        Ok(ending)
    };
    if drawn.matching.pairs() < design.smallest_sample {
        report.outcome = Outcome::SampleTooSmall;
        return failed(ledger, &report, None, Ending::SampleTooSmall);
    }

    stages.begin("leak checks")?;
    let edited = drawn.edited();
    let leaks = leaks::check(&edited, seeds, &design.leaks);
    let failures = leaks.failures(&design.leaks);
    report.add_leaks(&leaks, &failures);
    if !failures.is_empty() {
        report.outcome = Outcome::ChecksFailed;
        return failed(
            ledger,
            &report,
            Some(&leaks),
            Ending::ChecksFailed(failures),
        );
    }

    // Before the line, so that a failing service uses up no run. Nothing is scored.
    stages.begin("embeddings")?;
    if subject.is_registered() && design.model == Model::StandIn {
        return Err(Error::NotTheModel);
    }
    design.model.check().map_err(Error::Model)?;
    let embedded = drawn.views.embed(&drawn.matching.items, &design.model);
    let (texts, digest) = embedded.map_err(Error::Model)?;
    report.texts_embedded = Some(Count::new(texts));
    report.vectors = Some(digest);
    let edited = drawn.edited();

    stages.begin("scoring line")?;
    ledger.scoring(&|| scoring.set(true))?;

    stages.begin("scores")?;
    let items = &drawn.matching.items;
    let scores = Scores::new(items, &drawn.views)?;
    let results = Results::new(&Input {
        corpus,
        views: &drawn.views,
        items,
        scores: &scores,
        seeds,
        replicates: design.replicates,
    })?;
    if !subject.is_registered() {
        stages.begin("content plant")?;
        report.content = Some(content::rows(&edited, &scores, seeds, &design.leaks)?);
    }

    stages.begin("shuffles")?;
    let (shuffled, traces) = linksonly::shuffle_all(
        &ground,
        &drawn.eligible,
        &drawn.matching,
        seeds,
        &design.shuffles,
    )?;

    stages.begin("prerequisites")?;
    let net = footing::Net::new(&ground);
    let cases = footing::cases(&ground, &net, seeds);
    report.prerequisite_cases = Some(Count::new(cases.len()));
    let ranked = if cases.len() < footing::FEWEST_CASES {
        Vec::new()
    } else {
        let ranked = footing::rank_all(&net, &cases);
        report.prerequisites = Some(footing::Report::new(&net, &ranked, seeds)?);
        ranked
    };

    stages.begin("report")?;
    report.add_results(results, shuffled);
    let files = private::Files::new(
        subject,
        &drawn,
        Some(&leaks),
        Some((&scores, &traces[..], &ranked[..])),
    )?;
    write_output(&private.partial(), &files, &report, subject.is_registered())?;
    private.rename_partial(&private.finished())?;

    eprintln!("coanalysis: publish");
    publish(private, ledger)?;
    Ok(Ending::Complete)
}

/// Close a run that ended after `scoring` without logging its own crash: delete the
/// output it may have left, log it as `crashed` and put its folder away.
///
/// # Errors
/// If there is no unfinished run, or its `scoring` line is not the last of the log,
/// or git fails.
pub fn log_crash<R: Remote>(
    private: &Private,
    ledger: &mut Ledger<R>,
    status: &str,
) -> Result<(), Error> {
    let stage = private.last_stage();
    let stage = stage.ok_or_else(|| Error::PrivateFolder("it holds no unfinished run".into()))?;
    private.drop_output()?;
    ledger.crashed(status, &stage)?;
    private.set_crashed_aside()
}

/// Copy the public part of a finished run to the repository and push `complete`.
/// Also the way to finish if that failed the first time.
///
/// # Errors
/// If there is no finished run, or git fails.
pub fn publish<R: Remote>(private: &Private, ledger: &mut Ledger<R>) -> Result<(), Error> {
    let public = private.finished().join("public");
    if !public.is_dir() {
        return Err(Error::PrivateFolder("it holds no finished run".into()));
    }
    ledger.complete(&public, RESULTS_PATH)?;
    Ok(())
}

/// Round every figure to six decimals. An AUC in full is a fraction from which the
/// number of pairs behind it can be worked out, also where that is held back.
fn round_figures(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or_default();
            // Adding 0 takes the sign from a zero.
            *value = ((x * 1e6).round() / 1e6 + 0.0).into();
        }
        Value::Array(values) => values.iter_mut().for_each(round_figures),
        Value::Object(values) => values.values_mut().for_each(round_figures),
        _ => {}
    }
}

/// Write the private files, then the public report with their digests, and with
/// `by_name` the scores by package name.
fn write_output(
    partial: &Path,
    files: &private::Files,
    report: &Public,
    by_name: bool,
) -> Result<(), Error> {
    let write = |path: PathBuf, text: &str| {
        std::fs::write(&path, text).map_err(|e| Error::Io(path.clone(), e))
    };
    let public = partial.join("public");
    let private = partial.join("private");
    for dir in [&private, &public] {
        std::fs::create_dir_all(dir).map_err(|e| Error::Io(dir.clone(), e))?;
    }
    let mut report = report.clone();
    for (name, text) in files.iter() {
        write(private.join(name), text)?;
        if by_name && private::BY_NAME.contains(&name) {
            write(public.join(name), text)?;
        }
        report.add_private_file(name, text);
    }
    let mut json = serde_json::to_value(&report).expect("a report is plain data");
    round_figures(&mut json);
    let json = serde_json::to_string_pretty(&json).expect("plain data") + "\n";
    write(public.join("report.json"), &json)?;
    write(public.join("report.md"), &markdown(&report))
}
