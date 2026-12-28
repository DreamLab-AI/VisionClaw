//! Clustering Actor - Handles K-means clustering and community detection algorithms

use actix::prelude::*;
use log::{error, info, warn};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

use super::analytics_telemetry::{record_execution, AnalyticsKernel, ExecutionPath};
use super::shared::SharedGPUContext;
use crate::actors::messages::*;
use crate::handlers::api_handler::analytics::Cluster;
use crate::services::community_labels::registry;
use crate::services::node_analytics::{self, SharedNodeAnalytics};
use crate::utils::communities;
use crate::utils::unified_gpu_compute::UnifiedGPUCompute;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusteringStats {
    pub total_clusters: usize,
    pub average_cluster_size: f32,
    pub largest_cluster_size: usize,
    pub smallest_cluster_size: usize,
    pub computation_time_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommunityDetectionStats {
    pub total_communities: usize,
    pub modularity: f32,
    pub average_community_size: f32,
    pub largest_community: usize,
    pub smallest_community: usize,
    pub computation_time_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Community {
    pub id: String,
    pub nodes: Vec<u32>,
    pub internal_edges: usize,
    pub external_edges: usize,
    pub density: f32,
}

#[derive(Clone)]
pub struct ClusteringActor {
    shared_context: Option<Arc<SharedGPUContext>>,

    /// Shared analytics store — populated after clustering so the binary broadcast
    /// path can embed real cluster_id values in V3 wire format (ADR-014 DL4 fix).
    node_analytics: Option<SharedNodeAnalytics>,

    /// The last community run somebody asked for that produced a grouping. An automatic run
    /// repeats it, so a reload does not replace a chosen resolution with the default.
    last_community: Arc<std::sync::Mutex<Option<CommunityDetectionParams>>>,
    /// The settings that found the communities on the wire, if Leiden or Louvain did: the next run
    /// with the same settings starts from these communities. Shared by the clones of the actor.
    last_search: Arc<std::sync::Mutex<LastSearch>>,
    /// One run at a time, of whatever method. A community run lets go of the engine before its
    /// search, so without this runs pile up, and an older one can finish last and take down what a
    /// newer one shows.
    turn: Arc<tokio::sync::Mutex<()>>,
    /// What a community run answers in a test, which has no card to run it on.
    #[cfg(test)]
    canned: Option<CommunityDetectionResult>,
}

impl ClusteringActor {
    pub fn new() -> Self {
        Self {
            shared_context: None,
            node_analytics: None,
            last_community: Arc::default(),
            last_search: Arc::default(),
            turn: Arc::default(),
            #[cfg(test)]
            canned: None,
        }
    }

    /// Canonical single writer (ADR-031 D3) for `node_analytics.cluster_id`.
    ///
    /// Applies the invariant write semantics used everywhere cluster ids are
    /// published: a stale-id reset (every entry's `cluster_id` cleared so nodes
    /// dropped from this run revert to 0), then a masked-key write of 1-based
    /// cluster ids (`0 == unclustered`, invariant I-6). `community_id` is a
    /// distinct field and is never touched here.
    ///
    /// `assignments` are `(graph_node_id, cluster_id_1based)` pairs where
    /// `graph_node_id` has NOT yet been masked — masking with `NODE_ID_MASK`
    /// happens here so it always matches the V3 encoder's masked lookup. A
    /// `cluster_id_1based` of 0 contributes nothing beyond the reset (the node
    /// stays unclustered). Returns the number of nodes assigned a non-zero id.
    fn write_cluster_id_from_assignments(
        &self,
        map: &mut std::collections::HashMap<u32, crate::utils::binary_protocol::NodeAnalytics>,
        assignments: &[(u32, u32)],
    ) -> usize {
        // Single-writer reset: clear stale cluster_id from any prior run.
        for entry in map.values_mut() {
            entry.cluster_id = 0;
        }
        let mut assigned = 0usize;
        for &(graph_node_id, cluster_id_1based) in assignments {
            if cluster_id_1based == 0 {
                continue;
            }
            // Masked key to match the V3 encoder lookup (NODE_ID_MASK); without
            // it every lookup misses and cluster_id silently stays 0.
            let node_id = graph_node_id & crate::utils::binary_protocol::NODE_ID_MASK;
            let entry = map.entry(node_id).or_default();
            entry.cluster_id = cluster_id_1based;
            assigned += 1;
        }
        assigned
    }

    async fn perform_kmeans_clustering(
        &mut self,
        params: KMeansParams,
    ) -> Result<KMeansResult, String> {
        info!(
            "ClusteringActor: Starting K-means clustering with {} clusters",
            params.num_clusters
        );

        let unified_compute_arc = match &self.shared_context {
            Some(ctx) => Arc::clone(&ctx.unified_compute),
            None => {
                return Err("GPU context not initialized".to_string());
            }
        };

        let num_clusters = params.num_clusters;
        let max_iterations = params.max_iterations.unwrap_or(100);
        let tolerance = params.tolerance.unwrap_or(0.001);
        let seed = params.seed.unwrap_or(42);

        // Deadlock hardening: refuse a degenerate request before touching the GPU
        // so the shared `unified_compute` lock is never held across a kernel that
        // would wedge the CUDA stream (see MIN_NODES_FOR_CLUSTERING).
        if num_clusters == 0 {
            return Err("K-means clustering refused: num_clusters must be >= 1".to_string());
        }

        let turn = Arc::clone(&self.turn);
        let _turn = turn.lock().await;

        // Move blocking GPU operations to dedicated blocking thread pool
        // This prevents std::sync::Mutex::lock() from blocking Tokio worker threads
        let blocking_result = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let mut unified_compute = match unified_compute_arc.lock() {
                Ok(guard) => guard,
                Err(poisoned) => {
                    warn!("ClusteringActor: GPU mutex was poisoned, recovering");
                    poisoned.into_inner()
                }
            };

            // Precondition guard (inside the lock, before any kernel launch): a
            // zero/degenerate node set or coincident positions would launch the
            // centroid-init kernel with an invalid grid and wedge the shared
            // stream, deadlocking physics. Refuse cleanly — the guard drops here.
            let (sx, sy, sz) = gpu_position_spread(&unified_compute);
            if let Some(reason) = position_clustering_refusal(unified_compute.num_nodes, sx, sy, sz)
            {
                warn!("ClusteringActor: K-means refused before launch: {}", reason);
                return Err(format!("K-means clustering refused: {}", reason));
            }
            if num_clusters > unified_compute.num_nodes {
                return Err(format!(
                    "K-means clustering refused: num_clusters {} exceeds num_nodes {}",
                    num_clusters, unified_compute.num_nodes
                ));
            }

            let start_time = Instant::now();

            let gpu_result = unified_compute
                .run_kmeans_clustering_with_metrics(num_clusters, max_iterations, tolerance, seed)
                .map_err(|e| {
                    error!("GPU K-means clustering failed: {}", e);
                    format!("K-means clustering failed: {}", e)
                })?;

            // Task #74: K-means is GPU-only (failure above returns Err — no CPU
            // substitute). Record the GPU path on success.
            record_execution(AnalyticsKernel::Kmeans, ExecutionPath::Gpu);

            let computation_time = start_time.elapsed();
            info!(
                "ClusteringActor: K-means clustering completed in {:?}",
                computation_time
            );

            let layout = SlotLayout::download(&mut unified_compute)?;
            let numbering = unified_compute.numbering;
            drop(unified_compute);
            let ranks = rank_by_size(&gpu_result.0);
            let clusters = spatial_clusters(&ranks, &layout, "Cluster");
            let pairs = cluster_id_pairs(&layout.node_ids, &ranks);
            Ok((gpu_result, clusters, pairs, numbering, computation_time))
        })
        .await;

        let (gpu_result, clusters, pairs, numbering, computation_time) = match blocking_result {
            Ok(inner_result) => inner_result?,
            Err(join_err) => return Err(format!("GPU blocking task panicked: {}", join_err)),
        };

        let (assignments, centroids, inertia, actual_iterations, converged) = gpu_result;

        let cluster_sizes: Vec<usize> = clusters.iter().map(|c| c.nodes.len()).collect();
        let avg_cluster_size = if !cluster_sizes.is_empty() {
            cluster_sizes.iter().sum::<usize>() as f32 / cluster_sizes.len() as f32
        } else {
            0.0
        };

        let cluster_stats = ClusteringStats {
            total_clusters: clusters.len(),
            average_cluster_size: avg_cluster_size,
            largest_cluster_size: cluster_sizes.iter().max().copied().unwrap_or(0),
            smallest_cluster_size: cluster_sizes.iter().min().copied().unwrap_or(0),
            computation_time_ms: computation_time.as_millis() as u64,
        };

        // ADR-014 DL4 fix: Populate shared node_analytics with cluster assignments
        // so the V3 binary broadcast path carries real cluster_id values. Routes
        // through the single writer (ADR-031 D3) below.
        if let Some(ref analytics_map) = self.node_analytics {
            node_analytics::publish(analytics_map, numbering, |map| {
                self.write_cluster_id_from_assignments(map, &pairs)
            })?;
            info!(
                "ClusteringActor: Populated node_analytics with cluster assignments for {} nodes",
                assignments.len()
            );
        }

        Ok(KMeansResult {
            cluster_assignments: assignments,
            centroids,
            inertia,
            iterations: actual_iterations,
            clusters,
            stats: cluster_stats,
            converged,
            final_iteration: actual_iterations,
        })
    }

    async fn perform_community_detection(
        &mut self,
        params: CommunityDetectionParams,
        cluster_ids: ClusterIds,
    ) -> Result<CommunityDetectionResult, String> {
        info!(
            "ClusteringActor: Starting {:?} community detection",
            params.algorithm
        );
        #[cfg(test)]
        if let Some(canned) = self.canned.clone() {
            return Ok(canned);
        }

        let unified_compute_arc = match &self.shared_context {
            Some(ctx) => Arc::clone(&ctx.unified_compute),
            None => {
                return Err("GPU context not initialized".to_string());
            }
        };

        let turn = Arc::clone(&self.turn);
        let _turn = turn.lock().await;

        let algorithm = params.algorithm.clone();
        let max_iterations = params.max_iterations.unwrap_or(100);
        let seed = params.seed.unwrap_or(42);
        let resolution = params.resolution.unwrap_or(1.0);
        let search = Search::of(&params.algorithm, resolution);
        let go_on = lock(&self.last_search).leads_to(search);

        // Move blocking GPU operations to dedicated blocking thread pool
        // This prevents std::sync::Mutex::lock() from blocking Tokio worker threads
        let blocking_result = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let graph_now = || {
                let engine = lock(&unified_compute_arc);
                let ids = engine
                    .slot_node_ids()
                    .map_err(|e| format!("Failed to read the node id map: {}", e))?;
                Ok((engine.graph_epoch, ids))
            };
            let run = || {
                let mut unified_compute = lock(&unified_compute_arc);

                // Deadlock hardening: refuse a degenerate node set before any kernel
                // launch. Community detection is edge-based (no position-spread check),
                // but a zero/near-empty graph still launches kernels with an invalid
                // grid and can wedge the shared GPU context.
                if unified_compute.num_nodes < MIN_NODES_FOR_CLUSTERING {
                    warn!(
                    "ClusteringActor: community detection refused before launch: only {} node(s)",
                    unified_compute.num_nodes
                );
                    return Err(format!(
                        "community detection refused: only {} GPU node(s); need >= {}",
                        unified_compute.num_nodes, MIN_NODES_FOR_CLUSTERING
                    ));
                }

                let start_time = Instant::now();

                let labels = match algorithm {
                    CommunityDetectionAlgorithm::LabelPropagation => {
                        let r = unified_compute
                            .run_community_detection_label_propagation(max_iterations, seed)
                            .map_err(|e| {
                                error!("GPU label propagation failed: {}", e);
                                format!("Label propagation failed: {}", e)
                            })?;
                        // Task #74: GPU-only. Record the path on success.
                        record_execution(AnalyticsKernel::LabelPropagation, ExecutionPath::Gpu);
                        Some(r)
                    }
                    CommunityDetectionAlgorithm::Louvain | CommunityDetectionAlgorithm::Leiden => {
                        None
                    }
                };
                let epoch = unified_compute.graph_epoch;
                let numbering = unified_compute.numbering;
                let slot_ids = unified_compute
                    .slot_node_ids()
                    .map_err(|e| format!("Failed to read the node id map: {}", e))?;
                let links = unified_compute
                    .links()
                    .map_err(|e| format!("Failed to read the edges: {}", e))?;
                // The layout goes on from here: Louvain and Leiden need only the copy.
                drop(unified_compute);
                let gpu_result = labels.unwrap_or_else(|| {
                    let leiden = matches!(algorithm, CommunityDetectionAlgorithm::Leiden);
                    let kernel = match leiden {
                        true => AnalyticsKernel::Leiden,
                        false => AnalyticsKernel::Louvain,
                    };
                    let previous = match go_on {
                        true => lock(registry()).last_groups_of(&slot_ids),
                        false => Vec::new(),
                    };
                    let found = communities::detect_near(
                        links.view(),
                        resolution,
                        leiden,
                        max_iterations,
                        &previous,
                    );
                    record_execution(kernel, ExecutionPath::Cpu);
                    let count = found.sizes.len();
                    (
                        found.labels,
                        count,
                        found.modularity,
                        found.rounds,
                        found.sizes,
                        found.converged,
                    )
                });
                let computation_time = start_time.elapsed();
                info!(
                    "ClusteringActor: Community detection completed in {:?}",
                    computation_time
                );
                let ranks = rank_by_size(&gpu_result.0);
                let communities =
                    build_communities(&ranks, &links.offsets, &links.indices, &slot_ids);
                let answer = (
                    gpu_result,
                    ranks,
                    communities,
                    slot_ids.clone(),
                    numbering,
                    computation_time,
                );
                Ok(((epoch, slot_ids), answer))
            };
            for_the_graph_of_now(run, graph_now)
        })
        .await;

        let (gpu_result, ranks, mut communities, slot_ids, numbering, computation_time) =
            match blocking_result {
                Ok(inner_result) => inner_result?,
                Err(join_err) => return Err(format!("GPU blocking task panicked: {}", join_err)),
            };

        let (node_labels, num_communities, modularity, iterations, community_sizes, converged) =
            gpu_result;

        let actual_community_sizes: Vec<usize> =
            communities.iter().map(|c| c.nodes.len()).collect();
        // ADR-031 D1: the detection's own modularity (`utils::communities`), on the links of the
        // original graph, is the one the stats and the gate use.
        let actual_modularity = modularity;

        // ADR-031 D1 modularity gate: a partition below Q=0.3 has no meaningful
        // community structure (it is statistical noise). Reject it and leave the last
        // accepted partition in place rather than publishing a spurious one. The
        // GPU-returned `modularity` is computed on the ORIGINAL graph with the final
        // labels and is authoritative.
        //
        // ADR-031 D3: community detection is the single writer of community_id only.
        // cluster_id is a distinct field (invariant I-6) owned by K-means/DBSCAN; a community
        // run that a person asked for clears it when accepted, because the client colours by
        // cluster_id where it is set and would keep showing the older grouping.
        let node_ids: Vec<u32> = slot_ids
            .iter()
            .map(|id| id & crate::utils::binary_protocol::NODE_ID_MASK)
            .collect();
        // Each community goes on the wire under its stable id, so that a client that colours by
        // the number alone, as the headset does, keeps its colours. Worked out before the
        // analytics are locked, so that the position broadcast does not wait for it.
        let numbers = match modularity >= MODULARITY_GATE {
            true => stable_numbers(&node_ids, &ranks),
            false => HashMap::new(),
        };
        let labels = labels_on_the_wire(&ranks, &numbers);
        // ADR-2206: the registry records the run as the wire now carries it, so communities keep
        // a stable identity and clients can tell runs apart. A rejected run leaves the wire, and
        // so the generation, as they were.
        let record = |published: Option<Vec<(u32, u32)>>| {
            let mut registry = lock(registry());
            let accepted = published.is_some();
            if let Some(published) = published {
                let ids = published.iter().map(|&(_, id)| (id, u64::from(id)));
                let ids = ids.filter(|&(id, _)| id > 0).collect();
                registry.publish(&published, ids);
            }
            registry.record_run(community_run(
                &params.algorithm,
                resolution,
                modularity,
                accepted,
                &ranks,
            ));
        };
        let accepted = match self.node_analytics {
            Some(ref table) => node_analytics::publish(table, numbering, |map| {
                let accepted =
                    apply_modularity_gate(map, &node_ids, &labels, modularity, cluster_ids);
                record(accepted.then(|| {
                    node_ids
                        .iter()
                        .map(|&id| (id, map.get(&id).map_or(0, |a| a.community_id)))
                        .collect()
                }));
                accepted
            })?,
            None => {
                record(None);
                false
            }
        };
        lock(&self.last_search).finished(search, accepted);
        if accepted {
            for (rank, community) in communities.iter_mut().enumerate() {
                if let Some(number) = numbers.get(&(rank as i32)) {
                    community.id = number.to_string();
                }
            }
            info!(
                "ClusteringActor: Populated node_analytics with community assignments for {} nodes (modularity {:.4})",
                node_labels.len(), modularity
            );
        } else {
            info!(
                "ClusteringActor: community partition rejected (modularity {:.4} < {:.2}); \
                 the last accepted partition stays",
                modularity, MODULARITY_GATE
            );
        }

        let stats = CommunityDetectionStats {
            total_communities: communities.len(),
            modularity: actual_modularity,
            average_community_size: if !actual_community_sizes.is_empty() {
                actual_community_sizes.iter().sum::<usize>() as f32
                    / actual_community_sizes.len() as f32
            } else {
                0.0
            },
            largest_community: actual_community_sizes.iter().max().copied().unwrap_or(0),
            smallest_community: actual_community_sizes.iter().min().copied().unwrap_or(0),
            computation_time_ms: computation_time.as_millis() as u64,
        };

        Ok(CommunityDetectionResult {
            node_labels,
            num_communities,
            modularity,
            iterations,
            community_sizes,
            converged,
            communities,
            stats,
            algorithm: params.algorithm,
        })
    }

    /// Run standalone DBSCAN clustering on the GPU.
    async fn perform_dbscan_clustering(
        &mut self,
        params: DBSCANParams,
    ) -> Result<DBSCANResult, String> {
        info!(
            "ClusteringActor: Starting DBSCAN clustering with epsilon={}, min_points={}",
            params.epsilon, params.min_points
        );

        let unified_compute_arc = match &self.shared_context {
            Some(ctx) => Arc::clone(&ctx.unified_compute),
            None => {
                return Err("GPU context not initialized".to_string());
            }
        };

        let epsilon = params.epsilon;
        let min_points = params.min_points;

        // Deadlock hardening: reject pathological params before any GPU access so
        // the shared `unified_compute` lock is never held across a wedged kernel.
        if !(epsilon.is_finite() && epsilon > 0.0) {
            return Err(format!(
                "DBSCAN clustering refused: epsilon must be finite and > 0 (got {})",
                epsilon
            ));
        }
        if min_points == 0 {
            return Err("DBSCAN clustering refused: min_points must be >= 1".to_string());
        }

        let turn = Arc::clone(&self.turn);
        let _turn = turn.lock().await;

        // Move blocking GPU operations to dedicated blocking thread pool
        let blocking_result = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let mut unified_compute = match unified_compute_arc.lock() {
                Ok(guard) => guard,
                Err(poisoned) => {
                    warn!("ClusteringActor: GPU mutex was poisoned, recovering");
                    poisoned.into_inner()
                }
            };

            // Precondition guard (inside the lock, before launch): refuse a
            // zero/degenerate node set or coincident positions that would wedge
            // the neighbour-scan kernel and deadlock the shared GPU context.
            let (sx, sy, sz) = gpu_position_spread(&unified_compute);
            if let Some(reason) = position_clustering_refusal(unified_compute.num_nodes, sx, sy, sz)
            {
                warn!("ClusteringActor: DBSCAN refused before launch: {}", reason);
                return Err(format!("DBSCAN clustering refused: {}", reason));
            }

            let start_time = Instant::now();

            let labels = unified_compute
                .run_dbscan_clustering(epsilon, min_points as i32)
                .map_err(|e| {
                    error!("GPU DBSCAN clustering failed: {}", e);
                    format!("DBSCAN clustering failed: {}", e)
                })?;

            // Task #74: DBSCAN is GPU-only (failure above returns Err). Record the path.
            record_execution(AnalyticsKernel::Dbscan, ExecutionPath::Gpu);

            let computation_time = start_time.elapsed();
            info!(
                "ClusteringActor: DBSCAN clustering completed in {:?}",
                computation_time
            );

            let layout = SlotLayout::download(&mut unified_compute)?;
            let numbering = unified_compute.numbering;
            drop(unified_compute);
            // The engine's labels are 1-based with 0 == noise (ADR-031 I-6).
            let zero_based: Vec<i32> = labels.iter().map(|&l| l - 1).collect();
            let ranks = rank_by_size(&zero_based);
            let clusters = spatial_clusters(&ranks, &layout, "DBSCAN Cluster");
            let pairs = cluster_id_pairs(&layout.node_ids, &ranks);
            Ok((labels, clusters, pairs, numbering, computation_time))
        })
        .await;

        let (labels, clusters, pairs, numbering, computation_time) = match blocking_result {
            Ok(inner_result) => inner_result?,
            Err(join_err) => return Err(format!("GPU blocking task panicked: {}", join_err)),
        };

        let num_noise = labels.iter().filter(|&&l| l <= 0).count();
        let num_clusters = clusters.len();
        let cluster_sizes: Vec<usize> = clusters.iter().map(|c| c.nodes.len()).collect();

        // Populate shared node_analytics with DBSCAN cluster assignments through
        // the single writer (ADR-031 D3); noise keeps the default 0. A run that found
        // nothing leaves the grouping on screen alone, as a rejected community run does.
        if let Some(ref analytics_map) = self.node_analytics {
            if num_clusters == 0 {
                info!("ClusteringActor: DBSCAN found no clusters; the previous grouping stays");
            } else {
                node_analytics::publish(analytics_map, numbering, |map| {
                    self.write_cluster_id_from_assignments(map, &pairs)
                })?;
                info!(
                    "ClusteringActor: Populated node_analytics with DBSCAN cluster assignments for {} nodes",
                    labels.len() - num_noise
                );
            }
        }

        let stats = DBSCANStats {
            total_nodes: labels.len(),
            num_clusters,
            num_noise_points: num_noise,
            largest_cluster_size: cluster_sizes.iter().max().copied().unwrap_or(0),
            smallest_cluster_size: cluster_sizes.iter().min().copied().unwrap_or(0),
            average_cluster_size: if !cluster_sizes.is_empty() {
                cluster_sizes.iter().sum::<usize>() as f32 / cluster_sizes.len() as f32
            } else {
                0.0
            },
            computation_time_ms: computation_time.as_millis() as u64,
        };

        Ok(DBSCANResult {
            labels,
            num_clusters,
            num_noise_points: num_noise,
            clusters,
            stats,
        })
    }
}

impl Default for ClusteringActor {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for ClusteringActor {
    type Context = Context<Self>;

    fn started(&mut self, _ctx: &mut Self::Context) {
        info!("Clustering Actor started");
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        info!("Clustering Actor stopped");
    }
}

// === Message Handlers ===

impl Handler<SetSharedGPUContext> for ClusteringActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: SetSharedGPUContext, _ctx: &mut Self::Context) -> Self::Result {
        info!("ClusteringActor: Received SharedGPUContext from ResourceActor");
        self.shared_context = Some(msg.context);
        info!("ClusteringActor: SharedGPUContext stored successfully");
        Ok(())
    }
}

impl Handler<RunKMeans> for ClusteringActor {
    type Result = actix::ResponseFuture<Result<KMeansResult, String>>;

    fn handle(&mut self, msg: RunKMeans, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "ClusteringActor: Received RunKMeans request with {} clusters",
            msg.params.num_clusters
        );

        let mut actor_clone = self.clone();

        Box::pin(async move { actor_clone.perform_kmeans_clustering(msg.params).await })
    }
}

impl Handler<RunCommunityDetection> for ClusteringActor {
    type Result = actix::ResponseFuture<Result<CommunityDetectionResult, String>>;

    fn handle(&mut self, msg: RunCommunityDetection, _ctx: &mut Self::Context) -> Self::Result {
        info!("ClusteringActor: Received RunCommunityDetection request");

        let mut actor_clone = self.clone();

        Box::pin(async move {
            let chosen = msg.params.clone();
            let result = actor_clone
                .perform_community_detection(msg.params, ClusterIds::Clear)
                .await?;
            remember_choice(&actor_clone.last_community, chosen, result.modularity);
            Ok(result)
        })
    }
}

impl Handler<RunDBSCAN> for ClusteringActor {
    type Result = actix::ResponseFuture<Result<DBSCANResult, String>>;

    fn handle(&mut self, msg: RunDBSCAN, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "ClusteringActor: Received RunDBSCAN request (epsilon={}, min_points={})",
            msg.params.epsilon, msg.params.min_points
        );

        let mut actor_clone = self.clone();

        Box::pin(async move { actor_clone.perform_dbscan_clustering(msg.params).await })
    }
}

impl Handler<SetNodeAnalytics> for ClusteringActor {
    type Result = ();

    fn handle(&mut self, msg: SetNodeAnalytics, _ctx: &mut Self::Context) {
        info!("ClusteringActor: Received shared node_analytics map");
        self.node_analytics = Some(msg.node_analytics);
    }
}

impl Handler<UpdateGPUGraphData> for ClusteringActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateGPUGraphData, _ctx: &mut Self::Context) -> Self::Result {
        let num_nodes = msg.graph.nodes.len() as u32;
        let num_edges = msg.graph.edges.len() as u32;
        info!(
            "ClusteringActor: UpdateGPUGraphData received — {} nodes, {} edges",
            num_nodes, num_edges
        );
        Ok(())
    }
}

impl Handler<PerformGPUClustering> for ClusteringActor {
    type Result = actix::ResponseFuture<
        Result<Vec<crate::handlers::api_handler::analytics::Cluster>, String>,
    >;

    fn handle(&mut self, msg: PerformGPUClustering, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "ClusteringActor: Received PerformGPUClustering request with method: {}",
            msg.method
        );

        let mut actor_clone = self.clone();

        Box::pin(async move {
            let plan = plan_run(&msg)?;
            match repeat_last_choice(plan, msg.automatic, &actor_clone.last_community) {
                RunPlan::Dbscan(params) => {
                    let (epsilon, min_points) = (params.epsilon, params.min_points);
                    let result = actor_clone.perform_dbscan_clustering(params).await?;
                    if result.clusters.is_empty() {
                        return Err(format!(
                            "DBSCAN found no groups among {} nodes with eps {epsilon} and min \
                             points {min_points}. The previous grouping is unchanged; try a \
                             larger eps or fewer min points",
                            result.stats.total_nodes
                        ));
                    }
                    Ok(result.clusters)
                }
                RunPlan::Community(params, cluster_ids) => {
                    let chosen = params.clone();
                    let result = actor_clone
                        .perform_community_detection(params, cluster_ids)
                        .await?;
                    if result.modularity < MODULARITY_GATE {
                        return Err(rejected_run(result.modularity));
                    }
                    if !msg.automatic {
                        remember_choice(&actor_clone.last_community, chosen, result.modularity);
                    }
                    // Convert communities to Cluster format
                    Ok(result
                        .communities
                        .into_iter()
                        .map(|c| crate::handlers::api_handler::analytics::Cluster {
                            id: c.id.clone(),
                            label: format!("Community {}", c.id),
                            node_count: c.nodes.len() as u32,
                            coherence: c.density,
                            color: format!(
                                "#{:02X}{:02X}{:02X}",
                                (c.id.parse::<usize>().unwrap_or(0) * 50 % 255) as u8,
                                (c.id.parse::<usize>().unwrap_or(0) * 100 % 255) as u8,
                                (c.id.parse::<usize>().unwrap_or(0) * 150 % 255) as u8
                            ),
                            keywords: vec![format!("community-{}", c.id)],
                            centroid: None,
                            nodes: c.nodes,
                        })
                        .collect())
                }
                RunPlan::KMeans(params) => {
                    let result = actor_clone.perform_kmeans_clustering(params).await?;
                    Ok(result.clusters)
                }
            }
        })
    }
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The answer of `run`, which works on a copy of the graph while the layout goes on, if the graph it
/// was read from is still there; else of another run. A node's number may belong to another node
/// by then, so an answer from an older graph is never published.
fn for_the_graph_of_now<G: PartialEq, T>(
    mut run: impl FnMut() -> Result<(G, T), String>,
    mut now: impl FnMut() -> Result<G, String>,
) -> Result<T, String> {
    for _ in 0..3 {
        let (graph, answer) = run()?;
        if now()? == graph {
            return Ok(answer);
        }
        info!("ClusteringActor: the graph changed during a community run; running again");
    }
    Err(
        "The graph kept changing while its communities were searched. The previous grouping is \
         unchanged; try again in a moment"
            .to_string(),
    )
}

/// An automatic run takes the method and parameters of the last community run somebody chose.
/// A chosen run, or an automatic one with nothing to repeat, is what it says.
fn repeat_last_choice(
    plan: RunPlan,
    automatic: bool,
    last: &std::sync::Mutex<Option<CommunityDetectionParams>>,
) -> RunPlan {
    match (plan, lock(last).as_ref()) {
        (RunPlan::Community(_, ids), Some(chosen)) if automatic => {
            RunPlan::Community(chosen.clone(), ids)
        }
        (plan, _) => plan,
    }
}

/// Keep a community run somebody chose, by either route, for the next load (ADR-2244). One that
/// found no clear grouping changed nothing on screen and is not kept.
fn remember_choice(
    last: &std::sync::Mutex<Option<CommunityDetectionParams>>,
    chosen: CommunityDetectionParams,
    modularity: f32,
) {
    if modularity >= MODULARITY_GATE {
        *lock(last) = Some(chosen);
    }
}

/// How a run that found no clear grouping begins its error. The run itself worked, so nothing
/// is gained by trying it again.
pub(crate) const NO_CLEAR_COMMUNITIES: &str = "No clear communities";

/// Why a finished community run changed nothing on screen.
fn rejected_run(modularity: f32) -> String {
    format!(
        "{NO_CLEAR_COMMUNITIES}: modularity {modularity:.3} is below {MODULARITY_GATE:.2}. \
         The previous grouping is unchanged"
    )
}

/// The kernel family a request runs, with its parameters.
#[derive(Debug)]
enum RunPlan {
    KMeans(KMeansParams),
    Dbscan(DBSCANParams),
    Community(CommunityDetectionParams, ClusterIds),
}

/// Decide what `msg` runs. Uses the same name mapping the route reports, so the reply cannot
/// name a method that did not run.
fn plan_run(msg: &PerformGPUClustering) -> Result<RunPlan, String> {
    let p = &msg.params;
    let seed = p.seed.map(|s| s as u32);
    let community = |algorithm| {
        RunPlan::Community(
            CommunityDetectionParams {
                algorithm,
                max_iterations: p.max_iterations,
                convergence_tolerance: p.convergence_threshold,
                synchronous: None,
                seed,
                resolution: p.resolution,
            },
            if msg.automatic {
                ClusterIds::Keep
            } else {
                ClusterIds::Clear
            },
        )
    };
    match crate::handlers::api_handler::analytics::clustering::effective_method(&msg.method) {
        // Leiden also drives the Community Cohesion force, so at equal settings the colours
        // match the layout's grouping. Louvain is the unrefined variant, for comparison.
        Some("leiden") => Ok(community(CommunityDetectionAlgorithm::Leiden)),
        Some("louvain") => Ok(community(CommunityDetectionAlgorithm::Louvain)),
        Some("dbscan") => Ok(RunPlan::Dbscan(DBSCANParams {
            epsilon: p.eps.unwrap_or(0.5),
            min_points: p.min_samples.unwrap_or(5),
        })),
        Some("kmeans") => Ok(RunPlan::KMeans(KMeansParams {
            num_clusters: p.num_clusters.unwrap_or(8) as usize,
            max_iterations: p.max_iterations,
            tolerance: p.convergence_threshold,
            seed,
        })),
        _ => Err(format!("Unsupported clustering method: {}", msg.method)),
    }
}

/// Positions and graph node ids by buffer slot, downloaded once per run.
struct SlotLayout {
    x: Vec<f32>,
    y: Vec<f32>,
    z: Vec<f32>,
    node_ids: Vec<u32>,
}

impl SlotLayout {
    fn download(uc: &mut UnifiedGPUCompute) -> Result<Self, String> {
        let (x, y, z) = uc
            .get_node_positions()
            .map_err(|e| format!("Failed to read node positions: {e}"))?;
        Ok(Self {
            x,
            y,
            z,
            node_ids: uc
                .slot_node_ids()
                .map_err(|e| format!("Failed to read the node id map: {e}"))?,
        })
    }

    fn at(&self, slot: usize) -> [f64; 3] {
        [
            self.x[slot] as f64,
            self.y[slot] as f64,
            self.z[slot] as f64,
        ]
    }
}

/// Size word and a tag from the first member, as the API has always reported them.
fn cluster_keywords(nodes: &[u32]) -> Vec<String> {
    let size = match nodes.len() {
        0 => return vec!["empty".to_string()],
        1 => "singleton",
        2..=5 => "small",
        6..=20 => "medium",
        _ => "large",
    };
    vec![size.to_string(), format!("cluster-{}", nodes[0] % 10)]
}

fn numbered_colour(n: usize) -> String {
    format!(
        "#{:02X}{:02X}{:02X}",
        (n * 50 % 255) as u8,
        (n * 100 % 255) as u8,
        (n * 150 % 255) as u8
    )
}

/// `labels` renumbered `0..` from the largest group to the smallest, ties by first member, with
/// `-1` for a node in no group. A cluster's rank + 1 is the one number it is known by: on the wire
/// (where 0 means "none"), in its reply label and in its position in the reply. A community
/// goes by its stable id instead (`stable_numbers`).
fn rank_by_size(labels: &[i32]) -> Vec<i32> {
    let mut groups: BTreeMap<i32, (usize, usize)> = BTreeMap::new();
    for (slot, &label) in labels.iter().enumerate() {
        if label >= 0 {
            groups.entry(label).or_insert((0, slot)).0 += 1;
        }
    }
    let mut order: Vec<(i32, (usize, usize))> = groups.into_iter().collect();
    order.sort_by_key(|&(_, (size, first))| (std::cmp::Reverse(size), first));
    let rank: BTreeMap<i32, i32> = order
        .into_iter()
        .enumerate()
        .map(|(rank, (label, _))| (label, rank as i32))
        .collect();
    labels
        .iter()
        .map(|label| rank.get(label).copied().unwrap_or(-1))
        .collect()
}

/// `(graph node id, cluster_id)` for the wire from one rank per slot; 0 = in no cluster.
fn cluster_id_pairs(node_ids: &[u32], ranks: &[i32]) -> Vec<(u32, u32)> {
    node_ids
        .iter()
        .zip(ranks)
        .map(|(&id, &rank)| (id, (rank + 1).max(0) as u32))
        .collect()
}

/// The stable id of each community, by rank (`StableRegistry::assign`).
fn stable_numbers(node_ids: &[u32], ranks: &[i32]) -> HashMap<i32, u32> {
    let pairs = cluster_id_pairs(node_ids, ranks);
    lock(registry())
        .assign(&pairs)
        .into_iter()
        .map(|(community, stable)| (community as i32 - 1, stable as u32))
        .collect()
}

/// What the analytics table gets for each slot, counted from 0: the stable id of its community and
/// not its rank, which changes with the sizes. -1 is in no community.
fn labels_on_the_wire(ranks: &[i32], numbers: &HashMap<i32, u32>) -> Vec<i32> {
    ranks
        .iter()
        .map(|rank| numbers.get(rank).map_or(-1, |&number| number as i32 - 1))
        .collect()
}

/// The search that found the communities on the wire; `None` inside if no search did that can be
/// gone on from.
#[derive(Debug, Default)]
struct LastSearch(Option<Search>);

impl LastSearch {
    /// Whether a new search starts from the communities on the wire. Those of another method or
    /// resolution would hold it to groups it does not look for.
    fn leads_to(&self, search: Option<Search>) -> bool {
        search.is_some() && self.0 == search
    }

    /// A rejected run leaves the communities on the wire as they were, and so this.
    fn finished(&mut self, search: Option<Search>, accepted: bool) {
        if accepted {
            self.0 = search;
        }
    }
}

/// The settings of a community search that can start from the communities of an earlier one.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Search {
    leiden: bool,
    resolution: f32,
}

impl Search {
    /// `None` for label propagation, which takes no start.
    fn of(algorithm: &CommunityDetectionAlgorithm, resolution: f32) -> Option<Self> {
        let leiden = match algorithm {
            CommunityDetectionAlgorithm::Leiden => true,
            CommunityDetectionAlgorithm::Louvain => false,
            CommunityDetectionAlgorithm::LabelPropagation => return None,
        };
        Some(Self { leiden, resolution })
    }
}

/// The record of a finished community run, for `lastRun` on the labels endpoint.
fn community_run(
    algorithm: &CommunityDetectionAlgorithm,
    resolution: f32,
    modularity: f32,
    accepted: bool,
    ranks: &[i32],
) -> crate::services::community_labels::CommunityRun {
    let (algorithm, resolution, execution_path) = match algorithm {
        CommunityDetectionAlgorithm::Leiden => ("leiden", Some(resolution), ExecutionPath::Cpu),
        CommunityDetectionAlgorithm::Louvain => ("louvain", Some(resolution), ExecutionPath::Cpu),
        CommunityDetectionAlgorithm::LabelPropagation => {
            ("label_propagation", None, ExecutionPath::Gpu)
        }
    };
    crate::services::community_labels::CommunityRun {
        algorithm,
        resolution,
        modularity: Some(modularity),
        accepted,
        community_count: Some(ranks.iter().max().map_or(0, |&top| (top + 1) as usize)),
        unassigned_count: Some(ranks.iter().filter(|&&rank| rank < 0).count()),
        computed_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        execution_path,
    }
}

/// Position-based clusters from one rank per slot (`< 0` = none). Linear in the node count.
///
/// Coherence is `1 / (1 + mean distance to the centroid)` in [0.1, 1]: near 1 for a tight
/// cluster. A NaN position scores the floor.
fn spatial_clusters(ranks: &[i32], layout: &SlotLayout, name: &str) -> Vec<Cluster> {
    let mut members: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    for (slot, &rank) in ranks.iter().enumerate() {
        if rank >= 0 {
            members.entry(rank).or_default().push(slot);
        }
    }
    members
        .into_iter()
        .map(|(rank, slots)| {
            let rank = rank as usize;
            let count = slots.len() as f64;
            let mut centroid = [0.0f64; 3];
            for &slot in &slots {
                for (sum, v) in centroid.iter_mut().zip(layout.at(slot)) {
                    *sum += v / count;
                }
            }
            let spread = slots
                .iter()
                .map(|&slot| {
                    let p = layout.at(slot);
                    (0..3)
                        .map(|a| (p[a] - centroid[a]).powi(2))
                        .sum::<f64>()
                        .sqrt()
                })
                .sum::<f64>()
                / count;
            let coherence = 1.0 / (1.0 + spread);
            let nodes: Vec<u32> = slots.iter().map(|&s| layout.node_ids[s]).collect();
            Cluster {
                id: Uuid::new_v4().to_string(),
                label: format!("{name} {}", rank + 1),
                node_count: nodes.len() as u32,
                coherence: if coherence.is_nan() {
                    0.1
                } else {
                    coherence.clamp(0.1, 1.0) as f32
                },
                color: numbered_colour(rank),
                keywords: cluster_keywords(&nodes),
                centroid: Some(centroid.map(|v| v as f32)),
                nodes,
            }
        })
        .collect()
}

/// Communities from one rank per slot, with internal and external edge counts taken in a single
/// pass over the CSR.
fn build_communities(
    ranks: &[i32],
    offsets: &[i32],
    indices: &[i32],
    node_ids: &[u32],
) -> Vec<Community> {
    #[derive(Default)]
    struct Tally {
        nodes: Vec<u32>,
        internal_ends: usize,
        external: usize,
    }
    let mut tallies: BTreeMap<i32, Tally> = BTreeMap::new();
    for (slot, &rank) in ranks.iter().enumerate() {
        if rank < 0 {
            continue;
        }
        let tally = tallies.entry(rank).or_default();
        tally.nodes.push(node_ids[slot]);
        let row = offsets[slot] as usize..offsets[slot + 1] as usize;
        for &neighbour in &indices[row] {
            if ranks[neighbour as usize] == rank {
                tally.internal_ends += 1;
            } else {
                tally.external += 1;
            }
        }
    }
    tallies
        .into_iter()
        .map(|(rank, t)| {
            let n = t.nodes.len();
            // Both ends of an internal edge are in the community, so it was seen twice.
            let internal_edges = t.internal_ends / 2;
            Community {
                id: (rank + 1).to_string(),
                internal_edges,
                external_edges: t.external,
                density: if n < 2 {
                    1.0
                } else {
                    (internal_edges as f32 / (n * (n - 1) / 2) as f32).min(1.0)
                },
                nodes: t.nodes,
            }
        })
        .collect()
}

/// ADR-031 D1: a partition whose Newman modularity is below this threshold has no
/// meaningful community structure (it is statistical noise), so it is rejected and
/// the last accepted partition stays. Strict `<`, so exactly 0.30 accepts.
pub(crate) const MODULARITY_GATE: f32 = 0.3;

/// Minimum GPU node count below which any clustering run is refused outright.
/// Below this the centroid-init / neighbour-scan kernels launch with a zero or
/// negative grid and read past valid buffer extents — an illegal access that
/// wedges the shared CUDA stream. Because clustering holds the shared
/// `unified_compute` mutex across the kernel, a wedged stream never releases the
/// lock and the physics step (which shares that context) deadlocks system-wide.
/// Refusing degenerate input BEFORE launch lets the lock drop cleanly instead.
pub(crate) const MIN_NODES_FOR_CLUSTERING: usize = 3;

/// Largest per-axis position spread (max − min, world units) still treated as
/// "no spread". When all three axes are below this, the nodes are effectively
/// coincident (the pre-warmup / un-laid-out state where every node sits at the
/// origin) and distance-based clustering is meaningless — k-means centroid init
/// can spin selecting coincident seeds. Refused as a degenerate run.
pub(crate) const MIN_POSITION_SPREAD: f32 = 1e-3;

/// Pure precondition check for position-based GPU clustering (k-means / DBSCAN).
/// Returns `Some(reason)` when the run must be refused BEFORE any kernel launch
/// (so the shared `unified_compute` lock releases cleanly rather than being held
/// across a kernel that never returns), or `None` when the input is safe to run.
/// Pure over its scalar inputs so it is unit-testable without a GPU.
pub(crate) fn position_clustering_refusal(
    num_nodes: usize,
    spread_x: f32,
    spread_y: f32,
    spread_z: f32,
) -> Option<String> {
    if num_nodes < MIN_NODES_FOR_CLUSTERING {
        return Some(format!(
            "only {} GPU node(s); need >= {}",
            num_nodes, MIN_NODES_FOR_CLUSTERING
        ));
    }
    if spread_x < MIN_POSITION_SPREAD
        && spread_y < MIN_POSITION_SPREAD
        && spread_z < MIN_POSITION_SPREAD
    {
        return Some(format!(
            "node positions are coincident (spread {:.2e}/{:.2e}/{:.2e} < {:.0e}); \
             layout has not warmed up",
            spread_x, spread_y, spread_z, MIN_POSITION_SPREAD
        ));
    }
    None
}

/// Download the GPU position buffers and return per-axis spread (max − min),
/// ignoring non-finite entries. A cheap, occasional device→host copy used by the
/// precondition guard before launching a position-based kernel. On any copy
/// failure an axis contributes 0.0 spread, which conservatively triggers the
/// coincident-positions refusal rather than risking a degenerate launch.
fn gpu_position_spread(
    uc: &crate::utils::unified_gpu_compute::UnifiedGPUCompute,
) -> (f32, f32, f32) {
    use cust::memory::CopyDestination;
    let n = uc.num_nodes;
    if n == 0 {
        return (0.0, 0.0, 0.0);
    }
    // The device→host `copy_to` below requires the CUDA context to be CURRENT on
    // this thread. The guard runs inside `spawn_blocking`, where a fresh tokio
    // worker thread does NOT inherit the primary context — so without this the
    // copies fail and every axis reads 0.0, producing a FALSE coincident-positions
    // refusal even when the GPU holds a valid spread layout. Retaining + making the
    // primary context current (mirrors `get_node_positions`, execution.rs:836) is
    // what makes the read observe real positions. Hold it for the copies' lifetime.
    let _thread_context = match cust::context::Context::new(uc.device) {
        Ok(ctx) => ctx,
        Err(e) => {
            log::warn!(
                "gpu_position_spread: failed to set CUDA context ({e}); treating as coincident"
            );
            return (0.0, 0.0, 0.0);
        }
    };
    let axis_spread = |host: &[f32]| -> f32 {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &v in host {
            if v.is_finite() {
                if v < lo {
                    lo = v;
                }
                if v > hi {
                    hi = v;
                }
            }
        }
        if lo.is_finite() && hi.is_finite() {
            hi - lo
        } else {
            0.0
        }
    };
    let read = |buf: &cust::memory::DeviceBuffer<f32>| -> f32 {
        let blen = buf.len();
        if blen == 0 {
            return 0.0;
        }
        let mut host = vec![0f32; blen];
        if buf.copy_to(&mut host).is_err() {
            return 0.0;
        }
        host.truncate(n);
        axis_spread(&host)
    };
    (read(&uc.pos_in_x), read(&uc.pos_in_y), read(&uc.pos_in_z))
}

/// What an accepted community run does to the K-means or DBSCAN grouping already on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClusterIds {
    /// Someone asked for communities, so they replace what was shown.
    Clear,
    /// The timed background pass must not take down a grouping someone chose.
    Keep,
}

/// The effect of a finished community run on the analytics map (ADR-031 D1 + D3). A partition
/// with `modularity < MODULARITY_GATE` is rejected and changes nothing, so the last accepted
/// grouping stays on screen. An accepted one replaces every `community_id`, with node
/// `node_ids[i]` getting `labels[i] + 1`, and treats the older grouping in `cluster_id` as
/// `cluster_ids` says.
/// Returns whether the partition was accepted.
///
/// Labels count from 0 and the wire reserves 0 for "in no community", hence the `+ 1`; a
/// negative label stays 0. `node_ids` are graph ids masked with `NODE_ID_MASK`, aligned with
/// `labels` by index.
pub(crate) fn apply_modularity_gate(
    map: &mut std::collections::HashMap<u32, crate::utils::binary_protocol::NodeAnalytics>,
    node_ids: &[u32],
    labels: &[i32],
    modularity: f32,
    cluster_ids: ClusterIds,
) -> bool {
    if modularity < MODULARITY_GATE {
        return false;
    }
    for entry in map.values_mut() {
        entry.community_id = 0;
        if cluster_ids == ClusterIds::Clear {
            entry.cluster_id = 0;
        }
    }
    for (&node_id, &label) in node_ids.iter().zip(labels.iter()) {
        map.entry(node_id).or_default().community_id = (label + 1).max(0) as u32;
    }
    true
}

#[cfg(test)]
mod gate_tests {
    use super::{apply_modularity_gate, ClusterIds, MODULARITY_GATE};
    use crate::utils::binary_protocol::NodeAnalytics;
    use std::collections::HashMap;

    fn map_with(ids: &[u32]) -> HashMap<u32, NodeAnalytics> {
        let mut m = HashMap::new();
        for &id in ids {
            // Seed a stale non-zero community_id to prove the reset path runs.
            let e = NodeAnalytics {
                community_id: 999,
                ..Default::default()
            };
            m.insert(id, e);
        }
        m
    }

    #[test]
    fn accepts_at_or_above_gate_and_populates() {
        let mut m = map_with(&[10, 20, 30]);
        let accepted = apply_modularity_gate(
            &mut m,
            &[10, 20, 30],
            &[1, 1, 2],
            MODULARITY_GATE,
            ClusterIds::Clear,
        );
        assert!(accepted);
        assert_eq!(m[&10].community_id, 2);
        assert_eq!(m[&20].community_id, 2);
        assert_eq!(m[&30].community_id, 3);
    }

    #[test]
    fn rejects_below_gate_and_keeps_the_last_accepted_run() {
        let mut m = map_with(&[10, 20, 30]);
        for e in m.values_mut() {
            e.cluster_id = 4;
        }
        let accepted =
            apply_modularity_gate(&mut m, &[10, 20, 30], &[1, 1, 2], 0.2999, ClusterIds::Clear);
        assert!(!accepted);
        assert!(m
            .values()
            .all(|e| e.community_id == 999 && e.cluster_id == 4));
    }

    #[test]
    fn boundary_exactly_at_gate_accepts() {
        // Strict `<` means Q == 0.30 is accepted, not rejected.
        let mut m = map_with(&[7]);
        assert!(apply_modularity_gate(
            &mut m,
            &[7],
            &[3],
            0.30,
            ClusterIds::Clear
        ));
        assert_eq!(m[&7].community_id, 4);
    }

    #[test]
    fn negative_label_maps_to_zero() {
        let mut m = map_with(&[1, 2]);
        assert!(apply_modularity_gate(
            &mut m,
            &[1, 2],
            &[-1, 4],
            0.5,
            ClusterIds::Clear
        ));
        assert_eq!(m[&1].community_id, 0);
        assert_eq!(m[&2].community_id, 5);
    }

    #[test]
    fn populates_entries_absent_from_prior_map() {
        // node_ids not previously present must be inserted (or_default).
        let mut m: HashMap<u32, NodeAnalytics> = HashMap::new();
        assert!(apply_modularity_gate(
            &mut m,
            &[100, 200],
            &[5, 6],
            0.4,
            ClusterIds::Clear
        ));
        assert_eq!(m[&100].community_id, 6);
        assert_eq!(m[&200].community_id, 7);
    }
}

#[cfg(test)]
mod numbering_tests {
    use super::*;
    use crate::utils::binary_protocol::NodeAnalytics;

    #[test]
    fn the_first_community_is_one_never_the_unassigned_zero() {
        let mut map = std::collections::HashMap::new();
        assert!(apply_modularity_gate(
            &mut map,
            &[10, 11, 20, 21],
            &[0, 0, 1, 1],
            0.5,
            ClusterIds::Clear
        ));
        let ids: Vec<u32> = [10, 11, 20, 21]
            .iter()
            .map(|id| map[id].community_id)
            .collect();
        assert_eq!(ids, vec![1, 1, 2, 2]);
    }

    #[test]
    fn an_accepted_community_run_clears_the_older_cluster_ids() {
        let mut map = std::collections::HashMap::from([(
            10,
            NodeAnalytics {
                cluster_id: 7,
                ..Default::default()
            },
        )]);
        assert!(apply_modularity_gate(
            &mut map,
            &[10, 11],
            &[0, 0],
            0.5,
            ClusterIds::Clear
        ));
        assert!(map.values().all(|e| e.cluster_id == 0));
    }

    #[test]
    fn the_background_pass_leaves_a_chosen_grouping_on_screen() {
        let mut map = std::collections::HashMap::from([(
            10,
            NodeAnalytics {
                cluster_id: 7,
                ..Default::default()
            },
        )]);
        assert!(apply_modularity_gate(
            &mut map,
            &[10],
            &[0],
            0.5,
            ClusterIds::Keep
        ));
        assert_eq!((map[&10].cluster_id, map[&10].community_id), (7, 1));
    }

    fn request(method: &str, params: serde_json::Value, automatic: bool) -> PerformGPUClustering {
        PerformGPUClustering {
            method: method.into(),
            params: serde_json::from_value(params).unwrap(),
            task_id: String::new(),
            automatic,
        }
    }

    #[test]
    fn each_method_name_runs_its_own_kernels_with_its_own_parameters() {
        use CommunityDetectionAlgorithm::{Leiden, Louvain};
        for (name, louvain) in [("communities", false), ("leiden", false), ("louvain", true)] {
            let msg = request(name, serde_json::json!({"resolution": 2.5}), false);
            let RunPlan::Community(p, ClusterIds::Clear) = plan_run(&msg).unwrap() else {
                panic!("{name} must run community detection and replace the grouping");
            };
            assert!(
                matches!((&p.algorithm, louvain), (Leiden, false) | (Louvain, true)),
                "{name} ran {:?}",
                p.algorithm
            );
            assert_eq!(p.resolution, Some(2.5));
        }

        let msg = request(
            "dbscan",
            serde_json::json!({"eps": 4.5, "minSamples": 7}),
            false,
        );
        let RunPlan::Dbscan(p) = plan_run(&msg).unwrap() else {
            panic!("dbscan must run DBSCAN");
        };
        assert_eq!((p.epsilon, p.min_points), (4.5, 7));

        for name in ["kmeans", "spectral", "hierarchical", "affinity"] {
            let msg = request(
                name,
                serde_json::json!({"numClusters": 12, "seed": 9}),
                false,
            );
            let RunPlan::KMeans(p) = plan_run(&msg).unwrap() else {
                panic!("{name} must run K-means");
            };
            assert_eq!((p.num_clusters, p.seed), (12, Some(9)));
        }
        assert!(plan_run(&request("tea-leaves", serde_json::json!({}), false)).is_err());
    }

    #[test]
    fn an_automatic_run_is_planned_to_keep_cluster_ids() {
        assert!(matches!(
            plan_run(&request("louvain", serde_json::json!({}), true)),
            Ok(RunPlan::Community(_, ClusterIds::Keep))
        ));
    }

    #[test]
    fn an_automatic_run_repeats_the_last_chosen_community_run() {
        let last = std::sync::Mutex::new(None);
        let run = |method: &str, resolution: f32, automatic: bool| {
            let params = serde_json::json!({ "resolution": resolution });
            let plan = plan_run(&request(method, params, automatic)).unwrap();
            let RunPlan::Community(p, ids) = repeat_last_choice(plan, automatic, &last) else {
                panic!("{method} finds communities");
            };
            let kept = matches!(ids, ClusterIds::Keep);
            (format!("{:?}", p.algorithm), p.resolution, kept)
        };
        assert_eq!(run("leiden", 1.0, true), ("Leiden".into(), Some(1.0), true));

        let choice = |algorithm, resolution| CommunityDetectionParams {
            algorithm,
            max_iterations: None,
            convergence_tolerance: None,
            synchronous: None,
            seed: None,
            resolution: Some(resolution),
        };
        let louvain = choice(CommunityDetectionAlgorithm::Louvain, 2.5);
        remember_choice(&last, louvain, MODULARITY_GATE);
        assert_eq!(
            run("leiden", 1.0, true),
            ("Louvain".into(), Some(2.5), true)
        );
        assert_eq!(
            run("communities", 0.7, false),
            ("Leiden".into(), Some(0.7), false)
        );

        // A run that found nothing clear is not repeated.
        let unclear = choice(CommunityDetectionAlgorithm::Leiden, 9.0);
        remember_choice(&last, unclear, MODULARITY_GATE - 0.01);
        assert_eq!(
            run("leiden", 1.0, true),
            ("Louvain".into(), Some(2.5), true)
        );
    }

    /// Both routes a person can ask by keep the choice, and an automatic run does not become one.
    #[actix_rt::test]
    async fn a_chosen_community_run_is_remembered_by_either_route() {
        let answer = |modularity| CommunityDetectionResult {
            node_labels: Vec::new(),
            num_communities: 0,
            modularity,
            iterations: 1,
            community_sizes: Vec::new(),
            converged: true,
            communities: Vec::new(),
            stats: CommunityDetectionStats {
                total_communities: 0,
                modularity,
                average_community_size: 0.0,
                largest_community: 0,
                smallest_community: 0,
                computation_time_ms: 0,
            },
            algorithm: CommunityDetectionAlgorithm::Louvain,
        };
        let clear = MODULARITY_GATE;
        for (detect, automatic, modularity, kept) in [
            (true, false, clear, Some(2.5)),
            (true, false, clear - 0.01, None),
            (false, false, clear, Some(2.5)),
            (false, false, clear - 0.01, None),
            (false, true, clear, None),
        ] {
            let mut actor = ClusteringActor::new();
            actor.canned = Some(answer(modularity));
            let last = Arc::clone(&actor.last_community);
            let actor = actor.start();
            if detect {
                let params = CommunityDetectionParams {
                    algorithm: CommunityDetectionAlgorithm::Louvain,
                    max_iterations: None,
                    convergence_tolerance: None,
                    synchronous: None,
                    seed: None,
                    resolution: Some(2.5),
                };
                let run = actor.send(RunCommunityDetection { params }).await;
                assert!(run.unwrap().is_ok());
            } else {
                let params = serde_json::json!({ "resolution": 2.5 });
                let run = actor.send(request("louvain", params, automatic)).await;
                assert_eq!(run.unwrap().is_ok(), modularity >= clear);
            }
            let found = lock(&last).as_ref().and_then(|p| p.resolution);
            assert_eq!(found, kept, "{detect} {automatic} {modularity}");
        }
    }

    #[test]
    fn ranks_run_from_the_largest_group_down_and_keep_none_apart() {
        assert_eq!(
            rank_by_size(&[5, 9, 9, -1, 9, 5, 2]),
            vec![1, 0, 0, -1, 0, 1, 2]
        );
        // Equal sizes keep the order of their first members.
        assert_eq!(rank_by_size(&[4, 4, 1, 1]), vec![0, 0, 1, 1]);
    }

    #[test]
    fn a_community_goes_out_under_its_stable_id_and_not_its_rank() {
        let numbers = HashMap::from([(0, 7), (1, 2)]);
        assert_eq!(
            labels_on_the_wire(&[1, 0, -1, 0, 2], &numbers),
            [1, 6, -1, 6, -1]
        );
        // The table counts from 1, so it holds the stable ids themselves.
        let mut table = HashMap::new();
        let labels = labels_on_the_wire(&[1, 0, -1], &numbers);
        assert!(apply_modularity_gate(
            &mut table,
            &[10, 11, 12],
            &labels,
            0.9,
            ClusterIds::Clear
        ));
        let shown = [10, 11, 12].map(|id| table[&id].community_id);
        assert_eq!(shown, [2, 7, 0]);
    }

    #[test]
    fn only_the_same_search_goes_on_from_the_communities_on_the_wire() {
        use CommunityDetectionAlgorithm::{LabelPropagation, Leiden, Louvain};
        let leiden = Search::of(&Leiden, 1.0);
        let others = [
            Search::of(&Louvain, 1.0),
            Search::of(&Leiden, 1.5),
            Search::of(&LabelPropagation, 1.0),
        ];
        let mut last = LastSearch::default();
        assert!(!last.leads_to(leiden), "nothing is on the wire yet");
        assert!(!last.leads_to(None));

        last.finished(leiden, true);
        assert!(last.leads_to(leiden));
        for other in others {
            assert!(!last.leads_to(other), "{other:?}");
            last.finished(other, false);
            assert!(last.leads_to(leiden), "{other:?} was rejected");
        }
        for other in others {
            last.finished(other, true);
            assert!(!last.leads_to(leiden), "{other:?} is on the wire now");
            assert_eq!(last.leads_to(other), other.is_some());
        }
    }

    /// Slots hold nodes 10, 11, 20, 21, 30; slots 2, 3 and 4 form the larger group.
    fn layout() -> SlotLayout {
        SlotLayout {
            x: vec![0.0, 2.0, 100.0, 100.0, 100.0],
            y: vec![0.0; 5],
            z: vec![0.0; 5],
            node_ids: vec![10, 11, 20, 21, 30],
        }
    }

    #[test]
    fn wire_id_reply_label_and_reply_position_are_one_number() {
        let ranks = rank_by_size(&[0, 0, 1, 1, 1]);
        let clusters = spatial_clusters(&ranks, &layout(), "Cluster");
        let pairs = cluster_id_pairs(&layout().node_ids, &ranks);
        for (position, cluster) in clusters.iter().enumerate() {
            let number = position as u32 + 1;
            assert_eq!(cluster.label, format!("Cluster {number}"));
            for id in &cluster.nodes {
                assert!(pairs.contains(&(*id, number)));
            }
        }
        assert_eq!(clusters[0].nodes, vec![20, 21, 30]);
        assert_eq!(clusters[0].centroid, Some([100.0, 0.0, 0.0]));

        let communities = build_communities(&ranks, &[0; 6], &[], &layout().node_ids);
        assert_eq!(communities[0].id, "1");
        assert_eq!(communities[0].nodes, vec![20, 21, 30]);
        assert_eq!(communities[1].id, "2");
    }

    #[test]
    fn a_run_record_names_what_ran_and_counts_what_it_found() {
        let run = community_run(
            &CommunityDetectionAlgorithm::Leiden,
            2.5,
            0.41,
            true,
            &[0, 0, 1, -1],
        );
        assert_eq!(
            (run.algorithm, run.resolution, run.modularity),
            ("leiden", Some(2.5), Some(0.41))
        );
        assert_eq!(
            (run.community_count, run.unassigned_count),
            (Some(2), Some(1))
        );
        let lpa = community_run(
            &CommunityDetectionAlgorithm::LabelPropagation,
            1.0,
            0.1,
            false,
            &[],
        );
        assert_eq!((lpa.algorithm, lpa.resolution), ("label_propagation", None));
        assert_eq!((lpa.accepted, lpa.community_count), (false, Some(0)));
    }

    #[test]
    fn coherence_falls_with_the_mean_distance_to_the_centroid() {
        let clusters = spatial_clusters(&[0, 0, 1, 1, 1], &layout(), "Cluster");
        // Slots 0 and 1 are each 1 from their centroid; the others coincide.
        assert_eq!(clusters[0].coherence, 0.5);
        assert_eq!(clusters[1].coherence, 1.0);
    }

    #[test]
    fn an_answer_from_an_older_graph_is_never_given() {
        let (graph, runs) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
        let ask = |changes: i32| {
            graph.set(0);
            runs.set(0);
            let run = || {
                let read = graph.get();
                runs.set(runs.get() + 1);
                // The graph changes while the first `changes` runs are under way.
                if runs.get() <= changes {
                    graph.set(read + 1);
                }
                Ok((read, format!("of graph {read}")))
            };
            for_the_graph_of_now(run, || Ok(graph.get()))
        };
        assert_eq!(ask(0).unwrap(), "of graph 0");
        assert_eq!(runs.get(), 1);
        assert_eq!(ask(2).unwrap(), "of graph 2");
        assert!(ask(99).unwrap_err().contains("kept changing"));
        assert_eq!(runs.get(), 3);
        assert!(
            for_the_graph_of_now(|| Err::<(i32, ()), _>("no engine".into()), || Ok(0)).is_err()
        );
    }

    #[test]
    fn edges_are_counted_once_inside_and_per_crossing_outside() {
        // Triangle 0-1-2 and pair 3-4, joined by 2-3.
        let offsets = [0, 2, 4, 7, 9, 10];
        let indices = [1, 2, 0, 2, 0, 1, 3, 2, 4, 3];
        let c = build_communities(&[0, 0, 0, 1, 1], &offsets, &indices, &[1, 2, 3, 4, 5]);
        assert_eq!((c[0].internal_edges, c[0].external_edges), (3, 1));
        assert_eq!((c[1].internal_edges, c[1].external_edges), (1, 1));
        assert_eq!((c[0].density, c[1].density), (1.0, 1.0));
    }
}

#[cfg(test)]
mod precondition_tests {
    use super::{position_clustering_refusal, MIN_NODES_FOR_CLUSTERING, MIN_POSITION_SPREAD};

    #[test]
    fn refuses_zero_nodes() {
        let r = position_clustering_refusal(0, 100.0, 100.0, 100.0);
        assert!(r.is_some());
        assert!(r.unwrap().contains("0 GPU node"));
    }

    #[test]
    fn refuses_below_min_node_count() {
        // One below the floor is refused; exactly at the floor (with spread) runs.
        assert!(
            position_clustering_refusal(MIN_NODES_FOR_CLUSTERING - 1, 50.0, 50.0, 50.0).is_some()
        );
        assert!(position_clustering_refusal(MIN_NODES_FOR_CLUSTERING, 50.0, 50.0, 50.0).is_none());
    }

    #[test]
    fn refuses_coincident_positions() {
        // All nodes at the origin (pre-warmup): every axis spread is ~0 → refuse.
        let r = position_clustering_refusal(1000, 0.0, 0.0, 0.0);
        assert!(r.is_some());
        assert!(r.unwrap().contains("coincident"));
    }

    #[test]
    fn accepts_when_any_axis_has_spread() {
        // A single axis above the floor is enough structure to cluster on.
        assert!(position_clustering_refusal(1000, MIN_POSITION_SPREAD * 10.0, 0.0, 0.0).is_none());
        assert!(position_clustering_refusal(1000, 0.0, MIN_POSITION_SPREAD * 10.0, 0.0).is_none());
        assert!(position_clustering_refusal(1000, 0.0, 0.0, MIN_POSITION_SPREAD * 10.0).is_none());
    }

    #[test]
    fn node_count_refusal_takes_precedence_over_spread() {
        // Too few nodes is reported first even if positions are well spread.
        let r = position_clustering_refusal(1, 100.0, 100.0, 100.0);
        assert!(r.unwrap().contains("GPU node"));
    }
}

/// A live engine behind a [`SharedGPUContext`], for the ignored GPU tests of the analytics
/// actors. Asking for an ignored test means a GPU is expected, so a missing one fails.
#[cfg(test)]
pub(super) mod gpu_fixture {
    use super::super::cuda_stream_wrapper::SafeCudaStream;
    use super::super::shared::{GPUResourceMetrics, SharedGPUContext, UnifiedGPUCompute};
    use crate::utils::ptx::{load_ptx_module_sync, PTXModule};
    use cust::memory::CopyDestination;
    use std::sync::{Arc, Mutex};

    /// Slot `i` holds node `ids[i]` at `points[i]`; `pairs` are undirected edges between slots.
    pub fn context(
        ids: &[u32],
        points: &[[f32; 3]],
        pairs: &[(usize, usize)],
    ) -> Arc<SharedGPUContext> {
        let n = ids.len();
        let mut rows: Vec<Vec<i32>> = vec![Vec::new(); n];
        for &(a, b) in pairs {
            rows[a].push(b as i32);
            rows[b].push(a as i32);
        }
        let mut offsets = vec![0i32];
        let mut indices = Vec::new();
        for row in &rows {
            indices.extend_from_slice(row);
            offsets.push(indices.len() as i32);
        }
        std::mem::forget(
            visionclaw_gpu::test_device::context("analytics actor fixture")
                .expect("only ignored tests use this fixture"),
        );
        let device = cudarc::driver::CudaDevice::new(0).expect("CUDA device");
        let stream = device.fork_default_stream().expect("CUDA stream");
        let unified = load_ptx_module_sync(PTXModule::VisionflowUnified).expect("unified PTX");
        let clustering =
            load_ptx_module_sync(PTXModule::GpuClusteringKernels).expect("clustering PTX");
        let mut uc =
            UnifiedGPUCompute::new_with_modules(n, indices.len(), &unified, Some(&clustering))
                .expect("engine");
        let axis = |a: usize| -> Vec<f32> { points.iter().map(|p| p[a]).collect() };
        uc.upload_positions(&axis(0), &axis(1), &axis(2))
            .expect("positions");
        uc.upload_edges_csr(&offsets, &indices, &vec![1.0; indices.len()])
            .expect("edges");
        let mut slots: Vec<i32> = ids.iter().map(|&i| i as i32).collect();
        slots.resize(uc.node_graph_id.len(), 0);
        uc.node_graph_id.copy_from(&slots).expect("node ids");
        let context = Arc::new(SharedGPUContext {
            device,
            stream: Arc::new(Mutex::new(SafeCudaStream::new(stream))),
            unified_compute: Arc::new(Mutex::new(uc)),
            gpu_access_lock: Arc::new(tokio::sync::RwLock::new(())),
            resource_metrics: Arc::new(Mutex::new(GPUResourceMetrics::default())),
            operation_batch: Arc::new(Mutex::new(Vec::new())),
            batch_timeout: std::time::Duration::from_millis(10),
        });
        // As on a server, the context lives as long as the process: dropping it releases the
        // CUDA primary context while the engine still owns buffers in it.
        std::mem::forget(Arc::clone(&context));
        context
    }

    /// Deterministic values in [0, 1).
    pub fn lcg(seed: &mut u64) -> f32 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*seed >> 40) as f32) / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod gpu_tests {
    use super::gpu_fixture::{context, lcg};
    use super::*;

    /// `n` nodes in 40 spatial blobs, with ring and random links inside each blob and a thin
    /// scatter of links between them.
    fn synthetic(n: usize) -> (Vec<u32>, Vec<[f32; 3]>, Vec<(usize, usize)>) {
        const BLOBS: usize = 40;
        let mut seed = 7u64;
        let centres: Vec<[f32; 3]> = (0..BLOBS)
            .map(|_| [0; 3].map(|_: i32| (lcg(&mut seed) - 0.5) * 800.0))
            .collect();
        let points = (0..n)
            .map(|i| centres[i % BLOBS].map(|c| c + (lcg(&mut seed) - 0.5) * 60.0))
            .collect();
        let mut pairs = Vec::new();
        for i in 0..n {
            pairs.push((i, (i + BLOBS) % n));
            for _ in 0..2 {
                let j = (i % BLOBS) + BLOBS * (lcg(&mut seed) * (n / BLOBS) as f32) as usize;
                if j != i {
                    pairs.push((i, j));
                }
            }
            if i % 20 == 0 {
                pairs.push((i, (lcg(&mut seed) * n as f32) as usize % n));
            }
        }
        pairs.retain(|(a, b)| a != b);
        ((1..=n as u32).collect(), points, pairs)
    }

    /// Nodes 101 to 120: two rows of ten, one unit between neighbours, 100 between the rows.
    /// Each row is a clique when `separate`; otherwise all twenty nodes are linked to each other.
    fn two_blobs(separate: bool) -> Arc<SharedGPUContext> {
        let ids: Vec<u32> = (101..=120).collect();
        let points: Vec<[f32; 3]> = (0..20)
            .map(|i| [(i / 10) as f32 * 100.0 + (i % 10) as f32, 0.0, 0.0])
            .collect();
        let mut pairs = Vec::new();
        for a in 0..20 {
            for b in a + 1..20 {
                if !separate || a / 10 == b / 10 {
                    pairs.push((a, b));
                }
            }
        }
        context(&ids, &points, &pairs)
    }

    async fn ask(
        gpu: Arc<SharedGPUContext>,
        before: crate::utils::binary_protocol::NodeAnalytics,
        method: &str,
        params: serde_json::Value,
    ) -> (
        Result<Vec<Cluster>, String>,
        std::collections::HashMap<u32, crate::utils::binary_protocol::NodeAnalytics>,
    ) {
        let map: SharedNodeAnalytics = Arc::new(std::sync::RwLock::new(
            std::collections::HashMap::from_iter((101..=120).map(|id| (id, before))).into(),
        ));
        let mut actor = ClusteringActor::new();
        actor.shared_context = Some(gpu);
        actor.node_analytics = Some(Arc::clone(&map));
        let reply = actor
            .start()
            .send(PerformGPUClustering {
                method: method.into(),
                params: serde_json::from_value(params).unwrap(),
                task_id: String::new(),
                automatic: false,
            })
            .await
            .expect("mailbox");
        let after = (**map.read().unwrap()).clone();
        (reply, after)
    }

    fn shown(cluster_id: u32, community_id: u32) -> crate::utils::binary_protocol::NodeAnalytics {
        crate::utils::binary_protocol::NodeAnalytics {
            cluster_id,
            community_id,
            ..Default::default()
        }
    }

    #[actix_rt::test]
    #[ignore = "needs GPU"]
    async fn an_all_noise_dbscan_run_says_so_and_keeps_the_grouping() {
        let gpu = two_blobs(true);
        let (reply, after) = ask(
            Arc::clone(&gpu),
            shown(4, 6),
            "dbscan",
            serde_json::json!({"eps": 0.5, "minSamples": 3}),
        )
        .await;
        let why = reply.expect_err("nothing was grouped");
        assert!(
            why.contains("found no groups") && why.contains("eps 0.5"),
            "{why}"
        );
        assert!(after.values().all(|a| a.cluster_id == 4));

        // The same graph with a radius that reaches the neighbours does replace it.
        let (reply, after) = ask(
            gpu,
            shown(4, 6),
            "dbscan",
            serde_json::json!({"eps": 1.5, "minSamples": 2}),
        )
        .await;
        assert_eq!(reply.unwrap().len(), 2);
        assert_eq!((after[&101].cluster_id, after[&120].cluster_id), (1, 2));
    }

    /// A second run waits for the first, so an older answer cannot come after a newer one. The
    /// engine is free meanwhile.
    #[actix_rt::test]
    #[ignore = "needs GPU"]
    async fn community_runs_take_turns() {
        let gpu = two_blobs(true);
        let mut actor = ClusteringActor::new();
        actor.shared_context = Some(Arc::clone(&gpu));
        let first = Arc::clone(&actor.turn).lock_owned().await;
        let params = CommunityDetectionParams {
            algorithm: CommunityDetectionAlgorithm::Leiden,
            max_iterations: None,
            convergence_tolerance: None,
            synchronous: None,
            seed: None,
            resolution: None,
        };
        let mut second = Box::pin(actor.perform_community_detection(params, ClusterIds::Clear));
        let wait = std::time::Duration::from_millis(500);
        assert!(tokio::time::timeout(wait, &mut second).await.is_err());
        assert!(gpu.unified_compute.try_lock().is_ok());
        drop(first);
        assert_eq!(second.await.expect("its turn").num_communities, 2);
    }

    /// Node 121 can be in either of two groups. After a run in which it had links to one of them only,
    /// the same search leaves it there, and another search does not know of it. A rejected run
    /// changes nothing in that.
    #[actix_rt::test]
    #[ignore = "needs GPU"]
    async fn the_same_search_goes_on_from_the_groups_on_the_wire() {
        let gpu = |links: &[std::ops::Range<usize>]| {
            let ids: Vec<u32> = (101..=121).collect();
            let points: Vec<[f32; 3]> = (0..21).map(|i| [i as f32 * 10.0, 0.0, 0.0]).collect();
            let groups = (0..20).flat_map(|a| (a + 1..20).map(move |b| (a, b)));
            let mut pairs: Vec<_> = groups.filter(|(a, b)| a / 10 == b / 10).collect();
            pairs.extend(links.iter().cloned().flatten().map(|a| (a, 20)));
            context(&ids, &points, &pairs)
        };
        // The resolution of the run before, whether one is rejected in between, and the row that
        // node 121 is with at the end, by the row that it was with before.
        let mut ends = Vec::new();
        for (before, rejected) in [(1.0, false), (1.0, true), (1.1, false)] {
            for row in [0, 1] {
                let table = (101..=121).map(|id| (id, shown(0, 0)));
                let table: SharedNodeAnalytics = Arc::new(std::sync::RwLock::new(
                    std::collections::HashMap::from_iter(table).into(),
                ));
                let mut actor = ClusteringActor::new();
                actor.node_analytics = Some(Arc::clone(&table));
                let search = |resolution| CommunityDetectionParams {
                    algorithm: CommunityDetectionAlgorithm::Leiden,
                    max_iterations: None,
                    convergence_tolerance: None,
                    synchronous: None,
                    seed: None,
                    resolution: Some(resolution),
                };
                let mut runs = vec![(gpu(&[row * 10..row * 10 + 5]), before)];
                if rejected {
                    runs.push((two_blobs(false), 1.1));
                }
                runs.push((gpu(&[0..3, 10..13]), 1.0));
                for (engine, resolution) in runs {
                    actor.shared_context = Some(engine);
                    let run =
                        actor.perform_community_detection(search(resolution), ClusterIds::Clear);
                    run.await.expect("a run");
                }
                let table = table.read().unwrap();
                let community = |id: u32| table[&id].community_id;
                assert_ne!(community(101), community(111));
                let with = [101, 111].map(|id| community(id) == community(121));
                ends.push((before, rejected, row, with));
            }
        }
        for &(before, rejected, row, with) in &ends[..4] {
            assert_eq!(with, [row == 0, row == 1], "{before} {rejected}");
        }
        assert_eq!(ends[4].3, ends[5].3, "another search begins from nothing");
    }

    /// Between a load that gave numbers to other pages and the upload of its graph, the engine still
    /// answers for the old one. No method may write such an answer.
    #[actix_rt::test]
    #[ignore = "needs GPU"]
    async fn a_run_on_the_graph_before_a_renumbering_changes_nothing() {
        for (method, params) in [
            ("communities", serde_json::json!({})),
            ("kmeans", serde_json::json!({"numClusters": 2})),
            ("dbscan", serde_json::json!({"eps": 1.5, "minSamples": 2})),
        ] {
            let gpu = two_blobs(true);
            lock(&gpu.unified_compute).numbering = 1;
            let (reply, after) = ask(Arc::clone(&gpu), shown(4, 6), method, params.clone()).await;
            let why = reply.expect_err("an answer for another graph");
            assert!(why.contains("graph changed"), "{method}: {why}");
            assert!(after.values().all(|a| *a == shown(4, 6)), "{method}");

            lock(&gpu.unified_compute).numbering = 0;
            let (reply, after) = ask(gpu, shown(4, 6), method, params).await;
            assert_eq!(reply.expect(method).len(), 2);
            assert!(after.values().any(|a| *a != shown(4, 6)), "{method}");
        }
    }

    #[actix_rt::test]
    #[ignore = "needs GPU"]
    async fn a_rejected_community_run_says_so_and_keeps_the_grouping() {
        let (reply, after) = ask(
            two_blobs(false),
            shown(4, 6),
            "communities",
            serde_json::json!({}),
        )
        .await;
        let why = reply.expect_err("a complete graph has no communities");
        assert!(
            why.contains("modularity") && why.contains("unchanged"),
            "{why}"
        );
        assert!(after
            .values()
            .all(|a| (a.cluster_id, a.community_id) == (4, 6)));

        let (reply, after) = ask(
            two_blobs(true),
            shown(4, 6),
            "communities",
            serde_json::json!({}),
        )
        .await;
        assert_eq!(reply.unwrap().len(), 2);
        assert!(after.values().all(|a| a.cluster_id == 0));
        let community = |id: u32| after[&id].community_id;
        assert!((101..=110).all(|id| community(id) == community(101)));
        assert!((111..=120).all(|id| community(id) == community(120)));
        assert!(community(101) > 0 && community(120) > 0 && community(101) != community(120));
    }

    /// The headset colours by the number alone, so a community keeps it when it becomes the largest.
    #[actix_rt::test]
    #[ignore = "needs GPU"]
    async fn communities_keep_their_numbers_from_run_to_run() {
        let run = |gpu| ask(gpu, shown(0, 0), "communities", serde_json::json!({}));
        let (_, before) = run(two_blobs(true)).await;
        // One more node for the second row, which makes that the largest.
        let ids: Vec<u32> = (101..=121).collect();
        let points: Vec<[f32; 3]> = (0..21).map(|i| [i as f32 * 10.0, 0.0, 0.0]).collect();
        let pairs: Vec<(usize, usize)> = (0..21)
            .flat_map(|a| (a + 1..21).map(move |b| (a, b)))
            .filter(|&(a, b)| (a < 10) == (b < 10))
            .collect();
        let (reply, after) = run(context(&ids, &points, &pairs)).await;
        for id in 101..=120 {
            assert_eq!(after[&id].community_id, before[&id].community_id, "{id}");
        }
        assert_eq!(after[&121].community_id, before[&120].community_id);
        let largest = &reply.unwrap()[0];
        assert_eq!(largest.nodes.len(), 11);
        assert_eq!(largest.id, before[&120].community_id.to_string());
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs GPU: timing at the live graph size (run with --ignored --nocapture)"]
    async fn kmeans_and_community_runs_are_timed_at_the_live_graph_size() {
        let n = std::env::var("ANALYTICS_TIMING_NODES").map_or(9_688, |v| v.parse().unwrap());
        let (ids, points, pairs) = synthetic(n);
        let mut actor = ClusteringActor::new();
        actor.shared_context = Some(context(&ids, &points, &pairs));
        actor.node_analytics = Some(Default::default());

        let started = Instant::now();
        let communities = actor
            .perform_community_detection(
                CommunityDetectionParams {
                    algorithm: CommunityDetectionAlgorithm::Leiden,
                    max_iterations: Some(100),
                    convergence_tolerance: None,
                    synchronous: None,
                    resolution: Some(1.0),
                    seed: None,
                },
                ClusterIds::Clear,
            )
            .await
            .expect("leiden");
        println!(
            "TIMING leiden n={} total_ms={} detect_ms={} communities={}",
            ids.len(),
            started.elapsed().as_millis(),
            communities.stats.computation_time_ms,
            communities.communities.len()
        );

        let started = Instant::now();
        let run = actor
            .perform_kmeans_clustering(KMeansParams {
                num_clusters: 12,
                max_iterations: Some(100),
                tolerance: Some(0.001),
                seed: Some(42),
            })
            .await
            .expect("k-means");
        println!(
            "TIMING kmeans n={} total_ms={} detect_ms={} clusters={}",
            ids.len(),
            started.elapsed().as_millis(),
            run.stats.computation_time_ms,
            run.clusters.len()
        );
    }
}
