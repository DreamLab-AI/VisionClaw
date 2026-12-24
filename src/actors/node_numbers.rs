//! The numbers `0..N-1` that clients, the engine and the analytics call the graph's nodes by.
//!
//! The store knows a node by a persistent id. Each load numbers the nodes, and a node keeps the
//! number it had: pins, held nodes, community labels and every browser that has not read the new
//! graph yet still mean the same node. New nodes take the numbers of removed ones, then the next
//! free ones. The numbers have no gaps, because the engine uses them as buffer indices. So when a
//! graph shrinks, nodes numbered past its new end move into the gaps; only those change.
//!
//! The graph actor and the mapper of the ontology constraints number the same graph separately,
//! the mapper first. Both get the same answer, because it follows from the graph and the numbers
//! given before.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};
use visionclaw_domain::models::graph::GraphData;

/// The numbers of the graph that is loaded, by persistent id. Clones share them.
#[derive(Debug, Clone, Default)]
pub struct NodeNumbers(Arc<RwLock<Arc<HashMap<u32, u32>>>>);

impl NodeNumbers {
    /// The numbers of the loaded graph; empty before the first load.
    pub fn current(&self) -> Arc<HashMap<u32, u32>> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Record the numbers of the graph that has just been loaded, given as its persistent ids in
    /// the order of their numbers.
    pub fn record(&self, persistent_ids: &[u32]) {
        let numbers = persistent_ids
            .iter()
            .enumerate()
            .map(|(number, &id)| (id, number as u32))
            .collect();
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(numbers);
    }
}

/// Sort the nodes, whose ids are persistent, so that each one's index is its number: the one it
/// has in `before` where that is possible. Without numbers from before it is the order of the ids,
/// whatever order the store yielded them in.
/// The store cannot hold two nodes with one id; given such a pair, neither is lost, but they may
/// swap numbers.
pub(super) fn arrange(graph: &mut GraphData, before: &HashMap<u32, u32>) {
    let mut nodes = std::mem::take(&mut graph.nodes);
    nodes.sort_by(|a, b| (a.id, &a.metadata_id).cmp(&(b.id, &b.metadata_id)));

    let mut places: Vec<Option<_>> = Vec::new();
    places.resize_with(nodes.len(), || None);
    let mut others = Vec::new();
    for node in nodes {
        let place = before
            .get(&node.id)
            .and_then(|&number| places.get_mut(number as usize));
        match place {
            Some(free @ None) => *free = Some(node),
            _ => others.push(node),
        }
    }
    let mut others = others.into_iter();
    graph.nodes = places
        .into_iter()
        .filter_map(|place| place.or_else(|| others.next()))
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    use visionclaw_domain::models::node::Node;

    fn arranged(ids: &[u32], numbers: &NodeNumbers) -> Vec<u32> {
        let mut graph = GraphData::default();
        graph.nodes = ids
            .iter()
            .map(|&id| {
                let mut node = Node::new_with_id(format!("n{id}"), None);
                node.id = id;
                node
            })
            .collect();
        arrange(&mut graph, &numbers.current());
        graph.nodes.iter().map(|n| n.id).collect()
    }

    fn after(ids: &[u32]) -> NodeNumbers {
        let numbers = NodeNumbers::default();
        numbers.record(ids);
        numbers
    }

    #[test]
    fn a_first_graph_is_numbered_in_the_order_of_its_ids() {
        let none = NodeNumbers::default();
        assert_eq!(arranged(&[40, 7, 1000, 3], &none), [3, 7, 40, 1000]);
    }

    #[test]
    fn a_new_node_changes_no_number() {
        let numbers = after(&[20, 30, 40]);
        assert_eq!(
            arranged(&[10, 20, 25, 30, 40], &numbers),
            [20, 30, 40, 10, 25]
        );
    }

    #[test]
    fn a_new_node_takes_the_number_of_a_removed_one() {
        let numbers = after(&[20, 30, 40]);
        assert_eq!(arranged(&[10, 20, 40, 50], &numbers), [20, 10, 40, 50]);
    }

    #[test]
    fn a_smaller_graph_moves_only_the_nodes_past_its_end() {
        let numbers = after(&[20, 30, 40, 50, 60]);
        assert_eq!(arranged(&[20, 40, 50, 60], &numbers), [20, 60, 40, 50]);
        assert_eq!(arranged(&[], &numbers), [0u32; 0]);
    }

    #[test]
    fn numbering_the_loaded_graph_again_changes_nothing() {
        let numbers = after(&[20, 60, 40, 50]);
        assert_eq!(arranged(&[60, 50, 40, 20], &numbers), [20, 60, 40, 50]);
    }

    #[test]
    fn two_nodes_with_one_id_both_get_a_number() {
        let numbers = after(&[20, 30]);
        assert_eq!(arranged(&[30, 20, 30], &numbers), [20, 30, 30]);
    }
}
