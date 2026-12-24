//! Per-caller filter for structural anomaly detection, the one analytics route whose GPU answer
//! is still filtered on the way out rather than recomputed over the caller's view (ADR-060).
//!
//! LOF and Z-score score node *positions*, and the positions come from a layout every node,
//! hidden ones included, took part in; recomputing over the view would not remove that
//! influence, so the route only drops hidden members. Communities, PageRank, SSSP, components
//! and APSP are computed over the view instead (`visible_analytics`).

use std::sync::Arc;

use super::Anomaly;
use crate::handlers::graph_access::{node_gate_for_graph_with, VisibleIds};
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::utils::visibility_filter::filter_enabled;

/// What `pubkey` may see of `anomalies`, whose numbers are those of `graph`.
pub(crate) fn visible_anomalies(
    anomalies: Vec<Anomaly>,
    graph: &Arc<GraphData>,
    pubkey: &str,
) -> Vec<Anomaly> {
    match node_gate_for_graph_with(graph, Some(pubkey), filter_enabled()) {
        Some(gate) => gate_anomalies(anomalies, gate.ids()),
        None => anomalies,
    }
}

/// Structural anomalies restricted to visible nodes. `node_id` is a graph node id; one that is
/// not a number is dropped (fail closed).
fn gate_anomalies(anomalies: Vec<Anomaly>, visible: &VisibleIds) -> Vec<Anomaly> {
    anomalies
        .into_iter()
        .filter(|a| {
            a.node_id
                .parse::<u32>()
                .is_ok_and(|id| visible.contains(id))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::graph_access::gate_for_graph_with;
    use visionclaw_domain::models::node::Node;

    fn anomaly(node_id: &str) -> Anomaly {
        Anomaly {
            id: "a".into(),
            node_id: node_id.into(),
            r#type: "local_outlier".into(),
            severity: "high".into(),
            score: 2.0,
            description: String::new(),
            timestamp: 0,
            metadata: None,
        }
    }

    #[test]
    fn anomalies_on_hidden_or_unparsable_nodes_are_dropped() {
        // Ids that are not their positions: position 1 holds the hidden node 11.
        let nodes = [10, 11, 20, 21]
            .into_iter()
            .map(|id| {
                let mut n = Node::new_with_id(format!("n{id}"), None);
                n.id = id;
                if id != 11 {
                    n.metadata.insert("public".into(), "true".into());
                }
                n
            })
            .collect();
        let g = Arc::new(GraphData {
            nodes,
            ..GraphData::default()
        });
        let gate = gate_for_graph_with(&g, None, true).unwrap();
        let out = gate_anomalies(
            vec![
                anomaly("11"),
                anomaly("20"),
                anomaly("2"),
                anomaly("agent-x"),
            ],
            gate.ids(),
        );
        let ids: Vec<&str> = out.iter().map(|a| a.node_id.as_str()).collect();
        assert_eq!(ids, vec!["20"]);
    }
}
