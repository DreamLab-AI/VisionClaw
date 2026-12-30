//! Which links appear in the next release? See `PROTOCOL.md`.
//!
//! Four steps, each a command of its own: [`cases`] reads both releases and writes
//! questions and a key; [`meaning`] embeds the older release's texts; [`score`] reads the
//! older release and the questions; [`report`] reads the scores and the key.

pub mod cases;
pub mod meaning;
pub mod release;
pub mod report;
pub mod score;
pub mod seeds;
