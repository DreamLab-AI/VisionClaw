//! What the engine and its analysers say of the whole graph, asked for over the routes by somebody
//! signed out, somebody signed in from whom a page is hidden, and the owner of that page. The two
//! who are signed in ask over the analytics socket as well.

use std::sync::Arc;
use std::time::Duration;

use actix_web::{test, web, App, HttpServer};
use futures_util::{SinkExt, StreamExt};
use nostr_sdk::prelude::Keys;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

use visionclaw_domain::models::edge::Edge;
use visionclaw_server::actors::messages::{GetPhysicsStats, ReloadGraphFromDatabase};
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::analytics::{self, ClusteringTask, CLUSTERING_TASKS};
use visionclaw_server::handlers::api_handler::ontology_physics;
use visionclaw_server::handlers::consolidated_health_handler;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::utils::nip98::{generate_nip98_token, Nip98Config};

/// Pages everybody sees, and those of the owner beside them. Without a card the engine reports no
/// node at all and with one every node, so its figure is never [`PUBLIC`]. The same holds for edges.
const PUBLIC: u32 = 2;
const PRIVATE: u32 = 3;
/// One edge between public pages, one that leads to a private page, one between private pages.
const EDGES: [(u32, u32); 3] = [(1, 2), (2, 3), (3, 4)];
const PUBLIC_EDGES: u32 = 1;
/// Clusters of a finished run over the whole graph.
const CLUSTERS: usize = 3;

fn token(keys: &Keys, url: String) -> String {
    let method = "GET".into();
    let body = None;
    let token = generate_nip98_token(keys, &Nip98Config { url, method, body }).unwrap();
    format!("Nostr {token}")
}

/// The metrics and the clustering progress that the analytics socket on `port` sends `who`.
async fn told_by_the_socket(port: u16, who: &Keys) -> (Value, Value) {
    let at = format!("127.0.0.1:{port}");
    let mut request = format!("ws://{at}/api/analytics/ws")
        .into_client_request()
        .unwrap();
    for (name, value) in [
        ("Origin", format!("http://{at}")),
        (
            "Authorization",
            token(who, format!("http://{at}/api/analytics/ws")),
        ),
    ] {
        request.headers_mut().insert(name, value.parse().unwrap());
    }
    let (mut socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("the socket opens");
    let ask = json!({ "messageType": "requestImmediateUpdate", "data": null,
                      "timestamp": 0, "clientId": null });
    socket.send(Message::Text(ask.to_string())).await.unwrap();
    let (mut metrics, mut progress) = (None, None);
    let listen = async {
        while metrics.is_none() || progress.is_none() {
            let frame = socket.next().await.expect("the socket stays open").unwrap();
            let Message::Text(text) = frame else { continue };
            let message: Value = serde_json::from_str(&text).unwrap();
            match message["messageType"].as_str() {
                Some("gpuMetricsUpdate") => metrics = Some(message["data"].clone()),
                Some("clusteringProgress") => progress = Some(message["data"].clone()),
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), listen)
        .await
        .expect("both messages");
    (metrics.unwrap(), progress.unwrap())
}

#[actix_web::test]
async fn whole_graph_figures_go_only_to_those_who_see_the_whole_graph() {
    visionclaw_gpu::test_device::hide_unless_asked_for("whole_graph_figures_routes");
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    for unset in [
        "VISIONCLAW_DEV_MODE",
        "PUBKEY_VISIBILITY_FILTER",
        "ORCHESTRATOR_WS_URL",
    ] {
        std::env::remove_var(unset);
    }

    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = Arc::new(
        GitHubClient::new(GitHubConfig::disabled(), shared)
            .await
            .unwrap(),
    );
    let content = Arc::new(ContentAPI::new(github.clone()));
    let mut state = AppState::new(settings, github, content, None, None, None, "s".into())
        .await
        .expect("application state");
    state.set_nostr_service(NostrService::new());

    let owner = Keys::generate();
    let pages = (0..PUBLIC + PRIVATE)
        .map(|id| {
            let mut page =
                visionclaw_domain::models::node::Node::new_with_id(format!("n{id}"), None);
            page.id = id + 1; // The store takes 0 for "no number yet".
            let public = id < PUBLIC;
            page.metadata.insert("public".into(), public.to_string());
            if !public {
                let owner = owner.public_key().to_hex();
                page.metadata.insert("owner_pubkey".into(), owner);
            }
            page
        })
        .collect();
    state.graph_adapter.batch_add_nodes(pages).await.unwrap();
    let edges = EDGES.map(|(from, to)| Edge::new(from, to, 1.0)).to_vec();
    state.graph_adapter.batch_add_edges(edges).await.unwrap();
    let graph = state.graph_service_addr.clone();
    graph.send(ReloadGraphFromDatabase).await.unwrap().unwrap();

    let mut engine = None;
    for _ in 0..100 {
        engine = state.get_gpu_compute_addr().await;
        if engine.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let engine = engine.expect("the engine, with or without a card");

    let clusters = (0..CLUSTERS).map(|i| visionclaw_domain::analytics::Cluster {
        id: i.to_string(),
        label: String::new(),
        node_count: 1,
        coherence: 1.0,
        color: String::new(),
        keywords: Vec::new(),
        nodes: vec![i as u32],
        centroid: None,
    });
    let run = ClusteringTask {
        task_id: "run".into(),
        method: "kmeans".into(),
        status: "completed".into(),
        progress: 1.0,
        started_at: 0,
        numbering: 0,
        clusters: Some(clusters.collect()),
        error: None,
    };
    CLUSTERING_TASKS.lock().await.insert("run".into(), run);

    let state = web::Data::new(state);
    let app = move || {
        App::new()
            .app_data(state.clone())
            .app_data(web::Data::new(NostrService::new()))
            .service(
                web::scope("/api")
                    .configure(analytics::config)
                    .configure(ontology_physics::configure_routes)
                    .configure(consolidated_health_handler::configure_routes),
            )
    };
    let server = HttpServer::new(app.clone())
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let port = server.addrs()[0].port();
    actix_web::rt::spawn(server.run());
    let app = test::init_service(app()).await;
    let ask = async |path: &str, who: Option<&Keys>| -> Value {
        let mut request = test::TestRequest::get()
            .uri(path)
            .insert_header(("Host", "localhost"));
        if let Some(keys) = who {
            let token = token(keys, format!("http://localhost{path}"));
            request = request.insert_header(("Authorization", token));
        }
        let reply = test::call_service(&app, request.to_request()).await;
        assert!(reply.status().is_success(), "{path}: {}", reply.status());
        let body: Value = test::read_body_json(reply).await;
        body.get("data").cloned().unwrap_or(body)
    };

    let stranger = Keys::generate();
    for (name, who, sees) in [
        ("signed out", None, PUBLIC),
        ("a stranger", Some(&stranger), PUBLIC),
        ("the owner", Some(&owner), PUBLIC + PRIVATE),
    ] {
        let everything = sees == PUBLIC + PRIVATE;
        // Whoever sees everything is told what the engine says, whatever that is here.
        let by_engine = engine.send(GetPhysicsStats).await.unwrap().unwrap();
        assert_ne!(
            by_engine.nodes_count, PUBLIC,
            "the figures can be told apart"
        );
        // It counts an edge from both ends.
        let engine_edges = by_engine.num_edges / 2;
        assert_ne!(engine_edges, PUBLIC_EDGES);
        let (nodes, edges) = if everything {
            (by_engine.nodes_count, engine_edges)
        } else {
            (PUBLIC, PUBLIC_EDGES)
        };

        let stats = ask("/api/analytics/stats", who).await;
        for count in [
            &stats["physicsStats"]["nodes_count"],
            &stats["physicsStats"]["num_nodes"],
            &stats["systemMetrics"]["activeNodes"],
        ] {
            assert_eq!(*count, nodes, "{name}: {stats}");
        }
        for count in [
            &stats["physicsStats"]["edges_count"],
            &stats["physicsStats"]["num_edges"],
            &stats["systemMetrics"]["activeEdges"],
        ] {
            assert_eq!(*count, edges, "{name}: {stats}");
        }

        let status = ask("/api/analytics/gpu-status", who).await;
        assert_eq!(
            status["compute"]["nodes_processed"], nodes,
            "{name}: {status}"
        );
        assert_eq!(
            status["compute"]["edges_processed"], edges,
            "{name}: {status}"
        );

        let components = ask("/api/analytics/pathfinding/stats/components", who).await;
        assert_eq!(components["total_computations"], 0, "{name}: {components}");
        for key in ["avg_num_components", "last_num_components"] {
            assert_eq!(
                components.get(key).is_some(),
                everything,
                "{name}: {components}"
            );
        }

        let health = ask("/api/health/physics", who).await;
        let line = health["details"].as_str().expect("the diagnostics");
        assert!(
            line.contains(&format!("Graph: {sees} nodes")),
            "{name}: {line}"
        );
        assert!(line.contains("GPU compute: available"), "{name}: {line}");
        assert!(!line.contains("num_nodes"), "{name}: {line}");

        // Totals over the whole ontology store: a number, also when it is 0, or nothing at all.
        let constraints = ask("/api/ontology-physics/constraints", who).await;
        for total in ["activeConstraints", "totalConstraints", "axiomsProcessed"] {
            assert!(constraints.get(total).is_some(), "{name}: {constraints}");
            assert_eq!(
                constraints[total].is_u64(),
                everything,
                "{name}, {total}: {constraints}"
            );
        }
        let trust = ask("/api/ontology-physics/trust-status", who).await;
        assert!(trust["shacl"]["shapesLoaded"].is_u64(), "{name}: {trust}");
        assert_eq!(
            trust["provenance"]["triplesStored"].is_u64(),
            everything,
            "{name}: {trust}"
        );

        if let Some(keys) = who {
            let (metrics, progress) = told_by_the_socket(port, keys).await;
            assert_eq!(metrics["computeEdges"], edges, "{name}: {metrics}");
            let found = if everything {
                json!(CLUSTERS)
            } else {
                Value::Null
            };
            assert_eq!(progress["clustersFound"], found, "{name}: {progress}");
            assert_eq!(progress["taskId"], "run", "{name}: {progress}");
        }
    }
}
