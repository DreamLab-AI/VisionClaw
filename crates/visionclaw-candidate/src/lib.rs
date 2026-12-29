//! Co-analysis candidates (ADR-2275, ADR-2280, ADR-2281): one definition for
//! the server, the offline runs and the headset client.
//!
//! A **candidate** is a question about what the graph may be missing. It is
//! never a fact, a node or a link.
//!
//! - [`Question`]: what is asked, and the bytes whose SHA-256 identifies it.
//! - [`Evidence`]: paths, passages and notes for and against, with no text of
//!   any page in it.
//! - [`Bundle`]: the file an offline run writes and an administrator loads.
//! - [`CandidateBlind`] and [`CandidateRevealed`]: what a person sees before
//!   and after their own verdict. [`BLIND_REPLY_KEYS`] lists the first's keys.
//!
//! # The identifier
//!
//! [`Question::digest`] is the SHA-256 of [`Question::canonical_bytes`]. This
//! crate does not mint: the server passes those bytes to `candidate()` in
//! `visionclaw-domain`, which gives
//! `urn:visionclaw:candidate:sha256-12-<12 hex digits>`.
//!
//! ```
//! use visionclaw_candidate::{PageName, Question, Relation};
//!
//! let kettle = PageName::new("Kettle")?;
//! let teapot = PageName::new("Teapot")?;
//! let asked = Question::missing_link(teapot.clone(), kettle.clone(), Relation::Unstated)?;
//! // Without a direction the order of the ends does not matter.
//! assert_eq!(asked, Question::missing_link(kettle, teapot, Relation::Unstated)?);
//! assert_eq!(asked.digest().short().len(), 12);
//! # Ok::<(), visionclaw_candidate::CandidateError>(())
//! ```
//!
//! # Direction
//!
//! Which relations have none is not the choice of a method or a file:
//! [`SYMMETRIC_RELATIONS`] lists them and [`Relation::named`] applies the list.
//!
//! # Reading
//!
//! Unknown fields are ignored, so that an older client can read a newer
//! server. An unknown kind, verdict or other code is refused with an error that
//! names it: a question that is only half understood must not be shown. A
//! [`Bundle`] that cannot be read is told by line and column alone.
//!
//! # No free text
//!
//! What a method wants to say is a code ([`CounterCode`], [`DisproofCode`]) with names
//! of pages. The only text of a page is in [`PassageState::Shown`], which the
//! server fills in from the present corpus.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod bundle;
mod codes;
mod digest;
mod error;
mod evidence;
mod names;
mod question;
mod reply;

pub use bundle::{
    Bundle, BundleCandidate, BundleError, Comparison, Finding, MethodRef, PageDigest, RunHeader,
    SimplestMethod, Unreadable, UnreadableClass, BUNDLE_SCHEMA,
};
pub use codes::{
    ConflictCode, CounterCode, DisproofCode, Kind, MissingCode, Novelty, PassageNotShown,
    QuestionCode, RefusalCode, RoomCode, SimplestUnnamed, Verdict, SYNTHETIC_LABEL,
};
pub use digest::Sha256Digest;
pub use error::CandidateError;
pub use evidence::{
    ByteRange, CounterNote, DisproofNote, Evidence, Excerpt, PassageRef, Path, RecordedLink,
};
pub use names::{CandidateId, PageName, PublicKey, RelationName, Token, WebUrl};
pub use question::{Claim, Question, Relation, Subject, CANONICAL_PREFIX, SYMMETRIC_RELATIONS};
pub use reply::{
    key_paths, CandidateBlind, CandidateList, CandidateListItem, CandidateReply, CandidateRevealed,
    FindingView, PageTitle, PassageState, PassageView, ProposalDraft, Refusal, VerdictConflict,
    VerdictRequest, VerdictView, BLIND_REPLY_KEYS, BLIND_REPLY_KEY_PATHS, LIST_ITEM_KEYS,
    LIST_REPLY_KEYS, REVEALED_ONLY_KEYS,
};
