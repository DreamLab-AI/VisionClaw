//! The file that an offline run writes and an administrator loads.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::{
    CandidateError, Evidence, Novelty, PageName, Question, Sha256Digest, SimplestUnnamed, Token,
};

/// The version of the bundle's layout that this crate writes and reads.
pub const BUNDLE_SCHEMA: u32 = 1;

/// A method and its version.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MethodRef {
    /// The method's registered name.
    pub name: Token,
    /// Its version.
    pub version: Token,
}

/// What one run was. One bundle holds the candidates of one method.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunHeader {
    /// The corpus generation that the run read.
    pub generation: Token,
    /// Whether the corpus was made up. Shown with every candidate of the run.
    pub synthetic: bool,
    /// The method that found the candidates.
    pub method: MethodRef,
    /// The seed. The same inputs, code and seed give the same file.
    pub seed: u64,
    /// The digest of the code that ran.
    pub source_digest: Sha256Digest,
}

/// The simplest method that also finds a candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum SimplestMethod {
    /// The run did not look.
    NotChecked,
    /// No simple method finds it.
    NoneFindsIt,
    /// This one finds it too.
    Found {
        /// The simplest method that does.
        method: MethodRef,
    },
}

impl SimplestMethod {
    /// The code to word it by, or `None` if a method is named.
    #[must_use]
    pub fn unnamed(&self) -> Option<SimplestUnnamed> {
        match self {
            Self::NotChecked => Some(SimplestUnnamed::NotChecked),
            Self::NoneFindsIt => Some(SimplestUnnamed::NoneFindsIt),
            Self::Found { .. } => None,
        }
    }
}

/// The comparison of ADR-2276 for the method and kind: its gain over the best
/// simple method at the same number of candidates reviewed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    /// The best simple method on the same draw.
    pub against: MethodRef,
    /// `K`, the number of candidates reviewed from each.
    pub reviewed: u32,
    /// The paired gain in valid candidates.
    pub gain: f64,
    /// The lower end of its interval, which decides.
    pub low: f64,
    /// The upper end of its interval.
    pub high: f64,
}

/// What a method says about a candidate. Hidden until a person has given a
/// verdict, and kept apart from the question and the evidence for that reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// The method's score.
    pub score: f64,
    /// The simplest method that also finds it.
    pub simplest: SimplestMethod,
    /// The comparison, or `None` if none was made.
    pub comparison: Option<Comparison>,
    /// The level of novelty, or `None` if none was set.
    pub novelty: Option<Novelty>,
}

impl Finding {
    /// Checks the numbers, which the types cannot.
    ///
    /// # Errors
    /// [`CandidateError::InvalidNumber`] if one is not finite or the interval
    /// is upside down.
    pub fn check(&self) -> Result<(), CandidateError> {
        let interval_holds = self.comparison.as_ref().is_none_or(|c| {
            [c.gain, c.low, c.high].iter().all(|n| n.is_finite()) && c.low <= c.high
        });
        if self.score.is_finite() && interval_holds {
            Ok(())
        } else {
            Err(CandidateError::InvalidNumber)
        }
    }
}

/// One candidate of a bundle. It has no identifier: the server mints that from
/// the question when it loads the bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BundleCandidate {
    /// What is asked.
    pub question: Question,
    /// What speaks for and against it.
    pub evidence: Evidence,
    /// What the method says about it.
    pub finding: Finding,
}

/// A page and the SHA-256 of its whole file in the run's corpus generation.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PageDigest {
    /// The page.
    pub page: PageName,
    /// The digest of its file.
    pub digest: Sha256Digest,
}

/// Where a bundle cannot be read, and never what stands there: the messages of
/// `serde_json` repeat words of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{class} error at line {line}, column {column}")]
pub struct Unreadable {
    /// Which kind of error.
    pub class: UnreadableClass,
    /// The line, from 1. The content is read by itself, so a fault in it is
    /// counted from the start of the content and not of the file.
    pub line: usize,
    /// The column in that line, in bytes.
    pub column: usize,
}

/// The kinds of errors in reading a bundle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnreadableClass {
    /// Not JSON.
    Syntax,
    /// JSON, with something that a bundle cannot have there.
    Data,
    /// It ends too early.
    Eof,
    /// It could not be read or written at all.
    Io,
}

impl std::fmt::Display for UnreadableClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Syntax => "syntax",
            Self::Data => "data",
            Self::Eof => "end-of-file",
            Self::Io => "input/output",
        })
    }
}

impl From<serde_json::Error> for BundleError {
    fn from(e: serde_json::Error) -> Self {
        use serde_json::error::Category;
        Self::Json(Unreadable {
            class: match e.classify() {
                Category::Syntax => UnreadableClass::Syntax,
                Category::Data => UnreadableClass::Data,
                Category::Eof => UnreadableClass::Eof,
                Category::Io => UnreadableClass::Io,
            },
            line: e.line(),
            column: e.column(),
        })
    }
}

/// Why a bundle is refused. A candidate is named by its place in the file, from
/// 0, and a page not at all.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum BundleError {
    /// Not JSON, or not a bundle; an unknown kind or code is reported here too.
    #[error("the bundle cannot be read: {0}")]
    Json(Unreadable),
    /// Written for another version of the layout.
    #[error("unknown bundle schema {0}; this version reads schema {BUNDLE_SCHEMA}")]
    UnknownSchema(u32),
    /// The content is not what was digested.
    #[error("the bundle's digest does not match its content")]
    WrongDigest,
    /// A candidate with a number that is not valid, or with a relation that is
    /// symmetric against [`SYMMETRIC_RELATIONS`](crate::SYMMETRIC_RELATIONS).
    #[error("candidate {index}: {source}")]
    Candidate {
        /// Its place in the file.
        index: usize,
        /// What is wrong with it.
        source: CandidateError,
    },
    /// One question twice.
    #[error("candidate {0} asks the same question as an earlier one")]
    RepeatedQuestion(usize),
    /// Two questions whose digests differ but share the short form.
    #[error("candidate {0} would get the identifier of an earlier, different question")]
    SharedIdentifier(usize),
    /// The list of page digests is not exactly the pages that are named, in order.
    #[error("the page digests must be of exactly the pages that the candidates name, sorted")]
    PageDigests,
}

/// A whole bundle, checked.
///
/// The file is one JSON object, `{"digest": …, "content": …}`. `digest` is the
/// SHA-256 of the UTF-8 text of `content` **as it stands in the file**, from
/// its `{` to its `}`. So the file must be passed on byte for byte: a program
/// that parses it and writes it again breaks the digest.
#[derive(Debug, Clone, PartialEq)]
pub struct Bundle {
    run: RunHeader,
    pages: Vec<PageDigest>,
    candidates: Vec<BundleCandidate>,
}

#[derive(Serialize)]
struct ContentOut<'a> {
    schema: u32,
    run: &'a RunHeader,
    pages: &'a [PageDigest],
    candidates: &'a [BundleCandidate],
}

#[derive(Deserialize)]
struct ContentIn {
    run: RunHeader,
    pages: Vec<PageDigest>,
    candidates: Vec<BundleCandidate>,
}

#[derive(Deserialize)]
struct SchemaOnly {
    schema: u32,
}

#[derive(Serialize)]
struct FileOut<'a> {
    digest: Sha256Digest,
    content: &'a RawValue,
}

#[derive(Deserialize)]
struct FileIn<'a> {
    digest: Sha256Digest,
    #[serde(borrow)]
    content: &'a RawValue,
}

impl Bundle {
    /// Puts a run together. Candidates are sorted by their digest, so the order
    /// in which a method found them, which could tell its score, is lost.
    ///
    /// `digests` holds the digest of at least every page that a candidate
    /// names; the others are left out.
    ///
    /// # Errors
    /// If a page has no digest, a question comes twice, two questions share an
    /// identifier, a number is not valid, or a question was read that the list
    /// of symmetric relations does not allow now.
    pub fn new(
        run: RunHeader,
        mut candidates: Vec<BundleCandidate>,
        digests: &BTreeMap<PageName, Sha256Digest>,
    ) -> Result<Self, BundleError> {
        candidates.sort_by_cached_key(|candidate| candidate.question.digest());
        let pages = named_pages(&candidates)
            .into_iter()
            .map(|page| {
                let digest = *digests.get(&page).ok_or(BundleError::PageDigests)?;
                Ok(PageDigest { page, digest })
            })
            .collect::<Result<_, BundleError>>()?;
        Self {
            run,
            pages,
            candidates,
        }
        .checked()
    }

    /// Reads a file and checks its digest, its schema and every candidate.
    ///
    /// # Errors
    /// See [`BundleError`]. Nothing of a refused bundle is returned.
    pub fn from_json(text: &str) -> Result<Self, BundleError> {
        let file: FileIn<'_> = serde_json::from_str(text)?;
        let content = file.content.get();
        if Sha256Digest::of(content.as_bytes()) != file.digest {
            return Err(BundleError::WrongDigest);
        }
        // First, so that a new layout is reported as one and not as a missing field.
        let SchemaOnly { schema } = serde_json::from_str(content)?;
        if schema != BUNDLE_SCHEMA {
            return Err(BundleError::UnknownSchema(schema));
        }
        let ContentIn {
            run,
            pages,
            candidates,
        } = serde_json::from_str(content)?;
        Self {
            run,
            pages,
            candidates,
        }
        .checked()
    }

    /// Writes the file. The same bundle always gives the same bytes.
    ///
    /// # Errors
    /// [`BundleError::Json`] if it cannot be written.
    pub fn to_json(&self) -> Result<String, BundleError> {
        let content = serde_json::value::to_raw_value(&ContentOut {
            schema: BUNDLE_SCHEMA,
            run: &self.run,
            pages: &self.pages,
            candidates: &self.candidates,
        })?;
        Ok(serde_json::to_string(&FileOut {
            digest: Sha256Digest::of(content.get().as_bytes()),
            content: &content,
        })?)
    }

    fn checked(self) -> Result<Self, BundleError> {
        for (index, candidate) in self.candidates.iter().enumerate() {
            let checked = candidate.question.check_direction();
            checked
                .and_then(|()| candidate.finding.check())
                .map_err(|source| BundleError::Candidate { index, source })?;
        }
        check_identifiers(self.candidates.iter().map(|c| c.question.digest()))?;
        if self
            .pages
            .iter()
            .map(|p| &p.page)
            .ne(&named_pages(&self.candidates))
        {
            return Err(BundleError::PageDigests);
        }
        Ok(self)
    }

    /// What the run was.
    #[must_use]
    pub fn run(&self) -> &RunHeader {
        &self.run
    }

    /// Every page that a candidate names, with its digest, sorted by name.
    #[must_use]
    pub fn pages(&self) -> &[PageDigest] {
        &self.pages
    }

    /// The candidates.
    #[must_use]
    pub fn candidates(&self) -> &[BundleCandidate] {
        &self.candidates
    }
}

fn named_pages(candidates: &[BundleCandidate]) -> BTreeSet<PageName> {
    candidates
        .iter()
        .flat_map(|c| c.evidence.named_pages(&c.question))
        .collect()
}

/// Refuses one question twice, and two questions under one identifier.
fn check_identifiers(digests: impl Iterator<Item = Sha256Digest>) -> Result<(), BundleError> {
    let mut seen = BTreeMap::new();
    for (index, digest) in digests.enumerate() {
        match seen.insert(digest.short(), digest) {
            None => {}
            Some(earlier) if earlier == digest => {
                return Err(BundleError::RepeatedQuestion(index));
            }
            Some(_) => return Err(BundleError::SharedIdentifier(index)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two real questions with one 48-bit short form cannot be made cheaply, so
    /// the rule is checked on made-up digests.
    #[test]
    fn two_digests_under_one_identifier_are_refused() {
        let digest =
            |end: char| -> Sha256Digest { format!("{}{end}", "a".repeat(63)).parse().unwrap() };
        assert!(matches!(
            check_identifiers([digest('0'), digest('1')].into_iter()),
            Err(BundleError::SharedIdentifier(1))
        ));
        assert!(matches!(
            check_identifiers([digest('0'), digest('0')].into_iter()),
            Err(BundleError::RepeatedQuestion(1))
        ));
        let other = Sha256Digest::of(b"other");
        assert!(check_identifiers([digest('0'), other].into_iter()).is_ok());
    }
}
