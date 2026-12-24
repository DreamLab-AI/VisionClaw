//! A person with a key entering a presence room over a real `/ws/presence` socket, with a real
//! BIP-340 signature. Shared by the tests of rooms; not every one uses all of it.
#![allow(dead_code)]

use std::sync::Arc;

use futures::{SinkExt, StreamExt};
use secp256k1::{rand::thread_rng, Keypair, Message as SignedMessage, SECP256K1};
use sha2::{Digest, Sha256};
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

/// An empty role store.
pub async fn role_store() -> Arc<RoleStore> {
    let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
    Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap())
}

/// Answer the challenge as `key`, naming the identity `did`, and report what the server did.
pub async fn enter_as(url: &str, room: &str, key: &Keypair, did: &str) -> Entry {
    let mut request = url.into_client_request().unwrap();
    // Each visitor dials from an address of its own: upgrades are limited per address.
    let address = std::net::Ipv6Addr::from(uuid::Uuid::new_v4().into_bytes()).to_string();
    request
        .headers_mut()
        .insert("X-Real-IP", address.parse().unwrap());
    let (mut socket, _) = connect_async(request).await.unwrap();
    let challenge = socket.next().await.unwrap().unwrap().into_text().unwrap();
    let challenge: serde_json::Value = serde_json::from_str(&challenge).unwrap();
    let mut hasher = Sha256::new();
    hasher.update(hex::decode(challenge["nonce"].as_str().unwrap()).unwrap());
    hasher.update(challenge["ts"].as_u64().unwrap().to_le_bytes());
    let digest: [u8; 32] = hasher.finalize().into();
    let signature = SECP256K1.sign_schnorr(&SignedMessage::from_digest(digest), key);
    let auth = serde_json::json!({
        "type": "auth",
        "did": did,
        "signature": signature.to_string(),
        "room_id": room,
        "metadata": { "display_name": "visitor", "model_uri": null },
    });
    socket.send(Message::Text(auth.to_string())).await.unwrap();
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

pub async fn enter(url: &str, room: &str, key: &Keypair) -> Entry {
    enter_as(url, room, key, &format!("did:nostr:{}", pubkey(key))).await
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
