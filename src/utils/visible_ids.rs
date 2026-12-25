//! Which nodes one caller may see (ADR-060), by number.

use std::collections::HashSet;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::utils::visibility_filter::node_is_visible;

/// Node ids (`Node::id`) the caller may see. Results keyed by node id (DBSCAN clusters, the
/// `/api/graph` reads, every CPU-over-view answer) are filtered with this, and so is the position
/// stream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VisibleIds(HashSet<u32>);

impl VisibleIds {
    /// The ids of the nodes of `graph` that `pubkey` may see. It asks each node and touches no text,
    /// so it costs a fraction of the caller's view of the graph.
    pub fn of(graph: &GraphData, pubkey: Option<&str>, filter_on: bool) -> Self {
        let nodes = graph.nodes.iter();
        let seen = nodes.filter(|n| !filter_on || node_is_visible(n, pubkey));
        Self(seen.map(|n| n.id).collect())
    }

    /// Whether node `id` is visible.
    pub fn contains(&self, id: u32) -> bool {
        self.0.contains(&id)
    }
}
