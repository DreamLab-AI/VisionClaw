//! The files `vault apply` writes: one run at a time per vault, and a page
//! replaced atomically without ever losing or taking credit for another
//! writer's text (VisionClaw ADR-2234).

use std::path::{Path, PathBuf};

use log::warn;

/// The exclusive right to write one vault, held for a whole run: an advisory
/// lock (`flock`) on the vault's directory itself, so two runs exclude each
/// other whatever data directory, path spelling or link each was given. It
/// goes when the process does.
#[derive(Debug)]
pub(crate) struct VaultLock {
    _directory: std::fs::File,
}

impl VaultLock {
    /// Take the lock, or say who is in the way. A file system that cannot
    /// lock is refused: nothing could then keep two runs apart.
    pub(crate) fn take(vault_dir: &Path) -> Result<Self, String> {
        let directory = std::fs::File::open(vault_dir)
            .map_err(|e| format!("the vault {}: {e}", vault_dir.display()))?;
        match directory.try_lock() {
            Ok(()) => Ok(Self { _directory: directory }),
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

/// The suffix of the temporary file a page is written through.
pub const TEMPORARY_SUFFIX: &str = ".vault-apply.tmp";

/// A temporary name no other writer uses: hidden (the vault's walk skips it),
/// and recognised by [`sweep_temporary_files`].
fn temporary_name() -> String {
    format!(
        ".{}-{}{TEMPORARY_SUFFIX}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Remove every `.*.vault-apply.tmp` under `vault_dir` (not following
/// links): what a run that stopped between creating and renaming its
/// temporary file left (independent review 19, B10). The caller holds the
/// vault's lock, so none is another run's. Returns what was removed.
pub(crate) fn sweep_temporary_files(vault_dir: &Path) -> Vec<String> {
    let mut removed = Vec::new();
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
                match std::fs::remove_file(&path) {
                    Ok(()) => {
                        warn!(
                            "[vault apply] removed {}, left by a run that stopped",
                            path.display()
                        );
                        removed.push(path.display().to_string());
                    }
                    Err(e) => warn!("[vault apply] could not remove {}: {e}", path.display()),
                }
            }
        }
    }
    removed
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
            match exchange(tmp.path(), path) {
                Ok(()) => {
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
        drop(held);
        VaultLock::take(&link).unwrap();
    }
}
