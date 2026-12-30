//! Folders and files that belong to the user who runs the screen, and to nobody else.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

/// Make the folder `path` with mode 0700, unless something of that name is there. A link
/// is not followed. Its parent must exist.
pub(super) fn make(path: &Path) -> Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(()),
        done => done,
    }
}

/// Make the folder `path`, and those it lies in, with mode 0700 where they are missing.
pub(super) fn make_all(path: &Path) -> Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

/// How a file is opened that has mode 0600 if it is made.
pub(super) fn file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true).mode(0o600);
    options
}

/// The user of this process: the owner of a file that it makes, which has no name.
pub(super) fn user() -> Result<u32> {
    Ok(tempfile::tempfile()?.metadata()?.uid())
}

/// See that `path` itself, and not what a link of that name leads to, is a folder of
/// `user` with mode 0700.
pub(super) fn check(path: &Path, user: u32) -> Result<()> {
    let found = std::fs::symlink_metadata(path)?;
    let why = if !found.is_dir() {
        "it is a link or no folder"
    } else if found.uid() != user {
        "it belongs to another user"
    } else if found.mode() & 0o777 != 0o700 {
        "its mode is not 0700"
    } else {
        return Ok(());
    };
    Err(Error::new(ErrorKind::PermissionDenied, why))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{set_permissions, Permissions};
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn only_a_folder_of_this_user_alone_is_taken() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, user) = (dir.path().join("folder"), user().unwrap());
        make(&folder).unwrap();
        check(&folder, user).unwrap();
        make(&folder).unwrap();
        let why = |path: &Path, user| check(path, user).unwrap_err().to_string();
        assert!(why(&folder, user + 1).contains("another user"));

        for mode in [0o750, 0o705, 0o770, 0o500] {
            set_permissions(&folder, Permissions::from_mode(mode)).unwrap();
            make(&folder).unwrap();
            assert!(why(&folder, user).contains("mode"), "{mode:o}");
        }
        set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();

        // A link to a good folder, a link to nothing, and a file.
        let [link, dangling, file] = ["link", "dangling", "file"].map(|n| dir.path().join(n));
        let target = dir.path().join("target");
        symlink(&folder, &link).unwrap();
        symlink(&target, &dangling).unwrap();
        std::fs::write(&file, "").unwrap();
        for path in [&link, &dangling, &file] {
            make(path).unwrap();
            assert!(why(path, user).contains("link"), "{}", path.display());
        }
        assert!(!target.exists(), "no link is followed");
    }
}
