//! `temporal-refit`: one-off offline rewrite of a VisionClaw provenance store from
//! the `estate-temporal-v2` form (placeholder-namespace IRIs, `dl:Closure`
//! records) to the current one, `estate-temporal-v3` (upstream agent-memory
//! terms; ADR-2219). Dry run unless `--apply`.
//!
//! ```text
//! temporal-refit <STORE_PATH> [--apply] [--expect-versions N] [--expect-closes M]
//! ```
//!
//! Run without `--apply` first: it prints the counts and the before/after
//! figures. `--apply` is refused unless both counts are given. `STORE_PATH` must
//! be an existing RocksDB store; the tool never creates one. A store already in
//! the current form reports "nothing to do"; empty, foreign, v1 and mixed stores
//! are refused. Exit status: 0 done or nothing to do; 1 refused or verification
//! failed; 2 usage or store error.

use std::process::ExitCode;

use oxigraph::store::Store;
use visionclaw_adapters::temporal_rewrite::{run, Options, RefitError};

const USAGE: &str =
    "usage: temporal-refit <STORE_PATH> [--apply] [--expect-versions N] [--expect-closes N]";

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
    match run(&store, &opts) {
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
