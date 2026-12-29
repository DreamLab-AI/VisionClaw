//! Which people in a presence room may be told that a co-analysis question is open (ADR-2282,
//! point 7).
//!
//! The room asks this before it passes on an identifier, and passes it on only if the answer names
//! both the person who has the question open and the one to be told. The rule itself is that of the
//! candidate routes (`candidate_handler`), so nobody is told of a question that the route would
//! not give them. Whatever is not in an answer is hidden, without a sign.

use std::collections::{BTreeSet, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// What a room wants to know: these questions, for the keys that people here signed in with. A
/// key is lower-case hex, and may be a headset's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestionLook {
    /// Who shows which question: the key, and the identifier as they sent it.
    pub shown: BTreeSet<(String, String)>,
    /// Everybody here.
    pub keys: BTreeSet<String>,
}

/// Who may see which question now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestionAccess(HashSet<(String, String)>);

impl QuestionAccess {
    /// The person behind `key` may see `question`.
    pub fn allow(&mut self, key: &str, question: &str) {
        self.0.insert((key.to_owned(), question.to_owned()));
    }

    /// Whether they may.
    #[must_use]
    pub fn may_see(&self, key: &str, question: &str) -> bool {
        // Two short strings, for the few pairs of a room five times a second.
        self.0.contains(&(key.to_owned(), question.to_owned()))
    }

    /// Hide every question from everybody.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Who may be told about a question.
pub trait QuestionSight: Send + Sync {
    /// Look now. A source that cannot answer allows nothing.
    ///
    /// The room polls this on the thread that sends everybody's poses, so whatever takes longer than
    /// a pose may wait is done elsewhere, on the blocking pool. Nor may it write a line to the log
    /// that is not there without a question: it would tell that somebody shows one.
    fn look(
        self: Arc<Self>,
        asked: QuestionLook,
    ) -> Pin<Box<dyn Future<Output = QuestionAccess> + Send>>;
}
