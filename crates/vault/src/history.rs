//! A page as it was, from the corpus's git history: `vault verify` makes a
//! signed change again from the page it was made to, which the proposal names
//! by its digest; and a later version of a page says it was changed again.

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

use vault_core::apply::{decision_stamps, page_digest, DecisionStamp};

/// What `git <args>` prints in `path`'s directory, when it succeeds.
fn git(path: &Path, args: &[&str]) -> Option<Vec<u8>> {
    Command::new("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(path.parent()?)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout)
}

/// Whether the git checkout that holds `path` is shallow: its history has
/// been cut off, so a page not found in it may still have existed.
#[must_use]
pub fn is_shallow(path: &Path) -> bool {
    git(path, &["rev-parse", "--is-shallow-repository"])
        .is_some_and(|out| out.trim_ascii() == b"true")
}

/// The text of the file at `path` whose [`page_digest`] is `digest`, from any
/// commit of any ref of the git checkout that holds it. `None` when no commit
/// holds it, `path` is not in a checkout, or git is unavailable.
#[must_use]
pub fn page_with_digest(path: &Path, digest: &str) -> Option<String> {
    find_version(path, |text| {
        (page_digest(Some(&text)) == digest).then_some(text)
    })
}

/// The decision stamps, in any commit of any ref, of a change made to exactly
/// the version of the file at `path` whose [`page_digest`] is `digest`.
#[must_use]
pub fn changes_made_to(path: &Path, digest: &str) -> Vec<DecisionStamp> {
    let mut out: Vec<DecisionStamp> = Vec::new();
    find_version(path, |text| {
        for stamp in decision_stamps(&text).unwrap_or_default() {
            if stamp.base.as_deref() == Some(digest)
                && stamp.well_formed().is_ok()
                && !out.iter().any(|s| s.decision == stamp.decision)
            {
                out.push(stamp);
            }
        }
        None::<()>
    });
    out
}

/// The first answer `look` gives for a version of the file at `path`, over
/// every commit of every ref.
fn find_version<T>(path: &Path, mut look: impl FnMut(String) -> Option<T>) -> Option<T> {
    let log = git(
        path,
        &[
            "log",
            "--all",
            "--full-history",
            "-m",
            "--no-renames",
            "--raw",
            "--no-abbrev",
            "--format=",
            "--",
            path.file_name()?.to_str()?,
        ],
    )?;
    // `:<old mode> <new mode> <old blob> <new blob> <status>\t<path>`
    let mut seen = HashSet::new();
    let log = String::from_utf8_lossy(&log);
    for blob in log
        .lines()
        .filter_map(|l| l.strip_prefix(':'))
        .flat_map(|l| l.split(' ').skip(2).take(2))
    {
        if blob.bytes().all(|b| b == b'0') || !seen.insert(blob) {
            continue;
        }
        let text =
            git(path, &["cat-file", "blob", blob]).and_then(|bytes| String::from_utf8(bytes).ok());
        if let Some(found) = text.and_then(&mut look) {
            return Some(found);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_found_by_its_digest_in_any_commit() {
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("An [Invented] Page.md");
        let git = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "{args:?}");
        };
        git(&["init", "-q"]);
        for text in ["one\r\n", "two", "three"] {
            std::fs::write(&page, text).unwrap();
            git(&["add", "-A"]);
            git(&["commit", "-q", "-m", "state"]);
        }
        std::fs::remove_file(&page).unwrap();
        for text in ["one\r\n", "two", "three"] {
            assert_eq!(
                page_with_digest(&page, &page_digest(Some(text))).as_deref(),
                Some(text)
            );
        }
        assert_eq!(page_with_digest(&page, &page_digest(Some("four"))), None);
        assert_eq!(
            page_with_digest(&dir.path().join("Other.md"), &page_digest(Some("two"))),
            None
        );
    }
}
