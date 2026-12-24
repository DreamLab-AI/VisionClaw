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

use crate::services::node_analytics::Renumbering;
use visionclaw_domain::models::graph::GraphData;

/// The numbers of the graph that is loaded, by persistent id. Clones share them.
#[derive(Debug, Clone, Default)]
pub struct NodeNumbers(Arc<RwLock<Numbers>>);

#[derive(Debug, Default)]
struct Numbers {
    of: Arc<HashMap<u32, u32>>,
    /// `GraphData::numbering` of the loaded graph.
    numbering: u64,
}

impl NodeNumbers {
    /// The numbers of the loaded graph; empty before the first load.
    pub fn current(&self) -> Arc<HashMap<u32, u32>> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .of
            .clone()
    }

    /// Record the numbers of the graph that has just been loaded, given as its persistent ids in
    /// the order of their numbers. Returns its `GraphData::numbering`, and what changed if a
    /// number was taken from a page.
    pub fn record(&self, persistent_ids: &[u32]) -> (u64, Option<Renumbering>) {
        let of: HashMap<u32, u32> = persistent_ids
            .iter()
            .enumerate()
            .map(|(number, &id)| (id, number as u32))
            .collect();
        let mut numbers = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let before = std::mem::replace(&mut numbers.of, Arc::new(of));
        let moved: HashMap<u32, u32> = before
            .iter()
            .filter_map(|(id, &old)| Some((old, *numbers.of.get(id)?)))
            .collect();
        let all_stayed = moved.len() == before.len() && moved.iter().all(|(old, new)| old == new);
        if all_stayed {
            return (numbers.numbering, None);
        }
        numbers.numbering += 1;
        let numbering = numbers.numbering;
        (numbering, Some(Renumbering { numbering, moved }))
    }
}

/// Sort the nodes, whose ids are persistent, so that each one's index is its number: the one it
/// has in `before` where that is possible. Without numbers from before it is the order of the ids,
/// whatever order the store yielded them in.
/// No path produces two nodes with one identity: the sync derives the id from it. Given such a
/// pair, neither is lost, but they may swap numbers.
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
    fn only_a_number_that_changes_its_page_is_a_renumbering() {
        let numbers = NodeNumbers::default();
        assert_eq!(numbers.record(&[20, 30, 40]), (0, None), "the first graph");
        assert_eq!(numbers.record(&[20, 30, 40, 10]), (0, None), "a new page");
        // 30 is gone and 50 took its number.
        let (numbering, changed) = numbers.record(&[20, 50, 40, 10]);
        let moved = HashMap::from([(0, 0), (2, 2), (3, 3)]);
        assert_eq!((numbering, changed.unwrap().moved), (1, moved));
        assert_eq!(numbers.record(&[20, 50, 40, 10]), (1, None));
        // The last page is gone: its number is free for another one.
        assert_eq!(numbers.record(&[20, 50, 40]).0, 2);
        assert_eq!(numbers.record(&[20, 50, 40, 60]), (2, None));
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

    /// Thousands of graphs in a row against the rule written out plainly: a node stays where it was
    /// if that number still exists, every other one fills the free numbers in the order of the ids.
    /// Every node also carries its row, so a lost or doubled node shows.
    #[test]
    fn random_sequences_of_graphs_follow_the_rule() {
        use rand::{rngs::StdRng, seq::SliceRandom, Rng, SeedableRng};
        for seed in 0..300u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let numbers = NodeNumbers::default();
            let mut old: Vec<u32> = Vec::new();
            let mut live: Vec<u32> = Vec::new();
            for step in 0..40 {
                let keep = rng.gen_range(0.0..=1.0);
                live.retain(|_| rng.gen_bool(keep));
                for _ in 0..rng.gen_range(0..12) {
                    let id = rng.gen_range(1..60);
                    if !live.contains(&id) {
                        live.push(id);
                    }
                }
                live.shuffle(&mut rng);

                let n = live.len();
                let mut want = vec![None; n];
                let mut others = Vec::new();
                let mut sorted = live.clone();
                sorted.sort();
                for &id in &sorted {
                    match old.iter().position(|&o| o == id) {
                        Some(k) if k < n => want[k] = Some(id),
                        _ => others.push(id),
                    }
                }
                let mut others = others.into_iter();
                let want: Vec<u32> = want
                    .into_iter()
                    .map(|w| w.or_else(|| others.next()).unwrap())
                    .collect();

                let got = arranged(&live, &numbers);
                assert_eq!(
                    got, want,
                    "seed {seed} step {step} old {old:?} live {live:?}"
                );
                numbers.record(&got);
                live.reverse();
                assert_eq!(
                    arranged(&live, &numbers),
                    got,
                    "again: seed {seed} step {step}"
                );
                old = got;
            }
        }
    }
}
