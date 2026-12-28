//! Label propagation and DBSCAN on the GPU; the communities behind the cohesion force.

use super::clustering::{safe_download, safe_upload};
use super::construction::UnifiedGPUCompute;
use super::types::GpuCommunityOutput;
use crate::utils::communities::{self, Communities, OwnedLinks, Search};
use anyhow::{anyhow, Result};
use cust::context::Context;
use cust::launch;
use cust::memory::{CopyDestination, DeviceBuffer};
use log::info;

/// Where each point's neighbour list begins, given their lengths, and the length of all of them.
fn neighbor_offsets(counts: &[i32]) -> Result<(Vec<i32>, usize)> {
    let mut total = 0i32;
    let mut offsets = Vec::with_capacity(counts.len());
    for &count in counts {
        offsets.push(total);
        total = total.checked_add(count).ok_or_else(|| {
            anyhow!("DBSCAN: more neighbour pairs within eps than it can hold: use a smaller eps")
        })?;
    }
    Ok((offsets, total as usize))
}

/// The part of the card's free memory that DBSCAN's neighbour list may take (ADR-2191).
const NEIGHBOR_LIST_SHARE: f64 = 0.5;

/// Refuse a neighbour list of `pairs` entries before it is allocated, if it is too big for a card
/// with `free` bytes left.
fn neighbor_list_fits(pairs: usize, free: usize) -> Result<()> {
    let bytes = pairs.saturating_mul(std::mem::size_of::<i32>());
    let allowed = (free as f64 * NEIGHBOR_LIST_SHARE) as usize;
    if bytes <= allowed {
        return Ok(());
    }
    Err(anyhow!(
        "DBSCAN: the neighbour list for this eps needs {} MiB and may take {} MiB of the card: \
         use a smaller eps",
        bytes >> 20,
        allowed >> 20
    ))
}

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
        let links = self.links()?;
        let modularity = communities::modularity(links.view(), &labels_for_q, 1.0) as f32;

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

    /// A copy of the live graph's links: CSR, both directions of every edge.
    pub fn links(&self) -> Result<OwnedLinks> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for the links: {e}"))?;
        let offsets = safe_download(&self.edge_row_offsets, self.num_nodes + 1)?;
        let links = offsets[self.num_nodes].max(0) as usize;
        let indices = safe_download(&self.edge_col_indices, links)?;
        let weights = safe_download(&self.edge_weights, links)?;
        Ok(OwnedLinks {
            offsets,
            indices,
            weights,
        })
    }

    pub fn run_dbscan_clustering(&mut self, eps: f32, min_pts: i32) -> Result<Vec<i32>> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for DBSCAN: {}", e))?;

        info!("Running REAL DBSCAN clustering on GPU");

        let block_size = 256;
        let grid_size = (self.num_nodes as u32).div_ceil(block_size);

        let mut labels = vec![0i32; self.num_nodes];
        let mut neighbor_counts = vec![0i32; self.num_nodes];

        let d_labels = DeviceBuffer::from_slice(&labels)?;
        let d_neighbor_counts = DeviceBuffer::from_slice(&neighbor_counts)?;
        let mut d_neighbor_offsets = DeviceBuffer::from_slice(&neighbor_counts)?;

        let clustering_mod = self
            .clustering_module
            .as_ref()
            .ok_or(anyhow!("Clustering PTX module not loaded"))?;
        let find_neighbors_kernel = clustering_mod.get_function("dbscan_find_neighbors_kernel")?;

        // Two passes: the first stores nothing and counts, the second fills lists of that size.
        let mut d_neighbors = DeviceBuffer::from_slice(&[0i32])?;
        for max_neighbors in [0, self.num_nodes as i32] {
            if max_neighbors > 0 {
                d_neighbor_counts.copy_to(&mut neighbor_counts)?;
                let (offsets, total) = neighbor_offsets(&neighbor_counts)?;
                d_neighbor_offsets.copy_from(&offsets)?;
                drop(d_neighbors);
                let (free, _) = cust::memory::mem_get_info()?;
                neighbor_list_fits(total, free)?;
                // SAFETY: the second pass writes each point's entries before anything reads them:
                // it fills from the point's offset as many as the first pass counted, and the
                // later kernels read no further than that count.
                d_neighbors = unsafe { DeviceBuffer::uninitialized(total.max(1))? };
            }
            // SAFETY: DBSCAN neighbor finding kernel launch is safe because:
            // 1. pos_in_* contain valid position data for num_nodes nodes
            // 2. d_neighbor_counts and d_neighbor_offsets hold num_nodes entries
            // 3. a point stores at most max_neighbors indices, from its offset: none in the
            //    first pass, and in the second no more than the first counted for it, for which
            //    d_neighbors has room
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
                    max_neighbors
                ))?;
            }
            self.stream.synchronize()?;
        }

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

        // IDs only fall and reach at least one point further each sweep, so this many settle any
        // graph of num_nodes points, the last of them changing nothing.
        let mut settled = false;
        for _sweep in 0..=self.num_nodes {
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
                settled = true;
                break;
            }
        }
        if !settled {
            return Err(anyhow!("DBSCAN: the labels did not settle"));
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

    /// Keep the communities that the cohesion force pulls together up to date, without waiting for
    /// them: take over what a finished search found, then start one if it is due (none yet for this
    /// graph, its weights and these settings, or the last one failed a while ago). A layout at rest
    /// on an unchanged graph searches nothing.
    ///
    /// One search runs at a time. If weights or settings change meanwhile its result is still used,
    /// until the next search, which starts right after, brings a newer one: during a stream of
    /// changes the groups lag but never go missing. Only when nodes may have other numbers is a
    /// search given up (`invalidate_node_indexed_state`).
    pub(super) fn follow_communities(&mut self, cohesion: bool) -> Result<()> {
        if let Some(found) = self.community_search.done() {
            self.take_over(found)?;
        }
        let due = self.last_cohesion_refresh_iter.is_none_or(|last| {
            self.community_search_failed
                && self.iteration - last >= self.cohesion_refresh_interval as i32
        });
        if !cohesion || !due || self.community_search.is_searching() {
            return Ok(());
        }
        // Also when it fails: the next change or the next interval tries again, not every step.
        self.last_cohesion_refresh_iter = Some(self.iteration);
        self.community_search_failed = true;
        if self.num_nodes == 0 || self.num_edges == 0 {
            self.community_count_active = 0;
            self.community_search_failed = false;
            return Ok(());
        }
        let leiden = !self.clustering_algorithm.eq_ignore_ascii_case("louvain");
        let search = Search::start(
            self.links()?,
            self.clustering_resolution,
            leiden,
            self.clustering_iterations,
            self.last_communities.clone(),
        )?;
        self.community_search.begin(search);
        Ok(())
    }

    pub(super) fn take_over(&mut self, found: Option<Communities>) -> Result<()> {
        let Some(found) = found else {
            return Err(anyhow!(
                "the community search panicked; the groups stay as they were"
            ));
        };
        if found.labels.len() != self.num_nodes {
            return Err(anyhow!("communities of another graph"));
        }
        self.last_communities.clone_from(&found.labels);
        // A single community, or one per node, has nothing to pull together.
        let count = found.sizes.len();
        if count <= 1 || count == self.num_nodes {
            self.community_count_active = 0;
            self.community_search_failed = false;
            return Ok(());
        }
        safe_upload(&mut self.cluster_assignments, &found.labels)?;
        self.community_count_active = count;
        self.community_search_failed = false;
        info!(
            "[Cohesion] {count} communities, modularity {:.4}, {} rounds",
            found.modularity, found.rounds
        );
        Ok(())
    }

    /// Set the live community-cohesion detector parameters at runtime.
    ///
    /// The cohesion force supports only the discrete community detectors
    /// (`leiden` default, `louvain` optional); any other value falls back to
    /// `leiden`. Clearing `last_cohesion_refresh_iter` makes the next physics step
    /// start a search, so a change takes effect as soon as it is done instead of waiting
    /// out the refresh cadence.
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
        self.last_communities.clear();

        info!(
            "[CohesionDetector] params updated: algorithm={}, resolution={:.3}, iterations={}",
            algo, resolution, iterations
        );
    }
}

#[cfg(test)]
mod neighbor_list_tests {
    use super::{neighbor_list_fits, neighbor_offsets};

    #[test]
    fn a_list_that_would_take_more_than_its_share_of_the_card_is_refused() {
        // 1,000 pairs are 4,000 bytes: half of 8,000.
        assert!(neighbor_list_fits(1_000, 8_000).is_ok());
        let why = neighbor_list_fits(1_001, 8_000).unwrap_err().to_string();
        assert!(why.contains("use a smaller eps"), "{why}");
        assert!(neighbor_list_fits(usize::MAX, 8_000).is_err());
    }

    #[test]
    fn lists_are_as_long_as_the_points_have_neighbours() {
        let (offsets, total) = neighbor_offsets(&[200, 0, 3]).unwrap();
        assert_eq!((offsets, total), (vec![0, 200, 200], 203));
    }

    #[test]
    fn more_pairs_than_the_kernels_can_index_are_refused_in_words() {
        let why = neighbor_offsets(&[i32::MAX, 1]).unwrap_err().to_string();
        assert!(why.contains("smaller eps"), "{why}");
    }
}
