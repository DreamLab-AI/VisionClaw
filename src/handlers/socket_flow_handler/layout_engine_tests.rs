//! Which nodes the engine is told to hold and pin, driven over a real connection. The answers on
//! the socket carry the number the client used, so only the engine shows which page was meant.

use std::sync::Arc;
use std::time::Duration;

use actix_web::{web, App, HttpServer};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use nostr_sdk::prelude::*;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, Message as M};

use crate::actors::gpu::force_compute_actor::{ForceComputeActor, ProbeDragState};
use crate::actors::messages::{GetGraphData, ReloadGraphFromDatabase, SetAppGpuComputeAddr};
use crate::adapters::OxigraphGraphRepository;
use crate::app_state::AppState;
use crate::config::AppFullSettings;
use crate::models::graph::GraphData;
use crate::models::node::Node;
use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use crate::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use crate::services::nostr_service::NostrService;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Load `page-1` to `page-12` without those `gone`, with these `hidden`. Gives a way from a
/// page's name to its number.
async fn replace(state: &AppState, gone: &[u32], hidden: &[u32]) -> impl Fn(&str) -> u32 {
    let ids = (1..=12).filter(|id| !gone.contains(id));
    let nodes = ids.map(|id| {
        let mut node = Node::new_with_id(format!("page-{id}"), Some(id));
        let public = !hidden.contains(&id);
        node.metadata.insert("public".into(), public.to_string());
        if !public {
            node.metadata.insert("owner_pubkey".into(), "9".repeat(64));
        }
        node
    });
    let pages = GraphData {
        nodes: nodes.collect(),
        ..Default::default()
    };
    let store = OxigraphGraphRepository::from_store(state.ontology_repository.store().clone());
    store.save_graph(&pages).await.expect("saved");
    let graph = &state.graph_service_addr;
    graph.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
    let there = graph.send(GetGraphData).await.unwrap().unwrap();
    move |page| {
        let node = there.nodes.iter().find(|node| node.metadata_id == page);
        node.expect("the page is there").id
    }
}

async fn dial(port: u16, keys: &Keys) -> Ws {
    let event = EventBuilder::new(Kind::HttpAuth, "")
        .tags([
            Tag::custom(
                TagKind::Custom("u".into()),
                [format!("http://127.0.0.1:{port}/wss")],
            ),
            Tag::custom(TagKind::Custom("method".into()), ["GET"]),
        ])
        .sign_with_keys(keys)
        .unwrap()
        .as_json();
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(event);
    let mut req = format!("ws://127.0.0.1:{port}/wss")
        .into_client_request()
        .unwrap();
    let headers = req.headers_mut();
    let origin = format!("http://127.0.0.1:{port}");
    headers.insert("Origin", HeaderValue::from_str(&origin).unwrap());
    headers.insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&format!("visionclaw, nostr.{b64}")).unwrap(),
    );
    tokio_tungstenite::connect_async(req)
        .await
        .expect("opens")
        .0
}

/// Send a layout write and wait for nothing.
async fn say(ws: &mut Ws, kind: &str, node: u32, page: Option<&str>) {
    let mut data = json!({"nodeId": node, "position": {"x": 1.0, "y": 2.0, "z": 3.0}});
    if let Some(page) = page {
        data["metadataId"] = page.into();
    }
    let msg = json!({"type": kind, "data": data});
    ws.send(M::Text(msg.to_string())).await.unwrap();
}

/// Send a layout write and wait for the server to have read it. Gives the refusals heard meanwhile.
async fn write(ws: &mut Ws, kind: &str, node: u32, page: Option<&str>) -> Vec<Value> {
    say(ws, kind, node, page).await;
    refusals(ws).await
}

/// The refusals the server has sent and nobody has read yet.
async fn refusals(ws: &mut Ws) -> Vec<Value> {
    let mut refused = Vec::new();
    let mark = chrono::Utc::now().timestamp_micros();
    let ping = json!({"type": "ping", "timestamp": mark});
    ws.send(M::Text(ping.to_string())).await.unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(Ok(frame)) = ws.next().await {
            let M::Text(text) = frame else { continue };
            let v: Value = serde_json::from_str(&text).unwrap_or_default();
            if v["type"] == "layoutWriteRefused" {
                refused.push(v["data"].clone());
            }
            if v["type"] == "pong" && v["timestamp"] == mark {
                return;
            }
        }
        panic!("the socket closed");
    })
    .await
    .expect("answered");
    refused
}

/// The data folder of the process that [`the_engine_is_told_the_node_of_the_page_that_was_meant`] starts.
const OWN_PROCESS: &str = "LAYOUT_ENGINE_TEST_PROCESS";

/// The server's settings are those of the process, and the test replaces the graph in `DATA_DIR`: so
/// it has a process of its own, and there always a folder of its own.
#[test]
fn the_engine_is_told_the_node_of_the_page_that_was_meant() {
    let data = tempfile::tempdir().unwrap();
    let test = "handlers::socket_flow_handler::layout_engine_tests::in_a_process_of_its_own";
    let mut own = std::process::Command::new(std::env::current_exe().unwrap());
    own.args(["--exact", test, "--ignored", "--nocapture"])
        .env("DATA_DIR", data.path())
        .env(OWN_PROCESS, data.path());
    // `--ignored` would ask for the card there, so hide it unless this run asks.
    if !visionclaw_gpu::test_device::asked_for() {
        own.env("CUDA_VISIBLE_DEVICES", "");
    }
    let ran = own.output().unwrap();
    let said = [ran.stdout, ran.stderr].map(|text| String::from_utf8_lossy(&text).into_owned());
    assert!(
        ran.status.success() && said[0].contains("1 passed"),
        "{}",
        said.concat()
    );
}

#[actix_web::test]
#[ignore = "started by the test above, with a data folder of its own"]
async fn in_a_process_of_its_own() {
    let own = std::env::var_os(OWN_PROCESS);
    if own.is_none() || own != std::env::var_os("DATA_DIR") {
        return; // `DATA_DIR` may be a server's
    }
    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared);
    let github = Arc::new(github.await.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let session = "session".into();
    let mut state = AppState::new(settings, github, content, None, None, None, session)
        .await
        .expect("application state");
    let _ = replace(&state, &[], &[12]).await;
    let power = Keys::generate();
    let other_power = Keys::generate();
    let both = [&power, &other_power].map(|keys| keys.public_key().to_hex());
    std::env::set_var("POWER_USER_PUBKEYS", both.join(","));
    state.nostr_service = Some(web::Data::new(NostrService::new()));

    // The application hands out its own engine some time after it starts. Ours takes its place.
    for _ in 0..600 {
        if state.gpu_compute_addr.read().await.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Every ten seconds the supervisor hands it out again, to wherever it was told to: not here.
    let elsewhere = Arc::new(tokio::sync::RwLock::new(None));
    state
        .graph_service_addr
        .send(SetAppGpuComputeAddr { addr: elsewhere })
        .await
        .unwrap();
    // In a thread of its own, so that it can be busy while the connections go on.
    let thread = actix::Arbiter::new();
    let engine = actix::Actor::start_in_arbiter(&thread.handle(), |_| ForceComputeActor::new());
    *state.gpu_compute_addr.write().await = Some(engine.clone());
    // The nodes the engine keeps in place, and how many of them a hand has.
    let anchored = async || {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let probe = engine.send(ProbeDragState::Read).await.unwrap();
        (probe.pinned, probe.held)
    };

    let state = web::Data::new(state);
    let app = state.clone();
    let server = HttpServer::new(move || {
        App::new()
            .app_data(app.clone())
            .route("/wss", web::get().to(super::socket_flow_handler))
    })
    .workers(1)
    .bind("127.0.0.1:0")
    .unwrap();
    let port = server.addrs()[0].port();
    actix_web::rt::spawn(server.run());
    let mut ws = dial(port, &power).await;

    // Numbers are asked for after each load: a page keeps one until another page needs it. A
    // client that has not read the new graph is stood in for by a number that nothing has.
    const OLD: u32 = 50;

    // ---- the number the client sends is not the number of the page it names ----
    let number = replace(&state, &[1], &[12]).await;
    let four = number("page-4");
    let other = number("page-9");
    write(&mut ws, "nodeDragStart", other, Some("page-4")).await;
    assert_eq!(
        anchored().await,
        (vec![four], 1),
        "a drag holds the page named"
    );
    write(&mut ws, "nodeDragEnd", other, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![], 0));
    write(&mut ws, "nodePin", other, Some("page-4")).await;
    assert_eq!(
        anchored().await,
        (vec![four], 0),
        "a pin pins the page named"
    );
    write(&mut ws, "nodeUnpin", other, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![], 0));

    // ---- one's own pin on a page hidden since comes off that page and no other ----
    let number = replace(&state, &[], &[12]).await;
    let six = number("page-6");
    write(&mut ws, "nodePin", OLD, Some("page-6")).await;
    assert_eq!(anchored().await, (vec![six], 0));
    let _ = replace(&state, &[], &[6, 12]).await;
    write(&mut ws, "nodeUnpin", OLD, Some("page-6")).await;
    assert_eq!(anchored().await, (vec![], 0), "the hidden page is free");

    // ---- somebody else's pin on a page hidden since stays on it ----
    let number = replace(&state, &[], &[12]).await;
    let six = number("page-6");
    let mut theirs = dial(port, &other_power).await;
    write(&mut ws, "nodePin", six, Some("page-6")).await;
    write(&mut theirs, "nodePin", six, Some("page-6")).await;
    assert_eq!(anchored().await, (vec![six], 0));
    let _ = replace(&state, &[], &[6, 12]).await;
    write(&mut ws, "nodeUnpin", OLD, Some("page-6")).await;
    assert_eq!(anchored().await, (vec![six], 0), "another's pin stays");
    write(&mut theirs, "nodeUnpin", OLD, Some("page-6")).await;
    assert_eq!(anchored().await, (vec![], 0), "the last pin frees it");

    // ---- a still hand: the engine gets the node back, before and after the hand goes on ----
    let number = replace(&state, &[], &[12]).await;
    let four = number("page-4");
    write(&mut ws, "nodeDragStart", four, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![four], 1));
    for hand in ["kept still", "kept still again"] {
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert_eq!(anchored().await, (vec![], 0), "{hand}");
        write(&mut ws, "nodeDragUpdate", four, Some("page-4")).await;
        assert_eq!(anchored().await, (vec![four], 1), "{hand}: it goes on");
    }

    // ---- a second hand on a node: the first keeps it, the second is told, once ----
    write(&mut ws, "nodeDragStart", four, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![four], 1));
    let mut told = write(&mut theirs, "nodeDragStart", four, Some("page-4")).await;
    for _ in 0..3 {
        assert_eq!(anchored().await, (vec![four], 1));
        told.extend(write(&mut theirs, "nodeDragUpdate", four, Some("page-4")).await);
        write(&mut ws, "nodeDragUpdate", four, Some("page-4")).await;
    }
    write(&mut theirs, "nodeDragEnd", four, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![four], 1), "still in the first hand");
    told.extend(refusals(&mut theirs).await);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["requires"], "free_node");
    assert_eq!(told[0]["nodeId"], four);
    assert!(refusals(&mut ws).await.is_empty());
    write(&mut ws, "nodeDragEnd", four, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![], 0));
    let mut told = write(&mut theirs, "nodeDragStart", four, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![four], 1), "it was free");
    told.extend(write(&mut theirs, "nodeDragEnd", four, Some("page-4")).await);
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(anchored().await, (vec![], 0));

    // ---- a busy engine: a node taken again at once stays in the hand ----
    let busy = || engine.do_send(ProbeDragState::Busy(Duration::from_millis(400)));
    busy();
    say(&mut ws, "nodeDragStart", four, Some("page-4")).await;
    for _ in 0..3 {
        say(&mut ws, "nodeDragUpdate", four, Some("page-4")).await; // the last one still waits when the end comes
    }
    say(&mut ws, "nodeDragEnd", four, Some("page-4")).await;
    say(&mut ws, "nodeDragStart", four, Some("page-4")).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(refusals(&mut ws).await.is_empty());
    assert_eq!(anchored().await, (vec![four], 1), "the second grab");

    // ---- a late refusal ends the grab it is for, and not the next one, which is granted ----
    busy();
    write(&mut theirs, "nodeDragStart", four, Some("page-4")).await;
    write(&mut theirs, "nodeDragEnd", four, Some("page-4")).await;
    write(&mut ws, "nodeDragEnd", four, Some("page-4")).await;
    write(&mut theirs, "nodeDragStart", four, Some("page-4")).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(anchored().await, (vec![four], 1), "it was free by then");
    let told = refusals(&mut theirs).await;
    assert!(told.is_empty(), "{told:?}");
    write(&mut theirs, "nodeDragEnd", four, Some("page-4")).await;
    assert_eq!(anchored().await, (vec![], 0));
}
