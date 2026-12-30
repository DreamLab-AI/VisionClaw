//! Opening the files of a run or a checkpoint without ever waiting for them.
//!
//! These folders can be on a disk that others write to. Opening a named pipe waits until
//! somebody writes to it, a device can have no end, and either would hold up the backup.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// The largest manifest or sidecar that is read. Real ones have a few KiB.
const SMALL: u64 = 16 << 20;

fn only_regular(file: &fs::Metadata) -> io::Result<()> {
    if file.is_file() {
        Ok(())
    } else {
        Err(io::Error::other("not a regular file"))
    }
}

/// Opens `path` for reading if it is a regular file or a link to one.
pub(crate) fn open(path: &Path) -> io::Result<File> {
    // Looked at first, because merely opening a device can have an effect.
    only_regular(&fs::metadata(path)?)?;
    open_at_once(path)
}

/// The part of [`open`] that also holds if `path` was replaced after the first look.
/// With `O_NONBLOCK`, opening a pipe returns at once. Reading a regular file is as without
/// it, but a file on which another process holds a write lease is refused, not waited for.
fn open_at_once(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    only_regular(&file.metadata()?)?;
    Ok(file)
}

/// The content of a manifest or sidecar, unless it is larger than any real one.
pub(crate) fn read_small(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open(path)?.take(SMALL + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > SMALL {
        return Err(io::Error::other(format!("larger than {} MiB", SMALL >> 20)));
    }
    Ok(bytes)
}

/// Copies `from` to `to` with its permissions, as [`fs::copy`] does, which would wait for a pipe.
pub(crate) fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = open(from)?;
    let permissions = source.metadata()?.permissions();
    let mut target = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(permissions.mode())
        .open(to)?;
    io::copy(&mut source, &mut target)?;
    target.set_permissions(permissions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::mpsc;
    use std::time::Duration;

    /// What `call` says of `path`. Fails if it does not come back.
    fn soon<T: Send + 'static>(
        call: fn(&Path) -> io::Result<T>,
        path: PathBuf,
    ) -> Result<T, String> {
        let (tell, told) = mpsc::channel();
        std::thread::spawn(move || tell.send(call(&path).map_err(|e| e.to_string())));
        told.recv_timeout(Duration::from_secs(20))
            .expect("came back in time")
    }

    #[test]
    fn a_pipe_a_socket_a_device_and_a_folder_are_refused_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe");
        assert!(Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success());
        let socket = dir.path().join("socket");
        let _listener = UnixListener::bind(&socket).unwrap();
        let link = dir.path().join("link");
        symlink(&pipe, &link).unwrap();
        for path in [
            pipe.clone(),
            link.clone(),
            socket,
            "/dev/zero".into(),
            dir.path().into(),
        ] {
            assert_eq!(soon(open, path).unwrap_err(), "not a regular file");
        }
        // As if they had been put there after the first look.
        for path in [pipe, link, "/dev/zero".into()] {
            assert_eq!(soon(open_at_once, path).unwrap_err(), "not a regular file");
        }
    }

    #[test]
    fn a_link_to_a_file_is_read_and_a_copy_keeps_the_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let [file, link, copied] = ["file", "link", "copied"].map(|name| dir.path().join(name));
        fs::write(&file, "text").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o460)).unwrap();
        symlink(&file, &link).unwrap();
        assert_eq!(read_small(&link).unwrap(), b"text");
        copy(&link, &copied).unwrap();
        assert_eq!(fs::read(&copied).unwrap(), b"text");
        let mode = fs::metadata(&copied).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o460);
    }

    #[test]
    fn a_manifest_may_have_the_largest_size_and_no_more() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("manifest.json");
        let file = File::create(&path).unwrap();
        file.set_len(SMALL).unwrap();
        assert_eq!(read_small(&path).unwrap().len() as u64, SMALL);
        file.set_len(SMALL + 1).unwrap();
        assert_eq!(
            read_small(&path).unwrap_err().to_string(),
            "larger than 16 MiB"
        );
    }
}
