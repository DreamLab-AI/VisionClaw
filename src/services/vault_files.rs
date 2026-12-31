//! The files `vault apply` writes: one run at a time per vault, and a page
//! replaced atomically without ever losing or taking credit for another
//! writer's text (VisionClaw ADR-2234).

use std::path::{Path, PathBuf};

use log::warn;

use crate::utils::sole_process::HeldLock;

/// The exclusive right to write one vault, held for a whole run: an advisory
/// lock (`flock`) on the directory that holds the vault's directory, so two
/// runs exclude each other whatever data directory, path spelling or link each
/// was given, and also when the vault's directory is replaced (a checkout, a
/// restore) while a run holds it. It goes when the process does.
#[derive(Debug)]
pub(crate) struct VaultLock {
    _directory: HeldLock,
}

impl VaultLock {
    /// Take the lock, or say who is in the way. A file system that cannot
    /// lock is refused: nothing could then keep two runs apart.
    pub(crate) fn take(vault_dir: &Path) -> Result<Self, String> {
        let unusable = |e: std::io::Error| format!("the vault {}: {e}", vault_dir.display());
        let vault = std::fs::canonicalize(vault_dir).map_err(unusable)?;
        let directory = std::fs::File::open(vault.parent().unwrap_or(&vault)).map_err(unusable)?;
        match HeldLock::try_take(directory) {
            Ok(directory) => Ok(Self { _directory: directory }),
            Err(std::fs::TryLockError::WouldBlock) => {
                Err(format!("another vault apply is writing the vault {}; one run at a time", vault_dir.display()))
            }
            Err(std::fs::TryLockError::Error(e)) => Err(format!(
                "the vault {} cannot be locked ({e}), so two runs could not be kept apart; nothing is written",
                vault_dir.display()
            )),
        }
    }
}

/// Stop the process here when `VAULT_APPLY_FAULT` names this point: how the
/// tests stop a run between two given steps. Debug builds only.
pub(crate) fn fault_point(_name: &str) {
    #[cfg(debug_assertions)]
    if std::env::var("VAULT_APPLY_FAULT").is_ok_and(|v| v == _name) {
        eprintln!("vault apply: stopped at the fault point {_name}");
        std::process::abort();
    }
}

/// The suffix of the temporary file a page is written through.
pub const TEMPORARY_SUFFIX: &str = ".vault-apply.tmp";

/// What ends the name of a temporary file that has never been anything but
/// this tool's own text.
const WRITING_SUFFIX: &str = ".writing.vault-apply.tmp";

/// A temporary name no other writer uses: hidden (the vault's walk skips it),
/// and recognised by [`sweep_temporary_files`].
fn temporary_name() -> String {
    format!(
        ".{}-{}{WRITING_SUFFIX}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    )
}

/// The digest of `text` as [`exchange_name`] writes it.
fn short_digest(text: &str) -> String {
    let digest = vault_core::apply::page_digest(Some(text));
    digest
        .trim_start_matches("sha256:")
        .chars()
        .take(32)
        .collect()
}

/// The name a temporary file has when it is exchanged with the page: it says
/// which two texts it may hold, `ours` before the exchange and `expected`
/// after it. Anything else is another writer's save.
fn exchange_name(ours: &str, expected: &str) -> String {
    format!(
        ".{}.{}.{}{TEMPORARY_SUFFIX}",
        uuid::Uuid::new_v4().simple(),
        short_digest(ours),
        short_digest(expected)
    )
}

/// Whether the temporary file at `path`, named `name`, is known to hold
/// nothing but this tool's own text or the page's earlier one.
fn is_only_ours(path: &Path, name: &str) -> bool {
    if name.ends_with(WRITING_SUFFIX) {
        return true;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let digest = short_digest(&text);
    name.trim_end_matches(TEMPORARY_SUFFIX)
        .split('.')
        .skip(2)
        .any(|d| d == digest)
}

/// What [`sweep_temporary_files`] found.
#[derive(Debug, Default)]
pub(crate) struct Swept {
    /// Files removed.
    pub removed: Vec<String>,
    /// Files that may hold another writer's save, now under a name no run
    /// removes.
    pub kept: Vec<String>,
}

/// Deal with every `.*.vault-apply.tmp` under `vault_dir` (not following
/// links): what a run that stopped while writing a page left.
/// One that holds this tool's text or the page's earlier one
/// is removed. One that holds anything else is an editor's save that the
/// exchange took out of the page before the run stopped: it is kept. The
/// caller holds the vault's lock, so none is another run's.
pub(crate) fn sweep_temporary_files(vault_dir: &Path) -> Swept {
    let mut swept = Swept::default();
    let mut stack = vec![vault_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() && name.starts_with('.') && name.ends_with(TEMPORARY_SUFFIX) {
                let ours = is_only_ours(&path, &name);
                let kept = path.with_extension("kept");
                let (done, at, into) = if ours {
                    (std::fs::remove_file(&path), &path, &mut swept.removed)
                } else {
                    (std::fs::rename(&path, &kept), &kept, &mut swept.kept)
                };
                match done {
                    Ok(()) => {
                        warn!(
                            "[vault apply] {} {}, left by a run that stopped",
                            if ours {
                                "removed"
                            } else {
                                "kept another writer's text in"
                            },
                            at.display()
                        );
                        into.push(at.display().to_string());
                    }
                    Err(e) => warn!("[vault apply] {} could not be cleared: {e}", path.display()),
                }
            }
        }
    }
    swept
}

/// A temporary file, removed when dropped unless it was given a name.
struct Temporary(Option<PathBuf>);

impl Temporary {
    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or(Path::new(""))
    }
    /// Leave whatever is at the path where it is.
    fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Write `text` as the page at `path`, which must still hold `expected`
/// (`None`: must still not exist); otherwise `STALE` and the page is left as
/// the other writer left it. `Ok` means this call's text became the page.
///
/// The text goes to a temporary file beside the page, synced, with the page's
/// permissions. An existing page is then exchanged with it in one step, and
/// what came out is compared with `expected`: a save made after the change was
/// computed is therefore always seen, and put back. A new page is linked into
/// place, which fails if one is there.
pub(crate) fn write_page(path: &Path, expected: Option<&str>, text: &str) -> Result<(), String> {
    use std::io::Write as _;
    let failed = |e: std::io::Error| format!("the page could not be written: {e}");
    let stale = || {
        format!(
            "STALE: the page {} changed while it was being applied; nothing was written",
            path.display()
        )
    };
    let dir = path
        .parent()
        .ok_or_else(|| format!("the page {} has no directory", path.display()))?;
    let mut tmp = Temporary(Some(dir.join(temporary_name())));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp.path())
        .map_err(failed)?;
    f.write_all(text.as_bytes()).map_err(failed)?;
    if expected.is_some() {
        match std::fs::metadata(path) {
            Ok(m) => f.set_permissions(m.permissions()).map_err(failed)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(stale()),
            Err(e) => return Err(failed(e)),
        }
    }
    f.sync_all().map_err(failed)?;
    drop(f);
    match expected {
        None => std::fs::hard_link(tmp.path(), path).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => stale(),
            _ => failed(e),
        })?,
        Some(expected) => {
            // The usual case of a page changed earlier is seen before it is
            // touched.
            if !holds(path, expected).map_err(failed)? {
                return Err(stale());
            }
            // From here the file may hold somebody's save, so its name says
            // what it should hold ([`sweep_temporary_files`]).
            let named = dir.join(exchange_name(text, expected));
            std::fs::rename(tmp.path(), &named).map_err(failed)?;
            tmp.0 = Some(named);
            match exchange(tmp.path(), path) {
                Ok(()) => {
                    fault_point("exchanged");
                    if !holds(tmp.path(), expected).map_err(failed)? {
                        return Err(put_back(&mut tmp, path, text, stale()));
                    }
                }
                Err(rustix::io::Errno::NOENT) => return Err(stale()),
                Err(
                    rustix::io::Errno::INVAL | rustix::io::Errno::NOSYS | rustix::io::Errno::NOTSUP,
                ) => {
                    // This file system cannot exchange two files. The vault's
                    // lock keeps other runs out; an editor's save in the
                    // instant since the comparison above would be replaced.
                    std::fs::rename(tmp.path(), path).map_err(failed)?;
                    tmp.keep();
                    if !holds(path, text).map_err(failed)? {
                        return Err(format!(
                            "the page {} was replaced by another writer as it was written; look at it before running again",
                            path.display()
                        ));
                    }
                }
                Err(e) => return Err(failed(e.into())),
            }
        }
    }
    drop(tmp);
    std::fs::File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| format!("the page directory could not be synced: {e}"))
}

/// Exchange the files at `a` and `b` in one step.
fn exchange(a: &Path, b: &Path) -> Result<(), rustix::io::Errno> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, a, CWD, b, RenameFlags::EXCHANGE)
}

/// Another writer's text came out of the exchange: put it back. Returns the
/// reason to give.
fn put_back(tmp: &mut Temporary, path: &Path, ours: &str, stale: String) -> String {
    if let Err(e) = exchange(tmp.path(), path) {
        let kept = tmp.path().with_extension("kept");
        let _ = std::fs::rename(tmp.path(), &kept);
        tmp.keep();
        return format!(
            "the page {} was saved by another writer as it was written, and that text could not be put back ({e}); it \
             is kept in {}",
            path.display(),
            kept.display()
        );
    }
    if !holds(tmp.path(), ours).unwrap_or(false) {
        // Somebody saved once more between the two exchanges.
        let kept = tmp.path().with_extension("kept");
        let _ = std::fs::rename(tmp.path(), &kept);
        tmp.keep();
        return format!(
            "{stale}; a second save made meanwhile is kept in {}",
            kept.display()
        );
    }
    stale
}

/// Whether the file at `path` holds exactly `text`. A file that is gone does
/// not.
fn holds(path: &Path, text: &str) -> std::io::Result<bool> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(bytes == text.as_bytes()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two writers, one page, one base: exactly the writer whose text is the
    /// page reports success, every time, and nothing is left behind.
    #[test]
    fn only_the_writer_whose_text_is_the_page_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("Invented.md");
        let texts = ["a".repeat(2000), "b".repeat(2000)];
        for creation in [false, true] {
            for n in 0..500 {
                let _ = std::fs::remove_file(&page);
                if !creation {
                    std::fs::write(&page, "base").unwrap();
                }
                let start = std::sync::Barrier::new(2);
                let ok: Vec<bool> = std::thread::scope(|s| {
                    let run = |text: &'_ str| {
                        let (start, page, text) = (&start, &page, text.to_owned());
                        s.spawn(move || {
                            start.wait();
                            write_page(page, (!creation).then_some("base"), &text).is_ok()
                        })
                    };
                    let handles = [run(&texts[0]), run(&texts[1])];
                    handles.into_iter().map(|h| h.join().unwrap()).collect()
                });
                let now = std::fs::read_to_string(&page).unwrap();
                for (ok, text) in ok.iter().zip(&texts) {
                    assert_eq!(*ok, now == *text, "trial {n}, creation {creation}");
                }
                assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
            }
        }
    }

    #[test]
    fn a_page_that_changed_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("Invented.md");
        std::fs::write(&page, "somebody's save").unwrap();
        assert!(write_page(&page, Some("base"), "ours")
            .unwrap_err()
            .starts_with("STALE"));
        assert!(write_page(&page, None, "ours")
            .unwrap_err()
            .starts_with("STALE"));
        assert_eq!(std::fs::read_to_string(&page).unwrap(), "somebody's save");
        std::fs::remove_file(&page).unwrap();
        assert!(write_page(&page, Some("base"), "ours")
            .unwrap_err()
            .starts_with("STALE"));
        assert!(!page.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_second_run_on_the_vault_is_refused_by_any_path() {
        let dir = tempfile::tempdir().unwrap();
        let (vault, link) = (dir.path().join("vault"), dir.path().join("link"));
        std::fs::create_dir(&vault).unwrap();
        std::os::unix::fs::symlink(&vault, &link).unwrap();
        let held = VaultLock::take(&vault).unwrap();
        assert!(VaultLock::take(&link)
            .unwrap_err()
            .contains("another vault apply"));
        // The vault's directory is replaced under the run that holds it.
        std::fs::rename(&vault, dir.path().join("old")).unwrap();
        std::fs::create_dir(&vault).unwrap();
        assert!(VaultLock::take(&vault)
            .unwrap_err()
            .contains("another vault apply"));
        // Free at once, also while a child that another thread is starting
        // still has a copy of the open directory.
        let _child = held._directory.as_a_child_has_it();
        drop(held);
        VaultLock::take(&link).unwrap();
    }

    /// A run that stopped while writing leaves a file that is removed when it
    /// holds a text this tool knows, and kept when it holds another's.
    #[test]
    fn only_a_text_this_tool_knows_is_swept_away() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a folder");
        std::fs::create_dir(&folder).unwrap();
        for (name, text) in [
            (temporary_name(), "half a pa"),
            (exchange_name("ours", "base"), "ours"),
            (exchange_name("ours", "base"), "base"),
        ] {
            std::fs::write(folder.join(name), text).unwrap();
        }
        for text in [&b"an editor's save"[..], b"\xff\xfe"] {
            std::fs::write(folder.join(exchange_name("ours", "base")), text).unwrap();
        }
        let swept = sweep_temporary_files(dir.path());
        assert_eq!((swept.removed.len(), swept.kept.len()), (3, 2), "{swept:?}");
        let mut kept: Vec<Vec<u8>> = swept
            .kept
            .iter()
            .map(|p| std::fs::read(p).unwrap())
            .collect();
        kept.sort();
        assert_eq!(kept, [b"an editor's save".to_vec(), b"\xff\xfe".to_vec()]);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
        // Kept for good: the next run leaves them.
        assert!(sweep_temporary_files(dir.path()).kept.is_empty());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }
}
