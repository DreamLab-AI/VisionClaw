//! Graph State Actor - Refactored with Hexagonal Architecture
//!
//! This module implements a specialized actor focused exclusively on graph state management.
//! Now uses KnowledgeGraphRepository port for persistence operations.
//!
//! ## Hexagonal Architecture
//!
//! - **Port**: KnowledgeGraphRepository (in-memory interface)
//! - **Adapter**: UnifiedGraphRepository (unified database implementation)
//! - **Actor**: Maintains in-memory state and coordinates operations
//!
//! ## Core Responsibilities
//!
//! ### 1. Graph Data Management
//! - **Primary Graph**: Maintains the main graph data structure with nodes and edges
//! - **Node Map**: Provides efficient O(1) node lookup by ID
//! - **Bots Graph**: Manages separate graph data for agent visualization
//! - **Persistence**: Uses repository port for database operations
//!
//! ### 2. Node Operations (via Repository)
//! - **AddNode**: Add new nodes to the graph with proper ID management
//! - **RemoveNode**: Remove nodes and clean up associated edges
//! - **UpdateNodeFromMetadata**: Update existing nodes based on metadata changes
//!
//! ### 3. Edge Operations (via Repository)
//! - **AddEdge**: Create connections between nodes
//! - **RemoveEdge**: Remove specific edges by ID
//! - **Edge consistency**: Maintain edge integrity during node operations
//!
//! ### 4. Metadata Integration
//! - **BuildGraphFromMetadata**: Rebuild entire graph from metadata store
//! - **AddNodesFromMetadata**: Add multiple nodes from metadata
//! - **RemoveNodeByMetadata**: Remove nodes by metadata ID
//!
//! ### 5. Path Computation
//! - **ComputeShortestPaths**: Calculate shortest paths from source nodes
//! - **Graph traversal**: Provide efficient path finding algorithms
//!
//! ## Usage Pattern
//!
//! ```rust,ignore
//!
//! let graph_data = graph_state_actor.send(GetGraphData).await?;
//!
//!
//! graph_state_actor.send(AddNode { node }).await?;
//!
//!
//! graph_state_actor.send(BuildGraphFromMetadata { metadata }).await?;
//! ```

use crate::actors::graph_readiness::GraphLoad;
use crate::actors::node_numbers::{self, NodeNumbers};
use crate::services::node_analytics::{self, SharedNodeAnalytics};
use actix::prelude::*;
use log::{debug, error, info, warn};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use visionclaw_domain::utils::visibility_filter::NodeVisibility;

use crate::actors::messages::*;
use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::metadata::{FileMetadata, MetadataStore};
use visionclaw_domain::models::node::Node;

// Ports (hexagonal architecture)
use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;

pub struct GraphStateActor {
    repository: Arc<dyn KnowledgeGraphRepository>,

    graph_data: Arc<GraphData>,

    node_map: Arc<HashMap<u32, Node>>,

    next_node_id: std::sync::atomic::AtomicU32,

    // Full metadata store — kept in sync so edge generation always has complete context
    metadata_store: MetadataStore,

    // Node type classification sets for binary protocol flags
    knowledge_node_ids: HashSet<u32>,
    ontology_class_ids: HashSet<u32>,
    ontology_individual_ids: HashSet<u32>,
    ontology_property_ids: HashSet<u32>,
    agent_node_ids: HashSet<u32>,

    /// Maps compact ID (index) → original persistent node ID for write-back operations.
    /// After remapping, graph_data.nodes[i].id == i, so compact_to_original[i] gives
    /// the original node ID needed when persisting changes back to the Oxigraph store.
    compact_to_persistent: Vec<u32>,
    /// The nodes' numbers, shared with whoever has to number the same graph.
    numbers: NodeNumbers,
    /// The nodes' analytics, which follow them when they get other numbers.
    analytics: SharedNodeAnalytics,

    /// Boot gate released when the first loaded graph has the engine's positions, or none came.
    readiness: Arc<crate::actors::graph_readiness::GraphReadiness>,
    /// The first graph is loaded, but its positions are still the store's.
    awaits_first_frame: bool,
}

/// How long the first graph is held back for the engine to put it where it was. The store has the
/// positions of the last import, so a page opened earlier would see every node jump. Shorter than
/// `REST_GRAPH_WAIT`, so without a GPU the first request is still answered.
const FIRST_FRAME_WAIT: std::time::Duration = std::time::Duration::from_secs(6);

impl GraphStateActor {
    /// Share the boot gate owned by `AppState` instead of the actor's private one.
    pub fn with_readiness(
        mut self,
        readiness: Arc<crate::actors::graph_readiness::GraphReadiness>,
    ) -> Self {
        self.readiness = readiness;
        self
    }

    /// Share the analytics owned by `AppState`, so that they follow the nodes.
    pub fn with_analytics(mut self, analytics: SharedNodeAnalytics) -> Self {
        self.analytics = analytics;
        self
    }

    /// Share the node numbers owned by `AppState` instead of the actor's private ones.
    pub fn with_numbers(mut self, numbers: NodeNumbers) -> Self {
        self.numbers = numbers;
        self
    }

    pub fn new(repository: Arc<dyn KnowledgeGraphRepository>) -> Self {
        info!("Initializing GraphStateActor with repository injection");
        Self {
            repository,
            graph_data: Arc::new(GraphData::new()),
            node_map: Arc::new(HashMap::new()),
            next_node_id: std::sync::atomic::AtomicU32::new(1),
            metadata_store: HashMap::new(),
            knowledge_node_ids: HashSet::new(),
            ontology_class_ids: HashSet::new(),
            ontology_individual_ids: HashSet::new(),
            ontology_property_ids: HashSet::new(),
            agent_node_ids: HashSet::new(),
            compact_to_persistent: Vec::new(),
            numbers: NodeNumbers::default(),
            analytics: Default::default(),
            readiness: Arc::new(crate::actors::graph_readiness::GraphReadiness::new()),
            awaits_first_frame: false,
        }
    }

    pub fn get_graph_data(&self) -> &GraphData {
        &self.graph_data
    }

    pub fn get_node_map(&self) -> &HashMap<u32, Node> {
        &self.node_map
    }

    /// Returns node type arrays for binary protocol encoding.
    /// Node IDs are already compact (0..N-1) after source remapping,
    /// so no additional translation is needed.
    pub fn get_node_type_arrays(&self) -> NodeTypeArrays {
        NodeTypeArrays {
            knowledge_ids: self.knowledge_node_ids.iter().copied().collect(),
            agent_ids: self.agent_node_ids.iter().copied().collect(),
            ontology_class_ids: self.ontology_class_ids.iter().copied().collect(),
            ontology_individual_ids: self.ontology_individual_ids.iter().copied().collect(),
            ontology_property_ids: self.ontology_property_ids.iter().copied().collect(),
            loaded: true,
            private_nodes: self
                .graph_data
                .nodes
                .iter()
                .map(NodeVisibility::of_node)
                .filter(|v| !v.is_public)
                .collect(),
        }
    }

    /// Returns the compact-to-original-id reverse mapping for write-back operations.
    pub fn get_compact_to_persistent(&self) -> &Vec<u32> {
        &self.compact_to_persistent
    }

    /// Remap all node IDs to compact sequential IDs (0..N-1) and translate
    /// edge source/target through the same mapping. After this call,
    /// `graph_data.nodes[i].id == i` and all edges reference compact IDs.
    /// The original persistent IDs are preserved in `compact_to_persistent` for write-back to Oxigraph.
    /// Nodes that were in the graph `before` stay where it has them.
    fn remap_to_compact_ids(&mut self, before: &GraphData) {
        let graph_data = Arc::make_mut(&mut self.graph_data);
        self.compact_to_persistent = remap_graph_to_compact(graph_data, &self.numbers.current());
        let (numbering, changed) = self.numbers.record(&self.compact_to_persistent);
        graph_data.numbering = numbering;
        if let Some(changed) = changed {
            node_analytics::renumber(&self.analytics, &changed);
        }
        keep_places(before, graph_data);

        // Rebuild node_map with compact IDs
        let mut new_node_map = HashMap::with_capacity(graph_data.nodes.len());
        for node in &graph_data.nodes {
            new_node_map.insert(node.id, node.clone());
        }
        self.node_map = Arc::new(new_node_map);

        info!(
            "Remapped {} nodes to compact IDs 0..{} (edges: {})",
            self.compact_to_persistent.len(),
            self.compact_to_persistent.len().saturating_sub(1),
            graph_data.edges.len()
        );
    }

    /// Classify a single node into the appropriate type set based on its node_type and owl_class_iri fields
    fn classify_node(&mut self, node: &Node) {
        let node_id = node.id;
        // SINGLE SOURCE OF TRUTH: Node::population_type() resolves the authoritative
        // origin from metadata["type"] (node_type is non-classifying elevation
        // scaffold, used only as a legacy fallback). The match arms below refine the
        // ontology population into owl_class / owl_individual / owl_property ID sets,
        // but the field-resolution itself is centralised in visionclaw_domain so
        // every reader classifies a node identically.
        let effective_type = node.population_type();
        match effective_type {
            Some("page") | Some("linked_page") => {
                self.knowledge_node_ids.insert(node_id);
            }
            Some("owl_class") | Some("ontology_node") => {
                self.ontology_class_ids.insert(node_id);
            }
            Some("owl_individual") => {
                self.ontology_individual_ids.insert(node_id);
            }
            Some("owl_property") => {
                self.ontology_property_ids.insert(node_id);
            }
            Some("agent") | Some("bot") => {
                self.agent_node_ids.insert(node_id);
            }
            _ => {
                // Check owl_class_iri as secondary signal for ontology class
                if node.owl_class_iri.is_some() {
                    self.ontology_class_ids.insert(node_id);
                } else {
                    // Default: most nodes from the vault are knowledge nodes
                    self.knowledge_node_ids.insert(node_id);
                }
            }
        }
    }

    /// Reclassify all nodes in the current graph_data into type sets
    fn reclassify_all_nodes(&mut self) {
        self.knowledge_node_ids.clear();
        self.ontology_class_ids.clear();
        self.ontology_individual_ids.clear();
        self.ontology_property_ids.clear();
        self.agent_node_ids.clear();

        // Collect node data first to avoid borrow conflict. SINGLE SOURCE OF TRUTH:
        // Node::population_type() resolves the authoritative origin from
        // metadata["type"] (node_type is non-classifying elevation scaffold, used
        // only as a legacy fallback), so this reclassification agrees with every
        // other reader. The match arms below still refine the ontology population
        // into owl_class / owl_individual / owl_property ID sets.
        let nodes: Vec<(u32, Option<String>, Option<String>)> = self
            .graph_data
            .nodes
            .iter()
            .map(|n| {
                (
                    n.id,
                    n.population_type().map(|s| s.to_string()),
                    n.owl_class_iri.clone(),
                )
            })
            .collect();

        for (node_id, node_type, owl_class_iri) in &nodes {
            match node_type.as_deref() {
                Some("page") | Some("linked_page") => {
                    self.knowledge_node_ids.insert(*node_id);
                }
                Some("owl_class") | Some("ontology_node") => {
                    self.ontology_class_ids.insert(*node_id);
                }
                Some("owl_individual") => {
                    self.ontology_individual_ids.insert(*node_id);
                }
                Some("owl_property") => {
                    self.ontology_property_ids.insert(*node_id);
                }
                Some("agent") | Some("bot") => {
                    self.agent_node_ids.insert(*node_id);
                }
                _ => {
                    if owl_class_iri.is_some() {
                        self.ontology_class_ids.insert(*node_id);
                    } else {
                        self.knowledge_node_ids.insert(*node_id);
                    }
                }
            }
        }

        info!(
            "Node type classification: knowledge={}, agent={}, owl_class={}, owl_individual={}, owl_property={} (compact IDs 0..{})",
            self.knowledge_node_ids.len(),
            self.agent_node_ids.len(),
            self.ontology_class_ids.len(),
            self.ontology_individual_ids.len(),
            self.ontology_property_ids.len(),
            self.graph_data.nodes.len().saturating_sub(1),
        );
    }

    fn add_node(&mut self, node: Node) {
        let node_id = node.id;

        // Classify the node by type (uses compact ID)
        self.classify_node(&node);

        Arc::make_mut(&mut self.node_map).insert(node_id, node.clone());
        Arc::make_mut(&mut self.graph_data).nodes.push(node.clone());

        // Track compact→original mapping (for metadata-built nodes, compact == original)
        if self.compact_to_persistent.len() <= node_id as usize {
            self.compact_to_persistent.resize(node_id as usize + 1, 0);
        }
        self.compact_to_persistent[node_id as usize] = node_id;

        // Persist to Oxigraph store (fire-and-forget)
        let repository = Arc::clone(&self.repository);
        actix::spawn(async move {
            if let Err(e) = repository.add_node(&node).await {
                error!(
                    "Failed to persist add_node({}) to Oxigraph store: {}",
                    node_id, e
                );
            }
        });

        debug!("Added node {} to graph", node_id);
    }

    fn remove_node(&mut self, node_id: u32) {
        if Arc::make_mut(&mut self.node_map).remove(&node_id).is_some() {
            let graph_data_mut = Arc::make_mut(&mut self.graph_data);
            graph_data_mut.nodes.retain(|n| n.id != node_id);

            graph_data_mut
                .edges
                .retain(|e| e.source != node_id && e.target != node_id);

            // Remove from all type classification sets
            self.knowledge_node_ids.remove(&node_id);
            self.ontology_class_ids.remove(&node_id);
            self.ontology_individual_ids.remove(&node_id);
            self.ontology_property_ids.remove(&node_id);
            self.agent_node_ids.remove(&node_id);

            // Persist removal to Oxigraph (fire-and-forget)
            let repository = Arc::clone(&self.repository);
            actix::spawn(async move {
                if let Err(e) = repository.remove_node(node_id).await {
                    error!(
                        "Failed to persist remove_node({}) to Oxigraph: {}",
                        node_id, e
                    );
                }
            });

            debug!("Removed node {} and its edges from graph", node_id);
        } else {
            warn!("Attempted to remove non-existent node {}", node_id);
        }
    }

    fn add_edge(&mut self, edge: Edge) {
        if !self.node_map.contains_key(&edge.source) {
            warn!(
                "Cannot add edge: source node {} does not exist",
                edge.source
            );
            return;
        }
        if !self.node_map.contains_key(&edge.target) {
            warn!(
                "Cannot add edge: target node {} does not exist",
                edge.target
            );
            return;
        }

        Arc::make_mut(&mut self.graph_data).edges.push(edge.clone());

        // Persist to Oxigraph (fire-and-forget)
        let repository = Arc::clone(&self.repository);
        let edge_clone = edge.clone();
        actix::spawn(async move {
            if let Err(e) = repository.add_edge(&edge_clone).await {
                error!(
                    "Failed to persist add_edge({}->{}) to Oxigraph: {}",
                    edge_clone.source, edge_clone.target, e
                );
            }
        });

        debug!(
            "Added edge from {} to {} with weight {}",
            edge.source, edge.target, edge.weight
        );
    }

    fn remove_edge(&mut self, edge_id: &str) {
        let graph_data_mut = Arc::make_mut(&mut self.graph_data);
        let initial_count = graph_data_mut.edges.len();

        graph_data_mut.edges.retain(|e| e.id != edge_id);

        let removed_count = initial_count - graph_data_mut.edges.len();
        if removed_count > 0 {
            // Persist to Oxigraph (fire-and-forget)
            let repository = Arc::clone(&self.repository);
            let edge_id_owned = edge_id.to_string();
            actix::spawn(async move {
                if let Err(e) = repository.remove_edge(&edge_id_owned).await {
                    error!(
                        "Failed to persist remove_edge({}) to Oxigraph: {}",
                        edge_id_owned, e
                    );
                }
            });

            debug!("Removed {} edge(s) with ID {}", removed_count, edge_id);
        } else {
            warn!("No edges found with ID {}", edge_id);
        }
    }

    fn build_from_metadata(&mut self, metadata: MetadataStore) -> Result<(), String> {
        let mut new_graph_data = GraphData::new();

        // Preserve existing positions by metadata_id
        let mut existing_positions: HashMap<
            String,
            (crate::types::vec3::Vec3Data, crate::types::vec3::Vec3Data),
        > = HashMap::new();
        for node in &self.graph_data.nodes {
            existing_positions.insert(
                node.metadata_id.clone(),
                (node.data.position().into(), node.data.velocity().into()),
            );
        }

        // Assign compact IDs directly (0..N-1)
        let mut compact_id: u32 = 0;
        // compact_to_persistent not meaningful here (metadata-built nodes are assigned fresh IDs)
        // but we keep the vector consistent: compact_to_persistent[i] = compact_id = i
        self.compact_to_persistent = Vec::with_capacity(metadata.len());

        for (metadata_id, file_metadata) in metadata.iter() {
            let mut node = Node::new_with_id(metadata_id.clone(), Some(compact_id));

            if let Some((position, velocity)) = existing_positions.get(metadata_id) {
                node.data.x = position.x;
                node.data.y = position.y;
                node.data.z = position.z;
                node.data.vx = velocity.x;
                node.data.vy = velocity.y;
                node.data.vz = velocity.z;
            } else {
                self.generate_random_position(&mut node);
            }

            self.configure_node_from_metadata(&mut node, file_metadata);

            self.compact_to_persistent.push(compact_id);
            new_graph_data.nodes.push(node);
            compact_id += 1;
        }

        // ADR-014: Edges come from Oxigraph (stored by github_sync_service and
        // OxigraphOntologyRepository). No client-side edge generation.

        self.graph_data = Arc::new(new_graph_data);
        self.next_node_id
            .store(compact_id, std::sync::atomic::Ordering::SeqCst);
        self.metadata_store = metadata.clone();

        // Rebuild node_map with compact IDs
        let mut new_node_map = HashMap::with_capacity(self.graph_data.nodes.len());
        for node in &self.graph_data.nodes {
            new_node_map.insert(node.id, node.clone());
        }
        self.node_map = Arc::new(new_node_map);

        // Classify all nodes into type sets (compact IDs)
        self.reclassify_all_nodes();

        // Persist edges to Oxigraph so they survive restart
        if !self.graph_data.edges.is_empty() {
            let repo = Arc::clone(&self.repository);
            let graph_snapshot = Arc::clone(&self.graph_data);
            actix::spawn(async move {
                if let Err(e) = repo.save_graph(&graph_snapshot).await {
                    error!("Failed to persist graph with edges to Oxigraph: {}", e);
                } else {
                    debug!(
                        "Persisted {} edges to Oxigraph after metadata build",
                        graph_snapshot.edges.len()
                    );
                }
            });
        }

        info!(
            "Built graph from metadata: {} nodes, {} edges (compact IDs 0..{})",
            self.graph_data.nodes.len(),
            self.graph_data.edges.len(),
            self.graph_data.nodes.len().saturating_sub(1)
        );

        Ok(())
    }

    fn generate_random_position(&self, node: &mut Node) {
        use rand::rngs::{OsRng, StdRng};
        use rand::{Rng, SeedableRng};

        let mut rng = StdRng::from_seed(OsRng.gen());
        let radius = 50.0 + rng.gen::<f32>() * 100.0;
        let theta = rng.gen::<f32>() * 2.0 * std::f32::consts::PI;
        let phi = rng.gen::<f32>() * std::f32::consts::PI;

        node.data.x = radius * phi.sin() * theta.cos();
        node.data.y = radius * phi.sin() * theta.sin();
        node.data.z = radius * phi.cos();

        node.data.vx = rng.gen_range(-1.0..1.0);
        node.data.vy = rng.gen_range(-1.0..1.0);
        node.data.vz = rng.gen_range(-1.0..1.0);
    }

    fn configure_node_from_metadata(&self, node: &mut Node, metadata: &FileMetadata) {
        node.label = metadata.file_name.clone();

        let path = std::path::Path::new(&metadata.file_name);
        node.color = Some(Self::color_for_extension(path));

        let size = metadata.file_size;
        node.size = Some(10.0 + (size as f32 / 1000.0).min(50.0));

        node.metadata
            .insert("file_name".to_string(), metadata.file_name.clone());
        node.metadata
            .insert("file_size".to_string(), size.to_string());
        // ADR-2184/2185: last_modified, last_commit, change_count (RFC 3339 UTC).
        metadata.temporal_keys().write(&mut node.metadata);

        // Copy ontology fields to node metadata for edge generation and client display
        if let Some(domain) =
            vault_core::domains::written_domain([metadata.source_domain.as_deref()])
        {
            node.metadata.insert("source_domain".to_string(), domain);
        }
        if !metadata.is_subclass_of.is_empty() {
            node.metadata.insert(
                "is_subclass_of".to_string(),
                metadata.is_subclass_of.join(","),
            );
        }

        // Copy quality and authority scores to node.metadata for filtering
        if let Some(quality) = metadata.quality_score {
            node.metadata
                .insert("quality_score".to_string(), quality.to_string());
        }
        if let Some(authority) = metadata.authority_score {
            node.metadata
                .insert("authority_score".to_string(), authority.to_string());
        }
    }

    fn color_for_extension(path: &std::path::Path) -> String {
        match path.extension().and_then(|s| s.to_str()) {
            Some("rs") => "#CE422B".to_string(),
            Some("js") | Some("ts") => "#F7DF1E".to_string(),
            Some("py") => "#3776AB".to_string(),
            Some("html") => "#E34F26".to_string(),
            Some("css") => "#1572B6".to_string(),
            Some("json") => "#000000".to_string(),
            Some("md") => "#083FA1".to_string(),
            Some("txt") => "#808080".to_string(),
            _ => "#95A5A6".to_string(),
        }
    }

    // ADR-014: generate_edges_from_metadata() and generate_edges_from_labels() deleted.
    // All edges now come from Oxigraph (stored by github_sync_service + OxigraphOntologyRepository).

    fn add_nodes_from_metadata(&mut self, metadata: MetadataStore) -> Result<(), String> {
        let mut added_count = 0;
        let mut current_id = self.next_node_id.load(std::sync::atomic::Ordering::SeqCst);

        for (metadata_id, file_metadata) in metadata.iter() {
            if self
                .node_map
                .values()
                .any(|n| n.metadata_id == *metadata_id)
            {
                continue;
            }

            let mut node = Node::new_with_id(metadata_id.clone(), Some(current_id));
            self.generate_random_position(&mut node);
            self.configure_node_from_metadata(&mut node, file_metadata);

            self.add_node(node);
            current_id += 1;
            added_count += 1;
        }

        self.next_node_id
            .store(current_id, std::sync::atomic::Ordering::SeqCst);
        info!("Added {} new nodes from metadata", added_count);

        // Merge new metadata into stored metadata for node configuration.
        for (id, meta) in metadata {
            self.metadata_store.insert(id, meta);
        }
        // ADR-014: Edges come from Oxigraph, not generated client-side.

        Ok(())
    }

    fn update_node_from_metadata(
        &mut self,
        metadata_id: String,
        metadata: FileMetadata,
    ) -> Result<(), String> {
        let mut node_found = false;

        // Scope the mutable borrow of node_map
        {
            let node_map_mut = Arc::make_mut(&mut self.node_map);
            for node in node_map_mut.values_mut() {
                if node.metadata_id == metadata_id {
                    // Inline configuration to avoid borrowing self
                    node.label = metadata.file_name.clone();
                    let path = std::path::Path::new(&metadata.file_name);
                    node.color = Some(Self::color_for_extension(path));
                    let size = metadata.file_size;
                    node.size = Some(10.0 + (size as f32 / 1000.0).min(50.0));
                    node.metadata
                        .insert("file_name".to_string(), metadata.file_name.clone());
                    node.metadata
                        .insert("file_size".to_string(), size.to_string());
                    // ADR-2184/2185: last_modified, last_commit, change_count (RFC 3339 UTC).
                    metadata.temporal_keys().write(&mut node.metadata);
                    node_found = true;
                    break;
                }
            }
        } // Release mutable borrow

        if node_found {
            // Scope the mutable borrow of graph_data
            {
                let graph_data_mut = Arc::make_mut(&mut self.graph_data);
                for node in &mut graph_data_mut.nodes {
                    if node.metadata_id == metadata_id {
                        // Inline configuration to avoid borrowing self
                        node.label = metadata.file_name.clone();
                        let path = std::path::Path::new(&metadata.file_name);
                        node.color = Some(Self::color_for_extension(path));
                        let size = metadata.file_size;
                        node.size = Some(10.0 + (size as f32 / 1000.0).min(50.0));
                        node.metadata
                            .insert("file_name".to_string(), metadata.file_name.clone());
                        node.metadata
                            .insert("file_size".to_string(), size.to_string());
                        // ADR-2184/2185: last_modified, last_commit, change_count (RFC 3339 UTC).
                        metadata.temporal_keys().write(&mut node.metadata);
                        break;
                    }
                }
            } // Release mutable borrow
            debug!("Updated node with metadata_id: {}", metadata_id);
            Ok(())
        } else {
            warn!("Node with metadata_id {} not found for update", metadata_id);
            Err(format!("Node with metadata_id {} not found", metadata_id))
        }
    }

    fn remove_node_by_metadata(&mut self, metadata_id: String) -> Result<(), String> {
        let node_id = self
            .node_map
            .values()
            .find(|n| n.metadata_id == metadata_id)
            .map(|n| n.id);

        if let Some(id) = node_id {
            self.remove_node(id);
            Ok(())
        } else {
            warn!(
                "Node with metadata_id {} not found for removal",
                metadata_id
            );
            Err(format!("Node with metadata_id {} not found", metadata_id))
        }
    }

    fn compute_shortest_paths(
        &self,
        source_node_id: u32,
    ) -> Result<HashMap<u32, (f32, Vec<u32>)>, String> {
        shortest_paths_over(&self.node_map, &self.graph_data, source_node_id)
    }
}

impl Actor for GraphStateActor {
    type Context = Context<Self>;

    fn started(&mut self, _ctx: &mut Self::Context) {
        // Start with empty state. main.rs runs the Data Orchestration Sequence
        // (Step 2: load_graph_from_files → save_graph into Oxigraph, then
        // Step 3: send ReloadGraphFromDatabase to this actor). The eager
        // load that previously lived here raced with Step 3 — `started()`
        // would async-read Oxigraph BEFORE Step 2 had populated it, then
        // its completion callback could fire AFTER ReloadGraphFromDatabase
        // had loaded fresh state, overwriting it with stale/empty data.
        // Letting Step 3 do the single canonical load eliminates the race.
        info!("GraphStateActor started with empty state - waiting for ReloadGraphFromDatabase");
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        info!("GraphStateActor stopped");
    }
}

// Handler implementations

/// Handler for GPU-computed position updates.
/// Updates node positions in-place so that GetGraphData returns GPU-computed layout.
impl Handler<UpdateNodePositions> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateNodePositions, _ctx: &mut Self::Context) -> Self::Result {
        if msg.positions.is_empty() {
            return Ok(());
        }

        // Build a lookup from the incoming positions
        let pos_map: std::collections::HashMap<
            u32,
            &crate::utils::socket_flow_messages::BinaryNodeDataClient,
        > = msg.positions.iter().map(|(id, data)| (*id, data)).collect();

        // Diagnostic: log ID mismatch on first occurrence
        if !self.graph_data.nodes.is_empty() && !msg.positions.is_empty() {
            let first_gpu_id = msg.positions[0].0;
            let first_graph_id = self.graph_data.nodes[0].id;
            if !pos_map.contains_key(&first_graph_id) {
                warn!(
                    "GPU→GraphState ID mismatch: GPU sends id={}, graph has id={} (GPU count={}, graph count={})",
                    first_gpu_id, first_graph_id, msg.positions.len(), self.graph_data.nodes.len()
                );
            }
        }

        // Mutate the Arc<GraphData> in-place (clones on first mutation if shared)
        let graph_data = Arc::make_mut(&mut self.graph_data);
        let mut updated = 0usize;
        for node in &mut graph_data.nodes {
            if let Some(pos) = pos_map.get(&node.id) {
                node.move_to([pos.x, pos.y, pos.z], [pos.vx, pos.vy, pos.vz]);
                updated += 1;
            }
        }

        // Also update the node_map
        let node_map = Arc::make_mut(&mut self.node_map);
        for (id, pos) in &msg.positions {
            if let Some(node) = node_map.get_mut(id) {
                node.move_to([pos.x, pos.y, pos.z], [pos.vx, pos.vy, pos.vz]);
            }
        }
        if self.awaits_first_frame {
            self.awaits_first_frame = false;
            self.readiness.mark_ready();
        }

        debug!(
            "GraphStateActor: Updated {} node positions from GPU",
            updated
        );
        Ok(())
    }
}

impl Handler<GetGraphData> for GraphStateActor {
    type Result = Result<Arc<GraphData>, String>;

    fn handle(&mut self, _msg: GetGraphData, _ctx: &mut Self::Context) -> Self::Result {
        debug!("GraphStateActor handling GetGraphData with Arc reference");
        Ok(Arc::clone(&self.graph_data))
    }
}

impl Handler<AddNode> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: AddNode, _ctx: &mut Self::Context) -> Self::Result {
        self.add_node(msg.node);
        Ok(())
    }
}

impl Handler<RemoveNode> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: RemoveNode, _ctx: &mut Self::Context) -> Self::Result {
        self.remove_node(msg.node_id);
        Ok(())
    }
}

impl Handler<AddEdge> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: AddEdge, _ctx: &mut Self::Context) -> Self::Result {
        self.add_edge(msg.edge);
        Ok(())
    }
}

impl Handler<RemoveEdge> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: RemoveEdge, _ctx: &mut Self::Context) -> Self::Result {
        self.remove_edge(&msg.edge_id);
        Ok(())
    }
}

impl Handler<GetNodeMap> for GraphStateActor {
    type Result = Result<Arc<HashMap<u32, Node>>, String>;

    fn handle(&mut self, _msg: GetNodeMap, _ctx: &mut Self::Context) -> Self::Result {
        debug!("GraphStateActor handling GetNodeMap with Arc reference");
        Ok(Arc::clone(&self.node_map))
    }
}

impl Handler<BuildGraphFromMetadata> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: BuildGraphFromMetadata, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "BuildGraphFromMetadata handler called with {} metadata entries",
            msg.metadata.len()
        );
        self.build_from_metadata(msg.metadata)
    }
}

impl Handler<AddNodesFromMetadata> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: AddNodesFromMetadata, _ctx: &mut Self::Context) -> Self::Result {
        self.add_nodes_from_metadata(msg.metadata)
    }
}

impl Handler<UpdateNodeFromMetadata> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateNodeFromMetadata, _ctx: &mut Self::Context) -> Self::Result {
        self.update_node_from_metadata(msg.metadata_id, msg.metadata)
    }
}

impl Handler<RemoveNodeByMetadata> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: RemoveNodeByMetadata, _ctx: &mut Self::Context) -> Self::Result {
        self.remove_node_by_metadata(msg.metadata_id)
    }
}

impl Handler<UpdateGraphData> for GraphStateActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateGraphData, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "Updating graph data with {} nodes, {} edges",
            msg.graph_data.nodes.len(),
            msg.graph_data.edges.len()
        );

        self.graph_data = msg.graph_data;

        Arc::make_mut(&mut self.node_map).clear();
        for node in &self.graph_data.nodes {
            Arc::make_mut(&mut self.node_map).insert(node.id, node.clone());
        }

        // Reclassify all nodes after graph data update
        self.reclassify_all_nodes();

        info!("Graph data updated successfully");
        Ok(())
    }
}

// Swarm agents are not graph nodes (ADR-2142 amendment 2026-11-01): rosters, the
// `/bots/data` view and the S5 payment projection belong to the real-agent producer,
// `AgentBeamActor`. This actor no longer holds a bots graph.

impl Handler<ReloadGraphFromDatabase> for GraphStateActor {
    type Result = ResponseActFuture<Self, Result<(), String>>;

    fn handle(&mut self, _msg: ReloadGraphFromDatabase, _ctx: &mut Self::Context) -> Self::Result {
        info!("GraphStateActor: ReloadGraphFromDatabase - reloading graph from Oxigraph");

        let repository = Arc::clone(&self.repository);

        Box::pin(
            async move {
                match repository.load_graph().await {
                    Ok(arc_graph_data) => {
                        info!(
                            "GraphStateActor: Reloaded graph from Oxigraph: {} nodes, {} edges",
                            arc_graph_data.nodes.len(),
                            arc_graph_data.edges.len()
                        );
                        Ok(arc_graph_data)
                    }
                    Err(e) => {
                        error!("GraphStateActor: Failed to reload graph from Oxigraph: {}", e);
                        Err(format!("Failed to reload graph: {}", e))
                    }
                }
            }
            .into_actor(self)
            .map(|result, act, ctx| {
                match result {
                    Ok(arc_graph_data) => {
                        // Update actor state with reloaded graph
                        let before = std::mem::replace(&mut act.graph_data, arc_graph_data);

                        // ADR-014: No fallback edge generation. Edges come from Oxigraph.

                        // Remap all IDs to compact 0..N-1
                        act.remap_to_compact_ids(&before);

                        // Update next_node_id
                        act.next_node_id.store(act.graph_data.nodes.len() as u32, std::sync::atomic::Ordering::SeqCst);

                        // Reclassify all nodes after reload (using compact IDs)
                        act.reclassify_all_nodes();

                        // No edge re-persistence here. Edges arrived FROM Oxigraph;
                        // writing them back triggers the per-edge bridge-integrity
                        // ASK loop in add_edge, which on a 196K-edge corpus with
                        // stale bridges becomes a self-DoS (169K cascading ASK
                        // failures observed in production). The compact-ID remap
                        // is purely in-memory; Oxigraph keeps the persistent IDs
                        // that load_graph_from_files originally wrote in Step 2.

                        info!(
                            "GraphStateActor: State updated after reload - {} nodes, {} edges (compact IDs 0..{})",
                            act.graph_data.nodes.len(),
                            act.graph_data.edges.len(),
                            act.graph_data.nodes.len().saturating_sub(1),
                        );
                        // Release initial-graph requests held at the boot gate.
                        let first = act.readiness.state() != GraphLoad::Ready;
                        if first && !act.graph_data.nodes.is_empty() {
                            // An earlier load may have failed; this one has not.
                            act.readiness.mark_loading();
                            if !std::mem::replace(&mut act.awaits_first_frame, true) {
                                ctx.run_later(FIRST_FRAME_WAIT, |act, _| {
                                    if std::mem::take(&mut act.awaits_first_frame) {
                                        warn!("GraphStateActor: no engine frame after {FIRST_FRAME_WAIT:?}; serving the stored positions");
                                        act.readiness.mark_ready();
                                    }
                                });
                            }
                        } else {
                            if act.graph_data.nodes.is_empty() {
                                warn!("GraphStateActor: the store is loaded and has no page. Ontology routes answer 503 until a sync brings one");
                            }
                            act.readiness.mark_ready();
                        }
                        Ok(())
                    }
                    Err(e) => {
                        act.readiness.mark_failed();
                        Err(e)
                    }
                }
            }),
        )
    }
}

impl Handler<GetNodeTypeArrays> for GraphStateActor {
    type Result = NodeTypeArrays;

    fn handle(&mut self, _msg: GetNodeTypeArrays, _ctx: &mut Self::Context) -> Self::Result {
        self.get_node_type_arrays()
    }
}

impl Handler<GetNodeIdMapping> for GraphStateActor {
    type Result = NodeIdMapping;

    fn handle(&mut self, _msg: GetNodeIdMapping, _ctx: &mut Self::Context) -> Self::Result {
        // Node IDs are now compact (0..N-1) at the source — no remapping needed.
        // Return empty map for backward compatibility with any remaining callers.
        NodeIdMapping(HashMap::new())
    }
}

/// Shortest distance and path from `source_node_id` to every reachable node, through the one
/// CPU Dijkstra ([`crate::services::pathfinding::single_source`]). An edge to an id outside the
/// graph is not followed (before the merge it named that id as reachable).
fn shortest_paths_over(
    node_map: &HashMap<u32, Node>,
    graph_data: &GraphData,
    source_node_id: u32,
) -> Result<HashMap<u32, (f32, Vec<u32>)>, String> {
    if !node_map.contains_key(&source_node_id) {
        return Err(source_not_found(source_node_id));
    }
    let sp = crate::services::pathfinding::single_source(graph_data, source_node_id)
        .ok_or_else(|| source_not_found(source_node_id))?;
    let result: HashMap<u32, (f32, Vec<u32>)> = sp
        .distances
        .iter()
        .map(|(&t, &d)| (t, (d, sp.path_to(t))))
        .collect();
    info!(
        "Computed shortest paths from node {} to {} reachable nodes",
        source_node_id,
        result.len()
    );
    Ok(result)
}

/// The error for a shortest-path source that is not in the graph. `/sssp/compute` returns the
/// same text for a source the caller cannot see, so the two are indistinguishable (ADR-060).
pub(crate) fn source_not_found(source_node_id: u32) -> String {
    format!("Source node {} not found", source_node_id)
}

impl Handler<ComputeShortestPaths> for GraphStateActor {
    type Result = Result<crate::ports::gpu_semantic_analyzer::PathfindingResult, String>;

    fn handle(&mut self, msg: ComputeShortestPaths, _ctx: &mut Self::Context) -> Self::Result {
        use std::collections::HashMap;
        let start_time = std::time::Instant::now();

        match self.compute_shortest_paths(msg.source_node_id) {
            Ok(paths) => {
                info!(
                    "Computed shortest paths from node {}: {} reachable nodes",
                    msg.source_node_id,
                    paths.len()
                );

                // Convert HashMap<u32, Option<f32>> to HashMap<u32, f32> and Vec<u32>
                let mut distances = HashMap::new();
                let mut path_map = HashMap::new();

                for (node_id, (distance, path)) in paths {
                    distances.insert(node_id, distance);
                    // Use the actual path from the algorithm
                    path_map.insert(node_id, path);
                }

                Ok(crate::ports::gpu_semantic_analyzer::PathfindingResult {
                    source_node: msg.source_node_id,
                    distances,
                    paths: path_map,
                    computation_time_ms: start_time.elapsed().as_secs_f32() * 1000.0,
                })
            }
            Err(e) => {
                error!("Failed to compute shortest paths: {}", e);
                Err(e)
            }
        }
    }
}

/// Give each node of a reloaded graph the position its identity has in the graph `before`. The
/// store holds the positions of the last import, not the layout, and a reload that changes
/// nothing is not uploaded to the GPU, so with physics off no frame would correct them.
fn keep_places(before: &GraphData, graph: &mut GraphData) {
    // Like the physics' own copy: nodes that share an identity take its places in order.
    let mut places: HashMap<&str, VecDeque<&Node>> = HashMap::with_capacity(before.nodes.len());
    for node in &before.nodes {
        places.entry(&node.metadata_id).or_default().push_back(node);
    }
    for node in &mut graph.nodes {
        let place = places.get_mut(node.metadata_id.as_str());
        if let Some(old) = place.and_then(VecDeque::pop_front) {
            let old = &old.data;
            node.move_to([old.x, old.y, old.z], [old.vx, old.vy, old.vz]);
        }
    }
}

/// Remap a graph's node IDs to compact `0..N-1` and translate edge endpoints.
///
/// Returns the compact → persistent table. A node keeps the number it has in `before`
/// ([`node_numbers`]); edges are put in a canonical order after translation, so the result does not
/// depend on the order the repository happened to yield rows in.
pub(crate) fn remap_graph_to_compact(
    graph_data: &mut GraphData,
    before: &HashMap<u32, u32>,
) -> Vec<u32> {
    node_numbers::arrange(graph_data, before);

    let mut persistent_to_compact: HashMap<u32, u32> =
        HashMap::with_capacity(graph_data.nodes.len());
    let mut compact_to_persistent = Vec::with_capacity(graph_data.nodes.len());

    for (compact_id, node) in graph_data.nodes.iter_mut().enumerate() {
        let persistent_id = node.id;
        let compact = compact_id as u32;
        persistent_to_compact.insert(persistent_id, compact);
        compact_to_persistent.push(persistent_id);
        node.id = compact;
    }

    for edge in &mut graph_data.edges {
        if let Some(&compact_src) = persistent_to_compact.get(&edge.source) {
            edge.source = compact_src;
        } else {
            warn!(
                "Edge source {} has no compact mapping — orphan edge",
                edge.source
            );
        }
        if let Some(&compact_tgt) = persistent_to_compact.get(&edge.target) {
            edge.target = compact_tgt;
        } else {
            warn!(
                "Edge target {} has no compact mapping — orphan edge",
                edge.target
            );
        }
    }

    graph_data.edges.sort_by(|a, b| {
        (a.source, a.target, &a.edge_type, a.weight.to_bits()).cmp(&(
            b.source,
            b.target,
            &b.edge_type,
            b.weight.to_bits(),
        ))
    });

    compact_to_persistent
}

#[cfg(test)]
mod compact_id_stability {
    use super::*;
    use visionclaw_domain::models::edge::Edge;

    fn graph(node_order: &[u32], edge_order: &[(u32, u32)]) -> GraphData {
        let nodes = node_order
            .iter()
            .map(|&id| {
                let mut n = Node::new_with_id(format!("n{id}"), None);
                n.id = id;
                n
            })
            .collect();
        let edges = edge_order
            .iter()
            .map(|&(s, t)| Edge::new(s, t, 1.0))
            .collect();
        GraphData {
            nodes,
            edges,
            ..GraphData::default()
        }
    }

    #[test]
    fn compact_ids_do_not_depend_on_load_order() {
        let mut a = graph(&[40, 7, 1000, 3, 55], &[(7, 40), (3, 1000), (55, 7)]);
        let mut b = graph(&[3, 55, 40, 1000, 7], &[(55, 7), (7, 40), (3, 1000)]);
        let ma = remap_graph_to_compact(&mut a, &HashMap::new());
        let mb = remap_graph_to_compact(&mut b, &HashMap::new());
        assert_eq!(ma, mb, "compact→persistent table must be identical");
        assert_eq!(ma, vec![3, 7, 40, 55, 1000]);
        let key = |g: &GraphData| -> Vec<(u32, String)> {
            g.nodes
                .iter()
                .map(|n| (n.id, n.metadata_id.clone()))
                .collect()
        };
        assert_eq!(key(&a), key(&b));
        let ek = |g: &GraphData| -> Vec<(u32, u32)> {
            g.edges.iter().map(|e| (e.source, e.target)).collect()
        };
        assert_eq!(ek(&a), ek(&b), "edge remap must be identical");
        assert_eq!(
            a.nodes.iter().map(|n| n.id).collect::<Vec<_>>(),
            vec![0, 1, 2, 3, 4]
        );
    }
}

#[cfg(test)]
mod shortest_path_characterisation {
    use super::*;
    use visionclaw_domain::models::edge::Edge;

    /// 0–1 (1), 1–2 (1), 0–2 (3), 2–3 (2), and an isolated 4. No two paths to any node tie.
    fn fixture() -> (HashMap<u32, Node>, GraphData) {
        let nodes: Vec<Node> = (0..5)
            .map(|id| {
                let mut n = Node::new_with_id(format!("n{id}"), None);
                n.id = id;
                n
            })
            .collect();
        let g = GraphData {
            nodes: nodes.clone(),
            edges: vec![
                Edge::new(0, 1, 1.0),
                Edge::new(1, 2, 1.0),
                Edge::new(0, 2, 3.0),
                Edge::new(2, 3, 2.0),
            ],
            ..GraphData::default()
        };
        (nodes.into_iter().map(|n| (n.id, n)).collect(), g)
    }

    #[test]
    fn distances_and_paths_from_a_source() {
        let (map, g) = fixture();
        let r = shortest_paths_over(&map, &g, 0).unwrap();
        assert_eq!(r.len(), 4, "the isolated node is unreachable and absent");
        assert_eq!(r[&0], (0.0, vec![0]));
        assert_eq!(r[&1], (1.0, vec![0, 1]));
        assert_eq!(r[&2], (2.0, vec![0, 1, 2]));
        assert_eq!(r[&3], (4.0, vec![0, 1, 2, 3]));
        assert!(!r.contains_key(&4));
    }

    #[test]
    fn edges_are_undirected() {
        let (map, g) = fixture();
        let r = shortest_paths_over(&map, &g, 3).unwrap();
        assert_eq!(r[&0], (4.0, vec![3, 2, 1, 0]));
    }

    #[test]
    fn an_unknown_source_is_not_found() {
        let (map, g) = fixture();
        assert_eq!(
            shortest_paths_over(&map, &g, 99).unwrap_err(),
            source_not_found(99)
        );
    }

    #[test]
    fn an_edge_to_an_id_outside_the_graph_is_not_followed() {
        let (map, mut g) = fixture();
        g.edges.push(Edge::new(3, 9, 1.0));
        let r = shortest_paths_over(&map, &g, 0).unwrap();
        assert!(
            !r.contains_key(&9),
            "a dangling edge must not invent a reachable node 9"
        );
    }
}

#[cfg(test)]
mod boot_gate_tests {
    use super::*;
    use crate::actors::graph_readiness::GraphReadiness;
    use actix::Actor;

    #[actix_rt::test]
    async fn gate_opens_only_after_the_stored_graph_is_reloaded() {
        let store = Arc::new(oxigraph::store::Store::new().expect("store"));
        let repo: Arc<dyn KnowledgeGraphRepository> = Arc::new(
            crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository::from_store(store),
        );
        let gate = Arc::new(GraphReadiness::new());
        let addr = GraphStateActor::new(repo)
            .with_readiness(gate.clone())
            .start();

        assert_eq!(gate.state(), GraphLoad::Loading, "empty before any load");
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        assert_eq!(gate.state(), GraphLoad::Ready);
    }

    /// Without an engine the first request is still answered, so the wait for a frame
    /// is shorter than a request is held.
    #[test]
    fn the_wait_for_the_first_frame_is_shorter_than_the_wait_of_a_request() {
        assert!(FIRST_FRAME_WAIT < crate::actors::graph_readiness::REST_GRAPH_WAIT);
    }

    /// A first load that failed and then succeeds is "loading" while it waits for the
    /// engine, not still "failed" (the desktop does not ask again after "failed").
    #[actix_rt::test]
    async fn a_load_that_succeeds_after_a_failure_reports_loading_while_it_waits() {
        let store = Arc::new(oxigraph::store::Store::new().expect("store"));
        let repo: Arc<dyn KnowledgeGraphRepository> = Arc::new(
            crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository::from_store(store),
        );
        let mut page = Node::new_with_id("a".into(), None);
        page.id = 20;
        repo.save_graph(&GraphData {
            nodes: vec![page],
            ..GraphData::default()
        })
        .await
        .unwrap();
        let gate = Arc::new(GraphReadiness::new());
        gate.mark_failed();
        let addr = GraphStateActor::new(repo)
            .with_readiness(gate.clone())
            .start();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        assert_eq!(gate.state(), GraphLoad::Loading);
    }

    /// The first graph is not served with the store's positions while the engine is about to put
    /// it where it was. Without an engine it is served after a bounded wait.
    #[actix_rt::test]
    async fn the_first_graph_waits_for_the_first_frame() {
        let store = Arc::new(oxigraph::store::Store::new().expect("store"));
        let repo: Arc<dyn KnowledgeGraphRepository> = Arc::new(
            crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository::from_store(store),
        );
        let mut page = Node::new_with_id("a".into(), None);
        page.id = 20;
        repo.save_graph(&GraphData {
            nodes: vec![page.with_position(1.0, 2.0, 3.0)],
            ..GraphData::default()
        })
        .await
        .unwrap();
        let loaded = || async {
            let gate = Arc::new(GraphReadiness::new());
            let addr = GraphStateActor::new(repo.clone())
                .with_readiness(gate.clone())
                .start();
            addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
            assert_eq!(gate.state(), GraphLoad::Loading, "stored positions");
            (gate, addr)
        };

        let (gate, addr) = loaded().await;
        let data = crate::utils::socket_flow_messages::BinaryNodeDataClient {
            node_id: 0,
            x: 50.0,
            y: 60.0,
            z: 70.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
        };
        addr.send(UpdateNodePositions {
            positions: vec![(0, data)],
            correlation_id: None,
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(gate.state(), GraphLoad::Ready);
        let served = addr.send(GetGraphData).await.unwrap().unwrap();
        // Both sets of coordinates in the JSON, and after a reload too.
        let both = |g: &GraphData| {
            let n = &g.nodes[0];
            ([n.x, n.y, n.z], [n.data.x, n.data.y, n.data.z])
        };
        let there = ([Some(50.0), Some(60.0), Some(70.0)], [50.0, 60.0, 70.0]);
        assert_eq!(both(&served), there);
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        assert_eq!(gate.state(), GraphLoad::Ready, "stays open");
        assert_eq!(
            both(&addr.send(GetGraphData).await.unwrap().unwrap()),
            there
        );

        let (gate, _addr) = loaded().await;
        assert_eq!(gate.wait(FIRST_FRAME_WAIT * 2).await, GraphLoad::Ready);
    }

    /// After a load that failed the old graph is still served, so its numbers still hold.
    #[actix_rt::test]
    async fn a_failed_load_leaves_the_numbers_as_they_were() {
        use std::sync::atomic::Ordering::SeqCst;
        let store = Arc::new(oxigraph::store::Store::new().expect("store"));
        let repo = Arc::new(
            crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository::from_store(store),
        );
        let save = |ids: &[u32]| {
            let page = |id: &u32| {
                let mut node = Node::new_with_id(format!("p{id}"), None);
                node.id = *id;
                node
            };
            let nodes = ids.iter().map(page).collect();
            let repo = repo.clone();
            async move {
                let graph = GraphData {
                    nodes,
                    ..GraphData::default()
                };
                repo.save_graph(&graph).await.unwrap();
            }
        };
        let numbers = NodeNumbers::default();
        let addr = GraphStateActor::new(repo.clone())
            .with_numbers(numbers.clone())
            .start();
        save(&[20, 30]).await;
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let first = numbers.current();
        assert_eq!(*first, HashMap::from([(20, 0), (30, 1)]));

        save(&[10, 20, 30]).await;
        repo.fail_loads.store(true, SeqCst);
        addr.send(ReloadGraphFromDatabase)
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(numbers.current(), first);

        repo.fail_loads.store(false, SeqCst);
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        assert_eq!(
            *numbers.current(),
            HashMap::from([(20, 0), (30, 1), (10, 2)])
        );
    }

    /// The store has the positions of the last import. A reload serves those only for new nodes.
    #[actix_rt::test]
    async fn a_reload_leaves_the_nodes_where_the_layout_has_them() {
        let page = |id: u32, name: &str| {
            let mut node = Node::new_with_id(name.into(), None);
            node.id = id;
            (node.data.x, node.data.y, node.data.z) = (1.0, 2.0, 3.0);
            node
        };
        let stored = |nodes| GraphData {
            nodes,
            ..GraphData::default()
        };
        let store = Arc::new(oxigraph::store::Store::new().expect("store"));
        let repo: Arc<dyn KnowledgeGraphRepository> = Arc::new(
            crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository::from_store(store),
        );
        repo.save_graph(&stored(vec![page(20, "a"), page(30, "b")]))
            .await
            .unwrap();
        let addr = GraphStateActor::new(repo.clone()).start();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let at = |id, x| {
            let data = crate::utils::socket_flow_messages::BinaryNodeDataClient {
                node_id: id,
                x,
                y: 2.0,
                z: 3.0,
                vx: 0.0,
                vy: 0.0,
                vz: 0.0,
            };
            (id, data)
        };
        addr.send(UpdateNodePositions {
            positions: vec![at(0, 100.0), at(1, 200.0)],
            correlation_id: None,
        })
        .await
        .unwrap()
        .unwrap();

        // "new" comes first in the order of ids. "a" and "b" keep their numbers all the same.
        repo.save_graph(&stored(vec![page(10, "new"), page(20, "a"), page(30, "b")]))
            .await
            .unwrap();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let graph = addr.send(GetGraphData).await.unwrap().unwrap();
        let served: Vec<_> = graph
            .nodes
            .iter()
            .map(|n| (n.id, n.metadata_id.as_str(), n.data.x))
            .collect();
        assert_eq!(served, [(0, "a", 100.0), (1, "b", 200.0), (2, "new", 1.0)]);
    }

    /// A page that takes the number of a removed one does not take its community, and results read
    /// from the graph before are refused.
    #[actix_rt::test]
    async fn analytics_follow_their_pages_through_a_reload() {
        use crate::utils::binary_protocol::NodeAnalytics;
        let store = Arc::new(oxigraph::store::Store::new().expect("store"));
        let repo: Arc<dyn KnowledgeGraphRepository> = Arc::new(
            crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository::from_store(store),
        );
        let page = |id: u32| {
            let mut node = Node::new_with_id(format!("n{id}"), None);
            node.id = id;
            node
        };
        let save = |ids: &[u32]| {
            let (repo, nodes) = (repo.clone(), ids.iter().map(|&id| page(id)).collect());
            async move {
                let graph = GraphData {
                    nodes,
                    ..GraphData::default()
                };
                repo.save_graph(&graph).await.unwrap();
            }
        };
        let analytics = SharedNodeAnalytics::default();
        let addr = GraphStateActor::new(repo.clone())
            .with_analytics(analytics.clone())
            .start();
        save(&[20, 30, 40]).await;
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let community = |community_id| NodeAnalytics {
            community_id,
            ..Default::default()
        };
        node_analytics::publish(&analytics, 0, |of| {
            of.extend((0..3).map(|number| (number, community(number + 1))))
        })
        .unwrap();

        // 30 goes: 40, now past the end, moves into its place. Then 50 gets the number 40 had.
        repo.batch_remove_nodes(vec![30]).await.unwrap();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        save(&[20, 40, 50]).await;
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let graph = addr.send(GetGraphData).await.unwrap().unwrap();
        let shown: Vec<_> = graph
            .nodes
            .iter()
            .map(|n| {
                let of = analytics.read().unwrap();
                (n.metadata_id.clone(), of.get(&n.id).map(|a| a.community_id))
            })
            .collect();
        let expected = [("n20", Some(1)), ("n40", Some(3)), ("n50", None)];
        assert_eq!(shown, expected.map(|(name, c)| (name.to_string(), c)));
        assert_eq!(graph.numbering, 1);
        assert!(node_analytics::publish(&analytics, 0, |_| ()).is_err());
        assert!(node_analytics::publish(&analytics, graph.numbering, |_| ()).is_ok());
    }
}

/// What a reload keeps from the graph before it, and what must come from the store.
#[cfg(test)]
mod reload_keeps_only_places_tests {
    use super::*;
    use crate::utils::socket_flow_messages::BinaryNodeDataClient;

    fn page(id: u32, name: &str, at: f32) -> Node {
        let mut node = Node::new_with_id(name.into(), None);
        node.id = id;
        (node.data.x, node.data.y, node.data.z) = (at, at + 1.0, at + 2.0);
        (node.data.vx, node.data.vy, node.data.vz) = (0.0, 0.0, 0.0);
        node
    }

    fn graph(nodes: Vec<Node>) -> GraphData {
        GraphData {
            nodes,
            ..GraphData::default()
        }
    }

    async fn started(
        nodes: Vec<Node>,
    ) -> (Arc<dyn KnowledgeGraphRepository>, Addr<GraphStateActor>) {
        let store = Arc::new(oxigraph::store::Store::new().expect("store"));
        let repo: Arc<dyn KnowledgeGraphRepository> = Arc::new(
            crate::adapters::oxigraph_graph_repository::OxigraphGraphRepository::from_store(store),
        );
        repo.save_graph(&graph(nodes)).await.unwrap();
        let addr = GraphStateActor::new(repo.clone()).start();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        (repo, addr)
    }

    /// An engine frame putting compact id `i` at `(10i + 100, .., ..)` with a velocity.
    fn frame(count: u32) -> UpdateNodePositions {
        UpdateNodePositions {
            positions: (0..count)
                .map(|i| {
                    let p = 100.0 + 10.0 * i as f32;
                    let data = BinaryNodeDataClient {
                        node_id: i,
                        x: p,
                        y: p + 1.0,
                        z: p + 2.0,
                        vx: p + 3.0,
                        vy: p + 4.0,
                        vz: p + 5.0,
                    };
                    (i, data)
                })
                .collect(),
            correlation_id: None,
        }
    }

    fn place(n: &Node) -> [f32; 6] {
        let d = &n.data;
        [d.x, d.y, d.z, d.vx, d.vy, d.vz]
    }

    fn moved_to(p: f32) -> [f32; 6] {
        [p, p + 1.0, p + 2.0, p + 3.0, p + 4.0, p + 5.0]
    }

    /// All six components are kept, and the node map agrees with the graph.
    #[actix_rt::test]
    async fn an_unchanged_reload_keeps_every_component_in_both_views() {
        let (_, addr) = started(vec![page(20, "a", 1.0), page(30, "b", 2.0)]).await;
        addr.send(frame(2)).await.unwrap().unwrap();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let served = addr.send(GetGraphData).await.unwrap().unwrap();
        let map = addr.send(GetNodeMap).await.unwrap().unwrap();
        for (i, node) in served.nodes.iter().enumerate() {
            assert_eq!(place(node), moved_to(100.0 + 10.0 * i as f32));
            assert_eq!(place(&map[&node.id]), place(node));
        }
    }

    /// Only the place is carried over: a page made private, given to an owner, relabelled or
    /// retyped is so from the reload on.
    #[actix_rt::test]
    async fn visibility_owner_label_and_type_come_from_the_store() {
        let mut public = page(20, "a", 1.0);
        public.metadata.insert("public".into(), "true".into());
        let (repo, addr) = started(vec![public]).await;
        addr.send(frame(1)).await.unwrap().unwrap();

        let mut private = page(20, "a", 1.0);
        private.metadata.insert("public".into(), "false".into());
        private
            .metadata
            .insert("owner_pubkey".into(), "alice".into());
        private.label = "renamed".into();
        private.node_type = Some("agent".into());
        repo.save_graph(&graph(vec![private])).await.unwrap();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();

        let served = addr.send(GetGraphData).await.unwrap().unwrap();
        let map = addr.send(GetNodeMap).await.unwrap().unwrap();
        for node in [&served.nodes[0], &map[&0]] {
            assert_eq!(node.metadata["public"], "false");
            assert_eq!(node.metadata["owner_pubkey"], "alice");
            assert_eq!(node.label, "renamed");
            assert_eq!(node.node_type.as_deref(), Some("agent"));
            assert_eq!(place(node), moved_to(100.0));
        }
        let visible =
            visionclaw_domain::utils::visibility_filter::visible_subgraph(&served, None, true);
        assert!(visible.nodes.is_empty(), "the page is private now");
    }

    /// Nodes that share an identity keep their own places, in order, as the engine matches them.
    /// Enough of them that the order of the store's rows cannot agree by luck.
    #[actix_rt::test]
    async fn nodes_with_one_identity_keep_their_own_places() {
        let twins = (0..24).map(|i| page(20 + i, "twin", 1.0)).collect();
        let (_, addr) = started(twins).await;
        addr.send(frame(24)).await.unwrap().unwrap();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let served = addr.send(GetGraphData).await.unwrap().unwrap();
        for (i, node) in served.nodes.iter().enumerate() {
            assert_eq!(place(node), moved_to(100.0 + 10.0 * i as f32));
        }
    }

    /// The number is not the identity; a node that left and came back takes the stored place.
    #[actix_rt::test]
    async fn places_follow_identity_and_a_returning_node_takes_the_stored_one() {
        let (repo, addr) = started(vec![page(20, "a", 1.0), page(30, "b", 2.0)]).await;
        addr.send(frame(2)).await.unwrap().unwrap();
        // "a" leaves. The graph is smaller, so "b" has to take its number.
        repo.save_graph(&graph(vec![page(30, "b", 2.0)]))
            .await
            .unwrap();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let served = addr.send(GetGraphData).await.unwrap().unwrap();
        assert_eq!(place(&served.nodes[0]), moved_to(110.0));

        // "a" comes back and gets the next free number.
        repo.save_graph(&graph(vec![page(20, "a", 5.0), page(30, "b", 2.0)]))
            .await
            .unwrap();
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        let served = addr.send(GetGraphData).await.unwrap().unwrap();
        assert_eq!(place(&served.nodes[0]), moved_to(110.0));
        assert_eq!(served.nodes[1].data.x, 5.0);
    }

    /// A frame (a drag, say) that arrives while the store is being read is not undone by the
    /// reload: the places are taken when the new graph is put in, not when the reload is asked.
    #[actix_rt::test]
    async fn a_frame_during_the_reload_is_kept() {
        let nodes: Vec<Node> = (0..2000)
            .map(|i| page(20 + i, &format!("n{i:05}"), 1.0))
            .collect();
        let (_, addr) = started(nodes).await;
        // Both are queued in this order before the actor runs either.
        let reload = addr.send(ReloadGraphFromDatabase);
        let moved = addr.send(frame(2000));
        let during = moved.await;
        during.unwrap().unwrap();
        reload.await.unwrap().unwrap();
        let served = addr.send(GetGraphData).await.unwrap().unwrap();
        assert_eq!(place(&served.nodes[0]), moved_to(100.0));
        assert_eq!(place(&served.nodes[1999]), moved_to(100.0 + 19_990.0));
    }
}
