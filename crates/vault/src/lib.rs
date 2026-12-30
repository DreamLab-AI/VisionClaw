//! `vault` — the single door onto the sovereign corpus.
//!
//! The CLI validates, proposes against and builds the Obsidian ontology
//! corpus. Agents use this CLI; humans use Obsidian.
//!
//! | subcommand | what it does |
//! |---|---|
//! | `validate` | OKF v0.2 conformance, vocabulary agreement, link integrity, the public gate, and the obsolete-format rejection checks |
//! | `propose` | a contract-C4 `PatchProposal`, Whelk and `conflicts` as blockers, posted as a forum 31402 |
//! | `panel publish` | the `ontology-governance` 31400 the proposals are routed to, signed by the proposing key |
//! | `gate` / `conflicts` | the autonomous continuation gate and the semantic conflict detector |
//! | `build` | pages to one generation: asserted and inferred TTL, the scaffold / prose / search indexes, the page API, the OKF bundle, the JSON-LD context and the generation stamp |
//! | `repair fences` / `repair bodies` | close unmatched code fences; rewrite Logseq outliner bodies as Obsidian markdown |
//!
//! The graph and mutation verbs — `find`, `retrieve`, `tree`, `edit`, `create`
//! and `apply` — moved to the `ontomark` CLI (ADR-OM-005; ontomark
//! `docs/DEPRECATION.md` §2.1, rows VC-29/VC-30) and are no longer here.
//!
//! # Layers
//!
//! Parsing, the vocabulary model, the OKF types and the promotion state
//! machine live in [`vault_core`], which `VisionClaw`'s ingest also links, so
//! the corpus is parsed by one implementation. This crate adds the
//! projections: [`model`] turns pages into ontology records, [`projection`]
//! applies the public build boundary, [`closure`] and [`whelk`] compute the two
//! closures, and [`build`] emits the bundle.
//!
//! # Example
//!
//! ```no_run
//! use vault::build;
//! use vault_core::vocabulary::Vocabulary;
//!
//! # fn main() -> anyhow::Result<()> {
//! let (_, vocab) = Vocabulary::discover("/srv/visionGraph")?;
//! let options = build::Options {
//!     vault_root: "/srv/visionGraph/knowledge".into(),
//!     out: "/srv/visionGraph/www".into(),
//!     repo_root: "/srv/visionGraph".into(),
//!     with_rvdb: false,
//!     with_markdown_mirror: false,
//!     // Also stage `working/`'s `public: true` pages under `publish/`.
//!     with_working_publish: true,
//!     // `None` keeps `publish/` inside the bundle.
//!     publish_out: None,
//!     embed_endpoint: build::rvdb::DEFAULT_ENDPOINT.into(),
//!     stale_after: None,
//! };
//! let report = build::run(&options, &vocab)?;
//! println!("{} classes in {}", report.class_count, report.generation.id);
//! for (vault, counts) in &report.published {
//!     println!("published {vault}: {}", counts.published);
//! }
//! # Ok(())
//! # }
//! ```

#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]

pub mod address;
pub mod bodies;
pub mod build;
pub mod certificate;
pub mod closure;
pub mod conflicts;
mod diff;
pub mod gaps;
pub mod gate;
#[cfg(feature = "jev")]
pub mod jev_rank;
pub mod model;
pub mod nostr;
pub mod projection;
pub mod propose;
pub mod repair;
pub mod validate;
pub mod whelk;

pub use model::{ClassRecord, Corpus};
// `vault apply` (the server library) makes the same check before it writes, so
// the rule is `vault-core`'s.
pub use vault_core::{history, verify};
