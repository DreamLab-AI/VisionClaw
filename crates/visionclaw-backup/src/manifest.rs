//! The manifest written beside every run.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// File name of the manifest inside a run folder.
pub const MANIFEST_FILE: &str = "manifest.json";

/// What an artefact holds and how to check it after a restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ArtefactKind {
    /// An N-Quads dump of the whole Oxigraph dataset.
    OxigraphNquads {
        /// Number of quads in the dump.
        quads: u64,
    },
    /// A SQLite online-backup snapshot.
    Sqlite {
        /// Row count per user table at snapshot time. `None` for a store of
        /// [`crate::UNCOUNTED_SQLITE`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tables: Option<BTreeMap<String, u64>>,
        /// Digest over every row of every table (see [`crate::sqlite_content_digest`]).
        content_sha256: String,
    },
}

/// One file in a run, with the size and digest `verify` checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artefact {
    /// File name inside the run folder.
    pub name: String,
    /// Size in bytes. `None` for a store of [`crate::UNCOUNTED_SQLITE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Lower-case hex SHA-256 of the file.
    pub sha256: String,
    /// Whether a missing store of this name fails the run.
    pub required: bool,
    /// Content facts used to check a restore.
    #[serde(flatten)]
    pub kind: ArtefactKind,
}

/// The server checkpoint an Oxigraph artefact was taken from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointRecord {
    /// Checkpoint folder name, `checkpoint-<stamp>`.
    pub name: String,
    /// When the server took the checkpoint, RFC 3339 UTC.
    pub taken_utc: String,
    /// Quad count the checkpoint's sidecar recorded.
    pub triples: u64,
}

/// Everything a reader needs to check or restore a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Manifest schema version.
    pub format: u32,
    /// UTC time the run started, RFC 3339.
    pub created_utc: String,
    /// Artefacts in the run, in name order.
    pub artefacts: Vec<Artefact>,
    /// Optional stores that were not present and so were skipped.
    pub absent_optional: Vec<String>,
    /// Optional stores that were there and could not be copied, or whose copy is damaged. The run
    /// has the other stores and not these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_optional: Vec<String>,
    /// SQLite databases that were there and are not in the run: left out on purpose
    /// ([`crate::EXCLUDED_SQLITE`]) or unknown to it. Empty in runs that predate it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// Set when the Oxigraph artefact was dumped from a server checkpoint
    /// rather than directly from a store; absent in runs that predate it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oxigraph_checkpoint: Option<CheckpointRecord>,
}

impl Manifest {
    /// Current manifest schema version.
    pub const FORMAT: u32 = 1;
}
