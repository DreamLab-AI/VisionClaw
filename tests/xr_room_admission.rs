//! Who may enter an XR presence room, and what its members see of each other, over the real `/ws/presence` handshake (ADR-2157
//! decisions 8 and 9, first step; ADR-2236, ADR-2237).
//!
//! A real actix server, a real WebSocket client and real BIP-340 signatures: the server decides
//! from the key that signed its challenge, never from a field the client sends.

use std::sync::Arc;

use actix_web::{web, App, HttpServer};
use futures::{SinkExt, StreamExt};
use secp256k1::{rand::thread_rng, Keypair, Message as SignedMessage, SECP256K1};
use sha2::{Digest, Sha256};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};
use tokio_tungstenite::{connect_async, MaybeTlsStream, WebSocketStream};
use visionclaw_server::handlers::presence_handler::{
    new_room_registry, new_seen_nonce_cache, ws_presence, PresenceHandlerState,
};
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::nostr_identity_verifier::NostrIdentityVerifier;
use visionclaw_server::services::role_store::RoleStore;
use visionclaw_server::services::room_admission::{ConfiguredRoomAdmission, PresenceRoomSettings};
use visionclaw_xr_presence::{encode, AvatarId, Did, PoseFrame, RoomId, Transform};

/// The room the headset opens when `XR_ROOM_URN` is unset (`graph_scene.gd`).
const DEMO_ROOM: &str = "urn:visionclaw:room:sha256-12-deadbeefcafe";
const PRIVATE_ROOM: &str = "urn:visionclaw:room:sha256-12-0123456789ab";

type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

// The socket is only held and the close reason only printed; neither is read back.
#[allow(dead_code)]
#[derive(Debug)]
enum Entry {
    /// The socket is kept open: a room member is present for as long as it lives.
    Joined(Box<Socket>, serde_json::Value),
    Closed(u16, String),
}

impl Entry {
    fn close_code(&self) -> Option<u16> {
        match self {
            Entry::Joined(..) => None,
            Entry::Closed(code, _) => Some(*code),
        }
    }
}

fn key() -> Keypair {
    Keypair::new(SECP256K1, &mut thread_rng())
}

fn pubkey(key: &Keypair) -> String {
    key.x_only_public_key().0.to_string()
}

/// Start a server whose rooms are open to any key, as for a demonstration, with these three
/// settings, and return its presence URL.
async fn serve(max_members: Option<&str>, private: Option<&str>, members: Option<&str>) -> String {
    let settings = PresenceRoomSettings::from_values(max_members, private, members)
        .admitting_any_key(Some("1"));
    serve_with(settings, None).await
}

/// An empty role store.
async fn role_store() -> Arc<RoleStore> {
    let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
    Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap())
}

async fn serve_with(settings: PresenceRoomSettings, roles: Option<Arc<RoleStore>>) -> String {
    let state = web::Data::new(PresenceHandlerState {
        registry: new_room_registry(),
        identity_verifier: Arc::new(NostrIdentityVerifier::new()),
        seen_nonces: new_seen_nonce_cache(),
        max_members_per_room: settings.max_members_per_room,
        admission: Arc::new(ConfiguredRoomAdmission::new(settings, roles)),
    });
    let server = HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .route("/ws/presence", web::get().to(ws_presence))
    })
    .workers(1)
    .bind("127.0.0.1:0")
    .unwrap();
    let url = format!("ws://{}/ws/presence", server.addrs()[0]);
    actix_web::rt::spawn(server.run());
    url
}

/// Answer the challenge as `key`, naming the identity `did`, and report what the server did.
async fn enter_as(url: &str, room: &str, key: &Keypair, did: &str) -> Entry {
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

async fn enter(url: &str, room: &str, key: &Keypair) -> Entry {
    enter_as(url, room, key, &format!("did:nostr:{}", pubkey(key))).await
}

fn members_file(dir: &tempfile::TempDir, text: &str) -> String {
    let path = dir.path().join("rooms.json");
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

/// With nothing configured, the headset's default room is for people this server knows.
#[actix_web::test]
async fn the_default_room_admits_only_keys_with_a_role() {
    let roles = role_store().await;
    let settings = PresenceRoomSettings::from_values(None, None, None);
    let url = serve_with(settings, Some(roles.clone())).await;
    let (known, stranger) = (key(), key());
    roles
        .set(&pubkey(&known), UserRole::Viewer, None)
        .await
        .unwrap();

    let refused = enter(&url, DEMO_ROOM, &stranger).await;
    assert_eq!(refused.close_code(), Some(4403), "{refused:?}");
    // Naming someone who has a role, without their key, fails the handshake itself.
    let claimed = format!("did:nostr:{}", pubkey(&known));
    let impostor = enter_as(&url, DEMO_ROOM, &stranger, &claimed).await;
    assert_eq!(impostor.close_code(), Some(4401), "{impostor:?}");
    // Nor is there another room to slip into.
    let elsewhere = enter(
        &url,
        "urn:visionclaw:room:sha256-12-aaaaaaaaaaaa",
        &stranger,
    )
    .await;
    assert_eq!(elsewhere.close_code(), Some(4403), "{elsewhere:?}");

    let admitted = enter(&url, DEMO_ROOM, &known).await;
    let Entry::Joined(_, frame) = &admitted else {
        panic!("a key with a role may enter: {admitted:?}")
    };
    assert_eq!(frame["members"].as_array().unwrap().len(), 1);

    // A role given later opens the door without a restart.
    roles
        .set(&pubkey(&stranger), UserRole::Editor, None)
        .await
        .unwrap();
    let now = enter(&url, DEMO_ROOM, &stranger).await;
    assert_eq!(now.close_code(), None, "{now:?}");
}

/// Taking a role away puts its holder out of the room, though they say nothing.
#[actix_web::test]
async fn a_member_who_loses_their_role_is_put_out_of_the_default_room() {
    let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
    let conn = Arc::new(conn);
    let roles = Arc::new(RoleStore::new(conn.clone()).await.unwrap());
    let settings = PresenceRoomSettings::from_values(None, None, None);
    let url = serve_with(settings, Some(roles.clone())).await;
    let mut inside = Vec::new();
    let (stays, goes) = (key(), key());
    for k in [&stays, &goes] {
        roles.set(&pubkey(k), UserRole::Editor, None).await.unwrap();
        let Entry::Joined(socket, _) = enter(&url, DEMO_ROOM, k).await else {
            panic!("a key with a role may enter")
        };
        inside.push(socket);
    }
    let gone = pubkey(&goes);
    conn.call(move |c| c.execute("DELETE FROM user_roles WHERE pubkey = ?1", [gone]))
        .await
        .unwrap();
    let endings = futures::future::join_all(inside.iter_mut().map(|s| ending(s, 3))).await;
    assert_eq!(endings, [None, Some(4403)]);
}

/// Nobody can be told apart without roles, so nobody enters.
#[actix_web::test]
async fn without_a_role_store_the_default_room_is_shut() {
    let settings = PresenceRoomSettings::from_values(None, None, None);
    let url = serve_with(settings, None).await;
    let refused = enter(&url, DEMO_ROOM, &key()).await;
    assert_eq!(refused.close_code(), Some(4403), "{refused:?}");
}

#[actix_web::test]
async fn a_demonstration_can_open_the_rooms_to_any_key() {
    let url = serve(None, None, None).await;
    let mut inside = Vec::new();
    for _ in 0..3 {
        let entry = enter(&url, DEMO_ROOM, &key()).await;
        assert_eq!(entry.close_code(), None, "{entry:?}");
        inside.push(entry);
    }
    let Entry::Joined(_, frame) = &inside[2] else {
        unreachable!()
    };
    assert_eq!(frame["members"].as_array().unwrap().len(), 3);
}

#[actix_web::test]
async fn member_33_is_refused_by_default_and_a_leaver_frees_a_place() {
    let url = serve(None, None, None).await;
    let mut inside = Vec::new();
    for n in 1..=32 {
        let entry = enter(&url, DEMO_ROOM, &key()).await;
        assert_eq!(entry.close_code(), None, "member {n}: {entry:?}");
        inside.push(entry);
    }
    let over = enter(&url, DEMO_ROOM, &key()).await;
    assert_eq!(over.close_code(), Some(4409), "{over:?}");

    // Another room has its own places.
    let other = enter(&url, "urn:visionclaw:room:sha256-12-aaaaaaaaaaaa", &key()).await;
    assert_eq!(other.close_code(), None, "{other:?}");

    drop(inside.pop());
    let late = key();
    for attempt in 0.. {
        match enter(&url, DEMO_ROOM, &late).await {
            Entry::Joined(..) => break,
            refused => assert!(attempt < 100, "the place was never freed: {refused:?}"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

#[actix_web::test]
async fn the_cap_is_configurable() {
    let url = serve(Some("2"), None, None).await;
    let _a = enter(&url, DEMO_ROOM, &key()).await;
    let _b = enter(&url, DEMO_ROOM, &key()).await;
    assert_eq!(_b.close_code(), None, "{_b:?}");
    let c = enter(&url, DEMO_ROOM, &key()).await;
    assert_eq!(c.close_code(), Some(4409), "{c:?}");
}

/// Hex has two cases, so one key can spell its DID many ways. They are one person, who has one
/// place: coming back, as a headset whose connection dropped does, takes it over at once.
#[actix_web::test]
async fn one_key_takes_one_place_and_its_newest_session_has_it() {
    let url = serve(Some("2"), None, None).await;
    let _peer = enter(&url, DEMO_ROOM, &key()).await;
    let k = key();
    let Entry::Joined(mut first, _) = enter(&url, DEMO_ROOM, &k).await else {
        panic!("there is room")
    };
    let shouted = format!("did:nostr:{}", pubkey(&k).to_uppercase());
    let again = enter_as(&url, DEMO_ROOM, &k, &shouted).await;
    let Entry::Joined(mut second, frame) = again else {
        panic!("the same key may come back: {again:?}")
    };
    assert_eq!(frame["members"].as_array().unwrap().len(), 2);
    assert_eq!(ending(&mut first, 5).await, Some(4410));
    assert_eq!(ending(&mut second, 2).await, None, "the first left alone");
}

/// The same for a room id: every spelling is one room, with one set of places.
#[actix_web::test]
async fn a_room_is_one_room_however_its_id_is_spelled() {
    let url = serve(Some("1"), None, None).await;
    let first = enter(&url, DEMO_ROOM, &key()).await;
    assert_eq!(first.close_code(), None, "{first:?}");
    let shouted = DEMO_ROOM.replace("deadbeefcafe", "DEADBEEFCAFE");
    let second = enter(&url, &shouted, &key()).await;
    assert_eq!(second.close_code(), Some(4409), "{second:?}");
}

#[actix_web::test]
async fn a_private_room_admits_its_members_and_refuses_a_stranger() {
    let dir = tempfile::tempdir().unwrap();
    let (member, stranger) = (key(), key());
    let list = format!(
        r#"{{ "{PRIVATE_ROOM}": ["did:nostr:{}"] }}"#,
        pubkey(&member)
    );
    let file = members_file(&dir, &list);
    let url = serve(None, Some(PRIVATE_ROOM), Some(&file)).await;

    let refused = enter(&url, PRIVATE_ROOM, &stranger).await;
    assert_eq!(refused.close_code(), Some(4403), "{refused:?}");
    // Naming a member without holding the member's key fails the handshake itself.
    let claimed = format!("did:nostr:{}", pubkey(&member));
    let impostor = enter_as(&url, PRIVATE_ROOM, &stranger, &claimed).await;
    assert_eq!(impostor.close_code(), Some(4401), "{impostor:?}");
    // The same room spelt in capitals is the same private room.
    let shouted = PRIVATE_ROOM.replace("0123456789ab", "0123456789AB");
    let sidestep = enter(&url, &shouted, &stranger).await;
    assert_eq!(sidestep.close_code(), Some(4403), "{sidestep:?}");

    let admitted = enter(&url, PRIVATE_ROOM, &member).await;
    assert_eq!(admitted.close_code(), None, "{admitted:?}");
    let public = enter(&url, DEMO_ROOM, &stranger).await;
    assert_eq!(public.close_code(), None, "{public:?}");

    // The list is read at each entry: a member taken off it cannot come back.
    std::fs::write(&file, format!(r#"{{ "{PRIVATE_ROOM}": [] }}"#)).unwrap();
    drop(admitted);
    let removed = enter(&url, PRIVATE_ROOM, &member).await;
    assert_eq!(removed.close_code(), Some(4403), "{removed:?}");
}

/// How `socket` ends within `seconds`, if it does.
async fn ending(socket: &mut Socket, seconds: u64) -> Option<u16> {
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

/// Whoever is taken off the list leaves the room, though they say nothing; those
/// still on it and those in a public room stay.
#[actix_web::test]
async fn a_member_taken_off_the_list_is_put_out_of_the_room() {
    let dir = tempfile::tempdir().unwrap();
    let (stays, goes) = (key(), key());
    let list = |keys: &[&Keypair]| {
        let dids: Vec<_> = keys
            .iter()
            .map(|k| format!("did:nostr:{}", pubkey(k)))
            .collect();
        serde_json::json!({ PRIVATE_ROOM: dids }).to_string()
    };
    let file = members_file(&dir, &list(&[&stays, &goes]));
    let url = serve(None, Some(PRIVATE_ROOM), Some(&file)).await;
    let mut inside = Vec::new();
    for (k, room) in [
        (&goes, PRIVATE_ROOM),
        (&stays, PRIVATE_ROOM),
        (&goes, DEMO_ROOM),
    ] {
        let Entry::Joined(socket, _) = enter(&url, room, k).await else {
            panic!("{room} admits them")
        };
        inside.push(socket);
    }
    std::fs::write(&file, list(&[&stays])).unwrap();
    let endings = futures::future::join_all(inside.iter_mut().map(|s| ending(s, 3))).await;
    assert_eq!(endings, [Some(4403), None, None]);
}

/// A list that cannot be read for a moment lets nobody in and puts nobody out; one
/// that stays unreadable empties the room.
#[actix_web::test]
async fn a_list_that_cannot_be_read_for_a_moment_empties_no_room() {
    let dir = tempfile::tempdir().unwrap();
    let member = key();
    let did = pubkey(&member);
    let whole = format!(r#"{{ "{PRIVATE_ROOM}": ["did:nostr:{did}"] }}"#);
    let file = members_file(&dir, &whole);
    let url = serve(None, Some(PRIVATE_ROOM), Some(&file)).await;
    let Entry::Joined(mut inside, _) = enter(&url, PRIVATE_ROOM, &member).await else {
        panic!("a member may enter")
    };
    // Two moments of three seconds, which would be too long as one.
    for _ in 0..2 {
        std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();
        let refused = enter(&url, PRIVATE_ROOM, &member).await;
        assert_eq!(refused.close_code(), Some(4403), "{refused:?}");
        assert_eq!(ending(&mut inside, 3).await, None, "half-written");
        std::fs::write(&file, &whole).unwrap();
        assert_eq!(ending(&mut inside, 2).await, None, "whole again");
    }
    std::fs::remove_file(&file).unwrap();
    assert_eq!(ending(&mut inside, 10).await, Some(4403), "it stays away");
}

/// Every way of not knowing the list refuses the private room and leaves the public one alone.
#[actix_web::test]
async fn a_list_that_cannot_be_read_refuses_the_private_room_only() {
    let dir = tempfile::tempdir().unwrap();
    let member = key();
    let good = format!(
        r#"{{ "{PRIVATE_ROOM}": ["did:nostr:{}"] }}"#,
        pubkey(&member)
    );
    let cases = [
        ("no file configured", None),
        ("missing file", Some("/nonexistent/rooms.json".to_owned())),
        ("a directory", Some(dir.path().to_str().unwrap().to_owned())),
        (
            "truncated",
            Some(members_file(&dir, &good[..good.len() - 2])),
        ),
    ];
    for (case, file) in cases {
        let url = serve(None, Some(PRIVATE_ROOM), file.as_deref()).await;
        let refused = enter(&url, PRIVATE_ROOM, &member).await;
        assert_eq!(refused.close_code(), Some(4403), "{case}: {refused:?}");
        let public = enter(&url, DEMO_ROOM, &member).await;
        assert_eq!(public.close_code(), None, "{case}: {public:?}");
    }
}

/// Someone in the demo room who sends poses.
struct Walker {
    socket: Box<Socket>,
    avatar: AvatarId,
    /// What the room calls this member's poses.
    local_id: u64,
}

impl Walker {
    async fn enter(url: &str, key: &Keypair) -> Walker {
        let entry = enter(url, DEMO_ROOM, key).await;
        let Entry::Joined(socket, joined) = entry else {
            panic!("may enter: {entry:?}")
        };
        let did = format!("did:nostr:{}", pubkey(key));
        let members = joined["members"].as_array().unwrap();
        let me = members.iter().find(|m| m["did"] == did.as_str()).unwrap();
        Walker {
            socket,
            avatar: AvatarId::from_did(&Did::parse(did).unwrap()),
            local_id: me["local_id"].as_u64().unwrap(),
        }
    }

    /// Stand `step` centimetres along the x axis, at `step` twentieths of a second.
    async fn step(&mut self, step: u64) {
        let frame = PoseFrame {
            timestamp_us: step * 50_000,
            head: Transform {
                position: [step as f32 / 100.0, 1.6, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        };
        let room = RoomId::parse(DEMO_ROOM).unwrap();
        let bytes = encode(&frame, &room, &self.avatar).unwrap().to_vec();
        self.socket.send(Message::Binary(bytes)).await.unwrap();
    }

    /// The frames of poses that arrive until `seconds` pass without one: for each pose in a frame,
    /// whose it is and how far along the x axis they stand, in centimetres.
    async fn see(&mut self, seconds: f32) -> Vec<Vec<(u64, u64)>> {
        const POSE: usize = 4 + 8 + 1 + 28;
        let wait = std::time::Duration::from_secs_f32(seconds);
        let mut frames = Vec::new();
        while let Ok(message) = tokio::time::timeout(wait, self.socket.next()).await {
            let Message::Binary(bytes) = message.expect("still connected").unwrap() else {
                continue;
            };
            assert_eq!(bytes[0], 0x43);
            let poses = bytes[15..].chunks_exact(POSE).map(|pose| {
                let id = u32::from_le_bytes(pose[..4].try_into().unwrap());
                let x = f32::from_le_bytes(pose[13..17].try_into().unwrap());
                (u64::from(id), (x * 100.0).round() as u64)
            });
            frames.push(poses.collect());
        }
        frames
    }
}

/// The whole of it: two people this server knows see each other move, neither is shown themself,
/// and a key it does not know is refused.
#[actix_web::test]
async fn two_members_see_each_other_and_a_stranger_sees_neither() {
    let roles = role_store().await;
    let settings = PresenceRoomSettings::from_values(None, None, None);
    let url = serve_with(settings, Some(roles.clone())).await;
    let (a, b) = (key(), key());
    for k in [&a, &b] {
        roles.set(&pubkey(k), UserRole::Viewer, None).await.unwrap();
    }
    let mut a = Walker::enter(&url, &a).await;
    let mut b = Walker::enter(&url, &b).await;
    assert_ne!(a.local_id, b.local_id);
    let stranger = enter(&url, DEMO_ROOM, &key()).await;
    assert_eq!(stranger.close_code(), Some(4403), "{stranger:?}");

    for step in 1..=20 {
        a.step(step).await;
        b.step(100 + step).await;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let (seen_by_a, seen_by_b) = futures::join!(a.see(1.0), b.see(1.0));
    for (seen, other, last) in [(seen_by_a, b.local_id, 120), (seen_by_b, a.local_id, 20)] {
        let poses: Vec<(u64, u64)> = seen.into_iter().flatten().collect();
        assert!(!poses.is_empty());
        assert!(poses.iter().all(|(id, _)| *id == other), "{poses:?}");
        assert!(poses.windows(2).all(|w| w[0].1 < w[1].1), "{poses:?}");
        assert_eq!(poses.last(), Some(&(other, last)), "where they stand now");
    }
}

/// A headset that stalls is not sent all it missed: it comes back to where people are.
#[actix_web::test]
async fn a_client_that_stalls_comes_back_to_the_newest_pose() {
    let url = serve(None, None, None).await;
    let mut walker = Walker::enter(&url, &key()).await;
    let mut stalled = Walker::enter(&url, &key()).await;
    const STEPS: u64 = 60;
    for step in 1..=STEPS {
        walker.step(step).await;
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    // It has not read its socket once in three seconds.
    let seen = stalled.see(1.0).await;
    assert!(
        seen.len() < STEPS as usize / 3,
        "{} frames had piled up",
        seen.len()
    );
    let last = seen.last().unwrap();
    assert_eq!(last.as_slice(), [(walker.local_id, STEPS)]);
}
