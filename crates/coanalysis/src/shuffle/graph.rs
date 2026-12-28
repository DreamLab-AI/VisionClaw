//! Simple graph whose edges carry records.

use serde::Serialize;

use super::Error;

/// Most pages a graph may have. Each running chain keeps one bit per ordered
/// pair of pages: 12 MB for 9,900 pages, 512 MB at this limit.
pub const MAX_PAGES: usize = 1 << 16;

/// One linked pair with its whole record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Edge {
    /// The two pages. Their order belongs to the record: a swap puts the new
    /// page in the place of the one it replaces, so direction is carried along.
    pub ends: [u32; 2],
    /// Number of the record (all relations and directions), never interpreted.
    pub record: u32,
}

/// A simple undirected graph (`Γ` or a shuffled `H`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Graph {
    pages: usize,
    edges: Vec<Edge>,
}

impl Graph {
    /// Check a graph of `pages` pages.
    ///
    /// # Errors
    /// If there are too many pages, no edges, an edge out of range or from a
    /// page to itself, or two edges between the same pages.
    pub fn try_new(pages: usize, edges: Vec<Edge>) -> Result<Self, Error> {
        if pages > MAX_PAGES {
            return Err(Error::TooManyPages(pages));
        }
        if edges.is_empty() {
            return Err(Error::NoEdges);
        }
        let mut seen = PairSet::new(pages);
        for edge in &edges {
            let [a, b] = edge.ends;
            if a == b || a as usize >= pages || b as usize >= pages {
                return Err(Error::InvalidEdge(edge.ends));
            }
            if seen.contains(a, b) {
                return Err(Error::DuplicateEdge(edge.ends));
            }
            seen.insert(a, b);
        }
        Ok(Self { pages, edges })
    }

    /// A graph already known to be valid.
    pub(super) fn from_checked(pages: usize, edges: Vec<Edge>) -> Self {
        Self { pages, edges }
    }

    /// Number of pages.
    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// The edges. A shuffle keeps their positions: edge `i` of a shuffled graph
    /// holds the record of edge `i` of the original.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// Number of neighbours of each page.
    #[must_use]
    pub fn degrees(&self) -> Vec<u32> {
        let mut degrees = vec![0; self.pages];
        for page in self.edges.iter().flat_map(|edge| edge.ends) {
            degrees[page as usize] += 1;
        }
        degrees
    }

    /// Neighbours of each page, in rising order.
    #[must_use]
    pub fn neighbours(&self) -> Vec<Vec<u32>> {
        let mut lists = vec![Vec::new(); self.pages];
        for &Edge { ends: [a, b], .. } in &self.edges {
            lists[a as usize].push(b);
            lists[b as usize].push(a);
        }
        for list in &mut lists {
            list.sort_unstable();
        }
        lists
    }
}

/// A set of unordered pairs of pages, one bit each.
#[derive(Debug, Clone)]
pub(super) struct PairSet {
    pages: usize,
    bits: Vec<u64>,
}

impl PairSet {
    pub(super) fn new(pages: usize) -> Self {
        Self {
            pages,
            bits: vec![0; (pages * pages).div_ceil(64)],
        }
    }

    pub(super) fn of(pages: usize, edges: &[Edge]) -> Self {
        let mut set = Self::new(pages);
        for &Edge { ends: [a, b], .. } in edges {
            set.insert(a, b);
        }
        set
    }

    fn place(&self, a: u32, b: u32) -> (usize, u64) {
        let bit = a.min(b) as usize * self.pages + a.max(b) as usize;
        (bit / 64, 1 << (bit % 64))
    }

    pub(super) fn contains(&self, a: u32, b: u32) -> bool {
        let (word, mask) = self.place(a, b);
        self.bits[word] & mask != 0
    }

    pub(super) fn insert(&mut self, a: u32, b: u32) {
        let (word, mask) = self.place(a, b);
        self.bits[word] |= mask;
    }

    pub(super) fn remove(&mut self, a: u32, b: u32) {
        let (word, mask) = self.place(a, b);
        self.bits[word] &= !mask;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(pages: usize, ends: &[[u32; 2]]) -> Result<Graph, Error> {
        let edges = ends.iter().map(|&ends| Edge { ends, record: 0 }).collect();
        Graph::try_new(pages, edges)
    }

    #[test]
    fn only_simple_graphs_are_accepted() {
        assert_eq!(graph(3, &[]), Err(Error::NoEdges));
        assert_eq!(graph(3, &[[1, 1]]), Err(Error::InvalidEdge([1, 1])));
        assert_eq!(graph(3, &[[1, 3]]), Err(Error::InvalidEdge([1, 3])));
        assert_eq!(
            graph(3, &[[0, 1], [1, 0]]),
            Err(Error::DuplicateEdge([1, 0]))
        );
        let edge = Edge {
            ends: [0, 1],
            record: 0,
        };
        assert_eq!(
            Graph::try_new(MAX_PAGES + 1, vec![edge]),
            Err(Error::TooManyPages(MAX_PAGES + 1))
        );
    }

    #[test]
    fn degrees_and_neighbours() {
        let g = graph(4, &[[2, 1], [0, 1]]).unwrap();
        assert_eq!(g.degrees(), [1, 2, 1, 0]);
        assert_eq!(g.neighbours(), [vec![1], vec![0, 2], vec![1], vec![]]);
    }
}
