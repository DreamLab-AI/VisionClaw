//! The question of a candidate, and the bytes that identify it.

use serde::{Deserialize, Serialize};

use crate::{CandidateError, Kind, PageName, QuestionCode, RelationName, Sha256Digest};

/// The first bytes of what is hashed: name and version of the layout. They have
/// no length in front. Another layout needs another version here.
pub const CANONICAL_PREFIX: &[u8] = b"visionclaw-candidate-v1";

const UNSTATED: &str = "unstated";

/// The names of the relations without a direction, sorted by bytes. Every
/// other declared name runs from the first end to the other.
///
/// The corpus vocabulary marks no relation symmetric: `vault-core` refuses the
/// characteristic, which OWL 2 EL has not (ADR-2126). So the list is kept here,
/// and holds only what is symmetric beyond doubt. Changing it changes the
/// identifier of every question about the relation concerned whose ends are not
/// already in byte order.
///
/// It decides for **new** questions only: those that are built, and those of a
/// bundle. A written question says itself whether its relation is symmetric, and
/// reading goes by that. So neither what a store has from before a change nor
/// the reply of a server with another list becomes unreadable.
pub const SYMMETRIC_RELATIONS: &[&str] = &[
    // "A contrasts with B" says the same as "B contrasts with A". The only one
    // of the four with no published semantics behind it (`vc:contrastsWith`).
    "contrasts-with",
    // `owl:disjointWith`: symmetric by the OWL 2 semantics.
    "disjoint-with",
    // Published as `skos:related` in the explorer's graph (`vc:relatedTo` in the
    // Turtle); SKOS declares `skos:related` symmetric.
    "related-to",
    // `owl:sameAs` or `skos:exactMatch`: both are symmetric by their standards.
    "same-as",
];

/// The relation a question is about.
///
/// In JSON: `{"name": "part-of", "symmetric": false}`. Without a relation the
/// name is `unstated`, which counts as symmetric. For a name, `symmetric` is
/// whether [`SYMMETRIC_RELATIONS`] had it when the question was made. Reading
/// takes it as it is written; [`Question::from_parts`] and a bundle refuse what
/// is not on the list now. [`Relation::named`] gets it right.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "WireRelation", into = "WireRelation")]
pub enum Relation {
    /// The method proposes two pages and no relation.
    Unstated,
    /// A relation that runs from the first end to the other.
    Directed(RelationName),
    /// A relation without a direction.
    Symmetric(RelationName),
}

impl Relation {
    /// The relation of a declared name: symmetric if [`SYMMETRIC_RELATIONS`]
    /// has the name, byte for byte, and directed otherwise.
    ///
    /// ```
    /// use visionclaw_candidate::{Relation, RelationName};
    ///
    /// assert!(!Relation::named(RelationName::new("same-as")?).is_directed());
    /// assert!(Relation::named(RelationName::new("part-of")?).is_directed());
    /// # Ok::<(), visionclaw_candidate::CandidateError>(())
    /// ```
    #[must_use]
    pub fn named(name: RelationName) -> Self {
        if SYMMETRIC_RELATIONS.contains(&name.as_str()) {
            Self::Symmetric(name)
        } else {
            Self::Directed(name)
        }
    }

    /// Refuses a direction that the list does not give the name.
    fn check(&self) -> Result<(), CandidateError> {
        match self {
            Self::Directed(name) | Self::Symmetric(name) if Self::named(name.clone()) != *self => {
                Err(CandidateError::WrongSymmetry)
            }
            _ => Ok(()),
        }
    }

    /// The name as it is hashed: the declared one, or `unstated`.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Unstated => UNSTATED,
            Self::Directed(name) | Self::Symmetric(name) => name.as_str(),
        }
    }

    /// Whether the order of its ends says something.
    #[must_use]
    pub fn is_directed(&self) -> bool {
        matches!(self, Self::Directed(_))
    }
}

#[derive(Serialize, Deserialize)]
struct WireRelation {
    name: String,
    symmetric: bool,
}

impl From<Relation> for WireRelation {
    fn from(relation: Relation) -> Self {
        Self {
            name: relation.name().to_string(),
            symmetric: !relation.is_directed(),
        }
    }
}

impl TryFrom<WireRelation> for Relation {
    type Error = CandidateError;

    fn try_from(wire: WireRelation) -> Result<Self, Self::Error> {
        match (wire.name.as_str(), wire.symmetric) {
            (UNSTATED, true) => Ok(Self::Unstated),
            (UNSTATED, false) => Err(CandidateError::UnstatedDirection),
            (name, true) => Ok(Self::Symmetric(RelationName::new(name)?)),
            (name, false) => Ok(Self::Directed(RelationName::new(name)?)),
        }
    }
}

/// The claim that a conflict is about.
///
/// In JSON it has a `form`, `relation` or `text`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "kebab-case")]
pub enum Claim {
    /// The claim that one page has a relation to another.
    Relation {
        /// The page the relation starts at.
        subject: PageName,
        /// The relation, which must have a name.
        relation: Relation,
        /// The page the relation ends at. An object that is no page makes a
        /// claim in words.
        object: PageName,
    },
    /// A claim in words, kept as a digest only: see [`Claim::text_from_nfc`].
    Text {
        /// SHA-256 of the normalised words.
        digest: Sha256Digest,
    },
}

impl Claim {
    /// A claim in words, from text that is **already in Unicode form NFC**.
    ///
    /// The digest is over the text in lower case (Unicode, as
    /// [`str::to_lowercase`]), with each run of white space as one space and
    /// none at the ends, in that order. The result is not normalised again.
    /// This crate has no Unicode tables of its own, so the caller does the NFC.
    ///
    /// ```
    /// use visionclaw_candidate::Claim;
    ///
    /// assert_eq!(
    ///     Claim::text_from_nfc("  Tea is\n older than Coffee ")?,
    ///     Claim::text_from_nfc("tea is older than coffee")?,
    /// );
    /// # Ok::<(), visionclaw_candidate::CandidateError>(())
    /// ```
    ///
    /// # Errors
    /// [`CandidateError::EmptyClaim`] if there is nothing but white space.
    pub fn text_from_nfc(nfc: &str) -> Result<Self, CandidateError> {
        let lower = nfc.to_lowercase();
        let words: Vec<_> = lower.split_whitespace().collect();
        if words.is_empty() {
            return Err(CandidateError::EmptyClaim);
        }
        Ok(Self::Text {
            digest: Sha256Digest::of(words.join(" ").as_bytes()),
        })
    }

    /// Puts the ends of a relation without a direction in order.
    fn into_canonical(self) -> Result<Self, CandidateError> {
        match self {
            Self::Relation {
                relation: Relation::Unstated,
                ..
            } => Err(CandidateError::RelationNotNamed(Kind::ConflictingEvidence)),
            Self::Relation {
                subject, object, ..
            } if subject == object => Err(CandidateError::RepeatedPage),
            Self::Relation {
                subject,
                relation,
                object,
            } if !relation.is_directed() && object < subject => Ok(Self::Relation {
                subject: object,
                relation,
                object: subject,
            }),
            other => Ok(other),
        }
    }
}

/// What the pages of a question are asked about: the last part of what is hashed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    /// The claim in dispute, for [`Kind::ConflictingEvidence`].
    Claim(Claim),
    /// The relation, for every other kind.
    Relation(Relation),
}

/// What a candidate asks. A value is always valid and in the order that is
/// hashed, so equal questions have equal bytes.
///
/// In JSON: `{"kind": …, "pages": […], "relation": …}`, or `claim` in the place
/// of `relation` for a conflict. Reading refuses another order instead of
/// repairing it. The order is that of the relation as it is written there,
/// symmetric or not: see [`SYMMETRIC_RELATIONS`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "WireQuestion", into = "WireQuestion")]
pub struct Question {
    kind: Kind,
    pages: Vec<PageName>,
    subject: Subject,
}

impl Question {
    /// Builds a question from its parts and puts them in order.
    ///
    /// | Kind | `pages` |
    /// |---|---|
    /// | conflicting evidence | One or more, in any order; repeats are dropped |
    /// | missing step | First end, the proposed step if any, other end |
    /// | missing link, unexpected link | Both ends |
    /// | open chain | A, B, C |
    ///
    /// If the relation has no direction, the end that sorts first by bytes
    /// comes first. A page in the middle stays there.
    ///
    /// # Errors
    /// If the number of pages or the subject does not fit the kind, if a page
    /// comes twice, if a recorded or claimed relation is not named, or if a
    /// relation is symmetric against [`SYMMETRIC_RELATIONS`] or directed
    /// against it.
    pub fn from_parts(
        kind: Kind,
        pages: Vec<PageName>,
        subject: Subject,
    ) -> Result<Self, CandidateError> {
        let question = Self::ordered(kind, pages, subject)?;
        question.check_direction()?;
        Ok(question)
    }

    /// Whether its relation is symmetric exactly if [`SYMMETRIC_RELATIONS`] has
    /// it now. A question that was read may be from before a change of the list.
    ///
    /// # Errors
    /// [`CandidateError::WrongSymmetry`] if not.
    pub fn check_direction(&self) -> Result<(), CandidateError> {
        match &self.subject {
            Subject::Relation(relation) | Subject::Claim(Claim::Relation { relation, .. }) => {
                relation.check()
            }
            Subject::Claim(Claim::Text { .. }) => Ok(()),
        }
    }

    /// As [`Question::from_parts`], going by what `subject` says of its relation.
    fn ordered(
        kind: Kind,
        mut pages: Vec<PageName>,
        subject: Subject,
    ) -> Result<Self, CandidateError> {
        let count_fits = match kind {
            Kind::ConflictingEvidence => !pages.is_empty(),
            Kind::MissingStep => matches!(pages.len(), 2 | 3),
            Kind::MissingLink | Kind::UnexpectedLink => pages.len() == 2,
            Kind::OpenChain => pages.len() == 3,
        };
        if !count_fits {
            return Err(CandidateError::PageCount {
                kind,
                got: pages.len(),
            });
        }
        let subject = match (kind, subject) {
            (Kind::ConflictingEvidence, Subject::Claim(claim)) => {
                pages.sort();
                pages.dedup();
                Subject::Claim(claim.into_canonical()?)
            }
            (Kind::ConflictingEvidence, _) | (_, Subject::Claim(_)) => {
                return Err(CandidateError::WrongSubject(kind));
            }
            (Kind::MissingStep | Kind::UnexpectedLink, Subject::Relation(Relation::Unstated)) => {
                return Err(CandidateError::RelationNotNamed(kind));
            }
            (_, Subject::Relation(relation)) => {
                let last = pages.len() - 1;
                if pages[0] == pages[last]
                    || pages[1..last]
                        .iter()
                        .any(|p| *p == pages[0] || *p == pages[last])
                {
                    return Err(CandidateError::RepeatedPage);
                }
                if !relation.is_directed() && pages[last] < pages[0] {
                    pages.swap(0, last);
                }
                Subject::Relation(relation)
            }
        };
        Ok(Self {
            kind,
            pages,
            subject,
        })
    }

    /// (a) Do the pages that hold `claim` contradict each other or others?
    ///
    /// # Errors
    /// As [`Question::from_parts`].
    pub fn conflicting_evidence(
        pages: impl IntoIterator<Item = PageName>,
        claim: Claim,
    ) -> Result<Self, CandidateError> {
        Self::from_parts(
            Kind::ConflictingEvidence,
            pages.into_iter().collect(),
            Subject::Claim(claim),
        )
    }

    /// (b) Is a step missing between two pages linked by `recorded`?
    ///
    /// # Errors
    /// As [`Question::from_parts`].
    pub fn missing_step(
        first: PageName,
        step: Option<PageName>,
        other: PageName,
        recorded: Relation,
    ) -> Result<Self, CandidateError> {
        let pages = [Some(first), step, Some(other)].into_iter().flatten();
        Self::from_parts(
            Kind::MissingStep,
            pages.collect(),
            Subject::Relation(recorded),
        )
    }

    /// (c) Is a link missing between two pages?
    ///
    /// # Errors
    /// As [`Question::from_parts`].
    pub fn missing_link(
        first: PageName,
        other: PageName,
        asked: Relation,
    ) -> Result<Self, CandidateError> {
        Self::from_parts(
            Kind::MissingLink,
            vec![first, other],
            Subject::Relation(asked),
        )
    }

    /// (d) Does an unexpected link that is recorded hold?
    ///
    /// # Errors
    /// As [`Question::from_parts`].
    pub fn unexpected_link(
        first: PageName,
        other: PageName,
        recorded: Relation,
    ) -> Result<Self, CandidateError> {
        Self::from_parts(
            Kind::UnexpectedLink,
            vec![first, other],
            Subject::Relation(recorded),
        )
    }

    /// (e) Are the ends of the chain `first`–`middle`–`other` related?
    ///
    /// # Errors
    /// As [`Question::from_parts`].
    pub fn open_chain(
        first: PageName,
        middle: PageName,
        other: PageName,
        asked: Relation,
    ) -> Result<Self, CandidateError> {
        Self::from_parts(
            Kind::OpenChain,
            vec![first, middle, other],
            Subject::Relation(asked),
        )
    }

    /// The kind.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The pages, in the order that is hashed. The pages that a claim names are
    /// not among them unless they hold it too: see [`Question::named_pages`].
    #[must_use]
    pub fn pages(&self) -> &[PageName] {
        &self.pages
    }

    /// The relation or the claim.
    #[must_use]
    pub fn subject(&self) -> &Subject {
        &self.subject
    }

    /// Every page the question names, those of its claim included.
    pub fn named_pages(&self) -> impl Iterator<Item = &PageName> {
        let of_claim = match &self.subject {
            Subject::Claim(Claim::Relation {
                subject, object, ..
            }) => [Some(subject), Some(object)],
            _ => [None, None],
        };
        self.pages.iter().chain(of_claim.into_iter().flatten())
    }

    /// How the question is worded.
    #[must_use]
    pub fn code(&self) -> QuestionCode {
        let unstated = matches!(self.subject, Subject::Relation(Relation::Unstated));
        match (self.kind, &self.subject) {
            (_, Subject::Claim(Claim::Relation { .. })) => QuestionCode::ConflictOnRelation,
            (Kind::ConflictingEvidence, _) => QuestionCode::ConflictOnText,
            (Kind::MissingStep, _) if self.pages.len() == 3 => QuestionCode::StepProposed,
            (Kind::MissingStep, _) => QuestionCode::StepUnknown,
            (Kind::MissingLink, _) if unstated => QuestionCode::LinkUnstated,
            (Kind::MissingLink, _) => QuestionCode::LinkNamed,
            (Kind::UnexpectedLink, _) => QuestionCode::RecordedLink,
            (Kind::OpenChain, _) if unstated => QuestionCode::ChainUnstated,
            (Kind::OpenChain, _) => QuestionCode::ChainNamed,
        }
    }

    /// The bytes whose SHA-256 identifies the question (ADR-2280, point 2).
    ///
    /// [`CANONICAL_PREFIX`], then fields. A field is the number of its bytes as
    /// four bytes, the highest first, and then its UTF-8 bytes. The fields are:
    ///
    /// 1. the kind, as [`Kind::as_str`];
    /// 2. the number of pages, in decimal digits;
    /// 3. each page;
    /// 4. the subject: for a relation one field, its name or `unstated`. For a
    ///    claim that is a relation four fields: `relation`, subject, name of the
    ///    relation, object. For a claim in words two fields: `text` and the
    ///    64 hexadecimal digits of its digest.
    ///
    /// Whether a relation is symmetric is not a field: it only sets the order.
    #[must_use]
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = CANONICAL_PREFIX.to_vec();
        let mut field = |text: &str| {
            let length = u32::try_from(text.len()).expect("every field is a checked short string");
            out.extend_from_slice(&length.to_be_bytes());
            out.extend_from_slice(text.as_bytes());
        };
        field(self.kind.as_str());
        field(&self.pages.len().to_string());
        for page in &self.pages {
            field(page.as_str());
        }
        match &self.subject {
            Subject::Relation(relation) => field(relation.name()),
            Subject::Claim(Claim::Relation {
                subject,
                relation,
                object,
            }) => {
                field("relation");
                field(subject.as_str());
                field(relation.name());
                field(object.as_str());
            }
            Subject::Claim(Claim::Text { digest }) => {
                field("text");
                field(&digest.to_string());
            }
        }
        out
    }

    /// The SHA-256 of [`Question::canonical_bytes`]. Its
    /// [`short`](Sha256Digest::short) form is the end of the identifier; the
    /// store keeps the whole to notice two questions under one identifier.
    #[must_use]
    pub fn digest(&self) -> Sha256Digest {
        Sha256Digest::of(&self.canonical_bytes())
    }
}

#[derive(Serialize, Deserialize)]
struct WireQuestion {
    kind: Kind,
    pages: Vec<PageName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relation: Option<Relation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim: Option<Claim>,
}

impl From<Question> for WireQuestion {
    fn from(question: Question) -> Self {
        let (relation, claim) = match question.subject {
            Subject::Relation(relation) => (Some(relation), None),
            Subject::Claim(claim) => (None, Some(claim)),
        };
        Self {
            kind: question.kind,
            pages: question.pages,
            relation,
            claim,
        }
    }
}

impl TryFrom<WireQuestion> for Question {
    type Error = CandidateError;

    fn try_from(wire: WireQuestion) -> Result<Self, Self::Error> {
        let subject = match (wire.relation, wire.claim) {
            (Some(relation), None) => Subject::Relation(relation),
            (None, Some(claim)) => Subject::Claim(claim),
            _ => return Err(CandidateError::WrongSubject(wire.kind)),
        };
        let question = Self::ordered(wire.kind, wire.pages.clone(), subject.clone())?;
        if question.pages == wire.pages && question.subject == subject {
            Ok(question)
        } else {
            Err(CandidateError::NotCanonical)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(name: &str) -> PageName {
        PageName::new(name).unwrap()
    }

    fn directed(name: &str) -> Relation {
        Relation::Directed(RelationName::new(name).unwrap())
    }

    fn symmetric(name: &str) -> Relation {
        Relation::Symmetric(RelationName::new(name).unwrap())
    }

    #[test]
    fn a_direction_is_kept_and_its_absence_sorts_the_ends() {
        let link = |a, b, r| Question::missing_link(page(a), page(b), r).unwrap();
        assert_ne!(
            link("B", "A", directed("part-of")).digest(),
            link("A", "B", directed("part-of")).digest()
        );
        for relation in [symmetric("related-to"), Relation::Unstated] {
            assert_eq!(link("B", "A", relation.clone()), link("A", "B", relation));
        }
        // By bytes: upper case before lower case, and Z before é.
        assert_eq!(
            link("\u{e9}", "Z", Relation::Unstated).pages(),
            [page("Z"), page("\u{e9}")]
        );
    }

    #[test]
    fn the_middle_stays_in_the_middle() {
        let chain = Question::open_chain(page("C"), page("Z"), page("A"), Relation::Unstated);
        assert_eq!(chain.unwrap().pages(), [page("A"), page("Z"), page("C")]);
        let step = Question::missing_step(
            page("C"),
            Some(page("A")),
            page("B"),
            symmetric("related-to"),
        );
        assert_eq!(step.unwrap().pages(), [page("B"), page("A"), page("C")]);
    }

    #[test]
    fn a_conflict_sorts_its_pages_and_its_symmetric_claim() {
        let claim = |a: &str, b: &str, relation| Claim::Relation {
            subject: page(a),
            relation,
            object: page(b),
        };
        let ask = |pages: &[&str], claim| {
            Question::conflicting_evidence(pages.iter().map(|p| page(p)), claim).unwrap()
        };
        assert_eq!(
            ask(&["Q", "P", "Q"], claim("B", "A", symmetric("related-to"))),
            ask(&["P", "Q"], claim("A", "B", symmetric("related-to")))
        );
        let one_way = ask(&["P"], claim("B", "A", directed("part-of")));
        assert_ne!(one_way, ask(&["P"], claim("A", "B", directed("part-of"))));
        let named: Vec<_> = one_way.named_pages().map(PageName::as_str).collect();
        assert_eq!(named, ["P", "B", "A"]);
    }

    #[test]
    fn what_does_not_fit_the_kind_is_refused() {
        use CandidateError as E;
        let link = |a, b, r| Question::missing_link(page(a), page(b), r);
        assert_eq!(link("A", "A", Relation::Unstated), Err(E::RepeatedPage));
        assert_eq!(
            Question::open_chain(page("A"), page("B"), page("B"), Relation::Unstated),
            Err(E::RepeatedPage)
        );
        assert_eq!(
            Question::missing_step(page("A"), Some(page("A")), page("B"), directed("is-a")),
            Err(E::RepeatedPage)
        );
        for kind in [Kind::MissingStep, Kind::UnexpectedLink] {
            assert_eq!(
                Question::from_parts(
                    kind,
                    vec![page("A"), page("B")],
                    Subject::Relation(Relation::Unstated)
                ),
                Err(E::RelationNotNamed(kind))
            );
        }
        let text = Claim::text_from_nfc("tea is old").unwrap();
        assert_eq!(
            Question::from_parts(
                Kind::MissingLink,
                vec![page("A"), page("B")],
                Subject::Claim(text)
            ),
            Err(E::WrongSubject(Kind::MissingLink))
        );
        assert_eq!(
            Question::from_parts(
                Kind::ConflictingEvidence,
                vec![page("A")],
                Subject::Relation(directed("is-a"))
            ),
            Err(E::WrongSubject(Kind::ConflictingEvidence))
        );
        for (kind, count) in [
            (Kind::ConflictingEvidence, 0),
            (Kind::MissingStep, 1),
            (Kind::MissingStep, 4),
            (Kind::MissingLink, 0),
            (Kind::MissingLink, 3),
            (Kind::UnexpectedLink, 1),
            (Kind::OpenChain, 2),
        ] {
            let pages = (0..count).map(|n| page(&format!("P{n}"))).collect();
            assert_eq!(
                Question::from_parts(kind, pages, Subject::Relation(directed("is-a"))),
                Err(E::PageCount { kind, got: count })
            );
        }
        assert_eq!(Claim::text_from_nfc(" \n"), Err(E::EmptyClaim));
    }

    #[test]
    fn reading_refuses_another_order_and_an_unknown_kind() {
        let read = |json: &str| serde_json::from_str::<Question>(json);
        let good = r#"{"kind":"missing-link","pages":["A","B"],
            "relation":{"name":"unstated","symmetric":true},"added later":1}"#;
        let question = read(good).unwrap();
        assert_eq!(
            read(&serde_json::to_string(&question).unwrap()).unwrap(),
            question
        );
        for (json, part) in [
            (good.replace(r#""A","B""#, r#""B","A""#), "canonical order"),
            (
                good.replace("missing-link", "same-shape"),
                r#"unknown kind of candidate "same-shape""#,
            ),
            (good.replace("true", "false"), "no direction"),
            (good.replace("relation", "relations"), "wrong subject"),
        ] {
            let error = read(&json).unwrap_err().to_string();
            assert!(error.contains(part), "{error}");
        }
        let repeated = r#"{"kind":"conflicting-evidence","pages":["A","A"],
            "claim":{"form":"text","digest":"2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"}}"#;
        assert!(read(repeated)
            .unwrap_err()
            .to_string()
            .contains("canonical order"));
    }

    #[test]
    fn the_direction_of_a_name_is_the_lists() {
        assert!(SYMMETRIC_RELATIONS.windows(2).all(|w| w[0] < w[1]));
        let wrong = CandidateError::WrongSymmetry;
        for (name, listed) in [
            ("contrasts-with", true),
            ("disjoint-with", true),
            ("related-to", true),
            ("same-as", true),
            ("bridges-to", false),
            ("part-of", false),
            ("explicit_link", false),
            ("Same-As", false),
        ] {
            assert!(RelationName::new(name).is_ok());
            let relation = Relation::named(RelationName::new(name).unwrap());
            assert_eq!(!relation.is_directed(), listed, "{name}");
            let read = |symmetric: bool| {
                serde_json::from_str::<Relation>(&format!(
                    r#"{{"name":"{name}","symmetric":{symmetric}}}"#
                ))
            };
            assert_eq!(read(listed).unwrap(), relation);

            // Built by hand against the list: no question takes it.
            let against = if listed {
                directed(name)
            } else {
                symmetric(name)
            };
            assert_eq!(
                Question::missing_link(page("A"), page("B"), against.clone()),
                Err(wrong.clone()),
                "{name}"
            );
            let claim = Claim::Relation {
                subject: page("A"),
                relation: against,
                object: page("B"),
            };
            assert_eq!(
                Question::conflicting_evidence([page("A")], claim),
                Err(wrong.clone()),
                "{name}"
            );
        }
    }

    /// What was written while the list was another one is read as it stands, with the order and
    /// the identifier it had, and is no new question.
    #[test]
    fn a_question_from_before_a_change_of_the_list_is_read() {
        let link = |pages: &str, name: &str, symmetric: bool| {
            format!(
                r#"{{"kind":"missing-link","pages":{pages},"relation":{{"name":"{name}","symmetric":{symmetric}}}}}"#
            )
        };
        let claim = r#"{"kind":"conflicting-evidence","pages":["P"],"claim":{"form":"relation",
            "subject":"B","relation":{"name":"related-to","symmetric":false},"object":"A"}}"#;
        for json in [
            // Taken from the list since, and put on it since.
            link(r#"["A","B"]"#, "part-of", true),
            link(r#"["B","A"]"#, "related-to", false),
            claim.to_string(),
        ] {
            let read: Question = serde_json::from_str(&json).expect(&json);
            let written: serde_json::Value = serde_json::to_value(&read).unwrap();
            let as_it_was: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(written, as_it_was);
            assert_eq!(
                read.check_direction(),
                Err(CandidateError::WrongSymmetry),
                "{json}"
            );
        }
        let out_of_order = link(r#"["B","A"]"#, "part-of", true);
        assert!(serde_json::from_str::<Question>(&out_of_order).is_err());
    }

    #[test]
    fn each_question_has_its_wording() {
        let (a, b, c) = (page("A"), page("B"), page("C"));
        let is_a = directed("is-a");
        let claim = Claim::Relation {
            subject: a.clone(),
            relation: is_a.clone(),
            object: b.clone(),
        };
        let text = Claim::text_from_nfc("tea is old").unwrap();
        let ends = (a.clone(), b.clone());
        let expected = [
            (
                Question::conflicting_evidence([a.clone()], claim),
                QuestionCode::ConflictOnRelation,
            ),
            (
                Question::conflicting_evidence([a.clone()], text),
                QuestionCode::ConflictOnText,
            ),
            (
                Question::missing_step(ends.0.clone(), None, ends.1.clone(), is_a.clone()),
                QuestionCode::StepUnknown,
            ),
            (
                Question::missing_step(a.clone(), Some(c.clone()), b.clone(), is_a.clone()),
                QuestionCode::StepProposed,
            ),
            (
                Question::missing_link(a.clone(), b.clone(), Relation::Unstated),
                QuestionCode::LinkUnstated,
            ),
            (
                Question::missing_link(a.clone(), b.clone(), is_a.clone()),
                QuestionCode::LinkNamed,
            ),
            (
                Question::unexpected_link(ends.0, ends.1, is_a.clone()),
                QuestionCode::RecordedLink,
            ),
            (
                Question::open_chain(a.clone(), b.clone(), c.clone(), Relation::Unstated),
                QuestionCode::ChainUnstated,
            ),
            (
                Question::open_chain(a, b, c, is_a),
                QuestionCode::ChainNamed,
            ),
        ];
        let codes: Vec<_> = expected
            .into_iter()
            .map(|(question, code)| {
                assert_eq!(question.unwrap().code(), code);
                code
            })
            .collect();
        assert_eq!(codes, QuestionCode::ALL);
    }
}
