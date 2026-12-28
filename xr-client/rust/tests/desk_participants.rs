//! Whether and when this headset says what its user points at (ADR-2260), over a real socket.
//!
//! A room of an older server ends the session of anybody who sends it a text after the sign-in,
//! so the headset must say nothing until a room has shown that it knows of such texts.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc::UnboundedSender, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;
use visionclaw_xr_gdext::presence::PresenceInbound;
use visionclaw_xr_gdext::transport::{spawn_presence, ConnHandle};
use visionclaw_xr_presence::{ParticipantState, PoseFrame, Surface};

const ROOM: &str = "urn:visionclaw:room:sha256-12-deadbeefcafe";
const ADA: &str = "did:nostr:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

type Inbox = Arc<Mutex<VecDeque<PresenceInbound>>>;
type Server = WebSocketStream<TcpStream>;
/// The poses' sender is part of it: a session ends when that is dropped.
type Session = (ConnHandle, UnboundedSender<PoseFrame>);

/// A headset that has signed in to a server written out here.
async fn joined(state: &watch::Sender<ParticipantState>) -> (Server, Inbox, Session) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let inbox = Inbox::default();
    let session = spawn_presence(
        format!("ws://{}/ws/presence", listener.local_addr().unwrap()),
        ROOM.to_owned(),
        "tester".to_owned(),
        "01".repeat(32),
        inbox.clone(),
        state.subscribe(),
    );
    let (tcp, _) = listener.accept().await.unwrap();
    let mut server = tokio_tungstenite::accept_async(tcp).await.unwrap();
    say(
        &mut server,
        json!({ "type": "challenge", "nonce": "00".repeat(32), "ts": 1, "sign_in": "nip98" }),
    )
    .await;
    let auth = hear(&mut server).await.expect("it signs in");
    let mut fields: Vec<_> = auth.as_object().unwrap().keys().cloned().collect();
    fields.sort();
    assert_eq!(
        fields,
        ["event", "metadata", "room_id", "type"],
        "the sign-in says nothing of what this headset can do"
    );
    let event = BASE64.decode(auth["event"].as_str().unwrap()).unwrap();
    let event: Value = serde_json::from_slice(&event).unwrap();
    let me = format!("did:nostr:{}", event["pubkey"].as_str().unwrap());
    let avatar = me.replace("did:nostr:", "urn:visionclaw:avatar:");
    say(
        &mut server,
        json!({
            "type": "joined", "room_id": ROOM, "avatar_id": avatar,
            "members": [{ "did": me, "display_name": "tester", "local_id": 1 }],
        }),
    )
    .await;
    (server, inbox, session)
}

async fn say(server: &mut Server, frame: Value) {
    server.send(Message::Text(frame.to_string())).await.unwrap();
}

/// The next text within a while, if there is one.
async fn hear(server: &mut Server) -> Option<Value> {
    let next = async {
        loop {
            match server.next().await {
                Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).ok(),
                Some(Ok(_)) => {}
                _ => return None,
            }
        }
    };
    tokio::time::timeout(Duration::from_millis(600), next)
        .await
        .ok()
        .flatten()
}

fn selecting(node: u32) -> ParticipantState {
    ParticipantState {
        selected: Some(node),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn it_says_nothing_to_a_server_that_does_not_ask() {
    let state = watch::Sender::new(selecting(7));
    let (mut server, _, session) = joined(&state).await;
    let peer = json!({
        "type": "avatar_joined", "avatar_id": "urn:visionclaw:avatar:aa", "did": ADA,
        "display_name": "Ada", "local_id": 2,
    });
    say(&mut server, peer).await;
    state.send_replace(selecting(8));
    assert_eq!(hear(&mut server).await, None);
    session.0.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn it_answers_a_room_that_lists_people_and_keeps_it_up_to_date() {
    let state = watch::Sender::new(ParticipantState::default());
    let (mut server, inbox, session) = joined(&state).await;
    let list = json!({
        "type": "participants",
        "participants": [{ "did": ADA, "name": "Ada", "surface": "desk", "selected": 7 }],
    });
    say(&mut server, list.clone()).await;
    let empty = json!({ "type": "participant_state", "selected": null, "held": [], "head": null });
    assert_eq!(hear(&mut server).await, Some(empty));
    // Another list is not another question.
    say(&mut server, list).await;
    assert_eq!(hear(&mut server).await, None);

    state.send_replace(ParticipantState {
        held: vec![8],
        head: Some([1.0, 2.0, 3.0]),
        ..selecting(8)
    });
    assert_eq!(
        hear(&mut server).await,
        Some(json!({
            "type": "participant_state", "selected": 8, "held": [8], "head": [1.0, 2.0, 3.0],
        }))
    );
    let heard = inbox
        .lock()
        .unwrap()
        .drain(..)
        .find_map(|event| match event {
            PresenceInbound::Participants(people) => Some(people),
            _ => None,
        });
    let people = heard.expect("the list reaches the scene");
    assert_eq!(people[0].surface, Surface::Desk);
    assert_eq!(people[0].selected, Some(7));
    session.0.abort();
}
