//! A sync adds the classes of private pages while strangers who are signed in ask over HTTP and over
//! the socket. The server mounts its own route table and the connections are real. Whoever is
//! overtaken is told to ask again; nobody is told of a class.
//!
//! That the refusal comes for this reason alone, and what counts as an addition, is in
//! `classes_of_pages_not_loaded.rs`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use actix_web::{web, App, HttpServer};
use futures_util::{SinkExt, StreamExt};
use nostr_sdk::prelude::Keys;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_server::actors::messages::{
    LoadOntologyAxioms, ReloadGraphFromDatabase, ValidateOntology, ValidationMode,
};
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::analytics::FEATURE_FLAGS;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::owl_validator::PropertyGraph;
use visionclaw_server::utils::nip98::{generate_nip98_token, Nip98Config};
use visionclaw_server::{api_routes, handlers};

const PUBLIC: &str = "urn:t:Public";
/// How the classes begin that the sync adds. No page of theirs is ever loaded.
const NEW: &str = "urn:t:New";
/// Longer than a loaded machine needs. A read is overtaken within the first few tries.
const PATIENCE: Duration = Duration::from_secs(60);

/// The public page, and with `new` the private page of one more class.
fn pages(new: Option<usize>) -> GraphData {
    let mut graph = GraphData::new();
    let added = new.map(|i| (format!("{NEW}{i}"), "false"));
    let all = [(PUBLIC.to_string(), "true")].into_iter().chain(added);
    for (id, (iri, public)) in all.enumerate() {
        let mut page = Node::new_with_id(iri.clone(), Some(id as u32 + 1));
        page.owl_class_iri = Some(iri);
        page.metadata.insert("public".into(), public.into());
        graph.nodes.push(page);
    }
    graph
}

/// Signed by somebody new each time: nobody is asked for more often than they may.
fn token(url: String) -> String {
    let (method, body) = ("GET".into(), None);
    let config = Nip98Config { url, method, body };
    let token = generate_nip98_token(&Keys::generate(), &config).unwrap();
    format!("Nostr {token}")
}

#[actix_web::test]
async fn whoever_is_overtaken_asks_again_over_http_and_over_the_socket() {
    visionclaw_gpu::test_device::hide_unless_asked_for("a_sync_overtakes_a_read");
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    for unset in [
        "VISIONCLAW_DEV_MODE",
        "PUBKEY_VISIBILITY_FILTER",
        "ORCHESTRATOR_WS_URL",
        "PUBLIC_DEMO",
    ] {
        std::env::remove_var(unset);
    }
    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared).await;
    let github = Arc::new(github.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let state = AppState::new(settings, github, content, None, None, None, "s".into());
    let mut state = state.await.expect("application state");
    state.set_nostr_service(NostrService::new());
    let store = state.ontology_repository.clone();
    store.rebuild_from_corpus(&pages(None)).await.unwrap();
    state.graph_adapter.save_graph(&pages(None)).await.unwrap();
    let loaded = state.graph_service_addr.send(ReloadGraphFromDatabase);
    loaded.await.unwrap().unwrap();

    FEATURE_FLAGS.lock().await.ontology_validation = true;
    let validator = state.ontology_actor_addr.clone().expect("the validator");
    let source = "Ontology(<urn:t:o>\nDeclaration(Class(<urn:t:Public>))\n)".to_string();
    let format = Some("functional".to_string());
    let load = validator.send(LoadOntologyAxioms { source, format }).await;
    let job = ValidateOntology {
        ontology_id: load.unwrap().expect("the ontology loads"),
        graph_data: PropertyGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            metadata: Default::default(),
        },
        mode: ValidationMode::Full,
        job_id: Some("job".into()),
    };
    validator.send(job).await.unwrap().expect("a job");

    let graph_export = web::Data::new(handlers::graph_export_handler::GraphExportHandler::new(
        state.data_dir.clone(),
        state.share_repository.clone(),
    ));
    let limit = handlers::memory_cloud_query_rate_limit(60);
    let state = web::Data::new(state);
    let server = HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .app_data(web::Data::new(NostrService::new()))
            .app_data(web::Data::new(state.graph_service_addr.clone()))
            .app_data(state.feature_access.clone())
            .configure(|cfg| api_routes::mount(cfg, graph_export.clone(), limit.clone()))
    });
    let server = server.workers(1).bind(("127.0.0.1", 0)).unwrap();
    let at = format!("127.0.0.1:{}", server.addrs()[0].port());
    actix_web::rt::spawn(server.run());

    let client = reqwest::Client::new();
    let get = async |path: &str| {
        let url = format!("http://{at}{path}");
        let reply = client.get(&url).header("Authorization", token(url));
        let reply = reply.send().await;
        let reply = reply.unwrap();
        let status = reply.status().as_u16();
        let retry = reply.headers().contains_key("Retry-After");
        (status, retry, reply.text().await.unwrap())
    };
    let token = token(format!("http://{at}/wss"));
    let mut request = format!("ws://{at}/wss").into_client_request().unwrap();
    let headers = request.headers_mut();
    headers.insert("Origin", format!("http://{at}").parse().unwrap());
    headers.insert("Authorization", token.parse().unwrap());
    let opened = tokio_tungstenite::connect_async(request).await;
    let (mut socket, _) = opened.expect("the socket opens");
    let mut report = async || -> Value {
        let ask = json!({ "type": "ontology_validation", "ontologyId": "job" });
        socket.send(Message::Text(ask.to_string())).await.unwrap();
        let listen = async {
            loop {
                let frame = socket.next().await.expect("the socket stays open").unwrap();
                let Message::Text(text) = frame else { continue };
                let told: Value = serde_json::from_str(&text).unwrap_or_default();
                if told["type"] == "ontology_validation_update" && told.get("jobId").is_none() {
                    return told;
                }
            }
        };
        tokio::time::timeout(PATIENCE, listen)
            .await
            .expect("an answer")
    };
    const ROUTES: [&str; 3] = [
        "/api/ontology/classes",
        "/api/ontology/graph",
        "/api/ontology/report?jobId=job",
    ];

    // The validation is done.
    let begun = Instant::now();
    while get(ROUTES[2]).await.0 == 202 {
        assert!(begun.elapsed() < PATIENCE, "the validation never ends");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Nobody adds anything: everybody is answered.
    for path in ROUTES {
        let (status, _, body) = get(path).await;
        assert_eq!(status, 200, "{path}: {body}");
    }
    assert_eq!(report().await["status"], "completed");

    // On a thread of its own, one class after the other.
    let stop = Arc::new(AtomicBool::new(false));
    let sync = std::thread::spawn({
        let (stop, store) = (stop.clone(), store.clone());
        move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let mut added = 0;
            while !stop.load(Ordering::Relaxed) {
                let pages = pages(Some(added));
                let add = store.add_new_corpus_classes(&pages);
                assert_eq!(runtime.block_on(add).unwrap().classes, 1);
                added += 1;
            }
            added
        }
    });
    for path in ROUTES {
        let begun = Instant::now();
        loop {
            let (status, retry, body) = get(path).await;
            assert!(!body.contains(NEW), "{path}, {status}: {body}");
            if status == 503 {
                assert!(retry && body.contains("graph_loading"), "{path}: {body}");
                break;
            }
            assert_eq!(status, 200, "{path}: {body}");
            assert!(begun.elapsed() < PATIENCE, "{path} was never overtaken");
        }
    }
    let begun = Instant::now();
    loop {
        let told = report().await;
        assert!(!told.to_string().contains(NEW), "{told}");
        if told["status"] == "error" {
            assert!(told["message"].as_str().unwrap().contains("ask again"));
            for count in ["violations", "inferredTriples", "constraints"] {
                assert!(told.get(count).is_none(), "{told}");
            }
            break;
        }
        assert_eq!(told["status"], "completed", "{told}");
        assert!(begun.elapsed() < PATIENCE, "the socket was never overtaken");
    }
    stop.store(true, Ordering::Relaxed);
    let added = sync.join().unwrap();
    println!("{added} classes were added meanwhile");

    // The sync is over. Everybody is answered again, and the new classes are still nobody's.
    for path in ROUTES {
        let (status, _, body) = get(path).await;
        assert_eq!(status, 200, "{path}: {body}");
        assert!(!body.contains(NEW), "{path}: {body}");
    }
    assert_eq!(report().await["status"], "completed");
}
