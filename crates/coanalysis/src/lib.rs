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
//! Three modules carry the statistics of `PROTOCOL.md`. They take plain
//! indices and scores, read no file and know nothing of [`corpus`]:
//!
//! * [`seeds`] gives each purpose its own generator.
//! * [`stats`] has the AUC, the page bootstrap, the top-K share and the labels.
//! * [`shuffle`] has the link shuffles, their mixing rule and the comparison
//!   with the real graph.
//!
//! Six modules build the pairs of the hidden-link test (`PROTOCOL.md` sections
//! 3 to 5 and 7), in this order, and compute no method score:
//!
//! * [`text`] splits bodies into units and finds which unit names which page.
//! * [`eligible`] has the graph `Γ`, the exclusions and the derivability search.
//! * [`matching`] builds an unlinked pair for each linked one.
//! * [`view`] is all that a method may see of one item.
//! * [`balance`] and [`residue`] are the leak checks 7.1 and 7.3.
//!
//! Two more are as free of the corpus:
//!
//! * [`methods`] has the simple methods of section 6.
//! * [`gapclf`] has the gap classifier of section 7.2.
//!
//! Five more turn these parts into the registered run:
//!
//! * [`gaps`] describes the gaps of real items to the classifier.
//! * [`leaks`] runs all of section 7, with its plants.
//! * [`scores`] scores the items and draws labels, marks and secondary results.
//! * [`linksonly`] has sections 8.3 and 8.4.
//! * [`run`] puts the stages in order, and lets them happen once (section 12).
//!
//! [`bundle`] is apart from the run: it writes the candidate bundle that the
//! server loads (ADR-2280), with a simple method or a rule for each kind.
//!
//! [`screen`] is the kit of a directional screen of missing links by language models,
//! under rules of its own (`PROTOCOL-MODEL-SCREEN.md`). It changes nothing of the
//! registered run.
//!
//! [`fusion`] is the kit of a test of one fused ranking against its parts, on lists as
//! they are served (`PROTOCOL-FUSION.md`, a draft). It has its own rules and log too.
//!
//! Nothing here writes to the corpus.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod balance;
pub mod bundle;
pub mod census;
pub mod communities;
pub mod corpus;
pub mod eligible;
pub mod fusion;
pub mod gapclf;
pub mod gaps;
pub mod inferred;
pub mod leaks;
pub mod linksonly;
pub mod matching;
pub mod methods;
pub mod names;
pub mod report;
pub mod residue;
pub mod run;
pub mod scores;
pub mod screen;
pub mod seeds;
pub mod shuffle;
pub mod stats;
pub mod synth;
pub mod text;
pub mod view;

/// SHA-256 over this crate's sources and `vault-core`'s, taken at build time.
pub const SOURCE_DIGEST: &str = env!("COANALYSIS_SOURCE_DIGEST");

/// Lowercase hexadecimal of `bytes`.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
