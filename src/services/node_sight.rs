//! Which people may be told about which nodes: what a presence room asks before it passes on
//! that somebody has a node in hand or selected (ADR-2260).
//!
//! The rule is the graph's own (ADR-060): a node reaches a caller if it is public or theirs. A
//! room only ever learns the answer for the nodes its members name, and a node it was told
//! nothing about is hidden from everybody.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;

use actix::Addr;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::utils::visibility_filter::{filter_enabled, NodeVisibility};

use crate::actors::graph_service_supervisor::GraphServiceSupervisor;
use crate::actors::messages::GetGraphData;

/// What is known of each node asked about, by id. One that is missing must be hidden.
pub type Sight = HashMap<u32, NodeVisibility>;

pub trait NodeSight: Send + Sync {
    /// Look the nodes up now. A source that cannot answer returns nothing.
    fn look(&self, nodes: HashSet<u32>) -> Pin<Box<dyn Future<Output = Sight> + Send + '_>>;
}

/// Knows of no node, so everything is hidden.
pub struct NoSight;

impl NodeSight for NoSight {
    fn look(&self, _: HashSet<u32>) -> Pin<Box<dyn Future<Output = Sight> + Send + '_>> {
        Box::pin(std::future::ready(Sight::new()))
    }
}

/// Reads the live graph, under the same `PUBKEY_VISIBILITY_FILTER` flag as every other path that
/// names nodes to a caller.
pub struct GraphNodeSight(pub Addr<GraphServiceSupervisor>);

impl NodeSight for GraphNodeSight {
    fn look(&self, nodes: HashSet<u32>) -> Pin<Box<dyn Future<Output = Sight> + Send + '_>> {
        Box::pin(async move {
            match self.0.send(GetGraphData).await {
                Ok(Ok(graph)) => sight_in(&graph, &nodes, filter_enabled()),
                _ => Sight::new(),
            }
        })
    }
}

fn sight_in(graph: &GraphData, nodes: &HashSet<u32>, filter_on: bool) -> Sight {
    graph
        .nodes
        .iter()
        .filter(|node| nodes.contains(&node.id))
        .map(|node| {
            let seen = if filter_on {
                NodeVisibility::of_node(node)
            } else {
                NodeVisibility::public(node.id)
            };
            (node.id, seen)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use visionclaw_domain::models::node::Node;

    fn node(id: u32, metadata: &[(&str, &str)]) -> Node {
        let mut node = Node::new_with_id(format!("page-{id}"), Some(id));
        node.metadata = metadata
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        node
    }

    #[test]
    fn a_node_is_seen_by_the_graphs_own_rule_and_an_unknown_one_not_at_all() {
        let graph = GraphData {
            nodes: vec![
                node(1, &[("public", "true")]),
                node(2, &[("owner_pubkey", "ada")]),
                node(3, &[]),
            ],
            ..Default::default()
        };
        let asked = HashSet::from([1, 2, 3, 4]);
        let sight = sight_in(&graph, &asked, true);
        assert!(sight[&1].is_visible_to(Some("bob")));
        assert!(sight[&2].is_visible_to(Some("ada")));
        assert!(!sight[&2].is_visible_to(Some("bob")));
        assert!(!sight[&3].is_visible_to(Some("ada")));
        assert!(!sight.contains_key(&4));

        // The operator's opt-out shows everybody what the graph holds, and still nothing else.
        let open = sight_in(&graph, &asked, false);
        assert!(open[&2].is_visible_to(Some("bob")));
        assert!(!open.contains_key(&4));
    }
}
