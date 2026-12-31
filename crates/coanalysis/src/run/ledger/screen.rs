//! The log of the screen by language models (`PROTOCOL-MODEL-SCREEN.md` section 10).
//! It is a log of its own, on a branch of its own.
//!
//! The lines `listing`, `checks-failed` and `asking` are written into the checkout by
//! the program and pushed by whoever runs it; the next step goes on only when it reads
//! the line back from the remote. The lines from which a result could be known,
//! `scoring`, `complete` and `void`, are pushed by the program itself
//! ([`Log::publish`]), so that no result exists without a public trace. Nothing here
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

/// What belongs to one registered question: its rules, its branch and its public files,
/// from the root of the repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Registration {
    /// The rules.
    pub rules: &'static str,
    /// The one branch whose log and rules count.
    pub branch: &'static str,
    /// The folder of the public files.
    pub results: &'static str,
    /// The log.
    pub log: &'static str,
    /// The freeze.
    pub freeze: &'static str,
    /// The table of synthetic tests.
    pub tests: &'static str,
}

/// The screen by language models.
pub const SCREEN: Registration = Registration {
    rules: RULES,
    branch: BRANCH,
    results: RESULTS,
    log: LOG,
    freeze: FREEZE,
    tests: TESTS,
};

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
    /// A freeze was made. Only the fusion test logs it, so that every one is seen.
    Frozen,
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
            Self::Frozen => "frozen",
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
    /// The last commit on the public branch that changed the rules or the code. It was
    /// the tip of the push that brought it.
    pub commit: String,
    /// The time of that push, UTC, as GitHub gives it. The seed's round follows from
    /// it; the time that the commit carries counts for nothing.
    pub pushed: String,
    /// How many registering commits were pushed to the branch, this one among them. Each
    /// could have given a seed.
    pub commits: usize,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// The name of the question, such as `coanalysis-model-screen-1`.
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
    /// From `asking` on: SHA-256 of the path of the one folder of the calls and of every
    /// request in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calls: Option<String>,
    /// From `scoring` on: SHA-256 of all the answers and of the log of calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
    /// SHA-256 of the report's JSON file, if one was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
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
            calls: None,
            answers: None,
            report: None,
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

/// The log of one registered question.
#[derive(Debug)]
pub struct Log {
    place: Place,
    of: &'static Registration,
}

impl Log {
    /// A throwaway log of the screen under `root`.
    #[must_use]
    pub fn rehearsal(root: &Path) -> Self {
        Self::rehearsal_of(&SCREEN, root)
    }

    /// A throwaway log of any registered question under `root`.
    #[must_use]
    pub fn rehearsal_of(of: &'static Registration, root: &Path) -> Self {
        Self {
            place: Place::Folder(root.to_path_buf()),
            of,
        }
    }

    /// The log of the screen on [`BRANCH`] of the public repository, in the checkout that
    /// holds `inside`. Its remote `origin` must be that repository at GitHub.
    ///
    /// # Errors
    /// If the checkout, its branch or the address is another.
    pub fn git(inside: &Path) -> Result<Self, LedgerError> {
        Self::git_of(&SCREEN, inside)
    }

    /// The same for any registered question, on its own branch.
    ///
    /// # Errors
    /// As [`Log::git`].
    pub fn git_of(of: &'static Registration, inside: &Path) -> Result<Self, LedgerError> {
        Self::git_at(of, inside, &ADDRESSES)
    }

    fn git_at(
        of: &'static Registration,
        inside: &Path,
        addresses: &[&str],
    ) -> Result<Self, LedgerError> {
        let git = Git::open(inside, REMOTE, "", of.branch)?;
        if !is_at(&git, addresses)? {
            let why = format!("{REMOTE} is not the public repository at GitHub");
            return Err(LedgerError::Repository(why));
        }
        Ok(Self {
            place: Place::Git(Box::new(git)),
            of,
        })
    }

    /// Whether it is the public one.
    #[must_use]
    pub fn is_public(&self) -> bool {
        matches!(self.place, Place::Git(_))
    }

    /// The root under which the public files lie here.
    #[must_use]
    pub fn root(&self) -> &Path {
        match &self.place {
            Place::Folder(root) => root,
            Place::Git(git) => &git.root,
        }
    }

    /// A file as the remote holds it now.
    ///
    /// # Errors
    /// If the remote or the file cannot be read.
    pub fn published(&mut self, path: &str) -> Result<Option<String>, LedgerError> {
        match &mut self.place {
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
    /// the time of its push. `None` in a rehearsal.
    ///
    /// # Errors
    /// If git or GitHub fails, the remote has no rules, the checkout's rules or code are
    /// not those of the remote, a merge set them back, the branch was ever rewritten or
    /// deleted, or the commit was not the tip of the push that brought it.
    pub fn registered(&mut self) -> Result<Option<Registered>, LedgerError> {
        let Place::Git(git) = &mut self.place else {
            return Ok(None);
        };
        let commit = registering(git, self.of.rules)?;
        let answer = pushes(self.of.branch)?;
        let pushed = first_push(&answer, &commit, |after| git.is_ancestor(&commit, after))
            .map_err(|why| LedgerError::Repository(why.into()))?;
        let commits = registering_commits(git, self.of.rules, &answer)?;
        Ok(Some(Registered {
            commit,
            pushed,
            commits,
        }))
    }

    /// The lines that the remote holds.
    ///
    /// # Errors
    /// If they cannot be read.
    pub fn lines(&mut self) -> Result<Vec<Line>, LedgerError> {
        parse(&self.published(self.of.log)?.unwrap_or_default())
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
        let path = self.root().join(self.of.log);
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

    /// Commit `line`, with `files` (name and text) put into the folder of the public
    /// files, push it, and return once the remote shows it. Nothing is done if it shows
    /// it already. The commit is made on the tip of the remote branch, which the checkout
    /// must hold; the push is never forced.
    ///
    /// # Errors
    /// If the checkout is not as the remote, or the push does not land. The line may be
    /// tried again.
    pub fn publish(&mut self, line: &Line, files: &[(String, String)]) -> Result<(), LedgerError> {
        if self.lines()?.iter().any(|l| l.says(line)) {
            return Ok(());
        }
        let text = serde_json::to_string(line).expect("a line of strings") + "\n";
        let Registration {
            branch,
            results,
            log: log_path,
            ..
        } = *self.of;
        let git = match &mut self.place {
            Place::Folder(root) => {
                for (name, content) in files {
                    let path = root.join(results).join(name);
                    let dir = path.parent().expect("a file in a folder");
                    std::fs::create_dir_all(dir).map_err(io(dir))?;
                    std::fs::write(&path, content).map_err(io(&path))?;
                }
                return append(&root.join(log_path), &text);
            }
            Place::Git(git) => git,
        };
        let refuse = |why: &str| Err(LedgerError::Repository(why.to_owned()));
        git.same_branch()?;
        if git.run(&["rev-parse", "HEAD"])? != git.tip {
            return refuse(
                "the checkout is not at the tip of the remote branch: pull or push first",
            );
        }
        let path = git.root.join(log_path);
        let published = git.file_at("HEAD", log_path)?.unwrap_or_default();
        if std::fs::read_to_string(&path).unwrap_or_default() != published {
            return refuse("the log here holds what is not on the remote branch");
        }
        let scratch = tempfile::tempdir().map_err(io(&std::env::temp_dir()))?;
        let index = scratch.path().join("index");
        let index = Some(index.as_path());
        git.with(&["read-tree", &git.tip], index, None)?;
        let log = (log_path.to_owned(), published + &text);
        let files = files
            .iter()
            .map(|(name, content)| (format!("{results}/{name}"), content.clone()))
            .chain([log]);
        for (path, content) in files {
            let blob = git.with(&["hash-object", "-w", "--stdin"], None, Some(&content))?;
            let entry = format!("100644,{},{path}", blob.trim());
            git.with(
                &["update-index", "--add", "--cacheinfo", &entry],
                index,
                None,
            )?;
        }
        let tree = git.with(&["write-tree"], index, None)?;
        let message = format!("{}: {}", line.question, line.state.name());
        let commit = git.run(&["commit-tree", tree.trim(), "-p", &git.tip, "-m", &message])?;
        let target = format!("{commit}:refs/heads/{branch}");
        let sent = git.run(&["push", "--quiet", REMOTE, &target]);
        // Whatever the answer, what the remote shows decides.
        git.fetch()?;
        if !git.is_ancestor(&commit, &git.tip) {
            sent?;
            return refuse("the remote took the push and does not show the line");
        }
        // The line is public: a checkout that cannot follow is told, and is no error.
        if let Err(e) = git.run(&["merge", "--quiet", "--ff-only", &commit]) {
            eprintln!(
                "coanalysis: the line is on the remote, but the checkout did not follow: {e}"
            );
        }
        Ok(())
    }
}

/// Whether the remote [`REMOTE`] has one of these addresses, `.git` aside, as git will use
/// them with every rewriting of addresses done.
pub(super) fn is_at(git: &Git, addresses: &[&str]) -> Result<bool, LedgerError> {
    for which in [
        &["remote", "get-url", REMOTE][..],
        &["remote", "get-url", "--push", REMOTE],
    ] {
        let found = git.run(which)?;
        if !addresses.contains(&found.trim_end_matches(".git")) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The paths of the rules and of the code, from the root of the checkout, where git is
/// run.
fn registered_paths(rules: &str) -> Vec<String> {
    let frozen = FROZEN.map(|path| format!("crates/{path}"));
    std::iter::once(rules.to_owned())
        .chain(frozen)
        .chain(SHARED.map(str::to_owned))
        .collect()
}

/// The last commit up to `tip` that touches one of `paths`; empty if there is none.
fn last_change(git: &Git, tip: &str, paths: &[String]) -> Result<String, LedgerError> {
    let mut last = vec!["log", "-1", "--format=%H", tip, "--"];
    last.extend(paths.iter().map(String::as_str));
    git.run(&last)
}

/// The last commit of the checkout that holds `inside` that changed the code of a
/// question: the frozen sources and the shared crates, but no rules of its own. The
/// made-up vaults of its table take their seed from it.
///
/// # Errors
/// If git fails, or the code here is not as committed.
pub fn code_commit(inside: &Path) -> Result<String, LedgerError> {
    let git = Git::on_any_branch(inside, REMOTE, "", BRANCH)?;
    let paths = registered_paths(FROZEN[0]).split_off(1);
    let mut status = vec!["status", "--porcelain", "--"];
    status.extend(paths.iter().map(String::as_str));
    if !git.run(&status)?.is_empty() {
        let why = "the code here holds changes that are not committed";
        return Err(LedgerError::Repository(why.into()));
    }
    let commit = last_change(&git, "HEAD", &paths)?;
    if commit.is_empty() {
        return Err(LedgerError::Repository("no commit has the code".into()));
    }
    Ok(commit)
}

/// How many commits were ever the registering one after a push: each could have given a
/// seed.
fn registering_commits(git: &Git, rules: &str, pushes: &[Push]) -> Result<usize, LedgerError> {
    let paths = registered_paths(rules);
    let mut found = std::collections::BTreeSet::new();
    for push in pushes {
        if git.file_at(&push.after, rules)?.is_some() {
            found.insert(last_change(git, &push.after, &paths)?);
        }
    }
    Ok(found.len())
}

/// The last commit on the remote branch that touches the rules or the code.
fn registering(git: &mut Git, rules: &str) -> Result<String, LedgerError> {
    git.fetch()?;
    if git.file_at(&git.tip, rules)?.is_none() {
        let why = format!("{rules} is not on the remote branch");
        return Err(LedgerError::Repository(why));
    }
    let owned = registered_paths(rules);
    let paths: Vec<&str> = owned.iter().map(String::as_str).collect();
    let mut difference = vec!["diff", "--name-only", &git.tip, "--"];
    difference.extend(&paths);
    let mut untracked = vec!["ls-files", "--others", "--exclude-standard", "--"];
    untracked.extend(&paths);
    if !git.run(&difference)?.is_empty() || !git.run(&untracked)?.is_empty() {
        let why = "the rules or the code here are not those of the remote branch";
        return Err(LedgerError::Repository(why.into()));
    }
    let found = last_change(git, &git.tip, &owned)?;
    if found.is_empty() {
        return Err(LedgerError::Repository("no commit has the rules".into()));
    }
    // A merge that takes the tree of an earlier commit hides those after it, and would
    // give that commit's old push, and so its seed, a second time. Merges themselves are
    // left out: one that changes nothing here is innocent.
    let since = format!("{found}..{}", git.tip);
    let mut later = vec!["rev-list", "--full-history", "--no-merges", &since, "--"];
    later.extend(&paths);
    if !git.run(&later)?.is_empty() {
        let why = "a merge set the rules or the code back to an earlier commit: commit anew";
        return Err(LedgerError::Repository(why.into()));
    }
    Ok(found)
}

/// A push as GitHub tells of it.
#[derive(Debug, Deserialize)]
pub(super) struct Push {
    pub(super) after: String,
    pub(super) timestamp: String,
    pub(super) activity_type: String,
}

/// Most pushes that one answer of GitHub tells of.
pub(super) const MOST_PUSHES: usize = 100;

/// What GitHub answers when asked for the last hundred pushes to a branch, as it saw
/// them: the text, as it came. `token` is needed for a repository that is not public.
pub(super) fn activity(
    address: &str,
    branch: &str,
    token: Option<&str>,
) -> Result<String, ureq::Error> {
    let mut request = ureq::get(address)
        .query("ref", format!("refs/heads/{branch}"))
        .query("per_page", MOST_PUSHES.to_string())
        .header("User-Agent", "coanalysis")
        .header("Accept", "application/vnd.github+json");
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    request.call()?.body_mut().read_to_string()
}

/// The last hundred pushes to a branch of the public repository.
fn pushes(branch: &str) -> Result<Vec<Push>, LedgerError> {
    let refuse =
        |e: String| LedgerError::Repository(format!("GitHub does not say when it was pushed: {e}"));
    let answer = activity(ACTIVITY, branch, None).map_err(|e| refuse(e.to_string()))?;
    serde_json::from_str(&answer).map_err(|e| refuse(e.to_string()))
}

/// The time of the first push after which the branch held `commit`. Times of one form
/// sort as text.
///
/// Each push fixes one round of the beacon, so one push must not offer a choice of
/// commits: the commit must be the tip that the push left, and a branch that was ever
/// rewritten or deleted is refused, as is one whose history GitHub gives only in part.
fn first_push(
    pushes: &[Push],
    commit: &str,
    holds: impl Fn(&str) -> bool,
) -> Result<String, &'static str> {
    if pushes.len() >= MOST_PUSHES {
        return Err("the branch was pushed too often for its whole history to be seen");
    }
    let rewritten =
        |push: &Push| ["force_push", "branch_deletion"].contains(&push.activity_type.as_str());
    if pushes.iter().any(rewritten) {
        return Err("the branch was rewritten or deleted: no seed is taken from it");
    }
    let first = pushes
        .iter()
        .filter(|push| time::seconds(&push.timestamp).is_some() && holds(&push.after))
        .min_by_key(|push| &push.timestamp)
        .ok_or("GitHub knows no push of it")?;
    if first.after != commit {
        return Err(
            "the registering commit was not the last commit of its push: commit anew and \
                    push that commit alone",
        );
    }
    Ok(first.timestamp.clone())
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
        "its report is complete"
    } else if any(State::Void) {
        "it was given up, and is not repeated"
    } else if any(State::Scoring) {
        "scoring has begun"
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

/// Whether a screen that began may go on with this very list and folder of calls. With `answers`, the
/// digest of all of them, it is to be scored: then `scoring` may stand already, for
/// the same answers.
///
/// # Errors
/// [`LedgerError::Forbidden`] with the rule.
pub fn may_go_on(
    log: &[Line],
    freeze: &str,
    list: &str,
    calls: &str,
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
        Some(l) if l.calls.as_deref() != Some(calls) => {
            "the folder of the calls or its requests are not those that were logged"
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

/// Whether a test that asks nobody may be scored: its `listing` line stands last, or its
/// own `scoring` line does, for the same draw. The second is a run that stopped on the
/// way, and with the same code and seed it can only give the same result again.
///
/// # Errors
/// [`LedgerError::Forbidden`] with the rule.
pub fn may_score(log: &[Line], freeze: &str, draw: &str) -> Result<(), LedgerError> {
    let last = log.iter().rfind(|l| l.state != State::Frozen);
    let rule = match last {
        Some(l) if l.state == State::Complete => "its report is complete",
        Some(l) if l.state == State::Void => "it was given up, and is not repeated",
        Some(l) if ![State::Listing, State::Scoring].contains(&l.state) => {
            "nothing may be scored now"
        }
        Some(l) if l.freeze != freeze => "it began under another freeze",
        Some(l) if l.state == State::Scoring && l.list.as_deref() != Some(draw) => {
            "scoring began with another draw"
        }
        Some(_) => return Ok(()),
        None => "no list was allowed",
    };
    Err(LedgerError::Forbidden(rule))
}

#[cfg(test)]
mod tests {
    use super::State::{Asking, ChecksFailed, Complete, Frozen, Listing, Scoring, Void};
    use super::*;

    fn log(lines: &[(State, &str)]) -> Vec<Line> {
        let line = |&(state, freeze): &(State, &str)| Line {
            list: [Asking, Scoring]
                .contains(&state)
                .then(|| "list".to_owned()),
            calls: [Asking, Scoring]
                .contains(&state)
                .then(|| "calls".to_owned()),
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
    fn a_test_that_asks_nobody_is_scored_once_for_one_draw() {
        let may = |lines: &[(State, &str)], draw| may_score(&log(lines), "now", draw).is_ok();
        assert!(may(&[(Listing, "now")], "list"));
        let begun = [(Listing, "now"), (Scoring, "now")];
        assert!(may(&begun, "list"), "a run that stopped goes on");
        assert!(!may(&begun, "another"));
        assert!(!may(&[(Listing, "old")], "list"));
        for state in [ChecksFailed, Asking, Complete, Void] {
            assert!(
                !may(&[(Listing, "now"), (state, "now")], "list"),
                "{state:?}"
            );
        }
        assert!(!may(&[], "list"));
        assert!(!may(&[(Frozen, "now")], "list"), "a freeze allows nothing");
        assert!(may(&[(Listing, "now"), (Frozen, "later")], "list"));
    }

    #[test]
    fn only_the_logged_list_and_answers_are_scored() {
        let may = |lines: &[(State, &str)], list, answers| {
            may_go_on(&log(lines), "now", list, "calls", answers).is_ok()
        };
        let asked = [(Listing, "now"), (Asking, "now")];
        assert!(may(&asked, "list", None));
        assert!(may(&asked, "list", Some("answers")));
        assert!(!may(&asked, "another", None));
        let elsewhere = may_go_on(&log(&asked), "now", "list", "another folder", None);
        assert!(elsewhere.unwrap_err().to_string().contains("folder"));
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

    fn opened(here: &Path, address: &str) -> Log {
        Log::git_at(&SCREEN, here, &[address]).unwrap()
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
        let mut log = opened(&here, &address);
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
        let Place::Git(mut remote) = opened(&here, &address).place else {
            unreachable!()
        };
        let first = registering(&mut remote, RULES).unwrap();
        let code = commit(&here, "crates/coanalysis/src/a.rs", "code");
        assert_ne!(first, code);
        assert_eq!(registering(&mut remote, RULES).unwrap(), code);
        commit(&here, "other", "something else");
        assert_eq!(registering(&mut remote, RULES).unwrap(), code);
        std::fs::write(here.join(RULES), "changed here only").unwrap();
        assert!(registering(&mut remote, RULES).is_err());
        git(&here, &["checkout", "--", "."]);
        std::fs::write(here.join("crates/coanalysis/src/b.rs"), "new").unwrap();
        assert!(registering(&mut remote, RULES).is_err());
    }

    /// A reviewer's attack: five commits of the rules, each pushed, and then a merge with
    /// the tree of the second one, to have its seed after all.
    #[test]
    fn a_merge_cannot_bring_back_an_earlier_commit() {
        for old_first in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (here, address) = checkout(dir.path());
            let Place::Git(mut remote) = opened(&here, &address).place else {
                unreachable!()
            };
            let commits = [1, 2, 3, 4, 5].map(|n| commit(&here, RULES, &format!("rules {n}")));
            let tree = format!("{}^{{tree}}", commits[1]);
            let mut parents = [commits[4].as_str(), commits[1].as_str()];
            if old_first {
                parents.reverse();
            }
            let [p, q] = parents;
            let merge = git(
                &here,
                &["commit-tree", &tree, "-p", p, "-p", q, "-m", "merge"],
            );
            git(&here, &["reset", "--quiet", "--hard", &merge]);
            git(&here, &["push", "--quiet", REMOTE, BRANCH]);
            let why = registering(&mut remote, RULES).unwrap_err().to_string();
            assert!(why.contains("a merge set the rules"), "{old_first}: {why}");
            // A new commit registers anew.
            let anew = commit(&here, RULES, "rules 6");
            assert_eq!(registering(&mut remote, RULES).unwrap(), anew);
        }
    }

    #[test]
    fn an_innocent_merge_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let (here, address) = checkout(dir.path());
        let Place::Git(mut remote) = opened(&here, &address).place else {
            unreachable!()
        };
        git(&here, &["checkout", "--quiet", "-b", "main"]);
        std::fs::write(here.join("other"), "other").unwrap();
        git(&here, &["add", "."]);
        git(&here, &["commit", "--quiet", "-m", "other"]);
        git(&here, &["checkout", "--quiet", BRANCH]);
        let rules = commit(&here, RULES, "rules anew");
        let merge = |message: &str| {
            git(
                &here,
                &["merge", "--quiet", "--no-ff", "-m", message, "main"],
            );
            git(&here, &["push", "--quiet", REMOTE, BRANCH]);
            git(&here, &["rev-parse", "HEAD"])
        };
        merge("one");
        assert_eq!(registering(&mut remote, RULES).unwrap(), rules);
        // One that brings new code is itself the registering commit.
        git(&here, &["checkout", "--quiet", "main"]);
        std::fs::write(here.join("crates/coanalysis/src/a.rs"), "code").unwrap();
        git(&here, &["add", "."]);
        git(&here, &["commit", "--quiet", "-m", "code"]);
        git(&here, &["checkout", "--quiet", BRANCH]);
        let merged = merge("two");
        assert_eq!(registering(&mut remote, RULES).unwrap(), merged);
    }

    #[test]
    fn every_registering_commit_that_was_pushed_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        let (here, address) = checkout(dir.path());
        let first = git(&here, &["rev-parse", "HEAD"]);
        let changes = [
            commit(&here, "crates/coanalysis/src/a.rs", "code"),
            commit(&here, "other", "something else"),
            commit(&here, RULES, "rules anew"),
        ];
        let Place::Git(remote) = opened(&here, &address).place else {
            unreachable!()
        };
        let mut pushes = vec![push(&first, "2026-12-30T08:00:00Z")];
        assert_eq!(registering_commits(&remote, RULES, &pushes).unwrap(), 1);
        pushes.extend(changes.iter().map(|c| push(c, "2026-12-30T09:00:00Z")));
        assert_eq!(registering_commits(&remote, RULES, &pushes).unwrap(), 3);
    }

    #[test]
    fn the_commit_of_the_code_is_that_of_its_last_change() {
        let dir = tempfile::tempdir().unwrap();
        let (here, _) = checkout(dir.path());
        let code = commit(&here, "crates/coanalysis/src/a.rs", "code");
        commit(&here, RULES, "rules anew");
        commit(&here, "other", "something else");
        assert_eq!(code_commit(&here).unwrap(), code);
        std::fs::write(here.join("crates/coanalysis/src/a.rs"), "more").unwrap();
        assert!(code_commit(&here).is_err());
    }

    /// If the branch must have another name, the code and the rules change together.
    #[test]
    fn the_rules_name_the_branch_of_the_code() {
        let rules = crate::run::crates_dir().join("coanalysis/PROTOCOL-MODEL-SCREEN.md");
        let rules = std::fs::read_to_string(rules).unwrap();
        let steps = rules.split("\n## 10.").nth(1).unwrap();
        let steps = steps.split("\n## 11.").next().unwrap();
        assert!(steps.contains(&format!("on the branch `{BRANCH}`")));
    }

    #[test]
    #[ignore = "asks GitHub"]
    fn github_says_when_a_branch_was_pushed() {
        let pushes = pushes("main").unwrap();
        let newest = pushes.first().unwrap();
        assert_eq!(newest.after.len(), 40);
        assert!(!newest.activity_type.is_empty());
        assert!(time::seconds(&newest.timestamp).is_some());
    }

    fn push(after: &str, timestamp: &str) -> Push {
        Push {
            after: after.into(),
            timestamp: timestamp.into(),
            activity_type: "push".into(),
        }
    }

    #[test]
    fn the_first_push_that_holds_the_commit_counts() {
        let pushes = [
            push("c", "2026-12-30T12:00:00Z"),
            push("b", "2026-12-30T09:00:00Z"),
            push("a", "2026-12-29T09:00:00Z"),
        ];
        let first = first_push(&pushes, "b", |after| after != "a");
        assert_eq!(first, Ok("2026-12-30T09:00:00Z".to_owned()));
        assert!(first_push(&pushes, "b", |_| false).is_err());
    }

    /// Several commits in one push, or a branch that is set back to each of them, would
    /// give several seeds for one round of the beacon.
    #[test]
    fn one_push_gives_one_seed() {
        let one = [push("tip", "2026-12-30T09:00:00Z")];
        assert!(first_push(&one, "tip", |_| true).is_ok());
        assert!(first_push(&one, "below-the-tip", |_| true).is_err());
        for sort in ["force_push", "branch_deletion"] {
            let mut pushes = vec![
                push("tip", "2026-12-30T09:00:00Z"),
                push("old", "2026-12-28T09:00:00Z"),
            ];
            pushes[1].activity_type = sort.into();
            let found = first_push(&pushes, "tip", |after| after == "tip");
            assert!(found.is_err(), "{sort}");
        }
        let many: Vec<Push> = (0..MOST_PUSHES)
            .map(|_| push("tip", "2026-12-30T09:00:00Z"))
            .collect();
        assert!(first_push(&many, "tip", |_| true).is_err(), "cut short");
    }

    #[test]
    fn the_program_pushes_a_line_with_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let (here, address) = checkout(dir.path());
        std::fs::create_dir_all(here.join(RESULTS)).unwrap();
        let mut log = opened(&here, &address);
        let line = Line::new("q", "snap", "freeze", Scoring);
        log.publish(&line, &[]).unwrap();
        assert!(log.on_remote(&line).unwrap());
        log.publish(&line, &[]).unwrap();
        assert_eq!(log.lines().unwrap().len(), 1, "once");
        let done = Line::new("q", "snap", "freeze", Complete);
        let report = ("report.md".to_owned(), "the report\n".to_owned());
        log.publish(&done, &[report]).unwrap();
        let path = format!("{RESULTS}/report.md");
        assert_eq!(
            log.published(&path).unwrap().as_deref(),
            Some("the report\n")
        );
        assert!(here.join(&path).is_file(), "the checkout follows");
        assert!(git(&here, &["status", "--porcelain"]).is_empty());

        // Not from a checkout with a commit or a line of its own.
        let void = Line::new("q", "snap", "freeze", Void);
        std::fs::write(here.join(LOG), "").unwrap();
        assert!(log.publish(&void, &[]).is_err());
        git(&here, &["checkout", "--", "."]);
        git(
            &here,
            &["commit", "--quiet", "--allow-empty", "-m", "unpushed"],
        );
        assert!(log.publish(&void, &[]).is_err());
        assert_eq!(log.lines().unwrap().len(), 2);
    }
}
