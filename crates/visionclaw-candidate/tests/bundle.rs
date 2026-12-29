//! The bundle: the same bytes each time, and refusals.

use std::collections::BTreeMap;

use visionclaw_candidate::{
    Bundle, BundleCandidate, BundleError, ByteRange, CandidateError, Comparison, Evidence, Excerpt,
    Finding, MethodRef, Novelty, PageName, PassageRef, Question, Relation, RelationName, RunHeader,
    Sha256Digest, SimplestMethod, Token, UnreadableClass, BUNDLE_SCHEMA,
};

const FILE: &[u8] = b"Moon clay requires salt moss.";

fn page(name: &str) -> PageName {
    PageName::new(name).unwrap()
}

fn method(name: &str) -> MethodRef {
    MethodRef {
        name: Token::new(name).unwrap(),
        version: Token::new("1").unwrap(),
    }
}

fn run() -> RunHeader {
    RunHeader {
        generation: Token::new("invented-1").unwrap(),
        synthetic: true,
        method: method("shared-neighbours"),
        seed: u64::MAX,
        source_digest: Sha256Digest::of(b"code"),
    }
}

fn candidate(a: &str, b: &str) -> BundleCandidate {
    let excerpt = Excerpt::of(FILE, ByteRange::new(0, 9).unwrap()).unwrap();
    BundleCandidate {
        question: Question::missing_link(page(a), page(b), Relation::Unstated).unwrap(),
        evidence: Evidence {
            passages_for: vec![PassageRef::Page {
                page: page("Kiln Notes"),
                excerpt,
            }],
            ..Evidence::default()
        },
        finding: Finding {
            score: 0.1,
            simplest: SimplestMethod::Found {
                method: method("number-of-links"),
            },
            comparison: Some(Comparison {
                against: method("number-of-links"),
                reviewed: 100,
                gain: 0.07,
                low: 0.01,
                high: 0.13,
            }),
            novelty: Some(Novelty::D3),
        },
    }
}

fn digests() -> BTreeMap<PageName, Sha256Digest> {
    [
        "Ash Lamp",
        "Kiln Notes",
        "Moon Clay",
        "Salt Moss",
        "Not Named",
    ]
    .map(|name| (page(name), Sha256Digest::of(FILE)))
    .into()
}

fn bundle(candidates: Vec<BundleCandidate>) -> Result<Bundle, BundleError> {
    Bundle::new(run(), candidates, &digests())
}

/// Changes the content and gives it a digest that fits again.
fn altered(text: &str, from: &str, to: &str) -> String {
    let content = text.split_once(r#""content":"#).unwrap().1;
    let content = content.strip_suffix('}').unwrap();
    assert!(content.contains(from), "{from} is not in the bundle");
    let content = content.replace(from, to);
    let digest = Sha256Digest::of(content.as_bytes());
    format!(r#"{{"digest":"{digest}","content":{content}}}"#)
}

#[test]
fn the_order_of_finding_does_not_show() {
    let (one, two) = (
        candidate("Moon Clay", "Salt Moss"),
        candidate("Ash Lamp", "Salt Moss"),
    );
    let first = bundle(vec![one.clone(), two.clone()]).unwrap();
    let second = bundle(vec![two, one]).unwrap();
    let text = first.to_json().unwrap();
    assert_eq!(text, second.to_json().unwrap());
    let read = Bundle::from_json(&text).unwrap();
    assert_eq!(read, first);
    assert_eq!(read.to_json().unwrap(), text);

    // Only named pages are listed, and no identifier is in the file.
    let pages: Vec<_> = read.pages().iter().map(|p| p.page.as_str()).collect();
    assert_eq!(pages, ["Ash Lamp", "Kiln Notes", "Moon Clay", "Salt Moss"]);
    assert!(!text.contains("urn:"));
    assert!(read.run().synthetic);
}

#[test]
fn any_changed_byte_of_the_content_is_noticed() {
    let text = bundle(vec![candidate("Moon Clay", "Salt Moss")])
        .unwrap()
        .to_json()
        .unwrap();
    let start = text.find(r#""content":"#).unwrap() + r#""content":"#.len();
    for at in start..text.len() - 1 {
        let mut bytes = text.clone().into_bytes();
        bytes[at] = if bytes[at] == b'1' { b'2' } else { b'1' };
        let changed = String::from_utf8(bytes).unwrap();
        assert!(Bundle::from_json(&changed).is_err(), "byte {at}");
    }
    // White space counts as well: the digest is over the text as written.
    let spaced = text.replacen(r#""run":"#, r#""run": "#, 1);
    assert!(matches!(
        Bundle::from_json(&spaced),
        Err(BundleError::WrongDigest)
    ));
}

#[test]
fn a_bundle_that_does_not_fit_is_refused() {
    let text = bundle(vec![candidate("Moon Clay", "Salt Moss")])
        .unwrap()
        .to_json()
        .unwrap();
    let refused = |from: &str, to: &str| Bundle::from_json(&altered(&text, from, to)).unwrap_err();

    let error = refused(r#""schema":1"#, r#""schema":2,"later":true"#);
    assert!(matches!(error, BundleError::UnknownSchema(2)), "{error}");

    // An unknown kind, a sentence where a code belongs, and one for a relation: told by their
    // place, without repeating them.
    for (from, to) in [
        ("missing-link", "same-shape"),
        ("shared-neighbours", "They look alike to me"),
        (r#""name":"unstated""#, r#""name":"unstated so far""#),
    ] {
        let error = refused(from, to);
        assert!(
            matches!(&error, BundleError::Json(at) if at.class == UnreadableClass::Data),
            "{error}"
        );
        assert!(!format!("{error} {error:?}").contains(to), "{error}");
    }

    let error = refused(r#""low":0.01"#, r#""low":0.5"#);
    assert!(
        matches!(
            error,
            BundleError::Candidate {
                index: 0,
                source: CandidateError::InvalidNumber
            }
        ),
        "{error}"
    );

    // A named page without a digest, and a digest of a page nobody names.
    for to in [
        r#""page":"Kiln Votes","digest""#,
        r#""page":"Kiln Notes 2","digest""#,
    ] {
        let error = refused(r#""page":"Kiln Notes","digest""#, to);
        assert!(matches!(error, BundleError::PageDigests), "{error}");
        assert!(!error.to_string().contains("Kiln"), "{error}");
    }

    // An unknown field changes nothing.
    let later = altered(
        &text,
        r#""synthetic":true"#,
        r#""synthetic":true,"later":"x""#,
    );
    assert_eq!(
        Bundle::from_json(&later).unwrap(),
        Bundle::from_json(&text).unwrap()
    );
}

#[test]
fn a_run_that_cannot_be_written_is_refused() {
    let one = candidate("Moon Clay", "Salt Moss");
    assert!(matches!(
        bundle(vec![one.clone(), candidate("Salt Moss", "Moon Clay")]),
        Err(BundleError::RepeatedQuestion(1))
    ));
    assert!(matches!(
        bundle(vec![candidate("Moon Clay", "No Digest")]),
        Err(BundleError::PageDigests)
    ));
    let mut endless = one;
    endless.finding.score = f64::NAN;
    assert!(matches!(
        bundle(vec![endless]),
        Err(BundleError::Candidate { index: 0, .. })
    ));
    assert!(bundle(vec![]).is_ok());
}

/// The digest of the content is right, and a relation's direction is not the list's.
#[test]
fn a_direction_against_the_list_refuses_the_bundle() {
    let asked = Question::missing_link(
        PageName::new("Moon Clay").unwrap(),
        PageName::new("Salt Moss").unwrap(),
        Relation::named(RelationName::new("same-as").unwrap()),
    )
    .unwrap();
    let mut one = candidate("Moon Clay", "Salt Moss");
    one.question = asked;
    let text = bundle(vec![one]).unwrap().to_json().unwrap();
    assert!(Bundle::from_json(&text).is_ok());
    let changed = altered(
        &text,
        r#""name":"same-as","symmetric":true"#,
        r#""name":"same-as","symmetric":false"#,
    );
    let refused = Bundle::from_json(&changed).unwrap_err();
    assert!(
        matches!(
            &refused,
            BundleError::Candidate {
                index: 0,
                source: CandidateError::WrongSymmetry
            }
        ),
        "{refused}"
    );
}

/// `serde_json` repeats words of the file where a field has the wrong type or an unknown name.
#[test]
fn an_unreadable_file_is_told_by_its_place_alone() {
    const SECRET: &str = "Hidden Cellar";
    for content in [
        format!(r#"{{"schema":"{SECRET}"}}"#),
        format!(r#"{{"schema":{BUNDLE_SCHEMA},"run":"{SECRET}"}}"#),
    ] {
        let digest = Sha256Digest::of(content.as_bytes());
        let file = format!(r#"{{"digest":"{digest}","content":{content}}}"#);
        let refused = Bundle::from_json(&file).unwrap_err();
        assert!(!format!("{refused} {refused:?}").contains(SECRET));
        let BundleError::Json(at) = refused else {
            panic!("{refused}");
        };
        assert_eq!((at.class, at.line), (UnreadableClass::Data, 1));
        assert!(at.column > 1);
    }
    let cut = Bundle::from_json("{").unwrap_err();
    assert_eq!(
        cut.to_string(),
        "the bundle cannot be read: end-of-file error at line 1, column 1"
    );
}
