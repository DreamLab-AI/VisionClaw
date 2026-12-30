//! Backup, verify and restore for the VisionClaw persistent stores.
//!
//! One run writes a dated folder holding an N-Quads dump of the Oxigraph store
//! (all named graphs, so the provenance graph survives), one SQLite snapshot
//! per database taken with SQLite's online backup API, and a `manifest.json`
//! listing every artefact with its SHA-256 and, but for [`UNCOUNTED_SQLITE`],
//! its size. A run is built under a dot-prefixed `.partial` name and renamed
//! only once complete, so an interrupted run never looks like a backup;
//! later runs name what it left and do not remove it. An
//! Oxigraph store without a single statement is refused unless the caller asks
//! for it, and a run without statements never counts as one to keep.
//!
//! # Oxigraph and a running server
//!
//! Oxigraph 0.4 on RocksDB allows one read-write process, and opening it
//! read-only beside a live writer is documented as undefined behaviour. This
//! crate therefore opens a directly named store read-write: a store held by a
//! running server fails with a named error rather than being read unsafely.
//!
//! The server avoids that by checkpointing itself: [`checkpoint::write`] makes
//! a RocksDB checkpoint of its open store every few hours (see
//! `ONTOLOGY_CHECKPOINT_INTERVAL_SECS`). Use [`OxigraphSource::Checkpoint`] to
//! dump the latest complete one, read-only; the run's manifest records which
//! checkpoint it came from and when it was taken, and a checkpoint older than
//! the given maximum age is refused.
//!
//! # Examples
//!
//! ```no_run
//! use std::path::PathBuf;
//! use visionclaw_backup::{backup, BackupRequest, OxigraphSource, SetBy};
//!
//! # fn main() -> anyhow::Result<()> {
//! let request = BackupRequest {
//!     data_dir: PathBuf::from("/app/data"),
//!     oxigraph: OxigraphSource::Store(None),
//!     dest_root: PathBuf::from("/mnt/backups/visionclaw"),
//!     keep: 14,
//!     allow_empty: false,
//!     set_by: SetBy::default(),
//! };
//! let outcome = backup(&request)?;
//! println!("wrote {}", outcome.run_dir.display());
//! # Ok(())
//! # }
//! ```

pub mod checkpoint;
mod manifest;
mod oxigraph_dump;
mod regular;
mod run;
mod sqlite_snapshot;

pub use manifest::{
    Artefact, ArtefactKind, CheckpointRecord, Manifest, Source, Sources, MANIFEST_FILE,
};
pub use run::{
    backup, backup_at, latest_run, newer_without_manifest, restore, verify, BackupOutcome,
    BackupRequest, OxigraphSource, PreviousRun, SetBy, SkippedRun, EXCLUDED_SQLITE,
    OPTIONAL_SQLITE, REQUIRED_SQLITE, SMALLEST_COMPARED, UNCOUNTED_SQLITE,
};
pub use sqlite_snapshot::sqlite_content_digest;
