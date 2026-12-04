//! `temporal-refit`: one-off offline refit of a VisionClaw provenance store to
//! the current temporal form, `estate-temporal-v3` (ADR-2219). Dry run unless
//! `--apply`. It reads the store and picks the job:
//!
//! - **v2 store** (placeholder-namespace IRIs, `dl:Closure` records): rewrites the
//!   vocabulary in place through the production builders; ids do not change.
//!   `--apply` needs `--expect-versions` and `--expect-closes`.
//! - **v1 store** (a bare `dl:validTo`): replays the corpus history through the
//!   production planner. `--apply` needs all four `--expect-*` counts.
//! - **current store**: reports "nothing to do". Empty, foreign or mixed stores
//!   are refused.
//!
//! ```text
//! temporal-refit <STORE_PATH> [--apply]
//!                [--expect-versions N] [--expect-closes N]
//!                [--expect-other-activities N] [--expect-residue N]
//! ```
//!
//! Run without `--apply` first and pass the figures the dry run printed.
//! `STORE_PATH` must be an existing RocksDB store; the tool never creates one.
//! Run it on a checkpoint copy first, then (application stopped) on the live
//! volume. It never touches a running store: RocksDB's lock refuses a second
//! opener. Exit status: 0 done, or the store is verifiably already refitted;
//! 1 refused or verification failed (this includes an empty or foreign store);
//! 2 usage or store error (including a path that is not an existing store).

use std::process::ExitCode;

use oxigraph::store::Store;
use visionclaw_adapters::temporal_refit::{run as run_v1, Options, RefitError};
use visionclaw_adapters::temporal_rewrite::{detect, run as run_v2, Form};

const USAGE: &str = "usage: temporal-refit <STORE_PATH> [--apply] \
[--expect-versions N] [--expect-closes N] [--expect-other-activities N] [--expect-residue N] \
(--apply needs --expect-versions and --expect-closes for a v2 store, all four counts for a v1 store)";

fn count(flag: &str, value: Option<String>) -> Result<usize, String> {
    value
        .ok_or_else(|| format!("{flag} needs a number"))?
        .parse()
        .map_err(|_| format!("{flag} needs a number"))
}

fn parse(args: impl Iterator<Item = String>) -> Result<(String, Options), String> {
    let mut args = args;
    let mut path = None;
    let mut opts = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--apply" => opts.apply = true,
            "--expect-versions" => opts.expect_versions = Some(count(&arg, args.next())?),
            "--expect-closes" => opts.expect_closes = Some(count(&arg, args.next())?),
            "--expect-other-activities" => {
                opts.expect_other_activities = Some(count(&arg, args.next())?)
            }
            "--expect-residue" => opts.expect_residue = Some(count(&arg, args.next())?),
            "-h" | "--help" => return Err(String::new()),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ if path.is_none() => path = Some(arg),
            _ => return Err("only one store path".to_string()),
        }
    }
    Ok((path.ok_or("a store path is required")?, opts))
}

/// `Store::open` creates a store at any path. The refit must only ever open one
/// that exists: a RocksDB directory always holds a `CURRENT` file.
fn existing_store(path: &str) -> Result<(), String> {
    let dir = std::path::Path::new(path);
    if !dir.is_dir() {
        return Err(format!("{path} is not an existing directory"));
    }
    if !dir.join("CURRENT").is_file() {
        return Err(format!(
            "{path} holds no RocksDB store (no CURRENT file); the tool never creates one"
        ));
    }
    Ok(())
}

fn main() -> ExitCode {
    let (path, opts) = match parse(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("{e}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = existing_store(&path) {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    // A dry run opens read-only, so it cannot write even by mistake.
    let store = if opts.apply {
        Store::open(&path)
    } else {
        Store::open_read_only(&path)
    };
    let store = match store {
        Ok(store) => store,
        Err(e) => {
            eprintln!("cannot open {path}: {e} (is the application stopped?)");
            return ExitCode::from(2);
        }
    };
    println!(
        "temporal-refit {} {path}",
        if opts.apply { "APPLY" } else { "DRY RUN" }
    );
    let result = detect(&store).and_then(|form| match form {
        Form::V1 => run_v1(&store, &opts),
        _ => run_v2(&store, &opts),
    });
    match result {
        Ok(report) => {
            report.lines.iter().for_each(|l| println!("{l}"));
            ExitCode::SUCCESS
        }
        Err(e @ (RefitError::Store(_) | RefitError::Usage(_))) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
