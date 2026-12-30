//! The log of the screen by language models (`PROTOCOL-MODEL-SCREEN.md` section 10).
//! It is a log of its own, on a branch of its own.
//!
//! Its lines are not pushed by the program as those of the recovery test are. The
//! program writes a line into the checkout, a person commits and pushes it, and the
//! next step goes on only when it reads that line back from the remote. Nothing here
//! changes the log of the recovery test.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{append, io, Git, LedgerError, FROZEN};
use crate::run::time;

/// The public files of the screen, from the root of the repository.
pub const RESULTS: &str = "crates/coanalysis/results/coanalysis-model-screen-1";
/// Its log.
pub const LOG: &str = "crates/coanalysis/results/coanalysis-model-screen-1/model-screen-runs.jsonl";
/// Its freeze.
pub const FREEZE: &str =
    "crates/coanalysis/results/coanalysis-model-screen-1/model-screen-freeze.json";
/// Its table of synthetic tests.
pub const TESTS: &str =
    "crates/coanalysis/results/coanalysis-model-screen-1/model-screen-synthetic-tests.md";
/// The name of its report, `.md` and `.json` aside.
pub const REPORT: &str = "model-screen-report";
/// Its rules.
pub const RULES: &str = "crates/coanalysis/PROTOCOL-MODEL-SCREEN.md";
/// The one branch whose log and rules count.
pub const BRANCH: &str = "coanalysis/blind-review";

/// Sources outside the frozen ones of the recovery test that the screen uses, from
/// the root of the repository.
pub const SHARED: [&str; 2] = [
    "crates/visionclaw-candidate/src",
    "crates/visionclaw-domain/src",
];
/// The addresses that the public repository has, `.git` aside.
const ADDRESSES: [&str; 3] = [
    "https://github.com/DreamLab-AI/VisionClaw",
    "git@github.com:DreamLab-AI/VisionClaw",
    "ssh://git@github.com/DreamLab-AI/VisionClaw",
];
/// The remote of that name is used, and no other.
const REMOTE: &str = "origin";
/// What GitHub knows of the pushes to the branch.
const ACTIVITY: &str = "https://api.github.com/repos/DreamLab-AI/VisionClaw/activity";

/// States of a screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// The list may be made. Public before it is.
    Listing,
    /// A check failed: no model was asked.
    ChecksFailed,
    /// Requests may be written and models asked. Public before they are.
    Asking,
    /// Every answer is in, and the result may be worked out. Public before it is.
    Scoring,
    /// The report is made.
    Complete,
    /// The screen was given up; the reason says why.
    Void,
}

impl State {
    /// As the log has it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Listing => "listing",
            Self::ChecksFailed => "checks-failed",
            Self::Asking => "asking",
            Self::Scoring => "scoring",
            Self::Complete => "complete",
            Self::Void => "void",
        }
    }
}

/// The commit that fixed the rules and the code, and when GitHub had it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registered {
    /// The last commit on the public branch that changed the rules or the code.
    pub commit: String,
    /// The time it carries, in seconds since 1970.
    pub time: u64,
    /// The time of the push that brought it, UTC, as GitHub gives it.
    pub pushed: String,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// The fixed string `coanalysis-model-screen-1`.
    pub question: String,
    /// The digest of the snapshot.
    pub snapshot: String,
    /// The digest of the freeze.
    pub freeze: String,
    /// The state.
    pub state: State,
    /// UTC.
    pub time: String,
    /// From `asking` on: SHA-256 of the private list, its key, its freeze, its checks
    /// and its calls, so that none can be exchanged once an answer exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    /// From `scoring` on: SHA-256 of all the answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
    /// For `checks-failed` and `void`: one of a few fixed reasons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Line {
    /// A line of now.
    #[must_use]
    pub fn new(question: &str, snapshot: &str, freeze: &str, state: State) -> Self {
        Self {
            question: question.to_owned(),
            snapshot: snapshot.to_owned(),
            freeze: freeze.to_owned(),
            state,
            time: time::now(),
            list: None,
            answers: None,
            reason: None,
        }
    }

    /// Whether another line says the same, at whatever time.
    fn says(&self, other: &Self) -> bool {
        let mut other = other.clone();
        other.time.clone_from(&self.time);
        *self == other
    }
}

/// Where the log is kept.
#[derive(Debug)]
enum Place {
    /// The throwaway log of a rehearsal.
    Folder(PathBuf),
    /// The public repository.
    Git(Box<Git>),
}

/// The log of the screen.
#[derive(Debug)]
pub struct Log(Place);

impl Log {
    /// A throwaway log under `root`.
    #[must_use]
    pub fn rehearsal(root: &Path) -> Self {
        Self(Place::Folder(root.to_path_buf()))
    }

    /// The log on [`BRANCH`] of the public repository, in the checkout that holds
    /// `inside`. Its remote `origin` must be that repository at GitHub.
    ///
    /// # Errors
    /// If the checkout, its branch or the address is another.
    pub fn git(inside: &Path) -> Result<Self, LedgerError> {
        Self::git_at(inside, &ADDRESSES)
    }

    fn git_at(inside: &Path, addresses: &[&str]) -> Result<Self, LedgerError> {
        let git = Git::open(inside, REMOTE, "", BRANCH)?;
        // As git will use it, with every rewriting of addresses done.
        let found = git.run(&["remote", "get-url", REMOTE])?;
        if !addresses.contains(&found.trim_end_matches(".git")) {
            let why = format!("{REMOTE} is not the public repository at GitHub");
            return Err(LedgerError::Repository(why));
        }
        Ok(Self(Place::Git(Box::new(git))))
    }

    /// Whether it is the public one.
    #[must_use]
    pub fn is_public(&self) -> bool {
        matches!(self.0, Place::Git(_))
    }

    /// The root under which the public files lie here.
    #[must_use]
    pub fn root(&self) -> &Path {
        match &self.0 {
            Place::Folder(root) => root,
            Place::Git(git) => &git.root,
        }
    }

    /// A file as the remote holds it now.
    ///
    /// # Errors
    /// If the remote or the file cannot be read.
    pub fn published(&mut self, path: &str) -> Result<Option<String>, LedgerError> {
        match &mut self.0 {
            Place::Folder(root) => {
                let path = root.join(path);
                if !path.exists() {
                    return Ok(None);
                }
                std::fs::read_to_string(&path).map(Some).map_err(io(&path))
            }
            Place::Git(git) => {
                git.fetch()?;
                git.file_at(&git.tip, path)
            }
        }
    }

    /// The commit on the remote branch that last changed the rules or the code, with
    /// its times. `None` in a rehearsal.
    ///
    /// # Errors
    /// If git or GitHub fails, the remote has no rules, or the checkout's rules or code
    /// are not those of the remote.
    pub fn registered(&mut self) -> Result<Option<Registered>, LedgerError> {
        let Place::Git(git) = &mut self.0 else {
            return Ok(None);
        };
        let (commit, time) = registering(git)?;
        let answer = pushes(BRANCH).map_err(|e| {
            LedgerError::Repository(format!("GitHub does not say when it was pushed: {e}"))
        })?;
        let pushed = first_push(&answer, |after| git.is_ancestor(&commit, after))
            .ok_or_else(|| LedgerError::Repository("GitHub knows no push of it".into()))?;
        Ok(Some(Registered {
            commit,
            time,
            pushed,
        }))
    }

    /// The lines that the remote holds.
    ///
    /// # Errors
    /// If they cannot be read.
    pub fn lines(&mut self) -> Result<Vec<Line>, LedgerError> {
        parse(&self.published(LOG)?.unwrap_or_default())
    }

    /// See that the remote holds a line that says the same as `line`. If not, write
    /// it into the checkout, once, for a person to commit and push, and return
    /// `false`. A rehearsal has no remote: there the line is written and counts.
    ///
    /// # Errors
    /// If the log cannot be read or written.
    pub fn on_remote(&mut self, line: &Line) -> Result<bool, LedgerError> {
        if self.lines()?.iter().any(|l| l.says(line)) {
            return Ok(true);
        }
        let path = self.root().join(LOG);
        let here = if path.exists() {
            parse(&std::fs::read_to_string(&path).map_err(io(&path))?)?
        } else {
            Vec::new()
        };
        if !here.iter().any(|l| l.says(line)) {
            let text = serde_json::to_string(line).expect("a line of strings");
            append(&path, &format!("{text}\n"))?;
        }
        Ok(!self.is_public())
    }
}

/// The last commit on the remote branch that touches the rules or the code, and the
/// time it carries.
fn registering(git: &mut Git) -> Result<(String, u64), LedgerError> {
    git.fetch()?;
    if git.file_at(&git.tip, RULES)?.is_none() {
        let why = format!("{RULES} is not on the remote branch");
        return Err(LedgerError::Repository(why));
    }
    let frozen = FROZEN.map(|path| format!("crates/{path}"));
    let paths: Vec<&str> = std::iter::once(RULES)
        .chain(frozen.iter().map(String::as_str))
        .chain(SHARED)
        .collect();
    // Paths are read from the root of the checkout, where git is run.
    let mut difference = vec!["diff", "--name-only", &git.tip, "--"];
    difference.extend(&paths);
    let mut untracked = vec!["ls-files", "--others", "--exclude-standard", "--"];
    untracked.extend(&paths);
    if !git.run(&difference)?.is_empty() || !git.run(&untracked)?.is_empty() {
        let why = "the rules or the code here are not those of the remote branch";
        return Err(LedgerError::Repository(why.into()));
    }
    let mut last = vec!["log", "-1", "--format=%H %ct", &git.tip, "--"];
    last.extend(&paths);
    let found = git.run(&last)?;
    let time = |(commit, time): (&str, &str)| Some((commit.to_owned(), time.parse().ok()?));
    found
        .split_once(' ')
        .and_then(time)
        .ok_or_else(|| LedgerError::Repository("no commit has the rules".into()))
}

/// A push as GitHub tells of it.
#[derive(Debug, Deserialize)]
struct Push {
    after: String,
    timestamp: String,
}

/// The last hundred pushes to a branch, as GitHub saw them.
fn pushes(branch: &str) -> Result<Vec<Push>, ureq::Error> {
    ureq::get(ACTIVITY)
        .query("ref", format!("refs/heads/{branch}"))
        .query("per_page", "100")
        .header("User-Agent", "coanalysis")
        .header("Accept", "application/vnd.github+json")
        .call()?
        .body_mut()
        .read_json()
}

/// The time of the first push after which the branch held the commit. Times of one
/// form sort as text.
fn first_push(pushes: &[Push], holds: impl Fn(&str) -> bool) -> Option<String> {
    pushes
        .iter()
        .filter(|push| push.timestamp.ends_with('Z') && holds(&push.after))
        .map(|push| push.timestamp.clone())
        .min()
}

fn parse(text: &str) -> Result<Vec<Line>, LedgerError> {
    let lines = text.lines().enumerate();
    lines
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(at, line)| serde_json::from_str(line).map_err(|e| LedgerError::Line(at + 1, e)))
        .collect()
}

/// Whether a list may be made under this freeze. One screen answers the question, on
/// whatever snapshot.
///
/// # Errors
/// [`LedgerError::Forbidden`] with the rule.
pub fn may_list(log: &[Line], freeze: &str) -> Result<(), LedgerError> {
    let any = |state| log.iter().any(|l| l.state == state);
    let failed = |freeze: &str| {
        log.iter()
            .any(|l| l.state == State::ChecksFailed && l.freeze == freeze)
    };
    let open = log
        .iter()
        .any(|l| l.state == State::Listing && l.freeze != freeze && !failed(&l.freeze));
    let failures = log.iter().filter(|l| l.state == State::ChecksFailed);
    let rule = if any(State::Complete) {
        "the screen is complete"
    } else if any(State::Void) {
        "the screen was given up; it is not repeated"
    } else if any(State::Scoring) {
        "the screen is being scored"
    } else if any(State::Asking) {
        "models have been asked"
    } else if failed(freeze) {
        "the checks failed under this freeze; a repair needs a new one"
    } else if failures.count() > 2 {
        "two repairs have failed; the owner decides"
    } else if open {
        "a list was allowed under another freeze and no failed check is logged for it"
    } else {
        return Ok(());
    };
    Err(LedgerError::Forbidden(rule))
}

/// Whether a screen that began may go on with this very list. With `answers`, the
/// digest of all of them, it is to be scored: then `scoring` may stand already, for
/// the same answers.
///
/// # Errors
/// [`LedgerError::Forbidden`] with the rule.
pub fn may_go_on(
    log: &[Line],
    freeze: &str,
    list: &str,
    answers: Option<&str>,
) -> Result<(), LedgerError> {
    let rule = match log.last() {
        Some(l) if l.state == State::Complete => "the screen is complete",
        Some(l) if l.state == State::Void => "the screen was given up",
        Some(l) if ![State::Asking, State::Scoring].contains(&l.state) => {
            "no model may be asked yet"
        }
        Some(l) if l.freeze != freeze => "it began under another freeze",
        Some(l) if l.list.as_deref() != Some(list) => {
            "the list, its key, its checks or its calls are not those that were logged"
        }
        Some(l) if l.state == State::Scoring && l.answers.as_deref() != answers => {
            if answers.is_some() {
                "scoring began with other answers"
            } else {
                "scoring has begun: no answer is taken any more"
            }
        }
        Some(_) => return Ok(()),
        None => "the log is empty",
    };
    Err(LedgerError::Forbidden(rule))
}

#[cfg(test)]
mod tests {
    use super::State::{Asking, ChecksFailed, Complete, Listing, Scoring, Void};
    use super::*;

    fn log(lines: &[(State, &str)]) -> Vec<Line> {
        let line = |&(state, freeze): &(State, &str)| Line {
            list: [Asking, Scoring]
                .contains(&state)
                .then(|| "list".to_owned()),
            answers: (state == Scoring).then(|| "answers".to_owned()),
            ..Line::new("q", "snap", freeze, state)
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn one_screen_whatever_the_snapshot() {
        let ok = |lines: &[(State, &str)]| may_list(&log(lines), "now").is_ok();
        assert!(ok(&[]));
        assert!(ok(&[(Listing, "now")]), "the same list again");
        assert!(!ok(&[(Listing, "old")]), "another draw");
        assert!(ok(&[(Listing, "old"), (ChecksFailed, "old")]));
        assert!(!ok(&[(Listing, "now"), (ChecksFailed, "now")]));
        assert!(!ok(&[
            (ChecksFailed, "a"),
            (ChecksFailed, "b"),
            (ChecksFailed, "c")
        ]));
        for state in [Asking, Scoring, Complete, Void] {
            assert!(!ok(&[(Listing, "now"), (state, "now")]), "{state:?}");
            assert!(!ok(&[(state, "old")]), "{state:?}");
        }
        let mut elsewhere = log(&[(Complete, "old")]);
        elsewhere[0].snapshot = "another".into();
        assert!(may_list(&elsewhere, "now").is_err());
    }

    #[test]
    fn only_the_logged_list_and_answers_are_scored() {
        let may = |lines: &[(State, &str)], list, answers| {
            may_go_on(&log(lines), "now", list, answers).is_ok()
        };
        let asked = [(Listing, "now"), (Asking, "now")];
        assert!(may(&asked, "list", None));
        assert!(may(&asked, "list", Some("answers")));
        assert!(!may(&asked, "another", None));
        assert!(!may(&asked[..1], "list", None));
        assert!(!may(&[(Asking, "old")], "list", None));
        let scoring = [(Asking, "now"), (Scoring, "now")];
        assert!(may(&scoring, "list", Some("answers")));
        assert!(!may(&scoring, "list", Some("others")), "other answers");
        assert!(!may(&scoring, "list", None), "no more answers");
        for state in [Complete, Void] {
            assert!(!may(&[(Asking, "now"), (state, "now")], "list", None));
        }
    }

    fn git(dir: &Path, arguments: &[&str]) -> String {
        // Through the wrapper of the runner, so that nothing else starts a process.
        let git = Git {
            root: dir.to_path_buf(),
            remote: String::new(),
            branch: String::new(),
            address: String::new(),
            tip: String::new(),
            head: None,
            pause: std::time::Duration::ZERO,
        };
        git.run(arguments).unwrap()
    }

    /// A checkout on the branch with the rules pushed to a folder named as the public
    /// repository is.
    fn checkout(dir: &Path) -> (PathBuf, String) {
        let remote = dir.join("DreamLab-AI/VisionClaw");
        std::fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--quiet", "--bare"]);
        let here = dir.join("here");
        std::fs::create_dir_all(here.join("crates/coanalysis/src")).unwrap();
        git(&here, &["init", "--quiet", "-b", BRANCH]);
        git(&here, &["config", "user.name", "nobody"]);
        git(&here, &["config", "user.email", "nobody@example.invalid"]);
        let address = remote.to_str().unwrap().to_owned();
        git(&here, &["remote", "add", REMOTE, &address]);
        commit(&here, RULES, "rules");
        (here, address)
    }

    fn commit(here: &Path, path: &str, text: &str) -> String {
        std::fs::write(here.join(path), text).unwrap();
        git(here, &["add", "."]);
        git(here, &["commit", "--quiet", "-m", text]);
        git(here, &["push", "--quiet", REMOTE, BRANCH]);
        git(here, &["rev-parse", "HEAD"])
    }

    #[test]
    fn a_folder_named_as_the_public_repository_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let (here, address) = checkout(dir.path());
        assert!(Log::git(&here).is_err());
        for good in ADDRESSES {
            for end in ["", ".git"] {
                git(
                    &here,
                    &["remote", "set-url", REMOTE, &format!("{good}{end}")],
                );
                assert!(Log::git(&here).is_ok(), "{good}{end}");
            }
        }
        // An address that git rewrites to the folder is the folder.
        let rewrite = format!("url.{address}.insteadOf");
        git(&here, &["config", &rewrite, ADDRESSES[0]]);
        git(&here, &["remote", "set-url", REMOTE, ADDRESSES[0]]);
        assert!(Log::git(&here).is_err());
    }

    #[test]
    fn a_line_counts_only_once_it_is_on_the_remote() {
        let dir = tempfile::tempdir().unwrap();
        let (here, address) = checkout(dir.path());
        let mut log = Log::git_at(&here, &[&address]).unwrap();
        assert!(log.is_public());
        let line = Line::new("q", "snap", "freeze", Listing);
        assert!(!log.on_remote(&line).unwrap());
        assert!(!log.on_remote(&line).unwrap(), "written once, not pushed");
        let text = std::fs::read_to_string(here.join(LOG)).unwrap();
        assert_eq!(text.lines().count(), 1);
        commit(&here, LOG, &text);
        assert!(log.on_remote(&line).unwrap());
    }

    #[test]
    fn a_change_of_rules_or_code_registers_anew_and_a_result_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let (here, address) = checkout(dir.path());
        let Log(Place::Git(mut remote)) = Log::git_at(&here, &[&address]).unwrap() else {
            unreachable!()
        };
        let first = registering(&mut remote).unwrap().0;
        let code = commit(&here, "crates/coanalysis/src/a.rs", "code");
        assert_ne!(first, code);
        assert_eq!(registering(&mut remote).unwrap().0, code);
        commit(&here, "other", "something else");
        assert_eq!(registering(&mut remote).unwrap().0, code);
        std::fs::write(here.join(RULES), "changed here only").unwrap();
        assert!(registering(&mut remote).is_err());
        git(&here, &["checkout", "--", "."]);
        std::fs::write(here.join("crates/coanalysis/src/b.rs"), "new").unwrap();
        assert!(registering(&mut remote).is_err());
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn github_says_when_a_branch_was_pushed() {
        let pushes = pushes("main").unwrap();
        let newest = pushes.first().unwrap();
        assert_eq!(newest.after.len(), 40);
        assert!(first_push(&pushes, |after| after == newest.after).is_some());
    }

    #[test]
    fn the_first_push_that_holds_the_commit_counts() {
        let push = |after: &str, timestamp: &str| Push {
            after: after.into(),
            timestamp: timestamp.into(),
        };
        let pushes = [
            push("c", "2026-12-30T12:00:00Z"),
            push("b", "2026-12-30T09:00:00Z"),
            push("a", "2026-12-29T09:00:00Z"),
        ];
        let first = first_push(&pushes, |after| after != "a");
        assert_eq!(first.as_deref(), Some("2026-12-30T09:00:00Z"));
        assert_eq!(first_push(&pushes, |_| false), None);
    }
}
