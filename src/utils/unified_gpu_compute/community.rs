//! Label propagation and DBSCAN on the GPU; Louvain and Leiden through `utils::communities`.

use super::clustering::{safe_download, safe_upload};
use super::construction::UnifiedGPUCompute;
use super::types::GpuCommunityOutput;
use crate::utils::communities::{self, Links};
use anyhow::{anyhow, Result};
use cust::context::Context;
use cust::launch;
use cust::memory::{CopyDestination, DeviceBuffer};
use log::info;

impl UnifiedGPUCompute {
    pub fn run_community_detection(
        &mut self,
        max_iterations: u32,
        seed: u32,
    ) -> Result<GpuCommunityOutput> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for community detection: {}", e))?;

        // Every buffer the kernels below index by node must cover the live graph (S1a, L1).
        self.require_graph_capacity(&[
            "rand_states",
            "labels_current",
            "labels_next",
            "label_counts",
            "label_mapping",
            "community_sizes",
            "edge_row_offsets",
            "edge_col_indices",
            "edge_weights",
        ])?;
        // Labels start as node indices, so the label space is the registered label capacity
        // (at least num_nodes); `community_sizes` and `label_mapping` share that extent.
        let max_labels = self.label_mapping.len().min(self.community_sizes.len());

        let block_size = 256;
        let grid_size = self.num_nodes.div_ceil(block_size);
        let stream = &self.stream;

        // Label-propagation kernels (init_random_states, init_labels,
        // propagate_labels_*, check_convergence,
        // count_community_sizes, relabel_communities) are
        // compiled into the main unified PTX module, not the clustering module.
        let unified_mod = &self._module;

        let init_random_kernel = unified_mod.get_function("init_random_states_kernel")?;
        // SAFETY: Random state initialization kernel is safe because:
        // 1. rand_states holds at least num_nodes curandState elements (require_graph_capacity)
        // 2. Each thread initializes its own random state using seed + thread_id
        // 3. curandState is repr(C) and can be safely written from GPU
        unsafe {
            launch!(
                init_random_kernel<<<grid_size as u32, block_size as u32, 0, stream>>>(
                    self.rand_states.as_device_ptr().as_raw(),
                    self.num_nodes as i32,
                    seed
                )
            )?;
        }

        // SAFETY: Label initialization kernel is safe because:
        // 1. labels_current is a valid DeviceBuffer with capacity >= num_nodes
        // 2. Each thread writes its own index as the initial community label
        let init_labels_kernel = unified_mod.get_function("init_labels_kernel")?;
        unsafe {
            launch!(
                init_labels_kernel<<<grid_size as u32, block_size as u32, 0, stream>>>(
                    self.labels_current.as_device_ptr(),
                    self.num_nodes as i32
                )
            )?;
        }

        let mut iterations = 0;
        let mut converged = false;

        // Single canonical community LPA kernel. It uses ZERO shared memory
        // (votes are tallied over each node's own neighbour list), so the launch
        // is shmem=0 regardless of max_labels — the old shared-histogram defect
        // (clamped size silently dropping high labels) is gone. The redundant
        // in-place async kernel was deleted, so this path is sync-only.
        let propagate_kernel = unified_mod.get_function("propagate_labels_sync_kernel")?;
        let check_convergence_kernel = unified_mod.get_function("check_convergence_kernel")?;

        for iter in 0..max_iterations {
            iterations = iter + 1;

            let convergence_flag_host = vec![1i32];
            self.convergence_flag.copy_from(&convergence_flag_host)?;

            // SAFETY: synchronous label propagation:
            // 1. labels_current = current labels (read-only), labels_next = output
            // 2. edge_* are valid CSR; label_counts is an ignored legacy arg
            // 3. shmem=0 (kernel tallies over the node's own neighbour list)
            // 4. rand_states provides deterministic per-node tie-breaking
            unsafe {
                launch!(
                    propagate_kernel<<<grid_size as u32, block_size as u32, 0, stream>>>(
                        self.labels_current.as_device_ptr(),
                        self.labels_next.as_device_ptr(),
                        self.edge_row_offsets.as_device_ptr(),
                        self.edge_col_indices.as_device_ptr(),
                        self.edge_weights.as_device_ptr(),
                        self.label_counts.as_device_ptr(),
                        self.num_nodes as i32,
                        max_labels as i32,
                        self.rand_states.as_device_ptr().as_raw()
                    )
                )?;
            }

            // SAFETY: convergence check compares labels_current vs labels_next
            // element-wise and clears the flag if any label differs.
            unsafe {
                launch!(
                    check_convergence_kernel<<<grid_size as u32, block_size as u32, 0, stream>>>(
                        self.labels_current.as_device_ptr(),
                        self.labels_next.as_device_ptr(),
                        self.convergence_flag.as_device_ptr(),
                        self.num_nodes as i32
                    )
                )?;
            }

            // Swap buffers for next iteration (host-side handle swap; already-
            // launched kernels captured their device pointers at launch time).
            std::mem::swap(&mut self.labels_current, &mut self.labels_next);

            self.stream.synchronize()?;
            let mut convergence_flag_host = vec![0i32];
            self.convergence_flag.copy_to(&mut convergence_flag_host)?;
            if convergence_flag_host[0] == 1 {
                converged = true;
                break;
            }
        }

        // Modularity (host CSR computation — correct Newman Q with the global
        // sigma_tot^2 null model). Computed on the final partition before
        // relabeling; relabeling only compacts ids so Q is invariant under it.
        self.stream.synchronize()?;
        let labels_for_q = safe_download(&self.labels_current, self.num_nodes)?;
        let (offsets, indices, weights) = self.links_on_host()?;
        let links = Links {
            offsets: &offsets,
            indices: &indices,
            weights: &weights,
        };
        let modularity = communities::modularity(links, &labels_for_q, 1.0) as f32;

        let zero_communities = vec![0i32; max_labels];
        safe_upload(&mut self.community_sizes, &zero_communities)?;

        let count_communities_kernel = unified_mod.get_function("count_community_sizes_kernel")?;
        // SAFETY: Community size counting kernel is safe because:
        // 1. labels_current contains valid community labels (0 to max_labels-1)
        // 2. community_sizes was zeroed before this kernel and has capacity >= max_labels
        // 3. The kernel uses atomic increments to count nodes per community
        unsafe {
            launch!(
                count_communities_kernel<<<grid_size as u32, block_size as u32, 0, stream>>>(
                    self.labels_current.as_device_ptr(),
                    self.community_sizes.as_device_ptr(),
                    self.num_nodes as i32,
                    max_labels as i32
                )
            )?;
        }

        self.stream.synchronize()?;

        let mut labels = safe_download(&self.labels_current, self.num_nodes)?;
        let community_sizes_host = safe_download(&self.community_sizes, max_labels)?;

        let mut label_map = vec![-1i32; max_labels];
        let mut compact_community_sizes = Vec::new();
        let mut num_communities = 0;

        for (i, &size) in community_sizes_host.iter().enumerate() {
            if size > 0 {
                label_map[i] = num_communities as i32;
                compact_community_sizes.push(size);
                num_communities += 1;
            }
        }

        if num_communities < max_labels {
            safe_upload(&mut self.label_mapping, &label_map)?;

            let relabel_kernel = unified_mod.get_function("relabel_communities_kernel")?;
            // SAFETY: Relabeling kernel is safe because:
            // 1. labels_current contains valid labels that index into label_mapping
            // 2. label_mapping was just populated with compact indices (0 to num_communities-1)
            // 3. The kernel reads label_mapping[labels_current[i]] for each node
            // 4. Entries with -1 in label_mapping indicate unused labels (should not occur)
            unsafe {
                launch!(
                    relabel_kernel<<<grid_size as u32, block_size as u32, 0, stream>>>(
                        self.labels_current.as_device_ptr(),
                        self.label_mapping.as_device_ptr(),
                        self.num_nodes as i32
                    )
                )?;
            }

            self.stream.synchronize()?;
            labels = safe_download(&self.labels_current, self.num_nodes)?;
        }

        Ok((
            labels,
            num_communities,
            modularity,
            iterations,
            compact_community_sizes,
            converged,
        ))
    }

    pub fn run_community_detection_label_propagation(
        &mut self,
        max_iterations: u32,
        seed: u32,
    ) -> Result<GpuCommunityOutput> {
        self.run_community_detection(max_iterations, seed)
    }

    /// Louvain on the host (`utils::communities`), at most `max_iterations` rounds.
    pub fn run_louvain_community_detection(
        &mut self,
        max_iterations: u32,
        resolution: f32,
    ) -> Result<GpuCommunityOutput> {
        self.search_communities("Louvain", false, max_iterations, resolution)
    }

    /// Leiden on the host (`utils::communities`), at most `max_iterations` rounds.
    pub fn run_leiden_community_detection(
        &mut self,
        max_iterations: u32,
        resolution: f32,
    ) -> Result<GpuCommunityOutput> {
        self.search_communities("Leiden", true, max_iterations, resolution)
    }

    fn search_communities(
        &mut self,
        name: &str,
        leiden: bool,
        max_iterations: u32,
        resolution: f32,
    ) -> Result<GpuCommunityOutput> {
        if self.num_nodes == 0 {
            return Ok((Vec::new(), 0, 0.0, 0, Vec::new(), true));
        }
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for {name}: {e}"))?;
        let (offsets, indices, weights) = self.links_on_host()?;
        let started = std::time::Instant::now();
        let links = Links {
            offsets: &offsets,
            indices: &indices,
            weights: &weights,
        };
        let found = communities::detect(links, resolution, leiden, max_iterations);
        info!(
            "{name}: {} communities, modularity={:.4}, {} rounds, converged={}, {:?}",
            found.sizes.len(),
            found.modularity,
            found.rounds,
            found.converged,
            started.elapsed()
        );
        Ok((
            found.labels,
            found.sizes.len(),
            found.modularity,
            found.rounds,
            found.sizes,
            found.converged,
        ))
    }

    /// The links of the live graph as CSR.
    fn links_on_host(&self) -> Result<(Vec<i32>, Vec<i32>, Vec<f32>)> {
        let offsets = safe_download(&self.edge_row_offsets, self.num_nodes + 1)?;
        let links = offsets[self.num_nodes] as usize;
        let indices = safe_download(&self.edge_col_indices, links)?;
        let weights = safe_download(&self.edge_weights, links)?;
        Ok((offsets, indices, weights))
    }

    pub fn run_dbscan_clustering(&mut self, eps: f32, min_pts: i32) -> Result<Vec<i32>> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for DBSCAN: {}", e))?;

        info!("Running REAL DBSCAN clustering on GPU");

        let block_size = 256;
        let grid_size = (self.num_nodes as u32).div_ceil(block_size);

        let mut labels = vec![0i32; self.num_nodes];
        let neighbor_counts = vec![0i32; self.num_nodes];
        let max_neighbors = 64;
        let neighbors = vec![0i32; self.num_nodes * max_neighbors];
        let neighbor_offsets = (0..self.num_nodes)
            .map(|i| (i * max_neighbors) as i32)
            .collect::<Vec<i32>>();

        let d_labels = DeviceBuffer::from_slice(&labels)?;
        let d_neighbors = DeviceBuffer::from_slice(&neighbors)?;
        let d_neighbor_counts = DeviceBuffer::from_slice(&neighbor_counts)?;
        let d_neighbor_offsets = DeviceBuffer::from_slice(&neighbor_offsets)?;

        let clustering_mod = self
            .clustering_module
            .as_ref()
            .ok_or(anyhow!("Clustering PTX module not loaded"))?;
        let find_neighbors_kernel = clustering_mod.get_function("dbscan_find_neighbors_kernel")?;

        // SAFETY: DBSCAN neighbor finding kernel launch is safe because:
        // 1. pos_in_* contain valid position data for num_nodes nodes
        // 2. d_neighbors is sized for num_nodes * max_neighbors indices
        // 3. d_neighbor_counts stores count per node (capacity >= num_nodes)
        // 4. d_neighbor_offsets stores offsets into d_neighbors for each node
        // 5. The kernel finds all points within eps distance using brute-force search
        unsafe {
            let stream = &self.stream;
            launch!(
            find_neighbors_kernel<<<grid_size, block_size, 0, stream>>>(
                self.pos_in_x.as_device_ptr(),
                self.pos_in_y.as_device_ptr(),
                self.pos_in_z.as_device_ptr(),
                d_neighbors.as_device_ptr(),
                d_neighbor_counts.as_device_ptr(),
                d_neighbor_offsets.as_device_ptr(),
                eps,
                self.num_nodes as i32,
                max_neighbors as i32
            ))?;
        }

        self.stream.synchronize()?;

        let mark_core_kernel = clustering_mod.get_function("dbscan_mark_core_points_kernel")?;

        // SAFETY: DBSCAN core point marking kernel is safe because:
        // 1. d_neighbor_counts contains neighbor counts from previous kernel
        // 2. d_labels is the output buffer for cluster labels (capacity >= num_nodes)
        // 3. min_pts is the threshold for core point classification
        // 4. The kernel marks nodes with >= min_pts neighbors as core points
        unsafe {
            let stream = &self.stream;
            launch!(
            mark_core_kernel<<<grid_size, block_size, 0, stream>>>(
                d_neighbor_counts.as_device_ptr(),
                d_labels.as_device_ptr(),
                min_pts,
                self.num_nodes as i32
            ))?;
        }

        self.stream.synchronize()?;

        // Phase 3: Propagate cluster labels until convergence
        let propagate_kernel = clustering_mod.get_function("dbscan_propagate_labels_kernel")?;

        let mut changed = vec![0i32; 1];
        let mut d_changed = DeviceBuffer::from_slice(&changed)?;

        const MAX_ITERATIONS: usize = 100;
        for _iter in 0..MAX_ITERATIONS {
            // Reset changed flag
            changed[0] = 0;
            d_changed.copy_from(&changed)?;

            // SAFETY: DBSCAN label propagation kernel is safe because:
            // 1. d_neighbors contains valid neighbor indices from find_neighbors
            // 2. d_neighbor_counts and d_neighbor_offsets provide bounds for neighbor access
            // 3. d_labels contains current cluster labels (read and written atomically)
            // 4. d_changed is a single-element flag set if any label changed
            // 5. The kernel propagates labels from core points to border points
            unsafe {
                let stream = &self.stream;
                launch!(
                propagate_kernel<<<grid_size, block_size, 0, stream>>>(
                    d_neighbors.as_device_ptr(),
                    d_neighbor_counts.as_device_ptr(),
                    d_neighbor_offsets.as_device_ptr(),
                    d_labels.as_device_ptr(),
                    d_changed.as_device_ptr(),
                    self.num_nodes as i32
                ))?;
            }

            self.stream.synchronize()?;
            d_changed.copy_to(&mut changed)?;

            if changed[0] == 0 {
                break;
            }
        }

        // Phase 4: Finalize noise points
        let finalize_kernel = clustering_mod.get_function("dbscan_finalize_noise_kernel")?;

        // SAFETY: DBSCAN finalization kernel is safe because:
        // 1. d_labels contains cluster labels from propagation phase
        // 2. The kernel marks unlabeled points (label == 0) as noise (-1)
        // 3. This is the final pass that produces the output cluster assignments
        unsafe {
            let stream = &self.stream;
            launch!(
            finalize_kernel<<<grid_size, block_size, 0, stream>>>(
                d_labels.as_device_ptr(),
                self.num_nodes as i32
            ))?;
        }

        self.stream.synchronize()?;

        // Copy final labels back to host
        d_labels.copy_to(&mut labels)?;

        // Compact to 1-based contiguous cluster ids with 0 = noise/unclustered
        // (ADR-031 invariant I-6: cluster_id is 1-based, 0 == unclustered). The
        // GPU labels are sparse core-point indices (>=0), with -1 for noise and
        // -2 for any still-unvisited point — both map to 0.
        let mut remap: std::collections::HashMap<i32, i32> = std::collections::HashMap::new();
        for l in labels.iter_mut() {
            if *l < 0 {
                *l = 0;
            } else {
                let next = remap.len() as i32 + 1;
                *l = *remap.entry(*l).or_insert(next);
            }
        }

        Ok(labels)
    }

    /// Run Louvain community detection and write the resulting community labels
    /// into `cluster_assignments`, so the force-loop `cluster_cohesion_kernel`
    /// pulls each node toward its COMMUNITY's centroid (topology-driven cohesion)
    /// rather than K-means' spatial centroids (which are tautological — they
    /// re-derive structure from the layout they are meant to shape).
    ///
    /// Sets `community_count_active` to the number of distinct communities, which
    /// the per-frame centroid reduction and cohesion kernel use as `num_clusters`
    /// (both guard `label < num_clusters`). Returns the community count.
    ///
    /// No-op (returns 0, count cleared) when the graph has no edges — Louvain over
    /// an edgeless graph yields all-singleton communities, for which cohesion is
    /// meaningless; the caller skips the cohesion pass in that case.
    pub fn refresh_community_cohesion_labels(&mut self) -> Result<usize> {
        if self.num_nodes == 0 || self.num_edges == 0 {
            self.community_count_active = 0;
            return Ok(0);
        }

        let iterations = self.clustering_iterations.max(1);
        let resolution = self.clustering_resolution;
        // Leiden is the default discrete detector (connected-community guarantee);
        // "louvain" remains selectable as the un-refined variant. Both drive the
        // same cohesion path — only the partition quality differs.
        let (labels, num_communities, modularity, _iters, _sizes, _converged) =
            if self.clustering_algorithm.eq_ignore_ascii_case("louvain") {
                self.run_louvain_community_detection(iterations, resolution)?
            } else {
                self.run_leiden_community_detection(iterations, resolution)?
            };

        // Singleton-only or empty partition: no meaningful community structure to
        // attract toward. Clear the active count so the force loop skips cohesion.
        if num_communities <= 1 || labels.len() != self.num_nodes {
            self.community_count_active = 0;
            return Ok(0);
        }

        // Labels are dense contiguous in [0, num_communities); upload directly as
        // the cohesion cluster_assignments (i32, one per node).
        safe_upload(&mut self.cluster_assignments, &labels)?;
        self.community_count_active = num_communities;

        info!(
            "[CohesionLouvain] {} communities drive cohesion (modularity={:.4})",
            num_communities, modularity
        );
        Ok(num_communities)
    }

    /// Set the live community-cohesion detector parameters at runtime.
    ///
    /// The cohesion force supports only the discrete community detectors
    /// (`leiden` default, `louvain` optional); any other value falls back to
    /// `leiden`. Clearing `last_cohesion_refresh_iter` forces the next physics step
    /// to re-run detection, so a resolution/algorithm change takes effect within
    /// one frame instead of waiting out the refresh cadence.
    pub fn set_community_detector(&mut self, algorithm: &str, resolution: f32, iterations: u32) {
        let (algo, resolution, iterations) =
            crate::actors::gpu::physics_bounds::usable_detector(algorithm, resolution, iterations);

        let unchanged = self.clustering_algorithm.eq_ignore_ascii_case(algo)
            && (self.clustering_resolution - resolution).abs() <= f32::EPSILON
            && self.clustering_iterations == iterations;
        if unchanged {
            return;
        }

        self.clustering_algorithm = algo.to_string();
        self.clustering_resolution = resolution;
        self.clustering_iterations = iterations;
        // Force re-detection on the next cohesion pass.
        self.community_count_active = 0;
        self.last_cohesion_refresh_iter = None;

        info!(
            "[CohesionDetector] params updated: algorithm={}, resolution={:.3}, iterations={}",
            algo, resolution, iterations
        );
    }
}
