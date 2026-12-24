//! Who may move and pin nodes over `/wss`, driven over real connections against
//! the real handler (ADR-2010).
//!
//! * The role is read for each message, so a change reaches a socket that is
//!   already open, in both directions, and ends a hold in progress.
//! * A power user's socket ends when they stop being one.
//! * A refused client is told which role it has and which it needs.

use std::sync::Arc;
use std::time::Duration;

use actix_web::{web, App, HttpServer};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use nostr_sdk::prelude::*;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, Message as M};

use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::mcp_relay_handler::mcp_relay_handler;
use visionclaw_server::handlers::socket_flow_handler::socket_flow_handler;
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::role_store::{set_global_role_store, RoleStore};

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// How long to wait for a reply that must arrive (a loaded machine is slow).
const PATIENT: Duration = Duration::from_secs(60);

fn hex(keys: &Keys) -> String {
    keys.public_key().to_hex()
}

/// Open `/wss` as `keys`, signed as the web client signs it.
async fn dial(port: u16, keys: &Keys) -> Ws {
    try_dial(port, "/wss", keys)
        .await
        .expect("a signed upgrade opens")
}

async fn try_dial(
    port: u16,
    path: &str,
    keys: &Keys,
) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    let event = EventBuilder::new(Kind::HttpAuth, "")
        .tags([
            Tag::custom(
                TagKind::Custom("u".into()),
                [format!("http://127.0.0.1:{port}{path}")],
            ),
            Tag::custom(TagKind::Custom("method".into()), ["GET"]),
            Tag::custom(
                TagKind::Custom("nonce".into()),
                [uuid::Uuid::new_v4().to_string()],
            ),
        ])
        .sign_with_keys(keys)
        .unwrap()
        .as_json();
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(event);
    let mut req = format!("ws://127.0.0.1:{port}{path}")
        .into_client_request()
        .unwrap();
    let headers = req.headers_mut();
    headers.insert(
        "Origin",
        HeaderValue::from_str(&format!("http://127.0.0.1:{port}")).unwrap(),
    );
    headers.insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&format!("visionclaw, nostr.{b64}")).unwrap(),
    );
    tokio_tungstenite::connect_async(req)
        .await
        .map(|(ws, _)| ws)
}

async fn send(ws: &mut Ws, kind: &str, node: u32) {
    let msg = json!({"type": kind, "data": {
        "nodeId": node, "position": {"x": 1.0, "y": 2.0, "z": 3.0}, "timestamp": 1}});
    ws.send(M::Text(msg.to_string())).await.unwrap();
}

/// Everything the server says about layout writes until it answers a `ping`,
/// which it reads after whatever was sent before.
async fn answers(ws: &mut Ws) -> Vec<Value> {
    let mark = chrono::Utc::now().timestamp_micros();
    ws.send(M::Text(
        json!({"type": "ping", "timestamp": mark}).to_string(),
    ))
    .await
    .unwrap();
    let mut said = Vec::new();
    tokio::time::timeout(PATIENT, async {
        while let Some(Ok(frame)) = ws.next().await {
            let M::Text(text) = frame else { continue };
            let v: Value = serde_json::from_str(&text).unwrap_or_default();
            match v["type"].as_str().unwrap_or("") {
                "pong" if v["timestamp"] == mark => return,
                t if t.starts_with("node") || t == "layoutWriteRefused" => said.push(v),
                _ => {}
            }
        }
        panic!("the socket closed");
    })
    .await
    .expect("the server answers a ping");
    said
}

async fn ask(ws: &mut Ws, kind: &str, node: u32) -> Vec<Value> {
    send(ws, kind, node).await;
    answers(ws).await
}

fn assert_refused(said: &[Value], action: &str, node: u32, role: &str, requires: &str) {
    assert_eq!(said.len(), 1, "one answer to {action}: {said:?}");
    assert_eq!(said[0]["type"], "layoutWriteRefused", "{action}: {said:?}");
    let data = &said[0]["data"];
    assert_eq!(data["action"], action);
    assert_eq!(data["nodeId"], node);
    assert_eq!(data["role"], role, "{data}");
    assert_eq!(data["requires"], requires, "{data}");
    let message = data["message"].as_str().unwrap().to_lowercase();
    let named = if requires == "editor" {
        "editor"
    } else {
        "read-only demo"
    };
    assert!(message.contains(named), "names what is missing: {message}");
}

fn assert_done(said: &[Value], ack: &str) {
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["type"], ack);
}

#[actix_web::test]
async fn layout_writes_follow_the_callers_present_role() {
    let _ = env_logger::builder().is_test(true).try_init();
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    std::env::remove_var("ORCHESTRATOR_WS_URL");
    for var in ["VISIONCLAW_DEV_MODE", "ALLOW_INSECURE_DEFAULTS"] {
        std::env::remove_var(var);
    }

    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = Arc::new(
        GitHubClient::new(GitHubConfig::disabled(), shared)
            .await
            .unwrap(),
    );
    let content = Arc::new(ContentAPI::new(github.clone()));
    visionclaw_gpu::test_device::hide_unless_asked_for("wss_layout_write_roles");
    let mut state = AppState::new(
        settings,
        github,
        content,
        None,
        None,
        None,
        "session".into(),
    )
    .await
    .expect("application state");
    let [editor, viewer, unlisted, power] = [(); 4].map(|()| Keys::generate());
    std::env::set_var("POWER_USER_PUBKEYS", hex(&power));
    state.nostr_service = Some(web::Data::new(NostrService::new()));
    let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
    let roles = Arc::new(
        RoleStore::new_with_default(Arc::new(conn), UserRole::Viewer)
            .await
            .unwrap(),
    );
    assert!(set_global_role_store(roles.clone()).is_ok());
    for (keys, role) in [(&editor, UserRole::Editor), (&viewer, UserRole::Viewer)] {
        roles.set(&hex(keys), role, None).await.unwrap();
    }

    let state = web::Data::new(state);
    let server = HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .route("/wss", web::get().to(socket_flow_handler))
            .route("/ws/mcp-relay", web::get().to(mcp_relay_handler))
    })
    .workers(1)
    .bind("127.0.0.1:0")
    .unwrap();
    let port = server.addrs()[0].port();
    actix_web::rt::spawn(server.run());

    // ---- demoted while holding a node, on the socket that is already open ----
    let mut ws = dial(port, &editor).await;
    assert_done(&ask(&mut ws, "nodeDragStart", 7).await, "nodeDragStartAck");
    roles
        .set(&hex(&editor), UserRole::Viewer, None)
        .await
        .unwrap();
    let said = ask(&mut ws, "nodeDragStart", 8).await;
    assert_refused(&said, "nodeDragStart", 8, "viewer", "editor");

    // ---- promoted again, same socket ------------------------------------------
    // Both hands are free: the hold on 7 ended with the refusal.
    roles
        .set(&hex(&editor), UserRole::Editor, None)
        .await
        .unwrap();
    for node in [8, 9] {
        assert_done(
            &ask(&mut ws, "nodeDragStart", node).await,
            "nodeDragStartAck",
        );
        // An update is applied and not answered.
        assert_eq!(
            ask(&mut ws, "nodeDragUpdate", node).await,
            Vec::<Value>::new()
        );
    }
    // Demoted mid-drag: told once, not for every frame of the drag.
    roles
        .set(&hex(&editor), UserRole::Viewer, None)
        .await
        .unwrap();
    let said = ask(&mut ws, "nodeDragUpdate", 9).await;
    assert_refused(&said, "nodeDragUpdate", 9, "viewer", "editor");
    for _ in 0..5 {
        send(&mut ws, "nodeDragUpdate", 9).await;
    }
    assert_eq!(ask(&mut ws, "nodeDragEnd", 9).await, Vec::<Value>::new());
    roles
        .set(&hex(&editor), UserRole::Editor, None)
        .await
        .unwrap();
    for node in [8, 9] {
        assert_done(
            &ask(&mut ws, "nodeDragStart", node).await,
            "nodeDragStartAck",
        );
    }

    assert_done(&ask(&mut ws, "nodeDragEnd", 8).await, "nodeDragEndAck");
    // Messages sent back to back are answered in the order they were sent.
    for (kind, node) in [
        ("nodeDragEnd", 9),
        ("nodeDragStart", 10),
        ("nodeDragEnd", 10),
    ] {
        send(&mut ws, kind, node).await;
    }
    let order: Vec<(String, u64)> = answers(&mut ws)
        .await
        .iter()
        .map(|v| {
            (
                v["type"].as_str().unwrap().into(),
                v["data"]["nodeId"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        order,
        [
            ("nodeDragEndAck".to_string(), 9),
            ("nodeDragStartAck".to_string(), 10),
            ("nodeDragEndAck".to_string(), 10),
        ]
    );
    // An Editor may pin as well as drag, and loses both with the role (ADR-2245).
    assert_done(&ask(&mut ws, "nodePin", 9).await, "nodePinAck");
    assert_done(&ask(&mut ws, "nodeUnpin", 9).await, "nodeUnpinAck");
    roles
        .set(&hex(&editor), UserRole::Viewer, None)
        .await
        .unwrap();
    let said = ask(&mut ws, "nodePin", 9).await;
    assert_refused(&said, "nodePin", 9, "viewer", "editor");

    // ---- a Viewer, and a signer nobody has given a role -------------------------
    for keys in [&viewer, &unlisted] {
        let mut ws = dial(port, keys).await;
        for kind in ["nodeDragStart", "nodePin", "nodeUnpin"] {
            assert_refused(&ask(&mut ws, kind, 3).await, kind, 3, "viewer", "editor");
        }
    }

    // ---- a power user, then demoted by an explicit role ---------------------------
    // This socket is also sent what only a power user may read, so it ends with
    // the level (`ws_upgrade::Standing`): the unpin is never acknowledged.
    let mut ws = dial(port, &power).await;
    assert_done(&ask(&mut ws, "nodePin", 4).await, "nodePinAck");
    roles
        .set(&hex(&power), UserRole::Viewer, None)
        .await
        .unwrap();
    let msg = json!({"type": "nodeUnpin", "data": {"nodeId": 4, "timestamp": 1}});
    // The server may already have closed the socket.
    let _ = ws.send(M::Text(msg.to_string())).await;
    tokio::time::timeout(PATIENT, async {
        while let Some(Ok(frame)) = ws.next().await {
            if let M::Text(text) = frame {
                assert!(!text.contains("nodeUnpinAck"), "{text}");
            }
        }
    })
    .await
    .expect("the socket ends when the power user's level does");

    // On a new socket the same person is answered as the Viewer they now are.
    let mut ws = dial(port, &power).await;
    let said = ask(&mut ws, "nodeUnpin", 4).await;
    assert_refused(&said, "nodeUnpin", 4, "viewer", "editor");

    // ---- a read-only public demo: no role is enough --------------------------------
    std::env::set_var("PUBLIC_DEMO", "read-only");
    let mut ws = dial(port, &editor).await;
    roles
        .set(&hex(&editor), UserRole::Editor, None)
        .await
        .unwrap();
    for kind in ["nodeDragStart", "nodePin", "nodeUnpin"] {
        let said = ask(&mut ws, kind, 5).await;
        assert_refused(&said, kind, 5, "editor", "writable_server");
    }
    // A socket that writes is refused at the upgrade, and only in a demo.
    let refusal = |r: Result<Ws, tokio_tungstenite::tungstenite::Error>| match r {
        Err(tokio_tungstenite::tungstenite::Error::Http(res)) => (
            res.status().as_u16(),
            String::from_utf8_lossy(res.body().as_deref().unwrap_or_default()).into_owned(),
        ),
        other => panic!("expected a refusal: {other:?}"),
    };
    let (status, body) = refusal(try_dial(port, "/ws/mcp-relay", &editor).await);
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("read_only_demo"), "{body}");
    std::env::remove_var("PUBLIC_DEMO");
    // Past the check, it is refused only for having no orchestrator.
    let (status, body) = refusal(try_dial(port, "/ws/mcp-relay", &editor).await);
    assert_eq!(status, 503, "{body}");
}
