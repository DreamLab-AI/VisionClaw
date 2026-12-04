//! `temporal-refit`: one-off offline rewrite of a VisionClaw provenance store from
//! the `estate-temporal-v2` form (placeholder-namespace IRIs, `dl:Closure`
//! records) to the current one, `estate-temporal-v3` (upstream agent-memory
//! terms; ADR-2219). Dry run unless `--apply`.
//!
//! ```text
//! temporal-refit <STORE_PATH> [--apply] [--expect-versions N] [--expect-closes M]
//! temporal-refit <STORE_PATH> --export FILE.nq
//! ```
//!
//! `--export` is read-only: it writes the provenance graph as N-Quads with
//! `xsd:dateTimeStamp` restored on `temporal:validFrom`/`recordedFrom` (Oxigraph
//! 0.4 returns `xsd:dateTime`), the form that passes upstream's shapes.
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

type Parsed = (String, Options, Option<String>);

fn parse(args: impl Iterator<Item = String>) -> Result<Parsed, String> {
    let mut args = args;
    let mut path = None;
    let mut opts = Options::default();
    let mut export = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--apply" => opts.apply = true,
            "--expect-versions" => opts.expect_versions = Some(count(&arg, args.next())?),
            "--expect-closes" => opts.expect_closes = Some(count(&arg, args.next())?),
            "--export" => export = Some(args.next().ok_or("--export needs a file")?),
            "-h" | "--help" => return Err(String::new()),
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            _ if path.is_none() => path = Some(arg),
            _ => return Err("only one store path".to_string()),
        }
    }
    if export.is_some()
        && (opts.apply || opts.expect_versions.is_some() || opts.expect_closes.is_some())
    {
        return Err("--export is read-only and takes no other option".to_string());
    }
    Ok((path.ok_or("a store path is required")?, opts, export))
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
    let (path, opts, export) = match parse(std::env::args().skip(1)) {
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
    if let Some(file) = export {
        return export_nquads(&store, &file);
    }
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

/// Write the provenance graph as N-Quads with `xsd:dateTimeStamp` restored on
/// `temporal:validFrom` and `temporal:recordedFrom` (read-only on the store).
fn export_nquads(store: &Store, file: &str) -> ExitCode {
    match visionclaw_adapters::temporal_export::export_provenance(store) {
        Ok(quads) => {
            let mut lines: Vec<String> = quads.iter().map(|q| format!("{q} .")).collect();
            lines.sort();
            if let Err(e) = std::fs::write(file, lines.join("\n") + "\n") {
                eprintln!("cannot write {file}: {e}");
                return ExitCode::from(2);
            }
            println!("exported {} quads to {file}", lines.len());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("export refused: {e}");
            ExitCode::from(1)
        }
    }
}
