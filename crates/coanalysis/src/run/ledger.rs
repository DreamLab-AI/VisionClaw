//! The run log and the rule that a run happens once (`PROTOCOL.md` section 12).
//!
//! A [`Ledger`] writes the lines of `RUNS.jsonl` and refuses a run that the log
//! on the [`Remote`] forbids. [`Git`] is the remote of the registered run: it
//! commits each line, pushes it and reads it back. [`Folder`] is the throwaway one
//! of a rehearsal. The rules are the same code for both.
//!
//! # Rules
//!
//! For the snapshot digest of the run, whatever the question, the log must not
//! hold
//!
//! 1. `complete`;
//! 2. `scoring` not followed by `crashed`;
//! 3. two `scoring` lines under this freeze: a crash allows one rerun;
//! 4. `scoring` under another freeze: that needs the owner and a deviation;
//! 5. `checks-failed` under this freeze: a repair needs a new one;
//! 6. three `checks-failed` lines: after two failed repairs the owner decides.

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::freeze::{Freeze, FreezeError};
use super::{time, QUESTION};

/// The run log, from the root of the repository.
pub const LOG_PATH: &str = "crates/coanalysis/results/RUNS.jsonl";
/// The public results, from the root of the repository.
pub const RESULTS_PATH: &str = "crates/coanalysis/results/coanalysis-1";
/// What the address of the public repository ends with.
pub const PUBLIC_REMOTE: &str = "DreamLab-AI/VisionClaw";

/// States of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// The freeze held and nothing forbade the run.
    Prepared,
    /// A leak check failed, or too few pairs matched: nothing was scored.
    ChecksFailed,
    /// Scores follow. Pushed before the first of them.
    Scoring,
    /// The results are published.
    Complete,
    /// The process ended after `scoring` without results.
    Crashed,
}

/// One line of the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// The fixed string `coanalysis-1`.
    pub question: String,
    /// The snapshot digest.
    pub snapshot: String,
    /// The freeze digest.
    pub freeze: String,
    /// The commit the run started from.
    pub commit: String,
    /// The state.
    pub state: State,
    /// UTC.
    pub time: String,
    /// For `crashed`: the exit status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// For `crashed`: the last stage begun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
}

/// Why the log could not be used.
#[derive(Debug)]
#[non_exhaustive]
pub enum LedgerError {
    /// A rule forbids the run.
    Forbidden(&'static str),
    /// The working tree, branch or remote is not as it must be.
    Repository(String),
    /// The committed freeze is not that of the run.
    Freeze(FreezeError),
    /// A line of the log cannot be read.
    Line(usize, serde_json::Error),
    /// A `git` command failed.
    Git {
        /// Its arguments.
        command: String,
        /// What it printed.
        output: String,
    },
    /// Reading or writing a file.
    Io(PathBuf, std::io::Error),
}

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Forbidden(rule) => write!(f, "the run log forbids this run: {rule}"),
            Self::Repository(why) => f.write_str(why),
            Self::Freeze(e) => e.fmt(f),
            Self::Line(number, e) => write!(f, "line {number} of the run log: {e}"),
            Self::Git { command, output } => write!(f, "`git {command}` failed: {output}"),
            Self::Io(path, e) => write!(f, "{}: {e}", path.display()),
        }
    }
}

impl std::error::Error for LedgerError {}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> LedgerError + '_ {
    move |e| LedgerError::Io(path.to_path_buf(), e)
}

/// Where the log and the public results are kept.
pub trait Remote {
    /// Check that a run may start from here and return its commit.
    ///
    /// # Errors
    /// If the state of the repository does not allow a run.
    fn check(&mut self, freeze: &Freeze) -> Result<String, LedgerError>;

    /// The log as the remote holds it now.
    ///
    /// # Errors
    /// If it cannot be read.
    fn log(&mut self) -> Result<String, LedgerError>;

    /// Append a line that is pushed with the next one.
    ///
    /// # Errors
    /// If it cannot be written.
    fn note(&mut self, line: &str) -> Result<(), LedgerError>;

    /// Append a line and push it, with a directory of public files copied to a
    /// path of the repository if one is given. Returns only when the remote was
    /// read back and holds the line. `sent` is called as soon as the remote may
    /// hold it.
    ///
    /// # Errors
    /// If it cannot be written, pushed or read back.
    fn push(
        &mut self,
        line: &str,
        files: Option<(&Path, &str)>,
        sent: &dyn Fn(),
    ) -> Result<(), LedgerError>;

    /// Whether this is the git remote of the registered run.
    fn is_git(&self) -> bool;
}

/// Parse a log. Blank lines are skipped.
fn parse(text: &str) -> Result<Vec<LogLine>, LedgerError> {
    let lines = text.lines().enumerate();
    lines
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(i, line)| serde_json::from_str(line).map_err(|e| LedgerError::Line(i + 1, e)))
        .collect()
}

/// The rules of the module's head, for one snapshot and freeze.
fn allowed(log: &[LogLine], snapshot: &str, freeze: &str) -> Result<(), LedgerError> {
    let of = |state| {
        log.iter()
            .filter(move |line| line.snapshot == snapshot && line.state == state)
    };
    let last = log.iter().rfind(|line| {
        line.snapshot == snapshot && matches!(line.state, State::Scoring | State::Crashed)
    });
    let rule = if of(State::Complete).next().is_some() {
        "a run on this snapshot is complete"
    } else if last.is_some_and(|line| line.state == State::Scoring) {
        "scoring began on this snapshot and no crash is logged"
    } else if of(State::Scoring).any(|line| line.freeze != freeze) {
        "scoring began under another freeze; a rerun with changed code needs the owner's \
         decision and a deviation"
    } else if of(State::Scoring).count() > 1 {
        "a crash allows one rerun with the same freeze, and it was made"
    } else if of(State::ChecksFailed).any(|line| line.freeze == freeze) {
        "the checks failed under this freeze; a repair needs a new one"
    } else if of(State::ChecksFailed).count() > 2 {
        "two repairs have failed; the owner decides"
    } else {
        return Ok(());
    };
    Err(LedgerError::Forbidden(rule))
}

/// Writes the log of one run.
#[derive(Debug)]
pub struct Ledger<R> {
    remote: R,
    freeze: Freeze,
    commit: String,
}

impl<R: Remote> Ledger<R> {
    /// A log for a run under `freeze`.
    #[must_use]
    pub fn new(remote: R, freeze: Freeze) -> Self {
        Self {
            remote,
            freeze,
            commit: String::new(),
        }
    }

    /// The freeze of the run.
    #[must_use]
    pub fn freeze(&self) -> &Freeze {
        &self.freeze
    }

    /// Whether lines are pushed with git.
    #[must_use]
    pub fn is_git(&self) -> bool {
        self.remote.is_git()
    }

    fn line(&self, state: State) -> LogLine {
        LogLine {
            question: QUESTION.to_owned(),
            snapshot: self.freeze.snapshot.clone(),
            freeze: self.freeze.digest(),
            commit: self.commit.clone(),
            state,
            time: time::now(),
            status: None,
            stage: None,
        }
    }

    fn text(line: &LogLine) -> String {
        serde_json::to_string(line).expect("a line of strings") + "\n"
    }

    fn refuse_if_forbidden(&mut self) -> Result<(), LedgerError> {
        let log = parse(&self.remote.log()?)?;
        allowed(&log, &self.freeze.snapshot, &self.freeze.digest())
    }

    /// Check repository, freeze and log, and note `prepared`.
    ///
    /// # Errors
    /// [`LedgerError::Forbidden`] by the rules above, or what [`Remote::check`]
    /// says.
    pub fn prepare(&mut self) -> Result<(), LedgerError> {
        self.commit = self.remote.check(&self.freeze)?;
        self.refuse_if_forbidden()?;
        let line = Self::text(&self.line(State::Prepared));
        self.remote.note(&line)
    }

    /// Push `scoring` and see it on the remote. `sent` is called once the remote
    /// may hold the line. The rules are applied again first, since another run may
    /// have begun meanwhile.
    ///
    /// # Errors
    /// As [`Ledger::prepare`].
    pub fn scoring(&mut self, sent: &dyn Fn()) -> Result<(), LedgerError> {
        self.refuse_if_forbidden()?;
        let line = Self::text(&self.line(State::Scoring));
        self.remote.push(&line, None, sent)
    }

    /// Publish a failure of the checks.
    ///
    /// # Errors
    /// As [`Remote::push`].
    pub fn checks_failed(&mut self, public: &Path, to: &str) -> Result<(), LedgerError> {
        let line = Self::text(&self.line(State::ChecksFailed));
        self.remote.push(&line, Some((public, to)), &|| ())
    }

    /// The run whose `scoring` line is still open, if it is this one.
    fn open_run(&mut self) -> Result<LogLine, LedgerError> {
        let log = parse(&self.remote.log()?)?;
        let freeze = self.freeze.digest();
        log.into_iter()
            .rfind(|line| line.snapshot == self.freeze.snapshot && line.state != State::Prepared)
            .filter(|line| line.state == State::Scoring && line.freeze == freeze)
            .ok_or(LedgerError::Forbidden(
                "its last line for this snapshot is not `scoring` under this freeze",
            ))
    }

    /// Publish the results and push `complete`.
    ///
    /// # Errors
    /// [`LedgerError::Forbidden`] unless the last line for this snapshot is
    /// `scoring` under this freeze, or as [`Remote::push`].
    pub fn complete(&mut self, public: &Path, to: &str) -> Result<(), LedgerError> {
        self.commit = self.open_run()?.commit;
        let line = Self::text(&self.line(State::Complete));
        self.remote.push(&line, Some((public, to)), &|| ())
    }

    /// Push `crashed` with the exit status and the last stage.
    ///
    /// # Errors
    /// As [`Ledger::complete`].
    pub fn crashed(&mut self, status: &str, stage: &str) -> Result<(), LedgerError> {
        self.commit = self.open_run()?.commit;
        let mut line = self.line(State::Crashed);
        line.status = Some(status.to_owned());
        line.stage = Some(stage.to_owned());
        self.remote.push(&Self::text(&line), None, &|| ())
    }
}

/// Append to a file, made with its directories if missing.
fn append(path: &Path, text: &str) -> Result<(), LedgerError> {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io(dir))?;
    }
    let mut options = std::fs::OpenOptions::new();
    let file = options.create(true).append(true).open(path);
    let mut file = file.map_err(io(path))?;
    file.write_all(text.as_bytes()).map_err(io(path))
}

/// Copy the files of a flat directory.
fn copy(from: &Path, to: &Path) -> Result<(), LedgerError> {
    std::fs::create_dir_all(to).map_err(io(to))?;
    for entry in std::fs::read_dir(from).map_err(io(from))? {
        let path = entry.map_err(io(from))?.path();
        let target = to.join(path.file_name().unwrap_or_default());
        std::fs::copy(&path, &target).map_err(io(&path))?;
    }
    Ok(())
}

/// The throwaway remote of a rehearsal: a folder laid out as the repository.
#[derive(Debug, Clone)]
pub struct Folder {
    root: PathBuf,
}

impl Folder {
    /// Keep the log and the public files under `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }
}

impl Remote for Folder {
    fn check(&mut self, _: &Freeze) -> Result<String, LedgerError> {
        Ok("rehearsal".to_owned())
    }

    fn log(&mut self) -> Result<String, LedgerError> {
        let path = self.root.join(LOG_PATH);
        if !path.exists() {
            return Ok(String::new());
        }
        std::fs::read_to_string(&path).map_err(io(&path))
    }

    fn note(&mut self, line: &str) -> Result<(), LedgerError> {
        append(&self.root.join(LOG_PATH), line)
    }

    fn push(
        &mut self,
        line: &str,
        files: Option<(&Path, &str)>,
        sent: &dyn Fn(),
    ) -> Result<(), LedgerError> {
        if let Some((from, to)) = files {
            copy(from, &self.root.join(to))?;
        }
        self.note(line)?;
        sent();
        Ok(())
    }

    fn is_git(&self) -> bool {
        false
    }
}

/// Pushes tried before giving up on `complete`, `checks-failed` or `crashed`
/// because the branch moved.
const PUSHES: usize = 4;

/// The branch of the public repository that holds the protocol.
#[derive(Debug, Clone)]
pub struct Git {
    root: PathBuf,
    remote: String,
    branch: String,
    /// What the remote's address must end with, `.git` aside.
    address: String,
    /// The tip of the branch when the remote was last read.
    tip: String,
}

impl Git {
    /// The checkout that holds `inside`, its current branch, and that branch on
    /// `remote`, whose address must end with `address`.
    ///
    /// # Errors
    /// If git does not know the checkout, or no branch is checked out.
    pub fn open(inside: &Path, remote: &str, address: &str) -> Result<Self, LedgerError> {
        let mut git = Self {
            root: inside.to_path_buf(),
            remote: remote.to_owned(),
            branch: String::new(),
            address: address.to_owned(),
            tip: String::new(),
        };
        git.root = PathBuf::from(git.run(&["rev-parse", "--show-toplevel"])?);
        git.branch = git.run(&["symbolic-ref", "--short", "HEAD"])?;
        Ok(git)
    }

    /// Run git in the checkout and return what it prints, trimmed.
    fn run(&self, arguments: &[&str]) -> Result<String, LedgerError> {
        self.raw(arguments).map(|text| text.trim().to_owned())
    }

    fn raw(&self, arguments: &[&str]) -> Result<String, LedgerError> {
        let failed = |output: String| LedgerError::Git {
            command: arguments.join(" "),
            output,
        };
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(arguments)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .map_err(|e| failed(e.to_string()))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(failed(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ))
        }
    }

    /// Fetch the branch and note its tip.
    fn fetch(&mut self) -> Result<(), LedgerError> {
        let branch = format!("refs/heads/{}", self.branch);
        self.run(&["fetch", "--quiet", &self.remote, &branch])?;
        self.tip = self.run(&["rev-parse", "FETCH_HEAD"])?;
        Ok(())
    }

    /// A file at a commit, or `None` if the commit has none.
    fn file_at(&self, commit: &str, path: &str) -> Result<Option<String>, LedgerError> {
        if self
            .run(&["ls-tree", "--name-only", commit, "--", path])?
            .is_empty()
        {
            return Ok(None);
        }
        self.raw(&["show", &format!("{commit}:{path}")]).map(Some)
    }

    /// Push HEAD to the branch. `false` if the remote refused because the branch
    /// has moved. After a failure the remote is read again, since a push can arrive
    /// although its answer is lost; if it cannot be read, `sent` is called, because
    /// the remote may hold the line.
    fn push_head(&mut self, sent: &dyn Fn()) -> Result<bool, LedgerError> {
        let target = format!("HEAD:refs/heads/{}", self.branch);
        let Err(error) = self.run(&["push", "--quiet", &self.remote, &target]) else {
            return Ok(true);
        };
        if self.fetch().is_err() {
            sent();
            return Err(error);
        }
        if self.tip == self.run(&["rev-parse", "HEAD"])? {
            return Ok(true);
        }
        let behind = ["merge-base", "--is-ancestor", &self.tip, "HEAD"];
        if self.run(&behind).is_ok() {
            Err(error)
        } else {
            Ok(false)
        }
    }
}

impl Remote for Git {
    /// The address is the public repository; the tree is clean apart from the log;
    /// HEAD is the tip of the remote branch, so that the commit is on it and the
    /// next line can be pushed; the committed freeze is that of the run.
    fn check(&mut self, freeze: &Freeze) -> Result<String, LedgerError> {
        let refuse = |why: String| Err(LedgerError::Repository(why));
        let address = self.run(&["remote", "get-url", "--push", &self.remote])?;
        if !address.trim_end_matches(".git").ends_with(&self.address) {
            return refuse(format!("{} is not the public repository", self.remote));
        }
        let status = self.raw(&["status", "--porcelain", "--untracked-files=all"])?;
        if let Some(line) = status.lines().find(|line| !line.ends_with(LOG_PATH)) {
            return refuse(format!("the working tree is not clean: {line}"));
        }
        self.fetch()?;
        let head = self.run(&["rev-parse", "HEAD"])?;
        if head != self.tip {
            let on_it = ["merge-base", "--is-ancestor", &head, &self.tip];
            return refuse(if self.run(&on_it).is_ok() {
                format!(
                    "the branch {} has moved on the remote: pull first",
                    self.branch
                )
            } else {
                format!("commit {head} is not on the remote branch {}", self.branch)
            });
        }
        let path = format!("{RESULTS_PATH}/FREEZE.json");
        let Some(committed) = self.file_at(&head, &path)? else {
            let why = format!("{path} is not committed");
            return Err(LedgerError::Freeze(FreezeError::Missing(why)));
        };
        freeze.compare(&committed).map_err(LedgerError::Freeze)?;
        Ok(head)
    }

    fn log(&mut self) -> Result<String, LedgerError> {
        self.fetch()?;
        let log = self.file_at(&self.tip, LOG_PATH)?;
        Ok(log.unwrap_or_default())
    }

    fn note(&mut self, line: &str) -> Result<(), LedgerError> {
        append(&self.root.join(LOG_PATH), line)
    }

    fn push(
        &mut self,
        line: &str,
        files: Option<(&Path, &str)>,
        sent: &dyn Fn(),
    ) -> Result<(), LedgerError> {
        self.note(line)?;
        let mut paths = vec![LOG_PATH];
        if let Some((from, to)) = files {
            copy(from, &self.root.join(to))?;
            paths.push(to);
        }
        self.run(&[&["add", "--"], &paths[..]].concat())?;
        let parsed: LogLine = serde_json::from_str(line).map_err(|e| LedgerError::Line(1, e))?;
        let state = serde_json::to_string(&parsed.state).expect("a word");
        let message = format!("{QUESTION}: {}", state.trim_matches('"'));
        self.run(&[&["commit", "--quiet", "-m", &message, "--"], &paths[..]].concat())?;
        // `scoring` must follow the log it was checked against. The others only add
        // to the branch, so they may go on top of what others pushed meanwhile.
        let mut tries = if parsed.state == State::Scoring {
            1
        } else {
            PUSHES
        };
        while !self.push_head(sent)? {
            tries -= 1;
            if tries == 0 {
                return Err(LedgerError::Repository(format!(
                    "the branch {} moved on the remote; the line is committed here and not pushed",
                    self.branch
                )));
            }
            self.run(&["rebase", "--quiet", "FETCH_HEAD"])?;
        }
        sent();
        if self.log()?.lines().any(|l| l == line.trim_end()) {
            Ok(())
        } else {
            Err(LedgerError::Repository(
                "the remote does not show the pushed line".into(),
            ))
        }
    }

    fn is_git(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(lines: &[(State, &str)]) -> Vec<LogLine> {
        let line = |&(state, freeze): &(State, &str)| LogLine {
            question: "another".into(),
            snapshot: "snap".into(),
            freeze: freeze.into(),
            commit: String::new(),
            state,
            time: String::new(),
            status: None,
            stage: None,
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn the_log_decides_whether_a_run_may_begin() {
        use State::{ChecksFailed, Complete, Crashed, Prepared, Scoring};
        let ok = |lines: &[(State, &str)]| allowed(&log(lines), "snap", "now").is_ok();
        assert!(ok(&[]));
        assert!(ok(&[(Prepared, "now"), (Prepared, "now")]));
        assert!(!ok(&[(Scoring, "now")]));
        assert!(ok(&[(Scoring, "now"), (Crashed, "now")]));
        assert!(!ok(&[(Scoring, "now"), (Crashed, "now"), (Scoring, "now")]));
        let twice = [(Scoring, "now"), (Crashed, "now")].repeat(2);
        assert!(!ok(&twice), "one rerun only");
        assert!(!ok(&[(Scoring, "old"), (Crashed, "old")]), "changed code");
        assert!(!ok(&[(Scoring, "now"), (Complete, "now")]));
        assert!(!ok(&[(Complete, "old")]));
        assert!(ok(&[(ChecksFailed, "old")]));
        assert!(!ok(&[(ChecksFailed, "now")]));
        assert!(ok(&[(ChecksFailed, "a"), (ChecksFailed, "b")]));
        assert!(!ok(&[
            (ChecksFailed, "a"),
            (ChecksFailed, "b"),
            (ChecksFailed, "c")
        ]));
        // Another snapshot has its own runs.
        assert!(allowed(&log(&[(Complete, "now")]), "other", "now").is_ok());
    }

    #[test]
    fn lines_read_back_and_bad_ones_are_refused() {
        let line = &log(&[(State::ChecksFailed, "f")])[0];
        let text = serde_json::to_string(line).unwrap();
        assert!(text.contains("\"checks-failed\"") && !text.contains("stage"));
        assert_eq!(&parse(&format!("{text}\n\n")).unwrap()[0], line);
        assert!(matches!(
            parse(&format!("{text}\nnonsense\n")),
            Err(LedgerError::Line(2, _))
        ));
    }
}
