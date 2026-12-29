//! What speaks for and against a question: places in pages, never their text.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    CandidateError, CounterCode, DisproofCode, MissingCode, PageName, Question, RelationName,
    Sha256Digest, WebUrl,
};

/// A range of bytes, `start` included and `end` not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "WireRange")]
pub struct ByteRange {
    start: u32,
    end: u32,
}

#[derive(Deserialize)]
struct WireRange {
    start: u32,
    end: u32,
}

impl TryFrom<WireRange> for ByteRange {
    type Error = CandidateError;

    fn try_from(wire: WireRange) -> Result<Self, Self::Error> {
        Self::new(wire.start, wire.end)
    }
}

impl ByteRange {
    /// The bytes from `start` up to `end`.
    ///
    /// # Errors
    /// [`CandidateError::EmptyRange`] if `end` is not after `start`.
    pub fn new(start: u32, end: u32) -> Result<Self, CandidateError> {
        if start < end {
            Ok(Self { start, end })
        } else {
            Err(CandidateError::EmptyRange)
        }
    }

    /// The first byte.
    #[must_use]
    pub fn start(self) -> u32 {
        self.start
    }

    /// The byte after the last one.
    #[must_use]
    pub fn end(self) -> u32 {
        self.end
    }
}

/// A place in a file and the SHA-256 of exactly the bytes there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Excerpt {
    /// Where the passage is, in bytes of the whole file.
    pub location: ByteRange,
    /// The digest of the bytes in that range.
    pub content_digest: Sha256Digest,
}

impl Excerpt {
    /// The excerpt of `file` at `location`, or `None` if the file is shorter.
    #[must_use]
    pub fn of(file: &[u8], location: ByteRange) -> Option<Self> {
        slice(file, location).map(|bytes| Self {
            location,
            content_digest: Sha256Digest::of(bytes),
        })
    }

    /// The passage in `file`, if the bytes there still have this digest and are
    /// UTF-8.
    ///
    /// ```
    /// use visionclaw_candidate::{ByteRange, Excerpt};
    ///
    /// let excerpt = Excerpt::of(b"Tea is old.", ByteRange::new(0, 3)?).unwrap();
    /// assert_eq!(excerpt.read(b"Tea is new."), Some("Tea"));
    /// assert_eq!(excerpt.read(b"Pea is old."), None);
    /// # Ok::<(), visionclaw_candidate::CandidateError>(())
    /// ```
    #[must_use]
    pub fn read<'file>(&self, file: &'file [u8]) -> Option<&'file str> {
        let bytes = slice(file, self.location)?;
        if Sha256Digest::of(bytes) != self.content_digest {
            return None;
        }
        std::str::from_utf8(bytes).ok()
    }
}

fn slice(file: &[u8], range: ByteRange) -> Option<&[u8]> {
    let start = usize::try_from(range.start).ok()?;
    let end = usize::try_from(range.end).ok()?;
    file.get(start..end)
}

/// The reference `(page or URL, location, content digest)` of ADR-2275.
///
/// In JSON: `page` or `url`, with `location` and `contentDigest`. A web address
/// that the run held no copy of has neither of the last two.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "WirePassage", into = "WirePassage")]
pub enum PassageRef {
    /// A passage of a page of the corpus.
    Page {
        /// The page.
        page: PageName,
        /// Its place in the page's file.
        excerpt: Excerpt,
    },
    /// A passage of a source outside the corpus.
    Url {
        /// The address. Nothing fetches it.
        url: WebUrl,
        /// Its place in the copy that the run held, or `None` without a copy:
        /// the source is then shown as not checked.
        excerpt: Option<Excerpt>,
    },
}

impl PassageRef {
    /// The page, if the passage is of one.
    #[must_use]
    pub fn page(&self) -> Option<&PageName> {
        match self {
            Self::Page { page, .. } => Some(page),
            Self::Url { .. } => None,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePassage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<PageName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    url: Option<WebUrl>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    location: Option<ByteRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content_digest: Option<Sha256Digest>,
}

impl From<PassageRef> for WirePassage {
    fn from(passage: PassageRef) -> Self {
        let (page, url, excerpt) = match passage {
            PassageRef::Page { page, excerpt } => (Some(page), None, Some(excerpt)),
            PassageRef::Url { url, excerpt } => (None, Some(url), excerpt),
        };
        Self {
            page,
            url,
            location: excerpt.map(|e| e.location),
            content_digest: excerpt.map(|e| e.content_digest),
        }
    }
}

impl TryFrom<WirePassage> for PassageRef {
    type Error = CandidateError;

    fn try_from(wire: WirePassage) -> Result<Self, Self::Error> {
        let excerpt = match (wire.location, wire.content_digest) {
            (Some(location), Some(content_digest)) => Some(Excerpt {
                location,
                content_digest,
            }),
            (None, None) => None,
            _ => return Err(CandidateError::InvalidPassage),
        };
        match (wire.page, wire.url, excerpt) {
            (Some(page), None, Some(excerpt)) => Ok(Self::Page { page, excerpt }),
            (None, Some(url), excerpt) => Ok(Self::Url { url, excerpt }),
            _ => Err(CandidateError::InvalidPassage),
        }
    }
}

/// A link that the graph records, as one part of a [`Path`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RecordedLink {
    /// The page the link starts at.
    pub from: PageName,
    /// Its declared relation.
    pub relation: RelationName,
    /// The page the link ends at.
    pub to: PageName,
}

/// A walk along recorded links, whatever their direction. In JSON, a list of
/// links.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "Vec<RecordedLink>", into = "Vec<RecordedLink>")]
pub struct Path(Vec<RecordedLink>);

impl Path {
    /// A path along `links`.
    ///
    /// # Errors
    /// [`CandidateError::BrokenPath`] if there is no link, or if the links
    /// cannot be walked one after the other.
    pub fn new(links: Vec<RecordedLink>) -> Result<Self, CandidateError> {
        let Some(first) = links.first() else {
            return Err(CandidateError::BrokenPath);
        };
        // Where the walk can be: at first at either end of the first link.
        let mut at = vec![&first.to, &first.from];
        for link in &links[1..] {
            at = at
                .into_iter()
                .filter_map(|page| match page {
                    page if *page == link.from => Some(&link.to),
                    page if *page == link.to => Some(&link.from),
                    _ => None,
                })
                .collect();
        }
        if at.is_empty() {
            Err(CandidateError::BrokenPath)
        } else {
            Ok(Self(links))
        }
    }

    /// The links, in the order of the walk.
    #[must_use]
    pub fn links(&self) -> &[RecordedLink] {
        &self.0
    }
}

impl TryFrom<Vec<RecordedLink>> for Path {
    type Error = CandidateError;

    fn try_from(links: Vec<RecordedLink>) -> Result<Self, Self::Error> {
        Self::new(links)
    }
}

impl From<Path> for Vec<RecordedLink> {
    fn from(path: Path) -> Self {
        path.0
    }
}

/// A note against the candidate: a code and the pages it is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CounterNote {
    /// What speaks against it.
    pub code: CounterCode,
    /// The pages the note is about.
    pub pages: Vec<PageName>,
}

/// What would disprove the candidate: a code and the pages it is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DisproofNote {
    /// What would disprove it.
    pub code: DisproofCode,
    /// The pages the note is about.
    pub pages: Vec<PageName>,
}

/// Everything known for and against a question except who found it and how.
///
/// It has no field for a method, a score or a verdict, so it can be shown
/// before a verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    /// Paths of recorded links that led to the question.
    pub paths: Vec<Path>,
    /// Passages for it.
    pub passages_for: Vec<PassageRef>,
    /// Passages against it.
    pub passages_against: Vec<PassageRef>,
    /// Other evidence against it.
    pub counter: Vec<CounterNote>,
    /// What would disprove it.
    pub disproof: Vec<DisproofNote>,
}

impl Evidence {
    /// The parts that are missing, so that they can be shown as missing.
    #[must_use]
    pub fn missing(&self) -> Vec<MissingCode> {
        let passages = || self.passages_for.iter().chain(&self.passages_against);
        let unchecked = |p: &PassageRef| matches!(p, PassageRef::Url { excerpt: None, .. });
        [
            (self.passages_for.is_empty(), MissingCode::NoPassageFor),
            (
                self.passages_against.is_empty() && self.counter.is_empty(),
                MissingCode::NoEvidenceAgainst,
            ),
            (self.paths.is_empty(), MissingCode::NoPath),
            (
                passages().all(|p| p.page().is_some()),
                MissingCode::NoOutsideSource,
            ),
            (passages().any(unchecked), MissingCode::UrlNotChecked),
            (self.disproof.is_empty(), MissingCode::NoDisproof),
        ]
        .into_iter()
        .filter_map(|(is_missing, code)| is_missing.then_some(code))
        .collect()
    }

    /// Every page that `question` or this evidence names: pages of the
    /// question and its claim, of paths, of passages and of notes.
    ///
    /// A candidate may be shown only if **all** of them are public, and goes
    /// when one of them goes (ADR-2280, point 9; ADR-2281, point 8).
    #[must_use]
    pub fn named_pages(&self, question: &Question) -> BTreeSet<PageName> {
        let links = self.paths.iter().flat_map(Path::links);
        let passages = self.passages_for.iter().chain(&self.passages_against);
        question
            .named_pages()
            .chain(links.flat_map(|link| [&link.from, &link.to]))
            .chain(passages.filter_map(PassageRef::page))
            .chain(self.counter.iter().flat_map(|note| &note.pages))
            .chain(self.disproof.iter().flat_map(|note| &note.pages))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Claim, Relation};

    fn page(name: &str) -> PageName {
        PageName::new(name).unwrap()
    }

    fn link(from: &str, to: &str) -> RecordedLink {
        RecordedLink {
            from: page(from),
            relation: RelationName::new("uses").unwrap(),
            to: page(to),
        }
    }

    fn passage(name: &str) -> PassageRef {
        let excerpt = Excerpt::of(b"Tea is old.", ByteRange::new(0, 3).unwrap()).unwrap();
        PassageRef::Page {
            page: page(name),
            excerpt,
        }
    }

    #[test]
    fn a_range_and_an_excerpt_stay_inside_the_file() {
        assert_eq!(ByteRange::new(3, 3), Err(CandidateError::EmptyRange));
        assert!(serde_json::from_str::<ByteRange>(r#"{"start":4,"end":3}"#).is_err());
        assert_eq!(Excerpt::of(b"abc", ByteRange::new(0, 4).unwrap()), None);
        // A range that cuts a character is no text.
        let cut = Excerpt::of("\u{e9}".as_bytes(), ByteRange::new(0, 1).unwrap()).unwrap();
        assert_eq!(cut.read("\u{e9}".as_bytes()), None);
    }

    #[test]
    fn a_passage_is_a_page_or_an_address() {
        let json = serde_json::to_string(&passage("Tea")).unwrap();
        assert_eq!(
            serde_json::from_str::<PassageRef>(&json).unwrap(),
            passage("Tea")
        );
        let unchecked = r#"{"url":"https://example.org/tea"}"#;
        let read: PassageRef = serde_json::from_str(unchecked).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), unchecked);
        for bad in [
            "{}".to_string(),
            r#"{"page":"Tea"}"#.to_string(),
            r#"{"url":"https://example.org","location":{"start":0,"end":1}}"#.to_string(),
            json.replacen('{', r#"{"url":"https://example.org","#, 1),
        ] {
            let error = serde_json::from_str::<PassageRef>(&bad).unwrap_err();
            assert!(
                error.to_string().contains("either a page or a url"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_path_can_be_walked() {
        for good in [
            vec![link("A", "B")],
            vec![link("A", "B"), link("C", "B"), link("C", "D")],
            vec![link("B", "A"), link("B", "C")],
        ] {
            assert!(Path::new(good).is_ok());
        }
        for bad in [
            vec![],
            vec![link("A", "B"), link("C", "D")],
            // B is on all three, but a walk leaves it after the second.
            vec![link("A", "B"), link("B", "C"), link("B", "D")],
        ] {
            assert_eq!(Path::new(bad), Err(CandidateError::BrokenPath));
        }
    }

    #[test]
    fn every_named_page_is_listed_wherever_it_hides() {
        let claim = Claim::Relation {
            subject: page("in claim, subject"),
            relation: Relation::Directed(RelationName::new("uses").unwrap()),
            object: page("in claim, object"),
        };
        let question = Question::conflicting_evidence([page("in question")], claim).unwrap();
        let evidence = Evidence {
            paths: vec![Path::new(vec![link("in path, from", "in path, to")]).unwrap()],
            passages_for: vec![passage("in passage for")],
            passages_against: vec![passage("in passage against")],
            counter: vec![CounterNote {
                code: CounterCode::OneSource,
                pages: vec![page("in counter note")],
            }],
            disproof: vec![DisproofNote {
                code: DisproofCode::BothCanHold,
                pages: vec![page("in disproof note")],
            }],
        };
        let named = evidence.named_pages(&question);
        // Nine names were planted, and each occurs in the JSON of the two.
        assert_eq!(named.len(), 9);
        let json = format!(
            "{}{}",
            serde_json::to_string(&question).unwrap(),
            serde_json::to_string(&evidence).unwrap()
        );
        assert_eq!(json.matches("\"in ").count(), 9);
    }

    #[test]
    fn what_is_missing_is_worked_out() {
        use MissingCode::*;
        assert_eq!(
            Evidence::default().missing(),
            [
                NoPassageFor,
                NoEvidenceAgainst,
                NoPath,
                NoOutsideSource,
                NoDisproof
            ]
        );
        let unchecked = PassageRef::Url {
            url: WebUrl::new("https://example.org").unwrap(),
            excerpt: None,
        };
        let evidence = Evidence {
            passages_for: vec![passage("A"), unchecked],
            counter: vec![CounterNote {
                code: CounterCode::JoinedByHubs,
                pages: vec![page("B")],
            }],
            ..Evidence::default()
        };
        assert_eq!(evidence.missing(), [NoPath, UrlNotChecked, NoDisproof]);
    }
}
