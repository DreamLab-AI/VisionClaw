//! Louvain modularity communities (Blondel et al. 2008), deterministic for a
//! given graph and seed.
//!
//! Each level visits the nodes in an order shuffled by SplitMix64 from the
//! seed, moves a node only when that strictly raises modularity, breaks ties
//! towards the lowest community number, then merges each community into one
//! node. It stops when a level moves nothing.

use std::collections::BTreeMap;

/// A partition of the nodes.
#[derive(Debug, Clone, PartialEq)]
pub struct Partition {
    /// Community of each node, numbered in order of first appearance.
    pub membership: Vec<usize>,
    /// Newman modularity of the partition.
    pub modularity: f64,
}

fn split_mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// One level: `adj[i]` holds `(neighbour, weight)` without self-loops and
/// `loops[i]` the self-loop weight counted from both ends.
fn move_nodes(
    adj: &[Vec<(usize, f64)>],
    loops: &[f64],
    total: f64,
    state: &mut u64,
) -> (Vec<usize>, bool) {
    let n = adj.len();
    let degree: Vec<f64> = (0..n)
        .map(|i| loops[i] + adj[i].iter().map(|(_, w)| w).sum::<f64>())
        .collect();
    let mut community: Vec<usize> = (0..n).collect();
    let mut sum = degree.clone();
    let mut order: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        order.swap(i, (split_mix(state) % (i as u64 + 1)) as usize);
    }
    let mut moved_any = false;
    loop {
        let mut moved = false;
        for &i in &order {
            let own = community[i];
            let mut links: BTreeMap<usize, f64> = BTreeMap::new();
            for &(j, w) in &adj[i] {
                *links.entry(community[j]).or_insert(0.0) += w;
            }
            sum[own] -= degree[i];
            let gain = |c: usize, w: f64, sum: &[f64]| w - sum[c] * degree[i] / total;
            let mut best = own;
            let mut best_gain = gain(own, links.get(&own).copied().unwrap_or(0.0), &sum);
            for (&c, &w) in &links {
                let g = gain(c, w, &sum);
                if g > best_gain + 1e-9 {
                    best = c;
                    best_gain = g;
                }
            }
            sum[best] += degree[i];
            if best != own {
                community[i] = best;
                moved = true;
                moved_any = true;
            }
        }
        if !moved {
            break;
        }
    }
    (community, moved_any)
}

fn renumber(labels: &[usize]) -> Vec<usize> {
    let mut seen = BTreeMap::new();
    labels
        .iter()
        .map(|&l| {
            let next = seen.len();
            *seen.entry(l).or_insert(next)
        })
        .collect()
}

/// Partition an undirected, unweighted simple graph of `n` nodes.
///
/// `edges` must hold each unordered pair at most once and no self-pair.
#[must_use]
pub fn louvain(n: usize, edges: &[(usize, usize)], seed: u64) -> Partition {
    let total = 2.0 * edges.len() as f64;
    let mut membership: Vec<usize> = (0..n).collect();
    if edges.is_empty() {
        return Partition {
            membership,
            modularity: 0.0,
        };
    }
    let mut adj = vec![Vec::new(); n];
    for &(a, b) in edges {
        adj[a].push((b, 1.0));
        adj[b].push((a, 1.0));
    }
    let mut loops = vec![0.0; n];
    let mut state = seed;
    loop {
        let (community, moved) = move_nodes(&adj, &loops, total, &mut state);
        if !moved {
            break;
        }
        let community = renumber(&community);
        for m in &mut membership {
            *m = community[*m];
        }
        let size = community.iter().max().map_or(0, |m| m + 1);
        let mut merged: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); size];
        let mut new_loops = vec![0.0; size];
        for (i, neighbours) in adj.iter().enumerate() {
            let c = community[i];
            new_loops[c] += loops[i];
            for &(j, w) in neighbours {
                if community[j] == c {
                    new_loops[c] += w;
                } else {
                    *merged[c].entry(community[j]).or_insert(0.0) += w;
                }
            }
        }
        adj = merged
            .into_iter()
            .map(|m| m.into_iter().collect())
            .collect();
        loops = new_loops;
    }
    let membership = renumber(&membership);
    let size = membership.iter().max().map_or(0, |m| m + 1);
    let mut inside = vec![0.0; size];
    let mut degrees = vec![0.0; size];
    for &(a, b) in edges {
        degrees[membership[a]] += 1.0;
        degrees[membership[b]] += 1.0;
        if membership[a] == membership[b] {
            inside[membership[a]] += 2.0;
        }
    }
    let modularity = (0..size)
        .map(|c| inside[c] / total - (degrees[c] / total).powi(2))
        .sum();
    Partition {
        membership,
        modularity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_cliques_joined_by_one_edge() {
        let mut edges = vec![(0, 4)];
        for base in [0, 4] {
            for a in 0..4 {
                for b in a + 1..4 {
                    edges.push((base + a, base + b));
                }
            }
        }
        let p = louvain(9, &edges, 7);
        assert_eq!(p.membership, [0, 0, 0, 0, 1, 1, 1, 1, 2]);
        assert!(p.modularity > 0.4);
        assert_eq!(p, louvain(9, &edges, 7));
    }

    #[test]
    fn no_edges_leaves_every_node_alone() {
        assert_eq!(louvain(3, &[], 1).membership, [0, 1, 2]);
    }
}
