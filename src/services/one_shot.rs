//! Commands the server's program runs instead of the server, on its stores:
//! `visionclaw-server <command> [--apply]`.
//!
//! Without `--apply` a command only says what it would do. With it, the server
//! must be stopped ([`claim_offline`]).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

#[cfg(feature = "solid-pod-embed")]
use super::root_access_rule;
use super::{acsp::key_file, respelt_keys};
use crate::utils::sole_process::{self, SoleProcess};

/// If `argv` (program name first) names a command, run it on the directories
/// the server would use and return the exit code. A word that names none is
/// refused, so that a mistyped command does not start a server.
pub async fn dispatch_cli(argv: &[String]) -> Option<i32> {
    let command = argv.get(1).filter(|word| !word.starts_with('-'))?;
    let known: &[&str] = &[
        respelt_keys::SUBCOMMAND,
        #[cfg(feature = "solid-pod-embed")]
        root_access_rule::SUBCOMMAND,
    ];
    if !known.contains(&command.as_str()) {
        eprintln!(
            "unknown command {command:?}; there are: {}, {}",
            key_file::MINT_SUBCOMMAND,
            known.join(", ")
        );
        return Some(2);
    }
    let apply = match argv[2..].iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => false,
        ["--apply"] => true,
        _ => {
            eprintln!("usage: visionclaw-server {command} [--apply]");
            return Some(2);
        }
    };
    let dir = |name: &str, default: &str| -> PathBuf {
        std::env::var_os(name).map_or_else(|| default.into(), PathBuf::from)
    };
    let (data, solid) = (
        dir("DATA_DIR", "./data"),
        dir("SOLID_DATA_ROOT", "/data/solid"),
    );
    let mut log = Vec::new();
    let done = match command.as_str() {
        #[cfg(feature = "solid-pod-embed")]
        root_access_rule::SUBCOMMAND => root_access_rule::run(&data, &solid, apply, &mut log).await,
        _ => respelt_keys::run(&data, &solid, apply, &mut log).await,
    };
    log.iter().for_each(|line| println!("{line}"));
    if let Err(e) = done {
        eprintln!("{command}: {e:#}");
        return Some(1);
    }
    if !apply {
        println!("dry run: nothing was written (--apply does what is said above)");
    }
    Some(0)
}

/// The server's stores, for a command that changes them while it is stopped.
///
/// `data` must hold the settings database: `DATA_DIR` has a default relative to
/// the current directory, so a command run from elsewhere would find an empty
/// one, and would not meet the server's lock.
pub(super) fn claim_offline(data: &Path, solid: &Path) -> Result<Vec<SoleProcess>> {
    let database = data.join("settings.sqlite3");
    if !database.is_file() {
        bail!(
            "{} is not there, so DATA_DIR is not the server's; nothing was changed",
            database.display()
        );
    }
    let mut claims = vec![sole_process::claim(data).context("stop the server first")?];
    if solid.is_dir() {
        claims.push(sole_process::claim_pods(solid).context("stop the server first")?);
    }
    Ok(claims)
}

/// Keep `body` at `path`, whole or not at all. What an earlier run kept there
/// is the older one, and stays.
#[cfg(feature = "solid-pod-embed")]
pub(super) fn keep(path: &Path, body: &[u8]) -> Result<()> {
    use std::io::Write;
    if path.exists() {
        return Ok(());
    }
    let folder = path.parent().context("a file is in a folder")?;
    let kept = || -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let unfinished = path.with_extension("unfinished");
        let mut file = std::fs::File::create(&unfinished)?;
        file.write_all(body)?;
        file.sync_all()?;
        std::fs::rename(&unfinished, path)?;
        std::fs::File::open(folder)?.sync_all()
    };
    kept().with_context(|| format!("keep a copy at {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "solid-pod-embed")]
    #[test]
    fn a_copy_is_whole_and_the_first_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a/b.acl");
        // What a run that was killed leaves behind is not taken for a copy.
        std::fs::create_dir(dir.path().join("a")).unwrap();
        std::fs::write(path.with_extension("unfinished"), "par").unwrap();
        keep(&path, b"first").unwrap();
        keep(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        assert_eq!(std::fs::read_dir(dir.path().join("a")).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn only_a_command_is_run_and_a_mistyped_one_starts_no_server() {
        let run = |line: &'static str| async move {
            let argv: Vec<_> = line.split(' ').map(String::from).collect();
            dispatch_cli(&argv).await
        };
        assert_eq!(run("server").await, None);
        assert_eq!(run("server --port 4001").await, None);
        assert_eq!(run("server --gpu-debug").await, None);
        for wrong in [
            "server fold-respelt-key",
            "server root-access-rules --apply",
            "server fold-respelt-keys --aply",
            "server fold-respelt-keys --apply --apply",
            "server root-access-rule apply",
        ] {
            assert_eq!(run(wrong).await, Some(2), "{wrong}");
        }
    }
}
