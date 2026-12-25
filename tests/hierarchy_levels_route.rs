//! `GET /semantic-forces/hierarchy-levels` tells a stranger the levels of what they see, no others.

use std::sync::Arc;

use actix_web::{test, web, App};
use serde_json::{json, Value};
use visionclaw_domain::models::edge::{Edge, RDFS_SUBCLASS_OF_IRI};
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_server::actors::messages::ReloadGraphFromDatabase;
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::semantic_forces;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};

/// Classes 1 to 4 in a chain, 4 at the top, and those of `hidden` not public.
fn chain(hidden: &[u32]) -> GraphData {
    let mut graph = GraphData::new();
    for id in 1..=4 {
        let mut node = Node::new_with_id(format!("n{id}"), Some(id));
        let public = !hidden.contains(&id);
        node.metadata.insert("public".into(), public.to_string());
        graph.nodes.push(node);
    }
    for id in 1..4 {
        let link = Edge::new(id, id + 1, 1.0).with_edge_type("hierarchical".to_string());
        let link = link.with_owl_property_iri(RDFS_SUBCLASS_OF_IRI.to_string());
        graph.edges.push(link);
    }
    graph
}

#[actix_web::test]
async fn a_stranger_gets_the_levels_of_what_they_see() {
    visionclaw_gpu::test_device::hide_unless_asked_for("hierarchy_levels_route");
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    std::env::remove_var("ORCHESTRATOR_WS_URL");
    std::env::remove_var("PUBKEY_VISIBILITY_FILTER");
    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared).await;
    let github = Arc::new(github.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let state = AppState::new(settings, github, content, None, None, None, "s".into());
    let state = web::Data::new(state.await.expect("application state"));
    let app = App::new()
        .app_data(state.clone())
        .configure(semantic_forces::config);
    let app = test::init_service(app).await;

    // The server numbers the nodes it loads from 0. Everything is public; then the class on top is withdrawn, then one in the middle.
    for (hidden, levels, counts) in [
        (
            vec![],
            json!({"0": 3, "1": 2, "2": 1, "3": 0}),
            json!([1, 1, 1, 1]),
        ),
        (vec![4], json!({"0": 2, "1": 1, "2": 0}), json!([1, 1, 1])),
        (vec![3], json!({"0": 1, "1": 0, "3": -1}), json!([1, 1])),
    ] {
        state
            .graph_adapter
            .save_graph(&chain(&hidden))
            .await
            .unwrap();
        let loaded = state.graph_service_addr.send(ReloadGraphFromDatabase);
        loaded.await.unwrap().unwrap();
        let ask = test::TestRequest::get().uri("/semantic-forces/hierarchy-levels");
        let reply: Value = test::call_and_read_body_json(&app, ask.to_request()).await;
        assert_eq!(
            reply["data"]["nodeLevels"], levels,
            "{hidden:?} hidden: {reply}"
        );
        assert_eq!(
            reply["data"]["levelCounts"], counts,
            "{hidden:?} hidden: {reply}"
        );
    }
}
