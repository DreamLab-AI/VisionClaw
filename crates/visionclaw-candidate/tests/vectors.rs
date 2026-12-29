//! T4: the fixed identifiers of `tests/candidate-vectors.json`, which
//! `visionclaw-domain` reads too.

use std::collections::BTreeMap;

use serde::Deserialize;
use visionclaw_candidate::{
    Bundle, BundleCandidate, CandidateId, Claim, Evidence, Finding, Kind, MethodRef, PageName,
    Question, Relation, RelationName, RunHeader, Sha256Digest, SimplestMethod, Subject, Token,
    SYMMETRIC_RELATIONS,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    vectors: Vec<Vector>,
    order_pairs: Vec<OrderPair>,
    text_claims: Vec<TextClaim>,
    runs: Vec<Run>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Vector {
    name: String,
    given: Given,
    canonical_hex: String,
    sha256: Sha256Digest,
    short: String,
    id: CandidateId,
}

/// One missing link asked with its ends as given, and then the other way round.
#[derive(Deserialize)]
struct OrderPair {
    relation: RelationName,
    pages: [PageName; 2],
    ids: [CandidateId; 2],
}

/// The parts before they are put in order.
#[derive(Deserialize)]
struct Given {
    kind: Kind,
    pages: Vec<PageName>,
    relation: Option<Relation>,
    claim: Option<Claim>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextClaim {
    nfc_text: String,
    normalised: String,
    sha256: Sha256Digest,
}

#[derive(Deserialize)]
struct Run {
    generation: Token,
    method: MethodRef,
}

fn file() -> File {
    serde_json::from_str(include_str!("../../../tests/candidate-vectors.json")).unwrap()
}

fn question(given: Given) -> Question {
    let subject = match (given.relation, given.claim) {
        (Some(relation), None) => Subject::Relation(relation),
        (None, Some(claim)) => Subject::Claim(claim),
        _ => panic!("a vector has a relation or a claim"),
    };
    Question::from_parts(given.kind, given.pages, subject).unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn every_vector_gives_its_bytes_and_digest() {
    let mut seen = BTreeMap::new();
    for vector in file().vectors {
        let name = vector.name;
        let kind = vector.given.kind;
        let question = question(vector.given);
        assert_eq!(
            hex(&question.canonical_bytes()),
            vector.canonical_hex,
            "{name}"
        );
        assert_eq!(question.digest(), vector.sha256, "{name}");
        assert_eq!(question.digest().short(), vector.short, "{name}");
        assert!(vector.id.as_str().ends_with(&vector.short), "{name}");

        let json = serde_json::to_string(&question).unwrap();
        let read: Question = serde_json::from_str(&json).unwrap();
        assert_eq!(read.canonical_bytes(), question.canonical_bytes(), "{name}");

        assert_eq!(seen.insert(vector.sha256, kind), None, "{name} is not new");
    }
    for kind in Kind::ALL {
        assert!(seen.values().any(|k| k == kind), "no vector for {kind}");
    }
}

/// A–B and B–A are one question for a symmetric relation and two for a directed one.
#[test]
fn the_order_of_the_ends_counts_only_for_a_directed_relation() {
    let mut symmetric = Vec::new();
    let mut directed = 0;
    for OrderPair {
        relation,
        pages: [a, b],
        ids,
    } in file().order_pairs
    {
        let name = relation.as_str().to_string();
        let relation = Relation::named(relation);
        let digests = [(&a, &b), (&b, &a)].map(|(from, to)| {
            Question::missing_link(from.clone(), to.clone(), relation.clone())
                .unwrap()
                .digest()
        });
        for (digest, id) in digests.iter().zip(&ids) {
            assert!(id.as_str().ends_with(&digest.short()), "{name}");
        }
        if relation.is_directed() {
            assert_ne!(ids[0], ids[1], "{name}");
            directed += 1;
        } else {
            assert_eq!(ids[0], ids[1], "{name}");
            symmetric.push(name);
        }
    }
    assert_eq!(symmetric, SYMMETRIC_RELATIONS, "a vector for each");
    assert!(directed > 0);
}

#[test]
fn claims_in_words_are_normalised_before_they_are_hashed() {
    for claim in file().text_claims {
        assert_eq!(Sha256Digest::of(claim.normalised.as_bytes()), claim.sha256);
        for text in [&claim.nfc_text, &claim.normalised] {
            assert_eq!(
                Claim::text_from_nfc(text).unwrap(),
                Claim::Text {
                    digest: claim.sha256
                }
            );
        }
    }
}

/// The same questions found by two methods on two generations keep their digests.
#[test]
fn generation_and_method_change_nothing() {
    let File { vectors, runs, .. } = file();
    assert_eq!(runs.len(), 2);
    let expected: BTreeMap<_, _> = vectors.iter().map(|v| (v.sha256, ())).collect();
    let questions: Vec<_> = vectors.into_iter().map(|v| question(v.given)).collect();
    let digests: BTreeMap<_, _> = questions
        .iter()
        .flat_map(Question::named_pages)
        .map(|page| (page.clone(), Sha256Digest::of(page.as_str().as_bytes())))
        .collect();
    let mut files = Vec::new();
    for (score, run) in (1_u32..).zip(runs) {
        let candidates = questions
            .iter()
            .map(|question| BundleCandidate {
                question: question.clone(),
                evidence: Evidence::default(),
                finding: Finding {
                    score: f64::from(score),
                    simplest: SimplestMethod::NotChecked,
                    comparison: None,
                    novelty: None,
                },
            })
            .collect();
        let header = RunHeader {
            generation: run.generation,
            synthetic: true,
            method: run.method,
            seed: u64::from(score),
            source_digest: Sha256Digest::of(b"invented"),
        };
        let text = Bundle::new(header, candidates, &digests)
            .unwrap()
            .to_json()
            .unwrap();
        let loaded = Bundle::from_json(&text).unwrap();
        let got: BTreeMap<_, _> = loaded
            .candidates()
            .iter()
            .map(|c| (c.question.digest(), ()))
            .collect();
        assert_eq!(got, expected);
        files.push(text);
    }
    assert_ne!(files[0], files[1]);
}
