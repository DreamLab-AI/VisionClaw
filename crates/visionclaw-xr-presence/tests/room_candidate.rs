//! T30 of the co-analysis wiring plan: the optional `candidate` of a room participant, between
//! versions that know it and versions that do not. The cases are in one file that both clients read
//! too.

use serde::Deserialize;
use serde_json::{json, Value};
use visionclaw_xr_presence::{HeadsetSays, Participant, ParticipantState, RoomParticipants};

const CASES: &str = include_str!("../../../tests/room-candidate-parity.json");

fn cases() -> Value {
    serde_json::from_str(CASES).unwrap()
}

/// [`Participant`] as it was at 788b573ac, before the field.
#[derive(Deserialize)]
struct OldParticipant {
    did: String,
    #[serde(default)]
    name: String,
    selected: Option<u32>,
    #[serde(default)]
    held: Vec<u32>,
}

/// [`ParticipantState`] as it was at 788b573ac.
#[derive(Deserialize)]
struct OldState {
    selected: Option<u32>,
    #[serde(default)]
    held: Vec<u32>,
}

#[test]
fn a_list_is_read_with_the_field_and_without_it() {
    for case in cases()["lists"].as_array().unwrap() {
        let people: Vec<Participant> =
            serde_json::from_value(case["participants"].clone()).unwrap();
        let named: Vec<_> = people.iter().map(|p| json!(p.candidate)).collect();
        assert_eq!(Value::from(named), case["candidates"], "{}", case["what"]);
        assert!(people.iter().all(|p| p.selected == Some(7)));
    }
}

#[test]
fn an_older_client_reads_a_list_that_has_it() {
    for case in cases()["lists"].as_array().unwrap() {
        let old: Vec<OldParticipant> =
            serde_json::from_value(case["participants"].clone()).unwrap();
        let new: Vec<Participant> = serde_json::from_value(case["participants"].clone()).unwrap();
        for (old, new) in old.into_iter().zip(new) {
            assert_eq!(
                (old.did, old.name, old.selected, old.held),
                (new.did, new.name, new.selected, new.held)
            );
        }
    }
}

#[test]
fn a_state_is_read_with_the_field_and_without_it_by_newer_and_older_servers() {
    for case in cases()["states"].as_array().unwrap() {
        let new: ParticipantState = serde_json::from_value(case["state"].clone()).unwrap();
        assert_eq!(json!(new.candidate), case["candidate"], "{}", case["what"]);
        let old: OldState = serde_json::from_value(case["state"].clone()).unwrap();
        assert_eq!((old.selected, &old.held), (new.selected, &new.held));
        assert_eq!((new.selected, new.held), (Some(7), vec![8]));
    }
}

/// Whoever has no question open, or is not told of one, sends and gets the bytes of before.
#[test]
fn without_a_question_nothing_has_changed_on_the_wire() {
    let cases = cases();
    for (text, again) in [
        {
            let text = cases["without"]["list"].as_str().unwrap();
            let read: RoomParticipants = serde_json::from_str(text).unwrap();
            (text, serde_json::to_string(&read).unwrap())
        },
        {
            let text = cases["without"]["state"].as_str().unwrap();
            let read: HeadsetSays = serde_json::from_str(text).unwrap();
            (text, serde_json::to_string(&read).unwrap())
        },
    ] {
        assert_eq!(again, text);
    }
}

/// Nothing but the identifier has a place in either: what else a client sends is dropped here.
#[test]
fn a_verdict_has_no_field_to_travel_in() {
    let said = json!({
        "type": "participant_state", "selected": 7,
        "candidate": "urn:visionclaw:candidate:sha256-12-0123456789ab",
        "verdict": "planted-canary", "score": "planted-canary", "revealed": { "x": "planted-canary" },
    });
    let read: HeadsetSays = serde_json::from_value(said).unwrap();
    let kept = serde_json::to_string(&read).unwrap();
    assert!(!kept.contains("planted-canary"), "{kept}");
}
