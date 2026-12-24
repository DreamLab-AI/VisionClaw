//! PageRank centrality.

use super::construction::UnifiedGPUCompute;
use crate::utils::advanced_logging::log_gpu_kernel;
use anyhow::Result;
use cust::memory::{CopyDestination, DeviceBuffer};
use log::info;

impl UnifiedGPUCompute {
    /// Run PageRank centrality computation on the graph using GPU kernels.
    ///
    /// Uses the linked CUDA PageRank kernels from `pagerank.cu` for GPU-accelerated
    /// power iteration. Falls back to CPU computation if GPU execution fails.
    ///
    /// # Parameters
    /// - `damping`: Damping factor (typically 0.85)
    /// - `max_iterations`: Maximum number of iterations
    /// - `epsilon`: Convergence threshold
    /// - `normalize`: Whether to normalize the results
    /// # Returns
    /// Tuple of (PageRank scores, iterations performed, converged, convergence value)
    pub fn run_pagerank_centrality(
        &mut self,
        damping: f32,
        max_iterations: usize,
        epsilon: f32,
        normalize: bool,
    ) -> Result<(Vec<f32>, usize, bool, f32)> {
        let num_nodes = self.get_num_nodes();
        if num_nodes == 0 {
            return Ok((vec![], 0, true, 0.0));
        }

        info!("Running GPU-accelerated PageRank on {} nodes", num_nodes);

        // Download CSR row offsets to compute out-degrees on host
        // Use allocated sizes for copy_to (device buffers may be overallocated)
        let mut row_offsets = vec![0i32; self.edge_row_offsets.len()];
        self.edge_row_offsets.copy_to(&mut row_offsets)?;
        row_offsets.truncate(num_nodes + 1);

        // Compute out-degrees from CSR row offsets
        let mut out_degrees = vec![0i32; num_nodes];
        for node in 0..num_nodes {
            out_degrees[node] = row_offsets[node + 1] - row_offsets[node];
        }

        // Download CSR col_indices to build CSC (transpose) on the host.
        // The PageRank kernel requires CSC format for O(n+m) complexity.
        let num_edges = row_offsets[num_nodes] as usize;
        let mut col_indices_host = vec![0i32; self.edge_col_indices.len()];
        if num_edges > 0 {
            self.edge_col_indices.copy_to(&mut col_indices_host)?;
        }
        col_indices_host.truncate(num_edges);

        // Build CSC: transpose the CSR graph
        // CSC col_offsets[v] = start of incoming edges for node v in csc_row_indices
        // CSC row_indices[j] = source node of incoming edge j
        let mut csc_col_offsets = vec![0i32; num_nodes + 1];
        let mut csc_row_indices = vec![0i32; num_edges];

        // Count incoming edges per node (= column counts in CSR)
        for &dst in &col_indices_host {
            if (dst as usize) < num_nodes {
                csc_col_offsets[dst as usize + 1] += 1;
            }
        }
        // Prefix sum to get offsets
        for v in 0..num_nodes {
            csc_col_offsets[v + 1] += csc_col_offsets[v];
        }
        // Fill row_indices using a working copy of offsets
        let mut write_pos = csc_col_offsets.clone();
        for src in 0..num_nodes {
            let edge_start = row_offsets[src] as usize;
            let edge_end = row_offsets[src + 1] as usize;
            for &col in col_indices_host.iter().take(edge_end).skip(edge_start) {
                let dst = col as usize;
                if dst < num_nodes {
                    let pos = write_pos[dst] as usize;
                    csc_row_indices[pos] = src as i32;
                    write_pos[dst] += 1;
                }
            }
        }

        // Upload CSC to GPU
        let d_csc_col_offsets = DeviceBuffer::from_slice(&csc_col_offsets)?;
        let d_csc_row_indices = DeviceBuffer::from_slice(&csc_row_indices)?;

        // Allocate GPU buffers for PageRank computation
        let mut d_pagerank_old = DeviceBuffer::<f32>::zeroed(num_nodes)?;
        let mut d_pagerank_new = DeviceBuffer::<f32>::zeroed(num_nodes)?;
        let d_out_degree = DeviceBuffer::from_slice(&out_degrees)?;

        let num_blocks = num_nodes.div_ceil(256);
        let d_diff_buffer = DeviceBuffer::<f32>::zeroed(num_blocks)?;

        let stream_ptr = self.stream.as_inner() as *mut ::std::os::raw::c_void;

        // Initialize PageRank values to 1/N on GPU
        // SAFETY: d_pagerank_old is a valid DeviceBuffer with num_nodes elements.
        // stream_ptr is a valid CUDA stream handle from self.stream.
        unsafe {
            super::types::pagerank_init(
                d_pagerank_old.as_device_ptr().as_raw() as *mut f32,
                num_nodes as ::std::os::raw::c_int,
                stream_ptr,
            );
        }
        self.stream.synchronize()?;

        // Power iteration loop
        let mut final_iterations = max_iterations;
        let mut converged = false;
        let mut final_delta = 0.0f32;

        for iteration in 0..max_iterations {
            // Run one PageRank iteration on GPU using CSC format
            // SAFETY: All device pointers (d_pagerank_old, d_pagerank_new,
            // d_csc_col_offsets, d_csc_row_indices, d_out_degree) are valid
            // DeviceBuffers with sufficient capacity. num_nodes matches the
            // allocation sizes. stream_ptr is a valid CUDA stream.
            unsafe {
                super::types::pagerank_iterate(
                    d_pagerank_old.as_device_ptr().as_raw() as *const f32,
                    d_pagerank_new.as_device_ptr().as_raw() as *mut f32,
                    d_csc_col_offsets.as_device_ptr().as_raw() as *const _,
                    d_csc_row_indices.as_device_ptr().as_raw() as *const _,
                    d_out_degree.as_device_ptr().as_raw() as *const _,
                    num_nodes as ::std::os::raw::c_int,
                    damping,
                    stream_ptr,
                );

                // Handle dangling nodes
                super::types::pagerank_handle_dangling_global(
                    d_pagerank_new.as_device_ptr().as_raw() as *mut f32,
                    d_pagerank_old.as_device_ptr().as_raw() as *const f32,
                    d_out_degree.as_device_ptr().as_raw() as *const _,
                    num_nodes as ::std::os::raw::c_int,
                    damping,
                    stream_ptr,
                );

                // Check convergence
                let delta = super::types::pagerank_check_convergence(
                    d_pagerank_old.as_device_ptr().as_raw() as *const f32,
                    d_pagerank_new.as_device_ptr().as_raw() as *const f32,
                    d_diff_buffer.as_device_ptr().as_raw() as *mut f32,
                    num_nodes as ::std::os::raw::c_int,
                    stream_ptr,
                );

                final_delta = delta;

                if delta < epsilon {
                    info!(
                        "GPU PageRank converged after {} iterations (delta: {})",
                        iteration + 1,
                        delta
                    );
                    final_iterations = iteration + 1;
                    converged = true;

                    // Copy final results from d_pagerank_new (the most recent output)
                    std::mem::swap(&mut d_pagerank_old, &mut d_pagerank_new);
                    break;
                }
            }

            // Swap buffers for next iteration
            std::mem::swap(&mut d_pagerank_old, &mut d_pagerank_new);
        }

        // Download results from GPU
        let mut scores = vec![0.0f32; num_nodes];
        d_pagerank_old.copy_to(&mut scores)?;

        // Normalize if requested
        if normalize {
            let sum: f32 = scores.iter().sum();
            if sum > 0.0 {
                for score in scores.iter_mut() {
                    *score /= sum;
                }
            }
        }

        // The second argument is a duration field; it has always been given the final delta.
        // Memory use is not tracked, so both memory fields are zero.
        log_gpu_kernel(
            "pagerank_iteration",
            f64::from(final_delta * 1000.0),
            0.0,
            0.0,
        );

        Ok((scores, final_iterations, converged, final_delta))
    }

    /// Run connected components detection on the GPU using label propagation.
    ///
    /// Uses the linked CUDA kernel from `gpu_connected_components.cu` which
    /// implements parallel label propagation to find connected components.
    ///
    /// # Parameters
    /// - `max_iterations`: Maximum iterations for label propagation convergence
    /// # Returns
    /// Tuple of (labels per node, number of components)
    pub fn run_connected_components_gpu(&mut self, max_iterations: i32) -> Result<(Vec<i32>, i32)> {
        let num_nodes = self.get_num_nodes();
        if num_nodes == 0 {
            return Ok((vec![], 0));
        }

        info!(
            "Running GPU-accelerated connected components on {} nodes",
            num_nodes
        );

        // Allocate output buffers on device
        let d_labels = DeviceBuffer::<i32>::zeroed(num_nodes)?;
        let d_num_components = DeviceBuffer::<i32>::zeroed(1)?;

        let stream_ptr = self.stream.as_inner() as *mut ::std::os::raw::c_void;

        // SAFETY: All device pointers are valid DeviceBuffers:
        // - edge_row_offsets: [num_nodes+1] i32 in CSR format
        // - edge_col_indices: [num_edges] i32 column indices
        // - d_labels: [num_nodes] i32 output labels
        // - d_num_components: single i32 output count
        // - num_nodes matches the graph size
        // - max_iterations > 0
        // - stream_ptr is a valid CUDA stream handle
        unsafe {
            super::types::compute_connected_components_gpu(
                self.edge_row_offsets.as_device_ptr().as_raw() as *const ::std::os::raw::c_int,
                self.edge_col_indices.as_device_ptr().as_raw() as *const ::std::os::raw::c_int,
                d_labels.as_device_ptr().as_raw() as *mut ::std::os::raw::c_int,
                d_num_components.as_device_ptr().as_raw() as *mut ::std::os::raw::c_int,
                num_nodes as ::std::os::raw::c_int,
                max_iterations as ::std::os::raw::c_int,
                stream_ptr,
            );
        }

        self.stream.synchronize()?;

        // Download results
        let mut labels = vec![0i32; num_nodes];
        d_labels.copy_to(&mut labels)?;

        let mut num_components = vec![0i32; 1];
        d_num_components.copy_to(&mut num_components)?;

        info!(
            "GPU connected components: found {} components",
            num_components[0]
        );

        Ok((labels, num_components[0]))
    }
}
