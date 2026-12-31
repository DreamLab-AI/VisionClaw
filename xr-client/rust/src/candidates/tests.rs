//! The questions without Godot: every transition, what stays hidden, the words, and the mark.

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use visionclaw_candidate::*;

use super::mark::*;
use super::room::{InRoom, Theirs, ROOM_FETCHES};
use super::state::*;
use super::wording::{self, room_view, view, RoomView, View, LEAF_LINES, QUESTION_LINES};
use crate::render_store::RenderStore;

/// Planted wherever a method, a score or somebody's verdict could show through.
const CANARY: &str = "planted-canary";
const LINK: &str = "urn:visionclaw:candidate:sha256-12-0000000000aa";
const CHAIN: &str = "urn:visionclaw:candidate:sha256-12-0000000000bb";
const LIST: &str = "/api/candidates?limit=20";
const LATER: &str = "urn:visionclaw:candidate:sha256-12-0000000000cc";

fn page(name: &str) -> PageName {
    PageName::new(name).unwrap()
}

fn relation(name: &str) -> RelationName {
    RelationName::new(name).unwrap()
}

fn link() -> Question {
    Question::missing_link(page("Moon Clay"), page("Salt Moss"), Relation::Unstated).unwrap()
}

fn chain() -> Question {
    let asked = Relation::Directed(relation("depends-on"));
    Question::open_chain(
        page("Moon Clay"),
        page("Ash Lamp"),
        page("Salt Moss"),
        asked,
    )
    .unwrap()
}

fn evidence() -> Evidence {
    let excerpt = Excerpt::of(b"Moon clay cracks.", ByteRange::new(0, 9).unwrap()).unwrap();
    let of = |name| PassageRef::Page {
        page: page(name),
        excerpt,
    };
    Evidence {
        paths: vec![Path::new(vec![RecordedLink {
            from: page("Moon Clay"),
            relation: relation("fired-in"),
            to: page("Ash Lamp"),
        }])
        .unwrap()],
        passages_for: vec![of("Kiln Notes"), of("Rewritten")],
        passages_against: vec![PassageRef::Url {
            url: WebUrl::new("https://example.org/clay").unwrap(),
            excerpt: None,
        }],
        counter: vec![CounterNote {
            code: CounterCode::JoinedByHubs,
            pages: vec![page("Ash Lamp")],
        }],
        disproof: vec![],
    }
}

fn blind_with(id: &str, question: Question, basis: &str) -> CandidateBlind {
    CandidateBlind::new(
        CandidateId::new(id).unwrap(),
        Sha256Digest::of(basis.as_bytes()),
        true,
        question,
        evidence(),
        |page| format!("The {page}"),
        |page, _| (page.as_str() != "Rewritten").then(|| "Moon clay cracks".to_string()),
    )
}

fn blind() -> CandidateBlind {
    blind_with(LINK, link(), "first run")
}

fn own(verdict: Verdict, revision: bool) -> VerdictView {
    VerdictView {
        author: PublicKey::new("a".repeat(64)).unwrap(),
        own: true,
        verdict,
        revision,
        in_room: false,
        stale: false,
        generation: Token::new("invented-1").unwrap(),
        given_at: 1_798_416_000 + u64::from(revision),
    }
}

fn revealed(verdicts: Vec<VerdictView>) -> CandidateRevealed {
    CandidateRevealed {
        candidate: blind(),
        findings: vec![FindingView {
            method: MethodRef {
                name: Token::new(CANARY).unwrap(),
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
        verdicts,
        verdict_removed: false,
    }
}

fn text(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).unwrap()
}

fn blind_reply() -> String {
    text(&CandidateReply::Blind(blind()))
}

fn revealed_reply(verdicts: Vec<VerdictView>) -> String {
    text(&CandidateReply::Revealed(revealed(verdicts)))
}

fn list_of(asked: &[(&str, Question)], more: bool) -> String {
    let items = asked.iter().map(|(id, question)| CandidateListItem {
        id: CandidateId::new(*id).unwrap(),
        synthetic: true,
        wording: question.code(),
        pages: vec![],
        question: question.clone(),
    });
    text(&CandidateList {
        items: items.collect(),
        more,
    })
}

fn listed() -> Machine {
    let mut m = Machine::default();
    m.connected();
    assert_eq!(
        m.answered(200, &list_of(&[(LINK, link()), (CHAIN, chain())], false)),
        None
    );
    m
}

fn opened() -> Machine {
    let mut m = listed();
    m.open_item().unwrap();
    m.answered(200, &blind_reply());
    assert!(matches!(m.state(), State::Blind(_)));
    m
}

fn judged() -> Machine {
    let mut m = opened();
    m.give(Verdict::Wrong, None).unwrap();
    m.answered(200, &revealed_reply(vec![own(Verdict::Wrong, false)]));
    assert!(matches!(m.state(), State::Revealed(_)));
    m
}

/// All that a script could read, and all that the machine holds.
fn everything(m: &Machine) -> String {
    format!("{:?} {m:?}", view(m))
}

// --- the feature is there, or it is not ------------------------------------------------

#[test]
fn a_connection_is_asked_once_and_no_feature_shows_nothing() {
    let html = "<!doctype html><title>Something else</title>";
    for (status, body) in [
        (404, ""),
        (403, ""),
        (401, r#"{"error":"unauthorised"}"#),
        (500, ""),
        (0, ""),
        (200, html),
        (200, "{}"),
        (503, html),
        (503, r#"{"error":"something-else"}"#),
    ] {
        let mut m = Machine::default();
        let asked = m.connected();
        assert_eq!(
            (asked.method, asked.path.as_str()),
            ("GET", "/api/candidates?limit=20")
        );
        assert_eq!(asked.body, "");
        assert_eq!(
            view(&m).state,
            "absent",
            "nothing is shown while it is not known"
        );
        assert_eq!(m.answered(status, body), None, "it is not asked again");
        assert_eq!(*m.state(), State::Absent, "{status} {body}");
        let shown = View {
            state: "absent",
            ..View::default()
        };
        assert_eq!(view(&m), shown, "no word, no control");
        for request in [
            m.again(),
            m.step(true),
            m.step(false),
            m.open_item(),
            m.give(Verdict::Wrong, None),
        ] {
            assert_eq!(request, None);
        }
    }
}

#[test]
fn a_server_that_is_not_ready_says_so_and_is_asked_again_on_demand() {
    let mut m = Machine::default();
    m.connected();
    m.answered(503, r#"{"error":"unavailable"}"#);
    assert_eq!(*m.state(), State::Unavailable(Why::Busy));
    let shown = view(&m);
    assert!(shown.can_ask_again && !shown.can_next && !shown.can_open && !shown.can_close);
    assert_eq!(m.again().unwrap().path, "/api/candidates?limit=20");
    assert_eq!(m.again(), None, "one request at a time");
    m.answered(0, "");
    assert_eq!(*m.state(), State::Unavailable(Why::Lost));
    m.again().unwrap();
    m.answered(200, &list_of(&[(LINK, link())], false));
    assert_eq!(*m.state(), State::List);
    // The feature may also be gone by then.
    let mut m = Machine::default();
    m.connected();
    m.answered(503, r#"{"error":"unavailable"}"#);
    m.again();
    m.answered(404, "");
    assert_eq!(*m.state(), State::Absent);
}

#[test]
fn a_list_with_an_unknown_kind_is_not_shown_half() {
    let mut list: Value = serde_json::from_str(&list_of(&[(LINK, link())], false)).unwrap();
    list["items"][0]["question"]["kind"] = json!(CANARY);
    let mut m = Machine::default();
    m.connected();
    m.answered(200, &list.to_string());
    assert_eq!(*m.state(), State::Unavailable(Why::NotUnderstood));
    assert!(!everything(&m).contains(CANARY));
}

#[test]
fn an_empty_list_can_be_asked_for_again() {
    let mut m = Machine::default();
    m.connected();
    m.answered(200, &list_of(&[], false));
    let shown = view(&m);
    assert_eq!((shown.state, shown.question.as_str()), ("list", ""));
    assert!(shown.can_ask_again && !shown.can_open);
    assert!(m.again().is_some());
}

#[test]
fn a_lost_connection_forgets_everything() {
    let mut m = judged();
    m.disconnected();
    assert_eq!(*m.state(), State::Absent);
    assert!(!everything(&m).contains(CANARY));
    assert_eq!(m.answered(200, &blind_reply()), None);
    assert_eq!(*m.state(), State::Absent, "an answer that nobody waits for");
}

// --- the shared room (ADR-2282, point 7) -----------------------------------------------

const ROOM: &str = "urn:visionclaw:room:sha256-12-0123456789ab";

fn id(text: &str) -> CandidateId {
    CandidateId::new(text).unwrap()
}

fn in_room() -> InRoom {
    let mut room = InRoom::default();
    assert!(room.set_room(Some(Token::new(ROOM).unwrap())));
    room
}

fn shows(who: &str, question: &str) -> Theirs {
    Theirs {
        id: id(question),
        who: who.to_string(),
    }
}

/// A question that is not there, and then the list that is still there.
fn erase(m: &mut Machine) {
    let look = m.answered(404, "").unwrap();
    assert_eq!((look.method, look.path.as_str()), ("GET", LIST));
    assert_eq!((m.state(), m.said()), (&State::List, Some(Said::Gone)));
    assert_eq!(m.answered(200, &list_of(&[], false)), None);
    assert!(!m.is_waiting());
}

/// What the client does after each step.
fn tidied(m: &Machine, room: &mut InRoom) -> Option<String> {
    room.tidy(m.opened());
    room.shown().map(|id| id.as_str().to_string())
}

#[test]
fn a_verdict_names_the_room_it_is_given_in_and_none_outside_one() {
    let room = Token::new(ROOM).unwrap();
    for (given_in, sent) in [(Some(&room), json!(ROOM)), (None, Value::Null)] {
        for mut m in [opened(), judged()] {
            let body = m.give(Verdict::CannotTell, given_in).unwrap().body;
            let body: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(body["room"], sent, "{body}");
        }
    }
    // The server does not have this headset in the room: nothing was stored, and it says so.
    let mut m = opened();
    m.give(Verdict::Wrong, Some(&room)).unwrap();
    m.answered(403, r#"{"error":"not-in-room"}"#);
    assert!(matches!(m.state(), State::Blind(_)));
    assert_eq!(view(&m).note, RefusalCode::NotInRoom.wording());
}

#[test]
fn a_question_is_shown_only_on_request_and_only_in_a_room() {
    let m = opened();
    let mut room = InRoom::default();
    room.toggle(m.opened());
    assert_eq!(room.shown(), None, "there is nobody to show it to");
    assert_eq!(room_view(&m, &room), RoomView::default());

    let mut room = in_room();
    assert_eq!(tidied(&m, &mut room), None, "nor by itself");
    let offered = room_view(&m, &room);
    assert_eq!(offered.button, RoomCode::Show.wording());
    assert_eq!(offered.hint, RoomCode::ShowMeans.wording());
    room.toggle(m.opened());
    assert_eq!(tidied(&m, &mut room).as_deref(), Some(LINK));
    let shown = room_view(&m, &room);
    assert!(shown.shown);
    assert_eq!(shown.button, RoomCode::Stop.wording());
    room.toggle(m.opened());
    assert_eq!(room.shown(), None);

    // Another room, or none, is shown nothing.
    for next in [
        None,
        Token::new("urn:visionclaw:room:sha256-12-ba9876543210").ok(),
    ] {
        let mut room = in_room();
        room.toggle(m.opened());
        assert!(room.set_room(next));
        assert_eq!(room.shown(), None);
    }
}

#[test]
fn whatever_becomes_of_a_verdict_the_room_is_told_nothing() {
    let conflict = |code: &str| format!(r#"{{"error":"{code}"}}"#);
    let changed = text(&VerdictConflict::BasisChanged {
        candidate: Box::new(blind_with(LINK, link(), "second run")),
    });
    for (status, body) in [
        (200, revealed_reply(vec![own(Verdict::Wrong, false)])),
        (409, changed),
        (409, conflict("already-given")),
        (403, conflict("not-in-room")),
        (503, conflict("unavailable")),
        (0, String::new()),
    ] {
        let (mut m, mut room) = (opened(), in_room());
        room.toggle(m.opened());
        m.give(Verdict::Wrong, room.room()).unwrap();
        assert_eq!(tidied(&m, &mut room).as_deref(), Some(LINK), "on its way");
        let next = m.answered(status, &body);
        assert_eq!(
            tidied(&m, &mut room).as_deref(),
            Some(LINK),
            "{status} {body}"
        );
        if next.is_some() || m.again().is_some() {
            assert_eq!(
                tidied(&m, &mut room).as_deref(),
                Some(LINK),
                "asked for again"
            );
            m.answered(200, &revealed_reply(vec![own(Verdict::Wrong, false)]));
            assert_eq!(tidied(&m, &mut room).as_deref(), Some(LINK));
        }
        assert!(!format!("{:?}", room.shown()).contains("rong"));
    }
}

#[test]
fn leaving_the_question_takes_it_back() {
    for leave in [
        (|m: &mut Machine| m.close()) as fn(&mut Machine),
        |m| drop(m.step(true)),
        |m| m.disconnected(),
        |m| {
            // It is gone when the verdict arrives.
            m.give(Verdict::Wrong, None);
            m.answered(404, "");
        },
    ] {
        let (mut m, mut room) = (opened(), in_room());
        room.toggle(m.opened());
        leave(&mut m);
        assert_eq!(tidied(&m, &mut room), None);
    }
}

#[test]
fn what_others_show_is_asked_for_with_the_own_key_and_named_only_if_it_is_given() {
    let now = Instant::now();
    let mut m = listed();
    let mut room = in_room();
    assert!(room.heard(vec![shows("Ben", CHAIN), shows("Cleo", LATER)], now));
    assert!(!room.heard(vec![shows("Ben", CHAIN), shows("Cleo", LATER)], now));
    assert_eq!(room_view(&m, &room), RoomView::default(), "not known yet");
    assert_eq!(
        room.ask(now).unwrap().path,
        format!("/api/candidates/{CHAIN}")
    );
    assert_eq!(room.ask(now), None, "one at a time");
    room.answered(404, "", now);
    assert_eq!(room_view(&m, &room), RoomView::default(), "not a word");
    assert_eq!(room.question(), None);

    assert_eq!(
        room.ask(now).unwrap().path,
        format!("/api/candidates/{LATER}")
    );
    let reply = text(&CandidateReply::Blind(blind_with(
        LATER,
        link(),
        "first run",
    )));
    room.answered(200, &reply, now);
    assert!(room.asks_in(now).is_none());
    let (asked, paths) = (link(), evidence().paths);
    let marked = Some((&asked, &paths[..]));
    assert_eq!(room.question(), marked, "it is marked");
    let shown = room_view(&m, &room);
    assert_eq!(shown.button, RoomCode::OpenTheirs.wording());
    assert_eq!(shown.note, "Cleo has a question open in the room.");

    // It is not in the list as far as that was read. The wearer keeps their place there.
    let theirs = room.theirs().unwrap().id.clone();
    let asked = m.open_from_room(&theirs).unwrap();
    assert_eq!(asked.path, format!("/api/candidates/{LATER}"));
    m.answered(200, &reply);
    let open = view(&m);
    assert_eq!((open.state, open.place.as_str()), ("blind", ""));
    assert!(open.can_judge && open.can_close);
    assert_eq!(
        room_view(&m, &room).note,
        "Cleo has this question open too."
    );
    assert_eq!(tidied(&m, &mut room), None, "opening is not showing");
    m.close();
    assert_eq!((m.at(), view(&m).place.as_str()), (0, "Question 1"));

    assert!(room.heard(vec![], now));
    assert_eq!(room.question(), None);
    assert_eq!(room_view(&m, &room), RoomView::default());
}

#[test]
fn nothing_that_an_own_verdict_had_opened_is_kept_for_the_room() {
    let now = Instant::now();
    let mut room = in_room();
    room.heard(vec![shows("Ben", LINK)], now);
    room.ask(now).unwrap();
    let reply = revealed_reply(vec![own(Verdict::Wrong, false)]);
    assert!(reply.contains(CANARY));
    room.answered(200, &reply, now);
    assert_eq!(room.question().map(|(q, _)| q), Some(&link()));
    assert!(!format!("{room:?}").contains(CANARY));
}

#[test]
fn an_answer_that_cannot_be_read_can_be_asked_for_by_opening_it() {
    let now = Instant::now();
    for (status, body) in [(0, ""), (503, ""), (200, "[]")] {
        let mut room = in_room();
        room.heard(vec![shows("Ben", LINK)], now);
        room.ask(now).unwrap();
        room.answered(status, body, now);
        assert!(
            room.asks_in(now).is_none(),
            "it is not asked for again by itself"
        );
        assert_eq!(room.question(), None);
        assert_eq!(room.theirs().map(|t| t.who.as_str()), Some("Ben"));
    }
    // Nor is one that was taken back before the answer came.
    let mut room = in_room();
    room.heard(vec![shows("Ben", CHAIN)], now);
    room.ask(now).unwrap();
    room.heard(vec![], now);
    room.answered(200, &blind_reply(), now);
    assert_eq!((room.theirs(), room.question()), (None, None));
}

/// What a room of one sharer makes this headset ask for: `turns` are what he shows and for how long.
fn asked_while(room: &mut InRoom, now: &mut Instant, turns: &[(Option<&str>, u64)]) -> usize {
    let mut asked = 0;
    for (question, ms) in turns {
        room.heard(question.iter().map(|q| shows("Ben", q)).collect(), *now);
        *now += Duration::from_millis(*ms);
        // The client asks 400 ms after the last change.
        if *ms >= 400 && room.ask(*now).is_some() {
            asked += 1;
            room.answered(200, &blind_reply(), *now);
        }
    }
    asked
}

#[test]
fn two_questions_that_take_turns_are_asked_for_once_each() {
    let (mut room, mut now) = (in_room(), Instant::now());
    // The review of pull request 228 found 98 requests a minute.
    let turns = [
        (Some(LINK), 420),
        (None, 180),
        (Some(CHAIN), 420),
        (None, 180),
    ];
    assert_eq!(asked_while(&mut room, &mut now, &turns.repeat(50)), 2);
    assert_eq!(asked_while(&mut room, &mut now, &turns[..1]), 0);
    // A minute after it was last shown it is another matter: a page of it may have changed.
    let later = [(None, 60_000), (Some(LINK), 420)];
    assert_eq!(asked_while(&mut room, &mut now, &later), 1);
}

#[test]
fn an_answer_that_came_after_the_question_was_taken_back_is_not_kept_for_ever() {
    let (mut room, mut now) = (in_room(), Instant::now());
    room.heard(vec![shows("Ben", LINK)], now);
    room.ask(now).unwrap();
    room.heard(vec![], now);
    room.answered(200, &blind_reply(), now);
    // Nothing was shown since, so nothing but its own time tells how old this answer is.
    now += Duration::from_secs(60);
    assert_eq!(asked_while(&mut room, &mut now, &[(Some(LINK), 420)]), 1);
}

#[test]
fn the_room_makes_a_headset_ask_only_so_often_and_the_next_one_is_told_of_unread() {
    let mut m = listed();
    let (mut room, mut now) = (in_room(), Instant::now());
    let many: Vec<String> = (0..ROOM_FETCHES + 1)
        .map(|n| format!("urn:visionclaw:candidate:sha256-12-{n:012x}"))
        .collect();
    let turns: Vec<_> = many.iter().map(|id| (Some(id.as_str()), 420)).collect();
    let started = now;
    assert_eq!(asked_while(&mut room, &mut now, &turns), ROOM_FETCHES);
    let words = room_view(&m, &room);
    let unread = RoomCode::Unread.wording();
    let told = format!("Ben has a question open in the room. {unread}");
    assert_eq!(words.note, told);
    assert_eq!(words.button, RoomCode::OpenTheirs.wording());
    assert_eq!(room.question(), None, "and it has no mark");
    // Another room does not give more.
    let elsewhere = Token::new("urn:visionclaw:room:sha256-12-ba9876543210").ok();
    assert!(room.set_room(elsewhere));
    let last = many.last().unwrap();
    assert_eq!(asked_while(&mut room, &mut now, &[(Some(last), 420)]), 0);
    // The wearer opens it all the same.
    assert!(m.open_from_room(&id(last)).is_some());
    // The next look is when the first request is a minute old, and then it is read.
    let wait = room.asks_in(now).unwrap();
    assert_eq!(now + wait, started + Duration::from_millis(60_420));
    now += wait;
    assert!(room.ask(now).is_some());
}

#[test]
fn a_question_from_the_room_is_not_opened_over_another_one() {
    let mut m = opened();
    assert_eq!(m.open_from_room(&id(CHAIN)), None);
    let mut m = Machine::default();
    m.connected();
    assert_eq!(m.open_from_room(&id(CHAIN)), None, "the list comes first");
    // One that is in the list is opened at its place there.
    let mut m = listed();
    m.open_from_room(&id(CHAIN)).unwrap();
    assert_eq!((m.at(), m.is_visiting()), (1, false));
    // One that is gone by then leaves the list as it was.
    let mut m = listed();
    m.open_from_room(&id(LATER)).unwrap();
    erase(&mut m);
    assert_eq!(
        (m.at(), m.is_visiting(), m.said()),
        (0, false, Some(Said::Gone))
    );
    assert_eq!(m.item().unwrap().id.as_str(), LINK);
    // One that cannot be shown is asked for again, not the one of the list.
    m.open_from_room(&id(LATER)).unwrap();
    m.answered(0, "");
    assert_eq!(m.opened(), Some(&id(LATER)));
    assert_eq!(m.again().unwrap().path, format!("/api/candidates/{LATER}"));
}

// --- the list -------------------------------------------------------------------------

#[test]
fn next_and_previous_go_through_the_list_and_fetch_more_of_it() {
    let mut m = Machine::default();
    m.connected();
    m.answered(200, &list_of(&[(LINK, link()), (CHAIN, chain())], true));
    assert!(!m.has_previous() && m.has_next());
    assert_eq!(m.step(false), None);
    assert_eq!(m.step(true), None, "it is here already");
    assert_eq!((m.at(), view(&m).place.as_str()), (1, "Question 2"));
    let more = m.step(true).unwrap();
    assert_eq!(more.path, format!("/api/candidates?after={CHAIN}&limit=20"));
    assert_eq!(m.step(true), None, "not twice");
    // One of them moved to the next page meanwhile.
    m.answered(200, &list_of(&[(CHAIN, chain()), (LATER, link())], false));
    assert_eq!((m.at(), m.has_next(), m.has_previous()), (2, false, true));
    assert_eq!(m.item().unwrap().id.as_str(), LATER);
    m.step(false);
    assert_eq!(m.at(), 1);
}

#[test]
fn a_next_page_that_does_not_come_leaves_the_list() {
    for (status, body) in [(503, r#"{"error":"unavailable"}"#), (0, ""), (200, "[]")] {
        let mut m = Machine::default();
        m.connected();
        m.answered(200, &list_of(&[(LINK, link())], true));
        m.step(true).unwrap();
        m.answered(status, body);
        assert_eq!((m.state(), m.at()), (&State::List, 0));
        assert_eq!(m.said(), Some(Said::NoMoreNow));
        assert!(m.has_next(), "it can be tried again");
    }
    let mut m = Machine::default();
    m.connected();
    m.answered(200, &list_of(&[(LINK, link())], true));
    m.step(true).unwrap();
    m.answered(404, "");
    assert_eq!(*m.state(), State::Absent, "the role went");
}

#[test]
fn from_an_open_question_the_next_one_is_opened() {
    let mut m = opened();
    let asked = m.step(true).unwrap();
    assert_eq!(asked.path, format!("/api/candidates/{CHAIN}"));
    assert_eq!(
        m.open_question(),
        None,
        "the mark of the last one goes at once"
    );
    // Back before the answer: the first is opened instead, and nothing of the second is kept.
    let asked = m.step(false).unwrap();
    assert_eq!(asked.path, format!("/api/candidates/{LINK}"));
    m.answered(200, &blind_reply());
    assert_eq!(m.open_question(), Some((&link(), &evidence().paths[..])));
    m.close();
    assert_eq!((m.state(), m.open_question()), (&State::List, None));
}

#[test]
fn a_question_that_is_gone_leaves_the_list() {
    let mut m = listed();
    m.open_item();
    erase(&mut m);
    assert_eq!(m.said(), Some(Said::Gone));
    assert_eq!(m.item().unwrap().id.as_str(), CHAIN);
    m.open_item();
    m.answered(404, "").unwrap();
    // No answer to that look says nothing about the role.
    m.answered(503, "");
    assert_eq!((m.item(), m.said()), (None, Some(Said::Gone)));
    assert!(view(&m).can_ask_again);
    // A press while the list is looked at again does not drop that look.
    let mut m = Machine::default();
    m.connected();
    let three = [(LINK, link()), (CHAIN, chain()), (LATER, link())];
    m.answered(200, &list_of(&three, false));
    m.open_item();
    m.answered(404, "").unwrap();
    assert_eq!((m.step(true), m.at()), (None, 0));
    m.answered(404, "");
    assert_eq!(*m.state(), State::Absent, "the role went");
}

/// A server gives somebody who lost the role a 404 for a question and for the list, and a 403 for a
/// verdict. A 403 for a question is taken the same way.
#[test]
fn who_has_lost_the_role_keeps_no_list_no_number_and_no_choice() {
    let lost: [fn(&mut Machine); 4] = [
        |m| {
            m.open_item().unwrap();
            assert_eq!(m.answered(403, ""), None);
        },
        |m| {
            m.open_item().unwrap();
            assert_eq!(m.answered(404, "").unwrap().path, LIST);
            assert_eq!(m.answered(404, ""), None);
        },
        |m| {
            m.open_item().unwrap();
            m.answered(200, &blind_reply());
            m.give(Verdict::Wrong, None).unwrap();
            assert_eq!(m.answered(403, "Insufficient permissions"), None);
        },
        |m| {
            m.open_item().unwrap();
            m.answered(200, &blind_reply());
            m.give(Verdict::Wrong, None).unwrap();
            assert_eq!(m.answered(404, "").unwrap().path, LIST);
            assert_eq!(m.answered(403, ""), None);
        },
    ];
    for (i, lose) in lost.iter().enumerate() {
        for narrowed in [false, true] {
            let mut m = listed();
            select(&mut m, "Salt Moss");
            m.show_about(narrowed);
            assert_eq!(view(&m).about_button, "About this page (2)");
            lose(&mut m);
            let nothing = View {
                state: "absent",
                ..View::default()
            };
            assert_eq!(view(&m), nothing, "{i}");
            assert!(m.is_empty() && !m.is_narrowed() && !m.is_waiting());
            assert_eq!((m.about_page(), m.step(true)), (None, None));
        }
    }
}

#[test]
fn a_question_that_cannot_be_shown_can_be_asked_for_again_or_left() {
    let other = text(&CandidateReply::Blind(blind_with(CHAIN, chain(), "x")));
    for (status, body, why) in [
        (503, r#"{"error":"unavailable"}"#, Why::Busy),
        (429, "Rate limit exceeded", Why::Busy),
        (0, "", Why::Lost),
        (500, "", Why::NotUnderstood),
        (200, "{", Why::NotUnderstood),
        (200, other.as_str(), Why::NotUnderstood),
    ] {
        let mut m = listed();
        m.open_item();
        m.answered(status, body);
        assert_eq!(*m.state(), State::Unavailable(why), "{status} {body}");
        assert!(m.has_next() && view(&m).can_close);
        assert_eq!(m.again().unwrap().path, format!("/api/candidates/{LINK}"));
        m.answered(200, &blind_reply());
        assert!(matches!(m.state(), State::Blind(_)));
    }
}

// --- blindness ------------------------------------------------------------------------

#[test]
fn nothing_hidden_that_a_blind_reply_carries_is_kept() {
    let mut reply: Value = serde_json::from_str(&blind_reply()).unwrap();
    let hidden: Value =
        serde_json::from_str(&revealed_reply(vec![own(Verdict::Wrong, false)])).unwrap();
    for key in REVEALED_ONLY_KEYS {
        reply[*key] = hidden[*key].clone();
    }
    reply["method"] = json!(CANARY);
    reply["question"]["score"] = json!(CANARY);
    reply["passagesFor"][0]["foundBy"] = json!(CANARY);
    assert!(reply.to_string().matches(CANARY).count() >= 4);
    let mut m = listed();
    m.open_item();
    m.answered(200, &reply.to_string());
    assert!(matches!(m.state(), State::Blind(_)));
    assert!(!everything(&m).contains(CANARY));
    assert_eq!(view(&m).own, "");
    // Nor while the verdict is on its way.
    m.give(Verdict::Wrong, None);
    assert!(!everything(&m).contains(CANARY));
}

#[test]
fn a_revealed_reply_without_an_own_verdict_is_not_shown() {
    let somebody = VerdictView {
        own: false,
        ..own(Verdict::Wrong, false)
    };
    for verdicts in [vec![], vec![somebody]] {
        assert_eq!(
            Revealed::after_own_verdict(revealed(verdicts.clone())),
            None
        );
        let mut m = listed();
        m.open_item();
        m.answered(200, &revealed_reply(verdicts.clone()));
        assert_eq!(*m.state(), State::Unavailable(Why::NotUnderstood));
        assert!(!everything(&m).contains(CANARY));
        let mut m = opened();
        m.give(Verdict::Wrong, None);
        m.answered(200, &revealed_reply(verdicts));
        assert_eq!(*m.state(), State::Unavailable(Why::NotUnderstood));
        assert!(!everything(&m).contains(CANARY));
    }
}

#[test]
fn what_is_not_understood_is_not_quoted() {
    let mut reply: Value = serde_json::from_str(&blind_reply()).unwrap();
    reply["missing"] = json!([CANARY]);
    let mut m = listed();
    m.open_item();
    m.answered(200, &reply.to_string());
    assert_eq!(*m.state(), State::Unavailable(Why::NotUnderstood));
    assert!(!everything(&m).contains(CANARY));
}

// --- the verdict ----------------------------------------------------------------------

#[test]
fn the_first_verdict_is_sent_blind_and_reveals() {
    let mut m = opened();
    assert_eq!(m.first_verdict(), Some(true));
    let sent = m.give(Verdict::CannotTell, None).unwrap();
    assert_eq!(
        (sent.method, sent.path),
        ("POST", format!("/api/candidates/{LINK}/verdicts"))
    );
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    let expected = json!({ "verdict": "cannot-tell", "basis": blind().basis, "revision": false });
    assert_eq!(body, expected, "and no room");
    let shown = view(&m);
    assert_eq!((shown.state, shown.own), ("pending", "cannot-tell"));
    assert!(!shown.can_judge && !shown.can_next && !shown.can_previous && !shown.can_close);
    assert_eq!(
        m.open_question().map(|(q, _)| q),
        Some(&link()),
        "the mark stays"
    );
    assert_eq!((m.give(Verdict::Wrong, None), m.step(true)), (None, None));
    m.close();
    assert_eq!(view(&m).state, "pending");

    m.answered(200, &revealed_reply(vec![own(Verdict::CannotTell, false)]));
    let shown = view(&m);
    assert_eq!((shown.state, shown.own), ("revealed", "cannot-tell"));
    assert!(shown.can_judge && shown.is_revision);
    assert_eq!(shown.leaves[0].heading, "Verdicts");
    assert_eq!(shown.leaves[0].text, "You: Cannot tell.");
    assert!(shown.leaves[1].text.contains(CANARY), "now it may be seen");
}

#[test]
fn a_revision_says_that_it_is_one() {
    let mut m = judged();
    let sent = m.give(Verdict::AlreadyKnown, None).unwrap();
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["revision"], true);
    assert_eq!(view(&m).state, "pending");
    let both = vec![own(Verdict::Wrong, false), own(Verdict::AlreadyKnown, true)];
    m.answered(200, &revealed_reply(both));
    assert_eq!(view(&m).own, "already-known");
}

#[test]
fn a_question_judged_before_opens_revealed() {
    let mut m = listed();
    m.open_item();
    m.answered(200, &revealed_reply(vec![own(Verdict::Wrong, false)]));
    assert_eq!(view(&m).state, "revealed");
}

#[test]
fn evidence_that_changed_is_shown_before_it_is_judged() {
    let fresh = blind_with(LINK, link(), "second run");
    let conflict = text(&VerdictConflict::BasisChanged {
        candidate: Box::new(fresh.clone()),
    });
    let mut planted: Value = serde_json::from_str(&conflict).unwrap();
    planted["candidate"]["findings"] = json!([CANARY]);
    let mut m = opened();
    m.give(Verdict::Wrong, None);
    assert_eq!(m.answered(409, &planted.to_string()), None);
    assert_eq!(*m.state(), State::Conflict(fresh.clone()));
    assert!(!everything(&m).contains(CANARY));
    let shown = view(&m);
    assert_eq!((shown.state, shown.own), ("conflict", ""));
    assert!(
        shown.can_judge && !shown.is_revision && shown.leaves[0].text.contains("verdict was not")
    );
    let again = m.give(Verdict::Wrong, None).unwrap();
    let body: Value = serde_json::from_str(&again.body).unwrap();
    assert_eq!(body["basis"], json!(fresh.basis));

    // A conflict about another question is none.
    let other = blind_with(CHAIN, chain(), "x");
    let mut m = opened();
    m.give(Verdict::Wrong, None);
    let other = text(&VerdictConflict::BasisChanged {
        candidate: Box::new(other),
    });
    assert!(m.answered(409, &other).is_some(), "it looks again");
}

#[test]
fn other_conflicts_are_settled_by_looking_again() {
    let changed = text(&VerdictConflict::BasisChanged {
        candidate: Box::new(blind_with(LINK, link(), "second run")),
    });
    for (mut m, body, said) in [
        (
            opened(),
            r#"{"error":"already-given"}"#.to_string(),
            Said::NotStored(ConflictCode::AlreadyGiven),
        ),
        (
            judged(),
            r#"{"error":"nothing-to-revise"}"#.to_string(),
            Said::NotStored(ConflictCode::NothingToRevise),
        ),
        (
            judged(),
            changed,
            Said::NotStored(ConflictCode::BasisChanged),
        ),
    ] {
        m.give(Verdict::Wrong, None).unwrap();
        let look = m.answered(409, &body).unwrap();
        assert_eq!(
            (look.method, look.path),
            ("GET", format!("/api/candidates/{LINK}"))
        );
        assert!(!everything(&m).contains(CANARY));
        let mut erased = m;
        erased.answered(200, &blind_reply());
        assert!(matches!(erased.state(), State::Blind(_)));
        assert_eq!(erased.said(), Some(said));
        assert_eq!(
            view(&erased).leaves[0].heading,
            "Your verdict was not stored"
        );
    }
    let mut m = opened();
    m.give(Verdict::Wrong, None);
    m.answered(409, "{}");
    assert_eq!(*m.state(), State::Unavailable(Why::NotUnderstood));
}

#[test]
fn a_refused_verdict_leaves_the_question_as_it_was() {
    let refused = |code: &str| json!({ "error": code }).to_string();
    for (status, body, said) in [
        (
            401,
            refused("body-not-signed"),
            Said::RefusedAs(RefusalCode::BodyNotSigned),
        ),
        (401, String::new(), Said::Refused),
        (
            403,
            refused("not-in-room"),
            Said::RefusedAs(RefusalCode::NotInRoom),
        ),
        (
            413,
            refused("too-large"),
            Said::RefusedAs(RefusalCode::TooLarge),
        ),
        (
            422,
            refused("not-understood"),
            Said::RefusedAs(RefusalCode::NotUnderstood),
        ),
    ] {
        for (mut m, name) in [(opened(), "blind"), (judged(), "revealed")] {
            m.give(Verdict::Wrong, None);
            assert_eq!(m.answered(status, &body), None);
            assert_eq!((view(&m).state, m.said()), (name, Some(said)));
            assert!(view(&m).can_judge);
        }
    }
}

#[test]
fn a_verdict_whose_fate_is_unknown_is_looked_up() {
    for (status, body, why) in [
        (0, "", Why::Lost),
        (503, r#"{"error":"unavailable"}"#, Why::Busy),
        (429, "Rate limit exceeded", Why::Busy),
        (500, "", Why::NotUnderstood),
        (200, "", Why::NotUnderstood),
    ] {
        let mut m = opened();
        m.give(Verdict::Wrong, None);
        m.answered(status, body);
        assert_eq!(*m.state(), State::Unavailable(why));
        assert_eq!(m.again().unwrap().path, format!("/api/candidates/{LINK}"));
        m.answered(200, &revealed_reply(vec![own(Verdict::Wrong, false)]));
        assert_eq!(view(&m).state, "revealed");
    }
    let mut m = opened();
    m.give(Verdict::Wrong, None);
    erase(&mut m);
}

/// ADR-2233: the key of a headset may neither erase nor load, so the headset has no way to ask.
#[test]
fn it_asks_only_for_what_the_key_of_a_headset_may_do() {
    let source = concat!(include_str!("state.rs"), include_str!("client.rs"));
    for path in ["verdicts/mine", "verdicts/erase", "/runs", "DELETE"] {
        assert!(!source.contains(path), "{path}");
    }
}

// --- the words ------------------------------------------------------------------------

#[test]
fn a_question_is_one_and_never_calls_a_link_false() {
    let m = opened();
    let shown = view(&m);
    assert_eq!(
        shown.question,
        "Is something missing between The Moon Clay and The Salt Moss?"
    );
    assert_eq!(
        shown.label,
        format!("{SYNTHETIC_LABEL}. {}", wording::EXPERIMENT)
    );
    assert_eq!(
        wording::question(&chain(), &[]),
        "Ash Lamp is linked with Moon Clay and with Salt Moss. \u{201c}depends-on\u{201d} is not \
         recorded between Moon Clay and Salt Moss. Should it be?"
    );
    let claim = Claim::Relation {
        subject: page("Moon Clay"),
        relation: Relation::Directed(relation("requires")),
        object: page("Salt Moss"),
    };
    let asked = Question::conflicting_evidence([page("Kiln Notes")], claim).unwrap();
    assert_eq!(
        wording::question(&asked, &[]),
        "Do these pages disagree about \u{201c}Moon Clay requires Salt Moss\u{201d}?"
    );
}

#[test]
fn a_real_question_is_not_called_made_up() {
    let mut m = listed();
    m.open_item();
    let real = CandidateBlind {
        synthetic: false,
        ..blind()
    };
    m.answered(200, &text(&CandidateReply::Blind(real)));
    assert_eq!(view(&m).label, wording::EXPERIMENT);
}

#[test]
fn long_titles_never_cost_the_end_of_the_question() {
    for letter in ["W", "名", "a b "] {
        let long = |n: &str| page(&format!("{n}{}", letter.repeat(200)));
        let asked = Relation::Directed(relation(&"m".repeat(64)));
        let asked = Question::open_chain(long("1"), long("2"), long("3"), asked).unwrap();
        let words = wording::question(&asked, &[]);
        assert!(words.ends_with("Should it be?"), "{words}");
        assert!(words.contains('1') && words.contains('2') && words.contains('3'));
    }
    let asked = Question::open_chain(
        page(&"Ash ".repeat(60)),
        page(&"Lamp ".repeat(60)),
        page(&"Moss ".repeat(60)),
        Relation::Directed(relation("depends-on")),
    );
    let words = wording::question(&asked.unwrap(), &[]);
    assert!(wording::question_lines(&words) <= QUESTION_LINES, "{words}");
}

#[test]
fn a_title_with_braces_is_only_a_title() {
    let titles = [PageTitle {
        page: page("Moon Clay"),
        title: "{other} {".into(),
    }];
    let words = wording::question(&link(), &titles);
    assert_eq!(
        words,
        "Is something missing between {other} { and Salt Moss?"
    );
}

#[test]
fn the_evidence_is_paged_and_says_what_is_missing() {
    let mut long = blind();
    long.passages_for[0].state = PassageState::Shown {
        text: "Moon clay cracks when it dries. ".repeat(40),
    };
    let mut m = listed();
    m.open_item();
    m.answered(200, &text(&CandidateReply::Blind(long)));
    let leaves = view(&m).leaves;
    assert!(leaves
        .iter()
        .all(|l| (1..=LEAF_LINES).contains(&l.text.lines().count())));
    assert_eq!(leaves[0].heading, "Passage for it, 1 of 2 · The Kiln Notes");
    assert_eq!(
        leaves[1].heading,
        "Passage for it, 1 of 2 · The Kiln Notes, continued"
    );
    let told: Vec<_> = leaves
        .iter()
        .filter(|l| l.heading.starts_with("Passage for it, 1"))
        .collect();
    let words: usize = told.iter().map(|l| l.text.split_whitespace().count()).sum();
    assert_eq!(words, 240, "no word is lost");
    let of = |heading: &str| {
        &leaves
            .iter()
            .find(|l| l.heading.starts_with(heading))
            .unwrap()
            .text
    };
    assert!(of("Passage for it, 2 of 2 · The Rewritten").contains("changed since the run"));
    assert!(of("Passage against it, 1 of 1 · a web source").contains("https://example.org/clay"));
    assert!(of("Also against it").contains("links to very many others: The Ash Lamp."));
    assert_eq!(
        of("Recorded links"),
        "The Moon Clay · fired-in · The Ash Lamp"
    );
    assert!(of("What is missing").contains("What would disprove it is not stated."));
    assert!(leaves.iter().all(|l| l.heading != "What would disprove it"));
}

// --- the mark -------------------------------------------------------------------------

const HERE: Xf12 = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
type Xf12 = [f32; 12];
const KNOWLEDGE: i64 = 1;
const ONTOLOGY: i64 = 2;

/// Nodes with ids from 1, their pages and places, drawn in the slot of knowledge.
fn store(nodes: &[(&str, [f32; 3])]) -> RenderStore {
    let mut s = RenderStore::default();
    for (i, (name, at)) in nodes.iter().enumerate() {
        let id = i as u32 + 1;
        s.upsert(id, *at, 0, 0.0, 0.0);
        s.set_meta(
            id,
            (*name).into(),
            format!("The {name}"),
            "page".into(),
            String::new(),
        );
    }
    draw(
        &mut s,
        KNOWLEDGE,
        &(1..=nodes.len() as i32).collect::<Vec<_>>(),
    );
    s
}

fn draw(s: &mut RenderStore, slot: i64, ids: &[i32]) {
    s.select_pack_slot(slot);
    s.build_node_buffer(ids, 1.0, 1.0, 1.0);
}

fn volume(store: &RenderStore, slot: i64, xf: Xf12) -> Volume<'_> {
    Volume {
        store,
        slot,
        xf,
        node_radius: 0.005,
        sizes: (1.0, 1.0),
    }
}

fn shapes(mark: &Mark, shape: Shape) -> Vec<[f32; 3]> {
    let glyphs = mark.buffer().chunks_exact(STRIDE);
    glyphs
        .filter(|g| g[12] == shape as u8 as f32)
        .map(|g| [g[3], g[7], g[11]])
        .collect()
}

fn three() -> RenderStore {
    store(&[
        ("Moon Clay", [0.0, 1.0, 0.0]),
        ("Ash Lamp", [0.5, 1.4, 0.0]),
        ("Salt Moss", [1.0, 1.0, 0.0]),
        ("Tray", [2.0, 1.0, 0.0]),
    ])
}

#[test]
fn a_missing_link_is_two_rings_and_a_row_with_a_gap() {
    let s = three();
    let mut mark = Mark::default();
    mark.set_question(Some((&link(), &[])));
    assert!(mark.update(&[volume(&s, KNOWLEDGE, HERE)]));
    assert_eq!(
        shapes(&mark, Shape::Ring),
        [[0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]
    );
    assert_eq!(mark.pages_marked(), (2, 2));
    let ask = shapes(&mark, Shape::Ask);
    assert_eq!(ask.len(), 1);
    assert!(
        (ask[0][0] - 0.5).abs() < 1e-5 && ask[0][1] > 1.1,
        "over the straight line: {ask:?}"
    );
    let dots = shapes(&mark, Shape::Dot);
    let room = (0.5 - GAP_M - RING_LEAST_M) / PITCH_M;
    assert_eq!(dots.len(), 2 * room as usize, "what a metre has room for");
    assert!(room as usize >= 6, "a row, and not a few dots: {room}");
    for (i, d) in dots.iter().enumerate() {
        assert!((d[0] - 0.5).abs() >= GAP_M, "the gap is free: {d:?}");
        assert!(
            d[0] > RING_LEAST_M && d[0] < 1.0 - RING_LEAST_M,
            "clear of the rings: {d:?}"
        );
        for e in &dots[i + 1..] {
            let apart = (d[0] - e[0]).hypot(d[1] - e[1]);
            assert!(apart > 2.5 * DOT_M, "separate dots: {apart}");
        }
    }
    let (low, high) = mark.bounds().unwrap();
    assert!(low[0] < -RING_LEAST_M && high[0] > 1.0 + RING_LEAST_M && high[1] > ask[0][1]);
}

#[test]
fn each_kind_of_question_has_its_mark() {
    let s = three();
    let requires = || Relation::Directed(relation("requires"));
    let text = Claim::text_from_nfc("Moon clay cracks").unwrap();
    let claim = Claim::Relation {
        subject: page("Moon Clay"),
        relation: requires(),
        object: page("Salt Moss"),
    };
    let (a, b, c) = (
        || page("Moon Clay"),
        || page("Ash Lamp"),
        || page("Salt Moss"),
    );
    for (question, rings, asks, dotted) in [
        // The pages that only the claim names are marked too.
        (
            Question::conflicting_evidence([page("Tray"), b()], claim),
            4,
            0,
            false,
        ),
        (
            Question::conflicting_evidence([a(), b()], text),
            2,
            0,
            false,
        ),
        (
            Question::missing_step(a(), None, c(), requires()),
            2,
            1,
            true,
        ),
        (
            Question::missing_step(a(), Some(b()), c(), requires()),
            3,
            2,
            true,
        ),
        (Question::missing_link(a(), c(), requires()), 2, 1, true),
        (Question::unexpected_link(a(), c(), requires()), 2, 1, false),
        (Question::open_chain(a(), b(), c(), requires()), 3, 1, true),
    ] {
        let question = question.unwrap();
        let mut mark = Mark::default();
        mark.set_question(Some((&question, &[])));
        mark.update(&[volume(&s, KNOWLEDGE, HERE)]);
        let of = |shape| shapes(&mark, shape).len();
        assert_eq!(
            (of(Shape::Ring), of(Shape::Ask)),
            (rings, asks),
            "{question:?}"
        );
        assert_eq!(of(Shape::Dot) > 0, dotted, "{question:?}");
    }
}

#[test]
fn the_half_of_a_missing_step_that_is_recorded_is_left_to_the_graph() {
    let s = three();
    let (a, b, c) = ("Moon Clay", "Ash Lamp", "Salt Moss");
    let requires = Relation::Directed(relation("requires"));
    let question = Question::missing_step(page(a), Some(page(b)), page(c), requires).unwrap();
    let whole = (a, "requires", c);
    let (first, second) = ((a, "requires", b), (b, "requires", c));
    // Whether each half has a row. The step is at 0.5 m, in the middle.
    let rows = |links: &[(&str, &str, &str)]| {
        let paths: Vec<Path> = links
            .iter()
            .map(|&(from, name, to)| {
                let (from, relation, to) = (page(from), relation(name), page(to));
                Path::new(vec![RecordedLink { from, relation, to }]).unwrap()
            })
            .collect();
        let mut mark = Mark::default();
        mark.set_question(Some((&question, &paths)));
        mark.update(&[volume(&s, KNOWLEDGE, HERE)]);
        assert_eq!(shapes(&mark, Shape::Ring).len(), 3, "each page has a ring");
        let (asks, dots) = (shapes(&mark, Shape::Ask), shapes(&mark, Shape::Dot));
        [asks, dots].map(|at| (at.iter().any(|p| p[0] < 0.5), at.iter().any(|p| p[0] > 0.5)))
    };
    assert_eq!(rows(&[whole, first]), [(false, true); 2]);
    assert_eq!(rows(&[whole, second]), [(true, false); 2]);
    // Neither, both, and links that are not the half: another relation, or the other way round.
    for told_nothing in [
        &[whole][..],
        &[whole, first, second],
        &[whole, (a, "near", b)],
        &[whole, (b, "requires", a)],
    ] {
        assert_eq!(rows(told_nothing), [(true, true); 2], "{told_nothing:?}");
    }
}

#[test]
fn only_nodes_that_are_shown_are_marked() {
    let mut s = three();
    let mut mark = Mark::default();
    mark.set_question(Some((&chain(), &[])));
    draw(&mut s, KNOWLEDGE, &[1, 2, 4]);
    mark.update(&[volume(&s, KNOWLEDGE, HERE)]);
    assert_eq!(shapes(&mark, Shape::Ring).len(), 2);
    assert!(shapes(&mark, Shape::Dot).is_empty() && shapes(&mark, Shape::Ask).is_empty());
    assert_eq!(mark.pages_marked(), (2, 3));
    // A proposed step that is not drawn leaves one row, between the ends.
    let requires = Relation::Directed(relation("requires"));
    let step = Some(page("Tray Two"));
    let asked = Question::missing_step(page("Moon Clay"), step, page("Ash Lamp"), requires);
    let mut open = Mark::default();
    open.set_question(Some((&asked.unwrap(), &[])));
    open.update(&[volume(&s, KNOWLEDGE, HERE)]);
    assert_eq!(shapes(&open, Shape::Ask).len(), 1);
    // Its volume is hidden.
    assert!(mark.update(&[]));
    assert!(mark.buffer().is_empty() && mark.bounds().is_none());
    draw(&mut s, KNOWLEDGE, &[1, 2, 3, 4]);
    mark.update(&[volume(&s, KNOWLEDGE, HERE)]);
    assert_eq!(mark.pages_marked(), (3, 3));
    // Folded into another node it is not drawn itself, and that node is not in question.
    s.set_fold_plan(&[], &[3], &[4]);
    for _ in 0..200 {
        s.hunt_grabs(0.5, &[]);
    }
    draw(&mut s, KNOWLEDGE, &[1, 2, 3, 4]);
    mark.update(&[volume(&s, KNOWLEDGE, HERE)]);
    assert_eq!(mark.pages_marked(), (2, 3));
}

#[test]
fn a_page_shown_twice_has_a_ring_at_each_and_a_row_where_both_ends_are() {
    let mut s = three();
    s.upsert(9, [0.0, 0.0, 0.0], 0, 0.0, 0.0);
    s.set_meta(
        9,
        "Moon Clay".into(),
        "Moon Clay".into(),
        "owl_class".into(),
        String::new(),
    );
    draw(&mut s, ONTOLOGY, &[9]);
    draw(&mut s, KNOWLEDGE, &[1, 2, 3, 4]);
    let mut mark = Mark::default();
    mark.set_question(Some((&link(), &[])));
    let aside = [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    mark.update(&[volume(&s, ONTOLOGY, aside), volume(&s, KNOWLEDGE, HERE)]);
    assert_eq!(mark.times_looked_up(), 1, "both volumes are of one store");
    assert_eq!(shapes(&mark, Shape::Ring).len(), 3);
    assert!(shapes(&mark, Shape::Ring).contains(&[5.0, 0.0, 0.0]));
    let ask = shapes(&mark, Shape::Ask);
    assert!(ask.len() == 1 && (ask[0][0] - 0.5).abs() < 1e-5, "{ask:?}");
}

#[test]
fn the_mark_is_placed_only_when_something_changed() {
    let mut s = three();
    let mut mark = Mark::default();
    for _ in 0..100 {
        assert!(!mark.update(&[volume(&s, KNOWLEDGE, HERE)]));
    }
    assert_eq!(
        (mark.times_placed(), mark.times_looked_up()),
        (0, 0),
        "nothing without a question"
    );

    mark.set_question(Some((&link(), &[])));
    let settle = |mark: &mut Mark, s: &RenderStore, xf: Xf12| {
        let changed = mark.update(&[volume(s, KNOWLEDGE, xf)]);
        for _ in 0..100 {
            mark.set_question(Some((&link(), &[])));
            assert!(!mark.update(&[volume(s, KNOWLEDGE, xf)]));
        }
        (changed, mark.times_placed(), mark.times_looked_up())
    };
    assert_eq!(settle(&mut mark, &s, HERE), (true, 1, 1));
    // A node of the question moved.
    s.upsert(3, [1.0, 2.0, 0.0], 0, 0.0, 0.0);
    s.hunt_grabs(1.0, &[]);
    assert_eq!(settle(&mut mark, &s, HERE), (true, 2, 1));
    // Another node moved: not this mark's concern.
    s.upsert(4, [3.0, 2.0, 0.0], 0, 0.0, 0.0);
    s.hunt_grabs(1.0, &[]);
    assert_eq!(settle(&mut mark, &s, HERE), (false, 2, 1));
    // The box was carried elsewhere.
    let mut moved = HERE;
    moved[3] = 0.5;
    assert_eq!(settle(&mut mark, &s, moved), (true, 3, 1));
    // Names came: searched once more, and nothing is different.
    s.set_meta(
        4,
        "Tray".into(),
        "Tray".into(),
        "page".into(),
        String::new(),
    );
    assert_eq!(settle(&mut mark, &s, moved), (false, 3, 2));
    // The question was closed.
    mark.set_question(None);
    assert!(mark.buffer().is_empty() && !mark.is_on());
    assert!(!mark.update(&[volume(&s, KNOWLEDGE, moved)]));
}

#[test]
fn ends_close_together_or_one_over_the_other_still_have_a_mark() {
    for b in [[0.0, 1.0, 0.0], [0.03, 1.0, 0.0], [0.0, 2.0, 0.0]] {
        let s = store(&[("Moon Clay", [0.0, 1.0, 0.0]), ("Salt Moss", b)]);
        let mut mark = Mark::default();
        mark.set_question(Some((&link(), &[])));
        mark.update(&[volume(&s, KNOWLEDGE, HERE)]);
        assert!(mark.buffer().iter().all(|n| n.is_finite()), "{b:?}");
        assert_eq!(shapes(&mark, Shape::Ask).len(), 1);
    }
}

// --- the questions about the selected page (ADR-2282, point 9) ------------------------------

/// `tests/questions-about-page.json`, which the desktop reads too.
fn about_page() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/questions-about-page.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The number that an identifier ends with.
fn number_of(id: &CandidateId) -> u64 {
    u64::from_str_radix(id.as_str().rsplit('-').next().unwrap(), 16).unwrap()
}

/// The first `most` questions that the wearer comes past from the start of the list. Nothing is asked
/// for on the way, and they are at the first one afterwards.
fn walked(m: &mut Machine, most: usize) -> Vec<u64> {
    let mut seen = Vec::new();
    while m.has_previous() {
        assert_eq!(m.step(false), None);
    }
    while let Some(item) = m.item() {
        seen.push(number_of(&item.id));
        if seen.len() >= most || !m.has_next() {
            break;
        }
        assert_eq!(m.step(true), None);
    }
    while m.has_previous() {
        assert_eq!(m.step(false), None);
    }
    seen
}

fn select(m: &mut Machine, page: &str) -> bool {
    m.select_page(Some(page.to_string()))
}

/// Narrowed to the questions about `page`.
fn narrowed_to(page: &str, mut m: Machine) -> Machine {
    select(&mut m, page);
    m.show_about(true);
    assert!(m.is_narrowed());
    m
}

#[test]
fn the_questions_about_a_page_are_those_of_the_shared_fixture() {
    let fixture = about_page();
    let words = &fixture["words"];
    let filled = |key: &str| words[key].as_str().unwrap().replace("{n}", "7");
    assert_eq!(wording::ALL_QUESTIONS, words["all"]);
    assert_eq!(wording::MORE_QUESTIONS, words["more"]);
    assert_eq!(wording::NONE_ABOUT, words["none"]);
    assert_eq!(wording::NONE_ABOUT_SO_FAR, words["noneSoFar"]);
    assert_eq!(wording::about(7, false), filled("about"));
    assert_eq!(wording::about(7, true), filled("aboutSoFar"));

    let whole = examples()["list"][0].clone();
    let read = |more: bool| {
        let mut list = whole.clone();
        list["more"] = json!(more);
        let mut m = Machine::default();
        m.connected();
        m.answered(200, &list.to_string());
        m
    };
    for case in fixture["names"].as_array().unwrap() {
        let wanted: Vec<u64> = serde_json::from_value(case["questions"].clone()).unwrap();
        let mut m = narrowed_to(case["page"].as_str().unwrap(), read(false));
        assert_eq!(m.about_page(), Some((wanted.len(), false)));
        assert_eq!(walked(&mut m, wanted.len() + 1), wanted, "{case}");
    }
    for walk in fixture["walks"].as_array().unwrap() {
        let more = walk["more"].as_bool().unwrap();
        let mut m = read(more);
        for step in walk["steps"].as_array().unwrap() {
            let (what, does) = (&step["do"], step["do"].as_object().unwrap());
            if let Some(page) = does.get("select") {
                m.select_page(page.as_str().map(str::to_string));
            }
            if let Some(about) = does.get("about") {
                m.show_about(about.as_bool().unwrap());
            }
            if let Some(erased) = does.get("erased") {
                while number_of(&m.item().unwrap().id) != *erased {
                    assert_eq!(m.step(true), None);
                }
                m.open_item().unwrap();
                erase(&mut m);
            }
            let wanted: Vec<u64> = serde_json::from_value(step["shown"].clone()).unwrap();
            // One further, to see that there is no other; with more to read that would ask for it.
            // A narrowed list never asks.
            let most = wanted.len() + usize::from(!more || m.is_narrowed());
            assert_eq!(walked(&mut m, most), wanted, "{what}");
            let shown = view(&m);
            assert_eq!(
                shown.about_button,
                step["offer"].as_str().unwrap_or_default(),
                "{what}"
            );
            if let Some(none) = step["none"].as_str() {
                assert_eq!((shown.note.as_str(), shown.question.as_str()), (none, ""));
                assert!(!shown.can_open && !shown.can_ask_again, "{what}");
                assert!(!shown.can_next && !shown.can_previous, "{what}");
            }
        }
    }
}

/// More of the list, the first of it not about "Ash Lamp".
const OTHER: &str = "urn:visionclaw:candidate:sha256-12-0000000000bc";
fn rest_of_list() -> String {
    list_of(&[(OTHER, link()), (LATER, chain())], false)
}

#[test]
fn nothing_is_sent_because_a_page_is_selected_or_the_list_narrowed() {
    // The last question about the page is not the last of the list, and the first of the new ones is
    // about another page, so whatever went by the narrowed list would show.
    let begin = || {
        let mut m = Machine::default();
        m.connected();
        m.answered(200, &list_of(&[(CHAIN, chain()), (LINK, link())], true));
        m
    };
    let open = |m: &mut Machine, id: &str, asked: Question| {
        let request = m.open_item().unwrap();
        let reply = CandidateReply::Blind(blind_with(id, asked, "x"));
        m.answered(200, &text(&reply));
        request
    };
    // Both open CHAIN, close it, read on, open LATER and judge it.
    let mut m = begin();
    let mut whole = vec![open(&mut m, CHAIN, chain())];
    m.close();
    assert_eq!(m.step(true), None, "one more was read already");
    whole.push(m.step(true).unwrap());
    assert_eq!(m.answered(200, &rest_of_list()), None);
    assert_eq!(m.step(true), None);
    whole.push(open(&mut m, LATER, chain()));
    whole.push(m.give(Verdict::Wrong, None).unwrap());

    let mut m = narrowed_to("Ash Lamp", begin());
    let mut narrowed = vec![open(&mut m, CHAIN, chain())];
    assert!(!m.has_next() && !m.has_more());
    assert_eq!((m.step(true), m.read_more()), (None, None), "with one open");
    m.close();
    assert!(!m.has_next(), "the whole list would only step on here");
    assert_eq!(m.step(true), None);
    let shown = view(&m);
    assert_eq!(
        (shown.more_button, shown.can_read_more),
        ("More questions", true)
    );
    narrowed.push(m.read_more().unwrap());
    let shown = view(&m);
    assert_eq!(
        (shown.more_button, shown.can_read_more),
        ("More questions", false)
    );
    assert_eq!((m.read_more(), m.step(true)), (None, None), "not twice");
    assert_eq!(
        m.answered(200, &rest_of_list()),
        None,
        "nothing is opened by itself"
    );
    assert_eq!(
        (m.state(), m.item().unwrap().id.as_str()),
        (&State::List, LATER)
    );
    assert_eq!(view(&m).more_button, "", "the list was read to its end");
    narrowed.push(open(&mut m, LATER, chain()));
    narrowed.push(m.give(Verdict::Wrong, None).unwrap());
    assert_eq!(narrowed, whole);

    // Next at the end of the whole list, and narrowed before the answer: nothing is opened either.
    let mut m = begin();
    m.step(true);
    open(&mut m, LINK, link());
    m.step(true).unwrap();
    let mut m = narrowed_to("Ash Lamp", m);
    assert_eq!(m.answered(200, &rest_of_list()), None);
    assert_eq!(m.opened(), Some(&id(LINK)), "what is open stays so");
    // The whole list has no such button, also while the server has more of it.
    let mut m = narrowed_to("Ash Lamp", begin());
    assert!(m.has_more());
    m.show_about(false);
    assert!(m.about_page().unwrap().1);
    assert_eq!((view(&m).more_button, m.read_more()), ("", None));
}

/// What the wearer does, and the server's answer.
#[derive(Debug, Clone, Copy)]
enum Act {
    Next,
    Previous,
    Open,
    Close,
    Judge,
    ShowRoom,
    Answer,
}

/// A headset in a room, with a server that has five questions and gives two of them at a time.
struct Visit {
    m: Machine,
    room: InRoom,
    asked: Option<Request>,
    judged: Vec<String>,
}

impl Visit {
    const ALL: [(&'static str, fn() -> Question); 5] = [
        (LINK, link),
        ("urn:visionclaw:candidate:sha256-12-0000000000ab", chain),
        (CHAIN, chain),
        (OTHER, link),
        (LATER, chain),
    ];

    fn new() -> Self {
        let mut m = Machine::default();
        let asked = Some(m.connected());
        let (room, judged) = (in_room(), Vec::new());
        let mut visit = Self {
            m,
            room,
            asked,
            judged,
        };
        visit.act(Act::Answer);
        visit
    }

    fn reply(&mut self, asked: &Request) -> String {
        let rest = asked.path.strip_prefix("/api/candidates").unwrap();
        if let Some(query) = rest.strip_prefix('?') {
            let after = query
                .strip_prefix("after=")
                .map(|q| q.split('&').next().unwrap());
            let from = after.map_or(0, |id| {
                1 + Self::ALL.iter().position(|q| q.0 == id).unwrap()
            });
            let to = Self::ALL.len().min(from + 2);
            let items: Vec<_> = Self::ALL[from..to]
                .iter()
                .map(|(id, q)| (*id, q()))
                .collect();
            return list_of(&items, to < Self::ALL.len());
        }
        let id = rest[1..].split('/').next().unwrap().to_string();
        if asked.method == "POST" {
            self.judged.push(id.clone());
        }
        let question = Self::ALL.iter().find(|q| q.0 == id).unwrap().1();
        let candidate = blind_with(&id, question, "x");
        text(&if self.judged.contains(&id) {
            let verdicts = vec![own(Verdict::Wrong, false)];
            CandidateReply::Revealed(CandidateRevealed {
                candidate,
                ..revealed(verdicts)
            })
        } else {
            CandidateReply::Blind(candidate)
        })
    }

    /// Does it, and gives what is sent to the server and what the room is told is open afterwards.
    fn act(&mut self, act: Act) -> (Option<Request>, Option<String>) {
        let request = match act {
            Act::Next => self.m.step(true),
            Act::Previous => self.m.step(false),
            Act::Open => self.m.open_item(),
            Act::Close => {
                self.m.close();
                None
            }
            Act::Judge => self
                .m
                .give(Verdict::Wrong, self.room.room().cloned().as_ref()),
            Act::ShowRoom => {
                self.room
                    .toggle(self.m.open().map(|open| open.id.clone()).as_ref());
                None
            }
            Act::Answer => self.asked.take().and_then(|asked| {
                let reply = self.reply(&asked);
                self.m.answered(200, &reply)
            }),
        };
        if request.is_some() || !self.m.is_waiting() {
            self.asked.clone_from(&request);
        }
        (request, tidied(&self.m, &mut self.room))
    }
}

/// ADR-2282, point 9: with the list never narrowed, whatever is selected and whenever leaves every
/// request and every word to the room as they are without a selection, and all that is shown but the
/// button. Every row of four acts from each of three beginnings, with a change of the selection
/// before every act, or before a single one of them.
#[test]
fn a_selection_alone_changes_no_request_and_no_word_to_the_room() {
    use Act::*;
    const ACTS: [Act; 7] = [Next, Previous, Open, Close, Judge, ShowRoom, Answer];
    let pages = [
        Some("Ash Lamp"),
        Some("Salt Moss"),
        None,
        Some("No Such Page"),
    ];
    let beginnings: [&[Act]; 3] = [
        &[],
        // The last question that was read is open and shown to the room.
        &[Next, Open, Answer, ShowRoom],
        // And Next was pressed there: the next page of the list is on its way.
        &[Next, Open, Answer, ShowRoom, Next],
    ];
    let mut opened_after_more = 0;
    for begin in beginnings {
        for n in 0..ACTS.len().pow(4) {
            let row = (0..4).map(|i| ACTS[n / ACTS.len().pow(i) % ACTS.len()]);
            let row: Vec<Act> = begin
                .iter()
                .copied()
                .chain(row)
                .chain([Answer; 2])
                .collect();
            let visit = |selects: &dyn Fn(usize) -> Option<Option<&'static str>>| {
                let mut v = Visit::new();
                let mut log = Vec::new();
                for (i, act) in row.iter().enumerate() {
                    if let Some(page) = selects(i) {
                        let told = tidied(&v.m, &mut v.room);
                        v.m.select_page(page.map(str::to_string));
                        assert_eq!(tidied(&v.m, &mut v.room), told, "{row:?}");
                    }
                    let (request, told) = v.act(*act);
                    let mut shown = view(&v.m);
                    shown.about_button.clear();
                    log.push((request, told, shown));
                }
                log
            };
            let none = visit(&|_| None);
            // An answer that is followed by a request: more of the list, and the question after it.
            let answers = row.iter().zip(&none);
            opened_after_more += answers
                .filter(|(act, (request, ..))| matches!(act, Answer) && request.is_some())
                .count();
            for first in 0..pages.len() {
                let all = visit(&|i| Some(pages[(first + i) % pages.len()]));
                assert_eq!(all, none, "{row:?} from {first}");
            }
            for at in begin.len()..row.len() {
                let one = visit(&|i| (i == at).then_some(pages[0]));
                assert_eq!(one, none, "{row:?} at {at}");
            }
        }
    }
    assert!(opened_after_more > 100);
    // The case that the review found, in full: the question after the next page is opened, and the
    // one that was shown to the room is taken back.
    let mut v = Visit::new();
    for act in beginnings[2] {
        v.act(*act);
    }
    assert!(tidied(&v.m, &mut v.room).is_some());
    select(&mut v.m, "Ash Lamp");
    let (request, told) = v.act(Answer);
    assert_eq!(request.unwrap().path, format!("/api/candidates/{CHAIN}"));
    assert_eq!(told, None);
}

#[test]
fn a_list_narrowed_to_a_page_says_how_far_it_was_read() {
    let mut m = Machine::default();
    m.connected();
    m.answered(200, &list_of(&[(LINK, link())], true));
    let mut m = narrowed_to("Ash Lamp", m);
    assert_eq!(
        (m.item(), m.has_previous(), m.has_next(), m.has_more()),
        (None, false, false, true)
    );
    assert_eq!(view(&m).note, wording::NONE_ABOUT_SO_FAR);
    assert_eq!(
        m.read_more().unwrap().path,
        format!("/api/candidates?after={LINK}&limit=20")
    );
    let other = "urn:visionclaw:candidate:sha256-12-0000000000ab";
    m.answered(200, &list_of(&[(other, link())], true));
    assert_eq!((m.said(), m.item()), (Some(Said::NoneOfThese), None));
    // One that does not come can be asked for again.
    m.read_more().unwrap();
    m.answered(0, "");
    assert_eq!((m.said(), m.has_more()), (Some(Said::NoMoreNow), true));
    assert_eq!(
        m.read_more().unwrap().path,
        format!("/api/candidates?after={other}&limit=20")
    );
    m.answered(200, &list_of(&[(CHAIN, chain()), (LATER, link())], false));
    assert_eq!((m.at(), m.item().unwrap().id.as_str()), (0, CHAIN));
    let shown = view(&m);
    assert_eq!(shown.place, "Question 1 of 1 about this page");
    assert!(!m.has_next() && !m.has_previous() && !m.has_more());
    m.show_about(false);
    assert_eq!(view(&m).place, "Question 3");
}

#[test]
fn a_page_of_the_list_that_comes_after_another_choice_moves_nobody() {
    let mut m = Machine::default();
    m.connected();
    m.answered(200, &list_of(&[(CHAIN, chain())], true));
    m.step(true).unwrap();
    let mut m = narrowed_to("Ash Lamp", m);
    assert_eq!(m.step(true), None, "not asked for twice");
    m.answered(200, &list_of(&[(LATER, chain())], false));
    assert_eq!((m.at(), m.item().unwrap().id.as_str()), (0, CHAIN));
    assert!(m.has_next() && !m.is_waiting());
}

#[test]
fn what_is_open_stays_open_and_shown_to_the_room_whatever_the_list_has() {
    for mut m in [opened(), judged()] {
        let mut room = in_room();
        room.toggle(m.opened());
        let before = view(&m);
        // The open question does not name this page.
        select(&mut m, "Ash Lamp");
        m.show_about(true);
        assert_eq!(tidied(&m, &mut room).as_deref(), Some(LINK));
        assert_eq!(m.open_question(), Some((&link(), &evidence().paths[..])));
        let now = view(&m);
        let was = before.clone();
        assert_eq!(
            (now.state, now.question, now.leaves),
            (was.state, was.question, was.leaves)
        );
        assert_eq!((now.place.as_str(), now.about_button.as_str()), ("", ""));
        select(&mut m, "Salt Moss");
        assert_eq!(view(&m).place, "Question 1 of 2 about this page");
        m.select_page(None);
        assert_eq!(tidied(&m, &mut room).as_deref(), Some(LINK));
        assert_eq!(view(&m), before);
        // On from it: to the first about the page.
        select(&mut m, "Ash Lamp");
        m.show_about(true);
        assert!(!m.has_previous());
        assert_eq!(
            m.step(true).unwrap().path,
            format!("/api/candidates/{CHAIN}")
        );
        assert_eq!(tidied(&m, &mut room), None, "another question, as ever");
    }
    // Closed, the list has only the others.
    let mut m = narrowed_to("Ash Lamp", opened());
    m.close();
    assert_eq!(
        (m.state(), m.item().unwrap().id.as_str()),
        (&State::List, CHAIN)
    );
}

#[test]
fn a_verdict_is_sent_and_reveals_the_same_from_a_narrowed_list() {
    let whole = opened();
    let mut m = narrowed_to("Salt Moss", listed());
    m.open_item().unwrap();
    m.answered(200, &blind_reply());
    let (mut a, b) = (view(&m), view(&whole));
    assert!(!everything(&m).contains(CANARY));
    assert_eq!(
        std::mem::take(&mut a.place),
        "Question 1 of 2 about this page"
    );
    assert_eq!(
        a,
        View {
            place: String::new(),
            ..b
        }
    );
    let mut whole = whole;
    assert_eq!(
        m.give(Verdict::Wrong, None),
        whole.give(Verdict::Wrong, None)
    );
    // Another page selected while it is on its way.
    select(&mut m, "Ash Lamp");
    let reply = revealed_reply(vec![own(Verdict::Wrong, false)]);
    m.answered(200, &reply);
    whole.answered(200, &reply);
    assert_eq!(m.state(), whole.state());
}

#[test]
fn a_question_from_the_room_that_is_not_about_the_page_is_beside_the_list() {
    let mut m = narrowed_to("Ash Lamp", listed());
    m.open_from_room(&id(LINK)).unwrap();
    m.answered(200, &blind_reply());
    assert!(m.is_visiting());
    m.close();
    assert_eq!(m.item().unwrap().id.as_str(), CHAIN);
}

#[test]
fn the_questions_of_an_erased_page_leave_the_narrowed_list() {
    let mut m = narrowed_to("Ash Lamp", listed());
    m.open_item().unwrap();
    erase(&mut m);
    assert_eq!((m.said(), m.item()), (Some(Said::Gone), None));
    assert_eq!(m.about_page(), Some((0, false)));
    // The page goes from the graph too, and with it the selection.
    m.select_page(None);
    assert_eq!(
        (m.is_narrowed(), m.item().unwrap().id.as_str()),
        (false, LINK)
    );
    assert!(!everything(&m).contains("Ash Lamp"));
    // A new connection keeps what is selected, and begins with all questions.
    let mut m = narrowed_to("Ash Lamp", listed());
    m.connected();
    m.answered(200, &list_of(&[(LINK, link()), (CHAIN, chain())], false));
    assert_eq!((m.is_narrowed(), m.about_page()), (false, Some((1, false))));
    // Nothing is narrowed before there is a list, so none comes narrowed.
    let mut m = Machine::default();
    m.connected();
    select(&mut m, "Ash Lamp");
    m.show_about(true);
    m.answered(200, &list_of(&[(LINK, link()), (CHAIN, chain())], false));
    assert_eq!(
        (m.is_narrowed(), m.item().unwrap().id.as_str()),
        (false, LINK)
    );
}

#[test]
fn who_may_not_list_questions_is_shown_and_sends_the_same_whatever_is_selected() {
    for status in [401, 403, 404] {
        let visit = |page: Option<&str>| {
            let mut m = Machine::default();
            let mut told = select(&mut m, page.unwrap_or_default());
            let asked = m.connected();
            let next = m.answered(status, "");
            told |= m.select_page(None);
            told |= select(&mut m, page.unwrap_or_default());
            m.show_about(true);
            (
                told,
                asked,
                next,
                view(&m),
                m.about_page(),
                m.step(true),
                m.is_waiting(),
            )
        };
        let nothing = visit(None);
        assert!(!nothing.0, "the page is not even told to look again");
        assert_eq!(
            nothing.3,
            View {
                state: "absent",
                ..View::default()
            }
        );
        // One that questions name, and one that none does.
        assert_eq!(visit(Some("Moon Clay")), nothing);
        assert_eq!(visit(Some("No Such Page")), nothing);
    }
}

// --- the replies that every reader is tested with ------------------------------------------

/// `tests/candidate-replies.json`, which the types themselves write (T22).
fn examples() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/candidate-replies.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A machine that has just asked for the question `id`.
fn asking_for(id: &str) -> Machine {
    let mut m = Machine::default();
    m.connected();
    m.answered(200, &list_of(&[(id, link())], false));
    m.open_item().unwrap();
    m
}

fn id_in(reply: &Value) -> &str {
    reply["id"].as_str().unwrap()
}

#[test]
fn every_example_of_a_reply_is_read() {
    let all = examples();
    for list in all["list"].as_array().unwrap() {
        let mut m = Machine::default();
        m.connected();
        m.answered(200, &list.to_string());
        assert_eq!(*m.state(), State::List);
        let first = list["items"].get(0).map(id_in);
        assert_eq!(m.item().map(|i| i.id.as_str()), first);
        assert_eq!(m.has_next(), list["more"] == true);
        assert_eq!(view(&m).question.is_empty(), first.is_none());
    }
    for (part, name) in [("blind", "blind"), ("revealed", "revealed")] {
        for reply in all[part].as_array().unwrap() {
            let mut newer = reply.clone();
            newer["added later"] = json!({ "x": 1 });
            let mut m = asking_for(id_in(reply));
            m.answered(200, &newer.to_string());
            let shown = view(&m);
            assert_eq!(shown.state, name);
            assert_eq!(
                shown.label.contains(SYNTHETIC_LABEL),
                reply["synthetic"] == true
            );
            let texts = shown
                .leaves
                .iter()
                .map(|l| &l.text)
                .chain([&shown.question]);
            for text in texts {
                assert!(!text.is_empty() && !text.contains(['{', '}']), "{text}");
            }
        }
    }
    let mut unknown = all["blind"][0].clone();
    unknown["question"]["kind"] = json!("same-shape");
    let mut m = asking_for(id_in(&unknown));
    m.answered(200, &unknown.to_string());
    assert_eq!(*m.state(), State::Unavailable(Why::NotUnderstood));
}

#[test]
fn every_example_of_a_refusal_is_read() {
    let all = examples();
    let blind = &all["blind"][0];
    let judging = || {
        let mut m = asking_for(id_in(blind));
        m.answered(200, &blind.to_string());
        m.give(Verdict::Wrong, None).unwrap();
        m
    };
    for (code, conflict) in all["conflicts"].as_object().unwrap() {
        let mut m = judging();
        let next = m.answered(409, &conflict.to_string());
        assert_eq!(m.said(), Some(Said::NotStored(code.parse().unwrap())));
        // The new evidence comes with it. For the others the question is asked for again.
        assert_eq!(next.is_none(), code == "basis-changed");
        assert_eq!(
            view(&m).state,
            if next.is_none() { "conflict" } else { "list" }
        );
    }
    for (code, refusal) in all["refusals"].as_object().unwrap() {
        let mut m = judging();
        m.answered(422, &refusal.to_string());
        let code: RefusalCode = code.parse().unwrap();
        assert_eq!(m.said(), Some(Said::RefusedAs(code)));
        assert_eq!(view(&m).note, code.wording());
    }
}

#[test]
fn no_blind_example_keeps_what_is_planted_in_it() {
    let all = examples();
    let hidden = all["revealed"][0]
        .to_string()
        .replace("made-up-method", CANARY);
    let hidden: Value = serde_json::from_str(&hidden).unwrap();
    for reply in all["blind"].as_array().unwrap() {
        let mut planted = reply.clone();
        for key in REVEALED_ONLY_KEYS {
            planted[*key] = hidden[*key].clone();
        }
        assert!(planted.to_string().contains(CANARY));
        let (mut with, mut without) = (asking_for(id_in(reply)), asking_for(id_in(reply)));
        with.answered(200, &planted.to_string());
        without.answered(200, &reply.to_string());
        assert_eq!(everything(&with), everything(&without), "not a trace");
        assert!(!everything(&with).contains(CANARY));
    }
}
