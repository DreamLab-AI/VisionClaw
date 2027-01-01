//! Where the snapshot of the fusion test comes from (`PROTOCOL-FUSION.md` section 2): a
//! clone of the corpus repository, as it was when it was cloned.

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::screen::is_at;
use super::{io, Git, LedgerError};

/// The corpus repository at GitHub, without its host.
const REPOSITORY: &str = "DreamLab-AI/visionGraph";
/// The addresses that the corpus repository has, `.git` aside.
const ADDRESSES: [&str; 3] = [
    "https://github.com/DreamLab-AI/visionGraph",
    "git@github.com:DreamLab-AI/visionGraph",
    "ssh://git@github.com/DreamLab-AI/visionGraph",
];
/// Its branch.
const BRANCH: &str = "main";

fn refuse<T>(why: impl Into<String>) -> Result<T, LedgerError> {
    Err(LedgerError::Repository(why.into()))
}

/// Where a snapshot comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The commit of the corpus repository.
    pub commit: String,
    /// The date of that commit, as it says itself.
    pub date: String,
}

impl Source {
    /// The commit of a whole clone of the corpus repository, which stands at the head of
    /// its branch as cloned and holds nothing else.
    ///
    /// # Errors
    /// [`LedgerError`] if git fails, or with what is not as it must be.
    pub fn of(folder: &Path) -> Result<Self, LedgerError> {
        Self::of_any(folder, &ADDRESSES)
    }

    fn of_any(folder: &Path, addresses: &[&str]) -> Result<Self, LedgerError> {
        let git = Git::on_any_branch(folder, "origin", "", BRANCH)?;
        let folder = folder.canonicalize().map_err(io(folder))?;
        if git.root.canonicalize().map_err(io(&git.root))? != folder {
            return refuse("the snapshot must be a whole clone, given by its root");
        }
        if !is_at(&git, addresses)? {
            return refuse("origin is not the corpus repository");
        }
        let commit = git.run(&["rev-parse", "HEAD"])?;
        if commit != git.run(&["rev-parse", &format!("refs/remotes/origin/{BRANCH}")])? {
            return refuse("the clone is not at the head of the corpus's branch");
        }
        let status = [
            "status",
            "--porcelain",
            "--ignored",
            "--untracked-files=all",
        ];
        if !git.run(&status)?.is_empty() {
            return refuse("the clone holds files that are not in its commit");
        }
        let date = git.run(&["show", "--no-patch", "--format=%cI", "HEAD"])?;
        Ok(Self { commit, date })
    }
}

/// Whether `folder` lies in a git work tree that has the corpus repository, or a fork of
/// it by the same name, as a remote.
///
/// # Errors
/// If git cannot be asked, or does not trust the folder: then nothing is known.
pub fn is_corpus_clone(folder: &Path) -> Result<bool, LedgerError> {
    let git = |arguments: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .env("LC_ALL", "C")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .map_err(io(folder))
    };
    let inside = git(&["rev-parse", "--git-dir"])?;
    if !inside.status.success() {
        let said = String::from_utf8_lossy(&inside.stderr);
        if said.contains("not a git repository") {
            return Ok(false);
        }
        return refuse(format!(
            "git does not say what this folder is: {}",
            said.trim()
        ));
    }
    // The names of the remotes do not matter, and exit code 1 says that there are none.
    let remotes = git(&["config", "--get-regexp", r"^remote\..*\.(url|pushurl)$"])?;
    let remotes = String::from_utf8_lossy(&remotes.stdout).to_lowercase();
    let name = REPOSITORY
        .rsplit('/')
        .next()
        .unwrap_or(REPOSITORY)
        .to_lowercase();
    Ok(remotes.lines().any(|line| {
        let address = line.trim_end_matches('/').trim_end_matches(".git");
        address.rsplit(['/', ':']).next() == Some(name.as_str())
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(at: &Path, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(at)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(["-c", "commit.gpgsign=false"])
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn a_snapshot_is_a_clean_clone_at_that_commit() {
        let dir = tempfile::tempdir().unwrap();
        let (far, near) = (dir.path().join("far"), dir.path().join("near"));
        std::fs::create_dir_all(far.join("knowledge")).unwrap();
        git(&far, &["init", "--quiet", "--initial-branch=main"]);
        let mut commits = Vec::new();
        for text in ["one", "two"] {
            std::fs::write(far.join("knowledge/page.md"), text).unwrap();
            git(&far, &["add", "."]);
            git(&far, &["commit", "--quiet", "-m", "x"]);
            commits.push(git(&far, &["rev-parse", "HEAD"]));
        }
        let address = far.to_string_lossy().into_owned();
        git(
            dir.path(),
            &["clone", "--quiet", &address, &near.to_string_lossy()],
        );
        let of = |folder: &Path| Source::of_any(folder, &[&address]);
        let why = |folder: &Path| of(folder).unwrap_err().to_string();
        let found = of(&near).unwrap();
        assert_eq!(found.commit, commits[1]);
        assert!(found.date.starts_with("20"), "{found:?}");
        // Any other file, commit, place or origin is refused.
        std::fs::write(near.join("knowledge/more.md"), "x").unwrap();
        assert!(why(&near).contains("not in its commit"));
        std::fs::remove_file(near.join("knowledge/more.md")).unwrap();
        assert!(why(&near.join("knowledge")).contains("by its root"));
        assert!(Source::of(&near).is_err(), "another origin");
        git(&near, &["checkout", "--quiet", &commits[0]]);
        assert!(why(&near).contains("not at the head"));
    }

    #[test]
    fn a_clone_of_the_corpus_is_known_by_any_of_its_remotes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("vault/knowledge");
        std::fs::create_dir_all(&folder).unwrap();
        assert!(!is_corpus_clone(&folder).unwrap(), "no repository");
        git(dir.path(), &["init", "--quiet"]);
        assert!(!is_corpus_clone(&folder).unwrap(), "no remote");
        git(
            dir.path(),
            &["remote", "add", "origin", "https://example.org/other"],
        );
        assert!(!is_corpus_clone(&folder).unwrap());
        for address in [
            ADDRESSES[0],
            "https://github.com/dreamlab-ai/visiongraph.git",
            "git@github.com:somebody/visionGraph.git",
            "/somewhere/visionGraph/",
        ] {
            git(dir.path(), &["remote", "add", "copy", address]);
            assert!(is_corpus_clone(&folder).unwrap(), "{address}");
            git(dir.path(), &["remote", "remove", "copy"]);
        }
    }
}
