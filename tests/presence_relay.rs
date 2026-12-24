//! The relay attack on the room sign-in (ADR-2264): a dishonest server that a headset was pointed
//! at passes an honest server's challenge on to it, and uses the answer to enter a room of the
//! honest server as the person who wears the headset.
//!
//! The honest server is the real one, the dishonest one is written out here and may say anything
//! about where it was reached, and the headset is either the tests' own client or, when it has
//! been built, the headset's own code in a process of its own.

use std::sync::Arc;
use std::time::Duration;

use actix_web::{web, App, HttpServer};
use futures::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};
use visionclaw_server::handlers::presence_handler::{
    new_room_registry, new_seen_nonce_cache, ws_presence, PresenceHandlerState,
};
use visionclaw_server::services::node_sight::NoSight;
use visionclaw_server::services::nostr_identity_verifier::NostrIdentityVerifier;
use visionclaw_server::services::room_admission::{ConfiguredRoomAdmission, PresenceRoomSettings};

mod presence_client;
use presence_client::{enter, key, own_address, DEMO_ROOM};

/// An honest server that lets any key in, so that only the sign-in stands in the way.
async fn honest() -> std::net::SocketAddr {
    let settings = PresenceRoomSettings::from_values(None, None, None).admitting_any_key(Some("1"));
    let state = web::Data::new(PresenceHandlerState {
        registry: new_room_registry(),
        identity_verifier: Arc::new(NostrIdentityVerifier::new()),
        seen_nonces: new_seen_nonce_cache(),
        max_members_per_room: settings.max_members_per_room,
        admission: Arc::new(ConfiguredRoomAdmission::new(settings, None)),
        node_sight: Arc::new(NoSight),
    });
    let server = HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .route("/ws/presence", web::get().to(ws_presence))
    })
    .workers(1)
    .bind("127.0.0.1:0")
    .unwrap();
    let address = server.addrs()[0];
    actix_web::rt::spawn(server.run());
    address
}

/// What the dishonest server tells the honest one about the address it was reached at.
#[derive(Debug, Clone, Copy)]
enum Claims {
    Nothing,
    /// The address the headset dialled, which the signature names.
    ItsOwnHost,
    ItsOwnForwardedHost,
}

/// One headset's visit to a dishonest server that relays it to `honest`. Returns where to dial,
/// and what the honest server answered the relayed sign-in with.
async fn dishonest(
    honest: std::net::SocketAddr,
    claims: Claims,
) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let here = listener.local_addr().unwrap();
    let relay = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut headset = tokio_tungstenite::accept_async(tcp).await.unwrap();

        let mut request = format!("ws://{honest}/ws/presence")
            .into_client_request()
            .unwrap();
        let headers = request.headers_mut();
        headers.insert("X-Real-IP", own_address().parse().unwrap());
        let lie = here.to_string().parse().unwrap();
        match claims {
            Claims::Nothing => {}
            Claims::ItsOwnHost => drop(headers.insert("Host", lie)),
            Claims::ItsOwnForwardedHost => drop(headers.insert("X-Forwarded-Host", lie)),
        }
        let (mut server, _) = tokio_tungstenite::connect_async(request).await.unwrap();

        let challenge = server.next().await.unwrap().unwrap();
        headset.send(challenge).await.unwrap();
        let answer = loop {
            match headset.next().await {
                Some(Ok(Message::Text(text))) => break text,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                other => return format!("the headset signed nothing: {other:?}"),
            }
        };
        server.send(Message::Text(answer)).await.unwrap();
        let verdict = loop {
            match server.next().await {
                Some(Ok(text @ Message::Text(_))) => break text,
                Some(Ok(close @ Message::Close(_))) => break close,
                Some(Ok(_)) => {}
                other => return format!("the honest server hung up: {other:?}"),
            }
        };
        headset.send(verdict.clone()).await.unwrap();
        verdict.to_string()
    });
    (format!("ws://{here}"), relay)
}

async fn verdict(relay: tokio::task::JoinHandle<String>) -> String {
    let verdict = tokio::time::timeout(Duration::from_secs(40), relay);
    verdict.await.expect("an answer in time").unwrap()
}

/// The dishonest server's address is not the honest one's, or is a loopback one at a port that is
/// not its own.
fn refused_as_not_for_here(said: &str) -> bool {
    said.contains("signed for another address") || said.contains("localhost names every machine")
}

const LIES: [Claims; 3] = [
    Claims::Nothing,
    Claims::ItsOwnHost,
    Claims::ItsOwnForwardedHost,
];

#[actix_web::test]
async fn a_dishonest_server_cannot_enter_another_servers_room_as_its_visitor() {
    let honest = honest().await;
    let direct = enter(&format!("ws://{honest}/ws/presence"), DEMO_ROOM, &key()).await;
    assert_eq!(direct.close_code(), None, "the honest way in: {direct:?}");

    let mut entered = Vec::new();
    for claims in LIES {
        let (dial, relay) = dishonest(honest, claims).await;
        let victim = key();
        enter(&format!("{dial}/ws/presence"), DEMO_ROOM, &victim).await;
        let said = verdict(relay).await;
        if !refused_as_not_for_here(&said) {
            entered.push((claims, said));
        }
    }
    assert!(entered.is_empty(), "relayed: {entered:?}");
}

/// The same with the headset's own code. Build it first and say where it is:
///
/// ```text
/// (cd xr-client/rust && cargo build --example live_handshake)
/// HEADSET_HANDSHAKE=<target>/debug/examples/live_handshake \
///   cargo test --test presence_relay -- --ignored
/// ```
#[actix_web::test]
#[ignore = "needs the headset's live_handshake example, which is built in its own workspace"]
async fn a_dishonest_server_cannot_enter_as_the_wearer_of_a_real_headset() {
    let program = std::env::var("HEADSET_HANDSHAKE").expect("HEADSET_HANDSHAKE: see above");
    let run = |base: String| {
        let mut headset = tokio::process::Command::new(&program);
        headset
            .env("XR_BACKEND_WS", base)
            .env("ROOM_URN", DEMO_ROOM);
        async move {
            let out = headset.output().await.expect("the headset runs");
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
    };
    let honest = honest().await;
    let direct = run(format!("ws://{honest}")).await;
    assert!(direct.contains("joined as"), "the honest way in: {direct}");

    let mut entered = Vec::new();
    for claims in LIES {
        let (dial, relay) = dishonest(honest, claims).await;
        let headset = run(dial).await;
        let said = verdict(relay).await;
        if !refused_as_not_for_here(&said) {
            entered.push((claims, said, headset));
        }
    }
    assert!(entered.is_empty(), "relayed: {entered:#?}");
}
