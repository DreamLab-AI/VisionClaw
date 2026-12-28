//! Semantic Forces Engine
//!
//! Derives the metadata the GPU semantic-force kernels (`semantic_forces.cu`, launched from
//! `utils/unified_gpu_compute/semantic.rs`) read: node type, DAG hierarchy level, physicality,
//! role, maturity, cross-domain link counts and edge types. Force parameters are NOT here: they
//! are the central settings store's `physics.semantic` group. The former CPU twins of the
//! kernels (which mutated `GraphData` positions behind a `gpu_available()` check) are gone:
//! a force either runs on the GPU from the stored settings or does not run.

use crate::services::semantic_type_registry::SemanticTypeRegistry;
use log::{info, warn};
use std::collections::HashMap;
use std::sync::Arc;

use crate::actors::gpu::force_compute_actor::ForceComputeActor;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::simulation_params::SimulationParams;
use visionclaw_domain::utils::visibility_filter::node_is_visible;

// The force configuration is the central settings store's `physics.semantic` group; see
// `visionclaw_domain::types::semantic_config`. This module only DERIVES the per-node and
// per-edge metadata the GPU kernels read (types, hierarchy levels, physicality, role, maturity,
// cross-domain links, edge types); it holds no force parameters.

// =============================================================================
// Semantic Forces Engine
// =============================================================================

/// Metadata deriver for the GPU semantic forces.
pub struct SemanticForcesEngine {
    node_hierarchy_levels: Vec<i32>,
    middle_level: f32,
    node_types: Vec<i32>,
    edge_types: Vec<i32>,
    node_physicality: Vec<i32>, // 0=None, 1=VirtualEntity, 2=PhysicalEntity, 3=ConceptualEntity
    node_role: Vec<i32>,        // 0=None, 1=Process, 2=Agent, 3=Resource, 4=Concept
    node_maturity: Vec<i32>,    // 0=None, 1=emerging, 2=mature, 3=declining
    node_cross_domain_count: Vec<i32>, // Count of cross-domain links per node
    initialized: bool,
    /// Dynamic semantic type registry for ontology-code decoupling
    registry: Arc<SemanticTypeRegistry>,
}

impl SemanticForcesEngine {
    /// Create an engine over the global default registry.
    pub fn new() -> Self {
        Self::with_registry(Arc::new(SemanticTypeRegistry::new()))
    }

    /// Create an engine with a custom registry
    pub fn with_registry(registry: Arc<SemanticTypeRegistry>) -> Self {
        Self {
            node_hierarchy_levels: Vec::new(),
            middle_level: 0.0,
            node_types: Vec::new(),
            edge_types: Vec::new(),
            node_physicality: Vec::new(),
            node_role: Vec::new(),
            node_maturity: Vec::new(),
            node_cross_domain_count: Vec::new(),
            initialized: false,
            registry,
        }
    }

    /// Get a reference to the semantic type registry
    pub fn registry(&self) -> &SemanticTypeRegistry {
        &self.registry
    }

    /// Derive every metadata array from `graph`. Everything is derived regardless of which
    /// forces are enabled: toggling a force in the settings store must not require re-deriving.
    pub fn initialize(&mut self, graph: &GraphData) -> Result<(), String> {
        info!(
            "Deriving semantic metadata for {} nodes, {} edges",
            graph.nodes.len(),
            graph.edges.len()
        );

        self.node_types = graph
            .nodes
            .iter()
            .map(|node| self.node_type_to_int(&node.node_type))
            .collect();
        self.node_physicality = graph
            .nodes
            .iter()
            .map(|node| self.extract_physicality(node))
            .collect();
        self.node_role = graph
            .nodes
            .iter()
            .map(|node| self.extract_role(node))
            .collect();
        self.node_maturity = graph
            .nodes
            .iter()
            .map(|node| self.extract_maturity(node))
            .collect();
        self.edge_types = graph
            .edges
            .iter()
            .map(|edge| self.edge_type_to_int(&edge.edge_type))
            .collect();
        self.node_cross_domain_count = self.calculate_cross_domain_counts(graph);
        self.node_hierarchy_levels = Self::levels(graph);
        self.middle_level = Self::middle_level(graph, &self.node_hierarchy_levels);

        self.initialized = true;
        info!("Semantic metadata derived");
        Ok(())
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Get node hierarchy levels
    pub fn hierarchy_levels(&self) -> &[i32] {
        &self.node_hierarchy_levels
    }

    /// The level that lies at height 0.
    pub fn middle(&self) -> f32 {
        self.middle_level
    }

    /// Get node types
    pub fn node_types(&self) -> &[i32] {
        &self.node_types
    }

    /// Per-node ontology physicality (0=None, 1=Virtual, 2=Physical, 3=Conceptual).
    pub fn node_physicality(&self) -> &[i32] {
        &self.node_physicality
    }

    /// Per-node ontology role (0=None, 1=Process, 2=Agent, 3=Resource, 4=Concept).
    pub fn node_role(&self) -> &[i32] {
        &self.node_role
    }

    /// Per-node maturity stage (0=None, 1=emerging, 2=mature, 3=declining).
    pub fn node_maturity(&self) -> &[i32] {
        &self.node_maturity
    }

    /// Per-node count of cross-domain links.
    pub fn node_cross_domain_count(&self) -> &[i32] {
        &self.node_cross_domain_count
    }

    /// Per-edge type id from the semantic type registry, aligned with `graph.edges`.
    pub fn edge_types(&self) -> &[i32] {
        &self.edge_types
    }

    // Private helper methods

    fn node_type_to_int(&self, node_type: &Option<String>) -> i32 {
        match node_type.as_deref() {
            None | Some("generic") => 0,
            Some("person") => 1,
            Some("organization") => 2,
            Some("project") => 3,
            Some("task") => 4,
            Some("concept") => 5,
            Some("class") => 6,
            Some("individual") => 7,
            Some(_) => 8, // Custom types
        }
    }

    /// Convert edge type to integer using dynamic registry lookup
    /// Decouples ontology from CUDA compilation - new types are registered at runtime
    fn edge_type_to_int(&self, edge_type: &Option<String>) -> i32 {
        self.registry.edge_type_to_int(edge_type)
    }

    /// Extract physicality classification from node metadata
    fn extract_physicality(&self, node: &visionclaw_domain::models::node::Node) -> i32 {
        // Check owl:physicality metadata
        if let Some(physicality) = node
            .metadata
            .get("owl:physicality")
            .or_else(|| node.metadata.get("physicality"))
        {
            return match physicality.as_str() {
                "VirtualEntity" => 1,
                "PhysicalEntity" => 2,
                "ConceptualEntity" => 3,
                _ => 0,
            };
        }
        0 // None
    }

    /// Extract role classification from node metadata
    fn extract_role(&self, node: &visionclaw_domain::models::node::Node) -> i32 {
        // Check owl:role metadata
        if let Some(role) = node
            .metadata
            .get("owl:role")
            .or_else(|| node.metadata.get("role"))
        {
            return match role.as_str() {
                "Process" => 1,
                "Agent" => 2,
                "Resource" => 3,
                "Concept" => 4,
                _ => 0,
            };
        }
        0 // None
    }

    /// Extract maturity stage from node metadata
    fn extract_maturity(&self, node: &visionclaw_domain::models::node::Node) -> i32 {
        // The levels of the vocabulary, on the three stages the kernel has
        if let Some(maturity) = node.metadata.get("maturity") {
            return match maturity.as_str() {
                "stub" | "draft" | "emerging" => 1,
                "established" | "mature" => 2,
                "deprecated" | "declining" => 3,
                _ => 0,
            };
        }
        0 // None
    }

    /// Calculate cross-domain link counts for each node
    fn calculate_cross_domain_counts(&self, graph: &GraphData) -> Vec<i32> {
        let mut counts = vec![0; graph.nodes.len()];

        // Build node ID to index map
        let node_id_to_idx: HashMap<u32, usize> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(idx, node)| (node.id, idx))
            .collect();

        // Count cross-domain links in metadata
        for (idx, node) in graph.nodes.iter().enumerate() {
            if let Some(links) = node.metadata.get("cross-domain-links") {
                // Count comma-separated links
                counts[idx] = links.split(',').filter(|s| !s.trim().is_empty()).count() as i32;
            }
        }

        // Also count edges with type "bridges-to"
        for edge in &graph.edges {
            if edge.edge_type.as_deref() == Some("bridges-to") {
                if let Some(&src_idx) = node_id_to_idx.get(&edge.source) {
                    counts[src_idx] += 1;
                }
                if let Some(&tgt_idx) = node_id_to_idx.get(&edge.target) {
                    counts[tgt_idx] += 1;
                }
            }
        }

        counts
    }

    /// The level of each node in the class hierarchy, 0 at the top and -1 outside it: the longest
    /// way down through the subclass links, so a class lies below all its parents. The radial
    /// layout has ranks of its own, by the shortest way.
    ///
    /// A public node counts only public parents. Its level, and so its height, then says nothing
    /// about pages that are hidden from most readers (ADR-060).
    pub(crate) fn levels(graph: &GraphData) -> Vec<i32> {
        let index_of = graph.nodes.iter().enumerate();
        let index_of = index_of.map(|(i, n)| (n.id, i)).collect();
        let (pairs, linked) = Self::hierarchy(graph, &index_of, graph.nodes.len());
        let names: Vec<_> = graph.nodes.iter().map(Self::entry_order).collect();
        let mut levels = Self::longest_ways_down(&names, &pairs);
        for (level, _) in levels.iter_mut().zip(linked).filter(|(_, linked)| !linked) {
            *level = -1;
        }
        levels
    }

    /// What decides where a cycle is entered: the name of the page. Its number will not do, since
    /// numbers are handed out over all pages, and one that comes or goes can shift the others.
    pub(crate) fn entry_order(node: &visionclaw_domain::models::node::Node) -> (&str, u32) {
        (&node.metadata_id, node.id)
    }

    /// The links both layouts of the hierarchy go by, the heights and the radial shells: the
    /// `(parent, child)` pairs by `index_of`, and for each of the `count` places whether its node
    /// may have a level at all.
    ///
    /// A public class whose only subclasses are hidden has none, for the owner too: 0 where a
    /// stranger's graph gives -1 would say that they are there.
    pub(crate) fn hierarchy(
        graph: &GraphData,
        index_of: &HashMap<u32, usize>,
        count: usize,
    ) -> (Vec<(usize, usize)>, Vec<bool>) {
        let mut public = vec![false; count];
        for node in &graph.nodes {
            if let Some(&i) = index_of.get(&node.id) {
                public[i] = node_is_visible(node, None);
            }
        }
        let mut pairs = ForceComputeActor::hierarchy_pairs(&graph.edges, index_of);
        pairs.retain(|&(parent, child)| parent != child && (public[parent] || !public[child]));
        let mut linked: Vec<bool> = public.iter().map(|public| !public).collect();
        for &(parent, child) in pairs.iter().filter(|(_, child)| public[*child]) {
            linked[parent] = true;
            linked[child] = true;
        }
        (pairs, linked)
    }

    /// Where a walk down the `(parent, child)` pairs has to begin to come to every node of them,
    /// in the order of `names`: at each root, and in each cycle that nothing outside it leads to
    /// at its first node by name. What only hangs below a cycle is no top.
    pub(crate) fn tops<T: Ord>(names: &[T], pairs: &[(usize, usize)]) -> Vec<usize> {
        let mut children = vec![Vec::new(); names.len()];
        let mut parents = children.clone();
        for &(parent, child) in pairs {
            children[parent].push(child);
            parents[child].push(parent);
        }
        let mut reached = vec![false; names.len()];
        let ends = pairs.iter().flat_map(|&(parent, child)| [parent, child]);
        let left: Vec<usize> = ends
            .flat_map(|node| Self::walk(node, &children, &mut reached))
            .collect();

        // Of two nodes of which only one leads to the other, that one's cycle is left last. So,
        // from the last one back, a node nothing has come to yet lies in a cycle at the top, or is
        // a root. All that leads to it is in the same cycle.
        reached.fill(false);
        let mut in_cycle = vec![false; names.len()];
        let mut tops = Vec::new();
        for &node in left.iter().rev() {
            if !Self::walk(node, &children, &mut reached).is_empty() {
                let cycle = Self::walk(node, &parents, &mut in_cycle).into_iter();
                tops.extend(cycle.min_by_key(|&node| &names[node]));
            }
        }
        tops.sort_by_key(|&node| &names[node]);
        tops
    }

    /// Go from `start` along `next` to every node not `reached` before, depth first. Returns them
    /// in the order they are left: a node after all that was first reached from it.
    fn walk(start: usize, next: &[Vec<usize>], reached: &mut [bool]) -> Vec<usize> {
        let mut left = Vec::new();
        if std::mem::replace(&mut reached[start], true) {
            return left;
        }
        let mut way = vec![(start, 0)];
        while let Some((at, tried)) = way.last_mut() {
            if let Some(&node) = next[*at].get(*tried) {
                *tried += 1;
                if !std::mem::replace(&mut reached[node], true) {
                    way.push((node, 0));
                }
            } else {
                left.push(*at);
                way.pop();
            }
        }
        left
    }

    /// [`Self::levels`] from `(parent, child)` pairs of node indices. A walk down from the
    /// [`Self::tops`] opens each cycle at the link that closes it. Its order
    /// is that of `names`, not of the nodes in the graph, and no hidden node leads to a public one:
    /// so the public levels are the same whatever is hidden.
    fn longest_ways_down<T: Ord>(names: &[T], pairs: &[(usize, usize)]) -> Vec<i32> {
        let nodes = names.len();
        let mut levels = vec![-1; nodes];
        let mut has_parent = vec![false; nodes];
        let mut children = vec![Vec::new(); nodes];
        for &(parent, child) in pairs {
            children[parent].push(child);
            has_parent[child] = true;
            levels[parent] = 0;
            levels[child] = 0;
        }
        for below in &mut children {
            below.sort_by(|&a, &b| names[a].cmp(&names[b]));
        }
        let mut starts = Self::tops(names, pairs);
        starts.sort_by_key(|&top| has_parent[top]);

        let mut reached = vec![false; nodes];
        let left: Vec<usize> = starts
            .into_iter()
            .flat_map(|top| Self::walk(top, &children, &mut reached))
            .collect();
        // A child is left before its parent, except where the link closes a cycle.
        let mut turn = vec![0; nodes];
        for (i, &node) in left.iter().enumerate() {
            turn[node] = i;
        }
        for &parent in left.iter().rev() {
            for &child in &children[parent] {
                if turn[child] < turn[parent] {
                    levels[child] = levels[child].max(levels[parent] + 1);
                }
            }
        }
        levels
    }

    /// The level at height 0: half the deepest one of a public node, so that no height tells of a
    /// hidden page. Where no public node has a level, half the deepest one there is.
    fn middle_level(graph: &GraphData, levels: &[i32]) -> f32 {
        let all = graph.nodes.iter().zip(levels);
        let public = all.filter(|(node, _)| node_is_visible(node, None));
        let deepest = public.map(|(_, &level)| level).max();
        let deepest = deepest.filter(|level| *level >= 0);
        let deepest = deepest.or(levels.iter().copied().max()).unwrap_or(0);
        deepest.max(0) as f32 / 2.0
    }

    /// How far the outer planes of "Levels" lie from the middle, if that is outside the
    /// world bounds. Nothing is squeezed: the settings act as they are stored.
    fn too_tall(&self, spacing: f32, bounds: f32) -> Option<f32> {
        let deepest = self.node_hierarchy_levels.iter().copied().max();
        let below = deepest.unwrap_or(0) as f32 - self.middle_level;
        let reach = self.middle_level.max(below) * spacing;
        (bounds > 0.0 && reach > bounds).then_some(reach)
    }

    /// Say in the log when the levels do not fit into the world.
    pub fn tell_if_too_tall(&self, params: &SimulationParams) {
        let dag = &params.semantic.dag;
        if !dag.enabled || !params.enable_bounds {
            return;
        }
        if let Some(reach) = self.too_tall(dag.vertical_spacing, params.viewport_bounds) {
            warn!(
                "Levels does not fit: at a height of {} between levels its outer planes lie {reach} \
                 from the middle, and the world ends at {}. Lower the height or raise the bounds.",
                dag.vertical_spacing, params.viewport_bounds
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::node::Node;

    #[test]
    fn test_engine_creation() {
        assert!(!SemanticForcesEngine::new().is_initialized());
    }

    #[test]
    fn test_engine_initialization_derives_every_array_per_node() {
        let mut engine = SemanticForcesEngine::new();
        let mut graph = GraphData::new();
        let mut node1 = Node::new("node1".to_string());
        node1.node_type = Some("person".to_string());
        graph.nodes.push(node1);
        graph.nodes.push(Node::new("node2".to_string()));

        engine.initialize(&graph).unwrap();
        assert!(engine.is_initialized());
        for (name, len) in [
            ("types", engine.node_types().len()),
            ("levels", engine.hierarchy_levels().len()),
            ("physicality", engine.node_physicality().len()),
            ("role", engine.node_role().len()),
            ("maturity", engine.node_maturity().len()),
            ("cross-domain", engine.node_cross_domain_count().len()),
        ] {
            assert_eq!(
                len, 2,
                "{name}: one entry per node, whichever forces are enabled"
            );
        }
        assert_eq!(engine.node_types()[0], 1, "person -> 1");
    }

    fn graph(maturity: &[&str], edges: Vec<Edge>) -> GraphData {
        let mut graph = GraphData::new();
        for (id, level) in (1..).zip(maturity) {
            let mut node = Node::new_with_id(format!("n{id}"), Some(id));
            node.metadata.insert("maturity".into(), level.to_string());
            graph.nodes.push(node);
        }
        graph.edges = edges;
        graph
    }

    fn derived(graph: &GraphData) -> SemanticForcesEngine {
        let mut engine = SemanticForcesEngine::new();
        engine.initialize(graph).unwrap();
        engine
    }

    /// The links a sync writes for `is-a` carry the force category and the relation they came from.
    #[test]
    fn levels_come_from_the_subclass_links_a_sync_writes() {
        use visionclaw_domain::models::edge::RDFS_SUBCLASS_OF_IRI;
        let link = |from, to, iri: &str| {
            Edge::new(from, to, 1.0)
                .with_edge_type("hierarchical".to_string())
                .with_owl_property_iri(iri.to_string())
        };
        let graph = graph(
            &[""; 5],
            vec![
                link(2, 1, RDFS_SUBCLASS_OF_IRI),
                link(3, 2, RDFS_SUBCLASS_OF_IRI),
                link(4, 1, "http://www.w3.org/2002/07/owl#equivalentClass"),
            ],
        );
        assert_eq!(derived(&graph).hierarchy_levels(), &[0, 1, 2, -1, -1]);
    }

    #[test]
    fn a_class_lies_below_all_its_parents() {
        let ways = |n: u32, pairs: &[_]| {
            SemanticForcesEngine::longest_ways_down(&(0..n).collect::<Vec<_>>(), pairs)
        };
        // 3 is a child of the root 0 and also of 2, two steps down.
        assert_eq!(ways(5, &[(0, 1), (1, 2), (0, 3), (2, 3)]), [0, 1, 2, 3, -1]);
        // A cycle beside a root: it is opened, and 4 below it still lies below.
        let levels = ways(5, &[(0, 1), (2, 3), (3, 2), (3, 4)]);
        assert_eq!(&levels[..2], &[0, 1]);
        assert!(levels[2..].iter().all(|l| *l >= 0), "{levels:?}");
        assert!(levels[4] > levels[3], "{levels:?}");
    }

    /// Neither what hangs below a cycle nor a cycle below another is a top, whatever its name.
    #[test]
    fn only_a_cycle_that_nothing_leads_to_has_a_top() {
        let tops = |names: &[&str], pairs: &[_]| SemanticForcesEngine::tops(names, pairs);
        let below = [(1, 2), (2, 1), (1, 0)];
        assert_eq!(tops(&["a", "b", "c"], &below), [1]);
        assert_eq!(tops(&["z", "c", "b"], &below), [2]);
        // The cycle of 0 and 1 hangs below that of 2 and 3; 4 is a root, and 5 has no link.
        let two = [(0, 1), (1, 0), (2, 3), (3, 2), (3, 0), (4, 1)];
        assert_eq!(tops(&["a", "b", "c", "d", "e", "f"], &two), [2, 4]);
        assert_eq!(tops(&["f", "e", "d", "c", "b", "a"], &two), [4, 3]);
        assert_eq!(tops(&["a"], &[]), [0; 0]);

        // Every walk from the tops comes to everything, and no top is below another.
        let mut seed = 7u32;
        let mut under = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) % n) as usize
        };
        for _ in 0..5_000 {
            let nodes = 2 + under(7) as u32;
            let links = 1 + under(2 * nodes);
            let pairs: Vec<_> = (0..links).map(|_| (under(nodes), under(nodes))).collect();
            let names: Vec<usize> = (0..nodes as usize).collect();
            let mut leads = vec![vec![false; names.len()]; names.len()];
            pairs.iter().for_each(|&(p, c)| leads[p][c] = true);
            for via in 0..names.len() {
                for from in 0..names.len() {
                    for to in 0..names.len() {
                        leads[from][to] |= leads[from][via] && leads[via][to];
                    }
                }
            }
            let linked = |n: usize| pairs.iter().any(|&(p, c)| p == n || c == n);
            let want: Vec<usize> = (0..names.len())
                .filter(|&n| linked(n))
                .filter(|&n| (0..names.len()).all(|m| !leads[m][n] || (leads[n][m] && n <= m)))
                .collect();
            assert_eq!(
                SemanticForcesEngine::tops(&names, &pairs),
                want,
                "{pairs:?}"
            );
        }
    }

    fn subclass(from: u32, to: u32) -> Edge {
        Edge::new(from, to, 1.0)
            .with_edge_type("hierarchical".to_string())
            .with_owl_property_iri(
                visionclaw_domain::models::edge::RDFS_SUBCLASS_OF_IRI.to_string(),
            )
    }

    /// Neither the order of the pages nor that of the links decides where a cycle is opened.
    #[test]
    fn the_levels_do_not_depend_on_the_order_of_the_graph() {
        let links = [
            (1, 2),
            (2, 1),
            (3, 1),
            (4, 3),
            (5, 4),
            (3, 5),
            (6, 7),
            (7, 6),
        ];
        let of = |order: &[u32], links: &[(u32, u32)]| {
            let mut graph = graph(&[""; 7], vec![]);
            graph.nodes = order
                .iter()
                .map(|&id| graph.nodes[id as usize - 1].clone())
                .collect();
            graph.edges = links.iter().map(|&(c, p)| subclass(c, p)).collect();
            let levels = SemanticForcesEngine::levels(&graph);
            order
                .iter()
                .copied()
                .zip(levels)
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let mut order = [1, 2, 3, 4, 5, 6, 7];
        let mut turned = links;
        let want = of(&order, &links);
        assert_eq!((want[&1], want[&2], want[&3]), (0, 1, 1));
        for turn in 0..7 {
            order.rotate_left(1);
            turned.rotate_left(3);
            assert_eq!(of(&order, &turned), want, "{order:?}");
            order.swap(turn, (turn * 3 + 2) % 7);
            turned.reverse();
            assert_eq!(of(&order, &turned), want, "{order:?}");
        }
    }

    /// Levels and heights of the public classes are the same with and without the hidden ones.
    #[test]
    fn no_height_tells_of_a_hidden_page() {
        // Public: 5 and 6 are parents of each other, 7 below. Hidden: a chain below 7, a parent
        // of 5, and a cycle with lower numbers of which one is a child of 6.
        let mut whole = graph(
            &[""; 12],
            vec![subclass(5, 6), subclass(6, 5), subclass(7, 5)],
        );
        for id in 5..=7 {
            let node = &mut whole.nodes[id - 1];
            node.metadata.insert("public".into(), "true".into());
        }
        let mut public = whole.clone();
        public.nodes.retain(|n| (5..=7).contains(&n.id));
        let hidden = [
            (8, 7),
            (9, 8),
            (10, 9),
            (11, 10),
            (12, 11),
            (5, 1),
            (1, 2),
            (2, 1),
            (2, 6),
        ];
        whole.edges.extend(hidden.map(|(c, p)| subclass(c, p)));

        let (with, without) = (derived(&whole), derived(&public));
        assert_eq!(without.hierarchy_levels(), &[0, 1, 1]);
        assert_eq!(with.hierarchy_levels()[4..7], *without.hierarchy_levels());
        assert_eq!((with.middle(), without.middle()), (0.5, 0.5));
        assert!(with.hierarchy_levels()[11] > 5, "the chain is there");

        // Without a public class there is nobody to tell.
        let private = graph(&[""; 3], vec![subclass(2, 1), subclass(3, 2)]);
        assert_eq!(derived(&private).middle(), 1.0);
    }

    #[test]
    fn a_hidden_subclass_gives_its_public_parent_no_level() {
        let mut graph = graph(&[""; 2], vec![subclass(2, 1)]);
        let node = &mut graph.nodes[0];
        node.metadata.insert("public".into(), "true".into());
        assert_eq!(SemanticForcesEngine::levels(&graph), [-1, 1]);
    }

    /// The radial shell of each node in `seen`.
    fn shells(graph: &GraphData, seen: &[u32]) -> Vec<f32> {
        let places = graph.nodes.iter().enumerate();
        let places = places.map(|(i, n)| (n.id, i)).collect();
        let (_, ranks) = ForceComputeActor::radial_ranks(graph, &places, graph.nodes.len());
        seen.iter().map(|id| ranks[places[id]]).collect()
    }

    /// The rule itself, for heights and shells, on small graphs of every kind: loops, cycles, double links, hidden classes
    /// above, below and between.
    #[test]
    fn hidden_classes_change_nothing_in_any_small_graph() {
        let mut seed = 1u32;
        let mut below = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % n
        };
        let mut told = 0;
        for round in 0..5_000 {
            let nodes = 2 + below(6);
            let links =
                (0..below(2 * nodes + 1)).map(|_| subclass(1 + below(nodes), 1 + below(nodes)));
            let links = links.collect();
            let mut whole = graph(&vec![""; nodes as usize], links);
            for node in &mut whole.nodes {
                if below(2) == 0 {
                    node.metadata.insert("public".into(), "true".into());
                }
            }
            let mut public = whole.clone();
            public.nodes.retain(|n| n.metadata.contains_key("public"));
            let seen: Vec<u32> = public.nodes.iter().map(|n| n.id).collect();
            public
                .edges
                .retain(|e| seen.contains(&e.source) && seen.contains(&e.target));
            // Without the hidden pages the others can have other numbers, in another order.
            let other = |id: u32| 100 - id;
            public.nodes.iter_mut().for_each(|n| n.id = other(n.id));
            for link in &mut public.edges {
                (link.source, link.target) = (other(link.source), other(link.target));
            }
            let renumbered: Vec<u32> = public.nodes.iter().map(|n| n.id).collect();

            let (with, without) = (derived(&whole), derived(&public));
            let with_hidden = whole.nodes.iter().zip(with.hierarchy_levels());
            let with_hidden = with_hidden.filter(|(n, _)| seen.contains(&n.id));
            let with_hidden: Vec<i32> = with_hidden.map(|(_, level)| *level).collect();
            assert_eq!(
                with_hidden,
                without.hierarchy_levels(),
                "{round}: {whole:?}"
            );
            assert_eq!(
                shells(&whole, &seen),
                shells(&public, &renumbered),
                "{round}: {whole:?}"
            );
            if with_hidden.iter().any(|level| *level >= 0) {
                assert_eq!(with.middle(), without.middle(), "{round}: {whole:?}");
                told += 1;
            }
        }
        assert!(told > 500, "graphs with public levels: {told}");
    }

    #[test]
    fn a_public_class_does_not_count_a_hidden_parent() {
        // 1 is hidden and on top; 2 and 3 are public; 4 is hidden and at the bottom.
        let mut graph = graph(
            &[""; 4],
            vec![subclass(2, 1), subclass(3, 2), subclass(4, 3)],
        );
        for i in [1, 2] {
            let node = &mut graph.nodes[i];
            node.metadata.insert("public".into(), "true".into());
        }
        assert_eq!(SemanticForcesEngine::levels(&graph), [-1, 0, 1, 2]);
    }

    #[test]
    fn levels_that_do_not_fit_the_world_are_told() {
        let mut engine = SemanticForcesEngine::new();
        engine.node_hierarchy_levels = vec![0, 18, -1];
        engine.middle_level = 9.0;
        assert_eq!(engine.too_tall(100.0, 400.0), Some(900.0));
        assert_eq!(engine.too_tall(100.0, 1600.0), None);
        assert_eq!(engine.too_tall(35.0, 400.0), None);
        assert_eq!(engine.too_tall(100.0, 0.0), None, "a world without an end");
        engine.middle_level = 2.0; // hidden pages reach further down than the public ones
        assert_eq!(engine.too_tall(100.0, 1500.0), Some(1600.0));
    }

    #[test]
    fn levels_of_a_large_graph_take_no_time_to_speak_of() {
        // 10,000 classes with three parents each, and a cycle through the first hundred.
        let mut pairs: Vec<_> = (1..10_000)
            .flat_map(|c| [c / 2, c / 3, c - 1].map(|p| (p, c)))
            .collect();
        pairs.push((99, 0));
        let started = std::time::Instant::now();
        let ids: Vec<u32> = (0..10_000).collect();
        let levels = SemanticForcesEngine::longest_ways_down(&ids, &pairs);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert!(levels.iter().all(|l| *l >= 0));
    }

    #[test]
    fn every_maturity_of_the_vocabulary_has_a_stage() {
        let levels = [
            "stub",
            "draft",
            "emerging",
            "established",
            "mature",
            "deprecated",
            "other",
        ];
        let stages = [1, 1, 1, 2, 2, 3, 0];
        assert_eq!(derived(&graph(&levels, vec![])).node_maturity(), &stages);
    }
}
