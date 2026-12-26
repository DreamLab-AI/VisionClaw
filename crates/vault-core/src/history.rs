//! A page as it was, from the corpus's git history: `vault verify` makes a
//! signed change again from the page it was made to, which the proposal names
//! by its digest; and a later version of a page says it was changed again.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::apply::{check_own_stamp, decision_stamps, page_digest, DecisionStamp};
use crate::page::Page;
use crate::verify::PageHistory;

/// The largest version of a page that is read, in bytes. Above it the history
/// is not read, and nothing is said of the page: a page of the vault is a few
/// kilobytes, and anybody who can commit could otherwise fill the memory.
pub const MAX_VERSION_BYTES: usize = 8 * 1024 * 1024;

/// What git takes from its environment instead of from the directory it is run
/// in. A git hook sets several of them, for another repository or index.
const GIT_LOCAL_ENV: [&str; 10] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_GRAFT_FILE",
    "GIT_SHALLOW_FILE",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

/// `git`, to be run in `path`'s directory, taking names and objects as they are.
fn command(path: &Path) -> Command {
    let mut git = Command::new("git");
    git.args(["--literal-pathspecs", "--no-replace-objects"])
        .arg("-C")
        .arg(path.parent().unwrap_or(Path::new(".")));
    for name in GIT_LOCAL_ENV {
        git.env_remove(name);
    }
    git
}

/// What `git <args>` prints in `path`'s directory, or why it could not say.
fn git(path: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = command(path)
        .args(args)
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "git could not read it: {}",
        said.lines().next().unwrap_or("it gave no reason")
    ))
}

/// Whether the git checkout that holds `path` is shallow: its history has
/// been cut off, so a page not found in it may still have existed.
#[must_use]
pub fn is_shallow(path: &Path) -> bool {
    git(path, &["rev-parse", "--is-shallow-repository"])
        .is_ok_and(|out| out.trim_ascii() == b"true")
}

/// Whether the history behind `path` can be read to its beginning. One that was
/// cut off looks like one that never held anything.
fn whole_history(path: &Path) -> Result<(), String> {
    if git(path, &["rev-parse", "--is-shallow-repository"])?.trim_ascii() == b"true" {
        return Err(
            "the checkout is a shallow clone, so its history is cut off (`git fetch --unshallow`)"
                .into(),
        );
    }
    let grafts = git(path, &["rev-parse", "--git-path", "info/grafts"])?;
    let grafts = String::from_utf8_lossy(&grafts);
    let beside = path.parent().unwrap_or(Path::new("."));
    if std::fs::metadata(beside.join(grafts.trim_end())).is_ok_and(|m| m.len() > 0) {
        return Err("a graft file (`.git/info/grafts`) changes its history".into());
    }
    Ok(())
}

/// The text of the file at `path` whose [`page_digest`] is `digest`, from any
/// commit of any ref of the git checkout that holds it. `None` when no commit
/// holds it, `path` is not in a checkout, or git is unavailable.
#[must_use]
pub fn page_with_digest(path: &Path, digest: &str) -> Option<String> {
    find_version(path, |text| {
        (page_digest(Some(text)) == digest).then(|| text.to_owned())
    })
    .ok()
    .flatten()
}

/// Every decision stamp the file at `path` has carried, over every commit of
/// every ref, each once. Whether one is genuine is for the caller to ask of
/// the signed events: a version edited after its review still says that there
/// was one.
///
/// # Errors
/// Why the history could not be read, or not to its beginning. A caller must
/// not take that for a page nobody has reviewed.
pub fn reviews_of(path: &Path) -> Result<Vec<DecisionStamp>, String> {
    let mut out: Vec<DecisionStamp> = Vec::new();
    find_version(path, |text| {
        add_new(&mut out, &stamps_of(text));
        None::<()>
    })?;
    Ok(out)
}

/// Every version of the file at `path` that carries a decision stamp its text
/// matches, over every commit of every ref.
///
/// # Errors
/// As [`reviews_of`].
pub fn stamped_versions(path: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    find_version(path, |text| {
        let stamped = decision_stamps(text).is_ok_and(|s| !s.is_empty());
        if stamped && check_own_stamp(text).is_ok() {
            out.push(text.to_owned());
        }
        None::<()>
    })?;
    Ok(out)
}

/// Every decision stamp each page under `dir` has carried, by the page's path
/// relative to `dir`: [`reviews_of`] for a whole vault, reading each version
/// once and in one process.
///
/// # Errors
/// As [`reviews_of`].
pub fn reviews_under(dir: &Path) -> Result<HashMap<PathBuf, Vec<DecisionStamp>>, String> {
    // `git` runs beside the path it is given.
    let beside = dir.join("page");
    whole_history(&beside)?;
    let changes = every_change(&beside, ".")?;
    let mut paths: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (blob, path) in changes.iter().filter(|(_, path)| path.ends_with(".md")) {
        paths.entry(blob).or_default().insert(path);
    }
    let mut out: HashMap<PathBuf, Vec<DecisionStamp>> = HashMap::new();
    each_blob(&beside, paths.keys().copied(), |blob, bytes| {
        let Some(text) = std::str::from_utf8(bytes)
            .ok()
            .filter(|t| may_name_a_decision(t))
        else {
            return None::<()>;
        };
        let stamps = stamps_of(text);
        for path in paths.get(blob).into_iter().flatten() {
            let known = out.entry(PathBuf::from(path)).or_default();
            add_new(known, &stamps);
        }
        None
    })?;
    Ok(out)
}

/// Every content that anything under `spec` had before or after any commit of
/// any ref, with its path relative to `beside`'s directory. A merge is compared
/// with each of its parents, and a renamed page is one that went and one that
/// came.
///
/// From `git rev-list` and `git diff-tree`, whose output is made for programs.
/// `git log` obeys the reader's settings: `log.follow` leaves versions out, and
/// `log.showSignature` prints lines between them.
///
/// # Errors
/// When git fails, or says anything that is not understood: a line passed over
/// could be a review.
fn every_change(beside: &Path, spec: &str) -> Result<Vec<(String, String)>, String> {
    let failed = |e: std::io::Error| format!("git could not be read: {e}");
    let mut commits = command(beside)
        .args(["rev-list", "--all"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let listed = commits
        .stdout
        .take()
        .ok_or("git could not be read: it has no output")?;
    let changes = command(beside)
        .args(["diff-tree", "--stdin", "--root", "-r", "-m", "--raw", "-z"])
        .args(["--no-commit-id", "--no-renames", "--no-abbrev"])
        .args(["--relative", "--", spec])
        .stdin(Stdio::from(listed))
        .output();
    let commits = commits.wait().map_err(failed)?;
    let changes = changes.map_err(failed)?;
    if !commits.success() {
        // Asked again for its reason: read beside the other's output, a long
        // one would stop both.
        git(beside, &["rev-list", "--all"])?;
        // It lists them now, so it was cut off because the other stopped.
        if changes.status.success() {
            return Err("git could not list its commits".into());
        }
    }
    if !changes.status.success() {
        let said = String::from_utf8_lossy(&changes.stderr);
        return Err(format!(
            "git could not read it: {}",
            said.lines().next().unwrap_or("it gave no reason")
        ));
    }
    changes_in(&String::from_utf8_lossy(&changes.stdout))
}

/// `:<old mode> <new mode> <old blob> <new blob> <status>\0<path>\0`, over and
/// over and nothing else.
fn changes_in(raw: &str) -> Result<Vec<(String, String)>, String> {
    let odd = |what: &str| {
        let shown: String = what.chars().take(80).collect();
        format!("git said something of its history that is not understood: {shown:?}")
    };
    let is_blob = |b: &str| b.len() >= 40 && b.bytes().all(|c| c.is_ascii_hexdigit());
    let mut out = Vec::new();
    let mut fields = raw.split_terminator('\0');
    while let Some(field) = fields.next() {
        let parts: Vec<&str> = field
            .strip_prefix(':')
            .map(|change| change.split(' ').collect())
            .unwrap_or_default();
        let [_, _, old, new, "A" | "D" | "M" | "T"] = parts[..] else {
            return Err(odd(field));
        };
        let path = fields.next().ok_or_else(|| odd(field))?;
        if !is_blob(old) || !is_blob(new) {
            return Err(odd(field));
        }
        for blob in [old, new] {
            if blob.bytes().any(|b| b != b'0') {
                out.push((blob.to_owned(), path.to_owned()));
            }
        }
    }
    Ok(out)
}

/// Whether `text` may hold the key `decision`: a cheap look before the page is
/// parsed. A key can be written with escapes (`"\x64ecision"`).
fn may_name_a_decision(text: &str) -> bool {
    ["decision", "\\x", "\\u", "\\U"]
        .iter()
        .any(|part| text.contains(part))
}

/// The first answer `look` gives for the content of one of `blobs`, in one
/// process.
///
/// # Errors
/// When git does not hold one of them, or it is over [`MAX_VERSION_BYTES`].
fn each_blob<'a, T>(
    path: &Path,
    blobs: impl Iterator<Item = &'a str>,
    mut look: impl FnMut(&str, &[u8]) -> Option<T>,
) -> Result<Option<T>, String> {
    let ids: String = blobs.flat_map(|b| [b, "\n"]).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let failed = |e: std::io::Error| format!("git could not be read: {e}");
    let mut child = command(path)
        .args(["cat-file", "--batch", "--buffer"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let (Some(mut to), Some(from)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("git could not be read: it has no input or output".into());
    };
    let wanted = ids.lines().count();
    let answer = std::thread::scope(|scope| {
        scope.spawn(move || to.write_all(ids.as_bytes()));
        // Dropped with this closure, so that git stops when nobody reads on.
        let mut from = BufReader::new(from);
        // `<blob> blob <size>\n<content>\n`, or `<blob> missing\n`
        let mut head = String::new();
        for _ in 0..wanted {
            head.clear();
            from.read_line(&mut head).map_err(failed)?;
            let mut words = head.split_whitespace();
            let blob = words.next().unwrap_or("a version");
            let Some(size) = words.nth(1).and_then(|n| n.parse::<usize>().ok()) else {
                return Err(format!("git does not hold {blob} of its history"));
            };
            if size > MAX_VERSION_BYTES {
                return Err(format!(
                    "{blob} of its history is {size} bytes, over the {MAX_VERSION_BYTES} that are read"
                ));
            }
            let mut content = vec![0; size + 1];
            from.read_exact(&mut content).map_err(failed)?;
            if let Some(found) = look(blob, &content[..size]) {
                return Ok(Some(found));
            }
        }
        Ok(None)
    });
    // Every version asked for was read, or the reason why not is the answer.
    child.wait().map_err(failed)?;
    answer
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
    all: Option<Result<HashMap<PathBuf, Vec<DecisionStamp>>, String>>,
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

    /// Why the history of the whole vault could not be read, once asked.
    #[must_use]
    pub fn unread(&self) -> Option<&str> {
        self.all.as_ref()?.as_ref().err().map(String::as_str)
    }
}

impl PageHistory for GitHistory {
    fn prior(&mut self, page: &Page, base: &str) -> Option<String> {
        page_with_digest(&page.path, base)
    }

    fn shallow(&mut self, page: &Page) -> bool {
        is_shallow(&page.path)
    }

    fn reviews(&mut self, page: &Page) -> Result<Vec<DecisionStamp>, String> {
        match page.path.strip_prefix(&self.dir) {
            Ok(rel) if self.every_page => self
                .all
                .get_or_insert_with(|| reviews_under(&self.dir))
                .as_ref()
                .map(|all| all.get(rel).cloned().unwrap_or_default())
                .map_err(Clone::clone),
            _ => reviews_of(&page.path),
        }
    }
}

/// The first answer `look` gives for a version of the file at `path`, over
/// every commit of every ref.
fn find_version<T>(
    path: &Path,
    mut look: impl FnMut(&str) -> Option<T>,
) -> Result<Option<T>, String> {
    whole_history(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("its file name is not text")?;
    let changes = every_change(path, name)?;
    let mut seen = HashSet::new();
    let blobs = changes
        .iter()
        .map(|(blob, _)| blob.as_str())
        .filter(|blob| seen.insert(*blob));
    // A version that is not text was never a page.
    each_blob(path, blobs, |_, bytes| {
        std::str::from_utf8(bytes).ok().and_then(&mut look)
    })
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
        assert!(
            reviews_under(dir.path()).unwrap().is_empty() && reviews_of(&page).unwrap().is_empty()
        );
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
        let all = reviews_under(dir.path()).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(
            decisions(&all[Path::new("An [Invented] Page.md")]),
            ["one", "two"]
        );
        assert_eq!(decisions(&reviews_of(&page).unwrap()), ["one", "two"]);
        // A setting that lists a signed commit with its signature changes nothing.
        let gpg = dir.path().join(".git/gpg");
        let stand_in = "#!/bin/sh\ncat >/dev/null\necho '[GNUPG:] SIG_CREATED D 1 8 00 1 X' >&2\n\
                        echo '-----BEGIN PGP SIGNATURE-----'\necho '-----END PGP SIGNATURE-----'\n";
        std::fs::write(&gpg, stand_in).unwrap();
        std::fs::set_permissions(&gpg, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        git(&["config", "gpg.program", gpg.to_str().unwrap()]);
        std::fs::write(&page, stamped("three")).unwrap();
        git(&["commit", "-q", "-a", "-S", "-m", "signed"]);
        git(&["config", "log.showSignature", "true"]);
        git(&["config", "log.follow", "true"]);
        let expected = ["one", "three", "two"];
        assert_eq!(decisions(&reviews_of(&page).unwrap()), expected);
        let all = reviews_under(dir.path()).unwrap();
        assert_eq!(
            decisions(&all[Path::new("An [Invented] Page.md")]),
            expected
        );
        assert_eq!(page_with_digest(&page, &page_digest(Some("four"))), None);
        assert_eq!(
            page_with_digest(&dir.path().join("Other.md"), &page_digest(Some("two"))),
            None
        );
    }

    #[test]
    fn what_git_says_is_read_whole_or_not_at_all() {
        let (none, one, two) = ("0".repeat(40), "a".repeat(40), "b".repeat(40));
        let change = |status: &str| format!(":100644 100644 {one} {two} {status}\0P.md\0");
        assert_eq!(changes_in("").unwrap(), []);
        assert_eq!(changes_in(&change("M")).unwrap().len(), 2);
        let came = format!(":000000 100644 {none} {one} A\0P.md\0");
        assert_eq!(changes_in(&came).unwrap(), [(one.clone(), "P.md".into())]);
        for odd in [
            format!("gpg: Good signature\n{}", change("M")),
            format!("{}a line of its own\0", change("M")),
            change("R100"),
            change("U"),
            format!(":100644 100644 {one} {two} M"),
            format!(":100644 100644 {one} short M\0P.md\0"),
        ] {
            let why = changes_in(&odd).unwrap_err();
            assert!(why.contains("not understood"), "{odd:?}: {why}");
        }
    }

    /// A history that cannot be read, or not to its beginning, is not one that
    /// holds no review.
    #[test]
    fn a_history_that_cannot_be_read_is_said_so() {
        let dir = tempfile::tempdir().unwrap();
        let run = |at: &Path, args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(at)
                .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let why = |page: &Path| {
            let one = reviews_of(page).unwrap_err();
            assert_eq!(reviews_under(page.parent().unwrap()).unwrap_err(), one);
            assert!(stamped_versions(page).is_err());
            one
        };
        // No checkout at all.
        let outside = tempfile::tempdir().unwrap();
        assert!(why(&outside.path().join("P.md")).contains("git could not read it"));

        let full = dir.path().join("full");
        std::fs::create_dir(&full).unwrap();
        run(&full, &["init", "-q"]);
        for text in ["one", "two"] {
            std::fs::write(full.join("P.md"), text).unwrap();
            run(&full, &["add", "-A"]);
            run(&full, &["commit", "-q", "-m", "state"]);
        }
        let page = full.join("P.md");
        assert_eq!(reviews_of(&page), Ok(Vec::new()));

        // Cut off.
        let from = format!("file://{}", full.display());
        run(dir.path(), &["clone", "-q", "--depth", "1", &from, "cut"]);
        assert!(why(&dir.path().join("cut/P.md")).contains("shallow clone"));

        // Grafted.
        let head = run(&full, &["rev-parse", "HEAD"]);
        let grafts = full.join(".git/info/grafts");
        std::fs::create_dir_all(grafts.parent().unwrap()).unwrap();
        std::fs::write(&grafts, format!("{head}\n")).unwrap();
        assert!(why(&page).contains("graft"));
        std::fs::remove_file(&grafts).unwrap();

        // A version lost.
        let blob = run(&full, &["rev-parse", "HEAD~1:P.md"]);
        let lost = full.join(".git/objects").join(&blob[..2]).join(&blob[2..]);
        let kept = std::fs::read(&lost).unwrap();
        std::fs::remove_file(&lost).unwrap();
        assert!(why(&page).contains(&blob));
        std::fs::write(&lost, kept).unwrap();
        assert_eq!(reviews_of(&page), Ok(Vec::new()));

        // A commit lost: git says which.
        let commit = run(&full, &["rev-parse", "HEAD~1"]);
        let lost = full
            .join(".git/objects")
            .join(&commit[..2])
            .join(&commit[2..]);
        let kept = std::fs::read(&lost).unwrap();
        std::fs::remove_file(&lost).unwrap();
        assert!(why(&page).contains(&commit), "{}", why(&page));
        std::fs::write(&lost, kept).unwrap();

        // A version too large to read.
        std::fs::write(&page, vec![b'x'; MAX_VERSION_BYTES + 1]).unwrap();
        run(&full, &["commit", "-q", "-a", "-m", "large"]);
        assert!(why(&page).contains("over the"));
    }

    /// Git stops at a lost tree while thousands of commits are still being
    /// listed to it: the reason is the tree, not the listing it cut off.
    #[test]
    fn a_long_history_says_what_is_lost() {
        let dir = tempfile::tempdir().unwrap();
        let mut commits = String::new();
        for n in 0..3000 {
            commits.push_str(&format!(
                "commit refs/heads/long\ncommitter t <t@example.invalid> {n} +0000\ndata 0\n\
                 M 100644 inline P.md\ndata <<END\n{n}\nEND\n\n"
            ));
        }
        let input = dir.path().join("input");
        std::fs::write(&input, commits).unwrap();
        let run = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(["-c", "fastimport.unpackLimit=1000000"])
                .args(args)
                .stdin(std::fs::File::open(&input).unwrap())
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        run(&["init", "-q"]);
        run(&["fast-import", "--quiet"]);
        let page = dir.path().join("P.md");
        assert_eq!(reviews_of(&page), Ok(Vec::new()));
        let tree = run(&["rev-parse", "long^{tree}"]);
        let lost = dir.path().join(".git/objects").join(&tree[..2]);
        std::fs::remove_file(lost.join(&tree[2..])).unwrap();
        let why = reviews_of(&page).unwrap_err();
        assert!(why.contains(&tree), "{why}");
    }

    #[test]
    fn a_decision_written_with_escapes_is_looked_at() {
        assert!(may_name_a_decision("---\n\"\\x64ecision\": a\n---\n"));
        assert!(may_name_a_decision("---\n---- x\ndecision: a\n---\n"));
        assert!(!may_name_a_decision("---\ntype: Class\n---\nbody\n"));
    }
}
