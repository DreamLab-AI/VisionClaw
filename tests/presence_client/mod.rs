//! A person with a key entering a presence room over a real `/ws/presence` socket, with a real
//! signed event. Shared by the tests of rooms; not every one uses all of it.
#![allow(dead_code)]

use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use futures::{SinkExt, StreamExt};
use nostr_sdk::{EventBuilder, JsonUtil, Keys, Kind, SecretKey, Tag, Timestamp};
use secp256k1::{rand::thread_rng, Keypair, SECP256K1};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use visionclaw_server::services::role_store::RoleStore;

/// The room the headset opens when `XR_ROOM_URN` is unset (`graph_scene.gd`).
pub const DEMO_ROOM: &str = "urn:visionclaw:room:sha256-12-deadbeefcafe";

pub type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Debug)]
pub enum Entry {
    /// The socket is kept open: a room member is present for as long as it lives.
    Joined(Box<Socket>, serde_json::Value),
    Closed(u16, String),
}

impl Entry {
    pub fn close_code(&self) -> Option<u16> {
        match self {
            Entry::Joined(..) => None,
            Entry::Closed(code, _) => Some(*code),
        }
    }
}

pub fn key() -> Keypair {
    Keypair::new(SECP256K1, &mut thread_rng())
}

pub fn pubkey(key: &Keypair) -> String {
    key.x_only_public_key().0.to_string()
}

/// An address of its own on this machine, for the visitor to be counted by: upgrades are limited
/// per address. On this machine, because only from here does a loopback address lead to us.
pub fn own_address() -> String {
    let [a, b, c, ..] = uuid::Uuid::new_v4().into_bytes();
    std::net::Ipv4Addr::new(127, a, b, c).to_string()
}

/// An empty role store.
pub async fn role_store() -> Arc<RoleStore> {
    let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
    Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap())
}

/// What a headset signs to enter a room (ADR-2264).
#[derive(Debug, Clone)]
pub struct SignIn {
    /// The `http(s)` URL of the socket, as the headset dialled it.
    pub address: String,
    pub room: String,
    pub challenge: String,
    /// How long ago it was signed, in seconds.
    pub age: i64,
}

impl SignIn {
    /// The NIP-98 event in base64.
    pub fn event(&self, key: &Keypair) -> String {
        let keys = Keys::new(SecretKey::from_slice(&key.secret_bytes()).unwrap());
        let at = Timestamp::now().as_u64() as i64 - self.age;
        let tags = [
            ["u", &self.address],
            ["method", "GET"],
            ["room", &self.room],
            ["challenge", &self.challenge],
        ];
        let event = EventBuilder::new(Kind::HttpAuth, "")
            .tags(tags.map(|tag| Tag::parse(tag).unwrap()))
            .custom_created_at(Timestamp::from(at as u64))
            .sign_with_keys(&keys)
            .unwrap();
        BASE64.encode(event.as_json())
    }
}

/// `event` with somebody else's key written over its signer's.
pub fn claiming(event: &str, pubkey: &str) -> String {
    let mut event: serde_json::Value =
        serde_json::from_slice(&BASE64.decode(event).unwrap()).unwrap();
    event["pubkey"] = pubkey.into();
    BASE64.encode(event.to_string())
}

/// Open the room's socket, sending `headers` besides, and wait for its challenge.
pub async fn knock(url: &str, headers: &[(&'static str, &str)]) -> (Socket, serde_json::Value) {
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("X-Real-IP", own_address().parse().unwrap());
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().unwrap());
    }
    let (mut socket, _) = connect_async(request).await.unwrap();
    let challenge = socket.next().await.unwrap().unwrap().into_text().unwrap();
    (socket, serde_json::from_str(&challenge).unwrap())
}

/// Send `answer` to the challenge and report what the server did.
pub async fn answer(mut socket: Socket, answer: serde_json::Value) -> Entry {
    socket
        .send(Message::Text(answer.to_string()))
        .await
        .unwrap();
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => {
                let frame: serde_json::Value = serde_json::from_str(&text).unwrap();
                if frame["type"] == "joined" {
                    return Entry::Joined(Box::new(socket), frame);
                }
            }
            Some(Ok(Message::Close(Some(frame)))) => {
                return Entry::Closed(frame.code.into(), frame.reason.into_owned())
            }
            Some(Ok(_)) => {}
            other => panic!("connection ended without a close code: {other:?}"),
        }
    }
}

/// The frame that carries `event` and asks for `room`.
pub fn auth(event: &str, room: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "auth",
        "event": event,
        "room_id": room,
        "metadata": { "display_name": "visitor", "model_uri": null },
    })
}

/// What an honest headset signs that dialled `url` and was sent `challenge`.
pub fn sign_in(url: &str, room: &str, challenge: &serde_json::Value) -> SignIn {
    SignIn {
        address: url.replacen("ws", "http", 1),
        room: room.to_owned(),
        challenge: challenge["nonce"].as_str().unwrap().to_owned(),
        age: 0,
    }
}

pub async fn enter(url: &str, room: &str, key: &Keypair) -> Entry {
    let (socket, challenge) = knock(url, &[]).await;
    let event = sign_in(url, room, &challenge).event(key);
    answer(socket, auth(&event, room)).await
}

/// Try to enter as the holder of `pubkey` with a signature by `key`.
pub async fn enter_claiming(url: &str, room: &str, key: &Keypair, pubkey: &str) -> Entry {
    let (socket, challenge) = knock(url, &[]).await;
    let event = sign_in(url, room, &challenge).event(key);
    answer(socket, auth(&claiming(&event, pubkey), room)).await
}

/// How `socket` ends within `seconds`, if it does.
pub async fn ending(socket: &mut Socket, seconds: u64) -> Option<u16> {
    let end = tokio::time::Instant::now() + std::time::Duration::from_secs(seconds);
    loop {
        match tokio::time::timeout_at(end, socket.next()).await {
            Err(_) => return None,
            Ok(Some(Ok(Message::Close(frame)))) => return frame.map(|f| u16::from(f.code)),
            Ok(Some(Ok(_))) => {}
            Ok(_) => return Some(0),
        }
    }
}
