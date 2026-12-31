//! Which commit of the corpus a new snapshot is taken from (`PROTOCOL-FUSION.md`
//! section 2): the last one on the first-parent line of the corpus's branch whose
//! committer time is not after a second that was fixed before that second came.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::screen::is_at;
use super::{io, Git, LedgerError};
use crate::run::time::utc;

/// The addresses that the corpus repository has, `.git` aside.
const ADDRESSES: [&str; 3] = [
    "https://github.com/DreamLab-AI/visionGraph",
    "git@github.com:DreamLab-AI/visionGraph",
    "ssh://git@github.com/DreamLab-AI/visionGraph",
];
/// Its branch.
const BRANCH: &str = "main";
/// Where a snapshot comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The commit of the corpus repository.
    pub commit: String,
    /// The second, UTC, that chose it.
    pub due: String,
}

impl Source {
    /// The source of the snapshot in `folder`, a clone of the corpus repository, if it is
    /// at the commit that the second `due` chooses and holds nothing else.
    ///
    /// # Errors
    /// [`LedgerError`] if git fails, or with what is not as it must be.
    pub fn of(folder: &Path, due: u64) -> Result<Self, LedgerError> {
        Self::at(folder, due, &ADDRESSES)
    }

    fn at(folder: &Path, due: u64, addresses: &[&str]) -> Result<Self, LedgerError> {
        let refuse = |why: String| Err(LedgerError::Repository(why));
        let mut git = Git::on_any_branch(folder, "origin", "", BRANCH)?;
        let folder = folder.canonicalize().map_err(io(folder))?;
        if git.root.canonicalize().map_err(io(&git.root))? != folder {
            return refuse("the snapshot must be a whole clone, given by its root".into());
        }
        if !is_at(&git, addresses)? {
            return refuse("origin is not the corpus repository".into());
        }
        if git.run(&["rev-parse", "--is-shallow-repository"])? != "false" {
            return refuse("the clone does not hold the whole history".into());
        }
        git.fetch()?;
        let until = format!("--min-age={due}");
        let commit = git.run(&["rev-list", "--first-parent", "-1", &until, &git.tip])?;
        if commit.is_empty() {
            return refuse("the corpus has no commit that old".into());
        }
        if git.run(&["rev-parse", "HEAD"])? != commit {
            return refuse(format!(
                "the clone is not at commit {commit}, the last of its branch at {}",
                utc(due)
            ));
        }
        let status = [
            "status",
            "--porcelain",
            "--ignored",
            "--untracked-files=all",
        ];
        if !git.run(&status)?.is_empty() {
            return refuse("the clone holds files that are not in its commit".into());
        }
        Ok(Self {
            commit,
            due: utc(due),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// Git takes no date near 1970.
    const START: u64 = 1_000_000_000;

    fn git(at: &Path, date: u64, arguments: &[&str]) -> String {
        let date = format!("{date} +0000");
        let output = Command::new("git")
            .arg("-C")
            .arg(at)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(["-c", "commit.gpgsign=false"])
            .args(arguments)
            .env("GIT_COMMITTER_DATE", &date)
            .env("GIT_AUTHOR_DATE", &date)
            .output()
            .unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn the_second_chooses_the_commit() {
        let dir = tempfile::tempdir().unwrap();
        let (far, near) = (dir.path().join("far"), dir.path().join("near"));
        std::fs::create_dir_all(far.join("knowledge")).unwrap();
        git(&far, START, &["init", "--quiet", "--initial-branch=main"]);
        let mut commits = Vec::new();
        for date in [1_000_000_000, 1_000_000_100, 1_000_000_200] {
            std::fs::write(far.join("knowledge/page.md"), date.to_string()).unwrap();
            git(&far, date, &["add", "."]);
            git(&far, date, &["commit", "--quiet", "-m", "x"]);
            commits.push(git(&far, date, &["rev-parse", "HEAD"]));
        }
        let address = far.to_string_lossy().into_owned();
        git(
            dir.path(),
            START,
            &["clone", "--quiet", &address, &near.to_string_lossy()],
        );
        let at = |due| Source::at(&near, due, &[&address]);
        let why = |due| at(due).unwrap_err().to_string();
        // The clone is at the newest commit.
        assert_eq!(at(1_000_000_200).unwrap().commit, commits[2]);
        assert!(why(1_000_000_199).contains(&commits[1]));
        git(&near, START, &["checkout", "--quiet", &commits[1]]);
        for due in [1_000_000_100, 1_000_000_199] {
            let found = at(due).unwrap();
            assert_eq!(
                (found.commit.as_str(), found.due),
                (commits[1].as_str(), utc(due))
            );
        }
        assert!(why(999_999_999).contains("that old"));
        // Any other file, or another place, is refused.
        std::fs::write(near.join("knowledge/more.md"), "x").unwrap();
        assert!(why(1_000_000_100).contains("not in its commit"));
        std::fs::remove_file(near.join("knowledge/more.md")).unwrap();
        assert!(
            Source::at(&near.join("knowledge"), 1_000_000_100, &[&address])
                .unwrap_err()
                .to_string()
                .contains("by its root")
        );
        assert!(Source::of(&near, 1_000_000_100).is_err(), "another origin");
    }
}
