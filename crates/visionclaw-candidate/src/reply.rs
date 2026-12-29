//! What the server answers: a list, and one candidate before and after the
//! caller's own verdict (ADR-2281).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    CandidateId, ConflictCode, CounterNote, DisproofNote, Evidence, Finding, MethodRef,
    MissingCode, PageName, PassageNotShown, PassageRef, Path, PublicKey, Question, QuestionCode,
    RefusalCode, Sha256Digest, Token, Unreadable, Verdict,
};

/// The keys at the top of a blind reply as it is sent: all of them, always.
pub const BLIND_REPLY_KEYS: &[&str] = &[
    "view",
    "id",
    "basis",
    "synthetic",
    "question",
    "wording",
    "pages",
    "paths",
    "passagesFor",
    "passagesAgainst",
    "counter",
    "disproof",
    "missing",
];

/// Every key that may occur anywhere in a blind reply, as [`key_paths`] writes
/// them. Some occur only for some questions and passages. A key outside this
/// list is a leak.
pub const BLIND_REPLY_KEY_PATHS: &[&str] = &[
    "view",
    "id",
    "basis",
    "synthetic",
    "question",
    "question.kind",
    "question.pages",
    "question.relation",
    "question.relation.name",
    "question.relation.symmetric",
    "question.claim",
    "question.claim.form",
    "question.claim.subject",
    "question.claim.relation",
    "question.claim.relation.name",
    "question.claim.relation.symmetric",
    "question.claim.object",
    "question.claim.digest",
    "wording",
    "pages",
    "pages[].page",
    "pages[].title",
    "paths",
    "paths[][].from",
    "paths[][].relation",
    "paths[][].to",
    "passagesFor",
    "passagesFor[].reference",
    "passagesFor[].reference.page",
    "passagesFor[].reference.url",
    "passagesFor[].reference.location",
    "passagesFor[].reference.location.start",
    "passagesFor[].reference.location.end",
    "passagesFor[].reference.contentDigest",
    "passagesFor[].state",
    "passagesFor[].state.status",
    "passagesFor[].state.text",
    "passagesAgainst",
    "passagesAgainst[].reference",
    "passagesAgainst[].reference.page",
    "passagesAgainst[].reference.url",
    "passagesAgainst[].reference.location",
    "passagesAgainst[].reference.location.start",
    "passagesAgainst[].reference.location.end",
    "passagesAgainst[].reference.contentDigest",
    "passagesAgainst[].state",
    "passagesAgainst[].state.status",
    "passagesAgainst[].state.text",
    "counter",
    "counter[].code",
    "counter[].pages",
    "disproof",
    "disproof[].code",
    "disproof[].pages",
    "missing",
];

/// The keys that a revealed reply has beside those of [`BLIND_REPLY_KEYS`].
pub const REVEALED_ONLY_KEYS: &[&str] = &["findings", "verdicts", "verdictRemoved"];

/// The keys of the list reply. There is no total.
pub const LIST_REPLY_KEYS: &[&str] = &["items", "more"];

/// The keys of one entry of the list reply.
pub const LIST_ITEM_KEYS: &[&str] = &["id", "synthetic", "question", "wording", "pages"];

/// Every key in `value` with the way to it: `a.b` for a key in an object,
/// `a[].b` for one in the objects of a list. For tests that compare a reply
/// with [`BLIND_REPLY_KEY_PATHS`].
///
/// ```
/// use visionclaw_candidate::key_paths;
///
/// let value = serde_json::json!({"a": [{"b": 1}], "c": null});
/// assert_eq!(key_paths(&value).into_iter().collect::<Vec<_>>(), ["a", "a[].b", "c"]);
/// ```
#[must_use]
pub fn key_paths(value: &Value) -> BTreeSet<String> {
    fn walk(value: &Value, at: &str, out: &mut BTreeSet<String>) {
        match value {
            Value::Object(fields) => {
                for (key, inner) in fields {
                    let path = if at.is_empty() {
                        key.clone()
                    } else {
                        format!("{at}.{key}")
                    };
                    walk(inner, &path, out);
                    out.insert(path);
                }
            }
            Value::Array(items) => {
                let path = format!("{at}[]");
                items.iter().for_each(|item| walk(item, &path, out));
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    walk(value, "", &mut out);
    out
}

/// A page and the title it has now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageTitle {
    /// The page.
    pub page: PageName,
    /// Its title in the present corpus.
    pub title: String,
}

/// What became of a passage when the server looked for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum PassageState {
    /// The page still has it.
    Shown {
        /// The passage, from the present corpus.
        text: String,
    },
    /// The page has changed since the run, so the passage is not shown.
    PageChanged,
    /// A web address that the run held a copy of. The server has no copy.
    CopyWithRun,
    /// A web address that nobody checked.
    NotChecked,
}

impl PassageState {
    /// The code to word it by, or `None` if the passage is shown.
    #[must_use]
    pub fn not_shown(&self) -> Option<PassageNotShown> {
        match self {
            Self::Shown { .. } => None,
            Self::PageChanged => Some(PassageNotShown::PageChanged),
            Self::CopyWithRun => Some(PassageNotShown::CopyWithRun),
            Self::NotChecked => Some(PassageNotShown::NotChecked),
        }
    }
}

/// A passage in a reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassageView {
    /// Where it is.
    pub reference: PassageRef,
    /// What the server found there.
    pub state: PassageState,
}

/// A candidate as someone sees it who has not given a verdict yet.
///
/// It has no field for the method, scores, the opinions of agents, other
/// people's verdicts or the fact that there are any. The server sends it inside
/// [`CandidateReply`], which adds `view`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateBlind {
    /// Its identifier.
    pub id: CandidateId,
    /// The digest over every page and passage digest of the evidence. A verdict
    /// sends it back ([`VerdictRequest::basis`]), so that nobody judges evidence
    /// that a newer run has replaced meanwhile.
    pub basis: Sha256Digest,
    /// Whether the run read a made-up corpus.
    pub synthetic: bool,
    /// What is asked, with its kind and pages.
    pub question: Question,
    /// How to word it.
    pub wording: QuestionCode,
    /// Every page that is named anywhere in the reply, with its title.
    pub pages: Vec<PageTitle>,
    /// Paths of recorded links that led to it.
    pub paths: Vec<Path>,
    /// Passages for it.
    pub passages_for: Vec<PassageView>,
    /// Passages against it.
    pub passages_against: Vec<PassageView>,
    /// Other evidence against it.
    pub counter: Vec<CounterNote>,
    /// What would disprove it.
    pub disproof: Vec<DisproofNote>,
    /// Which parts are missing.
    pub missing: Vec<MissingCode>,
}

impl CandidateBlind {
    /// Puts a blind reply together. There is no parameter through which a
    /// finding or a verdict could get in.
    ///
    /// `title` gives the present title of a page. `read` gives the passage of a
    /// page if the page is unchanged, and `None` if not; it is not asked about
    /// web addresses. The caller has checked before that every one of
    /// [`Evidence::named_pages`] may be shown.
    #[must_use]
    pub fn new(
        id: CandidateId,
        basis: Sha256Digest,
        synthetic: bool,
        question: Question,
        evidence: Evidence,
        title: impl Fn(&PageName) -> String,
        read: impl Fn(&PageName, &crate::Excerpt) -> Option<String>,
    ) -> Self {
        let missing = evidence.missing();
        let pages = evidence
            .named_pages(&question)
            .into_iter()
            .map(|page| PageTitle {
                title: title(&page),
                page,
            })
            .collect();
        let view = |reference: PassageRef| {
            let state = match &reference {
                PassageRef::Page { page, excerpt } => match read(page, excerpt) {
                    Some(text) => PassageState::Shown { text },
                    None => PassageState::PageChanged,
                },
                PassageRef::Url {
                    excerpt: Some(_), ..
                } => PassageState::CopyWithRun,
                PassageRef::Url { excerpt: None, .. } => PassageState::NotChecked,
            };
            PassageView { reference, state }
        };
        Self {
            id,
            basis,
            synthetic,
            wording: question.code(),
            question,
            pages,
            paths: evidence.paths,
            passages_for: evidence.passages_for.into_iter().map(view).collect(),
            passages_against: evidence.passages_against.into_iter().map(view).collect(),
            counter: evidence.counter,
            disproof: evidence.disproof,
            missing,
        }
    }
}

/// What one run's method said about a candidate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindingView {
    /// The method.
    pub method: MethodRef,
    /// The corpus generation it read.
    pub generation: Token,
    /// What it said.
    pub finding: Finding,
}

/// One person's verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerdictView {
    /// Who gave it.
    pub author: PublicKey,
    /// Whether that is the caller. A client cannot tell by the key alone: a
    /// paired headset signs with another one.
    pub own: bool,
    /// What they said.
    pub verdict: Verdict,
    /// `false` for the blind one, `true` for a later one.
    pub revision: bool,
    /// Whether it was given in a shared room. Which room is not kept.
    pub in_room: bool,
    /// Whether a page or passage has changed since.
    pub stale: bool,
    /// The corpus generation it was given on.
    pub generation: Token,
    /// When, in seconds since 1970 (UTC).
    pub given_at: u64,
}

/// A candidate as someone sees it who has given a verdict: the blind view and
/// what it left out. In JSON the keys of both stand side by side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateRevealed {
    /// What was visible before.
    #[serde(flatten)]
    pub candidate: CandidateBlind,
    /// What each run's method said.
    pub findings: Vec<FindingView>,
    /// Everybody's verdicts, the caller's own included.
    pub verdicts: Vec<VerdictView>,
    /// Whether a verdict was removed at its author's request. Neither whose, nor
    /// when, nor how many: where few have judged, a number would tell who.
    pub verdict_removed: bool,
}

/// The answer to a request for one candidate. `view` in the JSON is `blind` or
/// `revealed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "view", rename_all = "kebab-case")]
pub enum CandidateReply {
    /// The caller has given no verdict yet.
    Blind(CandidateBlind),
    /// The caller has given one.
    Revealed(CandidateRevealed),
}

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateListItem {
    /// Its identifier. The list is sorted by it.
    pub id: CandidateId,
    /// Whether the run read a made-up corpus.
    pub synthetic: bool,
    /// What is asked.
    pub question: Question,
    /// How to word it.
    pub wording: QuestionCode,
    /// Every page the question names, with its title.
    pub pages: Vec<PageTitle>,
}

/// A page of the list. It says whether there is more, and never how many:
/// a number would tell of candidates that were left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidateList {
    /// The entries, sorted by identifier. To go on, ask for those after the last.
    pub items: Vec<CandidateListItem>,
    /// Whether there are more that the caller may see.
    pub more: bool,
}

/// The body of a verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRequest {
    /// What the caller says.
    pub verdict: Verdict,
    /// The [`CandidateBlind::basis`] of the reply that the caller judged by.
    pub basis: Sha256Digest,
    /// Whether it is added beside an earlier one. Absent means `false`: the
    /// blind verdict, which can be given once.
    #[serde(default)]
    pub revision: bool,
    /// The shared room it is given in, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<Token>,
}

/// Why a verdict was not stored, sent with status 409. In JSON the code is in
/// `error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "kebab-case")]
pub enum VerdictConflict {
    /// The evidence is not that of the `basis` which was sent.
    BasisChanged {
        /// The candidate as it is now, always in the blind form.
        candidate: Box<CandidateBlind>,
    },
    /// The caller's blind verdict is given already and never changes.
    AlreadyGiven,
    /// A revision, but the caller has given no blind verdict.
    NothingToRevise,
}

impl VerdictConflict {
    /// The code to word it by.
    #[must_use]
    pub fn code(&self) -> ConflictCode {
        match self {
            Self::BasisChanged { .. } => ConflictCode::BasisChanged,
            Self::AlreadyGiven => ConflictCode::AlreadyGiven,
            Self::NothingToRevise => ConflictCode::NothingToRevise,
        }
    }
}

/// The body of every refusal but a [`VerdictConflict`] and a 404, which has
/// none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    /// Why.
    pub error: RefusalCode,
    /// Where, if it is [`RefusalCode::BundleUnreadable`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Unreadable>,
}

/// The start of a proposal, for `vault propose` (ADR-2281, point 11).
///
/// It proposes nothing yet: a person writes the change, and only the signed
/// decision on it changes the corpus (ADR-2116). A signed proposal is kept for
/// good, so nothing here but the page concerned tells what the candidate was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalDraft {
    /// 32 random hexadecimal digits. They lead to the candidate only through the
    /// server's store, and to nothing once it is erased.
    pub reference: String,
    /// The page concerned: the subject of `vault propose`.
    pub page: PageName,
    /// Its `--level`. A candidate asks about the content of a page.
    pub level: String,
    /// Its `--hypothesis`, which cites the reference. The person adds the reason.
    pub hypothesis: String,
    /// The proposed page, its `--diff`. Always empty: the person writes it.
    pub change: String,
}

impl ProposalDraft {
    /// The draft for `question`. The page concerned is the first one: where its
    /// relation starts, or the first page that holds a disputed claim.
    ///
    /// ```
    /// use visionclaw_candidate::{PageName, ProposalDraft, Question, Relation};
    ///
    /// let page = |name| PageName::new(name);
    /// let asked = Question::missing_link(page("Kettle")?, page("Teapot")?, Relation::Unstated)?;
    /// let draft = ProposalDraft::new(&asked, "0123456789abcdef0123456789abcdef");
    /// assert_eq!(draft.page.as_str(), "Kettle");
    /// assert!(draft.hypothesis.contains(&draft.reference));
    /// assert!(!draft.hypothesis.contains("Teapot"));
    /// assert!(draft.change.is_empty());
    /// # Ok::<(), visionclaw_candidate::CandidateError>(())
    /// ```
    #[must_use]
    pub fn new(question: &Question, reference: &str) -> Self {
        Self {
            reference: reference.to_string(),
            // A question has at least one page: `Question` checks it.
            page: question.pages()[0].clone(),
            level: "content".to_string(),
            hypothesis: format!("Follows from co-analysis question {reference}."),
            change: String::new(),
        }
    }
}
