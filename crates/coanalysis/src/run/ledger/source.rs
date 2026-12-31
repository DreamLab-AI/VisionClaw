//! Which commit of the corpus a new snapshot is taken from (`PROTOCOL-FUSION.md`
//! section 2): the head of the corpus's branch at a second that was fixed before that
//! second came, as GitHub recorded the pushes. The times that commits carry, which
//! anybody can set, count for nothing.

use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::screen::{activity, is_at, Push, MOST_PUSHES};
use super::{io, Git, LedgerError};
use crate::hex;
use crate::run::time::{seconds, utc};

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
/// What GitHub knows of the pushes to it.
const ACTIVITY: &str = "https://api.github.com/repos/DreamLab-AI/visionGraph/activity";
/// The variable with a token that may read the corpus repository, if it needs one.
pub const TOKEN: &str = "COANALYSIS_GITHUB_TOKEN";

fn refuse<T>(why: impl Into<String>) -> Result<T, LedgerError> {
    Err(LedgerError::Repository(why.into()))
}

/// Where a snapshot comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The commit of the corpus repository.
    pub commit: String,
    /// The second, UTC, that chose it.
    pub due: String,
    /// When GitHub recorded the push that brought it, UTC.
    pub pushed: String,
    /// SHA-256 of GitHub's answer, which stays private: it names who pushed.
    pub answer: String,
}

/// Ask GitHub for the pushes to the corpus's branch.
///
/// # Errors
/// [`LedgerError::Repository`] if it does not answer.
pub fn ask() -> Result<String, LedgerError> {
    let token = std::env::var(TOKEN).ok();
    activity(ACTIVITY, BRANCH, token.as_deref()).map_err(|e| {
        LedgerError::Repository(format!(
            "GitHub does not tell of the pushes to the corpus: {e}. If the repository is not \
             public, {TOKEN} must hold a token that may read it"
        ))
    })
}

impl Source {
    /// The head of the corpus's branch at the second `due`, from GitHub's `answer`: what
    /// the last push that it recorded by then left there.
    ///
    /// # Errors
    /// If the answer cannot be read, does not reach back to `due`, or tells of no head.
    pub fn at(due: u64, answer: &str) -> Result<Self, LedgerError> {
        let Ok(pushes) = serde_json::from_str::<Vec<Push>>(answer) else {
            return refuse("GitHub's answer about the pushes to the corpus cannot be read");
        };
        let mut found: Option<(u64, &Push)> = None;
        let mut newest_first = u64::MAX;
        for push in &pushes {
            let Some(time) = seconds(&push.timestamp) else {
                return refuse("a push to the corpus has no time that can be read");
            };
            if time > newest_first {
                return refuse("GitHub's answer does not give the newest push first");
            }
            newest_first = time;
            if time <= due && found.is_none() {
                found = Some((time, push));
            }
        }
        let Some((time, push)) = found else {
            return refuse(if pushes.len() >= MOST_PUSHES {
                "GitHub's answer does not reach back to that second: too many pushes since"
            } else {
                "GitHub knows no push to the corpus by that second"
            });
        };
        let is_commit = |id: &str| id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit());
        if push.activity_type == "branch_deletion"
            || !is_commit(&push.after)
            || push.after.bytes().all(|b| b == b'0')
        {
            return refuse("the corpus had no such branch at that second");
        }
        Ok(Self {
            commit: push.after.clone(),
            due: utc(due),
            pushed: utc(time),
            answer: hex(&Sha256::digest(answer)),
        })
    }

    /// Check that the snapshot in `folder` is a whole clone of the corpus repository at
    /// this commit and holds nothing else.
    ///
    /// # Errors
    /// [`LedgerError`] if git fails, or with what is not as it must be.
    pub fn check(&self, folder: &Path) -> Result<(), LedgerError> {
        self.check_at(folder, &ADDRESSES)
    }

    fn check_at(&self, folder: &Path, addresses: &[&str]) -> Result<(), LedgerError> {
        let git = Git::on_any_branch(folder, "origin", "", BRANCH)?;
        let folder = folder.canonicalize().map_err(io(folder))?;
        if git.root.canonicalize().map_err(io(&git.root))? != folder {
            return refuse("the snapshot must be a whole clone, given by its root");
        }
        if !is_at(&git, addresses)? {
            return refuse("origin is not the corpus repository");
        }
        if git.run(&["rev-parse", "HEAD"])? != self.commit {
            return refuse(format!(
                "the clone is not at commit {}, the head of the corpus at {}",
                self.commit, self.due
            ));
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
        Ok(())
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

    fn answer(pushes: &[(&str, &str, &str)]) -> String {
        let one = |(after, timestamp, kind): &(&str, &str, &str)| {
            serde_json::json!({
                "after": after, "timestamp": timestamp, "activity_type": kind,
                "ref": "refs/heads/main", "actor": {"login": "somebody"},
            })
        };
        serde_json::Value::from(pushes.iter().map(one).collect::<Vec<_>>()).to_string()
    }

    #[test]
    fn the_head_at_a_second_is_what_the_last_push_by_then_left() {
        let (a, b, c) = ("a".repeat(40), "b".repeat(40), "c".repeat(40));
        let told = answer(&[
            (&c, "2026-12-31T12:00:00Z", "push"),
            (&b, "2026-12-31T10:00:00Z", "pr_merge"),
            (&a, "2026-12-30T10:00:00Z", "push"),
        ]);
        let at = |time: &str| Source::at(seconds(time).unwrap(), &told);
        assert_eq!(at("2026-12-31T11:59:59Z").unwrap().commit, b);
        let last = at("2026-12-31T12:00:00Z").unwrap();
        assert_eq!(
            (last.commit.as_str(), last.pushed.as_str()),
            (&*c, "2026-12-31T12:00:00Z")
        );
        assert_eq!(last.answer, hex(&Sha256::digest(&told)));
        let why = |time: &str, told: &str| {
            let of = Source::at(seconds(time).unwrap(), told);
            of.unwrap_err().to_string()
        };
        assert!(why("2026-12-30T09:59:59Z", &told).contains("no push"));
        // An answer that is full may have cut off the push that counts.
        let full: Vec<_> = (0..MOST_PUSHES)
            .map(|_| (&*a, "2026-12-31T10:00:00Z", "push"))
            .collect();
        assert!(why("2026-12-31T09:00:00Z", &answer(&full)).contains("reach back"));
        let zero = "0".repeat(40);
        let now = "2027-01-01T00:00:00Z";
        for (told, part) in [
            (
                answer(&[(&zero, "2026-12-31T10:00:00Z", "branch_deletion")]),
                "no such branch",
            ),
            (answer(&[(&a, "yesterday", "push")]), "no time"),
            (
                answer(&[
                    (&a, "2026-12-30T10:00:00Z", "push"),
                    (&b, "2026-12-31T10:00:00Z", "push"),
                ]),
                "newest push first",
            ),
            ("[]".to_owned(), "no push"),
            ("{}".to_owned(), "cannot be read"),
            (String::new(), "cannot be read"),
        ] {
            assert!(why(now, &told).contains(part), "{told}");
        }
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
        let of = |commit: &str| Source {
            commit: commit.to_owned(),
            due: utc(1_000_000_000),
            pushed: utc(1_000_000_000),
            answer: String::new(),
        };
        let why = |source: Source, folder: &Path| {
            let checked = source.check_at(folder, &[&address]);
            checked.unwrap_err().to_string()
        };
        of(&commits[1]).check_at(&near, &[&address]).unwrap();
        assert!(why(of(&commits[0]), &near).contains(&commits[0]));
        git(&near, &["checkout", "--quiet", &commits[0]]);
        of(&commits[0]).check_at(&near, &[&address]).unwrap();
        // Any other file, or another place, is refused.
        std::fs::write(near.join("knowledge/more.md"), "x").unwrap();
        assert!(why(of(&commits[0]), &near).contains("not in its commit"));
        std::fs::remove_file(near.join("knowledge/more.md")).unwrap();
        assert!(why(of(&commits[0]), &near.join("knowledge")).contains("by its root"));
        assert!(of(&commits[0]).check(&near).is_err(), "another origin");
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

    #[test]
    #[ignore = "asks GitHub, with the token of the variable if there is one"]
    fn github_tells_of_the_pushes_to_the_corpus() {
        let now = std::time::SystemTime::now();
        let now = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        Source::at(now, &ask().unwrap()).unwrap();
    }
}
