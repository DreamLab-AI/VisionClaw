//! One server process per data directory.
//!
//! Single use of a signature (`utils::nip98`), browser session keys
//! (`services::session_keys`), legacy sessions and the rate limits are kept in
//! this process's memory, shared by its worker threads and by nothing else. A
//! second process would accept a signature the first has already accepted. The
//! deployment runs one, and [`claim`] makes that a condition of starting.
//! Running several needs a shared store for all of these first.
//!
//! The lock is on one file, so it does not see a server whose data directory is
//! another one, even if it links to the same files, nor one started after the
//! lock file was deleted: the first keeps its lock on the deleted file. Do not
//! delete it; a server that has stopped leaves no lock behind.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

const LOCK_FILE: &str = "visionclaw-server.lock";

/// The claim on a data directory, held until this is dropped or the process
/// ends, however it ends.
#[derive(Debug)]
pub struct SoleProcess {
    _lock: File,
}

/// Claim `data_dir`, or say why this process must not start.
///
/// The lock is the operating system's, on a file in the directory, so it also
/// holds between containers that mount the same volume on one machine.
pub fn claim(data_dir: &Path) -> std::io::Result<SoleProcess> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join(LOCK_FILE);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)?;
    match lock.try_lock() {
        Ok(()) => Ok(SoleProcess { _lock: lock }),
        Err(TryLockError::WouldBlock) => Err(std::io::Error::other(format!(
            "another VisionClaw server already uses {}: single use of signatures, sessions and \
             rate limits are kept in one process's memory, so only one may run (lock: {})",
            data_dir.display(),
            path.display()
        ))),
        Err(TryLockError::Error(e)) => Err(std::io::Error::new(
            e.kind(),
            format!("cannot lock {}: {e}", path.display()),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_directory_has_one_server_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let first = claim(&data).expect("the first starts");
        let refused = claim(&data).unwrap_err().to_string();
        assert!(refused.contains("another VisionClaw server"), "{refused}");
        assert!(claim(&dir.path().join("other")).is_ok());
        drop(first);
        assert!(claim(&data).is_ok(), "free again once the first is gone");
    }
}
