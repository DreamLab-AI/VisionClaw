//! The backup, verify and restore operations.

use crate::manifest::{
    Artefact, ArtefactKind, CheckpointRecord, Manifest, Source, Sources, MANIFEST_FILE,
};
use crate::{checkpoint, oxigraph_dump, regular, sqlite_snapshot};
use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// SQLite databases whose absence fails a run: authored configuration, the
/// enrichment decision ledger, the KPI series and shared graphs. None can be
/// regenerated. Mirrors `REQUIRED_DBS` in `scripts/backup-sqlite.sh`.
pub const REQUIRED_SQLITE: [&str; 4] = [
    "settings.sqlite3",
    "enrichment.sqlite3",
    "kpi.sqlite3",
    "shares.sqlite3",
];

/// SQLite databases whose absence is recorded and not fatal: the server recreates
/// `liveness` on boot, and `candidates` (co-analysis verdicts, ADR-2280) is only there
/// where that feature is or was on. Mirrors `OPTIONAL_DBS` in `scripts/backup-sqlite.sh`.
pub const OPTIONAL_SQLITE: [&str; 2] = ["liveness.sqlite3", "candidates.sqlite3"];

/// SQLite databases a run leaves out on purpose and says so. The store of paired
/// headsets holds each pairing's key in plain text; a backup would spread them.
/// After a restore a headset is paired again.
pub const EXCLUDED_SQLITE: [&str; 1] = ["headset-signer.sqlite3"];

/// SQLite databases of which no size and no row count is written down. Two manifests or logs side
/// by side would tell that a candidate was erased (ADR-2280, point 9). The digests check such a
/// file as well as they check the others.
pub const UNCOUNTED_SQLITE: [&str; 1] = ["candidates.sqlite3"];

/// Name of the Oxigraph dump inside a run folder.
const OXIGRAPH_ARTEFACT: &str = "oxigraph.nq";
/// Directory name the Oxigraph store takes inside a restore target.
const OXIGRAPH_RESTORE_DIR: &str = "oxigraph";
/// Run folder names are `YYYYMMDDTHHMMSSZ`.
const STAMP_FORMAT: &str = "%Y%m%dT%H%M%SZ";
const STAMP_LEN: usize = 16;
/// Why a `.<stamp>.partial` folder is named. The tool cannot tell the two cases apart.
const UNFINISHED: &str = "unfinished: left by a run that was stopped, or still being written";

/// Where the Oxigraph part of a run comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OxigraphSource {
    /// Dump a store directly (default `<data_dir>/oxigraph`). Works only when no
    /// server holds the store; a held store fails with a named error.
    Store(Option<PathBuf>),
    /// Dump the latest complete checkpoint the server wrote into `dir` (see
    /// [`crate::checkpoint`]). Refused when it is older than `max_age`.
    Checkpoint {
        /// The server's `ONTOLOGY_CHECKPOINT_DIR`.
        dir: PathBuf,
        /// Oldest acceptable checkpoint.
        max_age: Duration,
    },
}

/// What named each source of a run, for the output and the manifest: an option, a
/// variable, or a default. It changes nothing in what is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetBy {
    /// What named [`BackupRequest::data_dir`].
    pub data_dir: String,
    /// What named [`BackupRequest::oxigraph`].
    pub oxigraph: String,
}

impl Default for SetBy {
    /// For a caller that names the folders itself.
    fn default() -> Self {
        Self {
            data_dir: "caller".to_owned(),
            oxigraph: "caller".to_owned(),
        }
    }
}

/// What to back up and where to put it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupRequest {
    /// The server's data directory, holding the SQLite files and `oxigraph/`.
    pub data_dir: PathBuf,
    /// Where the Oxigraph dump is taken from.
    pub oxigraph: OxigraphSource,
    /// Folder that receives one dated sub-folder per run.
    pub dest_root: PathBuf,
    /// Number of runs with statements to keep; at least one.
    pub keep: usize,
    /// Accept an Oxigraph store without statements. The manifest says so, and the
    /// run removes no older ones, whatever it holds.
    pub allow_empty: bool,
    /// What named the two sources.
    pub set_by: SetBy,
}

/// A finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupOutcome {
    /// The dated folder holding the run.
    pub run_dir: PathBuf,
    /// The manifest written into it.
    pub manifest: Manifest,
    /// Older runs removed by retention.
    pub pruned: Vec<PathBuf>,
    /// Folders that retention neither counted nor removed, oldest first, unfinished
    /// ones among them. Each may still be a good backup: see [`SkippedRun::reason`].
    pub skipped: Vec<SkippedRun>,
    /// The newest older run that counts as one to keep, as it was before old runs
    /// were removed: it may be among [`BackupOutcome::pruned`].
    pub previous: Option<PreviousRun>,
    /// Why removing old runs failed, if it did. The new run is published all the same.
    pub prune_error: Option<String>,
}

impl BackupOutcome {
    /// The run before this one, if this one holds fewer than half of its statements.
    ///
    /// Half is far more than a store loses in normal use between two runs, and a store
    /// that was swapped, emptied or read in part falls below it. `None` where the
    /// run before holds fewer than [`SMALLEST_COMPARED`] statements.
    #[must_use]
    pub fn dropped_from(&self) -> Option<&PreviousRun> {
        let now = self.manifest.statements()?;
        self.previous.as_ref().filter(|previous| {
            previous.statements >= SMALLEST_COMPARED && now < previous.statements.div_ceil(2)
        })
    }
}

/// A run with fewer statements is not compared with the next one: a new or trial
/// store changes by large shares of itself, and real ones hold millions.
pub const SMALLEST_COMPARED: u64 = 1000;

/// An older run that the new one is compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviousRun {
    /// The dated folder.
    pub run_dir: PathBuf,
    /// How many statements its manifest gives.
    pub statements: u64,
}

/// A run that retention passed over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedRun {
    /// The dated folder, or the `.<stamp>.partial` one of an unfinished run.
    pub run_dir: PathBuf,
    /// Why it was passed over.
    pub reason: String,
}

fn sha256_file(path: &Path) -> Result<(u64, String)> {
    let mut file = regular::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 1 << 16];
    let mut total = 0_u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total += n as u64;
    }
    Ok((total, format!("{:x}", hasher.finalize())))
}

fn sync_dir(dir: &Path) -> Result<()> {
    File::open(dir)
        .and_then(|d| d.sync_all())
        .with_context(|| format!("syncing {}", dir.display()))
}

/// `path` as it will be once its missing folders are made.
fn resolve_ahead(path: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path)?;
    for ancestor in path.ancestors() {
        if let (Ok(real), Ok(rest)) = (ancestor.canonicalize(), path.strip_prefix(ancestor)) {
            return Ok(real.join(rest));
        }
    }
    Ok(path)
}

/// Takes one backup run.
///
/// Every store is attempted and every failure reported together. If any
/// required store fails, the partial run is deleted and nothing is published.
/// An optional one that fails is left out and named in the manifest.
/// On success the run is renamed into place, then older runs beyond
/// `request.keep` are removed; a run without statements is not counted.
///
/// # Errors
///
/// Fails when `keep` is zero, the destination lies inside the data directory,
/// a required store is missing or cannot be backed up, the Oxigraph store holds
/// no statements and `allow_empty` is not set, or any file operation fails up to
/// the publishing. A failure to remove old runs is in
/// [`BackupOutcome::prune_error`], beside the run that was published.
pub fn backup(request: &BackupRequest) -> Result<BackupOutcome> {
    backup_at(request, chrono::Utc::now())
}

/// [`backup`] with an explicit clock: `now` names the run and judges how old a
/// checkpoint may be. Exists so staleness can be tested without sleeping.
///
/// # Errors
///
/// As [`backup`], and additionally when a checkpoint source is older than its
/// maximum age.
pub fn backup_at(
    request: &BackupRequest,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<BackupOutcome> {
    if request.keep == 0 {
        bail!("keep must be at least 1");
    }
    let data_dir = request
        .data_dir
        .canonicalize()
        .with_context(|| format!("data directory {}", request.data_dir.display()))?;
    let oxigraph_guard = match &request.oxigraph {
        OxigraphSource::Store(dir) => dir.clone().unwrap_or_else(|| data_dir.join("oxigraph")),
        OxigraphSource::Checkpoint { dir, .. } => dir.clone(),
    };
    let refuse_inside = |dest_root: &Path| -> Result<()> {
        for source in [&data_dir, &oxigraph_guard] {
            if let Ok(source) = source.canonicalize() {
                if dest_root.starts_with(&source) {
                    bail!(
                        "destination {} is inside {}: a backup there shares a failure domain with its source",
                        dest_root.display(),
                        source.display()
                    );
                }
            }
        }
        Ok(())
    };
    // Before the folder is made, so that a refusal leaves nothing in the source; and after, on
    // the folder there really is.
    refuse_inside(&resolve_ahead(&request.dest_root)?)?;
    fs::create_dir_all(&request.dest_root)
        .with_context(|| format!("creating {}", request.dest_root.display()))?;
    let dest_root = request.dest_root.canonicalize()?;
    refuse_inside(&dest_root)?;

    let started = now;
    let stamp = started.format(STAMP_FORMAT).to_string();
    let run_dir = dest_root.join(&stamp);
    let partial = dest_root.join(format!(".{stamp}.partial"));
    if run_dir.exists() || partial.exists() {
        bail!("a run named {stamp} already exists; wait a second and retry");
    }
    fs::create_dir(&partial)?;

    let sources = Sources {
        sqlite: Source {
            path: data_dir.display().to_string(),
            set_by: request.set_by.data_dir.clone(),
        },
        oxigraph: Source {
            path: oxigraph_guard
                .canonicalize()
                .unwrap_or(oxigraph_guard)
                .display()
                .to_string(),
            set_by: request.set_by.oxigraph.clone(),
        },
    };
    let result = write_run(&partial, &data_dir, request, sources, started);
    let manifest = match result {
        Ok(manifest) => manifest,
        Err(err) => {
            let _ = fs::remove_dir_all(&partial);
            return Err(err);
        }
    };
    fs::rename(&partial, &run_dir).with_context(|| format!("publishing {}", run_dir.display()))?;
    sync_dir(&dest_root)?;
    let keep = if request.allow_empty {
        usize::MAX // removes nothing
    } else {
        request.keep
    };
    let mut outcome = BackupOutcome {
        run_dir,
        manifest,
        pruned: Vec::new(),
        skipped: Vec::new(),
        previous: None,
        prune_error: None,
    };
    if let Err(err) = prune(&dest_root, keep, &mut outcome) {
        outcome.prune_error = Some(format!("{err:#}"));
    }
    Ok(outcome)
}

fn write_run(
    partial: &Path,
    data_dir: &Path,
    request: &BackupRequest,
    sources: Sources,
    started: chrono::DateTime<chrono::Utc>,
) -> Result<Manifest> {
    let mut artefacts = Vec::new();
    let mut absent_optional = Vec::new();
    let mut failed_optional = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    let mut oxigraph_checkpoint = None;
    match dump_oxigraph(partial, data_dir, &request.oxigraph, started) {
        Ok((artefact, _))
            if !request.allow_empty
                && matches!(artefact.kind, ArtefactKind::OxigraphNquads { quads: 0 }) =>
        {
            failures.push(format!(
                "oxigraph: {} (set by {}) holds no statements, so this would be a backup of \
                 nothing. Check that it is the right store; if it is meant to be empty, \
                 use --allow-empty",
                sources.oxigraph.path, sources.oxigraph.set_by
            ));
        }
        Ok((artefact, record)) => {
            artefacts.push(artefact);
            oxigraph_checkpoint = record;
        }
        Err(err) => failures.push(format!("oxigraph: {err:#}")),
    }

    let left_out = left_out(data_dir)?;
    let members = REQUIRED_SQLITE
        .iter()
        .map(|n| (*n, true))
        .chain(OPTIONAL_SQLITE.iter().map(|n| (*n, false)));
    for (name, required) in members {
        let source = data_dir.join(name);
        if !source.is_file() {
            if required {
                failures.push(format!(
                    "{name}: required database not found at {}",
                    source.display()
                ));
            } else {
                absent_optional.push(name.to_owned());
            }
            continue;
        }
        let target = partial.join(name);
        let counted = !UNCOUNTED_SQLITE.contains(&name);
        let outcome = sqlite_snapshot::snapshot(&source, &target).and_then(|facts| {
            let (bytes, sha256) = sha256_file(&target)?;
            Ok(Artefact {
                name: name.to_owned(),
                bytes: counted.then_some(bytes),
                sha256,
                required,
                kind: ArtefactKind::Sqlite {
                    tables: counted.then_some(facts.tables),
                    content_sha256: facts.content_sha256,
                },
            })
        });
        match outcome {
            Ok(artefact) => artefacts.push(artefact),
            Err(err) if required => failures.push(format!("{name}: {err:#}")),
            // The other stores are worth a run without it. What was written of it goes.
            Err(_) => {
                for part in ["", "-journal", "-wal", "-shm"] {
                    let part = partial.join(format!("{name}{part}"));
                    match fs::remove_file(&part) {
                        Err(e) if e.kind() != ErrorKind::NotFound => {
                            failures.push(format!("{}: {e}", part.display()));
                        }
                        _ => {}
                    }
                }
                failed_optional.push(name.to_owned());
            }
        }
    }

    if !failures.is_empty() {
        bail!(
            "backup failed, nothing published:\n  {}",
            failures.join("\n  ")
        );
    }
    artefacts.sort_by(|a, b| a.name.cmp(&b.name));
    let manifest = Manifest {
        format: Manifest::FORMAT,
        created_utc: started.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        artefacts,
        absent_optional,
        failed_optional,
        left_out,
        oxigraph_checkpoint,
        sources: Some(sources),
        allow_empty: request.allow_empty,
    };
    let path = partial.join(MANIFEST_FILE);
    fs::write(&path, serde_json::to_vec_pretty(&manifest)?)?;
    File::open(&path)?.sync_all()?;
    sync_dir(partial)?;
    Ok(manifest)
}

/// The SQLite files in `data_dir` that this run does not copy, in name order: those of
/// [`EXCLUDED_SQLITE`] that are there, and any that no list names.
fn left_out(data_dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(data_dir).with_context(|| format!("read {}", data_dir.display()))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let copied =
            REQUIRED_SQLITE.contains(&name.as_str()) || OPTIONAL_SQLITE.contains(&name.as_str());
        if name.ends_with(".sqlite3") && !copied && entry.path().is_file() {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Dumps the Oxigraph part of a run from a store or from the latest checkpoint.
fn dump_oxigraph(
    partial: &Path,
    data_dir: &Path,
    source: &OxigraphSource,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(Artefact, Option<CheckpointRecord>)> {
    let out = partial.join(OXIGRAPH_ARTEFACT);
    let (facts, record) = match source {
        OxigraphSource::Store(dir) => {
            let dir = dir.clone().unwrap_or_else(|| data_dir.join("oxigraph"));
            (
                oxigraph_dump::dump(&dir, &out, oxigraph_dump::Access::ReadWrite)?,
                None,
            )
        }
        OxigraphSource::Checkpoint { dir, max_age } => {
            let cp = checkpoint::latest(dir)?;
            checkpoint::require_fresh(&cp, now, *max_age)?;
            let facts =
                oxigraph_dump::dump(&cp.store_dir(), &out, oxigraph_dump::Access::ReadOnly)?;
            if facts.quads != cp.sidecar.triples {
                bail!(
                    "checkpoint {} holds {} quads but its sidecar says {}",
                    cp.name,
                    facts.quads,
                    cp.sidecar.triples
                );
            }
            let record = CheckpointRecord {
                name: cp.name,
                taken_utc: cp.sidecar.taken_utc,
                triples: cp.sidecar.triples,
            };
            (facts, Some(record))
        }
    };
    let artefact = Artefact {
        name: OXIGRAPH_ARTEFACT.to_owned(),
        bytes: Some(facts.bytes),
        sha256: facts.sha256,
        required: true,
        kind: ArtefactKind::OxigraphNquads { quads: facts.quads },
    };
    Ok((artefact, record))
}

/// Whether `name` is the name of a run.
fn is_stamp(name: &str) -> bool {
    name.len() == STAMP_LEN && chrono::NaiveDateTime::parse_from_str(name, STAMP_FORMAT).is_ok()
}

/// The stamp in `name`, if that is what a run is called while it is written.
fn partial_stamp(name: &str) -> Option<&str> {
    name.strip_prefix('.')?
        .strip_suffix(".partial")
        .filter(|stamp| is_stamp(stamp))
}

/// Folders under `root` that are named like an unfinished run. A link to a folder is
/// not one: the tool makes none.
fn partial_dirs(root: &Path) -> Result<Vec<PathBuf>> {
    let mut unfinished = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("reading {}", root.display()))? {
        let entry = entry?;
        if partial_stamp(&entry.file_name().to_string_lossy()).is_some()
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            unfinished.push(entry.path());
        }
    }
    Ok(unfinished)
}

/// Folders under `root` that are named like a run, oldest first.
fn stamped_dirs(root: &Path) -> Result<Vec<PathBuf>> {
    let mut runs = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("reading {}", root.display()))? {
        let entry = entry?;
        if is_stamp(&entry.file_name().to_string_lossy()) && entry.path().is_dir() {
            runs.push(entry.path());
        }
    }
    runs.sort();
    Ok(runs)
}

/// Complete runs under `root`, oldest first. `.partial` folders and folders
/// without a manifest are not runs.
fn list_runs(root: &Path) -> Result<Vec<PathBuf>> {
    let mut runs = stamped_dirs(root)?;
    runs.retain(|run| run.join(MANIFEST_FILE).is_file());
    Ok(runs)
}

/// Folders beside `run` that are named like a later run and have no manifest, or
/// something other than a file in its place. A command that was given the folder of
/// all runs passed over them.
///
/// # Errors
///
/// Fails when the folder that holds `run` cannot be read.
pub fn newer_without_manifest(run: &Path) -> Result<Vec<PathBuf>> {
    let mut newer = match run.parent() {
        Some(root) => stamped_dirs(root)?,
        None => Vec::new(),
    };
    newer.retain(|other| {
        other.file_name() > run.file_name() && !other.join(MANIFEST_FILE).is_file()
    });
    Ok(newer)
}

/// Reads a run's manifest, of a version this tool knows.
fn read_manifest(run: &Path) -> Result<Manifest> {
    let path = run.join(MANIFEST_FILE);
    let bytes =
        regular::read_small(&path).with_context(|| format!("reading {}", path.display()))?;
    let manifest: Manifest = serde_json::from_slice(&bytes)
        .with_context(|| format!("parsing manifest in {}", run.display()))?;
    if manifest.format != Manifest::FORMAT {
        bail!("unsupported manifest format {}", manifest.format);
    }
    Ok(manifest)
}

/// Fails unless every file that `manifest` lists is in `run`, with the size it
/// gives. Where it gives none, the file only has to be there. No digest is
/// computed: that is for [`verify`].
fn check_files(run: &Path, manifest: &Manifest) -> Result<()> {
    for artefact in &manifest.artefacts {
        let name = &artefact.name;
        match fs::metadata(artefact_path(run, artefact)?) {
            Ok(file) if !file.is_file() => bail!("{name:?} is not a file"),
            Ok(file) if artefact.bytes.is_some_and(|bytes| bytes != file.len()) => {
                bail!("{name:?} is not of the size in the manifest")
            }
            Ok(_) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => bail!("{name:?} is missing"),
            Err(err) => bail!("{name:?} cannot be read: {err}"),
        }
    }
    Ok(())
}

/// The number of statements in `run`, or why it does not count as a run to keep.
/// `made` is the run just published.
fn countable(run: &Path, made: &Path) -> Result<u64> {
    if run > made {
        bail!("dated later than the new run (another backup at the same time, or a wrong clock)");
    }
    if matches!(run.join(MANIFEST_FILE).try_exists(), Ok(false)) {
        bail!("no {MANIFEST_FILE}");
    }
    let manifest = read_manifest(run).context("manifest unreadable")?;
    check_files(run, &manifest)?;
    manifest
        .statements()
        .ok_or_else(|| anyhow!("its manifest lists no Oxigraph dump"))
}

/// Removes the runs older than the newest `keep` that hold statements, and tells
/// `outcome` which, which it passed over, each oldest first, and which run came
/// before the new one, also if it then fails to remove one. A run without
/// statements does not count towards `keep`, so it cannot push out one that has
/// them. A run that is not whole, or whose manifest cannot be read or does not
/// tell, does not count either and is never removed, but passed over. The same
/// holds for a run dated later than the one just published: after a clock
/// that was wrong, such runs would push out the new one and the good ones before
/// it. A `.<stamp>.partial` folder, which another process may be writing, is passed over
/// too, without a look inside. The new run has none any more: it is published.
fn prune(root: &Path, keep: usize, outcome: &mut BackupOutcome) -> Result<()> {
    let mut with_statements = 0;
    let mut doomed = Vec::new();
    for run in stamped_dirs(root)?.into_iter().rev() {
        let counted = countable(&run, &outcome.run_dir);
        if let Ok(statements @ 1..) = counted {
            if outcome.previous.is_none() && run != outcome.run_dir {
                outcome.previous = Some(PreviousRun {
                    run_dir: run.clone(),
                    statements,
                });
            }
        }
        match counted {
            Ok(_) if with_statements >= keep => doomed.push(run),
            Ok(0) => {}
            Ok(_) => with_statements += 1,
            // Another process may have removed it since the folder was listed.
            Err(_) if matches!(run.try_exists(), Ok(false)) => {}
            Err(reason) => outcome.skipped.push(SkippedRun {
                run_dir: run,
                reason: format!("{reason:#}"),
            }),
        }
    }
    for run_dir in partial_dirs(root)? {
        outcome.skipped.push(SkippedRun {
            run_dir,
            reason: UNFINISHED.to_owned(),
        });
    }
    doomed.reverse();
    outcome.skipped.sort_by_cached_key(|skipped| {
        let name = skipped.run_dir.file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned();
        partial_stamp(&name).map(str::to_owned).unwrap_or(name)
    });
    for run in doomed {
        fs::remove_dir_all(&run).with_context(|| format!("pruning {}", run.display()))?;
        outcome.pruned.push(run);
    }
    Ok(())
}

/// The newest complete run under `root`.
///
/// # Errors
///
/// Fails when `root` cannot be read or holds no complete run.
pub fn latest_run(root: &Path) -> Result<PathBuf> {
    list_runs(root)?
        .pop()
        .ok_or_else(|| anyhow!("no complete backup run under {}", root.display()))
}

fn resolve_run(path: &Path) -> Result<PathBuf> {
    // A manifest that is something other than a file is for `read_manifest` to refuse.
    if path.join(MANIFEST_FILE).exists() {
        Ok(path.to_path_buf())
    } else {
        latest_run(path)
    }
}

fn artefact_path(run: &Path, artefact: &Artefact) -> Result<PathBuf> {
    let name = Path::new(&artefact.name);
    if name.file_name().map(Path::new) != Some(name) {
        bail!(
            "manifest names {:?}, which is not a plain file name",
            artefact.name
        );
    }
    Ok(run.join(name))
}

/// Checks a run against its manifest: every artefact present with the recorded
/// size and SHA-256, and no unlisted file. `run` may be a run folder or a
/// backup root, in which case the newest complete run is checked.
///
/// # Errors
///
/// Fails on a missing or unreadable manifest, a missing, resized, altered or
/// unlisted file, or an unsupported manifest version.
pub fn verify(run: &Path) -> Result<(PathBuf, Manifest)> {
    let run = resolve_run(run)?;
    let manifest = read_manifest(&run)?;
    let mut problems = Vec::new();
    for artefact in &manifest.artefacts {
        let path = artefact_path(&run, artefact)?;
        match sha256_file(&path) {
            Err(err) => problems.push(match err.downcast_ref::<std::io::Error>() {
                Some(err) if err.kind() != ErrorKind::NotFound => {
                    format!("{}: {err}", artefact.name)
                }
                _ => format!("{}: missing", artefact.name),
            }),
            Ok((bytes, _)) if artefact.bytes.is_some_and(|b| b != bytes) => {
                problems.push(format!(
                    "{}: {bytes} bytes, manifest says {}",
                    artefact.name,
                    artefact.bytes.unwrap_or_default()
                ));
            }
            Ok((_, sha)) if sha != artefact.sha256 => {
                problems.push(format!(
                    "{}: SHA-256 differs from the manifest",
                    artefact.name
                ));
            }
            Ok(_) => {}
        }
    }
    for entry in fs::read_dir(&run)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name != MANIFEST_FILE && !manifest.artefacts.iter().any(|a| a.name == name) {
            problems.push(format!("{name}: present but not in the manifest"));
        }
    }
    if !problems.is_empty() {
        bail!(
            "{} failed verification:\n  {}",
            run.display(),
            problems.join("\n  ")
        );
    }
    Ok((run, manifest))
}

/// Rebuilds the stores of a run into an empty `target` directory: the Oxigraph
/// store as `target/oxigraph` and each SQLite database under its own name.
/// The run is verified first, and each restored store is checked against the
/// manifest (quad count; integrity, row counts and content digest).
///
/// # Errors
///
/// Fails if the run does not verify, `target` exists and is not empty, or a
/// restored store disagrees with the manifest. On failure anything written
/// into `target` is removed again.
pub fn restore(run: &Path, target: &Path) -> Result<(PathBuf, Manifest)> {
    let (run, manifest) = verify(run)?;
    if target.exists() {
        if !target.is_dir() || fs::read_dir(target)?.next().is_some() {
            bail!(
                "restore target {} is not an empty directory",
                target.display()
            );
        }
    } else {
        fs::create_dir_all(target)?;
    }
    if let Err(err) = restore_into(&run, &manifest, target) {
        if let Ok(entries) = fs::read_dir(target) {
            for entry in entries.flatten() {
                let path = entry.path();
                let _ = if path.is_dir() {
                    fs::remove_dir_all(path)
                } else {
                    fs::remove_file(path)
                };
            }
        }
        return Err(err);
    }
    Ok((run, manifest))
}

fn restore_into(run: &Path, manifest: &Manifest, target: &Path) -> Result<()> {
    for artefact in &manifest.artefacts {
        let source = artefact_path(run, artefact)?;
        match &artefact.kind {
            ArtefactKind::OxigraphNquads { quads } => {
                let loaded = oxigraph_dump::load(&source, &target.join(OXIGRAPH_RESTORE_DIR))?;
                if loaded != *quads {
                    bail!("restored Oxigraph holds {loaded} quads, manifest says {quads}");
                }
            }
            ArtefactKind::Sqlite {
                tables,
                content_sha256,
            } => {
                let restored = target.join(&artefact.name);
                regular::copy(&source, &restored)
                    .with_context(|| format!("copying {}", source.display()))?;
                sqlite_snapshot::check_restored(&restored, tables.as_ref(), content_sha256)?;
            }
        }
    }
    Ok(())
}
