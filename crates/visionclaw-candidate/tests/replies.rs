//! The replies: what a blind one can hold, and what older readers do.

use std::collections::BTreeSet;

use serde_json::{json, Value};
use visionclaw_candidate::*;

fn page(name: &str) -> PageName {
    PageName::new(name).unwrap()
}

fn id() -> CandidateId {
    CandidateId::new("urn:visionclaw:candidate:sha256-12-0123456789ab").unwrap()
}

fn relation(name: &str) -> RelationName {
    RelationName::new(name).unwrap()
}

fn passages() -> Vec<PassageRef> {
    let excerpt = Excerpt::of(b"Moon clay cracks.", ByteRange::new(0, 9).unwrap()).unwrap();
    let url = WebUrl::new("https://example.org/clay").unwrap();
    vec![
        PassageRef::Page {
            page: page("Kiln Notes"),
            excerpt,
        },
        PassageRef::Page {
            page: page("Rewritten"),
            excerpt,
        },
        PassageRef::Url {
            url: url.clone(),
            excerpt: Some(excerpt),
        },
        PassageRef::Url { url, excerpt: None },
    ]
}

fn full_evidence() -> Evidence {
    Evidence {
        paths: vec![Path::new(vec![RecordedLink {
            from: page("Moon Clay"),
            relation: relation("requires"),
            to: page("Ash Lamp"),
        }])
        .unwrap()],
        passages_for: passages(),
        passages_against: passages(),
        counter: vec![CounterNote {
            code: CounterCode::JoinedByHubs,
            pages: vec![page("Ash Lamp")],
        }],
        disproof: vec![DisproofNote {
            code: DisproofCode::SourceDenies,
            pages: vec![page("Moon Clay")],
        }],
    }
}

fn questions() -> Vec<Question> {
    let claim = Claim::Relation {
        subject: page("Moon Clay"),
        relation: Relation::Directed(relation("requires")),
        object: page("Salt Moss"),
    };
    let text = Claim::text_from_nfc("Moon clay cracks").unwrap();
    vec![
        Question::missing_link(page("Moon Clay"), page("Salt Moss"), Relation::Unstated).unwrap(),
        Question::conflicting_evidence([page("Kiln Notes")], claim).unwrap(),
        Question::conflicting_evidence([page("Kiln Notes")], text).unwrap(),
    ]
}

fn blind(question: Question, evidence: Evidence) -> CandidateBlind {
    CandidateBlind::new(
        id(),
        Sha256Digest::of(b"evidence"),
        true,
        question,
        evidence,
        |page| format!("Title of {page}"),
        |page, _| (page.as_str() != "Rewritten").then(|| "Moon clay".to_string()),
    )
}

fn revealed(candidate: CandidateBlind) -> CandidateRevealed {
    CandidateRevealed {
        candidate,
        findings: vec![FindingView {
            method: MethodRef {
                name: Token::new("planted-method").unwrap(),
                version: Token::new("7").unwrap(),
            },
            generation: Token::new("invented-1").unwrap(),
            finding: Finding {
                score: 0.625,
                simplest: SimplestMethod::NoneFindsIt,
                comparison: None,
                novelty: Some(Novelty::D4),
            },
        }],
        verdicts: vec![VerdictView {
            author: PublicKey::new("a".repeat(64)).unwrap(),
            own: true,
            verdict: Verdict::CannotTell,
            revision: false,
            in_room: false,
            stale: false,
            generation: Token::new("invented-1").unwrap(),
            given_at: 1_798_416_000,
        }],
        verdict_removed: true,
    }
}

fn sent(reply: &CandidateReply) -> Value {
    serde_json::to_value(reply).unwrap()
}

fn top(value: &Value) -> BTreeSet<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

/// T14, the part that needs no server: the published lists are exact.
#[test]
fn a_blind_reply_has_exactly_the_published_keys() {
    let mut seen = BTreeSet::new();
    for question in questions() {
        for evidence in [full_evidence(), Evidence::default()] {
            let reply = sent(&CandidateReply::Blind(blind(question.clone(), evidence)));
            assert_eq!(reply["view"], "blind");
            assert_eq!(top(&reply), BLIND_REPLY_KEYS.iter().copied().collect());
            seen.extend(key_paths(&reply));
        }
    }
    let published: BTreeSet<_> = BLIND_REPLY_KEY_PATHS
        .iter()
        .map(|p| p.to_string())
        .collect();
    assert_eq!(published.len(), BLIND_REPLY_KEY_PATHS.len());
    assert_eq!(seen, published);
}

#[test]
fn a_revealed_reply_adds_only_what_is_listed() {
    let before = blind(questions().remove(0), full_evidence());
    let mut reply = sent(&CandidateReply::Revealed(revealed(before.clone())));
    let expected = BLIND_REPLY_KEYS.iter().chain(REVEALED_ONLY_KEYS).copied();
    assert_eq!(top(&reply), expected.collect());

    // Without them, and with the other `view`, it is the blind reply.
    let fields = reply.as_object_mut().unwrap();
    for key in REVEALED_ONLY_KEYS {
        fields.remove(*key);
    }
    fields.insert("view".into(), json!("blind"));
    assert_eq!(reply, sent(&CandidateReply::Blind(before)));
}

#[test]
fn replies_read_back_and_unknown_fields_are_ignored() {
    let before = blind(questions().remove(1), full_evidence());
    for reply in [
        CandidateReply::Blind(before.clone()),
        CandidateReply::Revealed(revealed(before)),
    ] {
        let mut value = sent(&reply);
        let text = serde_json::to_string(&reply).unwrap();
        assert_eq!(
            serde_json::from_str::<CandidateReply>(&text).unwrap(),
            reply
        );

        value["added later"] = json!({"x": 1});
        value["question"]["added later"] = json!(1);
        value["passagesFor"][0]["reference"]["added later"] = json!(1);
        value["passagesFor"][0]["state"]["added later"] = json!(1);
        assert_eq!(
            serde_json::from_value::<CandidateReply>(value).unwrap(),
            reply
        );
    }
}

#[test]
fn an_unknown_kind_is_refused_by_name() {
    let mut value = sent(&CandidateReply::Blind(blind(
        questions().remove(0),
        full_evidence(),
    )));
    value["question"]["kind"] = json!("same-shape");
    let error = serde_json::from_value::<CandidateReply>(value).unwrap_err();
    assert!(
        error
            .to_string()
            .contains(r#"unknown kind of candidate "same-shape""#),
        "{error}"
    );
}

#[test]
fn passages_say_what_became_of_them() {
    let reply = blind(questions().remove(0), full_evidence());
    let states: Vec<_> = reply.passages_for.iter().map(|p| &p.state).collect();
    let shown = PassageState::Shown {
        text: "Moon clay".into(),
    };
    assert_eq!(
        states,
        [
            &shown,
            &PassageState::PageChanged,
            &PassageState::CopyWithRun,
            &PassageState::NotChecked
        ]
    );
    // Every page named anywhere has its title.
    let titled: Vec<_> = reply.pages.iter().map(|p| p.page.as_str()).collect();
    assert_eq!(
        titled,
        [
            "Ash Lamp",
            "Kiln Notes",
            "Moon Clay",
            "Rewritten",
            "Salt Moss"
        ]
    );
    assert_eq!(reply.missing, [MissingCode::UrlNotChecked]);
}

#[test]
fn the_list_has_no_total() {
    let question = questions().remove(0);
    let list = CandidateList {
        items: vec![CandidateListItem {
            id: id(),
            synthetic: true,
            wording: question.code(),
            pages: question
                .named_pages()
                .map(|page| PageTitle {
                    page: page.clone(),
                    title: page.to_string(),
                })
                .collect(),
            question,
        }],
        more: true,
    };
    let value = serde_json::to_value(&list).unwrap();
    assert_eq!(top(&value), LIST_REPLY_KEYS.iter().copied().collect());
    assert_eq!(
        top(&value["items"][0]),
        LIST_ITEM_KEYS.iter().copied().collect()
    );
    assert_eq!(
        serde_json::from_value::<CandidateList>(value).unwrap(),
        list
    );
}

#[test]
fn a_verdict_is_blind_unless_it_says_otherwise() {
    let basis = Sha256Digest::of(b"evidence");
    let sent = format!(r#"{{"verdict":"worth-pursuing","basis":"{basis}"}}"#);
    let read: VerdictRequest = serde_json::from_str(&sent).unwrap();
    assert_eq!(
        read,
        VerdictRequest {
            verdict: Verdict::WorthPursuing,
            basis,
            revision: false,
            room: None
        }
    );
    assert_eq!(
        serde_json::to_string(&read).unwrap(),
        sent.replace('}', r#","revision":false}"#)
    );
    for bad in [
        sent.replace("worth-pursuing", "maybe"),
        r#"{"verdict":"worth-pursuing"}"#.to_string(),
    ] {
        assert!(
            serde_json::from_str::<VerdictRequest>(&bad).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn a_conflict_says_why_and_shows_only_the_blind_form() {
    let candidate = blind(questions().remove(0), full_evidence());
    let conflict = VerdictConflict::BasisChanged {
        candidate: Box::new(candidate.clone()),
    };
    let value = serde_json::to_value(&conflict).unwrap();
    assert_eq!(value["error"], "basis-changed");
    let mut expected = sent(&CandidateReply::Blind(candidate));
    expected.as_object_mut().unwrap().remove("view");
    assert_eq!(value["candidate"], expected);
    for (conflict, text) in [
        (
            VerdictConflict::AlreadyGiven,
            r#"{"error":"already-given"}"#,
        ),
        (
            VerdictConflict::NothingToRevise,
            r#"{"error":"nothing-to-revise"}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&conflict).unwrap(), text);
    }
}

/// The file that `crates/vault/tests/candidate_draft.rs` gives to `vault propose` is such a draft.
/// The `vault` crate may not link this one (ADR-2005).
#[test]
fn the_draft_that_vault_is_tested_with_is_one() {
    let asked = Question::missing_link(page("Kettle"), page("Teapot"), Relation::Unstated).unwrap();
    let draft = ProposalDraft::new(&asked, "0123456789abcdef0123456789abcdef");
    let tested: Value = serde_json::from_str(include_str!("fixtures/proposal-draft.json")).unwrap();
    assert_eq!(serde_json::to_value(draft).unwrap(), tested);
}
