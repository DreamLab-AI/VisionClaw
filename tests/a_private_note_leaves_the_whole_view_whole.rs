//! Somebody who sees every page of the graph sees the whole graph, also while there is an
//! unpublished note whose links are cut out of their text (ADR-060). Its own binary: the names of
//! unpublished pages are one record per process.

use std::sync::Arc;

use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::visible_subgraph;
use visionclaw_domain::utils::withheld_names::{set_withheld_names, WithheldNames, WithheldPage};
use visionclaw_server::handlers::graph_access::{
    gate_for_graph_with, hidden_classes, partial_size, view_size, visible_counts, VisibleCounts,
};

const OWNER: Option<&str> = Some("owner");

fn graph() -> Arc<GraphData> {
    let page = |id: u32, key: &str, value: &str| {
        let mut node = Node::new_with_id(format!("Page {id}"), None);
        node.id = id;
        node.owl_class_iri = Some(format!("urn:t:{id}"));
        node.metadata.insert(key.into(), value.into());
        let text = "See [[Page 0]] and [[Unpublished note]].".to_string();
        node.metadata.insert("definition".into(), text);
        node
    };
    let mut graph = GraphData::new();
    graph.nodes = vec![
        page(0, "public", "true"),
        page(1, "public", "true"),
        page(2, "owner_pubkey", "owner"),
    ];
    graph.edges = vec![Edge::new(0, 1, 1.0), Edge::new(1, 2, 1.0)];
    Arc::new(graph)
}

#[test]
fn who_sees_every_page_keeps_the_true_totals() {
    let names = Arc::new(WithheldNames::complete([&WithheldPage {
        path: "working/Unpublished note.md".into(),
        ..WithheldPage::default()
    }]));
    set_withheld_names(names.clone(), names);
    let graph = graph();

    let view = visible_subgraph(&graph, OWNER, true);
    assert!(!Arc::ptr_eq(&view, &graph), "the link to the note is cut");
    let text = &view.nodes[0].metadata["definition"];
    assert!(text.contains("Page 0") && !text.contains("[[Unpublished"));

    assert!(gate_for_graph_with(&graph, OWNER, true).is_none());
    assert!(partial_size(&graph, OWNER, true).is_none());
    let size = view_size(&graph, OWNER, true);
    assert_eq!((size.nodes, size.edges), (3, 2));
    assert!(hidden_classes(&graph, OWNER).is_empty());
    // Only the text is another one for them, and it is that of everybody.
    let said = hidden_classes(&graph, OWNER).text("See [[Unpublished note]].".into());
    assert!(!said.contains("[[Unpublished"), "{said}");

    let gate = gate_for_graph_with(&graph, None, true).expect("page 2 is hidden");
    assert_eq!(gate.view().nodes.len(), 2);
    assert!(!gate.view().nodes[0].metadata["definition"].contains("[[Unpublished"));
    let counts = visible_counts(&graph, None, true);
    let (nodes, edges, metadata) = (2, 1, 0);
    assert_eq!(
        counts,
        VisibleCounts {
            nodes,
            edges,
            metadata
        }
    );
    assert!(hidden_classes(&graph, None).contains("urn:t:2"));
}
