//! The log of the blind review (`PROTOCOL-BLIND-REVIEW.md` section 11). It is a log
//! of its own, on a branch of its own.
//!
//! A review takes weeks and people, so its lines are not pushed by the program as
//! those of the recovery test are. The program writes a line into the checkout, a
//! person commits and pushes it, and the next step goes on only when it reads that
//! line back from the remote. Nothing here changes the log of the recovery test.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{append, io, Git, LedgerError};
use crate::run::time;

/// The public files of the review, from the root of the repository.
pub const RESULTS: &str = "crates/coanalysis/results/coanalysis-blind-1";
/// Its log.
pub const LOG: &str = "crates/coanalysis/results/coanalysis-blind-1/RUNS.jsonl";
/// Its rules.
pub const RULES: &str = "crates/coanalysis/PROTOCOL-BLIND-REVIEW.md";
/// The one branch whose log and rules count.
pub const BRANCH: &str = "coanalysis/blind-review";

/// States of a review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// The list may be made. Public before it is.
    Listing,
    /// A check failed: nobody was shown an item.
    ChecksFailed,
    /// Packs may be written and given out. Public before they are.
    Reviewing,
    /// The report is made.
    Complete,
    /// The review was given up; the reason says why.
    Void,
}

/// One line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// The fixed string `coanalysis-blind-1`.
    pub question: String,
    /// The digest of the snapshot.
    pub snapshot: String,
    /// The digest of the freeze.
    pub freeze: String,
    /// The state.
    pub state: State,
    /// UTC.
    pub time: String,
    /// From `reviewing` on: SHA-256 of the private list and its key, so that neither
    /// can be exchanged once a verdict exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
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

/// The log of the review.
#[derive(Debug)]
pub struct Log(Place);

impl Log {
    /// A throwaway log under `root`.
    #[must_use]
    pub fn rehearsal(root: &Path) -> Self {
        Self(Place::Folder(root.to_path_buf()))
    }

    /// The log on `branch` of `remote`, whose address must end with `address`, in
    /// the checkout that holds `inside`.
    ///
    /// # Errors
    /// If the checkout, its branch or the address is another.
    pub fn git(
        inside: &Path,
        remote: &str,
        address: &str,
        branch: &str,
    ) -> Result<Self, LedgerError> {
        let git = Git::open(inside, remote, address, branch)?;
        let found = git.run(&["remote", "get-url", remote])?;
        if !found.trim_end_matches(".git").ends_with(address) {
            let why = format!("{remote} is not the public repository");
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

    /// The commit on the remote branch that last changed the rules. In a rehearsal
    /// there is none, and the word `rehearsal` stands for it.
    ///
    /// # Errors
    /// If git fails or the remote has no rules.
    pub fn rules_commit(&mut self) -> Result<String, LedgerError> {
        let Place::Git(git) = &mut self.0 else {
            return Ok("rehearsal".to_owned());
        };
        git.fetch()?;
        let commit = git.run(&["log", "-1", "--format=%H", &git.tip, "--", RULES])?;
        if commit.is_empty() {
            let why = format!("{RULES} is not on the remote branch");
            return Err(LedgerError::Repository(why));
        }
        Ok(commit)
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

fn parse(text: &str) -> Result<Vec<Line>, LedgerError> {
    let lines = text.lines().enumerate();
    lines
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(at, line)| serde_json::from_str(line).map_err(|e| LedgerError::Line(at + 1, e)))
        .collect()
}

/// Whether a list may be made on this snapshot under this freeze.
///
/// # Errors
/// [`LedgerError::Forbidden`] with the rule.
pub fn may_list(log: &[Line], snapshot: &str, freeze: &str) -> Result<(), LedgerError> {
    let of: Vec<&Line> = log.iter().filter(|l| l.snapshot == snapshot).collect();
    let any = |state| of.iter().any(|l| l.state == state);
    let failed = |freeze: &str| {
        of.iter()
            .any(|l| l.state == State::ChecksFailed && l.freeze == freeze)
    };
    let open = of
        .iter()
        .any(|l| l.state == State::Listing && l.freeze != freeze && !failed(&l.freeze));
    let failures = of.iter().filter(|l| l.state == State::ChecksFailed).count();
    let rule = if any(State::Complete) {
        "a review on this snapshot is complete"
    } else if any(State::Void) {
        "a review on this snapshot was given up; it is not repeated"
    } else if any(State::Reviewing) {
        "a review on this snapshot has begun"
    } else if failed(freeze) {
        "the checks failed under this freeze; a repair needs a new one"
    } else if failures > 2 {
        "two repairs have failed; the owner decides"
    } else if open {
        "a list was allowed under another freeze and no failed check is logged for it"
    } else {
        return Ok(());
    };
    Err(LedgerError::Forbidden(rule))
}

/// Whether a review that began may be finished: `reviewing` is its last state, for
/// this very list.
///
/// # Errors
/// [`LedgerError::Forbidden`] with the rule.
pub fn may_finish(
    log: &[Line],
    snapshot: &str,
    freeze: &str,
    list: &str,
) -> Result<(), LedgerError> {
    let last = log.iter().rfind(|l| l.snapshot == snapshot);
    let rule = match last {
        Some(l) if l.state == State::Reviewing && l.freeze == freeze => {
            if l.list.as_deref() == Some(list) {
                return Ok(());
            }
            "the list or its key is not the one that was given out"
        }
        Some(l) if l.state == State::Complete => "a review on this snapshot is complete",
        Some(l) if l.state == State::Void => "the review was given up",
        _ => "its last line for this snapshot is not `reviewing` under this freeze",
    };
    Err(LedgerError::Forbidden(rule))
}

#[cfg(test)]
mod tests {
    use super::State::{ChecksFailed, Complete, Listing, Reviewing, Void};
    use super::*;

    fn log(lines: &[(State, &str)]) -> Vec<Line> {
        let line = |&(state, freeze): &(State, &str)| Line {
            list: (state == Reviewing).then(|| "list".to_owned()),
            ..Line::new("q", "snap", freeze, state)
        };
        lines.iter().map(line).collect()
    }

    #[test]
    fn one_review_per_snapshot() {
        let ok = |lines: &[(State, &str)]| may_list(&log(lines), "snap", "now").is_ok();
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
        for state in [Reviewing, Complete, Void] {
            assert!(!ok(&[(Listing, "now"), (state, "now")]), "{state:?}");
            assert!(!ok(&[(state, "old")]), "{state:?}");
        }
        assert!(may_list(&log(&[(Complete, "now")]), "other", "now").is_ok());
    }

    #[test]
    fn only_the_list_that_was_given_out_is_scored() {
        let may = |lines: &[(State, &str)], list| may_finish(&log(lines), "snap", "now", list);
        let begun = [(Listing, "now"), (Reviewing, "now")];
        assert!(may(&begun, "list").is_ok());
        assert!(may(&begun, "another").is_err());
        assert!(may(&begun[..1], "list").is_err());
        assert!(may(&[(Reviewing, "old")], "list").is_err());
        assert!(may(&[(Reviewing, "now"), (Complete, "now")], "list").is_err());
        assert!(may(&[(Reviewing, "now"), (Void, "now")], "list").is_err());
    }
}
