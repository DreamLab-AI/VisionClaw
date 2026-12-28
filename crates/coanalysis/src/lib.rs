//! Read-only census of the sovereign corpus for co-analysis (ADR-2276 point 1,
//! ADR-2278 point 2).
//!
//! * [`corpus`] loads the public knowledge pages through `vault-core` into a
//!   deterministic graph that later analyses build on.
//! * [`names`] folds names as the corpus repository's collision lint does.
//! * [`census`] describes the graph. It claims no discovery and computes no
//!   link-prediction score, ranking or shuffle.
//! * [`communities`] is a seeded Louvain partition.
//! * [`inferred`] is the only part that uses `crates/vault`.
//! * [`report`] renders the counts as Markdown.
//!
//! Three modules carry the statistics of `PROTOCOL-DRAFT.md`. They take plain
//! indices and scores, read no file and know nothing of [`corpus`]:
//!
//! * [`seeds`] gives each purpose its own generator.
//! * [`stats`] has the AUC, the page bootstrap, the top-K share and the labels.
//! * [`shuffle`] has the link shuffles, their mixing rule and the comparison
//!   with the real graph.
//!
//! Two more are as free of the corpus:
//!
//! * [`methods`] has the simple methods of section 6.
//! * [`gapclf`] has the gap classifier of section 7.2.
//!
//! Nothing here writes to the corpus.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod census;
pub mod communities;
pub mod corpus;
pub mod gapclf;
pub mod inferred;
pub mod methods;
pub mod names;
pub mod report;
pub mod seeds;
pub mod shuffle;
pub mod stats;

/// SHA-256 over this crate's sources and `vault-core`'s, taken at build time.
pub const SOURCE_DIGEST: &str = env!("COANALYSIS_SOURCE_DIGEST");

/// Lowercase hexadecimal of `bytes`.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
