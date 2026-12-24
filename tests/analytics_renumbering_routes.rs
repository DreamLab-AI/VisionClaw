//! The analytics routes after a load that gave a number to another page.

use std::collections::HashMap;
use std::sync::Arc;

use actix_web::{test, web, App};
use serde_json::{json, Value};

use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::analytics::{self, Cluster, CLUSTERING_TASKS};
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;

#[actix_web::test]
async fn kept_answers_are_not_given_for_other_numbers() {
    use visionclaw_server::actors::messages::ReloadGraphFromDatabase;
    use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;

    visionclaw_gpu::test_device::hide_unless_asked_for("analytics_renumbering_routes");
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    std::env::set_var("VISIONCLAW_DEV_MODE", "1");
    std::env::remove_var("ORCHESTRATOR_WS_URL");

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
    let repo = state.graph_adapter.clone();
    for id in [20, 30, 40] {
        let mut page = visionclaw_domain::models::node::Node::new_with_id(format!("n{id}"), None);
        page.id = id;
        page.metadata.insert("public".into(), "true".into());
        repo.batch_add_nodes(vec![page]).await.unwrap();
    }
    let graph = state.graph_service_addr.clone();
    graph.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
    let table = state.node_analytics.clone();
    let numbering = table.read().unwrap().numbering();
    visionclaw_server::services::node_analytics::publish(&table, numbering, |of| {
        for number in 0..3 {
            of.entry(number).or_default().community_id = 1;
        }
    })
    .unwrap();
    let cluster = Cluster {
        id: "kept".into(),
        label: "kept".into(),
        node_count: 1,
        coherence: 1.0,
        color: "#000000".into(),
        keywords: Vec::new(),
        nodes: vec![2],
        centroid: Some([1.0, 2.0, 3.0]),
    };
    CLUSTERING_TASKS.lock().await.insert(
        "t".into(),
        analytics::ClusteringTask {
            task_id: "t".into(),
            method: "dbscan".into(),
            status: "completed".into(),
            progress: 1.0,
            started_at: 1,
            numbering,
            clusters: Some(vec![cluster]),
            error: None,
        },
    );

    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(state))
            .app_data(web::Data::new(NostrService::new()))
            .configure(analytics::config),
    )
    .await;
    let labelled = || async {
        let request = test::TestRequest::get()
            .uri("/analytics/communities/labels")
            .to_request();
        let reply: Value = test::call_and_read_body_json(&app, request).await;
        let sizes: HashMap<u64, u64> = reply["data"]["communities"]
            .as_array()
            .unwrap_or_else(|| panic!("labels: {reply}"))
            .iter()
            .map(|c| {
                (
                    c["communityId"].as_u64().unwrap(),
                    c["size"].as_u64().unwrap(),
                )
            })
            .collect();
        sizes
    };
    assert_eq!(labelled().await, HashMap::from([(1, 3)]));

    repo.batch_remove_nodes(vec![30]).await.unwrap();
    graph.send(ReloadGraphFromDatabase).await.unwrap().unwrap();

    assert_eq!(
        labelled().await,
        HashMap::from([(1, 2)]),
        "not the kept labels"
    );
    let request = test::TestRequest::post()
        .uri("/analytics/clustering/focus")
        .set_json(json!({ "clusterId": "kept" }))
        .to_request();
    let reply: Value = test::call_and_read_body_json(&app, request).await;
    assert_eq!(
        reply["data"]["error"],
        "The graph has changed since the last clustering run; run it again to see clusters",
        "{reply}"
    );
}
