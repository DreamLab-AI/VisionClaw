//! A graph for a server under test. The graph socket acts only on pages that are there.
#![allow(dead_code)] // Not every test changes the graph.

use visionclaw_server::actors::messages::{GetGraphData, ReloadGraphFromDatabase};
use visionclaw_server::adapters::OxigraphGraphRepository;
use visionclaw_server::app_state::AppState;
use visionclaw_server::models::graph::GraphData;
use visionclaw_server::models::node::Node;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;

/// The number of the page that nobody but its owner sees, and its name.
pub const HIDDEN: u32 = 11;
pub const HIDDEN_PAGE: &str = "page-12";

/// Give the server public pages with the numbers 0 to 10 and the hidden one after them. They are
/// in its store, so a reload in the background finds them again.
pub async fn load(state: &AppState) {
    let numbers = replace(state, &[], &[HIDDEN + 1]).await;
    assert_eq!(numbers, Vec::from_iter(0..=HIDDEN));
}

/// Load the graph again: `page-1` to `page-12` without those `gone`, and with these `hidden`.
/// Returns the numbers of the pages in the order of the graph.
pub async fn replace(state: &AppState, gone: &[u32], hidden: &[u32]) -> Vec<u32> {
    // The store's ids. A graph numbers its nodes from 0 in their order.
    let ids = (1..=HIDDEN + 1).filter(|id| !gone.contains(id));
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
    store.save_graph(&pages).await.expect("the pages are saved");

    let graph = &state.graph_service_addr;
    let reloaded = graph.send(ReloadGraphFromDatabase).await.unwrap();
    reloaded.expect("the graph is loaded");
    let there = graph.send(GetGraphData).await.unwrap().unwrap();
    there.nodes.iter().map(|node| node.id).collect()
}
