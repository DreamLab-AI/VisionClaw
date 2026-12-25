//! Semantic Forces Engine
//!
//! Derives the metadata the GPU semantic-force kernels (`semantic_forces.cu`, launched from
//! `utils/unified_gpu_compute/semantic.rs`) read: node type, DAG hierarchy level, physicality,
//! role, maturity, cross-domain link counts and edge types. Force parameters are NOT here: they
//! are the central settings store's `physics.semantic` group. The former CPU twins of the
//! kernels (which mutated `GraphData` positions behind a `gpu_available()` check) are gone:
//! a force either runs on the GPU from the stored settings or does not run.

use crate::services::semantic_type_registry::SemanticTypeRegistry;
use log::{debug, info};
use std::collections::HashMap;
use std::sync::Arc;

use crate::actors::gpu::force_compute_actor::ForceComputeActor;
use visionclaw_domain::models::graph::GraphData;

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
        let index_of = graph.nodes.iter().enumerate();
        let index_of = index_of.map(|(i, n)| (n.id, i)).collect();
        self.node_cross_domain_count = self.calculate_cross_domain_counts(graph);
        self.node_hierarchy_levels = Self::levels(graph, &index_of);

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

    /// The level of each node in the class hierarchy, 0 at the top and -1 outside it: the ranks the
    /// radial layout uses, read from the subclass links.
    fn levels(graph: &GraphData, index_of: &HashMap<u32, usize>) -> Vec<i32> {
        let pairs = ForceComputeActor::hierarchy_pairs(&graph.edges, index_of);
        let ranks = ForceComputeActor::compute_dag_ranks(graph.nodes.len(), &pairs);
        ranks.into_iter().map(|rank| rank as i32).collect()
    }
}

impl Default for SemanticForcesEngine {
    fn default() -> Self {
        Self::new()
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
