//! ER-25: the schema, pathfinding, semantic and physics route groups used to
//! extract `Addr<GraphStateActor>` or `Arc<RwLock<GraphData>>`, neither of
//! which `main.rs` registers, so Actix rejected every request on them with
//! "Requested application data is not configured correctly" before the
//! handler ran. They now read the graph through the registered
//! `Addr<GraphServiceSupervisor>`. This test registers only what `main.rs`
//! registers for the pathfinding group and checks the handler is reached.

use actix::Actor;
use actix_web::{test, web, App};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::Arc;

use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_server::actors::graph_service_supervisor::GraphServiceSupervisor;
use visionclaw_server::actors::messages::ReloadGraphFromDatabase;
use visionclaw_server::actors::ClientCoordinatorActor;
use visionclaw_server::handlers::graph_access::current_graph;
use visionclaw_server::handlers::{configure_pathfinding_routes, configure_semantic_routes};
use visionclaw_server::ports::knowledge_graph_repository::{
    GraphStatistics, KnowledgeGraphRepository, Result as KgResult,
};
use visionclaw_server::services::semantic_pathfinding_service::SemanticPathfindingService;

/// A repository holding one fixed graph and ignoring writes.
#[derive(Default)]
struct FixedRepo(GraphData);

#[async_trait]
impl KnowledgeGraphRepository for FixedRepo {
    async fn load_graph(&self) -> KgResult<Arc<GraphData>> {
        Ok(Arc::new(self.0.clone()))
    }
    async fn is_empty(&self) -> KgResult<bool> {
        Ok(self.0.nodes.is_empty())
    }
    async fn save_graph(&self, _: &GraphData) -> KgResult<()> {
        Ok(())
    }
    async fn add_node(&self, _: &Node) -> KgResult<u32> {
        Ok(0)
    }
    async fn batch_add_nodes(&self, _: Vec<Node>) -> KgResult<Vec<u32>> {
        Ok(vec![])
    }
    async fn batch_add_nodes_if_absent(&self, _: Vec<Node>) -> KgResult<Vec<u32>> {
        Ok(vec![])
    }
    async fn update_node(&self, _: &Node) -> KgResult<()> {
        Ok(())
    }
    async fn batch_update_nodes(&self, _: Vec<Node>) -> KgResult<()> {
        Ok(())
    }
    async fn remove_node(&self, _: u32) -> KgResult<()> {
        Ok(())
    }
    async fn batch_remove_nodes(&self, _: Vec<u32>) -> KgResult<()> {
        Ok(())
    }
    async fn get_node(&self, _: u32) -> KgResult<Option<Node>> {
        Ok(None)
    }
    async fn get_nodes(&self, _: Vec<u32>) -> KgResult<Vec<Node>> {
        Ok(vec![])
    }
    async fn get_nodes_by_metadata_id(&self, _: &str) -> KgResult<Vec<Node>> {
        Ok(vec![])
    }
    async fn get_nodes_by_owl_class_iri(&self, _: &str) -> KgResult<Vec<Node>> {
        Ok(vec![])
    }
    async fn search_nodes_by_label(&self, _: &str) -> KgResult<Vec<Node>> {
        Ok(vec![])
    }
    async fn add_edge(&self, _: &Edge) -> KgResult<String> {
        Ok(String::new())
    }
    async fn batch_add_edges(&self, _: Vec<Edge>) -> KgResult<Vec<String>> {
        Ok(vec![])
    }
    async fn update_edge(&self, _: &Edge) -> KgResult<()> {
        Ok(())
    }
    async fn remove_edge(&self, _: &str) -> KgResult<()> {
        Ok(())
    }
    async fn batch_remove_edges(&self, _: Vec<String>) -> KgResult<()> {
        Ok(())
    }
    async fn get_node_edges(&self, _: u32) -> KgResult<Vec<Edge>> {
        Ok(vec![])
    }
    async fn get_edges_between(&self, _: u32, _: u32) -> KgResult<Vec<Edge>> {
        Ok(vec![])
    }
    async fn batch_update_positions(&self, _: Vec<(u32, f32, f32, f32)>) -> KgResult<()> {
        Ok(())
    }
    async fn get_all_positions(&self) -> KgResult<HashMap<u32, (f32, f32, f32)>> {
        Ok(HashMap::new())
    }
    async fn query_nodes(&self, _: &str) -> KgResult<Vec<Node>> {
        Ok(vec![])
    }
    async fn get_neighbors(&self, _: u32) -> KgResult<Vec<Node>> {
        Ok(vec![])
    }
    async fn get_statistics(&self) -> KgResult<GraphStatistics> {
        Ok(GraphStatistics {
            node_count: 0,
            edge_count: 0,
            average_degree: 0.0,
            connected_components: 0,
            last_updated: chrono::Utc::now(),
        })
    }
    async fn clear_graph(&self) -> KgResult<()> {
        Ok(())
    }
    async fn health_check(&self) -> KgResult<bool> {
        Ok(true)
    }
}

const MISSING_APP_DATA: &str = "Requested application data is not configured correctly";

fn supervisor() -> actix::Addr<GraphServiceSupervisor> {
    GraphServiceSupervisor::new(
        Arc::new(FixedRepo::default()),
        ClientCoordinatorActor::new().start(),
    )
    .start()
}

/// Two triangles, {0,1,2} and {3,4,5}, joined by the edge 2-3; every edge weighs 1. With
/// `hidden`, a private node 6 also joins 0 and 5, a two-hop shortcut between the triangles
/// that an anonymous caller must neither see nor be able to infer.
fn two_cliques(hidden: bool) -> GraphData {
    let nodes = (0..if hidden { 7 } else { 6 })
        .map(|id| {
            let mut n = Node::new_with_id(format!("n{id}"), None);
            n.id = id;
            if id != 6 {
                n.metadata.insert("public".into(), "true".into());
            }
            n
        })
        .collect();
    let mut pairs = vec![(0, 1), (1, 2), (0, 2), (3, 4), (4, 5), (3, 5), (2, 3)];
    if hidden {
        pairs.extend([(0, 6), (6, 5)]);
    }
    GraphData {
        nodes,
        edges: pairs
            .into_iter()
            .map(|(a, b)| Edge::new(a, b, 1.0))
            .collect(),
        ..GraphData::default()
    }
}

/// POST `body` to a `/semantic` route as an anonymous caller over `graph`.
async fn post_semantic(
    graph: GraphData,
    path: &str,
    body: serde_json::Value,
) -> (u16, serde_json::Value) {
    let addr = GraphServiceSupervisor::new(
        Arc::new(FixedRepo(graph)),
        ClientCoordinatorActor::new().start(),
    )
    .start();
    addr.send(ReloadGraphFromDatabase)
        .await
        .expect("supervisor is running")
        .expect("the fixed graph loads");
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(addr))
            .configure(configure_semantic_routes),
    )
    .await;
    // The limiter is process-wide and keyed on the address, so each request gets its own.
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(1);
    let host = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let req = test::TestRequest::post()
        .uri(&format!("/semantic/{path}"))
        .peer_addr(format!("192.0.2.{host}:1").parse().unwrap())
        .set_json(body)
        .to_request();
    let resp = test::call_service(&app, req).await;
    let status = resp.status().as_u16();
    let bytes = test::read_body(resp).await;
    let json = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&bytes)));
    (status, json)
}

/// A response object sits under `data` or at the top level, depending on the macro used.
fn payload(v: &serde_json::Value) -> &serde_json::Value {
    v.get("data").unwrap_or(v)
}

#[actix_rt::test]
async fn current_graph_answers_through_the_supervisor() {
    let addr = supervisor();
    let graph = current_graph(&addr)
        .await
        .expect("supervisor answers GetGraphData");
    assert!(
        graph.nodes.is_empty(),
        "no graph state actor yet, so an empty graph"
    );
}

#[actix_rt::test]
async fn pathfinding_routes_reach_the_handler_with_mains_app_data() {
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(supervisor()))
            .app_data(web::Data::new(Arc::new(
                SemanticPathfindingService::default(),
            )))
            .configure(configure_pathfinding_routes),
    )
    .await;
    let req = test::TestRequest::post()
        .uri("/pathfinding/semantic-path")
        .set_json(serde_json::json!({ "start_id": 1, "end_id": 2 }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    let body = test::read_body(resp).await;
    let text = String::from_utf8_lossy(&body);
    assert!(
        !text.contains(MISSING_APP_DATA),
        "extractor still names unregistered app data: {text}"
    );
}

#[actix_rt::test]
async fn semantic_routes_reach_the_handler_with_mains_app_data() {
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(supervisor()))
            .configure(configure_semantic_routes),
    )
    .await;
    for req in [
        test::TestRequest::get()
            .uri("/semantic/statistics")
            .to_request(),
        test::TestRequest::post()
            .uri("/semantic/communities")
            .set_json(serde_json::json!({ "algorithm": "louvain" }))
            .to_request(),
    ] {
        let resp = test::call_service(&app, req).await;
        let text = String::from_utf8_lossy(&test::read_body(resp).await).into_owned();
        assert!(
            !text.contains(MISSING_APP_DATA),
            "extractor still names unregistered app data: {text}"
        );
    }
}

#[actix_rt::test]
async fn pathfinding_routes_are_rate_limited() {
    use visionclaw_server::handlers::semantic_pathfinding_handler::PATHFINDING_REQUESTS_PER_MINUTE;
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(supervisor()))
            .app_data(web::Data::new(Arc::new(
                SemanticPathfindingService::default(),
            )))
            .configure(configure_pathfinding_routes),
    )
    .await;
    let mut limited = false;
    for _ in 0..=PATHFINDING_REQUESTS_PER_MINUTE {
        let req = test::TestRequest::post()
            .uri("/pathfinding/chunk-traversal")
            .peer_addr("203.0.113.7:1".parse().unwrap())
            .set_json(serde_json::json!({ "start_id": 1, "max_nodes": 1_000_000 }))
            .to_request();
        let status = match test::try_call_service(&app, req).await {
            Ok(resp) => resp.status(),
            Err(e) => e.as_response_error().status_code(),
        };
        if status == actix_web::http::StatusCode::TOO_MANY_REQUESTS {
            limited = true;
        }
    }
    assert!(limited, "one client got more than the per-minute budget");

    use actix_web::HttpMessage;
    // Keyed on the verified pubkey: a different user keeps their own budget,
    // and changing the forwarding headers does not reset one.
    let req = test::TestRequest::post()
        .uri("/pathfinding/chunk-traversal")
        .peer_addr("203.0.113.7:1".parse().unwrap())
        .insert_header(("X-Forwarded-For", "198.51.100.9"))
        .set_json(serde_json::json!({ "start_id": 1 }))
        .to_request();
    req.extensions_mut()
        .insert(visionclaw_server::middleware::AuthenticatedUser {
            pubkey: "ab".repeat(32),
        });
    let status = match test::try_call_service(&app, req).await {
        Ok(resp) => resp.status(),
        Err(e) => e.as_response_error().status_code(),
    };
    assert_ne!(
        status,
        actix_web::http::StatusCode::TOO_MANY_REQUESTS,
        "a signed-in user shares an anonymous budget"
    );
}

#[actix_rt::test]
async fn communities_are_the_two_cliques_for_a_full_view_and_a_gated_caller() {
    for hidden in [false, true] {
        let (status, body) = post_semantic(
            two_cliques(hidden),
            "communities",
            serde_json::json!({ "algorithm": "louvain" }),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let out = payload(&body);
        let clusters = out["clusters"].as_object().unwrap();
        assert_eq!(clusters.len(), 6, "hidden={hidden}: {body}");
        assert_eq!(out["cluster_sizes"].as_object().unwrap().len(), 2, "{body}");
        for (a, b) in [("0", "1"), ("1", "2"), ("3", "4"), ("4", "5")] {
            assert_eq!(clusters[a], clusters[b], "{a} and {b} share a clique");
        }
        assert_ne!(clusters["0"], clusters["3"]);
        assert!(out["modularity"].as_f64().unwrap() > 0.3, "{body}");
    }
}

#[actix_rt::test]
async fn centrality_scores_every_visible_node_and_no_hidden_one() {
    for hidden in [false, true] {
        let (status, body) = post_semantic(
            two_cliques(hidden),
            "centrality",
            serde_json::json!({ "algorithm": "pagerank" }),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let out = payload(&body);
        let scores = out["scores"].as_object().unwrap();
        let mut ids: Vec<_> = scores.keys().map(String::as_str).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["0", "1", "2", "3", "4", "5"], "hidden={hidden}");
        let total: f64 = scores.values().map(|s| s.as_f64().unwrap()).sum();
        assert!(
            (total - 1.0).abs() < 1e-3,
            "PageRank sums to 1, got {total}"
        );
        // The two bridge ends carry most weight, and the ranking is stable on the tie.
        let top = out["top_nodes"].as_array().unwrap();
        assert_eq!((&top[0][0], &top[1][0]), (&2.into(), &3.into()), "{body}");
    }
}

#[actix_rt::test]
async fn shortest_paths_are_true_over_the_callers_view() {
    for hidden in [false, true] {
        let (status, body) = post_semantic(
            two_cliques(hidden),
            "shortest-path",
            serde_json::json!({ "source_node_id": 0 }),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let out = payload(&body);
        // 0-2-3-5: the shortcut through hidden 6 must not shorten it to 2.
        let expected =
            serde_json::json!({ "0": 0.0, "1": 1.0, "2": 1.0, "3": 2.0, "4": 3.0, "5": 3.0 });
        assert_eq!(out["distances"], expected, "hidden={hidden}");
        assert_eq!(out["paths"]["5"], serde_json::json!([0, 2, 3, 5]));
    }
}

#[actix_rt::test]
async fn what_has_no_implementation_answers_501_and_names_it() {
    for (path, body, named) in [
        (
            "communities",
            serde_json::json!({ "algorithm": "label_propagation" }),
            "label_propagation",
        ),
        (
            "communities",
            serde_json::json!({ "algorithm": "hierarchical" }),
            "hierarchical",
        ),
        (
            "centrality",
            serde_json::json!({ "algorithm": "betweenness" }),
            "betweenness",
        ),
        (
            "centrality",
            serde_json::json!({ "algorithm": "eigenvector" }),
            "eigenvector",
        ),
        (
            "constraints/generate",
            serde_json::json!({}),
            "constraint generation",
        ),
    ] {
        let (status, reply) = post_semantic(two_cliques(false), path, body).await;
        assert_eq!(status, 501, "{path}: {reply}");
        assert!(reply.to_string().contains(named), "{path}: {reply}");
    }
}
