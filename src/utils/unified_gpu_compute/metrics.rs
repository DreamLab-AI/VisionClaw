//! PageRank centrality.

use super::construction::UnifiedGPUCompute;
use crate::utils::advanced_logging::log_gpu_kernel;
use anyhow::{anyhow, Result};
use cust::context::Context;
use cust::memory::{CopyDestination, DeviceBuffer};
use log::info;

/// Written to the component count before the call, so that a call which writes none is an error.
const NOT_RUN: i32 = i32::MIN;

/// The component count, or the CUDA error that `compute_connected_components_gpu` gives as a
/// negative one.
fn component_count(raw: i32) -> Result<i32> {
    match raw {
        NOT_RUN => Err(anyhow!(
            "connected components did not run: no count was written"
        )),
        1.. => Ok(raw),
        _ => Err(anyhow!(
            "connected components: CUDA error {}",
            -i64::from(raw)
        )),
    }
}

/// The sweeps label propagation took. Labels that were still changing at the limit are not
/// components, so that is an error.
fn sweeps_taken(raw: i32, limit: i32) -> Result<u32> {
    u32::try_from(raw).map_err(|_| {
        anyhow!("connected components did not settle within {limit} sweeps: raise maxIterations")
    })
}

/// The change of one iteration, or the CUDA error that `pagerank_check_convergence` gives as a
/// negative one, for itself and for every call before it.
fn pagerank_delta(raw: f32) -> Result<f32> {
    if raw >= 0.0 {
        Ok(raw)
    } else if raw.is_nan() {
        Err(anyhow!("PageRank: the scores are not numbers"))
    } else {
        Err(anyhow!("PageRank: CUDA error {}", -raw))
    }
}

impl UnifiedGPUCompute {
    /// Run PageRank centrality computation on the graph using GPU kernels.
    ///
    /// Uses the linked CUDA PageRank kernels from `pagerank.cu` for GPU-accelerated
    /// power iteration. A failed CUDA call is an error; there is no CPU computation behind it.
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

        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for PageRank: {}", e))?;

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
                let delta = pagerank_delta(super::types::pagerank_check_convergence(
                    d_pagerank_old.as_device_ptr().as_raw() as *const f32,
                    d_pagerank_new.as_device_ptr().as_raw() as *const f32,
                    d_diff_buffer.as_device_ptr().as_raw() as *mut f32,
                    num_nodes as ::std::os::raw::c_int,
                    stream_ptr,
                ))?;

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

        // The scores share out a total of 1, so none at all means that nothing ran.
        let sum: f32 = scores.iter().sum();
        if !(sum.is_finite() && sum > 0.0) {
            return Err(anyhow!("PageRank gave no scores: their sum is {sum}"));
        }

        // Normalize if requested
        if normalize {
            for score in scores.iter_mut() {
                *score /= sum;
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
    /// - `max_iterations`: the most sweeps to take; `None` for as many as this graph can need
    ///
    /// # Returns
    /// Tuple of (labels per node, number of components, sweeps taken)
    ///
    /// # Errors
    /// Also if the labels are still changing after `max_iterations` sweeps.
    pub fn run_connected_components_gpu(
        &mut self,
        max_iterations: Option<u32>,
    ) -> Result<(Vec<i32>, i32, u32)> {
        let num_nodes = self.get_num_nodes();
        if num_nodes == 0 {
            return Ok((vec![], 0, 0));
        }
        // A sweep carries the lowest label at least one link further, so the longest path, at
        // most `num_nodes - 1` links, and one sweep to see that nothing changes, always do.
        let limit = max_iterations.map_or_else(|| num_nodes, |limit| limit as usize);
        let max_iterations = i32::try_from(limit).unwrap_or(i32::MAX);
        let mut sweeps = -1;

        let _ctx = Context::new(self.device)
            .map_err(|e| anyhow!("Failed to set CUDA context for connected components: {}", e))?;

        info!(
            "Running GPU-accelerated connected components on {} nodes",
            num_nodes
        );

        let d_labels = DeviceBuffer::<i32>::zeroed(num_nodes)?;
        // On the host: the wrapper copies the count off the device itself.
        let mut num_components = NOT_RUN;

        let stream_ptr = self.stream.as_inner() as *mut ::std::os::raw::c_void;

        // SAFETY: All device pointers are valid DeviceBuffers and the count is on this stack:
        // - edge_row_offsets: [num_nodes+1] i32 in CSR format
        // - edge_col_indices: [num_edges] i32 column indices
        // - d_labels: [num_nodes] i32 output labels
        // - num_components: host i32, written before the call returns
        // - num_nodes matches the graph size
        // - max_iterations > 0
        // - stream_ptr is a valid CUDA stream handle
        unsafe {
            super::types::compute_connected_components_gpu(
                self.edge_row_offsets.as_device_ptr().as_raw() as *const ::std::os::raw::c_int,
                self.edge_col_indices.as_device_ptr().as_raw() as *const ::std::os::raw::c_int,
                d_labels.as_device_ptr().as_raw() as *mut ::std::os::raw::c_int,
                &mut num_components,
                num_nodes as ::std::os::raw::c_int,
                max_iterations as ::std::os::raw::c_int,
                &mut sweeps,
                stream_ptr,
            );
        }

        let num_components = component_count(num_components)?;
        let sweeps = sweeps_taken(sweeps, max_iterations)?;
        self.stream.synchronize()?;

        // Download results
        let mut labels = vec![0i32; num_nodes];
        d_labels.copy_to(&mut labels)?;

        info!(
            "GPU connected components: found {} components",
            num_components
        );

        Ok((labels, num_components, sweeps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_still_changing_at_the_limit_are_not_components() {
        assert_eq!(sweeps_taken(7, 100).unwrap(), 7);
        let why = sweeps_taken(-1, 100).unwrap_err().to_string();
        assert!(why.contains("within 100 sweeps"), "{why}");
    }

    #[test]
    fn a_cuda_error_is_told_from_a_figure() {
        assert_eq!(component_count(3).unwrap(), 3);
        let error = |raw| component_count(raw).unwrap_err().to_string();
        assert_eq!(error(-201), "connected components: CUDA error 201");
        assert!(error(NOT_RUN).contains("did not run"));
        assert!(component_count(0).is_err(), "a graph has a component");

        assert_eq!(pagerank_delta(0.0).unwrap(), 0.0);
        assert_eq!(pagerank_delta(0.25).unwrap(), 0.25);
        let error = |raw| pagerank_delta(raw).unwrap_err().to_string();
        assert_eq!(error(-2.0), "PageRank: CUDA error 2");
        assert!(error(f32::NAN).contains("not numbers"));
    }
}

#[cfg(test)]
mod gpu_tests {
    //! Against a real device.
    use super::super::types::{
        compute_connected_components_gpu, pagerank_check_convergence, pagerank_init,
        pagerank_iterate,
    };
    use super::*;
    use crate::utils::ptx::{load_ptx_module_sync, PTXModule};

    /// Two chains, 0-1-2 and 3-4: unit weights, both directions of every link.
    const OFFSETS: [i32; 6] = [0, 1, 3, 4, 5, 6];
    const LINKS: [i32; 6] = [1, 0, 2, 1, 4, 3];
    const NODES: usize = 5;

    fn engine(test: &str) -> Option<UnifiedGPUCompute> {
        // Kept for the life of the process, as on a server: the engine owns buffers in it.
        std::mem::forget(visionclaw_gpu::test_device::context(test)?);
        let ptx = load_ptx_module_sync(PTXModule::VisionflowUnified).expect("unified PTX");
        let mut gpu = UnifiedGPUCompute::new(NODES, LINKS.len(), &ptx).expect("engine");
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        gpu.upload_positions(&x, &x, &x).expect("positions");
        gpu.upload_edges_csr(&OFFSETS, &LINKS, &[1.0; 6])
            .expect("links");
        let mut speeds = vec![0.0f32; gpu.vel_in_x.len()];
        speeds[..NODES].copy_from_slice(&x);
        gpu.vel_in_x.copy_from(&speeds).expect("velocities");
        Some(gpu)
    }

    /// Each call on a thread of its own that has never used CUDA, as a blocking worker may be.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn analytics_run_on_a_thread_that_has_no_context() {
        type Call = fn(&mut UnifiedGPUCompute) -> Result<Vec<f32>>;
        let calls: [(&str, Call, [f32; NODES]); 5] = [
            (
                "PageRank",
                |gpu| Ok(gpu.run_pagerank_centrality(0.85, 200, 1e-7, true)?.0),
                // The middle of a chain of three is worth 0.6 * 0.486486, its ends 0.6 * 0.256757.
                [0.154054, 0.291892, 0.154054, 0.2, 0.2],
            ),
            (
                "connected components",
                |gpu| {
                    let labels = gpu.run_connected_components_gpu(None)?.0;
                    Ok(labels.into_iter().map(|l| l as f32).collect())
                },
                [0.0, 0.0, 0.0, 3.0, 3.0],
            ),
            (
                "shortest paths",
                |gpu| gpu.run_sssp(0, None),
                [0.0, 1.0, 2.0, f32::INFINITY, f32::INFINITY],
            ),
            (
                "download_velocities",
                |gpu| {
                    let [mut x, mut y, mut z] = [0; 3].map(|_| vec![0.0; NODES]);
                    gpu.download_velocities(&mut x, &mut y, &mut z)?;
                    Ok(x)
                },
                [1.0, 2.0, 3.0, 4.0, 5.0],
            ),
            (
                "download_positions",
                |gpu| {
                    let [mut x, mut y, mut z] = [0; 3].map(|_| vec![0.0; NODES]);
                    gpu.download_positions(&mut x, &mut y, &mut z)?;
                    Ok(x)
                },
                [1.0, 2.0, 3.0, 4.0, 5.0],
            ),
        ];
        let Some(mut gpu) = engine("analytics_run_on_a_thread_that_has_no_context") else {
            return;
        };
        let mut wrong = Vec::new();
        for (name, call, want) in calls {
            let gpu = &mut gpu;
            let got = std::thread::scope(|s| s.spawn(move || call(gpu)).join().expect(name));
            println!("{name} on a fresh thread: {got:?}");
            let right = got.is_ok_and(|got| {
                got.len() == NODES
                    && got
                        .iter()
                        .zip(&want)
                        .all(|(g, w)| g == w || (g - w).abs() < 1e-4)
            });
            if !right {
                wrong.push(name);
            }
        }
        assert!(wrong.is_empty(), "wrong on a fresh thread: {wrong:?}");
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn the_component_count_reaches_the_caller() {
        let Some(mut gpu) = engine("the_component_count_reaches_the_caller") else {
            return;
        };
        let (labels, count, _) = gpu.run_connected_components_gpu(None).expect("components");
        assert_eq!(labels, [0, 0, 0, 3, 3]);
        assert_eq!(count, 2);
    }

    /// The graph is a path of five nodes, so one sweep cannot settle it and see that it did.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn components_that_did_not_settle_are_an_error() {
        let Some(mut gpu) = engine("components_that_did_not_settle_are_an_error") else {
            return;
        };
        let why = gpu.run_connected_components_gpu(Some(1)).unwrap_err();
        assert!(why.to_string().contains("did not settle"), "{why}");
        let (_, count, sweeps) = gpu.run_connected_components_gpu(None).expect("components");
        assert!(count >= 1 && sweeps >= 1);
    }

    /// A path through 10,000 nodes numbered at random: far more sweeps than the 100 that used to
    /// be the limit.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn a_shuffled_path_of_ten_thousand_nodes_is_one_component() {
        const N: usize = 10_000;
        let Some(cuda) = visionclaw_gpu::test_device::context(
            "a_shuffled_path_of_ten_thousand_nodes_is_one_component",
        ) else {
            return;
        };
        std::mem::forget(cuda);
        let mut path: Vec<i32> = (0..N as i32).collect();
        let mut seed = 29u64;
        for i in (1..N).rev() {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            path.swap(i, (seed >> 33) as usize % (i + 1));
        }
        let mut links = vec![Vec::new(); N];
        for pair in path.windows(2) {
            links[pair[0] as usize].push(pair[1]);
            links[pair[1] as usize].push(pair[0]);
        }
        let mut offsets = vec![0i32];
        for of in &links {
            offsets.push(offsets[offsets.len() - 1] + of.len() as i32);
        }
        let columns: Vec<i32> = links.concat();
        let ptx = load_ptx_module_sync(PTXModule::VisionflowUnified).expect("unified PTX");
        let mut gpu = UnifiedGPUCompute::new(N, columns.len(), &ptx).expect("engine");
        let x: Vec<f32> = (0..N).map(|i| i as f32).collect();
        gpu.upload_positions(&x, &x, &x).expect("positions");
        gpu.upload_edges_csr(&offsets, &columns, &vec![1.0; columns.len()])
            .expect("links");

        let started = std::time::Instant::now();
        let (labels, count, sweeps) = gpu.run_connected_components_gpu(None).expect("components");
        println!(
            "shuffled path of {N} nodes: {sweeps} sweeps, {:?}",
            started.elapsed()
        );

        assert_eq!(count, 1);
        assert!(labels.iter().all(|&label| label == labels[0]));
        assert!(sweeps > 100, "{sweeps} sweeps");
    }

    /// CUDA refuses to launch a kernel over nothing. That harms nothing on the card, so it stands
    /// in here for any call that fails.
    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn a_refused_cuda_call_reaches_the_caller() {
        let Some(gpu) = engine("a_refused_cuda_call_reaches_the_caller") else {
            return;
        };
        let stream = gpu.stream.as_inner() as *mut std::os::raw::c_void;
        let labels = DeviceBuffer::<i32>::zeroed(NODES).unwrap();
        let offsets = gpu.edge_row_offsets.as_device_ptr().as_raw() as *const i32;
        let links = gpu.edge_col_indices.as_device_ptr().as_raw() as *const i32;
        let mut count = 0;
        let mut sweeps = 0;
        let ranks = [0; 2].map(|_| DeviceBuffer::<f32>::zeroed(NODES).unwrap());
        let [old, new] = [&ranks[0], &ranks[1]].map(|b| b.as_device_ptr().as_raw() as *mut f32);
        let diff = DeviceBuffer::<f32>::zeroed(1).unwrap();
        let diff = diff.as_device_ptr().as_raw() as *mut f32;
        let degrees = DeviceBuffer::from_slice(&[1, 2, 1, 1, 1]).unwrap();
        let degrees = degrees.as_device_ptr().as_raw() as *const i32;
        let n = NODES as i32;
        // SAFETY: the buffers hold NODES elements (`diff` one per block of 256) and outlive the
        // calls, which synchronise the stream; with no nodes nothing is read or written.
        let delta = unsafe {
            let labels = labels.as_device_ptr().as_raw() as *mut i32;
            compute_connected_components_gpu(
                offsets,
                links,
                labels,
                &mut count,
                0,
                100,
                &mut sweeps,
                stream,
            );
            pagerank_init(old, 0, stream);
            pagerank_iterate(old, new, offsets, links, degrees, n, 0.85, stream);
            pagerank_check_convergence(old, new, diff, n, stream)
        };
        println!("after a refused launch: components {count}, PageRank delta {delta}");
        assert!(count < 0, "connected components: {count}");
        assert!(delta < 0.0, "PageRank: {delta}");
    }
}
