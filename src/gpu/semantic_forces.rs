//! Semantic Forces Engine
//!
//! Derives the metadata the GPU semantic-force kernels (`semantic_forces.cu`, launched from
//! `utils/unified_gpu_compute/semantic.rs`) read: node type, DAG hierarchy level, physicality,
//! role, maturity, cross-domain link counts and edge types. Force parameters are NOT here: they
//! are the central settings store's `physics.semantic` group. The former CPU twins of the
//! kernels (which mutated `GraphData` positions behind a `gpu_available()` check) are gone:
//! a force either runs on the GPU from the stored settings or does not run.

use crate::services::semantic_type_registry::SemanticTypeRegistry;
use log::{debug, info, warn};
use std::collections::{HashMap, HashSet};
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
        let public = graph.nodes.iter().map(|n| node_is_visible(n, None));
        let public: Vec<bool> = public.collect();
        let mut pairs = ForceComputeActor::hierarchy_pairs(&graph.edges, &index_of);
        pairs.retain(|&(parent, child)| parent != child && (public[parent] || !public[child]));
        Self::longest_ways_down(graph.nodes.len(), &pairs)
    }

    /// [`Self::levels`] from `(parent, child)` pairs. Each node waits for all its parents. Where
    /// only cycles are left, one member of a cycle stops waiting, and what is below gets a level.
    fn longest_ways_down(nodes: usize, pairs: &[(usize, usize)]) -> Vec<i32> {
        let mut levels = vec![-1; nodes];
        let mut waiting = vec![0usize; nodes];
        let mut children = vec![Vec::new(); nodes];
        let mut parents = vec![Vec::new(); nodes];
        for &(parent, child) in pairs {
            children[parent].push(child);
            parents[child].push(parent);
            waiting[child] += 1;
            levels[parent] = 0;
            levels[child] = 0;
        }
        let roots = (0..nodes).filter(|&i| levels[i] == 0 && waiting[i] == 0);
        let mut ready: Vec<usize> = roots.collect();
        let mut first_waiting = 0;
        loop {
            while let Some(parent) = ready.pop() {
                for &child in &children[parent] {
                    if waiting[child] > 0 {
                        levels[child] = levels[child].max(levels[parent] + 1);
                        waiting[child] -= 1;
                        if waiting[child] == 0 {
                            ready.push(child);
                        }
                    }
                }
            }
            while first_waiting < nodes && waiting[first_waiting] == 0 {
                first_waiting += 1;
            }
            if first_waiting == nodes {
                return levels;
            }
            // Up through parents that wait themselves, until one comes twice: it is on a cycle.
            let mut at = first_waiting;
            let mut seen = HashSet::new();
            while seen.insert(at) {
                let up = parents[at].iter().find(|&&p| waiting[p] > 0);
                at = *up.unwrap_or(&at);
            }
            waiting[at] = 0;
            ready.push(at);
        }
    }

    /// How far the outer planes of "DAG Layering" lie from the middle, if that is outside the
    /// world bounds. Nothing is squeezed: the settings act as they are stored.
    fn too_tall(&self, spacing: f32, bounds: f32) -> Option<f32> {
        let deepest = self.node_hierarchy_levels.iter().copied().max();
        let reach = deepest.unwrap_or(0).max(0) as f32 / 2.0 * spacing;
        (bounds > 0.0 && reach > bounds).then_some(reach)
    }

    /// Say in the log when the levels do not fit into the world.
    pub fn tell_if_too_tall(&self, params: &SimulationParams) {
        let dag = &params.semantic.dag;
        if !dag.enabled {
            return;
        }
        if let Some(reach) = self.too_tall(dag.vertical_spacing, params.viewport_bounds) {
            warn!(
                "DAG Layering does not fit: at a level spacing of {} its outer planes lie {reach} \
                 from the middle, and the world ends at {}. Lower the spacing or raise the bounds.",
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
        let ways = SemanticForcesEngine::longest_ways_down;
        // 3 is a child of the root 0 and also of 2, two steps down.
        assert_eq!(ways(5, &[(0, 1), (1, 2), (0, 3), (2, 3)]), [0, 1, 2, 3, -1]);
        // A cycle beside a root: it is opened, and 4 below it still lies below.
        let levels = ways(5, &[(0, 1), (2, 3), (3, 2), (3, 4)]);
        assert_eq!(&levels[..2], &[0, 1]);
        assert!(levels[2..].iter().all(|l| *l >= 0), "{levels:?}");
        assert!(levels[4] > levels[3], "{levels:?}");
    }

    #[test]
    fn a_public_class_does_not_count_a_hidden_parent() {
        use visionclaw_domain::models::edge::RDFS_SUBCLASS_OF_IRI;
        let link = |from, to| {
            Edge::new(from, to, 1.0)
                .with_edge_type("hierarchical".to_string())
                .with_owl_property_iri(RDFS_SUBCLASS_OF_IRI.to_string())
        };
        // 1 is hidden and on top; 2 and 3 are public; 4 is hidden and at the bottom.
        let mut graph = graph(&[""; 4], vec![link(2, 1), link(3, 2), link(4, 3)]);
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
        assert_eq!(engine.too_tall(100.0, 400.0), Some(900.0));
        assert_eq!(engine.too_tall(100.0, 1600.0), None);
        assert_eq!(engine.too_tall(35.0, 400.0), None);
        assert_eq!(engine.too_tall(100.0, 0.0), None, "a world without an end");
    }

    #[test]
    fn levels_of_a_large_graph_take_no_time_to_speak_of() {
        // 10,000 classes with three parents each, and a cycle through the first hundred.
        let mut pairs: Vec<_> = (1..10_000)
            .flat_map(|c| [c / 2, c / 3, c - 1].map(|p| (p, c)))
            .collect();
        pairs.push((99, 0));
        let started = std::time::Instant::now();
        let levels = SemanticForcesEngine::longest_ways_down(10_000, &pairs);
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
