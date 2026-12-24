//! What the engine and its analysers say of the whole graph, asked for over the routes by somebody
//! signed out, somebody signed in from whom a page is hidden, and the owner of that page.

use std::sync::Arc;
use std::time::Duration;

use actix_web::{test, web, App};
use nostr_sdk::prelude::Keys;
use serde_json::Value;

use visionclaw_server::actors::messages::{GetPhysicsStats, ReloadGraphFromDatabase};
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::{analytics, ontology_physics};
use visionclaw_server::handlers::consolidated_health_handler;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::utils::nip98::{generate_nip98_token, Nip98Config};

/// Pages everybody sees, and those of the owner beside them. Without a card the engine reports no
/// node at all and with one every node, so its figure is never [`PUBLIC`].
const PUBLIC: u32 = 2;
const PRIVATE: u32 = 3;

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
    let state = AppState::new(settings, github, content, None, None, None, "s".into())
        .await
        .expect("application state");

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

    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(state))
            .app_data(web::Data::new(NostrService::new()))
            .service(
                web::scope("/api")
                    .configure(analytics::config)
                    .configure(ontology_physics::configure_routes)
                    .configure(consolidated_health_handler::configure_routes),
            ),
    )
    .await;
    let ask = async |path: &str, who: Option<&Keys>| -> Value {
        let mut request = test::TestRequest::get()
            .uri(path)
            .insert_header(("Host", "localhost"));
        if let Some(keys) = who {
            let token = generate_nip98_token(
                keys,
                &Nip98Config {
                    url: format!("http://localhost{path}"),
                    method: "GET".into(),
                    body: None,
                },
            )
            .unwrap();
            request = request.insert_header(("Authorization", format!("Nostr {token}")));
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
        let nodes = if everything {
            by_engine.nodes_count
        } else {
            PUBLIC
        };

        let stats = ask("/api/analytics/stats", who).await;
        for count in [
            &stats["physicsStats"]["nodes_count"],
            &stats["physicsStats"]["num_nodes"],
            &stats["systemMetrics"]["activeNodes"],
        ] {
            assert_eq!(*count, nodes, "{name}: {stats}");
        }

        let status = ask("/api/analytics/gpu-status", who).await;
        assert_eq!(
            status["compute"]["nodes_processed"], nodes,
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
    }
}
