//! Command line for `visionclaw-backup`: `backup`, `verify` and `restore`.

use anyhow::{bail, Result};
use clap::parser::ValueSource;
use clap::{ArgMatches, CommandFactory, FromArgMatches, Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use visionclaw_backup::{
    backup, newer_without_manifest, restore, verify, BackupRequest, Manifest, OxigraphSource,
    SetBy, SkippedRun, EXCLUDED_SQLITE, MANIFEST_FILE,
};

/// The exit status of a backup that is published without an optional database that
/// was there and could not be copied. 1 is any other failure and 2 the argument
/// parser's; systemd gives names of its own to 3 to 7, which would mislead here.
const EXIT_WITHOUT_OPTIONAL: u8 = 10;

const EXIT_STATUS_HELP: &str = "\
Exit status:
  0   the backup is complete
  1   it failed and nothing was published, or, if the last line says so, the
      backup is there and only removing old runs failed
  2   the command line is wrong
  10  the backup is there, except for an optional database that cannot be read
      or is damaged; the last line names it";

/// Back up, verify and restore the VisionClaw Oxigraph store and SQLite databases.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Write a dated run (Oxigraph N-Quads, SQLite snapshots, manifest) and prune old runs.
    #[command(after_help = EXIT_STATUS_HELP)]
    Backup {
        /// Folder that receives the dated runs (for example the NAS mount).
        #[arg(long, env = "VISIONCLAW_BACKUP_DEST")]
        dest: PathBuf,
        /// The server's data directory.
        #[arg(long, env = "DATA_DIR", default_value = "./data")]
        data_dir: PathBuf,
        /// Oxigraph store to dump directly (default: `<data-dir>/oxigraph`); a store
        /// held by a running server is refused. Use `--checkpoint-dir` for that.
        #[arg(
            long,
            env = "VISIONCLAW_BACKUP_OXIGRAPH_DIR",
            conflicts_with = "checkpoint_dir"
        )]
        oxigraph_dir: Option<PathBuf>,
        /// The server's checkpoint directory (its `ONTOLOGY_CHECKPOINT_DIR`): dump the
        /// latest complete checkpoint instead of the live store.
        #[arg(long, env = "VISIONCLAW_BACKUP_CHECKPOINT_DIR")]
        checkpoint_dir: Option<PathBuf>,
        /// Refuse a checkpoint older than this many seconds (default 24 hours).
        #[arg(
            long,
            env = "VISIONCLAW_BACKUP_MAX_CHECKPOINT_AGE_SECS",
            default_value_t = 86_400
        )]
        max_checkpoint_age_secs: u64,
        /// Runs to keep. One without statements does not count.
        #[arg(long, env = "VISIONCLAW_BACKUP_KEEP", default_value_t = 14)]
        keep: usize,
        /// Accept an Oxigraph store without statements. Removes no old runs.
        #[arg(long)]
        allow_empty: bool,
    },
    /// Check a run against its manifest (sizes and SHA-256).
    Verify {
        /// A run folder, or a backup root (checks the newest run).
        #[arg(long, env = "VISIONCLAW_BACKUP_DEST")]
        run: PathBuf,
    },
    /// Rebuild the stores of a run into an empty directory.
    Restore {
        /// A run folder, or a backup root (restores the newest run).
        #[arg(long, env = "VISIONCLAW_BACKUP_DEST")]
        run: PathBuf,
        /// Empty (or absent) directory to restore into.
        #[arg(long)]
        target: PathBuf,
    },
}

/// What named the argument `id`, or `None` if it has its default.
fn set_by(args: &ArgMatches, id: &str, option: &str, variable: &str) -> Option<String> {
    match args.value_source(id) {
        Some(ValueSource::CommandLine) => Some(option.to_owned()),
        Some(ValueSource::EnvVariable) => Some(variable.to_owned()),
        _ => None,
    }
}

/// What named the two sources. Refuses a typed `--data-dir` beside an Oxigraph
/// source that only the environment names: whoever types a folder means that
/// folder, and the two halves of the run could come from different places.
fn sources(args: &ArgMatches) -> Result<SetBy> {
    const DATA_DIR: &str = "--data-dir";
    let data_dir = set_by(args, "data_dir", DATA_DIR, "DATA_DIR");
    let mut oxigraph = None;
    for (id, option, variable) in [
        (
            "checkpoint_dir",
            "--checkpoint-dir",
            "VISIONCLAW_BACKUP_CHECKPOINT_DIR",
        ),
        (
            "oxigraph_dir",
            "--oxigraph-dir",
            "VISIONCLAW_BACKUP_OXIGRAPH_DIR",
        ),
    ] {
        let named = set_by(args, id, option, variable);
        if data_dir.as_deref() == Some(DATA_DIR) && named.as_deref() == Some(variable) {
            bail!(
                "--data-dir is typed, but {variable} is set too, and it alone would decide where \
                 Oxigraph is read from. Nothing was backed up. Either unset {variable}, to take \
                 both from --data-dir, or type {option} as well"
            );
        }
        oxigraph = oxigraph.or(named);
    }
    Ok(SetBy {
        data_dir: data_dir.unwrap_or_else(|| "default".to_owned()),
        oxigraph: oxigraph.unwrap_or_else(|| "default, in the data directory".to_owned()),
    })
}

/// Names the later runs that were passed over because they have no manifest file.
fn warn_skipped(given: &Path, run: &Path) {
    if given != run {
        for skipped in newer_without_manifest(run).unwrap_or_default() {
            let reason = if skipped.join(MANIFEST_FILE).exists() {
                "its manifest is not a regular file"
            } else {
                "it has no manifest"
            };
            let skipped = one_line(&skipped.display().to_string());
            eprintln!("WARNING: {skipped} is newer, but {reason} and was passed over");
        }
    }
}

/// `text` with its control characters escaped. A folder name or a manifest can
/// hold a line break, and must not add a line of its own to a log.
fn one_line(text: &str) -> String {
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            line.extend(c.escape_default());
        } else {
            line.push(c);
        }
    }
    line
}

/// Names the runs that were neither counted nor removed: the first ten, and how
/// many more there are.
fn warn_kept_aside(skipped: &[SkippedRun]) {
    const NAMED: usize = 10;
    for run in skipped.iter().take(NAMED) {
        let line = format!(
            "WARNING: {} was not counted and not removed: {}",
            run.run_dir.display(),
            run.reason
        );
        eprintln!("{}", one_line(&line));
    }
    if skipped.len() > NAMED {
        eprintln!(
            "WARNING: {} more runs were not counted and not removed",
            skipped.len() - NAMED
        );
    }
}

fn summarise(verb: &str, run: &std::path::Path, manifest: &Manifest) {
    println!("{verb} {}", run.display());
    for artefact in &manifest.artefacts {
        let size = artefact
            .bytes
            .map_or_else(|| "not told".to_owned(), |b| format!("{b} bytes"));
        println!(
            "  {:<20} {size:>18}  sha256 {}",
            artefact.name, artefact.sha256
        );
    }
    if let Some(statements) = manifest.statements() {
        println!("  oxigraph holds {statements} statements");
        if statements == 0 {
            eprintln!(
                "WARNING: {} holds NO statements: its Oxigraph store was empty",
                run.display()
            );
        }
    }
    if let Some(sources) = &manifest.sources {
        for (what, source) in [
            ("oxigraph", &sources.oxigraph),
            ("databases", &sources.sqlite),
        ] {
            println!(
                "  {what} read from {} (set by {})",
                source.path, source.set_by
            );
        }
    }
    if let Some(cp) = &manifest.oxigraph_checkpoint {
        println!(
            "  oxigraph taken from server checkpoint {} ({}, {} quads)",
            cp.name, cp.taken_utc, cp.triples
        );
    }
    for name in &manifest.absent_optional {
        println!("  {name:<20} absent (optional)");
    }
    for name in &manifest.failed_optional {
        println!("  {name:<20} FAILED, NOT in this backup: it cannot be read or is damaged");
        eprintln!("ERROR: {name} is not in this backup: it cannot be read or is damaged");
    }
    for name in &manifest.left_out {
        let why = if EXCLUDED_SQLITE.contains(&name.as_str()) {
            "on purpose: it holds keys"
        } else {
            "no list names it"
        };
        println!("  {name:<20} NOT in this backup ({why})");
    }
}

fn run(cli: Cli, args: &ArgMatches) -> Result<ExitCode> {
    match cli.command {
        Command::Backup {
            dest,
            data_dir,
            oxigraph_dir,
            checkpoint_dir,
            max_checkpoint_age_secs,
            keep,
            allow_empty,
        } => {
            let set_by = sources(args)?;
            let oxigraph = match checkpoint_dir {
                Some(dir) => OxigraphSource::Checkpoint {
                    dir,
                    max_age: Duration::from_secs(max_checkpoint_age_secs),
                },
                None => OxigraphSource::Store(oxigraph_dir),
            };
            let outcome = backup(&BackupRequest {
                data_dir,
                oxigraph,
                dest_root: dest,
                keep,
                allow_empty,
                set_by,
            })?;
            summarise("backed up to", &outcome.run_dir, &outcome.manifest);
            for old in &outcome.pruned {
                println!("{}", one_line(&format!("pruned {}", old.display())));
            }
            if allow_empty {
                println!("no old run removed (--allow-empty)");
            }
            warn_kept_aside(&outcome.skipped);
            if let Some(previous) = outcome.dropped_from() {
                let line = format!(
                    "WARNING: this run holds {} statements, fewer than half of the {} in the run \
                     before it, {}",
                    outcome.manifest.statements().unwrap_or_default(),
                    previous.statements,
                    previous.run_dir.display()
                );
                eprintln!("{}", one_line(&line));
            }
            let (complete, dir) = (outcome.manifest.completeness(), outcome.run_dir.display());
            if let Some(err) = outcome.prune_error {
                let line = format!(
                    "the new backup is {complete}, in {dir}, but removing old runs failed: {err}"
                );
                bail!("{}", one_line(&line));
            }
            if !outcome.manifest.failed_optional.is_empty() {
                eprintln!("visionclaw-backup: the backup is {complete}, in {dir}");
                return Ok(ExitCode::from(EXIT_WITHOUT_OPTIONAL));
            }
        }
        Command::Verify { run } => {
            let (dir, manifest) = verify(&run)?;
            warn_skipped(&run, &dir);
            summarise("verified", &dir, &manifest);
        }
        Command::Restore { run, target } => {
            let (dir, manifest) = restore(&run, &target)?;
            warn_skipped(&run, &dir);
            summarise("restored from", &dir, &manifest);
            println!("into {}", target.display());
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let matches = Cli::command().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let args = matches.subcommand().map_or(&matches, |(_, args)| args);
    match run(cli, args) {
        Ok(status) => status,
        Err(err) => {
            eprintln!("visionclaw-backup: {err:#}");
            ExitCode::FAILURE
        }
    }
}
