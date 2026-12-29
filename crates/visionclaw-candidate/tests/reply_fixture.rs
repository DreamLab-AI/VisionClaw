//! `tests/candidate-replies.json` at the root of the repository: every reply and
//! refusal of the candidate routes (ADR-2281), as these types write them. The
//! desktop's readers are tested against it, and the headset's can be.
//!
//! The file is not written by hand. This test fails when it is not what the types
//! produce now. To write it again:
//!
//! ```sh
//! CANDIDATE_REPLIES=write cargo test -p visionclaw-candidate --test reply_fixture
//! ```
//!
//! A 404 has no body and a 204 has none, so neither is in the file. Every page
//! and person in it is made up.

use std::collections::{BTreeMap, BTreeSet};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use visionclaw_candidate::*;

const FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/candidate-replies.json"
);
const GENERATION: &str = "made-up-1";
const ADA: &str = "a1";
const BEN: &str = "b2";

fn page(name: &str) -> PageName {
    PageName::new(name).unwrap()
}

fn token(text: &str) -> Token {
    Token::new(text).unwrap()
}

fn relation(name: &str) -> RelationName {
    RelationName::new(name).unwrap()
}

fn person(pair: &str) -> PublicKey {
    PublicKey::new(pair.repeat(32)).unwrap()
}

fn id(n: u64) -> CandidateId {
    CandidateId::new(format!("urn:visionclaw:candidate:sha256-12-{n:012x}")).unwrap()
}

fn method(name: &str) -> MethodRef {
    MethodRef {
        name: token(name),
        version: token("1"),
    }
}

fn link() -> Question {
    let named = Relation::Directed(relation("heats"));
    Question::missing_link(page("Copper Kettle"), page("Moss Teapot"), named).unwrap()
}

fn unstated() -> Question {
    let (a, b) = (page("Copper Kettle"), page("Tin Tray"));
    Question::missing_link(a, b, Relation::Unstated).unwrap()
}

fn conflict_on_relation() -> Question {
    let claim = Claim::Relation {
        subject: page("Copper Kettle"),
        relation: Relation::Directed(relation("requires")),
        object: page("Salt Spoon"),
    };
    Question::conflicting_evidence([page("Kiln Notes")], claim).unwrap()
}

fn conflict_on_text() -> Question {
    let claim = Claim::text_from_nfc("Moon clay cracks").unwrap();
    Question::conflicting_evidence([page("Kiln Notes")], claim).unwrap()
}

/// A missing step with a page and without one, a recorded link in question, and a
/// chain with and without a relation: with the four above, every way to ask.
fn other_kinds() -> [Question; 5] {
    let (a, b, c) = (
        page("Copper Kettle"),
        page("Iron Stove"),
        page("Moss Teapot"),
    );
    let requires = || Relation::Directed(relation("requires"));
    [
        Question::missing_step(a.clone(), Some(b.clone()), c.clone(), requires()),
        Question::missing_step(a.clone(), None, c.clone(), requires()),
        Question::unexpected_link(a.clone(), c.clone(), requires()),
        Question::open_chain(a.clone(), b.clone(), c.clone(), requires()),
        Question::open_chain(a, b, c, Relation::Unstated),
    ]
    .map(Result::unwrap)
}

/// A passage in each state: shown, changed since, a web page that the run held a
/// copy of, and a web address that nobody checked.
fn passages() -> Vec<PassageRef> {
    let excerpt = Excerpt::of(b"Kettles heat.", ByteRange::new(0, 13).unwrap()).unwrap();
    let url = WebUrl::new("https://example.org/kettles").unwrap();
    vec![
        PassageRef::Page {
            page: page("Copper Kettle"),
            excerpt,
        },
        PassageRef::Page {
            page: page("Rewritten Notes"),
            excerpt,
        },
        PassageRef::Url {
            url: url.clone(),
            excerpt: Some(excerpt),
        },
        PassageRef::Url { url, excerpt: None },
    ]
}

fn evidence() -> Evidence {
    let step = RecordedLink {
        from: page("Copper Kettle"),
        relation: relation("part-of"),
        to: page("Moss Teapot"),
    };
    Evidence {
        paths: vec![Path::new(vec![step]).unwrap()],
        passages_for: passages(),
        passages_against: passages(),
        counter: CounterCode::ALL
            .iter()
            .map(|&code| CounterNote {
                code,
                pages: vec![page("Copper Kettle")],
            })
            .collect(),
        disproof: DisproofCode::ALL
            .iter()
            .map(|&code| DisproofNote {
                code,
                pages: vec![page("Moss Teapot")],
            })
            .collect(),
    }
}

/// Built as the server builds it, so that the titles, the states and the missing
/// parts are the crate's own.
fn blind(n: u64, synthetic: bool, question: Question, evidence: Evidence) -> CandidateBlind {
    CandidateBlind::new(
        id(n),
        Sha256Digest::of(format!("evidence {n}").as_bytes()),
        synthetic,
        question,
        evidence,
        |page| format!("The {page}"),
        |page, _| (page.as_str() != "Rewritten Notes").then(|| "Kettles heat.".to_string()),
    )
}

fn finding(simplest: SimplestMethod, compared: bool, novelty: Option<Novelty>) -> FindingView {
    FindingView {
        method: method("made-up-method"),
        generation: token(GENERATION),
        finding: Finding {
            score: 0.8125,
            simplest,
            comparison: compared.then(|| Comparison {
                against: method("made-up-baseline"),
                reviewed: 50,
                gain: 0.25,
                low: 0.125,
                high: 0.375,
            }),
            novelty,
        },
    }
}

fn verdict(author: &str, verdict: Verdict, later: bool) -> VerdictView {
    VerdictView {
        author: person(author),
        own: author == ADA,
        verdict,
        revision: later,
        in_room: later,
        stale: later,
        generation: token(GENERATION),
        given_at: 1_800_000_000 + u64::from(later),
    }
}

fn revealed(candidate: CandidateBlind) -> CandidateRevealed {
    CandidateRevealed {
        candidate,
        findings: vec![
            finding(
                SimplestMethod::Found {
                    method: method("common-neighbours"),
                },
                true,
                Some(Novelty::D4),
            ),
            finding(SimplestMethod::NoneFindsIt, false, None),
            finding(SimplestMethod::NotChecked, false, Some(Novelty::D0)),
        ],
        verdicts: vec![
            verdict(BEN, Verdict::AlreadyKnown, false),
            verdict(ADA, Verdict::Wrong, false),
            verdict(ADA, Verdict::WorthPursuing, true),
            verdict(BEN, Verdict::CannotTell, true),
        ],
        verdict_removed: true,
    }
}

fn item(n: u64, synthetic: bool, question: Question) -> CandidateListItem {
    let named: BTreeSet<&PageName> = question.named_pages().collect();
    let pages = named.into_iter().map(|page| PageTitle {
        page: page.clone(),
        title: format!("The {page}"),
    });
    CandidateListItem {
        id: id(n),
        synthetic,
        wording: question.code(),
        pages: pages.collect(),
        question,
    }
}

struct Replies {
    lists: Vec<CandidateList>,
    blind: Vec<CandidateReply>,
    revealed: Vec<CandidateReply>,
    conflicts: Vec<VerdictConflict>,
    refusals: Vec<Refusal>,
    draft: ProposalDraft,
}

fn replies() -> Replies {
    let asked = || blind(1, true, link(), evidence());
    let bare = || blind(2, false, unstated(), Evidence::default());
    let others = || (5..).zip(other_kinds());
    let unreadable = Unreadable {
        class: UnreadableClass::Data,
        line: 1,
        column: 120,
    };
    Replies {
        lists: vec![
            CandidateList {
                items: vec![
                    item(1, true, link()),
                    item(2, false, unstated()),
                    item(3, true, conflict_on_relation()),
                    item(4, false, conflict_on_text()),
                ]
                .into_iter()
                .chain(others().map(|(n, question)| item(n, true, question)))
                .collect(),
                more: true,
            },
            CandidateList {
                items: vec![],
                more: false,
            },
        ],
        blind: [
            asked(),
            bare(),
            blind(3, true, conflict_on_relation(), evidence()),
            blind(4, false, conflict_on_text(), Evidence::default()),
        ]
        .into_iter()
        .chain(others().map(|(n, question)| blind(n, true, question, evidence())))
        .map(CandidateReply::Blind)
        .collect(),
        revealed: [revealed(asked()), revealed(bare())]
            .map(CandidateReply::Revealed)
            .into(),
        conflicts: vec![
            VerdictConflict::BasisChanged {
                candidate: Box::new(asked()),
            },
            VerdictConflict::AlreadyGiven,
            VerdictConflict::NothingToRevise,
        ],
        refusals: RefusalCode::ALL
            .iter()
            .map(|&error| Refusal {
                error,
                at: (error == RefusalCode::BundleUnreadable).then_some(unreadable),
            })
            .collect(),
        draft: ProposalDraft::new(&link(), "0123456789abcdef0123456789abcdef"),
    }
}

fn written<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

fn document(replies: &Replies) -> Value {
    let conflicts: BTreeMap<&str, Value> = replies
        .conflicts
        .iter()
        .map(|conflict| (conflict.code().as_str(), written(conflict)))
        .collect();
    let refusals: BTreeMap<&str, Value> = replies
        .refusals
        .iter()
        .map(|refusal| (refusal.error.as_str(), written(refusal)))
        .collect();
    json!({
        "about": "Made-up replies of the candidate routes, written by crates/visionclaw-candidate/tests/reply_fixture.rs. Do not edit by hand.",
        "list": written(&replies.lists),
        "blind": written(&replies.blind),
        "revealed": written(&replies.revealed),
        "conflicts": conflicts,
        "refusals": refusals,
        "proposalDraft": written(&replies.draft),
    })
}

/// Compared as JSON values, so that neither the layout nor the order of keys,
/// which `serde_json`'s features change, counts.
#[test]
fn the_committed_file_is_what_the_types_write() {
    let now = document(&replies());
    if std::env::var("CANDIDATE_REPLIES").as_deref() == Ok("write") {
        let text = serde_json::to_string_pretty(&now).unwrap();
        std::fs::write(FILE, text + "\n").unwrap();
    }
    let text = std::fs::read_to_string(FILE).unwrap_or_default();
    let committed: Value = serde_json::from_str(&text).unwrap_or_default();
    assert!(
        committed == now,
        "tests/candidate-replies.json is not what the types write now; see the head of this test"
    );
}

/// The entries of one part of the file, as an older or a newer reader has them.
fn read_back<T: DeserializeOwned + PartialEq + std::fmt::Debug>(part: &Value, expected: &[T]) {
    let entries: Vec<&Value> = match part {
        Value::Array(list) => list.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => panic!("neither a list nor a map"),
    };
    assert_eq!(entries.len(), expected.len());
    for entry in entries {
        let mut newer = entry.clone();
        newer["added later"] = json!({ "x": 1 });
        let read: T = serde_json::from_value(newer).unwrap();
        assert!(expected.contains(&read), "{read:?}");
    }
}

/// T22 for the types: the file is read back, a field added later is ignored and
/// an unknown kind is refused in words.
#[test]
fn the_types_read_the_file() {
    let replies = replies();
    let file = document(&replies);
    read_back(&file["list"], &replies.lists);
    read_back(&file["blind"], &replies.blind);
    read_back(&file["revealed"], &replies.revealed);
    read_back(&file["conflicts"], &replies.conflicts);
    read_back(&file["refusals"], &replies.refusals);
    read_back(
        &json!([file["proposalDraft"]]),
        std::slice::from_ref(&replies.draft),
    );

    let mut unknown = file["blind"][0].clone();
    unknown["question"]["kind"] = json!("same-shape");
    let error = serde_json::from_value::<CandidateReply>(unknown).unwrap_err();
    assert!(
        error
            .to_string()
            .contains(r#"unknown kind of candidate "same-shape""#),
        "{error}"
    );
}

/// Every kind, and every way to word one, is in the lists and in the replies.
#[test]
fn every_way_to_ask_is_in_the_file() {
    let replies = replies();
    let listed = replies.lists.iter().flat_map(|list| &list.items);
    let listed: BTreeSet<QuestionCode> = listed.map(|item| item.wording).collect();
    let blind = replies.blind.iter().map(|reply| match reply {
        CandidateReply::Blind(blind) => blind.question.code(),
        CandidateReply::Revealed(_) => panic!("blind"),
    });
    let all: BTreeSet<QuestionCode> = QuestionCode::ALL.iter().copied().collect();
    assert_eq!(listed, all);
    assert_eq!(blind.collect::<BTreeSet<_>>(), all);
}

/// The codes that the wording tables are keyed by are those that the types write.
#[test]
fn every_state_and_conflict_has_its_wording_code() {
    let replies = replies();
    let mut states = BTreeSet::new();
    let CandidateReply::Revealed(reply) = &replies.revealed[0] else {
        panic!("revealed");
    };
    let passages = &reply.candidate.passages_for;
    for passage in passages {
        let status = written(&passage.state)["status"].clone();
        match passage.state.not_shown() {
            Some(code) => {
                assert_eq!(status, code.as_str());
                states.insert(code);
            }
            None => assert_eq!(status, "shown"),
        }
    }
    assert_eq!(states.len(), PassageNotShown::ALL.len());

    let mut unnamed = BTreeSet::new();
    for view in &reply.findings {
        let simplest = &view.finding.simplest;
        let status = written(simplest)["status"].clone();
        match simplest.unnamed() {
            Some(code) => {
                assert_eq!(status, code.as_str());
                unnamed.insert(code);
            }
            None => assert_eq!(status, "found"),
        }
    }
    assert_eq!(unnamed.len(), SimplestUnnamed::ALL.len());

    let conflicts: Vec<ConflictCode> = replies.conflicts.iter().map(|c| c.code()).collect();
    assert_eq!(conflicts, ConflictCode::ALL);
    for conflict in &replies.conflicts {
        assert_eq!(written(conflict)["error"], conflict.code().as_str());
    }
}
