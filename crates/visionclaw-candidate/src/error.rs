//! Why a part of a candidate is refused.

use crate::Kind;

/// Why a question, a name or a piece of evidence was refused.
///
/// No message repeats the name of a page: a message can reach a log or a person
/// who may not see that page.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CandidateError {
    /// A code this version does not know, such as a new kind of candidate.
    #[error("unknown {what} {got:?}; this version knows {known}")]
    UnknownCode {
        /// What the code names, such as `kind of candidate`.
        what: &'static str,
        /// The code that was read, cut to 40 characters.
        got: String,
        /// The codes this version knows, separated by commas.
        known: String,
    },
    /// A name, address or token that breaks its own rule.
    #[error("not a valid {what}: {rule}")]
    InvalidText {
        /// What the text should have been.
        what: &'static str,
        /// The rule it breaks.
        rule: &'static str,
    },
    /// A digest that is not 64 lowercase hexadecimal digits.
    #[error("a SHA-256 digest is 64 lowercase hexadecimal digits")]
    InvalidDigest,
    /// The number of pages does not fit the kind.
    #[error("a `{kind}` question cannot name {got} pages")]
    PageCount {
        /// The kind of the question.
        kind: Kind,
        /// How many pages were given.
        got: usize,
    },
    /// One page is used twice where the pages must differ.
    #[error("one page is named twice where different pages are needed")]
    RepeatedPage,
    /// A conflict without a claim, or another kind with one.
    #[error("a `{0}` question has the wrong subject: only a conflict has a claim, the others have a relation")]
    WrongSubject(Kind),
    /// `unstated` where the relation is recorded or claimed, so has a name.
    #[error("a `{0}` question must name its relation")]
    RelationNotNamed(Kind),
    /// `unstated` marked as having a direction.
    #[error("the relation `unstated` has no direction, so it must be marked symmetric")]
    UnstatedDirection,
    /// A named relation whose direction is not the one that
    /// [`SYMMETRIC_RELATIONS`](crate::SYMMETRIC_RELATIONS) gives its name.
    #[error("a relation is marked symmetric exactly when it is one of the symmetric relations")]
    WrongSymmetry,
    /// Read from outside with its pages or claim in another order than the hashed one.
    #[error("the pages or the claim of the question are not in canonical order")]
    NotCanonical,
    /// A byte range that ends at or before its start.
    #[error("a byte range must end after it starts")]
    EmptyRange,
    /// A passage that names neither or both of a page and a web address, or a
    /// place without a digest.
    #[error("a passage names either a page or a url, with both a location and a digest; only a url may lack both")]
    InvalidPassage,
    /// A path without links, or with a link that does not join the one before.
    #[error("a path needs at least one link, and each link must share a page with the one before")]
    BrokenPath,
    /// A claim in words that has no words.
    #[error("the claim has no text")]
    EmptyClaim,
    /// A score or interval that is not finite, or an interval upside down.
    #[error("a score or interval must be finite, and an interval must not end below its start")]
    InvalidNumber,
}
