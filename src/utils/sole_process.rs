//! One server process per data directory.
//!
//! Single use of a signature (`utils::nip98`), browser session keys
//! (`services::session_keys`), legacy sessions and the rate limits are kept in
//! this process's memory, shared by its worker threads and by nothing else. A
//! second process would accept a signature the first has already accepted. The
//! deployment runs one, and [`claim`] makes that a condition of starting.
//! Running several needs a shared store for all of these first.
//!
//! The pods have a directory of their own, so [`claim_pods`] claims that too: a
//! server, or a command that corrects the pods' rules, that was given another
//! data directory still meets the one already using the pods.
//!
//! Each lock is on one file in its directory, so it does not see a server that
//! reaches the same files through other directories, nor one started after the
//! lock file was deleted: the first keeps its lock on the deleted file. Do not
//! delete it; a server that has stopped leaves no lock behind.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::Path;

const LOCK_FILE: &str = "visionclaw-server.lock";
/// The lock in the pod store, which the pods neither show nor touch
/// (`ontology_generation::PublishedStorage`).
pub(crate) const PODS_LOCK_FILE: &str = ".visionclaw-pods.lock";

/// The operating system's lock (`flock`) on an open file, given back when this
/// is dropped.
///
/// Closing the file is not enough for that. The lock belongs to the open file,
/// and a child process that another thread is starting has a copy of it from
/// its `fork` until its `exec`, so the lock would outlive its owner by that
/// long and the next claim would be refused. Unlocking gives it back whatever
/// copies are open. A process that is killed unlocks nothing: its lock then
/// goes with the last copy.
#[derive(Debug)]
pub(crate) struct HeldLock(File);

impl HeldLock {
    /// Lock `file`, or say at once why not.
    pub(crate) fn try_take(file: File) -> Result<Self, TryLockError> {
        file.try_lock()?;
        Ok(Self(file))
    }

    /// The copy of the open file that a child has between `fork` and `exec`.
    #[cfg(test)]
    pub(crate) fn as_a_child_has_it(&self) -> File {
        self.0.try_clone().unwrap()
    }
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        // If this fails, closing the file is what is left.
        let _ = self.0.unlock();
    }
}

/// The claim on a directory, held until this is dropped or the process
/// ends, however it ends.
#[derive(Debug)]
pub struct SoleProcess {
    _lock: HeldLock,
}

/// Claim `data_dir`, or say why this process must not start.
///
/// The lock is the operating system's, on a file in the directory, so it also
/// holds between containers that mount the same volume on one machine.
pub fn claim(data_dir: &Path) -> io::Result<SoleProcess> {
    lock(
        data_dir,
        LOCK_FILE,
        "single use of signatures, sessions and rate limits are kept in one process's memory",
    )
}

/// Claim the pod store at `root`. An error of kind `ResourceBusy` means that
/// another process has it; any other, that it cannot be locked.
pub fn claim_pods(root: &Path) -> io::Result<SoleProcess> {
    lock(
        root,
        PODS_LOCK_FILE,
        "changes to the pods are announced and checked in one process",
    )
}

/// What a server claims before it starts: `data_dir`, and `pods` if it has any.
///
/// A pod store that cannot be locked for another reason than being in use
/// cannot be written either. The pods then say so themselves and the rest of
/// the server works, as before.
pub fn claim_all(data_dir: &Path, pods: Option<&Path>) -> io::Result<Vec<SoleProcess>> {
    let mut claims = vec![claim(data_dir)?];
    match pods.map(claim_pods) {
        None => {}
        Some(Ok(claim)) => claims.push(claim),
        Some(Err(e)) if e.kind() == io::ErrorKind::ResourceBusy => return Err(e),
        Some(Err(e)) => log::error!("the pod store is not claimed: {e}"),
    }
    Ok(claims)
}

fn lock(dir: &Path, name: &str, why: &str) -> io::Result<SoleProcess> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)?;
    match HeldLock::try_take(lock) {
        Ok(lock) => Ok(SoleProcess { _lock: lock }),
        Err(TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::ResourceBusy,
            format!(
                "another VisionClaw server already uses {}: {why}, so only one may run (lock: {})",
                dir.display(),
                path.display()
            ),
        )),
        Err(TryLockError::Error(e)) => Err(io::Error::new(
            e.kind(),
            format!("cannot lock {}: {e}", path.display()),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pods_have_one_server_at_a_time_whatever_its_data_directory() {
        let dir = tempfile::tempdir().unwrap();
        let pods = dir.path().join("solid");
        let _data = claim(&pods).expect("both locks fit in one directory");
        let first = claim_pods(&pods).expect("the first starts");
        let refused = claim_pods(&pods).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::ResourceBusy, "{refused}");
        drop(first);
        assert!(claim_pods(&pods).is_ok());

        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        let server = claim_all(&one, Some(&pods)).expect("a server starts");
        assert!(claim_all(&two, Some(&pods)).is_err(), "the same pods");
        assert!(claim_all(&one, None).is_err(), "the same data");
        assert!(claim_all(&two, None).is_ok(), "nothing shared");
        // Not a directory: no reason to keep the rest of the server down.
        let nowhere = pods.join(PODS_LOCK_FILE);
        assert!(claim_all(&two, Some(&nowhere)).is_ok());
        drop(server);
        assert!(claim_all(&two, Some(&pods)).is_ok());
    }

    /// A child that another thread is starting has a copy of the lock file
    /// until it runs its own program. That copy must not keep the claim.
    #[test]
    fn a_claim_given_back_is_free_while_a_child_has_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = claim(dir.path()).unwrap();
        let _child = first._lock.as_a_child_has_it();
        assert!(claim(dir.path()).is_err(), "held while its owner lives");
        drop(first);
        let second = claim(dir.path()).expect("free once the owner is gone");
        assert!(claim(dir.path()).is_err(), "and held again");
        drop(second);
    }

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
