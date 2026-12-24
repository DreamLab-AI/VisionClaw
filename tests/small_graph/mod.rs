//! A graph for a server under test. The graph socket acts only on pages that are there.

use visionclaw_server::actors::messages::{GetGraphData, ReloadGraphFromDatabase};
use visionclaw_server::adapters::OxigraphGraphRepository;
use visionclaw_server::app_state::AppState;
use visionclaw_server::models::graph::GraphData;
use visionclaw_server::models::node::Node;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;

/// Give the server public pages with the numbers 0 to 10. They are in its store, so a reload in
/// the background finds them again.
pub async fn load(state: &AppState) {
    // The store's ids. A graph numbers its nodes from 0 in their order.
    let nodes = (1..=11).map(|id| {
        let mut node = Node::new_with_id(format!("page-{id}"), Some(id));
        node.metadata.insert("public".into(), "true".into());
        node
    });
    let pages = GraphData {
        nodes: nodes.collect(),
        ..Default::default()
    };
    let store = OxigraphGraphRepository::from_store(state.ontology_repository.store().clone());
    store.save_graph(&pages).await.expect("the pages are saved");

    let graph = &state.graph_service_addr;
    let reloaded = graph.send(ReloadGraphFromDatabase).await.unwrap();
    reloaded.expect("the graph is loaded");
    let there = graph.send(GetGraphData).await.unwrap().unwrap();
    let numbers: Vec<u32> = there.nodes.iter().map(|node| node.id).collect();
    assert_eq!(numbers, Vec::from_iter(0..=10));
}
