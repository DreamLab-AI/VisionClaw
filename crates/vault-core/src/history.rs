//! A page as it was, from the corpus's git history: `vault verify` makes a
//! signed change again from the page it was made to, which the proposal names
//! by its digest; and a later version of a page says it was changed again.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::apply::{decision_stamps, page_digest, DecisionStamp};
use crate::page::Page;
use crate::verify::PageHistory;

/// `git`, to be run in `path`'s directory, taking names and objects as they are.
fn command(path: &Path) -> Option<Command> {
    let mut git = Command::new("git");
    git.args(["--literal-pathspecs", "--no-replace-objects"])
        .arg("-C")
        .arg(path.parent()?);
    Some(git)
}

/// What `git <args>` prints in `path`'s directory, when it succeeds.
fn git(path: &Path, args: &[&str]) -> Option<Vec<u8>> {
    command(path)?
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

/// Every decision stamp the file at `path` has carried, over every commit of
/// every ref, each once. Whether one is genuine is for the caller to ask of
/// the signed events: a version edited after its review still says that there
/// was one.
#[must_use]
pub fn reviews_of(path: &Path) -> Vec<DecisionStamp> {
    let mut out: Vec<DecisionStamp> = Vec::new();
    find_version(path, |text| {
        add_new(&mut out, &stamps_of(&text));
        None::<()>
    });
    out
}

/// Every decision stamp each page under `dir` has carried, by the page's path
/// relative to `dir`: [`reviews_of`] for a whole vault, reading each version
/// once and in one process. Empty outside a git checkout.
#[must_use]
pub fn reviews_under(dir: &Path) -> HashMap<PathBuf, Vec<DecisionStamp>> {
    // `git` runs beside the path it is given.
    let beside = dir.join("page");
    let log = git(
        &beside,
        &[
            "log",
            "--all",
            "--full-history",
            "-m",
            "--no-renames",
            "--raw",
            "--no-abbrev",
            "--relative",
            "-z",
            "--format=",
            "--",
            ".",
        ],
    )
    .unwrap_or_default();
    // `:<old mode> <new mode> <old blob> <new blob> <status>\0<path>\0`
    let mut paths: HashMap<&str, HashSet<&str>> = HashMap::new();
    let log = String::from_utf8_lossy(&log);
    let mut fields = log.split('\0');
    while let Some(field) = fields.next() {
        let Some(change) = field.trim_start().strip_prefix(':') else {
            continue;
        };
        let Some(path) = fields.next().filter(|p| p.ends_with(".md")) else {
            continue;
        };
        for blob in change.split(' ').skip(2).take(2) {
            if !blob.bytes().all(|b| b == b'0') {
                paths.entry(blob).or_default().insert(path);
            }
        }
    }
    let mut out: HashMap<PathBuf, Vec<DecisionStamp>> = HashMap::new();
    each_blob(&beside, paths.keys().copied(), |blob, bytes| {
        let Some(text) = std::str::from_utf8(bytes)
            .ok()
            .filter(|t| header_names_a_decision(t))
        else {
            return;
        };
        let stamps = stamps_of(text);
        for path in paths.get(blob).into_iter().flatten() {
            let known = out.entry(PathBuf::from(path)).or_default();
            add_new(known, &stamps);
        }
    });
    out
}

/// Whether the word `decision` is in the header of `text`: a cheap look before
/// the page is parsed.
fn header_names_a_decision(text: &str) -> bool {
    let end = text
        .get(3..)
        .and_then(|t| t.find("\n---"))
        .map_or(text.len(), |at| at + 3);
    text[..end].contains("decision")
}

/// Call `each` with the content of every one of `blobs` that git holds.
fn each_blob<'a>(
    path: &Path,
    blobs: impl Iterator<Item = &'a str>,
    mut each: impl FnMut(&str, &[u8]),
) -> Option<()> {
    let ids: String = blobs.flat_map(|b| [b, "\n"]).collect();
    if ids.is_empty() {
        return None;
    }
    let mut child = command(path)?
        .args(["cat-file", "--batch", "--buffer"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut to = child.stdin.take()?;
    let mut from = BufReader::new(child.stdout.take()?);
    std::thread::scope(|scope| {
        scope.spawn(move || to.write_all(ids.as_bytes()));
        // `<blob> blob <size>\n<content>\n`, or `<blob> missing\n`
        let mut head = String::new();
        while from.read_line(&mut head).ok()? > 0 {
            let mut words = head.split_whitespace();
            let blob = words.next()?;
            if let Some(size) = words.nth(1).and_then(|n| n.parse::<usize>().ok()) {
                let mut content = vec![0; size + 1];
                from.read_exact(&mut content).ok()?;
                each(blob, &content[..size]);
            }
            head.clear();
        }
        Some(())
    })?;
    child
        .wait()
        .ok()
        .filter(std::process::ExitStatus::success)
        .map(|_| ())
}

/// The decision stamps of `text`, wherever in its list each stands.
fn stamps_of(text: &str) -> Vec<DecisionStamp> {
    let mut stamps = decision_stamps(text).unwrap_or_default();
    for stamp in &mut stamps {
        stamp.index = 0;
    }
    stamps
}

fn add_new(known: &mut Vec<DecisionStamp>, stamps: &[DecisionStamp]) {
    for stamp in stamps {
        if !known.contains(stamp) {
            known.push(stamp.clone());
        }
    }
}

/// A vault's git history, as [`crate::verify`] asks it.
#[derive(Debug)]
pub struct GitHistory {
    dir: PathBuf,
    every_page: bool,
    /// For a check of every page, read when the first is asked about.
    all: Option<HashMap<PathBuf, Vec<DecisionStamp>>>,
}

impl GitHistory {
    /// The history of the vault whose pages are under `dir`. For a check of
    /// `every_page` it is read once for all of them ([`reviews_under`]); else
    /// for each page asked about.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>, every_page: bool) -> Self {
        Self {
            dir: dir.into(),
            every_page,
            all: None,
        }
    }
}

impl PageHistory for GitHistory {
    fn prior(&mut self, page: &Page, base: &str) -> Option<String> {
        page_with_digest(&page.path, base)
    }

    fn shallow(&mut self, page: &Page) -> bool {
        is_shallow(&page.path)
    }

    fn reviews(&mut self, page: &Page) -> Vec<DecisionStamp> {
        match page.path.strip_prefix(&self.dir) {
            Ok(rel) if self.every_page => self
                .all
                .get_or_insert_with(|| reviews_under(&self.dir))
                .get(rel)
                .cloned()
                .unwrap_or_default(),
            _ => reviews_of(&page.path),
        }
    }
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
        assert!(reviews_under(dir.path()).is_empty() && reviews_of(&page).is_empty());
        // Two stamps, on one branch each; then the page without either.
        let stamped = |n: &str| {
            format!("---\nverified:\n- by: process:x/1.0\n  at: now\n  decision: {n}\n---\n")
        };
        for n in ["one", "two"] {
            git(&["checkout", "-q", "-b", n]);
            std::fs::write(&page, stamped(n)).unwrap();
            git(&["commit", "-q", "-a", "-m", "state"]);
        }
        std::fs::write(&page, "taken away").unwrap();
        git(&["commit", "-q", "-a", "-m", "state"]);
        let decisions = |stamps: &[DecisionStamp]| {
            let mut all: Vec<String> = stamps.iter().map(|s| s.decision.clone()).collect();
            all.sort_unstable();
            all
        };
        let all = reviews_under(dir.path());
        assert_eq!(all.len(), 1);
        assert_eq!(
            decisions(&all[Path::new("An [Invented] Page.md")]),
            ["one", "two"]
        );
        assert_eq!(decisions(&reviews_of(&page)), ["one", "two"]);
        assert_eq!(page_with_digest(&page, &page_digest(Some("four"))), None);
        assert_eq!(
            page_with_digest(&dir.path().join("Other.md"), &page_digest(Some("two"))),
            None
        );
    }
}
