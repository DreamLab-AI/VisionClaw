//! Co-analysis questions in the headset (ADR-2282): what the server is asked, what the wearer may
//! see of its answers, in which words, and the mark on the nodes a question is about.
//!
//! - [`state`]: the state machine and the parsing. It cannot hold what is hidden before the
//!   wearer's own verdict: only [`state::Revealed`] can, and that is made from a reply that names
//!   such a verdict.
//! - [`wording`]: the question and its evidence as lines of text that fit the panel.
//! - [`mark`]: rings, dots and a "?" at nodes that are drawn already. Nothing is added to a graph.
//! - [`room`]: the question the wearer shows the shared room, and those that others do.
//! - `client`: the one class GDScript has, `CandidateClient`. It sends the requests itself, so the
//!   text of a reply never passes through a script.
//!
//! The types of the replies are those of `visionclaw-candidate`, which the server writes them with.

#[cfg(not(test))]
mod client;
pub mod mark;
pub mod room;
pub mod state;
#[cfg(test)]
mod tests;
pub mod wording;

#[cfg(not(test))]
pub use client::CandidateClient;
