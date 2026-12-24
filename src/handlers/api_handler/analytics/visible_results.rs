//! Per-caller filter for structural anomaly detection, the one analytics route whose GPU answer
//! is still filtered on the way out rather than recomputed over the caller's view (ADR-060).
//!
//! LOF and Z-score score node *positions*, and the positions come from a layout every node,
//! hidden ones included, took part in; recomputing over the view would not remove that
//! influence, so the route only drops hidden members. Communities, PageRank, SSSP, components
//! and APSP are computed over the view instead (`visible_analytics`).

use std::future::Future;
use std::sync::Arc;

use super::Anomaly;
use crate::handlers::graph_access::{after_run, node_gate_for_graph, VisibleIds};
use visionclaw_domain::models::graph::GraphData;

/// What `pubkey` may see of the anomalies that `run` finds, by the graph as it is after the run.
/// `numbering` is `GraphData::numbering` from before it.
pub(crate) async fn visible_anomalies<G>(
    numbering: u64,
    graph: impl Fn() -> G,
    pubkey: &str,
    run: impl Future<Output = Result<Vec<Anomaly>, String>>,
) -> Result<Vec<Anomaly>, String>
where
    G: Future<Output = Result<Arc<GraphData>, String>>,
{
    let gate = |graph: &Arc<GraphData>| node_gate_for_graph(graph, Some(pubkey));
    let (found, gate) = after_run(numbering, graph, gate, run).await?;
    Ok(match gate {
        Some(gate) => gate_anomalies(found?, gate.ids()),
        None => found?,
    })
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

    /// A page is hidden while the run goes on, or gives its number to another page.
    #[actix_rt::test]
    async fn anomalies_are_judged_by_the_graph_after_the_run() {
        let graph = |numbering: u64, hidden: Option<u32>| {
            let nodes = (0..3).map(|id| {
                let mut n = Node::new_with_id(format!("n{id}"), None);
                n.id = id;
                let public = Some(id) != hidden;
                n.metadata.insert("public".into(), public.to_string());
                n
            });
            Arc::new(GraphData {
                nodes: nodes.collect(),
                numbering,
                ..GraphData::default()
            })
        };
        let found_with = async |after: Arc<GraphData>| {
            let now = std::cell::RefCell::new(graph(1, Some(0)));
            let run = async {
                now.replace(after);
                Ok(vec![anomaly("0"), anomaly("1")])
            };
            let read = || std::future::ready(Ok(now.borrow().clone()));
            let found = visible_anomalies(1, read, "nobody", run).await?;
            Ok::<_, String>(found.into_iter().map(|a| a.node_id).collect::<Vec<_>>())
        };
        assert_eq!(found_with(graph(1, None)).await.unwrap(), ["0", "1"]);
        assert_eq!(found_with(graph(1, Some(1))).await.unwrap(), ["0"]);
        let refused = found_with(graph(2, None)).await.unwrap_err();
        assert!(refused.contains("changed during the run"), "{refused}");
    }
}
