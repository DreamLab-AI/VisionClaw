//! K-means, LOF and Z-score, all launched from the clustering PTX module.

use super::construction::UnifiedGPUCompute;
use super::types::{GpuKMeansMetricsOutput, GpuKMeansOutput};
use anyhow::{anyhow, Result};
use cust::context::Context;
use cust::launch;
use cust::memory::{CopyDestination, DeviceBuffer};
use log::info;

/// Safe download: allocate buffer matching device buffer size, copy, then truncate
/// to the requested logical size. Avoids panics from overallocated device buffers.
pub(crate) fn safe_download<T: Default + Clone + cust::memory::DeviceCopy>(
    device_buf: &DeviceBuffer<T>,
    logical_size: usize,
) -> Result<Vec<T>> {
    let mut full = vec![T::default(); device_buf.len()];
    device_buf.copy_to(&mut full)?;
    full.truncate(logical_size);
    Ok(full)
}

/// Safe upload: pad host slice to match device buffer size if needed.
/// Avoids panics when device buffers are overallocated (e.g. 1.5x growth).
pub(crate) fn safe_upload<T: Default + Clone + cust::memory::DeviceCopy>(
    device_buf: &mut DeviceBuffer<T>,
    data: &[T],
) -> Result<()> {
    if data.len() == device_buf.len() {
        device_buf.copy_from(data)?;
    } else {
        let mut padded = data.to_vec();
        padded.resize(device_buf.len(), T::default());
        device_buf.copy_from(&padded)?;
    }
    Ok(())
}

/// Largest neighbourhood the LOF kernels take (`LOF_MAX_K` in `gpu_clustering_kernels.cu`).
const LOF_MAX_K: i32 = 32;
/// Neighbours stored per node, leaving room for ties at the k-th distance (`LOF_ROW` there).
const LOF_ROW: usize = 64;

/// One LOF run, by buffer slot.
pub struct LofOutliers {
    pub scores: Vec<f32>,
    /// Local reachability density; 0 for a node with no neighbour in range.
    pub densities: Vec<f32>,
    /// Slots whose score is above the threshold.
    pub outliers: Vec<usize>,
}

/// The index at which the running sum of `weights` passes `draw` (in [0, 1)) of their total.
/// Non-finite weights count as nothing; with no weight at all the answer is 0.
fn weighted_pick(weights: &[f32], draw: f64) -> usize {
    let weight = |w: f32| if w.is_finite() { f64::from(w) } else { 0.0 };
    let target = draw * weights.iter().map(|&w| weight(w)).sum::<f64>();
    let mut sum = 0.0;
    let mut last = 0;
    for (i, &w) in weights.iter().enumerate() {
        if weight(w) > 0.0 {
            last = i;
            sum += weight(w);
            if sum > target {
                break;
            }
        }
    }
    last
}

impl UnifiedGPUCompute {
    /// The module every analytics kernel is launched from. Community cohesion
    /// takes its centroids from here too, so there is one copy of each kernel.
    pub(super) fn analytics_module(&self) -> Result<&cust::module::Module> {
        self.clustering_module
            .as_ref()
            .ok_or_else(|| anyhow!("Clustering PTX module not loaded; analytics cannot run"))
    }

    /// The graph node id held by each buffer slot. Read it under the same lock as the results it
    /// names: a copy kept from an earlier run misnames nodes after a graph change. An engine
    /// whose ids were never uploaded (all zero) is an error, because a slot is not a node id.
    pub fn slot_node_ids(&self) -> Result<Vec<u32>> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for node ids: {}", e))?;
        let ids = safe_download(&self.node_graph_id, self.num_nodes)?;
        if ids.len() > 1 && ids.iter().all(|&id| id == 0) {
            return Err(anyhow!("no node id map was uploaded for this graph"));
        }
        Ok(ids.into_iter().map(|id| id as u32).collect())
    }

    pub fn run_kmeans_clustering_with_metrics(
        &mut self,
        num_clusters: usize,
        max_iterations: u32,
        tolerance: f32,
        seed: u32,
    ) -> Result<GpuKMeansMetricsOutput> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for k-means: {}", e))?;

        if num_clusters > self.max_clusters {
            return Err(anyhow!(
                "Too many clusters requested: {} > {}",
                num_clusters,
                self.max_clusters
            ));
        }

        // K-means writes over the labels the cohesion force reads: no cohesion until the next step
        // has the communities searched again.
        self.community_count_active = 0;
        self.last_cohesion_refresh_iter = None;

        let block_size = 256;
        let grid_size = (self.num_nodes as u32).div_ceil(block_size);
        self.seed_centroids(num_clusters, seed)?;
        let module = self.analytics_module()?;

        let mut prev_inertia = f32::INFINITY;
        let mut final_inertia = 0.0f32;
        let mut converged = false;
        let mut actual_iterations = 0u32;

        for iteration in 0..max_iterations {
            actual_iterations = iteration + 1;

            let assign_kernel = module.get_function("assign_clusters_kernel")?;
            let stream = &self.stream;
            unsafe {
                launch!(
                    assign_kernel<<<grid_size, block_size, 0, stream>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    self.centroids_x.as_device_ptr(),
                    self.centroids_y.as_device_ptr(),
                    self.centroids_z.as_device_ptr(),
                    self.cluster_assignments.as_device_ptr(),
                    self.distances_to_centroid.as_device_ptr(),
                    self.num_nodes as i32,
                    num_clusters as i32
                ))?;
            }

            let update_kernel = module.get_function("update_centroids_kernel")?;
            let centroid_shared_memory = block_size * (3 * 4 + 4);
            let stream = &self.stream;
            unsafe {
                launch!(
                    update_kernel<<<num_clusters as u32, block_size, centroid_shared_memory, stream>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    self.cluster_assignments.as_device_ptr(),
                    self.centroids_x.as_device_ptr(),
                    self.centroids_y.as_device_ptr(),
                    self.centroids_z.as_device_ptr(),
                    self.cluster_sizes.as_device_ptr(),
                    self.num_nodes as i32,
                    num_clusters as i32
                ))?;
            }

            let inertia_kernel = module.get_function("compute_inertia_kernel")?;
            let inertia_shared_memory = block_size * 4;
            let stream = &self.stream;
            unsafe {
                launch!(
                    inertia_kernel<<<grid_size, block_size, inertia_shared_memory, stream>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    self.centroids_x.as_device_ptr(),
                    self.centroids_y.as_device_ptr(),
                    self.centroids_z.as_device_ptr(),
                    self.cluster_assignments.as_device_ptr(),
                    self.partial_inertia.as_device_ptr(),
                    self.num_nodes as i32
                ))?;
            }

            self.stream.synchronize()?;

            let partial_inertias = safe_download(&self.partial_inertia, grid_size as usize)?;

            let current_inertia: f32 = partial_inertias.iter().sum();
            final_inertia = current_inertia;

            if (prev_inertia - current_inertia).abs() < tolerance {
                info!(
                    "K-means converged at iteration {} with inertia {:.4}",
                    iteration, current_inertia
                );
                converged = true;
                break;
            }

            prev_inertia = current_inertia;
        }

        let assignments = safe_download(&self.cluster_assignments, self.num_nodes)?;

        let centroids_x = safe_download(&self.centroids_x, num_clusters)?;
        let centroids_y = safe_download(&self.centroids_y, num_clusters)?;
        let centroids_z = safe_download(&self.centroids_z, num_clusters)?;

        let centroids: Vec<(f32, f32, f32)> = centroids_x
            .into_iter()
            .zip(centroids_y)
            .zip(centroids_z)
            .map(|((x, y), z)| (x, y, z))
            .collect();

        Ok((
            assignments,
            centroids,
            final_inertia,
            actual_iterations,
            converged,
        ))
    }

    /// k-means++ seeding: the first centroid is a random node, each later one a node drawn with
    /// probability proportional to its squared distance from the centroids so far.
    ///
    /// The kernel fills those distances and the draw runs on the host, where a 64-bit running
    /// sum always lands on a node; the kernel-side scan accumulates in 32 bits and can fall short
    /// of its target, which leaves the previous run's centroid in place.
    fn seed_centroids(&mut self, num_clusters: usize, seed: u32) -> Result<()> {
        let block_size = 256;
        let grid_size = (self.num_nodes as u32).div_ceil(block_size);
        let mut state = u64::from(seed);
        let mut chosen = [Vec::new(), Vec::new(), Vec::new()];
        let positions = [
            safe_download(&self.pos_in_x, self.num_nodes)?,
            safe_download(&self.pos_in_y, self.num_nodes)?,
            safe_download(&self.pos_in_z, self.num_nodes)?,
        ];
        for centroid in 0..num_clusters {
            let kernel = self
                .analytics_module()?
                .get_function("init_centroids_kernel")?;
            let stream = &self.stream;
            // SAFETY: position buffers and min_distances hold num_nodes elements, the centroid
            // buffers and selected_nodes hold max_clusters (checked by the caller), and the
            // kernel bounds-checks its index against num_nodes.
            unsafe {
                launch!(
                    kernel<<<grid_size, block_size, 0, stream>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    self.centroids_x.as_device_ptr(),
                    self.centroids_y.as_device_ptr(),
                    self.centroids_z.as_device_ptr(),
                    self.min_distances.as_device_ptr(),
                    self.selected_nodes.as_device_ptr(),
                    self.num_nodes as i32,
                    num_clusters as i32,
                    centroid as i32,
                    seed
                ))?;
            }
            self.stream.synchronize()?;

            let node = if centroid == 0 {
                safe_download(&self.selected_nodes, 1)?[0] as usize
            } else {
                // 64-bit LCG, so one seed gives one clustering.
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let draw = (state >> 11) as f64 / (1u64 << 53) as f64;
                weighted_pick(&safe_download(&self.min_distances, self.num_nodes)?, draw)
            };
            for (axis, position) in chosen.iter_mut().zip(&positions) {
                axis.push(position[node]);
            }
            safe_upload(&mut self.centroids_x, &chosen[0])?;
            safe_upload(&mut self.centroids_y, &chosen[1])?;
            safe_upload(&mut self.centroids_z, &chosen[2])?;
        }
        Ok(())
    }

    /// Local Outlier Factor of every node by its layout position: about 1 for a node as densely
    /// surrounded as its neighbours, above 1 for a sparser one.
    ///
    /// Neighbours are exact: all pairs are compared, so no spatial grid has to match the layout's
    /// scale. `radius` limits how far a neighbour may be (`None` = no limit) and `threshold` is
    /// the score above which a node is an outlier; neither stands in for the other.
    /// `k_neighbors` is clamped to `1..=32`, the kernels' limit (`LOF_MAX_K`).
    pub fn detect_lof_outliers(
        &mut self,
        k_neighbors: i32,
        radius: Option<f32>,
        threshold: f32,
    ) -> Result<LofOutliers> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for LOF: {}", e))?;
        let n = self.num_nodes;
        if n == 0 {
            return Err(anyhow!("LOF needs at least one node"));
        }
        let k = k_neighbors.clamp(1, LOF_MAX_K);
        let module = self.analytics_module()?;
        let knn = module.get_function("lof_knn_kernel")?;
        let density = module.get_function("lof_density_kernel")?;
        let score = module.get_function("lof_score_kernel")?;

        let d_neighbours: DeviceBuffer<i32> = DeviceBuffer::zeroed(n * LOF_ROW)?;
        let d_distances: DeviceBuffer<f32> = DeviceBuffer::zeroed(n * LOF_ROW)?;
        let d_counts: DeviceBuffer<i32> = DeviceBuffer::zeroed(n)?;

        let block_size = 256;
        let grid_size = (n as u32).div_ceil(block_size);
        let stream = &self.stream;
        // SAFETY: the position, lof_scores and local_densities buffers hold at least n elements,
        // the three temporaries are sized above to the kernels' row length (LOF_ROW), and each
        // kernel bounds-checks its index against n. Launches on one stream run in order, so each
        // stage reads the finished output of the one before.
        unsafe {
            launch!(knn<<<grid_size, block_size, 0, stream>>>(
                self.pos_in_x.as_device_ptr(),
                self.pos_in_y.as_device_ptr(),
                self.pos_in_z.as_device_ptr(),
                d_neighbours.as_device_ptr(),
                d_distances.as_device_ptr(),
                d_counts.as_device_ptr(),
                n as i32,
                k,
                radius.unwrap_or(f32::INFINITY)
            ))?;
            launch!(density<<<grid_size, block_size, 0, stream>>>(
                d_neighbours.as_device_ptr(),
                d_distances.as_device_ptr(),
                d_counts.as_device_ptr(),
                self.local_densities.as_device_ptr(),
                n as i32
            ))?;
            launch!(score<<<grid_size, block_size, 0, stream>>>(
                d_neighbours.as_device_ptr(),
                d_counts.as_device_ptr(),
                self.local_densities.as_device_ptr(),
                self.lof_scores.as_device_ptr(),
                n as i32
            ))?;
        }
        self.stream.synchronize()?;

        let scores = safe_download(&self.lof_scores, n)?;
        Ok(LofOutliers {
            outliers: (0..n).filter(|&slot| scores[slot] > threshold).collect(),
            densities: safe_download(&self.local_densities, n)?,
            scores,
        })
    }

    pub fn run_zscore_anomaly_detection(&mut self, feature_data: &[f32]) -> Result<Vec<f32>> {
        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for z-scores: {}", e))?;
        if feature_data.len() != self.num_nodes {
            return Err(anyhow!(
                "Feature data size {} doesn't match number of nodes {}",
                feature_data.len(),
                self.num_nodes
            ));
        }
        safe_upload(&mut self.feature_values, feature_data)?;

        let n = self.num_nodes as f64;
        let mean = feature_data.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
        let variance = feature_data
            .iter()
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / n;

        let block_size = 256;
        let grid_size = (self.num_nodes as u32).div_ceil(block_size);
        let kernel = self
            .analytics_module()?
            .get_function("compute_zscore_kernel")?;
        let stream = &self.stream;
        // SAFETY: feature_values was filled above and zscore_values holds num_nodes elements;
        // the kernel bounds-checks its index and handles a zero deviation.
        unsafe {
            launch!(
                kernel<<<grid_size, block_size, 0, stream>>>(
                self.feature_values.as_device_ptr(),
                self.zscore_values.as_device_ptr(),
                mean as f32,
                variance.sqrt() as f32,
                self.num_nodes as i32
            ))?;
        }
        self.stream.synchronize()?;

        let scores = safe_download(&self.zscore_values, self.num_nodes)?;
        // Scores have always been reported within ten deviations.
        Ok(scores.into_iter().map(|z| z.clamp(-10.0, 10.0)).collect())
    }

    pub fn run_kmeans_clustering(
        &mut self,
        num_clusters: usize,
        max_iterations: u32,
        tolerance: f32,
        seed: u32,
    ) -> Result<GpuKMeansOutput> {
        self.run_kmeans_clustering_with_metrics(num_clusters, max_iterations, tolerance, seed)
            .map(|(assignments, centroids, inertia, _, _)| (assignments, centroids, inertia))
    }
}

#[cfg(test)]
mod tests {
    use super::weighted_pick;

    #[test]
    fn weighted_pick_skips_weightless_entries_and_never_runs_off_the_end() {
        assert_eq!(weighted_pick(&[0.0, 1.0, 0.0, 3.0], 0.0), 1);
        assert_eq!(weighted_pick(&[0.0, 1.0, 0.0, 3.0], 0.24), 1);
        assert_eq!(weighted_pick(&[0.0, 1.0, 0.0, 3.0], 0.26), 3);
        assert_eq!(weighted_pick(&[1.0, 3.0, 0.0], 0.999_999_999), 1);
        assert_eq!(weighted_pick(&[f32::NAN, 2.0], 0.5), 1);
        assert_eq!(weighted_pick(&[0.0, 0.0], 0.5), 0);
    }
}

#[cfg(test)]
mod gpu_tests {
    //! Against a real device; positions are generated here, never by a kernel.
    use super::*;
    use crate::utils::ptx::{load_ptx_module_sync, PTXModule};

    fn lcg(seed: &mut u64) -> f32 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*seed >> 40) as f32) / (1u64 << 24) as f32
    }

    fn engine(points: &[[f32; 3]], with_clustering: bool) -> UnifiedGPUCompute {
        let n = points.len();
        // Kept for the life of the process: the engine needs the primary context current.
        std::mem::forget(
            visionclaw_gpu::test_device::context("engine")
                .expect("only ignored tests use this engine"),
        );
        let unified = load_ptx_module_sync(PTXModule::VisionflowUnified).expect("unified PTX");
        let clustering =
            load_ptx_module_sync(PTXModule::GpuClusteringKernels).expect("clustering PTX");
        let mut gpu = UnifiedGPUCompute::new_with_modules(
            n,
            n,
            &unified,
            with_clustering.then_some(clustering.as_str()),
        )
        .expect("engine");
        let axis = |a: usize| -> Vec<f32> { points.iter().map(|p| p[a]).collect() };
        gpu.upload_positions(&axis(0), &axis(1), &axis(2))
            .expect("positions");
        gpu
    }

    /// 600 nodes in a disc of radius 150 on the z = 0 plane (the oracle is planar) of a layout
    /// with boundsSize 400, and node 600 alone near its edge.
    fn disc_with_an_outlier() -> Vec<[f32; 3]> {
        let mut seed = 11u64;
        let mut points: Vec<[f32; 3]> = (0..600)
            .map(|_| {
                let r = 150.0 * lcg(&mut seed).sqrt();
                let a = std::f32::consts::TAU * lcg(&mut seed);
                [r * a.cos(), r * a.sin(), 0.0]
            })
            .collect();
        points.push([380.0, 380.0, 0.0]);
        points
    }

    fn oracle(points: &[[f32; 3]], k: usize) -> Vec<f64> {
        let plane: Vec<visionclaw_analytics_oracle::Pt> = points
            .iter()
            .map(|p| [f64::from(p[0]), f64::from(p[1])])
            .collect();
        visionclaw_analytics_oracle::lof(&plane, k)
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn the_default_request_finds_a_planted_outlier_as_the_oracle_does() {
        let points = disc_with_an_outlier();
        // What `POST /analytics/anomaly/detect {"method":"lof"}` asks for: k 20, no radius, 1.5.
        let run = engine(&points, true)
            .detect_lof_outliers(20, None, 1.5)
            .expect("lof");
        let expected = oracle(&points, 20);
        let worst = run
            .scores
            .iter()
            .zip(&expected)
            .map(|(&g, &c)| (f64::from(g) - c).abs())
            .fold(0.0, f64::max);
        println!(
            "planted: gpu {:.4} oracle {:.4}; worst difference {worst:.2e}; outliers {:?}",
            run.scores[600], expected[600], run.outliers
        );
        assert!(run.outliers.contains(&600));
        assert_eq!(
            run.outliers,
            (0..points.len())
                .filter(|&i| expected[i] > 1.5)
                .collect::<Vec<_>>()
        );
        assert!(worst < 1e-3, "worst difference {worst}");
        // The threshold used to be passed as the radius, which leaves the outlier no neighbours.
        let within = engine(&points, true)
            .detect_lof_outliers(20, Some(1.5), 1.5)
            .expect("lof");
        assert_eq!(within.scores[600], 1.0);
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn k_above_the_kernel_limit_is_clamped_and_a_radius_only_limits_neighbours() {
        let points = disc_with_an_outlier();
        let mut gpu = engine(&points, true);
        let at_limit = gpu.detect_lof_outliers(32, None, 1.5).unwrap().scores;
        assert_eq!(
            gpu.detect_lof_outliers(1000, None, 1.5).unwrap().scores,
            at_limit
        );
        // Every pair lies within 1,200, so that radius changes nothing.
        assert_eq!(
            gpu.detect_lof_outliers(32, Some(1_200.0), 1.5)
                .unwrap()
                .scores,
            at_limit
        );
        // Nothing lies within 0.001 of anything: no neighbourhood, no opinion.
        let alone = gpu.detect_lof_outliers(20, Some(0.001), 1.5).unwrap();
        assert!(alone.outliers.is_empty());
        assert!(alone.scores.iter().all(|&s| s == 1.0));
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn kmeans_recovers_planted_blobs() {
        let mut seed = 5u64;
        let centres = [[-200.0, 0.0, 0.0], [200.0, 0.0, 50.0], [0.0, 300.0, -80.0]];
        let points: Vec<[f32; 3]> = (0..900)
            .map(|i| centres[i % 3].map(|c: f32| c + (lcg(&mut seed) - 0.5) * 40.0))
            .collect();
        let mut gpu = engine(&points, true);
        let (labels, centroids, inertia, _, converged) = gpu
            .run_kmeans_clustering_with_metrics(3, 100, 0.001, 42)
            .expect("k-means");
        assert!(converged);
        for i in 0..900 {
            assert_eq!(labels[i], labels[i % 3], "node {i}");
        }
        for (blob, centre) in centres.iter().enumerate() {
            let c = centroids[labels[blob] as usize];
            for (got, want) in [c.0, c.1, c.2].iter().zip(centre) {
                assert!((got - want).abs() < 5.0, "blob {blob}: {c:?}");
            }
        }
        // The short form is the same run, less its metrics.
        let short = gpu.run_kmeans_clustering(3, 100, 0.001, 42).unwrap();
        assert_eq!(short.0, labels);
        assert_eq!(short.2, inertia);
    }

    /// Cluster numbers from 1 in order of appearance, 0 for noise, as the engine gives them.
    fn dbscan_reference(points: &[[f32; 3]], eps: f32, neighbours: i32) -> Vec<i32> {
        let plane: Vec<visionclaw_analytics_oracle::Pt> = points
            .iter()
            .map(|p| [f64::from(p[0]), f64::from(p[1])])
            .collect();
        let mut seen = Vec::new();
        // The reference counts the point itself among its neighbours, the kernel does not.
        visionclaw_analytics_oracle::dbscan(&plane, f64::from(eps), neighbours as usize + 1)
            .into_iter()
            .map(|cluster| {
                let Some(cluster) = cluster else { return 0 };
                let at = seen.iter().position(|&c| c == cluster);
                at.unwrap_or_else(|| {
                    seen.push(cluster);
                    seen.len() - 1
                }) as i32
                    + 1
            })
            .collect()
    }

    /// 100 points within eps of each other: each has 99 neighbours, and all of them count.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn dbscan_counts_every_neighbour() {
        let points: Vec<[f32; 3]> = (0..100).map(|i| [i as f32 * 0.001, 0.0, 0.0]).collect();
        let got = engine(&points, true)
            .run_dbscan_clustering(1.0, 80)
            .expect("DBSCAN");
        assert!(got.iter().all(|&label| label == 1), "{got:?}");
    }

    /// A chain far longer than 100 links, its points numbered out of order, is one cluster.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn dbscan_follows_a_long_chain_to_its_end() {
        const N: usize = 1009;
        let points: Vec<[f32; 3]> = (0..N).map(|i| [((i * 389) % N) as f32, 0.0, 0.0]).collect();
        let got = engine(&points, true)
            .run_dbscan_clustering(1.5, 1)
            .expect("DBSCAN");
        assert!(got.iter().all(|&label| label == 1), "{got:?}");
    }

    /// The heaviest list a graph of this size can ask for: every point a neighbour of every
    /// other, 99,990,000 entries.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn dbscan_over_ten_thousand_points_in_one_dense_cluster() {
        const N: usize = 10_000;
        let points: Vec<[f32; 3]> = (0..N).map(|i| [i as f32 * 1e-5, 0.0, 0.0]).collect();
        let mut gpu = engine(&points, true);
        let (free, total) = cust::memory::mem_get_info().expect("card memory");
        let started = std::time::Instant::now();
        let got = gpu.run_dbscan_clustering(1.0, 8).expect("DBSCAN");
        println!(
            "{N} dense points: {:?}; neighbour list {} MiB, card free before it {} MiB of {} MiB",
            started.elapsed(),
            (N * (N - 1) * 4) >> 20,
            free >> 20,
            total >> 20
        );
        assert!(got.iter().all(|&label| label == 1));
    }

    /// Ten thousand links long, the points numbered at random.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn dbscan_follows_a_shuffled_chain_of_ten_thousand_points() {
        const N: usize = 10_000;
        let mut order: Vec<usize> = (0..N).collect();
        let mut seed = 29u64;
        for i in (1..N).rev() {
            order.swap(i, (lcg(&mut seed) * (i + 1) as f32) as usize % (i + 1));
        }
        let points: Vec<[f32; 3]> = order.iter().map(|&i| [i as f32, 0.0, 0.0]).collect();
        let mut gpu = engine(&points, true);
        let started = std::time::Instant::now();
        let got = gpu.run_dbscan_clustering(1.5, 1).expect("DBSCAN");
        println!("shuffled chain of {N} points: {:?}", started.elapsed());
        assert!(got.iter().all(|&label| label == 1));
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn dbscan_does_not_join_clusters_through_a_border_point() {
        // Two 3 x 3 lattices 2.8 apart, and between them a point within 1.5 of one core point of
        // each. Its two neighbours do not make it a core point.
        let lattice = |x: f32| (0..9).map(move |i| [x + (i % 3) as f32, (i / 3) as f32, 0.0]);
        let mut points: Vec<[f32; 3]> = lattice(0.0).collect();
        points.push([3.4, 1.0, 0.0]);
        points.extend(lattice(4.8));
        points.push([50.0, 50.0, 0.0]);
        let want = dbscan_reference(&points, 1.5, 3);
        assert_eq!((want[0], want[9], want[10], want[19]), (1, 1, 2, 0));
        let got = engine(&points, true)
            .run_dbscan_clustering(1.5, 3)
            .expect("DBSCAN");
        assert_eq!(got, want, "two lattices and the point between them");

        // At most 60 points, so no neighbour list is cut short.
        let mut seed = 31u64;
        let mut wrong = Vec::new();
        let mut several = 0;
        for case in 0..60 {
            let points: Vec<[f32; 3]> = (0..60)
                .map(|_| [lcg(&mut seed) * 10.0, lcg(&mut seed) * 10.0, 0.0])
                .collect();
            let (eps, neighbours) = (0.9 + 0.1 * (case % 8) as f32, 3 + case % 4);
            let want = dbscan_reference(&points, eps, neighbours);
            several += usize::from(want.iter().any(|&c| c > 1));
            let got = engine(&points, true)
                .run_dbscan_clustering(eps, neighbours)
                .expect("DBSCAN");
            if got != want {
                wrong.push(case);
            }
        }
        println!("60 random layouts, {several} with several clusters; wrong: {wrong:?}");
        assert!(several > 20);
        assert!(wrong.is_empty(), "wrong: {wrong:?}");
    }

    /// Centroids, sizes and inertia against the same sums done here in f64. The kernels add up
    /// each block's threads pairwise, so a missing barrier shows as a wrong sum.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn kmeans_sums_match_the_host() {
        let mut seed = 23u64;
        for n in [40usize, 300, 5_000] {
            let points: Vec<[f32; 3]> = (0..n)
                .map(|_| [0.0; 3].map(|c: f32| c + 100.0 + lcg(&mut seed) * 300.0))
                .collect();
            let mut gpu = engine(&points, true);
            for run in 0..20 {
                let (labels, centroids, inertia, _, _) = gpu
                    .run_kmeans_clustering_with_metrics(5, 3, 0.0, 100 + run)
                    .expect("k-means");
                let mut sum = [[0f64; 3]; 5];
                let mut size = [0f64; 5];
                for (p, &l) in points.iter().zip(&labels) {
                    size[l as usize] += 1.0;
                    for a in 0..3 {
                        sum[l as usize][a] += f64::from(p[a]);
                    }
                }
                let mut want_inertia = 0f64;
                for (p, &l) in points.iter().zip(&labels) {
                    let c = centroids[l as usize];
                    for (a, c) in [c.0, c.1, c.2].into_iter().enumerate() {
                        want_inertia += (f64::from(p[a]) - f64::from(c)).powi(2);
                    }
                }
                for c in (0..5).filter(|&c| size[c] > 0.0) {
                    let got = [centroids[c].0, centroids[c].1, centroids[c].2];
                    for a in 0..3 {
                        let want = sum[c][a] / size[c];
                        assert!(
                            (f64::from(got[a]) - want).abs() < 0.01,
                            "n {n} run {run} cluster {c} axis {a}: {} vs {want}",
                            got[a]
                        );
                    }
                }
                assert!(
                    (f64::from(inertia) / want_inertia - 1.0).abs() < 1e-4,
                    "n {n} run {run}: inertia {inertia} vs {want_inertia}"
                );
            }
        }
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn zscores_match_the_host_formula() {
        let points = disc_with_an_outlier();
        let feature: Vec<f32> = points.iter().map(|p| p[0].hypot(p[1])).collect();
        let n = feature.len() as f32;
        let mean = feature.iter().sum::<f32>() / n;
        let sd = (feature.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt();
        let z = engine(&points, true)
            .run_zscore_anomaly_detection(&feature)
            .expect("z-scores");
        for (i, &got) in z.iter().enumerate() {
            let want = ((feature[i] - mean) / sd).clamp(-10.0, 10.0);
            assert!((got - want).abs() < 1e-2, "node {i}: {got} vs {want}");
        }
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn a_missing_analytics_module_is_an_error_not_another_kernel() {
        let mut gpu = engine(&disc_with_an_outlier(), false);
        let feature = vec![1.0; gpu.num_nodes];
        for error in [
            gpu.detect_lof_outliers(20, None, 1.5).err(),
            gpu.run_zscore_anomaly_detection(&feature).err(),
            gpu.run_kmeans_clustering(3, 10, 0.001, 42).err(),
        ] {
            let text = error.expect("must fail").to_string();
            assert!(text.contains("Clustering PTX module not loaded"), "{text}");
        }
    }
}
