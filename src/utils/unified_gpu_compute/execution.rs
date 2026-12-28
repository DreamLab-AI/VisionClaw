//! Physics simulation execution pipeline (force computation, integration, stability).

use super::buffers::REDUCTION_BLOCK;
use super::construction::UnifiedGPUCompute;
use super::types::{int3, thrust_sort_key_value, Aabb, ForceExtras, GridPlan, RepulsionPath};
use crate::models::simulation_params::{SimParams, ToSimParams};
use anyhow::{anyhow, Result};
use cust::context::Context;
use cust::error::CudaResult;
use cust::event::EventStatus;
use cust::launch;
use cust::memory::{CopyDestination, DeviceBuffer, DevicePointer};
use log::{debug, info, warn};
use std::time::{Duration, Instant};

/// Fraction of `viewport_bounds` at which the degree-0 peripheral shell sits.
///
/// `0.8` is exactly where `integrate_pass_kernel`'s soft boundary begins its
/// `soft_zone` push (`visionclaw_unified.cu`: `soft_zone = boundary_limit * 0.8`),
/// so isolated nodes settle on the outermost shell the world allows while still
/// sitting inside the boundary force that contains them.
const PERIPHERAL_SHELL_BOUNDS_FRACTION: f32 = 0.8;

/// Safety rail for the shell radius when `enable_bounds` is off and there is no
/// configured world scale to anchor to. Purely a divergence guard — see
/// [`peripheral_shell_radius`].
const PERIPHERAL_SHELL_UNBOUNDED_CAP: f32 = 5_000.0;

/// Target radius for the degree-0 ("isolated node") peripheral shell force.
///
/// # Why this is not the AABB diagonal
///
/// `degree_weighted_gravity_kernel` gives isolated nodes special treatment: it
/// *cancels* their uniform centre gravity and replaces it with a single radial
/// spring toward `peripheral_radius`. That spring is therefore the **only**
/// radial force acting on a degree-0 node.
///
/// The original implementation derived that radius from the live full-graph AABB
/// diagonal. Once isolated nodes drift outward they *dominate* the AABB, which
/// makes the target a function of their own positions — a positive feedback loop
/// with no fixed point:
///
/// ```text
/// isolated nodes on a sphere of radius R
///   => AABB extent ~= 2R per axis
///   => diagonal    ~= 2R*sqrt(3) ~= 3.46R
///   => target 3.46R > R, so they are pushed further out
///   => R grows, so the target grows ... unbounded
/// ```
///
/// Because the force is purely radial the shell stays *mathematically* spherical
/// throughout, which is the observed fingerprint: 316 nodes at r = 33,785 with a
/// radius standard deviation of only 7.9 (relative 2.3e-4), every velocity
/// anti-parallel to its own position vector. The soft boundary cannot arrest it —
/// that boundary is a velocity kick capped at `max_force`, and the total force is
/// clamped to `max_force` as well, so it is no stronger at r = 33,785 than at
/// r = 481.
///
/// The fix is to anchor the shell to a reference that does **not** depend on the
/// positions the force is producing. `viewport_bounds` is that reference: it is
/// the configured world scale, so a shell placed at a fixed fraction of it has no
/// feedback term at all.
fn peripheral_shell_radius(aabb: &Aabb, viewport_bounds: f32) -> f32 {
    if viewport_bounds > 0.0 {
        // Bounds enabled: constant target, zero feedback.
        return viewport_bounds * PERIPHERAL_SHELL_BOUNDS_FRACTION;
    }

    // Bounds disabled: no configured world scale exists, so fall back to the
    // extent-derived heuristic — but cap it, so a shell that has already drifted
    // outward cannot ratchet itself further out on the next step.
    let extent_x = aabb.max[0] - aabb.min[0];
    let extent_y = aabb.max[1] - aabb.min[1];
    let extent_z = aabb.max[2] - aabb.min[2];
    let diagonal = (extent_x * extent_x + extent_y * extent_y + extent_z * extent_z).sqrt();
    if !diagonal.is_finite() {
        return PERIPHERAL_SHELL_UNBOUNDED_CAP;
    }
    diagonal.min(PERIPHERAL_SHELL_UNBOUNDED_CAP)
}

/// A synchronous copy, as is [`safe_copy_from_device`]: both run on stream 0. They are in order with
/// the kernels only because the step stream is a blocking one. The engine asks for NON_BLOCKING, but
/// `cust` 0.3 drops that flag. `step_truth_gpu_tests` fail if a stream that does not wait for stream 0
/// ever takes its place; then every copy here has to be ordered by hand.
fn safe_copy_to_device<T: cust::memory::DeviceCopy>(
    dest: &mut DeviceBuffer<T>,
    src: &[T],
    label: &str,
) -> Result<()> {
    if dest.len() != src.len() {
        return Err(anyhow!(
            "copy_from size mismatch in {}: device buffer has {} elements, host slice has {} elements",
            label, dest.len(), src.len()
        ));
    }
    dest.copy_from(src)
        .map_err(|e| anyhow!("copy_from failed in {}: {}", label, e))
}

fn safe_copy_from_device<T: cust::memory::DeviceCopy>(
    src: &DeviceBuffer<T>,
    dest: &mut [T],
    label: &str,
) -> Result<()> {
    if src.len() != dest.len() {
        return Err(anyhow!(
            "copy_to size mismatch in {}: device buffer has {} elements, host slice has {} elements",
            label, src.len(), dest.len()
        ));
    }
    src.copy_to(dest)
        .map_err(|e| anyhow!("copy_to failed in {}: {}", label, e))
}

/// Longest wait for queued work before a step is given up.
const GPU_WAIT_LIMIT: Duration = Duration::from_secs(10);

/// Queries asked without a pause: short work, such as a reduction, is done by then.
const EAGER_QUERIES: u32 = 64;

/// Pause between two later queries. Whole kernels take milliseconds.
const QUERY_PAUSE: Duration = Duration::from_micros(50);

/// Ask `query` until the work it watches is done. A CUDA error is an error of that work.
fn wait_until_ready(
    mut query: impl FnMut() -> CudaResult<EventStatus>,
    limit: Duration,
) -> Result<()> {
    let start = Instant::now();
    let mut asked = 0;
    // Debug, not Display: without a driver the library cannot put its error into words.
    while query().map_err(|e| anyhow!("the GPU work failed: {e:?}"))? != EventStatus::Ready {
        if start.elapsed() > limit {
            return Err(anyhow!("GPU kernel execution timed out after {limit:?}"));
        }
        if asked < EAGER_QUERIES {
            asked += 1;
            std::hint::spin_loop();
        } else {
            std::thread::sleep(QUERY_PAUSE);
        }
    }
    Ok(())
}

impl UnifiedGPUCompute {
    /// Default block size for kernel launches. The `VISIONCLAW_BLOCK_SIZE` environment
    /// variable overrides it.
    const DEFAULT_BLOCK_SIZE: u32 = 256;

    fn kernel_block_size() -> u32 {
        // Allow runtime override via environment variable for tuning
        static BLOCK_SIZE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *BLOCK_SIZE.get_or_init(|| {
            std::env::var("VISIONCLAW_BLOCK_SIZE")
                .ok()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|&bs| (32..=1024).contains(&bs) && bs % 32 == 0)
                .unwrap_or(Self::DEFAULT_BLOCK_SIZE)
        })
    }

    /// Bounding box of the live positions, reduced on the device.
    fn reduce_scene_aabb(&mut self) -> Result<Aabb> {
        let aabb_kernel = self._module.get_function("compute_aabb_reduction_kernel")?;
        let aabb_block_size = 256u32;
        let aabb_grid_size = self.aabb_num_blocks as u32;
        let shared_mem = 6 * aabb_block_size * std::mem::size_of::<f32>() as u32;

        // SAFETY: AABB reduction kernel launch is safe because:
        // 1. pos_in_* buffers contain valid position data from prior physics step
        // 2. aabb_block_results is sized for aabb_num_blocks * sizeof(AABB)
        // 3. shared_mem is computed as 6 floats per thread (min/max x,y,z)
        // 4. aabb_grid_size and aabb_block_size are validated during construction
        unsafe {
            let s = &self.stream;
            launch!(
                aabb_kernel<<<aabb_grid_size, aabb_block_size, shared_mem, s>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    DevicePointer::<f32>::null(),
                    self.aabb_block_results.as_device_ptr(),
                    self.num_nodes as i32
                )
            )?;
        }

        let mut block_results = vec![Aabb::default(); self.aabb_num_blocks];
        safe_copy_from_device(
            &self.aabb_block_results,
            &mut block_results,
            "aabb_block_results read",
        )?;
        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 1);

        let mut aabb = Aabb {
            min: [f32::MAX; 3],
            max: [f32::MIN; 3],
        };
        for block_aabb in block_results.iter().take(self.aabb_num_blocks) {
            aabb.min[0] = aabb.min[0].min(block_aabb.min[0]);
            aabb.min[1] = aabb.min[1].min(block_aabb.min[1]);
            aabb.min[2] = aabb.min[2].min(block_aabb.min[2]);
            aabb.max[0] = aabb.max[0].max(block_aabb.max[0]);
            aabb.max[1] = aabb.max[1].max(block_aabb.max[1]);
            aabb.max[2] = aabb.max[2].max(block_aabb.max[2]);
        }
        Ok(aabb)
    }

    /// The uniform grid the 3x3x3 repulsion stencil would use over `aabb`: cells at least as large
    /// as the repulsion cutoff, no more of them than the cap. Computes only; nothing is built.
    fn plan_grid(&self, mut aabb: Aabb, params: &SimParams) -> GridPlan {
        let scene_volume =
            (aabb.max[0] - aabb.min[0]) * (aabb.max[1] - aabb.min[1]) * (aabb.max[2] - aabb.min[2]);
        let target_neighbors_per_cell = 8.0;
        let optimal_cells = (self.num_nodes as f32 / target_neighbors_per_cell).max(1.0);
        let optimal_cell_size = (scene_volume / optimal_cells).powf(1.0 / 3.0);

        // Choose a candidate cell size, then SANITISE it to a strictly-positive,
        // finite value. A non-positive / NaN / Inf cell size is the #81 trigger:
        // `ext / cell` becomes ±Inf or NaN, and `Inf as i32` saturates to
        // i32::MAX, producing an absurd grid that overruns the cell buffers and
        // wedges the kernel with a sticky illegal-memory-access. `grid_cell_size`
        // is user-driven (it moves with the spread/cutoff sliders), so it must
        // never be trusted blindly.
        let candidate_cell_size = if optimal_cell_size > 10.0 && optimal_cell_size < 1000.0 {
            optimal_cell_size
        } else {
            params.grid_cell_size
        };
        // Absolute floor for the cell size. The grid only needs to be at least as
        // coarse as the repulsion cutoff for the 3x3x3 neighbour search to be
        // correct; anything finer just wastes cells. Use the cutoff (when valid)
        // as a sensible lower bound and fall back to a fixed 10.0 world units.
        let cutoff_floor = if params.repulsion_cutoff.is_finite() && params.repulsion_cutoff > 0.0 {
            params.repulsion_cutoff
        } else {
            10.0
        };
        let mut auto_tuned_cell_size =
            if candidate_cell_size.is_finite() && candidate_cell_size > 0.0 {
                // The floor is the cutoff itself. It was `cutoff_floor.min(10.0)`, which capped the
                // floor at 10 and let the cell stay far below the cutoff: the 3x3x3 stencil then
                // dropped most pairs inside the cutoff (64% force error against an all-pairs
                // oracle, see gpu_repulsion_matches_an_all_pairs_cpu_reference_within_the_cutoff).
                candidate_cell_size.max(cutoff_floor)
            } else {
                cutoff_floor.max(10.0)
            };

        debug!(
            "Spatial hashing: scene_volume={:.2}, optimal_cell_size={:.2}, using_size={:.2}",
            scene_volume, optimal_cell_size, auto_tuned_cell_size
        );

        aabb.min[0] -= auto_tuned_cell_size;
        aabb.max[0] += auto_tuned_cell_size;
        aabb.min[1] -= auto_tuned_cell_size;
        aabb.max[1] += auto_tuned_cell_size;
        aabb.min[2] -= auto_tuned_cell_size;
        aabb.max[2] += auto_tuned_cell_size;

        // Clamp the spatial grid to the cell-buffer capacity. When the layout
        // spreads out (e.g. a large repel_k increase), the auto-tuned cell size
        // can demand far more cells than cell_start/cell_end can hold (capped at
        // max_allowed_grid_cells). The cell hash in build_grid_kernel /
        // compute_cell_bounds_kernel is derived from grid_dims, so an
        // over-capacity grid indexes cell_start out of bounds → a sticky CUDA
        // illegal-memory-access that poisons the context and freezes physics.
        // We size the grid in CLOSED FORM against the cap (no iterative guessing
        // that can fail to converge), in i64 math to avoid i32 overflow on huge
        // spreads, and clamp every extent to a finite non-negative value first.
        let ext_x = (aabb.max[0] - aabb.min[0]).max(0.0);
        let ext_y = (aabb.max[1] - aabb.min[1]).max(0.0);
        let ext_z = (aabb.max[2] - aabb.min[2]).max(0.0);
        let (ext_x, ext_y, ext_z) = (
            if ext_x.is_finite() { ext_x } else { 0.0 },
            if ext_y.is_finite() { ext_y } else { 0.0 },
            if ext_z.is_finite() { ext_z } else { 0.0 },
        );
        let max_cells = self.max_allowed_grid_cells.max(1);
        let (mut grid_dims, mut num_grid_cells) = GridPlan::dims_for(&aabb, auto_tuned_cell_size);
        if num_grid_cells > max_cells {
            // Closed-form minimum cell size that keeps the grid within the cap:
            // for an isotropic cell, num_cells ≈ (ext_x*ext_y*ext_z)/cell^3, so
            // cell_min = (volume / max_cells)^(1/3). +5% headroom absorbs the
            // per-axis ceil() rounding. Then take one corrective pass in case
            // rounding still pushed a single axis over.
            let volume = (ext_x as f64) * (ext_y as f64) * (ext_z as f64);
            let cell_min = (volume / max_cells as f64).cbrt() * 1.05;
            if cell_min.is_finite() && cell_min > auto_tuned_cell_size as f64 {
                auto_tuned_cell_size = cell_min as f32;
            }
            let (d, c) = GridPlan::dims_for(&aabb, auto_tuned_cell_size);
            grid_dims = d;
            num_grid_cells = c;
            // Final guard: if rounding STILL leaves us over the cap, grow the
            // cell size by the residual overflow ratio (bounded loop that is
            // guaranteed to terminate because cell size grows monotonically).
            for _ in 0..8 {
                if num_grid_cells <= max_cells {
                    break;
                }
                let ratio = (num_grid_cells as f64 / max_cells as f64).cbrt().max(1.0) * 1.05;
                auto_tuned_cell_size = (auto_tuned_cell_size as f64 * ratio) as f32;
                let (d, c) = GridPlan::dims_for(&aabb, auto_tuned_cell_size);
                grid_dims = d;
                num_grid_cells = c;
            }
            warn!(
                "Spatial grid exceeded cell-buffer cap ({} cells); enlarged cell size to {:.2} → {} cells ({}x{}x{})",
                max_cells, auto_tuned_cell_size, num_grid_cells, grid_dims.x, grid_dims.y, grid_dims.z
            );
        }

        GridPlan {
            aabb,
            dims: grid_dims,
            cell_size: auto_tuned_cell_size,
            cells: num_grid_cells,
        }
    }

    /// Which repulsion path is cheaper for this step (see the measurements at
    /// [`RepulsionPath::choose`]). Both give the same forces up to summation order.
    fn repulsion_path(&self, grid: &GridPlan) -> RepulsionPath {
        #[cfg(test)]
        if let Some(forced) = self.repulsion_path_override {
            return forced;
        }
        RepulsionPath::choose(self.num_nodes, [grid.dims.x, grid.dims.y, grid.dims.z])
    }

    /// Hash every node into `plan`'s grid, sort by cell and record each cell's range. Returns the
    /// dimensions used, which are coarser than planned if the cell buffers could not grow enough.
    fn build_spatial_grid(&mut self, plan: GridPlan, block_size: u32) -> Result<int3> {
        let grid_size = (self.num_nodes as u32).div_ceil(block_size);
        let GridPlan {
            aabb,
            dims: mut grid_dims,
            cell_size: mut auto_tuned_cell_size,
            cells: mut num_grid_cells,
        } = plan;
        // A sparse grid is a property of the layout, not of one step: say so once, and again only
        // after it has recovered.
        let sparse = self.get_grid_occupancy(num_grid_cells) < 0.1;
        if sparse && !self.sparse_grid_reported {
            warn!(
                "Low grid occupancy: {:.2} nodes per cell over {} cells. Consider a larger cell size.",
                self.num_nodes as f32 / num_grid_cells as f32,
                num_grid_cells
            );
        }
        self.sparse_grid_reported = sparse;

        if num_grid_cells > self.max_grid_cells {
            self.resize_cell_buffers(num_grid_cells)?;
            debug!(
                "Grid buffer resize completed. Current grid: {}x{}x{} = {} cells",
                grid_dims.x, grid_dims.y, grid_dims.z, num_grid_cells
            );
        }

        // INVARIANT (the real #81 fix): every cell key the kernels can produce
        // must be a valid index into cell_start/cell_end. The kernels derive the
        // key from `grid_dims` in [0, grid_dims.x*y*z) = [0, num_grid_cells), so
        // `num_grid_cells` MUST be <= cell_start.len(). resize_cell_buffers caps
        // its allocation at max_allowed_grid_cells, so if the requested grid was
        // larger than that cap, the buffers are smaller than num_grid_cells and
        // the kernel would write out of bounds → sticky IMA + frozen physics.
        // Reconcile by RE-SIZING the grid down to fit the buffer that actually
        // exists, enlarging the cell size so the (now coarser) grid covers the
        // same scene with no out-of-range keys.
        let cell_capacity = self.cell_start.len().min(self.cell_end.len());
        if num_grid_cells > cell_capacity {
            // Grow the cell size until the grid fits the real buffer capacity.
            // Bounded loop; cell size grows monotonically so it always converges.
            let cap = cell_capacity.max(1);
            for _ in 0..16 {
                if num_grid_cells <= cap {
                    break;
                }
                let ratio = (num_grid_cells as f64 / cap as f64).cbrt().max(1.0) * 1.05;
                auto_tuned_cell_size = (auto_tuned_cell_size as f64 * ratio) as f32;
                let (d, c) = GridPlan::dims_for(&aabb, auto_tuned_cell_size);
                grid_dims = d;
                num_grid_cells = c;
            }
            // Hard backstop: if the scene is so degenerate the loop still can't
            // fit it (should be impossible after sanitisation), collapse to a
            // single cell so every node hashes to key 0 — correct, if slow.
            if num_grid_cells > cap {
                grid_dims = int3 { x: 1, y: 1, z: 1 };
                num_grid_cells = 1;
            }
            warn!(
                "Spatial grid ({} cells) exceeded actual cell-buffer capacity ({}); \
                 reconciled to {} cells ({}x{}x{}) at cell_size={:.2} to prevent IMA",
                num_grid_cells,
                cell_capacity,
                num_grid_cells,
                grid_dims.x,
                grid_dims.y,
                grid_dims.z,
                auto_tuned_cell_size
            );
        }

        crate::utils::gpu_diagnostics::validate_kernel_launch(
            self.build_grid_kernel_name,
            grid_size,
            block_size,
            self.num_nodes,
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        let build_grid_kernel = self
            ._module
            .get_function(self.build_grid_kernel_name)
            .map_err(|e| {
                let diagnosis = crate::utils::gpu_diagnostics::diagnose_ptx_error(&format!(
                    "Kernel '{}' not found: {}",
                    self.build_grid_kernel_name, e
                ));
                anyhow!(
                    "Failed to get kernel function '{}':\n{}",
                    self.build_grid_kernel_name,
                    diagnosis
                )
            })?;
        // SAFETY: Grid building kernel launch is safe because:
        // 1. pos_in_* buffers are valid DeviceBuffers with capacity >= num_nodes
        // 2. cell_keys buffer is sized for allocated_nodes elements
        // 3. aabb and grid_dims are computed from valid position data
        // 4. auto_tuned_cell_size is a positive float computed from AABB dimensions
        // 5. validate_kernel_launch() was called above to verify launch parameters
        unsafe {
            let stream = &self.stream;
            launch!(
                build_grid_kernel<<<grid_size, block_size, 0, stream>>>(
                self.pos_in_x.as_device_ptr(),
                self.pos_in_y.as_device_ptr(),
                self.pos_in_z.as_device_ptr(),
                self.cell_keys.as_device_ptr(),
                aabb,
                grid_dims,
                auto_tuned_cell_size,
                self.num_nodes as i32,
                num_grid_cells as i32
            ))?;
        }

        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 2);

        // Persistent grid-sort output buffers (allocated once in new()/resize_buffers,
        // reused every frame). `sort_keys_out` receives the sorted cell keys;
        // `sort_values_out` receives the sorted node indices and is ping-ponged with
        // `sorted_node_indices` via the swap below.
        let keys_in_ptr = self.cell_keys.as_device_ptr().as_raw() as *const ::std::os::raw::c_void;
        let values_in_ptr =
            self.sorted_node_indices.as_device_ptr().as_raw() as *const ::std::os::raw::c_void;
        let keys_out_ptr =
            self.sort_keys_out.as_device_ptr().as_raw() as *mut ::std::os::raw::c_void;
        let values_out_ptr =
            self.sort_values_out.as_device_ptr().as_raw() as *mut ::std::os::raw::c_void;

        // SAFETY: Thrust sort FFI call is safe because:
        // 1. cell_keys is a valid DeviceBuffer allocated for allocated_nodes elements
        // 2. sort_keys_out is a persistent DeviceBuffer sized allocated_nodes (zeroed at alloc)
        // 3. sorted_node_indices is a valid DeviceBuffer for allocated_nodes elements
        // 4. sort_values_out is a persistent DeviceBuffer sized allocated_nodes (zeroed at alloc)
        // 5. num_items is bounded by min(num_nodes, allocated_nodes) preventing out-of-bounds
        // 6. stream_ptr is obtained from a valid cust::Stream via as_inner()
        // 7. Thrust internally synchronizes on the provided stream before returning
        unsafe {
            let stream_ptr = self.stream.as_inner() as *mut ::std::os::raw::c_void;
            thrust_sort_key_value(
                keys_in_ptr,
                keys_out_ptr,
                values_in_ptr,
                values_out_ptr,
                self.num_nodes.min(self.allocated_nodes) as ::std::os::raw::c_int,
                stream_ptr,
            );
        }

        // Sorted node indices now live in sort_values_out; swap them into
        // sorted_node_indices for downstream kernels (ping-pong, no allocation).
        std::mem::swap(&mut self.sorted_node_indices, &mut self.sort_values_out);
        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 3);

        // SAFETY: stream-ordered memsets over whole live allocations; the only readers, the kernels
        // below, run later on the same stream.
        unsafe {
            self.cell_start.set_32_async(0, &self.stream)?;
            self.cell_end.set_32_async(0, &self.stream)?;
        }

        let cell_block_size = block_size;
        // One thread per SORTED NODE, not per cell: the kernel guards on `idx >= num_nodes`
        // and each thread compares its key with its predecessor's. Sizing this by cell
        // count left most nodes without a thread whenever cells < nodes, so their
        // cell_start/cell_end were never written (including the last cell's end).
        let grid_cells_blocks = (self.num_nodes as u32).div_ceil(cell_block_size);
        let compute_cell_bounds_kernel = self
            ._module
            .get_function(self.compute_cell_bounds_kernel_name)?;
        // SAFETY: Cell bounds kernel launch is safe because:
        // 1. sort_keys_out is the output from thrust_sort_key_value (valid device memory)
        // 2. cell_start and cell_end were zeroed and have capacity >= num_grid_cells
        // 3. num_grid_cells was computed from validated grid dimensions
        // 4. The kernel reads sort_keys_out and writes cell boundaries atomically
        unsafe {
            let stream = &self.stream;
            launch!(
                compute_cell_bounds_kernel<<<grid_cells_blocks, cell_block_size, 0, stream>>>(
                self.sort_keys_out.as_device_ptr(),
                self.cell_start.as_device_ptr(),
                self.cell_end.as_device_ptr(),
                self.num_nodes as i32,
                num_grid_cells as i32
            ))?;
        }
        self.spatial_grid_current = true;
        Ok(grid_dims)
    }

    /// Build the spatial grid over the current positions if the last step did not. Call it before
    /// anything outside the step reads `cell_start`, `cell_end`, `cell_keys` or
    /// `sorted_node_indices` (local outlier factor does): an all-pairs step leaves them stale.
    pub fn ensure_spatial_grid(&mut self) -> Result<()> {
        if self.spatial_grid_current || self.num_nodes == 0 {
            return Ok(());
        }
        let _thread_context =
            Context::new(self.device).map_err(|e| anyhow!("Failed to set CUDA context: {}", e))?;
        let scene = self.reduce_scene_aabb()?;
        let plan = self.plan_grid(scene, &self.params);
        self.build_spatial_grid(plan, Self::kernel_block_size())?;
        self.stream.synchronize()?;
        Ok(())
    }

    /// Connected-node extent for layout consumers, separate from the all-node
    /// spatial-index AABB. None means no finite connected population.
    pub(crate) fn connected_extent(&self) -> Result<Option<Aabb>> {
        if self.num_nodes == 0 || !self.degree_weights_available {
            return Ok(None);
        }
        let kernel = self._module.get_function("compute_aabb_reduction_kernel")?;
        let stream = &self.stream;
        // SAFETY: position/degree buffers contain num_nodes entries and the
        // existing block-result buffer has one AABB per 256-thread block.
        unsafe {
            launch!(kernel<<<self.aabb_num_blocks as u32, 256u32, 6 * 256 * 4, stream>>>(
                self.pos_in_x.as_device_ptr(), self.pos_in_y.as_device_ptr(),
                self.pos_in_z.as_device_ptr(), self.degree_weight.as_device_ptr(),
                self.aabb_block_results.as_device_ptr(), self.num_nodes as i32
            ))?;
        }
        self.stream.synchronize()?;
        let mut blocks = vec![Aabb::default(); self.aabb_num_blocks];
        self.aabb_block_results.copy_to(&mut blocks)?;
        let mut extent = Aabb {
            min: [f32::MAX; 3],
            max: [f32::MIN; 3],
        };
        for block in blocks {
            for axis in 0..3 {
                extent.min[axis] = extent.min[axis].min(block.min[axis]);
                extent.max[axis] = extent.max[axis].max(block.max[axis]);
            }
        }
        Ok((0..3)
            .all(|axis| {
                extent.min[axis].is_finite()
                    && extent.max[axis].is_finite()
                    && extent.min[axis] <= extent.max[axis]
            })
            .then_some(extent))
    }

    /// Whether the system is at rest, so that this step can be skipped: the kinetic energy and the
    /// largest constraint force of the last step, reduced on the device.
    fn system_at_rest(&mut self, params: &SimParams) -> Result<bool> {
        // Not the tunable block size: `partial_kinetic_energy` has one slot per REDUCTION_BLOCK
        // nodes, and smaller blocks would write past its end.
        let block_size = REDUCTION_BLOCK as u32;
        let num_blocks = self.num_nodes.div_ceil(REDUCTION_BLOCK);
        let shared_mem_size =
            block_size * (std::mem::size_of::<f32>() + std::mem::size_of::<i32>()) as u32;

        safe_copy_to_device(
            &mut self.active_node_count,
            &[0i32],
            "active_node_count reset",
        )?;
        safe_copy_to_device(
            &mut self.should_skip_physics,
            &[0i32],
            "should_skip_physics reset",
        )?;

        let ke_kernel = self
            ._module
            .get_function("calculate_kinetic_energy_kernel")?;
        // SAFETY: Kernel launch is safe because:
        // 1. All DeviceBuffer pointers (vel_in_*, mass, partial_kinetic_energy, active_node_count)
        //    are valid allocations created during UnifiedGPUCompute::new()
        // 2. num_nodes <= allocated_nodes was verified at function entry
        // 3. shared_mem_size is computed based on block_size and type sizes
        // 4. self.stream is a valid CUDA stream created in UnifiedGPUCompute::new()
        // 5. The kernel function was loaded from a valid PTX module
        unsafe {
            let stream = &self.stream;
            launch!(
                ke_kernel<<<num_blocks as u32, block_size, shared_mem_size, stream>>>(
                    self.vel_in_x.as_device_ptr(),
                    self.vel_in_y.as_device_ptr(),
                    self.vel_in_z.as_device_ptr(),
                    self.mass.as_device_ptr(),
                    self.partial_kinetic_energy.as_device_ptr(),
                    self.active_node_count.as_device_ptr(),
                    self.num_nodes as i32,
                    params.min_velocity_threshold
                )
            )?;
        }

        let stability_kernel = self._module.get_function("check_system_stability_kernel")?;
        let reduction_blocks = (num_blocks as u32).min(256);
        // ADR-070 D2.2 — constraint-force third criterion. Feed the previous
        // tick's per-node constraint-force magnitudes plus a per-preset
        // epsilon so a graph pinned taut by hierarchy/disjoint constraints is
        // never mis-reported as converged. Epsilon self-scales to 1% of the
        // per-node constraint force cap; it is disabled (0.0) when no
        // constraints are resident so constraint-free graphs still idle.
        let (constraint_force_ptr, constraint_force_epsilon) = if self.num_constraints > 0 {
            (
                self.node_constraint_force.as_device_ptr(),
                0.01_f32 * params.constraint_max_force_per_node,
            )
        } else {
            (DevicePointer::<f32>::null(), 0.0_f32)
        };
        // SAFETY: Kernel launch is safe because:
        // 1. All DeviceBuffer arguments are valid allocations from UnifiedGPUCompute::new()
        // 2. reduction_blocks is bounded to max 256 (valid CUDA block size)
        // 3. Shared memory (reduction_blocks * 8 = 2 floats/thread: KE sum + CF max) fits GPU limits
        // 4. This reduction kernel reads from partial_kinetic_energy computed by prior kernel
        // 5. node_constraint_force is a valid num_nodes buffer (or null when no constraints)
        unsafe {
            let stream = &self.stream;
            launch!(
                stability_kernel<<<1, reduction_blocks, reduction_blocks * 8, stream>>>(
                    self.partial_kinetic_energy.as_device_ptr(),
                    self.active_node_count.as_device_ptr(),
                    self.should_skip_physics.as_device_ptr(),
                    self.system_kinetic_energy.as_device_ptr(),
                    num_blocks as i32,
                    self.num_nodes as i32,
                    params.stability_threshold,
                    self.iteration,
                    constraint_force_ptr,
                    constraint_force_epsilon
                )
            )?;
        }

        let mut skip_physics = vec![0i32; 1];
        safe_copy_from_device(
            &self.should_skip_physics,
            &mut skip_physics,
            "should_skip_physics read",
        )?;

        Ok(skip_physics[0] != 0)
    }

    pub fn execute(&mut self, mut params: SimParams) -> Result<()> {
        // Make CUDA context current for this thread (required when called from spawn_blocking threads)
        // Context::new() on the same device retains the primary context and makes it current
        let _thread_context =
            Context::new(self.device).map_err(|e| anyhow!("Failed to set CUDA context: {}", e))?;

        crate::actors::gpu::force_compute_actor::kernel_stage_begin();
        params.iteration = self.iteration;
        let block_size = Self::kernel_block_size();
        let grid_size = (self.num_nodes as u32).div_ceil(block_size);

        if self.num_nodes > self.allocated_nodes {
            return Err(anyhow!("CRITICAL: num_nodes ({}) exceeds allocated_nodes ({}). This would cause buffer overflow!", self.num_nodes, self.allocated_nodes));
        }

        if self.iteration == 0 {
            info!(
                "GPU execute() iter=0 buffer audit: num_nodes={}, allocated_nodes={}, num_edges={}, allocated_edges={}, \
                 max_grid_cells={}, cell_start={}, cell_end={}, \
                 pos_in_x={}, vel_in_x={}, force_x={}, mass={}, \
                 active_node_count={}, should_skip_physics={}, \
                 aabb_num_blocks={}, aabb_block_results={}, partial_ke={}, \
                 repulsion_strength={}, degree_weight={}, edge_row_offsets={}, edge_col_indices={}",
                self.num_nodes, self.allocated_nodes, self.num_edges, self.allocated_edges,
                self.max_grid_cells, self.cell_start.len(), self.cell_end.len(),
                self.pos_in_x.len(), self.vel_in_x.len(), self.force_x.len(), self.mass.len(),
                self.active_node_count.len(), self.should_skip_physics.len(),
                self.aabb_num_blocks, self.aabb_block_results.len(), self.partial_kinetic_energy.len(),
                self.repulsion_strength.len(), self.degree_weight.len(),
                self.edge_row_offsets.len(), self.edge_col_indices.len(),
            );
        }

        self.params = params;

        let mut c_params_global = self._module.get_global(c"c_params")?;
        c_params_global.copy_from(&[params])?;

        if self.num_nodes > 0 && params.stability_threshold > 0.0 && self.system_at_rest(&params)? {
            self.iteration += 1;
            return Ok(());
        }

        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 0);

        crate::utils::gpu_diagnostics::validate_kernel_launch(
            "unified_gpu_execute",
            grid_size,
            block_size,
            self.num_nodes,
        )
        .map_err(|e| anyhow::anyhow!(e))?;

        let scene = self.reduce_scene_aabb()?;
        let grid = self.plan_grid(scene, &params);
        let aabb = grid.aabb;
        // The pair sum needs no grid at all when it walks every node. Then nothing else in the step
        // reads the grid either, so its build and sort are skipped; `ensure_spatial_grid` makes one
        // for a reader outside the step.
        let repulsion_on = params.feature_flags
            & crate::models::simulation_params::FeatureFlags::ENABLE_REPULSION
            != 0;
        let all_pairs = self.repulsion_path(&grid) == RepulsionPath::AllPairs;
        let grid_dims = if repulsion_on && !all_pairs {
            self.build_spatial_grid(grid, block_size)?
        } else {
            self.spatial_grid_current = false;
            grid.dims
        };
        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 4);

        let force_kernel_name = if params.stability_threshold > 0.0 {
            "force_pass_with_stability_kernel"
        } else {
            self.force_pass_kernel_name
        };
        self.bind_force_settings()?;
        let stream = &self.stream;

        let d_sssp = if params.feature_flags
            & crate::models::simulation_params::FeatureFlags::ENABLE_SSSP_SPRING_ADJUST
            != 0
        {
            // Only distances computed for this graph, one per live node (S1a, finding C1b).
            // There is no fallback to `self.dist`: that is SSSP's working buffer.
            self.sssp_distances_for_force_pass()
        } else {
            DevicePointer::null()
        };

        // SAFETY: Force computation kernel launch is safe because:
        // 1. All position, velocity, and force buffers are valid DeviceBuffers with capacity >= num_nodes
        // 2. cell_start, cell_end, sorted_node_indices, cell_keys are from the spatial grid build phase
        // 3. edge_row_offsets, edge_col_indices, edge_weights are CSR graph data loaded at construction
        // 4. d_sssp is null or the persisted SSSP distances, which hold at least num_nodes entries (sssp_distances_for_force_pass)
        // 5. constraint_data has capacity for num_constraints ConstraintData elements
        // 6. should_skip_physics is a valid single-element DeviceBuffer for stability gating
        // 7. grid_size and block_size are validated via validate_kernel_launch()
        // FA2 repulsion (ADR-2204 D4): pass the repulsion buffer once the weighting path has
        // filled it for the stored `repulsionMode`, otherwise null (classic repulsion). Which
        // factor each node gets is that mode's doing, not whichever pass last wrote a buffer.
        let d_node_degrees = if self.repulsion_uploaded {
            self.repulsion_strength.as_device_ptr()
        } else {
            DevicePointer::<f32>::null()
        };

        // ADR-070 D3.1 (P2) — sparse compute mask. When a persona/filter mask is
        // bound (`compute_mask_len > 0`) the force pass evaluates only those node
        // indices; otherwise it runs one thread per node exactly as before. The
        // masked launch uses a grid sized to the mask length so hidden nodes cost
        // no threads at all.
        let (compute_mask_ptr, compute_mask_len, force_grid_size) = if self.compute_mask_len > 0 {
            (
                self.compute_mask.as_device_ptr(),
                self.compute_mask_len as i32,
                (self.compute_mask_len as u32).div_ceil(block_size),
            )
        } else {
            (DevicePointer::<i32>::null(), 0i32, grid_size)
        };

        // ADR-2169 amendment (spring mode while held): when the overlay switches on, capture
        // every edge's current length on the GPU (one thread per node, no host round-trip), so
        // the overlay term is exactly zero at the moment of grab. The kernels read the buffer
        // through the `g_edge_rest_snapshot` global; address 0 switches the overlay off.
        let edge_rest_raw = if self.hold_overlay.springs_active() {
            if self.hold_overlay.snapshot_due() {
                let snapshot_kernel = self._module.get_function("snapshot_edge_rest_kernel")?;
                // SAFETY: positions and the CSR are valid buffers of >= num_nodes / num_edges
                // entries; `edge_rest_snapshot` is sized to `allocated_edges` (kept in step by
                // the resize path), and the CSR row ranges bound every write.
                unsafe {
                    launch!(
                        snapshot_kernel<<<grid_size, block_size, 0, stream>>>(
                        self.pos_in_x.as_device_ptr(),
                        self.pos_in_y.as_device_ptr(),
                        self.pos_in_z.as_device_ptr(),
                        self.edge_row_offsets.as_device_ptr(),
                        self.edge_col_indices.as_device_ptr(),
                        self.edge_rest_snapshot.as_device_ptr(),
                        self.num_nodes as i32
                    ))?;
                }
            }
            self.edge_rest_snapshot.as_device_ptr().as_raw()
        } else {
            0
        };
        self.bind_edge_rest(edge_rest_raw)?;
        let [repulsion_x, repulsion_y, repulsion_z] = if repulsion_on && all_pairs {
            let all_pairs_kernel = self._module.get_function("repulsion_all_pairs_kernel")?;
            // SAFETY: positions, class and degree buffers and the three outputs hold at least
            // num_nodes elements (graph-sized), the mask holds compute_mask_len, and every index
            // the kernel forms is below num_nodes.
            unsafe {
                launch!(
                    all_pairs_kernel<<<force_grid_size, block_size, 0, stream>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    self.repulsion_out_x.as_device_ptr(),
                    self.repulsion_out_y.as_device_ptr(),
                    self.repulsion_out_z.as_device_ptr(),
                    self.num_nodes as i32,
                    self.class_id.as_device_ptr(),
                    d_node_degrees,
                    compute_mask_ptr,
                    compute_mask_len
                ))?;
            }
            [
                self.repulsion_out_x.as_device_ptr().as_raw(),
                self.repulsion_out_y.as_device_ptr().as_raw(),
                self.repulsion_out_z.as_device_ptr().as_raw(),
            ]
        } else {
            [0; 3]
        };
        self.bind_force_extras(ForceExtras {
            class_id: self.class_id.as_device_ptr().as_raw(),
            repulsion_x,
            repulsion_y,
            repulsion_z,
            hold_mask: if edge_rest_raw != 0 {
                self.pinned_mask.as_device_ptr().as_raw()
            } else {
                0
            },
            hold_follow_share: self.hold_follow_share,
        })?;
        let force_pass_kernel = self._module.get_function(force_kernel_name)?;
        let stream = &self.stream;

        unsafe {
            if params.stability_threshold > 0.0 {
                // Force pass with stability checking variant
                launch!(
                    force_pass_kernel<<<force_grid_size, block_size, 0, stream>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    self.vel_in_x.as_device_ptr(),
                    self.vel_in_y.as_device_ptr(),
                    self.vel_in_z.as_device_ptr(),
                    self.force_x.as_device_ptr(),
                    self.force_y.as_device_ptr(),
                    self.force_z.as_device_ptr(),
                    self.cell_start.as_device_ptr(),
                    self.cell_end.as_device_ptr(),
                    self.sorted_node_indices.as_device_ptr(),
                    self.cell_keys.as_device_ptr(),
                    grid_dims,
                    self.edge_row_offsets.as_device_ptr(),
                    self.edge_col_indices.as_device_ptr(),
                    self.edge_weights.as_device_ptr(),
                    self.num_nodes as i32,
                    d_sssp,
                    self.constraint_data.as_device_ptr(),
                    self.num_constraints as i32,
                    self.should_skip_physics.as_device_ptr(),
                    d_node_degrees,
                    self.spring_scale.as_device_ptr(),
                    // ADR-070 D2.2: publish per-node constraint force for the stability check
                    self.node_constraint_force.as_device_ptr(),
                    // ADR-070 D3.1: sparse compute mask (null + 0 when inactive)
                    compute_mask_ptr,
                    compute_mask_len,
                    // PHASE 2: per-node DAG rank for the radial hierarchy bias
                    self.node_rank.as_device_ptr(),
                    // ADR-141 P2: per-node centered plane offset for the stratified-plane bias
                    self.node_plane.as_device_ptr()
                ))?;
            } else {
                launch!(
                    force_pass_kernel<<<force_grid_size, block_size, 0, stream>>>(
                    self.pos_in_x.as_device_ptr(),
                    self.pos_in_y.as_device_ptr(),
                    self.pos_in_z.as_device_ptr(),
                    self.force_x.as_device_ptr(),
                    self.force_y.as_device_ptr(),
                    self.force_z.as_device_ptr(),
                    self.cell_start.as_device_ptr(),
                    self.cell_end.as_device_ptr(),
                    self.sorted_node_indices.as_device_ptr(),
                    self.cell_keys.as_device_ptr(),
                    grid_dims,
                    self.edge_row_offsets.as_device_ptr(),
                    self.edge_col_indices.as_device_ptr(),
                    self.edge_weights.as_device_ptr(),
                    self.num_nodes as i32,
                    d_sssp,
                    self.constraint_data.as_device_ptr(),
                    self.num_constraints as i32,
                    DevicePointer::<f32>::null(),
                    DevicePointer::<f32>::null(),
                    // ADR-070 D2.2: publish per-node constraint force (was null)
                    self.node_constraint_force.as_device_ptr(),
                    // Ontology class metadata
                    self.class_id.as_device_ptr(),
                    DevicePointer::<f32>::null(), // class_charge: not read
                    self.class_mass.as_device_ptr(),
                    // FA2 degree-scaled repulsion
                    d_node_degrees,
                    // Per-population spring strength multiplier
                    self.spring_scale.as_device_ptr(),
                    // ADR-070 D3.1: sparse compute mask (null + 0 when inactive)
                    compute_mask_ptr,
                    compute_mask_len,
                    // PHASE 2: per-node DAG rank for the radial hierarchy bias
                    self.node_rank.as_device_ptr(),
                    // ADR-141 P2: per-node centered plane offset for the stratified-plane bias
                    self.node_plane.as_device_ptr()
                ))?;
            }
        }

        // Cluster cohesion: gentle attraction toward cluster centroids.
        // cluster_strength IS the raw kernel coefficient; its range is checked before it is stored.
        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 5);

        let cohesion_strength = params.cluster_strength;
        if cohesion_strength > 0.0 {
            // Community-driven cohesion (Leiden default / Louvain). Communities are
            // topology-derived (modularity over CSR adjacency), so attraction follows
            // graph STRUCTURE; `follow_communities` keeps the labels while
            // centroids recompute every frame from live positions. K-means spatial
            // clustering is an analytics concern (coloring / hulls), not a cohesion force.
            {
                // Only apply when a meaningful partition exists (>1 community).
                if self.community_count_active > 1 {
                    let ncomm = self.community_count_active;

                    // (a) per-community centroids from live positions. Reuses the
                    // K-means update_centroids_kernel: one block per community,
                    // shared-mem reduction writes mean position + count.
                    let update_kernel = self
                        .analytics_module()?
                        .get_function("update_centroids_kernel")?;
                    // Not the tunable block size: this kernel halves its block width, so the
                    // width must be a power of two. K-means launches it with the same one.
                    let centroid_block = REDUCTION_BLOCK as u32;
                    let centroid_shared_memory = centroid_block * (3 * 4 + 4);
                    let stream = &self.stream;
                    unsafe {
                        launch!(
                            update_kernel<<<ncomm as u32, centroid_block, centroid_shared_memory, stream>>>(
                            self.pos_in_x.as_device_ptr(),
                            self.pos_in_y.as_device_ptr(),
                            self.pos_in_z.as_device_ptr(),
                            self.cluster_assignments.as_device_ptr(),
                            self.community_centroids_x.as_device_ptr(),
                            self.community_centroids_y.as_device_ptr(),
                            self.community_centroids_z.as_device_ptr(),
                            self.community_sizes.as_device_ptr(),
                            self.num_nodes as i32,
                            ncomm as i32
                        ))?;
                    }

                    // (b) pull each node toward its community centroid. Same kernel
                    // as K-means cohesion, fed community labels + centroids; the
                    // kernel guards `cluster_assignments[i] < num_clusters`.
                    if let Ok(cohesion_kernel) =
                        self._module.get_function("cluster_cohesion_kernel")
                    {
                        let stream = &self.stream;
                        unsafe {
                            launch!(
                                cohesion_kernel<<<grid_size, block_size, 0, stream>>>(
                                self.pos_in_x.as_device_ptr(),
                                self.pos_in_y.as_device_ptr(),
                                self.pos_in_z.as_device_ptr(),
                                self.force_x.as_device_ptr(),
                                self.force_y.as_device_ptr(),
                                self.force_z.as_device_ptr(),
                                self.community_centroids_x.as_device_ptr(),
                                self.community_centroids_y.as_device_ptr(),
                                self.community_centroids_z.as_device_ptr(),
                                self.cluster_assignments.as_device_ptr(),
                                self.num_nodes as i32,
                                ncomm as i32,
                                cohesion_strength
                            ))?;
                        }
                    }
                }
            }
        }

        // Degree-weighted gravity correction: replaces uniform centering with
        // degree-aware gravity for connected nodes and peripheral shell force
        // for isolated nodes. Only runs when degree weights have been uploaded.
        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 6);

        // It replaces the uniform pull, so it runs exactly when the force pass applied that pull:
        // on its own its first term would push every node outward.
        let centring_on = params.feature_flags
            & crate::models::simulation_params::FeatureFlags::ENABLE_CENTERING
            != 0;
        if self.degree_weights_available && centring_on && params.center_gravity_k > 0.0 {
            if let Ok(dw_gravity_kernel) =
                self._module.get_function("degree_weighted_gravity_kernel")
            {
                // Target shell radius for degree-0 nodes. MUST NOT be derived from
                // the live full-graph AABB: isolated nodes dominate that AABB once
                // they drift, which makes the shell force self-referential and
                // unbounded. See `peripheral_shell_radius`.
                let extent = if params.viewport_bounds > 0.0 {
                    aabb
                } else {
                    self.connected_extent()?.unwrap_or(Aabb {
                        min: [0.0; 3],
                        max: [0.0; 3],
                    })
                };
                let peripheral_radius = peripheral_shell_radius(&extent, params.viewport_bounds);
                let isolated_spring_k = 0.01f32; // Gentle spring toward peripheral shell

                let stream = &self.stream;
                // SAFETY: Degree-weighted gravity kernel launch is safe because:
                // 1. pos_in_* buffers are valid DeviceBuffers with capacity >= num_nodes
                // 2. force_* buffers contain accumulated forces from the force pass
                // 3. degree_weight buffer was uploaded via upload_degree_weights()
                // 4. All scalar parameters are finite floats
                unsafe {
                    launch!(
                        dw_gravity_kernel<<<grid_size, block_size, 0, stream>>>(
                        self.pos_in_x.as_device_ptr(),
                        self.pos_in_y.as_device_ptr(),
                        self.pos_in_z.as_device_ptr(),
                        self.force_x.as_device_ptr(),
                        self.force_y.as_device_ptr(),
                        self.force_z.as_device_ptr(),
                        self.degree_weight.as_device_ptr(),
                        self.num_nodes as i32,
                        params.center_gravity_k,
                        peripheral_radius,
                        isolated_spring_k
                    ))?;
                }
            }
        }

        // Semantic forces: add the ontology-derived forces to the live force buffers before
        // integration, exactly as configured in the central settings store. Present only after
        // `enable_semantic`; `semantic_active` is false when every force is switched off.
        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 7);

        if self.semantic_active {
            if let Some(sem) = &self.semantic {
                if sem.num_nodes() == self.num_nodes {
                    sem.apply(
                        &self.stream,
                        self.pos_in_x.as_device_ptr(),
                        self.pos_in_y.as_device_ptr(),
                        self.pos_in_z.as_device_ptr(),
                        self.force_x.as_device_ptr(),
                        self.force_y.as_device_ptr(),
                        self.force_z.as_device_ptr(),
                    )?;
                } else {
                    // Graph resized since the metadata was uploaded: applying stale per-node
                    // arrays would push the wrong nodes. Skip until `enable_semantic` runs again.
                    log::warn!(
                        "semantic forces skipped: metadata for {} nodes, graph has {}",
                        sem.num_nodes(),
                        self.num_nodes
                    );
                }
            }
        }

        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 8);

        self.sync_anneal_start(params.temperature, params.cooling_rate)?;
        let integrate_pass_kernel = self._module.get_function(self.integrate_pass_kernel_name)?;
        let stream = &self.stream;
        // SAFETY: Integration kernel launch is safe because:
        // 1. All input buffers (pos_in_*, vel_in_*, force_*, mass) contain data from force pass
        // 2. All output buffers (pos_out_*, vel_out_*) are valid DeviceBuffers with capacity >= num_nodes
        // 3. class_id and class_mass are ontology metadata buffers loaded at construction
        // 4. The kernel performs Verlet integration using c_params constants from device memory
        // 5. After this kernel, swap_buffers() exchanges input/output for next iteration
        unsafe {
            launch!(
                integrate_pass_kernel<<<grid_size, block_size, 0, stream>>>(
                self.pos_in_x.as_device_ptr(),
                self.pos_in_y.as_device_ptr(),
                self.pos_in_z.as_device_ptr(),
                self.vel_in_x.as_device_ptr(),
                self.vel_in_y.as_device_ptr(),
                self.vel_in_z.as_device_ptr(),
                self.force_x.as_device_ptr(),
                self.force_y.as_device_ptr(),
                self.force_z.as_device_ptr(),
                self.mass.as_device_ptr(),
                self.pos_out_x.as_device_ptr(),
                self.pos_out_y.as_device_ptr(),
                self.pos_out_z.as_device_ptr(),
                self.vel_out_x.as_device_ptr(),
                self.vel_out_y.as_device_ptr(),
                self.vel_out_z.as_device_ptr(),
                self.num_nodes as i32,
                // Ontology class metadata
                self.class_id.as_device_ptr(),
                DevicePointer::<f32>::null(), // class_charge: not read
                self.class_mass.as_device_ptr(),
                // FA2 adaptive speed: previous-step forces for swing/traction
                self.prev_force_x.as_device_ptr(),
                self.prev_force_y.as_device_ptr(),
                self.prev_force_z.as_device_ptr(),
                // Per-node pinned mask: pinned nodes skip integration (held in place)
                // but still exert forces on neighbours.
                self.pinned_mask.as_device_ptr()
            ))?;
        }

        crate::actors::gpu::force_compute_actor::kernel_stage_mark(&self.stream, 9);

        let completion_event = cust::event::Event::new(cust::event::EventFlags::DEFAULT)?;
        completion_event.record(&self.stream)?;

        self.finish_step(|| completion_event.query())?;

        if self.iteration % 100 == 0 {
            let (memory_used, utilization, resize_count) = self.get_memory_metrics();
            let grid_occupancy = self.get_grid_occupancy(grid.cells);
            info!("Performance metrics [iter {}]: Memory: {:.1}MB ({:.1}% utilized), Grid occupancy: {:.1}%, Resizes: {}",
                  self.iteration, memory_used as f32 / 1024.0 / 1024.0,
                  utilization * 100.0, grid_occupancy * 100.0, resize_count);
        }

        Ok(())
    }

    /// Wait for the step's kernels, then make their output the current state. If they failed or did
    /// not end in time, the state and the step count stay as they were.
    fn finish_step(&mut self, query: impl FnMut() -> CudaResult<EventStatus>) -> Result<()> {
        wait_until_ready(query, GPU_WAIT_LIMIT)?;
        self.swap_buffers();
        self.iteration += 1;
        Ok(())
    }

    /// Load the semantic PTX and upload `inputs` for the current graph, then apply `config`.
    /// Replaces any previous semantic state.
    pub fn enable_semantic(
        &mut self,
        ptx: &str,
        inputs: &super::semantic::SemanticInputs,
        config: &visionclaw_domain::types::SemanticForces,
    ) -> Result<()> {
        if inputs.num_nodes() != self.num_nodes {
            return Err(anyhow!(
                "semantic inputs describe {} nodes but the GPU graph has {}",
                inputs.num_nodes(),
                self.num_nodes
            ));
        }
        self.semantic = Some(super::semantic::SemanticGpu::new(ptx, inputs, config)?);
        self.semantic_active = config.any_enabled();
        Ok(())
    }

    /// Push a new stored configuration to the device. A no-op error if semantic state was
    /// never uploaded (the caller decides whether to build it first).
    pub fn set_semantic_config(
        &mut self,
        config: &visionclaw_domain::types::SemanticForces,
    ) -> Result<()> {
        let sem = self
            .semantic
            .as_mut()
            .ok_or_else(|| anyhow!("semantic forces are not initialised for this graph"))?;
        sem.set_config(config)?;
        self.semantic_active = config.any_enabled();
        Ok(())
    }

    /// Switch the elastic spring overlay (ADR-2169 amendment, "spring mode while held") on or
    /// off for the next step. Call it every step with "any node held, or inside the settle
    /// window". The first step after it turns on snapshots every edge length on the GPU.
    pub fn set_hold_overlay(&mut self, on: bool) {
        self.hold_overlay.set_active(on);
    }

    /// Switch the overlay's spring term on or off for the next step: on while a node is held,
    /// off through the settle window. A release therefore places the node: the snapshot is not
    /// consulted again, and the next hold takes a fresh one. Needs `set_hold_overlay(true)`.
    pub fn set_hold_springs(&mut self, on: bool) {
        self.hold_overlay.set_springs(on);
    }

    /// Override the held-only spring gain (calibration and tests).
    pub fn set_hold_spring_gain(&mut self, gain: f32) {
        self.hold_spring_gain = gain;
    }

    /// Override [`super::HOLD_FOLLOW_SHARE`] (calibration and control runs; 0 = off).
    pub fn set_hold_follow_share(&mut self, share: f32) {
        self.hold_follow_share = share;
    }

    /// Edge-length snapshots taken so far (diagnostics and tests).
    pub fn hold_overlay_snapshot_count(&self) -> u64 {
        self.hold_overlay.snapshot_count()
    }

    pub fn execute_physics_step_with_bypass(
        &mut self,
        params: &crate::models::simulation_params::SimulationParams,
        stability_bypass: bool,
    ) -> Result<()> {
        // ADR-2029: this is the authoritative derivation of the feature word that
        // reaches the device. It is deliberately a pure function in
        // `models::force_channels` rather than inline logic, so the final word can
        // be observed in tests across constraint residency and runtime SSSP
        // changes without a GPU — the closeout's acceptance condition. Two of its
        // inputs (constraint residency, the runtime SSSP toggle) are live device
        // state that `SimulationParams::to_sim_params()` cannot see, which is why
        // the converter's word is overwritten below rather than trusted.
        let feature_flags = crate::models::force_channels::derive_dispatch_feature_flags(
            crate::models::force_channels::ForceDispatchInputs::new(
                params,
                self.num_constraints,
                self.sssp_spring_adjust_enabled,
            ),
        );

        // Use SimulationParams::to_sim_params() which correctly maps ALL user-facing
        // settings to the GPU-compatible SimParams struct. Previous implementation
        // hardcoded many values (temperature, separation_radius, repulsion_cutoff, etc.)
        // which caused "nothing moves when I change settings" because those settings
        // never reached the GPU kernel.
        let mut sim_params = params.to_sim_params();
        sim_params.feature_flags = feature_flags;
        // Spring mode while held: the integrator takes the Verlet path so the pull is not
        // divided by FA2 swing. The stored `adaptive_speed` setting is untouched and applies
        // again as soon as the overlay ends.
        if self.hold_overlay.is_active() {
            sim_params.adaptive_speed = 0;
        }
        self.force_settings = params.force_settings;
        // Held-only gain: the spring is `gain` times stronger and its force cap scales with it,
        // or the cap would still saturate the pull at the stored `max_force / spring_k` stretch.
        if self.hold_overlay.springs_active() {
            sim_params.spring_k *= self.hold_spring_gain;
            sim_params.max_force *= self.hold_spring_gain;
        }

        // When stability_bypass is true, disable the GPU stability check so physics
        // runs unconditionally. This prevents the check_system_stability_kernel from
        // skipping physics when the system was at equilibrium before a parameter change.
        // A step the check skips would not take over what a community search found.
        if stability_bypass || self.community_search.is_searching() {
            sim_params.stability_threshold = 0.0;
        }
        if let Err(e) = self.follow_communities(sim_params.cluster_strength > 0.0) {
            log::warn!("[Cohesion] no new communities: {e}");
        }

        // Log GPU params on first iteration to confirm forces are enabled
        if self.iteration == 0 {
            info!(
                "GPU physics step: FIRST iter — feature_flags=0b{:b} (repel={}, spring={}, center={}), dt={}, repel_k={}, spring_k={}, damping={}, stability_bypass={}",
                feature_flags,
                feature_flags & 1 != 0,
                feature_flags & 2 != 0,
                feature_flags & 4 != 0,
                sim_params.dt, sim_params.repel_k, sim_params.spring_k,
                sim_params.damping, stability_bypass
            );
        }

        self.execute(sim_params)
    }

    pub fn get_node_positions(&mut self) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let _thread_context =
            Context::new(self.device).map_err(|e| anyhow!("Failed to set CUDA context: {}", e))?;

        let mut pos_x = vec![0.0f32; self.allocated_nodes];
        let mut pos_y = vec![0.0f32; self.allocated_nodes];
        let mut pos_z = vec![0.0f32; self.allocated_nodes];

        safe_copy_from_device(&self.pos_in_x, &mut pos_x, "pos_in_x")?;
        safe_copy_from_device(&self.pos_in_y, &mut pos_y, "pos_in_y")?;
        safe_copy_from_device(&self.pos_in_z, &mut pos_z, "pos_in_z")?;

        pos_x.truncate(self.num_nodes);
        pos_y.truncate(self.num_nodes);
        pos_z.truncate(self.num_nodes);

        Ok((pos_x, pos_y, pos_z))
    }

    pub fn get_node_velocities(&mut self) -> Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let _thread_context =
            Context::new(self.device).map_err(|e| anyhow!("Failed to set CUDA context: {}", e))?;

        let mut vel_x = vec![0.0f32; self.allocated_nodes];
        let mut vel_y = vec![0.0f32; self.allocated_nodes];
        let mut vel_z = vec![0.0f32; self.allocated_nodes];

        safe_copy_from_device(&self.vel_in_x, &mut vel_x, "vel_in_x")?;
        safe_copy_from_device(&self.vel_in_y, &mut vel_y, "vel_in_y")?;
        safe_copy_from_device(&self.vel_in_z, &mut vel_z, "vel_in_z")?;

        vel_x.truncate(self.num_nodes);
        vel_y.truncate(self.num_nodes);
        vel_z.truncate(self.num_nodes);

        Ok((vel_x, vel_y, vel_z))
    }

    /// Inject random velocity perturbation to break equilibrium after param changes.
    /// `factor` scales magnitude (0.3 = mild re-layout, 1.0 = strong shake).
    pub fn inject_velocity_perturbation(&mut self, factor: f32) -> Result<()> {
        // Bind the primary CUDA context to this thread. Called from spawn_blocking
        // worker threads which do not inherit the context, so the device copies below
        // would otherwise fail with CUDA_ERROR_INVALID_CONTEXT and poison the step.
        let _thread_context =
            Context::new(self.device).map_err(|e| anyhow!("Failed to set CUDA context: {}", e))?;
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let n = self.num_nodes.min(self.allocated_nodes);
        let mut vx = vec![0.0f32; self.allocated_nodes];
        let mut vy = vec![0.0f32; self.allocated_nodes];
        let mut vz = vec![0.0f32; self.allocated_nodes];
        safe_copy_from_device(&self.vel_in_x, &mut vx, "vel_in_x")?;
        safe_copy_from_device(&self.vel_in_y, &mut vy, "vel_in_y")?;
        safe_copy_from_device(&self.vel_in_z, &mut vz, "vel_in_z")?;
        let magnitude = factor * 2.0;
        for i in 0..n {
            vx[i] += rng.gen_range(-magnitude..magnitude);
            vy[i] += rng.gen_range(-magnitude..magnitude);
            vz[i] += rng.gen_range(-magnitude..magnitude);
        }
        safe_copy_to_device(&mut self.vel_in_x, &vx, "vel_in_x")?;
        safe_copy_to_device(&mut self.vel_in_y, &vy, "vel_in_y")?;
        safe_copy_to_device(&mut self.vel_in_z, &vz, "vel_in_z")?;
        Ok(())
    }

    /// Zero all node velocities on the GPU. Used by the divergence circuit
    /// breaker to drain runaway kinetic energy so the layout can re-settle from
    /// its restored (last-known-good) positions instead of re-exploding.
    pub fn reset_velocities(&mut self) -> Result<()> {
        let _thread_context =
            Context::new(self.device).map_err(|e| anyhow!("Failed to set CUDA context: {}", e))?;
        let zeros = vec![0.0f32; self.allocated_nodes];
        safe_copy_to_device(&mut self.vel_in_x, &zeros, "vel_in_x")?;
        safe_copy_to_device(&mut self.vel_in_y, &zeros, "vel_in_y")?;
        safe_copy_to_device(&mut self.vel_in_z, &zeros, "vel_in_z")?;
        Ok(())
    }
}

#[cfg(test)]
mod peripheral_shell_tests {
    use super::*;

    /// Live physics parameters read from the running dev container on 2026-09-02
    /// (`GET /api/settings/physics?graph=knowledge`), so the reproduction below
    /// reflects the deployment that produced the escape.
    struct P {
        dt: f32,
        mass: f32,
        damping: f32,
        max_force: f32,
        max_velocity: f32,
        isolated_spring_k: f32,
    }

    impl Default for P {
        fn default() -> Self {
            P {
                dt: 0.016,
                mass: 1.0,
                damping: 0.9,
                max_force: 150.0,
                max_velocity: 100.0,
                // Hard-coded in `execute_physics_step_with_bypass` alongside the kernel launch.
                isolated_spring_k: 0.01,
            }
        }
    }

    /// The AABB the reduction reports when a spherical shell of `n` isolated nodes
    /// at radius `r` dominates the extent — which is exactly the runaway regime,
    /// where the connected core (r < 320) no longer contributes to min/max.
    fn aabb_dominated_by_shell(r: f32) -> Aabb {
        Aabb {
            min: [-r, -r, -r],
            max: [r, r, r],
        }
    }

    /// One integration step of the radial dynamics a degree-0 node experiences.
    ///
    /// Mirrors `degree_weighted_gravity_kernel` (centre gravity cancelled, single
    /// radial spring toward `target`) followed by `integrate_pass_kernel`'s force
    /// clamp, damped velocity update and velocity clamp.
    fn step_isolated(r: f32, v: f32, target: f32, p: &P) -> (f32, f32) {
        let shell_force = -p.isolated_spring_k * (r - target);
        let force = shell_force.clamp(-p.max_force, p.max_force);
        let v = ((v + force * p.dt / p.mass) * p.damping).clamp(-p.max_velocity, p.max_velocity);
        (r + v * p.dt, v)
    }

    /// The pre-fix rule: target radius = live full-graph AABB diagonal.
    fn legacy_radius(aabb: &Aabb) -> f32 {
        let ex = aabb.max[0] - aabb.min[0];
        let ey = aabb.max[1] - aabb.min[1];
        let ez = aabb.max[2] - aabb.min[2];
        (ex * ex + ey * ey + ez * ez).sqrt()
    }

    /// REGRESSION: the legacy AABB-diagonal target is a positive feedback loop.
    ///
    /// Starting from a perfectly reasonable shell just inside the world bounds,
    /// the isolated nodes escape to tens of thousands of units with no external
    /// input — reproducing the observed r = 33,785 runaway numerically, on the CPU.
    #[test]
    fn legacy_aabb_diagonal_target_diverges() {
        let p = P::default();
        let (mut r, mut v) = (320.0f32, 0.0f32);
        let start = r;

        for _ in 0..200_000 {
            // The target is recomputed every step from the positions the force
            // itself produced — this self-reference is the defect.
            let target = legacy_radius(&aabb_dominated_by_shell(r));
            let (nr, nv) = step_isolated(r, v, target, &p);
            r = nr;
            v = nv;
        }

        assert!(
            r > 20_000.0,
            "expected the legacy rule to run away, got r = {r}"
        );
        assert!(r > start * 50.0, "expected unbounded growth, got r = {r}");
        assert!(v > 0.0, "escape velocity should stay outward, got v = {v}");
    }

    /// The legacy target always exceeds the shell's current radius, so the spring
    /// pushes outward no matter how far out the nodes already are. This is the
    /// "no fixed point" property stated in `peripheral_shell_radius`.
    #[test]
    fn legacy_target_always_exceeds_current_radius() {
        for r in [320.0f32, 1_000.0, 10_000.0, 33_785.0, 100_000.0] {
            let target = legacy_radius(&aabb_dominated_by_shell(r));
            assert!(
                target > r,
                "legacy target {target} must exceed r={r} (that is the runaway)"
            );
            // 2*r*sqrt(3) ~= 3.46r — matches the measured diag/r = 3.444 on the
            // live container across four snapshots.
            assert!((target / r - 3.4641).abs() < 1e-3, "ratio drift at r={r}");
        }
    }

    /// THE FIX: anchored to `viewport_bounds`, the target no longer depends on the
    /// positions the force produces, so the shell has a stable fixed point inside
    /// the world and the same simulation converges instead of diverging.
    #[test]
    fn bounds_anchored_target_converges() {
        let p = P::default();
        let bounds = 400.0f32; // live `boundsSize`
        let (mut r, mut v) = (320.0f32, 0.0f32);

        for _ in 0..200_000 {
            let target = peripheral_shell_radius(&aabb_dominated_by_shell(r), bounds);
            let (nr, nv) = step_isolated(r, v, target, &p);
            r = nr;
            v = nv;
        }

        let expected = bounds * PERIPHERAL_SHELL_BOUNDS_FRACTION;
        assert!(
            (r - expected).abs() < 1.0,
            "shell should settle at {expected}, got {r}"
        );
        assert!(r <= bounds, "shell must stay inside bounds, got {r}");
    }

    /// A shell that has *already* escaped is reeled back inside the world rather
    /// than pushed further out — i.e. the fix also recovers the live bad state.
    #[test]
    fn escaped_shell_is_recovered() {
        let p = P::default();
        let bounds = 400.0f32;
        // The radius actually measured on the running container.
        let (mut r, mut v) = (33_785.0f32, 0.0f32);

        for _ in 0..2_000_000 {
            let target = peripheral_shell_radius(&aabb_dominated_by_shell(r), bounds);
            let (nr, nv) = step_isolated(r, v, target, &p);
            r = nr;
            v = nv;
            if r <= bounds {
                break;
            }
        }

        assert!(
            r <= bounds,
            "escaped shell must return inside bounds, got {r}"
        );
    }

    /// The sign inversion at the heart of the fix, stated directly.
    #[test]
    fn fix_inverts_force_direction_for_an_escaped_shell() {
        let escaped = 33_785.0f32;
        let aabb = aabb_dominated_by_shell(escaped);

        let legacy_target = legacy_radius(&aabb);
        let fixed_target = peripheral_shell_radius(&aabb, 400.0);

        // force sign = -(r - target): positive is outward.
        assert!(
            -(escaped - legacy_target) > 0.0,
            "legacy rule pushes an escaped shell further out"
        );
        assert!(
            -(escaped - fixed_target) < 0.0,
            "fixed rule pulls an escaped shell back in"
        );
    }

    #[test]
    fn bounds_enabled_target_is_constant_and_inside_the_soft_zone() {
        // Independent of the AABB — that independence *is* the fix.
        for r in [320.0f32, 33_785.0, 1e6] {
            let got = peripheral_shell_radius(&aabb_dominated_by_shell(r), 400.0);
            assert_eq!(got, 320.0);
        }
        // 0.8 * bounds is exactly where the kernel's soft boundary begins, so the
        // boundary force contains the shell rather than fighting it.
        assert_eq!(
            peripheral_shell_radius(&aabb_dominated_by_shell(1.0), 400.0),
            400.0 * 0.8
        );
    }

    #[test]
    fn bounds_disabled_falls_back_but_stays_capped() {
        // `enable_bounds = false` forces `viewport_bounds` to 0.0 in SimParams.
        let small = peripheral_shell_radius(&aabb_dominated_by_shell(100.0), 0.0);
        assert!((small - 100.0 * 2.0 * 3.0f32.sqrt()).abs() < 1e-2);

        let huge = peripheral_shell_radius(&aabb_dominated_by_shell(1e9), 0.0);
        assert_eq!(huge, PERIPHERAL_SHELL_UNBOUNDED_CAP);
    }

    #[test]
    fn non_finite_extent_does_not_produce_a_nan_target() {
        let nan_aabb = Aabb {
            min: [f32::NAN; 3],
            max: [f32::NAN; 3],
        };
        let r = peripheral_shell_radius(&nan_aabb, 0.0);
        assert!(r.is_finite(), "NaN AABB must not yield a NaN shell radius");
    }
}

/// Real-device regression tests for the spatial-grid build (audit findings #1, #2).
///
/// They skip, loudly, when no CUDA device or PTX is available so non-GPU CI stays
/// green; on a GPU host they run the actual kernels over several frames, because the
/// sort defect only appears from the second frame onwards.
#[cfg(test)]
mod grid_gpu_tests {
    use super::*;
    use cust::memory::CopyDestination;

    const N: usize = 3000;

    fn lcg(seed: &mut u64) -> f32 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*seed >> 33) as f32) / (u32::MAX >> 1) as f32
    }

    fn gpu() -> Option<(cust::context::Context, UnifiedGPUCompute)> {
        let ctx = visionclaw_gpu::test_device::context("grid_gpu_tests")?;
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let mut g = UnifiedGPUCompute::new(N, N * 2, &ptx).expect("engine");
        let mut seed = 42u64;
        let (mut x, mut y, mut z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        for i in 0..N {
            x[i] = (lcg(&mut seed) - 0.5) * 2000.0;
            y[i] = (lcg(&mut seed) - 0.5) * 2000.0;
            z[i] = (lcg(&mut seed) - 0.5) * 2000.0;
        }
        g.upload_positions(&x, &y, &z).expect("upload positions");
        // A ring, so the CSR upload is valid.
        let offsets: Vec<i32> = (0..=N as i32).collect();
        let cols: Vec<i32> = (0..N as i32).map(|i| (i + 1) % N as i32).collect();
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N])
            .expect("upload edges");
        Some((ctx, g))
    }

    /// Physics must actually run: with the stability gate on, a fresh graph (all
    /// velocities zero) is judged "at rest" and the whole step, grid build included,
    /// is skipped, leaving every buffer zero.
    fn params() -> SimParams {
        let mut p = SimParams::new();
        p.stability_threshold = 0.0;
        // The grid cell is floored at the repulsion cutoff, so a small cutoff is what gives the
        // sort / bounds tests many cells to be meaningful about (the live 400 gives only a few).
        p.repulsion_cutoff = 60.0;
        p
    }

    /// The scene box covers every node; the connected box leaves out nodes of zero degree.
    #[test]
    fn scene_and_connected_boxes_match_the_host() {
        let Some((_ctx, mut g)) = gpu() else {
            return;
        };
        let (x, y, z) = g.get_node_positions().expect("positions");
        // The outermost node on each axis is isolated, so the two boxes must differ.
        let mut weight = vec![1.0f32; N];
        for axis in [&x, &y, &z] {
            let far = (0..N).max_by(|&a, &b| axis[a].total_cmp(&axis[b])).unwrap();
            weight[far] = 0.0;
        }
        g.degree_weight.copy_from(&weight).expect("weights");
        g.degree_weights_available = true;

        let host = |keep: &dyn Fn(usize) -> bool| {
            let mut b = ([f32::MAX; 3], [f32::MIN; 3]);
            for i in (0..N).filter(|&i| keep(i)) {
                for (axis, v) in [x[i], y[i], z[i]].into_iter().enumerate() {
                    b.0[axis] = b.0[axis].min(v);
                    b.1[axis] = b.1[axis].max(v);
                }
            }
            b
        };
        let scene = g.reduce_scene_aabb().expect("scene box");
        let connected = g.connected_extent().expect("connected box").expect("some");
        assert_eq!((scene.min, scene.max), host(&|_| true));
        assert_eq!((connected.min, connected.max), host(&|i| weight[i] > 0.0));
        assert_ne!(scene.max, connected.max);
    }

    /// Guards against a vacuous pass: a collapsed grid (one key for every node) makes
    /// any pairing or bounds check trivially true.
    fn assert_grid_is_populated(keys: &[i32]) {
        let mut d = keys.to_vec();
        d.sort_unstable();
        d.dedup();
        assert!(
            d.len() > 50,
            "grid collapsed to {} distinct cells; the test would prove nothing",
            d.len()
        );
    }

    fn read(buf: &DeviceBuffer<i32>, len: usize) -> Vec<i32> {
        let mut v = vec![0i32; len];
        buf.index(0..len).copy_to(&mut v[..]).expect("device read");
        v
    }

    #[test]
    fn sort_pairs_every_key_with_its_own_node_on_every_frame() {
        let Some((_ctx, mut g)) = gpu() else { return };
        g.repulsion_path_override = Some(RepulsionPath::Grid);
        for frame in 0..4 {
            g.execute(params()).expect("execute");
            g.stream.synchronize().expect("sync");
            let keys = read(&g.cell_keys, N);
            let sorted = read(&g.sorted_node_indices, N);
            let sorted_keys = read(&g.sort_keys_out, N);
            assert_grid_is_populated(&keys);

            let mut seen = vec![false; N];
            for &i in &sorted {
                assert!(
                    (0..N as i32).contains(&i),
                    "frame {frame}: index {i} out of range"
                );
                assert!(!seen[i as usize], "frame {frame}: node {i} listed twice");
                seen[i as usize] = true;
            }
            let wrong = (0..N)
                .filter(|&j| keys[sorted[j] as usize] != sorted_keys[j])
                .count();
            assert_eq!(wrong, 0, "frame {frame}: {wrong}/{N} sorted slots hold a node whose cell key differs from the slot's key");
        }
    }

    #[test]
    fn cells_with_no_nodes_are_empty_ranges_every_frame() {
        let Some((_ctx, mut g)) = gpu() else { return };
        g.repulsion_path_override = Some(RepulsionPath::Grid);
        for frame in 0..3 {
            g.execute(params()).expect("execute");
            g.stream.synchronize().expect("sync");
            let keys = read(&g.sort_keys_out, N);
            let cells = g.max_grid_cells;
            let (start, end) = (read(&g.cell_start, cells), read(&g.cell_end, cells));
            let occupied: std::collections::HashSet<i32> = keys.iter().copied().collect();
            let stale = (0..cells)
                .filter(|&c| !occupied.contains(&(c as i32)) && start[c] != end[c])
                .count();
            assert_eq!(
                stale, 0,
                "frame {frame}: {stale} empty cells still carry a non-empty range"
            );
        }
    }

    fn read_f32(buf: &DeviceBuffer<f32>, len: usize) -> Vec<f32> {
        let mut v = vec![0f32; len];
        buf.index(0..len).copy_to(&mut v[..]).expect("device read");
        v
    }

    /// Newton's third law for the whole step: with gravity, jitter and bounds off, repulsion
    /// and spring forces are equal and opposite, so the NET force over a closed system is ~0
    /// and its centroid cannot translate. A systematic net force is what makes a whole
    /// layout creep across the scene (the live graph's centroid sat at (188, 1, 115) and
    /// kept moving while 43% of nodes were outside the bounds box).
    #[test]
    fn net_force_over_a_closed_system_is_zero() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let n = N as i32;
        let offsets: Vec<i32> = (0..=n).map(|i| i * 2).collect();
        let mut cols = Vec::with_capacity(N * 2);
        for i in 0..n {
            cols.push((i + n - 1) % n);
            cols.push((i + 1) % n);
        }
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N * 2])
            .expect("symmetric edges");
        let mut p = params();
        p.center_gravity_k = 0.0;
        p.gravity = 0.0;
        p.temperature = 0.0;
        p.viewport_bounds = 1.0e9;
        g.execute(p).expect("execute");
        g.stream.synchronize().expect("sync");
        let (fx, fy, fz) = (
            read_f32(&g.force_x, N),
            read_f32(&g.force_y, N),
            read_f32(&g.force_z, N),
        );
        let net = [
            fx.iter().sum::<f32>(),
            fy.iter().sum::<f32>(),
            fz.iter().sum::<f32>(),
        ];
        let total: f32 = (0..N)
            .map(|i| (fx[i] * fx[i] + fy[i] * fy[i] + fz[i] * fz[i]).sqrt())
            .sum();
        let net_mag = (net[0] * net[0] + net[1] * net[1] + net[2] * net[2]).sqrt();
        println!(
            "NET_FORCE net={net:?} |net|={net_mag} sum|f|={total} ratio={}",
            net_mag / total.max(1e-9)
        );
        assert!(
            total > 0.0,
            "forces must actually be computed (got all zeros)"
        );
        assert!(
            net_mag / total < 1.0e-3,
            "net force {net_mag} is {:.4} of the total {total}: forces are not equal and opposite",
            net_mag / total
        );
    }

    /// The neighbour stencil visits only the 3x3x3 cells around a node, so it sees every node
    /// inside `repulsion_cutoff` ONLY when the cell is at least as large as the cutoff. The
    /// step auto-tunes the cell from the scene volume and meant to floor it at the cutoff, but
    /// the floor was `cutoff.min(10.0)`: the cell stayed ~57 units while the live cutoff was
    /// 400, so repulsion silently stopped at 1-2 cells and which pairs interacted depended on
    /// cell boundaries, not distance. This compares the GPU repulsion field with an independent
    /// CPU all-pairs reference (classic branch: repel_k / (d^2 + eps), no charges, no springs).
    #[test]
    fn gpu_repulsion_matches_an_all_pairs_cpu_reference_within_the_cutoff() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let mut seed = 7u64;
        let (mut x, mut y, mut z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        for i in 0..N {
            x[i] = (lcg(&mut seed) - 0.5) * 600.0;
            y[i] = (lcg(&mut seed) - 0.5) * 600.0;
            z[i] = (lcg(&mut seed) - 0.5) * 600.0;
        }
        for path in [RepulsionPath::Grid, RepulsionPath::AllPairs] {
            g.repulsion_path_override = Some(path);
            g.upload_positions(&x, &y, &z).expect("positions");
            let mut p = params();
            p.center_gravity_k = 0.0;
            p.gravity = 0.0;
            p.temperature = 0.0;
            p.viewport_bounds = 1.0e9;
            p.spring_k = 0.0;
            p.separation_radius = 0.0;
            p.max_force = 1.0e9;
            p.lin_log_mode = 0;
            p.repulsion_cutoff = 400.0;
            let (repel_k, eps, cutoff) = (
                p.repel_k as f64,
                p.repulsion_softening_epsilon as f64,
                p.repulsion_cutoff as f64,
            );
            g.execute(p).expect("execute");
            g.stream.synchronize().expect("sync");
            let (fx, fy, fz) = (
                read_f32(&g.force_x, N),
                read_f32(&g.force_y, N),
                read_f32(&g.force_z, N),
            );

            let (mut diff2, mut ref2) = (0f64, 0f64);
            for i in 0..N {
                let mut r = [0f64; 3];
                for j in 0..N {
                    if i == j {
                        continue;
                    }
                    let d = [
                        (x[i] - x[j]) as f64,
                        (y[i] - y[j]) as f64,
                        (z[i] - z[j]) as f64,
                    ];
                    let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                    if d2 < cutoff * cutoff && d2 > 1e-6 {
                        let dist = d2.sqrt();
                        let k = repel_k / (d2 + eps) / dist;
                        for a in 0..3 {
                            r[a] += d[a] * k;
                        }
                    }
                }
                let got = [fx[i] as f64, fy[i] as f64, fz[i] as f64];
                for a in 0..3 {
                    diff2 += (got[a] - r[a]).powi(2);
                    ref2 += r[a].powi(2);
                }
            }
            let rel = (diff2 / ref2.max(1e-30)).sqrt();
            println!("REPULSION_ORACLE relative L2 error vs CPU all-pairs (cutoff 400), {path:?}: {rel:.4}");
            assert!(ref2 > 0.0, "reference forces must be non-zero");
            assert!(rel < 0.01, "{path:?}: GPU repulsion differs from the all-pairs reference by {:.1}%: pairs inside the cutoff are being dropped", rel * 100.0);
        }
    }

    /// An all-pairs step skips the grid, so its cell ranges go stale. `ensure_spatial_grid` builds
    /// them over the current positions, exactly once, for local outlier factor.
    #[test]
    fn an_all_pairs_step_skips_the_grid_and_a_reader_can_ask_for_it() {
        let Some((_ctx, mut g)) = gpu() else { return };
        g.repulsion_path_override = Some(RepulsionPath::AllPairs);
        g.execute(params()).expect("execute");
        assert!(!g.spatial_grid_current);
        assert!(
            read(&g.cell_end, g.max_grid_cells).iter().all(|&c| c == 0),
            "an all-pairs step must not build the grid"
        );

        g.ensure_spatial_grid().expect("grid");
        assert!(g.spatial_grid_current);
        let sorted_keys = read(&g.sort_keys_out, N);
        assert_grid_is_populated(&sorted_keys);
        let cells = g.max_grid_cells;
        let (start, end) = (read(&g.cell_start, cells), read(&g.cell_end, cells));
        let covered: i32 = start.iter().zip(&end).map(|(s, e)| e - s).sum();
        assert_eq!(covered, N as i32, "every node is in exactly one cell");
        assert!(sorted_keys.windows(2).all(|w| w[0] <= w[1]));

        g.repulsion_path_override = Some(RepulsionPath::Grid);
        g.execute(params()).expect("execute");
        assert!(g.spatial_grid_current, "a grid step leaves a current grid");
    }

    /// While the layout is frozen no step refreshes the grid, so an upload after a grid step has to
    /// mark it stale or a reader gets the cells of the old positions.
    #[test]
    fn moved_nodes_make_a_reader_rebuild_the_grid() {
        let Some((_ctx, mut g)) = gpu() else { return };
        g.repulsion_path_override = Some(RepulsionPath::Grid);
        g.execute(params()).expect("execute");
        assert!(g.spatial_grid_current);

        // Every node in one place: every node in one cell.
        let same = vec![5.0f32; N];
        g.update_positions_only(&same, &same, &same)
            .expect("positions");
        g.ensure_spatial_grid().expect("grid");
        let cells = g.max_grid_cells;
        let (start, end) = (read(&g.cell_start, cells), read(&g.cell_end, cells));
        let occupied: Vec<i32> = start
            .iter()
            .zip(&end)
            .map(|(s, e)| e - s)
            .filter(|&n| n > 0)
            .collect();
        assert_eq!(occupied, [N as i32], "the grid still holds the old cells");
    }

    /// The temperature setting works however long the server has been up, and each change, reheat
    /// or new graph starts the anneal again. The decay used to run over the lifetime step counter,
    /// so after 15,000 steps at the default cooling rate it had multiplied the noise by 3e-7.
    #[test]
    fn temperature_still_moves_the_layout_after_fifteen_thousand_steps() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let mut cold = params();
        cold.warmup_iterations = 0;
        cold.temperature = 0.0;
        cold.cooling_rate = 0.001;
        cold.adaptive_speed = 0; // no swing memory, so a run depends on its start alone
        for _ in 0..15_000 {
            g.execute(cold).expect("step");
        }
        let from = g.get_node_positions().expect("positions");
        // Twenty steps from the same state, as (mean distance from the cold run, that run).
        let mut run = |p: SimParams, restart: bool| -> Vec<f32> {
            g.upload_positions(&from.0, &from.1, &from.2)
                .expect("positions");
            g.reset_velocities().expect("velocities");
            if restart {
                g.restart_annealing();
            }
            for _ in 0..20 {
                g.execute(p).expect("step");
            }
            g.get_node_positions().expect("positions").0
        };
        let mean = |a: &[f32], b: &[f32]| -> f32 {
            a.iter().zip(b).map(|(u, v)| (u - v).abs()).sum::<f32>() / N as f32
        };
        let still = run(cold, false);
        assert!(
            mean(&still, &run(cold, false)) < 1e-3,
            "control: repeatable"
        );

        let mut warm = cold;
        warm.temperature = 0.6;
        warm.cooling_rate = 0.5; // gone after a few steps, so a restart is visible
        let changed = mean(&still, &run(warm, false));
        assert!(changed > 1e-3, "temperature 0.6 moved nodes by {changed}");
        let decayed = mean(&still, &run(warm, false));
        assert!(decayed < changed / 100.0, "the anneal must end: {decayed}");
        let reheated = mean(&still, &run(warm, true));
        assert!(
            reheated > changed / 10.0,
            "a reheat restarts it: {reheated}"
        );
    }

    /// The grid and all-pairs paths lay the same graph out the same way.
    #[test]
    fn both_repulsion_paths_step_alike() {
        let run = |path: RepulsionPath| {
            let (_ctx, mut g) = gpu()?;
            g.repulsion_path_override = Some(path);
            let mut p = params();
            p.temperature = 0.0;
            for _ in 0..5 {
                g.execute(p).expect("execute");
            }
            g.stream.synchronize().expect("sync");
            Some(g.get_node_positions().expect("positions"))
        };
        let (Some(a), Some(b)) = (run(RepulsionPath::Grid), run(RepulsionPath::AllPairs)) else {
            return;
        };
        let worst = [(&a.0, &b.0), (&a.1, &b.1), (&a.2, &b.2)]
            .iter()
            .flat_map(|(u, v)| u.iter().zip(v.iter()))
            .map(|(u, v)| (u - v).abs())
            .fold(0f32, f32::max);
        // Positions reach 1000 units, where one f32 step is 6e-5.
        assert!(worst < 5e-3, "paths differ by {worst} units after 5 steps");
    }

    #[test]
    fn the_repulsion_path_follows_the_node_count_and_the_grid() {
        use RepulsionPath::{AllPairs, Grid};
        assert_eq!(RepulsionPath::choose(500, [100, 100, 100]), AllPairs);
        assert_eq!(RepulsionPath::choose(9_688, [4, 4, 4]), AllPairs);
        assert_eq!(RepulsionPath::choose(9_688, [30, 30, 30]), Grid);
        assert_eq!(
            RepulsionPath::choose(9_688, [4, 4, 30]),
            Grid,
            "long and thin"
        );
    }

    fn stats(mut v: Vec<f32>) -> (f32, f32, f32) {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (v[v.len() / 2], v[v.len() * 95 / 100], *v.last().unwrap())
    }

    /// Measurement, not a pass/fail check: per-node force magnitude of the live force pass and of
    /// each semantic force at its default, on a 9.5k-node graph with random types/levels. Run with
    /// `--nocapture` to read the table that the stored defaults were chosen from.
    #[test]
    #[ignore = "calibration measurement; run explicitly with --ignored --nocapture"]
    fn semantic_force_magnitudes_against_the_live_force_field() {
        use crate::utils::unified_gpu_compute::semantic::{SemanticGpu, SemanticInputs};
        use visionclaw_domain::types::SemanticForces;
        const M: usize = 9478;
        let Some(_ctx) = visionclaw_gpu::test_device::context(
            "semantic_force_magnitudes_against_the_live_force_field",
        ) else {
            return;
        };
        let ptx = crate::utils::ptx::load_ptx_sync().expect("ptx");
        let sem_ptx = visionclaw_gpu::ptx_loader::load_ptx_module_sync(
            visionclaw_gpu::ptx_loader::PTXModule::SemanticForces,
        )
        .expect("semantic ptx");
        let mut g = UnifiedGPUCompute::new(M, M * 2, &ptx).expect("gpu");
        let mut seed = 99u64;
        let (mut x, mut y, mut z) = (vec![0f32; M], vec![0f32; M], vec![0f32; M]);
        for i in 0..M {
            // a cloud like the live one: centred off-origin, ~r 100
            x[i] = (lcg(&mut seed) - 0.5) * 300.0;
            y[i] = (lcg(&mut seed) - 0.5) * 200.0;
            z[i] = (lcg(&mut seed) - 0.5) * 200.0;
        }
        g.upload_positions(&x, &y, &z).unwrap();
        let n = M as i32;
        let offsets: Vec<i32> = (0..=n).map(|i| i * 2).collect();
        let mut cols = Vec::new();
        for i in 0..n {
            cols.push((i + n - 1) % n);
            cols.push((i + 1) % n);
        }
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; M * 2])
            .unwrap();

        // live field
        let mut p = params();
        p.center_gravity_k = 0.0;
        p.gravity = 0.0;
        p.temperature = 0.0;
        p.viewport_bounds = 1.0e9;
        p.repulsion_cutoff = 400.0;
        p.repel_k = 120.0;
        p.spring_k = 12.0;
        p.rest_length = 50.0;
        g.execute(p).unwrap();
        g.stream.synchronize().unwrap();
        let (fx, fy, fz) = (
            read_f32(&g.force_x, M),
            read_f32(&g.force_y, M),
            read_f32(&g.force_z, M),
        );
        let live: Vec<f32> = (0..M)
            .map(|i| (fx[i] * fx[i] + fy[i] * fy[i] + fz[i] * fz[i]).sqrt())
            .collect();
        let (m, p95, mx) = stats(live);
        println!(
            "MAGNITUDE live repulsion+spring           median {m:9.3}  p95 {p95:9.3}  max {mx:9.3}"
        );

        // random metadata
        let mut r = |k: u32| (lcg(&mut seed) * k as f32) as i32 % k as i32;
        let inputs = SemanticInputs {
            node_types: (0..M).map(|_| r(9)).collect(),
            hierarchy_levels: (0..M).map(|_| if r(10) < 6 { r(8) } else { -1 }).collect(),
            middle_level: 3.5,
            physicality: (0..M).map(|_| r(4)).collect(),
            role: (0..M).map(|_| r(5)).collect(),
            maturity: (0..M).map(|_| r(4)).collect(),
            cross_domain: (0..M).map(|_| r(4)).collect(),
            edge_src: (0..M as i32).collect(),
            edge_dst: (0..M as i32).map(|i| (i + 1) % n).collect(),
            edge_type: vec![0; M],
            edge_weight: vec![1.0; M],
        };
        let stream = &g.stream;
        let xs = DeviceBuffer::from_slice(&x).unwrap();
        let ys = DeviceBuffer::from_slice(&y).unwrap();
        let zs = DeviceBuffer::from_slice(&z).unwrap();
        let only = |name: &str| -> SemanticForces {
            let mut c = SemanticForces::default();
            c.dag.enabled = name == "dag";
            c.type_cluster.enabled = name == "type_cluster";
            c.collision.enabled = name == "collision";
            c.attribute_spring.enabled = name == "attribute_spring";
            c.physicality_cluster.enabled = name == "physicality";
            c.role_cluster.enabled = name == "role";
            c.maturity_layout.enabled = name == "maturity";
            c.cross_domain.enabled = name == "cross_domain";
            c
        };
        for name in [
            "dag",
            "type_cluster",
            "collision",
            "attribute_spring",
            "physicality",
            "role",
            "maturity",
            "cross_domain",
        ] {
            // (`only` enables exactly the force under test, whatever its stored default is)
            let sem = SemanticGpu::new(&sem_ptx, &inputs, &only(name)).expect("semantic");
            let fx = DeviceBuffer::from_slice(&vec![0f32; M]).unwrap();
            let fy = DeviceBuffer::from_slice(&vec![0f32; M]).unwrap();
            let fz = DeviceBuffer::from_slice(&vec![0f32; M]).unwrap();
            let t0 = std::time::Instant::now();
            sem.apply(
                stream,
                xs.as_device_ptr(),
                ys.as_device_ptr(),
                zs.as_device_ptr(),
                fx.as_device_ptr(),
                fy.as_device_ptr(),
                fz.as_device_ptr(),
            )
            .unwrap();
            stream.synchronize().unwrap();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let (a, b, c) = (read_f32(&fx, M), read_f32(&fy, M), read_f32(&fz, M));
            let mags: Vec<f32> = (0..M)
                .map(|i| (a[i] * a[i] + b[i] * b[i] + c[i] * c[i]).sqrt())
                .collect();
            let (m, p95, mx) = stats(mags);
            println!("MAGNITUDE semantic {name:<18} median {m:9.3}  p95 {p95:9.3}  max {mx:9.3}   ({ms:.1} ms incl. launch)");
        }
    }

    const LIVE_NODES: usize = 9_688;
    const LIVE_EDGES: usize = 147_048;
    /// Live constraint count measured before ADR-2204 D5 (OWL mapper: 96,742 = 20,000 sibling-alignment + the rest
    /// DISTANCE / SEPARATION). Override with `TICK_CONSTRAINTS` (0 disables).
    const LIVE_CONSTRAINTS: usize = 96_742;
    /// ASSUMPTION: the ontology nodes the constraints touch are a skewed subset of the graph.
    const CONSTRAINT_NODE_POOL: usize = 3_000;

    /// xorshift64*: deterministic, so before/after runs see the same graph.
    struct BenchRng(u64);
    impl BenchRng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn unit(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32
        }
    }

    /// Barabasi-Albert preferential attachment, then trimmed/padded to exactly `LIVE_EDGES` edges.
    fn synthetic_edges(rng: &mut BenchRng) -> Vec<(usize, usize)> {
        let m = LIVE_EDGES / LIVE_NODES; // 15
        let mut targets: Vec<usize> = (0..=m).collect(); // repeated-endpoint urn
        let mut edges = Vec::with_capacity(LIVE_EDGES + LIVE_NODES);
        for a in 0..=m {
            for b in (a + 1)..=m {
                edges.push((a, b));
            }
        }
        for v in (m + 1)..LIVE_NODES {
            let mut picked = Vec::with_capacity(m);
            while picked.len() < m {
                let t = targets[(rng.next() as usize) % targets.len()];
                if t != v && !picked.contains(&t) {
                    picked.push(t);
                }
            }
            for t in picked {
                edges.push((v, t));
                targets.push(v);
                targets.push(t);
            }
        }
        while edges.len() < LIVE_EDGES {
            let a = (rng.next() as usize) % LIVE_NODES;
            let b = (rng.next() as usize) % LIVE_NODES;
            if a != b {
                edges.push((a, b));
            }
        }
        edges.truncate(LIVE_EDGES);
        edges
    }

    /// Live-sized constraint set: 20,000 ALIGNMENT (7, params[0] = axis), then alternating
    /// DISTANCE (0) / SEPARATION (6). Endpoints are drawn from a squared-uniform skew over the
    /// first `CONSTRAINT_NODE_POOL` nodes, so a few class nodes are hubs.
    fn synthetic_constraints(
        rng: &mut BenchRng,
        n: usize,
    ) -> Vec<crate::models::constraints::ConstraintData> {
        let pick = |rng: &mut BenchRng| {
            let u = rng.unit();
            ((u * u * CONSTRAINT_NODE_POOL as f32) as i32).min(CONSTRAINT_NODE_POOL as i32 - 1)
        };
        (0..n)
            .map(|i| {
                let (a, mut b) = (pick(rng), pick(rng));
                if a == b {
                    b = (a + 1) % CONSTRAINT_NODE_POOL as i32;
                }
                let mut c = crate::models::constraints::ConstraintData {
                    count: 2,
                    node_idx: [a, b, 0, 0],
                    weight: 0.5,
                    ..crate::models::constraints::ConstraintData::default()
                };
                if i < 20_000 {
                    c.kind = 7;
                    c.params[0] = (i % 3) as f32;
                } else if i % 2 == 0 {
                    c.kind = 0;
                    c.params[0] = 30.0;
                } else {
                    c.kind = 6;
                    c.params[0] = 60.0;
                }
                c
            })
            .collect()
    }

    /// `TICK_HUB=n` appends n DISTANCE constraints to node 0, a class node with n children. With the
    /// per-node index a node's thread walks its own list serially, so the longest list bounds the step.
    fn with_hub(
        mut v: Vec<crate::models::constraints::ConstraintData>,
    ) -> Vec<crate::models::constraints::ConstraintData> {
        let hub: usize = std::env::var("TICK_HUB")
            .ok()
            .and_then(|x| x.parse().ok())
            .unwrap_or(0);
        let mut rng = BenchRng(99);
        for _ in 0..hub {
            let b = 1 + (rng.next() as usize % (CONSTRAINT_NODE_POOL - 1)) as i32;
            v.push(crate::models::constraints::ConstraintData {
                kind: 0,
                count: 2,
                node_idx: [0, b, -1, -1],
                params: [30.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                weight: 0.5,
                ..crate::models::constraints::ConstraintData::default()
            });
        }
        v
    }

    fn live_shape_graph() -> UnifiedGPUCompute {
        let ptx = crate::utils::ptx::load_ptx_sync().expect("unified PTX");
        let mut rng = BenchRng(0x9E37_79B9_7F4A_7C15);
        let edges = synthetic_edges(&mut rng);

        let mut adj: Vec<Vec<(i32, f32)>> = vec![Vec::new(); LIVE_NODES];
        for &(a, b) in &edges {
            adj[a].push((b as i32, 1.0));
            adj[b].push((a as i32, 1.0));
        }
        let mut row = vec![0i32; LIVE_NODES + 1];
        let (mut col, mut w) = (Vec::new(), Vec::new());
        for (i, l) in adj.iter().enumerate() {
            for &(t, wt) in l {
                col.push(t);
                w.push(wt);
            }
            row[i + 1] = col.len() as i32;
        }

        // Random points in a ball: the same start the live graph is seeded from.
        let (mut px, mut py, mut pz) = (
            vec![0f32; LIVE_NODES],
            vec![0f32; LIVE_NODES],
            vec![0f32; LIVE_NODES],
        );
        for i in 0..LIVE_NODES {
            loop {
                let (x, y, z) = (
                    rng.unit() * 2.0 - 1.0,
                    rng.unit() * 2.0 - 1.0,
                    rng.unit() * 2.0 - 1.0,
                );
                if x * x + y * y + z * z <= 1.0 {
                    (px[i], py[i], pz[i]) = (x * 400.0, y * 400.0, z * 400.0);
                    break;
                }
            }
        }

        let mut gpu =
            UnifiedGPUCompute::new(LIVE_NODES, col.len(), &ptx).expect("GPU compute on device 0");
        gpu.initialize_graph(&row, &col, &w, [&px, &py, &pz], LIVE_NODES, col.len())
            .expect("graph upload");
        // Same degree weighting the actor uploads (log(1+deg), median-normalised).
        let dw: Vec<f32> = (0..LIVE_NODES)
            .map(|i| (1.0 + (row[i + 1] - row[i]) as f32).ln())
            .collect();
        let mut sorted: Vec<f32> = dw.iter().copied().filter(|&x| x > 1e-6).collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let norm = 1.0 / sorted[sorted.len() / 2];
        let dw: Vec<f32> = dw.iter().map(|&x| x * norm).collect();
        gpu.upload_degree_weights(&dw).expect("degree weights");
        gpu.upload_node_masses(&dw).expect("node masses");
        gpu.upload_repulsion(visionclaw_domain::weighting::RepulsionMode::Uniform)
            .expect("repulsion");
        gpu
    }

    /// The settings the live backend logs on its first step.
    fn live_params() -> crate::models::simulation_params::SimulationParams {
        let mut p = crate::models::simulation_params::SimulationParams::new();
        p.dt = 0.016;
        p.damping = 0.9;
        p.repel_k = 343.98535;
        p.spring_k = 12.0;
        p.center_gravity_k = 0.2;
        // Attribution knobs for the remaining force-pass cost: TICK_REPEL_K=0 / TICK_SPRING_K=0.
        if let Some(v) = std::env::var("TICK_REPEL_K")
            .ok()
            .and_then(|v| v.parse().ok())
        {
            p.repel_k = v;
        }
        if let Some(v) = std::env::var("TICK_SPRING_K")
            .ok()
            .and_then(|v| v.parse().ok())
        {
            p.spring_k = v;
        }
        p
    }

    fn timed_steps(
        gpu: &mut UnifiedGPUCompute,
        actor: &mut crate::actors::gpu::force_compute_actor::ForceComputeActor,
        p: &crate::models::simulation_params::SimulationParams,
        bypass: bool,
        steps: usize,
    ) -> f64 {
        let t = std::time::Instant::now();
        for _ in 0..steps {
            // The live per-step path: the actor decides whether the engine needs the set.
            actor.sync_constraints(gpu).expect("sync constraints");
            gpu.execute_physics_step_with_bypass(p, bypass)
                .expect("step");
        }
        t.elapsed().as_secs_f64() * 1000.0 / steps as f64
    }

    fn repeated(
        gpu: &mut UnifiedGPUCompute,
        actor: &mut crate::actors::gpu::force_compute_actor::ForceComputeActor,
        p: &crate::models::simulation_params::SimulationParams,
        bypass: bool,
        label: &str,
    ) -> f64 {
        let v: Vec<f64> = (0..3)
            .map(|_| timed_steps(gpu, actor, p, bypass, 150))
            .collect();
        let (lo, hi) = (
            v.iter().cloned().fold(f64::MAX, f64::min),
            v.iter().cloned().fold(f64::MIN, f64::max),
        );
        let mean = v.iter().sum::<f64>() / 3.0;
        println!(
            "{label:<34} {mean:7.2} ms/step = {:6.1} Hz   (3 reps x150, min {lo:.2} max {hi:.2})",
            1000.0 / mean
        );
        mean
    }

    /// Measurement: a step with "Levels" off and on, at the live graph size, with levels as
    /// large as those of `knowledge/` on 25 December 2026. The force compares the nodes of a level
    /// with each other, so its cost follows the largest ones. Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "timing measurement; run explicitly with --ignored --nocapture"]
    fn a_step_with_and_without_the_hierarchy_levels() {
        // Of 9,044 classes matched by file name; the last level stands for the few it missed.
        const LEVELS: [usize; 19] = [
            436, 1601, 1958, 1144, 683, 629, 657, 476, 413, 290, 371, 144, 96, 57, 49, 30, 5, 5, 1,
        ];
        let Some(_ctx) =
            visionclaw_gpu::test_device::context("a_step_with_and_without_the_hierarchy_levels")
        else {
            return;
        };
        let mut gpu = live_shape_graph();
        let mut actor = crate::actors::gpu::force_compute_actor::ForceComputeActor::headless();
        let mut p = live_params();
        p.cluster_strength = 0.0; // keep the Louvain refresh out of the numbers
        p.viewport_bounds = 1600.0;

        let counted: usize = LEVELS.iter().sum();
        let mut levels: Vec<i32> = (0..)
            .zip(LEVELS)
            .flat_map(|(level, size)| vec![level; size * LIVE_NODES / counted])
            .collect();
        levels.resize(LIVE_NODES, 2); // what rounding left goes to the largest
        let mut rng = BenchRng(11);
        for i in (1..LIVE_NODES).rev() {
            levels.swap(i, rng.next() as usize % (i + 1));
        }
        let inputs = super::super::semantic::SemanticInputs {
            node_types: vec![0; LIVE_NODES],
            hierarchy_levels: levels,
            middle_level: (LEVELS.len() - 1) as f32 / 2.0,
            physicality: vec![0; LIVE_NODES],
            role: vec![0; LIVE_NODES],
            maturity: vec![0; LIVE_NODES],
            cross_domain: vec![0; LIVE_NODES],
            edge_src: vec![],
            edge_dst: vec![],
            edge_type: vec![],
            edge_weight: vec![],
        };
        let semantic_ptx = visionclaw_gpu::ptx_loader::load_ptx_module_sync(
            visionclaw_gpu::ptx_loader::PTXModule::SemanticForces,
        )
        .expect("semantic ptx");
        // How far the general classes lie above the special ones.
        let height = |gpu: &mut UnifiedGPUCompute| {
            let y = gpu.get_node_positions().unwrap().1;
            let mean = |of: &dyn Fn(i32) -> bool| {
                let v: Vec<f32> = (0..LIVE_NODES)
                    .filter(|&i| of(inputs.hierarchy_levels[i]))
                    .map(|i| y[i])
                    .collect();
                v.iter().sum::<f32>() / v.len() as f32
            };
            mean(&|level| level < 2) - mean(&|level| level > 7)
        };
        let mut config = visionclaw_domain::types::SemanticForces::default();
        let mut mean = [0.0; 2];
        let mut apart = Vec::new();
        // On between two offs: a card that warms up, or a layout that goes on spreading, must not
        // pass for a difference.
        for on in [0, 1, 1, 0] {
            config.dag.enabled = on == 1;
            gpu.enable_semantic(&semantic_ptx, &inputs, &config)
                .expect("upload");
            timed_steps(&mut gpu, &mut actor, &p, true, 400);
            let label = ["levels off", "levels on"][on];
            mean[on] += repeated(&mut gpu, &mut actor, &p, true, label) / 2.0;
            apart.push(height(&mut gpu));
        }
        println!(
            "LEVELS off {:.2} ms/step, on {:.2} ms/step, {:+.2} ms",
            mean[0],
            mean[1],
            mean[1] - mean[0]
        );
        println!(
            "general above special classes: before {:.0}, with the levels {:.0}",
            apart[0], apart[2]
        );
        assert!(
            apart[2] > apart[0] + 1.0,
            "the force did not act: {apart:?}"
        );
    }

    /// ADR-2256: at the live size, with the links pulling and the classes with the most links on top
    /// as in a real hierarchy, every node comes to lie at the height of its level.
    #[test]
    #[ignore = "needs a CUDA device; run explicitly with --ignored"]
    fn every_level_lies_at_its_height_while_the_links_pull() {
        // The largest levels first and small ones below, as in `knowledge/`.
        const LEVELS: [usize; 18] = [
            436, 1601, 1958, 1144, 683, 629, 657, 476, 413, 290, 371, 144, 96, 57, 49, 30, 5, 5,
        ];
        let Some(_ctx) = visionclaw_gpu::test_device::context(
            "every_level_lies_at_its_height_while_the_links_pull",
        ) else {
            return;
        };
        let mut gpu = live_shape_graph();
        let mut actor = crate::actors::gpu::force_compute_actor::ForceComputeActor::headless();
        // The motion a new installation has.
        let mut p = crate::models::simulation_params::SimulationParams::from(
            &visionclaw_domain::types::PhysicsSettings::default(),
        );
        p.cluster_strength = 0.0; // no Louvain refresh: it takes time and moves no level
        p.viewport_bounds = 1600.0;

        // The same links `live_shape_graph` made.
        let mut links = vec![0usize; LIVE_NODES];
        for (a, b) in synthetic_edges(&mut BenchRng(0x9E37_79B9_7F4A_7C15)) {
            links[a] += 1;
            links[b] += 1;
        }
        let mut by_links: Vec<usize> = (0..LIVE_NODES).collect();
        by_links.sort_by_key(|&i| std::cmp::Reverse(links[i]));
        let counted: usize = LEVELS.iter().sum();
        let mut sorted: Vec<i32> = (0..)
            .zip(LEVELS)
            .flat_map(|(level, size)| vec![level; size * LIVE_NODES / counted])
            .collect();
        // What rounding left has no level, and is free to lie at any height.
        sorted.resize(LIVE_NODES, -1);
        let mut levels = vec![-1; LIVE_NODES];
        for (&node, &level) in by_links.iter().zip(&sorted) {
            levels[node] = level;
        }

        let middle_level = (LEVELS.len() - 1) as f32 / 2.0;
        let inputs = super::super::semantic::SemanticInputs {
            node_types: vec![0; LIVE_NODES],
            hierarchy_levels: levels.clone(),
            middle_level,
            physicality: vec![0; LIVE_NODES],
            role: vec![0; LIVE_NODES],
            maturity: vec![0; LIVE_NODES],
            cross_domain: vec![0; LIVE_NODES],
            edge_src: vec![],
            edge_dst: vec![],
            edge_type: vec![],
            edge_weight: vec![],
        };
        let semantic_ptx = visionclaw_gpu::ptx_loader::load_ptx_module_sync(
            visionclaw_gpu::ptx_loader::PTXModule::SemanticForces,
        )
        .expect("semantic ptx");
        let mut config = visionclaw_domain::types::SemanticForces::default();
        config.dag.enabled = true;
        gpu.enable_semantic(&semantic_ptx, &inputs, &config)
            .expect("upload");
        timed_steps(&mut gpu, &mut actor, &p, true, 4500);

        let y = gpu.get_node_positions().unwrap().1;
        let mut furthest = 0f32;
        for (i, &level) in levels.iter().enumerate().filter(|(_, l)| **l >= 0) {
            let height = (middle_level - level as f32) * config.dag.vertical_spacing;
            furthest = furthest.max((y[i] - height).abs());
        }
        println!("LEVELS the furthest node lies {furthest:.2} from its level");
        assert!(
            furthest < config.dag.vertical_spacing / 20.0,
            "a node lies {furthest} from the height of its level"
        );
    }

    /// Measurement: where one physics step's time goes on a graph with the live dev shape
    /// (9,688 nodes, 147,048 undirected edges with a preferential-attachment degree distribution,
    /// 96,742 ontology constraints). Reports held / idle ms per step and Hz, the readback, then the
    /// per-stage breakdown from `StepTiming`'s kernel sub-phases (synchronised at each boundary, so
    /// reported separately from the plain timing). `TICK_HUB=n` adds n constraints on node 0 to
    /// find the hub-list slope; `TICK_CONSTRAINTS=0` runs without constraints; `TICK_MIN_HZ` turns
    /// the report into an assertion. Every step makes the actor's upload decision before it
    /// steps (`sync_constraints`), as the live tick does, and the test fails if the steady state
    /// uploads the unchanged set. Run with `--ignored --nocapture`, on a spare device.
    #[test]
    #[ignore = "timing measurement; run explicitly with --ignored --nocapture"]
    fn step_stage_timings_at_the_live_graph_size() {
        use crate::actors::gpu::force_compute_actor::{
            set_kernel_stage_profiling, take_kernel_stage_us, KERNEL_STAGE_NAMES,
        };
        let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f64>().ok());
        let n_constraints = env("TICK_CONSTRAINTS").map_or(LIVE_CONSTRAINTS, |v| v as usize);
        let Some(_ctx) =
            visionclaw_gpu::test_device::context("step_stage_timings_at_the_live_graph_size")
        else {
            return;
        };
        let mut gpu = live_shape_graph();
        let mut actor = crate::actors::gpu::force_compute_actor::ForceComputeActor::headless();
        let mut p = live_params();
        p.cluster_strength = 0.0; // keep the Louvain refresh out of the steady-state numbers
        println!("nodes={LIVE_NODES} undirected_edges={LIVE_EDGES} constraints={n_constraints}");

        // Let the layout leave its random-ball start so the grid density is realistic.
        timed_steps(&mut gpu, &mut actor, &p, true, 400);
        println!("-- WITHOUT constraints");
        let (mut held, mut idle) = (
            repeated(&mut gpu, &mut actor, &p, true, "HELD (stability bypass)"),
            repeated(&mut gpu, &mut actor, &p, false, "IDLE (stability gate)"),
        );
        if n_constraints > 0 {
            let cs = with_hub(synthetic_constraints(&mut BenchRng(7), n_constraints));
            let (_, longest, p99) =
                super::super::constraint_index::build_constraint_index(&cs, LIVE_NODES)
                    .list_stats();
            actor.replace_constraint_cache(cs);
            // The first step uploads the set; every step after it must find it resident.
            timed_steps(&mut gpu, &mut actor, &p, true, 100);
            let uploads_before = gpu.constraint_uploads;
            println!("-- WITH {n_constraints} constraints (+TICK_HUB): longest node list {longest}, p99 {p99}");
            held = repeated(&mut gpu, &mut actor, &p, true, "HELD (stability bypass)");
            idle = repeated(&mut gpu, &mut actor, &p, false, "IDLE (stability gate)");
            println!(
                "UPLOADS in the steady state: {} (set uploaded once at warm-up: {})",
                gpu.constraint_uploads - uploads_before,
                uploads_before
            );
            assert_eq!(
                gpu.constraint_uploads, uploads_before,
                "the steady state re-uploaded an unchanged constraint set"
            );
            assert_eq!(
                uploads_before, 1,
                "the set must reach the device exactly once"
            );
        }

        // Idle must actually integrate: a stability skip would return early and flatter the number.
        let before = gpu.get_node_positions().unwrap().0;
        timed_steps(&mut gpu, &mut actor, &p, false, 5);
        let after = gpu.get_node_positions().unwrap().0;
        let moved = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        println!(
            "IDLE integrates: {moved}/{} nodes moved in 5 steps",
            before.len()
        );
        assert!(
            moved > 0,
            "the idle run integrated nothing; its timing is a skip, not a step"
        );

        let t = std::time::Instant::now();
        for _ in 0..50 {
            gpu.get_node_positions().unwrap();
            gpu.get_node_velocities().unwrap();
        }
        println!(
            "READBACK pos+vel: {:.2} ms",
            t.elapsed().as_secs_f64() * 1000.0 / 50.0
        );

        set_kernel_stage_profiling(true);
        let _ = take_kernel_stage_us();
        let prof_steps = 100;
        let prof = timed_steps(&mut gpu, &mut actor, &p, true, prof_steps);
        set_kernel_stage_profiling(false);
        let us = take_kernel_stage_us();
        println!("STAGES (held, synchronised at each boundary; total {prof:.2} ms/step):");
        for (name, u) in KERNEL_STAGE_NAMES.iter().zip(us.iter()) {
            println!(
                "  {name:<16} {:8.3} ms",
                *u as f64 / 1000.0 / prof_steps as f64
            );
        }

        if let Some(min_hz) = env("TICK_MIN_HZ").filter(|&v| v > 0.0) {
            assert!(
                1000.0 / held >= min_hz && 1000.0 / idle >= min_hz,
                "tick rate below {min_hz} Hz: held {:.1} Hz, idle {:.1} Hz",
                1000.0 / held,
                1000.0 / idle
            );
        }
    }

    /// Measurement: the two repulsion paths against each other, 1,000 to 50,000 nodes at several
    /// grid sizes. `RepulsionPath::choose` takes its limits from this table. Uniform points in a
    /// cube, repulsion only, whole step timed. Run with `--ignored --nocapture`, on a spare device.
    #[test]
    #[ignore = "timing measurement; run explicitly with --ignored --nocapture"]
    fn repulsion_path_crossover() {
        let Some(_ctx) = visionclaw_gpu::test_device::context("repulsion_path_crossover") else {
            return;
        };
        let ptx = crate::utils::ptx::load_ptx_sync().expect("unified PTX");
        println!("  nodes  cells/axis    grid ms  all-pairs ms  chosen");
        for n in [
            1_000usize, 2_000, 4_000, 6_000, 9_688, 15_000, 25_000, 50_000,
        ] {
            let mut g = UnifiedGPUCompute::new(n, n, &ptx).expect("engine");
            let offsets = vec![0i32; n + 1];
            g.upload_edges_csr(&offsets, &[], &[]).expect("no edges");
            // Two of the cells on each axis are padding around the scene.
            for inner in [1usize, 2, 3, 4, 6, 10, 18] {
                let mut p = params();
                p.spring_k = 0.0;
                p.temperature = 0.0;
                p.repel_k = 1e-3; // the scene must keep its size while it is timed
                p.center_gravity_k = 0.0;
                p.gravity = 0.0;
                p.repulsion_cutoff = 400.0;
                p.viewport_bounds = 1.0e9;
                let side = inner as f32 * 400.0 - 1.0;
                let mut seed = 5u64;
                let mut axis =
                    || -> Vec<f32> { (0..n).map(|_| (lcg(&mut seed) - 0.5) * side).collect() };
                let (x, y, z) = (axis(), axis(), axis());
                let mut ms = [0f64; 2];
                for (slot, path) in [RepulsionPath::Grid, RepulsionPath::AllPairs]
                    .into_iter()
                    .enumerate()
                {
                    g.repulsion_path_override = Some(path);
                    g.upload_positions(&x, &y, &z).expect("positions");
                    for _ in 0..5 {
                        g.execute(p).expect("warm-up");
                    }
                    let t = std::time::Instant::now();
                    for _ in 0..30 {
                        g.execute(p).expect("step");
                    }
                    ms[slot] = t.elapsed().as_secs_f64() * 1000.0 / 30.0;
                }
                let scene = g.reduce_scene_aabb().expect("aabb");
                let d = g.plan_grid(scene, &p).dims;
                let chosen = RepulsionPath::choose(n, [d.x, d.y, d.z]);
                println!(
                    "{n:>7}  {:>3}x{:>2}x{:>2} {:>10.2} {:>13.2}  {chosen:?}",
                    d.x, d.y, d.z, ms[0], ms[1]
                );
            }
        }
    }

    /// A pinned node must DRAG its graph neighbours: the spring between a held node and its
    /// neighbours pulls them after it. Runs the real kernels with the live stored parameters on a
    /// ring laid out at its rest length, once with node 0 held 300 units out (its position
    /// rewritten every step, as `apply_node_pins` does) and once unheld as the control, and
    /// compares how far node 0's two neighbours move relative to the ring's own centroid.
    #[test]
    fn a_held_node_pulls_its_neighbours_after_it() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let n = N as i32;
        let offsets: Vec<i32> = (0..=n).map(|i| i * 2).collect();
        let mut cols = Vec::new();
        for i in 0..n {
            cols.push((i + n - 1) % n);
            cols.push((i + 1) % n);
        }
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N * 2])
            .expect("edges");
        let r = 50.0 * N as f32 / (2.0 * std::f32::consts::PI);
        let ring = || -> (Vec<f32>, Vec<f32>, Vec<f32>) {
            let (mut x, mut y, z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
            for i in 0..N {
                let a = 2.0 * std::f32::consts::PI * i as f32 / N as f32;
                x[i] = r * a.cos();
                y[i] = r * a.sin();
            }
            (x, y, z)
        };
        let mut p = params();
        p.spring_k = 12.0;
        p.repel_k = 120.0;
        p.rest_length = 50.0;
        p.damping = 0.9;
        p.max_force = 150.0;
        p.max_velocity = 100.0;
        p.dt = 0.016;
        p.global_speed = 0.4;
        p.center_gravity_k = 0.0;
        p.gravity = 0.0;
        p.viewport_bounds = 1.0e9;
        p.temperature = 0.0;
        p.repulsion_cutoff = 400.0;

        let run = |g: &mut UnifiedGPUCompute, hold: bool| -> (f32, f32) {
            let (mut x, mut y, mut z) = ring();
            g.upload_positions(&x, &y, &z).expect("positions");
            let (hx0, hy0) = (x[0], y[0]);
            let start: Vec<(f32, f32)> = (0..N).map(|i| (x[i], y[i])).collect();
            for _ in 0..120 {
                if hold {
                    x[0] = hx0 + 300.0;
                    y[0] = hy0;
                    g.update_positions_only(&x, &y, &z).expect("pin");
                }
                g.execute(p).expect("step");
                g.stream.synchronize().expect("sync");
                let (px, py, pz) = g.get_node_positions().expect("read");
                for i in 0..N {
                    if !(hold && i == 0) {
                        x[i] = px[i];
                        y[i] = py[i];
                        z[i] = pz[i];
                    }
                }
            }
            let (cx, cy) = (
                (0..N).map(|i| x[i] - start[i].0).sum::<f32>() / N as f32,
                (0..N).map(|i| y[i] - start[i].1).sum::<f32>() / N as f32,
            );
            let rel = |i: usize| {
                ((x[i] - start[i].0 - cx).powi(2) + (y[i] - start[i].1 - cy).powi(2)).sqrt()
            };
            (rel(1), rel(N - 1))
        };
        let control = run(&mut g, false);
        let held = run(&mut g, true);
        println!("PIN_RESPONSE neighbours of node 0, motion relative to ring centroid: control {:?}, held {:?}", control, held);
        // With the live stored values (globalSpeed 0.4) the response in 1.9 s of simulated time is
        // a few units, not hundreds: `held_node_response_by_parameter` shows globalSpeed limits it.
        // What this proves is that the pin acts on the springs at all: the control ring, with
        // nothing held, does not move (it is ~2e-7), so any real displacement is the pin's.
        assert!(held.0 > control.0 + 1.0 && held.1 > control.1 + 1.0,
            "neighbours of a held node must move more than in the unheld control: held {held:?}, control {control:?}");
    }

    /// The live-parameter ring used by the hold/release tests below: a ring of `N` nodes at its
    /// rest length, with the stored force values. Returns the uploaded start positions.
    fn hold_ring(g: &mut UnifiedGPUCompute) -> (SimParams, Vec<f32>, Vec<f32>, Vec<f32>) {
        let n = N as i32;
        let offsets: Vec<i32> = (0..=n).map(|i| i * 2).collect();
        let mut cols = Vec::new();
        for i in 0..n {
            cols.push((i + n - 1) % n);
            cols.push((i + 1) % n);
        }
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N * 2])
            .expect("edges");
        let r = 50.0 * N as f32 / (2.0 * std::f32::consts::PI);
        let (mut x, mut y, z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        for i in 0..N {
            let a = 2.0 * std::f32::consts::PI * i as f32 / N as f32;
            x[i] = r * a.cos();
            y[i] = r * a.sin();
        }
        g.upload_positions(&x, &y, &z).expect("positions");
        let mut p = params();
        p.spring_k = 12.0;
        p.repel_k = 120.0;
        p.rest_length = 50.0;
        p.damping = 0.9;
        p.max_force = 150.0;
        p.max_velocity = 100.0;
        p.dt = 0.016;
        p.global_speed = 0.4;
        p.center_gravity_k = 0.0;
        p.gravity = 0.0;
        p.viewport_bounds = 1.0e9;
        p.temperature = 0.0;
        p.repulsion_cutoff = 400.0;
        // The live kernel mode: FA2 adaptive speed (velocity set from force; `damping` is unused
        // there), and no warmup ramp. The warmup scales every force by iteration/warmup, so a
        // test inside it (the device counts iterations across tests) measures the ramp.
        p.adaptive_speed = 1;
        p.warmup_iterations = 0;
        (p, x, y, z)
    }

    /// One server tick of a held node: rewrite the pin, step, read back (what
    /// `ForceComputeActor` does), leaving the held node where the hand put it.
    fn held_tick(
        g: &mut UnifiedGPUCompute,
        p: SimParams,
        x: &mut [f32],
        y: &mut [f32],
        z: &mut [f32],
        hold: Option<(usize, f32, f32)>,
    ) {
        if let Some((i, hx, hy)) = hold {
            x[i] = hx;
            y[i] = hy;
            g.update_positions_only(x, y, z).expect("pin");
        }
        g.execute(p).expect("step");
        g.stream.synchronize().expect("sync");
        let (px, py, pz) = g.get_node_positions().expect("read");
        for i in 0..N {
            if hold.map(|h| h.0) != Some(i) {
                x[i] = px[i];
                y[i] = py[i];
                z[i] = pz[i];
            }
        }
    }

    fn kinetic_energy(g: &mut UnifiedGPUCompute) -> f64 {
        let (vx, vy, vz) = g.get_node_velocities().expect("velocities");
        (0..N)
            .map(|i| {
                0.5 * (f64::from(vx[i]).powi(2)
                    + f64::from(vy[i]).powi(2)
                    + f64::from(vz[i]).powi(2))
            })
            .sum::<f64>()
            / N as f64
    }

    /// The hand's displacement must reach the neighbours within a few ticks, not after the
    /// graph has relaxed: with the live stored values, node 0 held 300 units out moves a
    /// neighbour measurably within 5 steps, and the unheld control ring does not move at all.
    #[test]
    fn a_neighbour_of_a_held_node_moves_within_five_steps() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let (p, mut x, mut y, mut z) = hold_ring(&mut g);
        let (hx, hy) = (x[0] + 300.0, y[0]);
        let start1 = (x[1], y[1]);
        for _ in 0..5 {
            held_tick(&mut g, p, &mut x, &mut y, &mut z, Some((0, hx, hy)));
        }
        let moved = (x[1] - start1.0).hypot(y[1] - start1.1);
        println!("HOLD_RESPONSE neighbour of the held node moved {moved:.3} units in 5 steps");
        assert!(
            moved > 0.05,
            "a neighbour moved only {moved} units in 5 steps"
        );
    }

    /// Residual mean kinetic energy `steps` free steps after a 60-step hold, for one setting.
    fn residual_after_release(
        g: &mut UnifiedGPUCompute,
        tweak: impl Fn(&mut SimParams),
        steps: usize,
    ) -> f64 {
        let (mut p, mut x, mut y, mut z) = hold_ring(g);
        let (hx, hy) = (x[0] + 300.0, y[0]);
        for _ in 0..60 {
            held_tick(g, p, &mut x, &mut y, &mut z, Some((0, hx, hy)));
        }
        tweak(&mut p);
        for _ in 0..steps {
            held_tick(g, p, &mut x, &mut y, &mut z, None);
        }
        kinetic_energy(g)
    }

    /// Verlet mode (`adaptive_speed` off): damping is the settle lever, and the release-settle
    /// value 0.6 leaves a fraction of the energy the stored 0.9 does. Under the live FA2
    /// integrator damping is inert (see `release_settle_by_parameter`).
    #[test]
    fn under_verlet_the_release_settle_damping_leaves_less_energy() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let stored = residual_after_release(&mut g, |p| p.adaptive_speed = 0, 20);
        let settled = residual_after_release(
            &mut g,
            |p| {
                p.adaptive_speed = 0;
                p.damping = 0.6;
            },
            20,
        );
        println!("VERLET_SETTLE mean KE after 20 free steps: damping 0.9 {stored:.3e}, damping 0.6 {settled:.3e}");
        assert!(
            settled < stored * 0.1,
            "damping 0.6 left {settled} against {stored} at 0.9"
        );
    }

    /// FA2 mode (the live one): the neighbour response rises with `global_speed`, which is why
    /// the hold floor raises it. Damping has no effect there, so it cannot be the settle lever.
    #[test]
    fn under_fa2_global_speed_not_damping_sets_the_response() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let moved = |g: &mut UnifiedGPUCompute, tweak: &dyn Fn(&mut SimParams)| {
            let (mut p, mut x, mut y, mut z) = hold_ring(g);
            tweak(&mut p);
            let (hx, hy) = (x[0] + 300.0, y[0]);
            let s1 = (x[1], y[1]);
            for _ in 0..20 {
                held_tick(g, p, &mut x, &mut y, &mut z, Some((0, hx, hy)));
            }
            (x[1] - s1.0).hypot(y[1] - s1.1)
        };
        let stored = moved(&mut g, &|_| {});
        let damped = moved(&mut g, &|p| p.damping = 0.6);
        let fast = moved(&mut g, &|p| p.global_speed = 2.0);
        println!("FA2_RESPONSE 20 steps: stored {stored:.3}, damping 0.6 {damped:.3}, global_speed 2.0 {fast:.3}");
        // Run-to-run float noise is a few percent; the effect under test is a factor of five.
        assert!(
            (damped - stored).abs() < 0.15 * stored,
            "damping must be inert under FA2: {damped} vs {stored}"
        );
        assert!(
            fast > stored * 3.0,
            "global_speed 2.0 must answer the hand much faster: {fast} vs {stored}"
        );
    }

    #[test]
    #[ignore = "measurement; run with --ignored --nocapture"]
    fn release_settle_by_parameter() {
        let Some((_ctx, mut g)) = gpu() else { return };
        for (name, f) in [
            (
                "stored (damping 0.9, speed 0.4)",
                Box::new(|_: &mut SimParams| {}) as Box<dyn Fn(&mut SimParams)>,
            ),
            ("damping 0.6", Box::new(|p| p.damping = 0.6)),
            ("global_speed 1.0", Box::new(|p| p.global_speed = 1.0)),
            ("global_speed 2.0", Box::new(|p| p.global_speed = 2.0)),
            ("global_speed 4.0", Box::new(|p| p.global_speed = 4.0)),
            (
                "adaptive_speed off, damping 0.9",
                Box::new(|p| p.adaptive_speed = 0),
            ),
            (
                "adaptive_speed off, damping 0.6",
                Box::new(|p| {
                    p.adaptive_speed = 0;
                    p.damping = 0.6
                }),
            ),
        ] {
            for steps in [10usize, 20, 40] {
                let ke = residual_after_release(&mut g, &*f, steps);
                println!("SETTLE {name:<36} after {steps:>2} free steps: mean KE {ke:.4e}");
            }
        }
    }

    /// Measurement: which stored parameter limits how fast a held node's neighbours follow.
    #[test]
    #[ignore = "measurement; run with --ignored --nocapture"]
    fn held_node_response_by_parameter() {
        let Some((_ctx, mut g)) = gpu() else { return };
        let n = N as i32;
        let offsets: Vec<i32> = (0..=n).map(|i| i * 2).collect();
        let mut cols = Vec::new();
        for i in 0..n {
            cols.push((i + n - 1) % n);
            cols.push((i + 1) % n);
        }
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N * 2])
            .expect("edges");
        let r = 50.0 * N as f32 / (2.0 * std::f32::consts::PI);
        let mut base = params();
        base.spring_k = 12.0;
        base.repel_k = 120.0;
        base.rest_length = 50.0;
        base.damping = 0.9;
        base.max_force = 150.0;
        base.max_velocity = 100.0;
        base.dt = 0.016;
        base.global_speed = 0.4;
        base.center_gravity_k = 0.0;
        base.gravity = 0.0;
        base.temperature = 0.0;
        base.viewport_bounds = 1.0e9;
        // Live kernel mode (FA2) and no warmup ramp, as in `hold_ring`.
        base.adaptive_speed = 1;
        base.warmup_iterations = 0;
        let run = |g: &mut UnifiedGPUCompute, p: SimParams| -> f32 {
            let (mut x, mut y, mut z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
            for i in 0..N {
                let a = 2.0 * std::f32::consts::PI * i as f32 / N as f32;
                x[i] = r * a.cos();
                y[i] = r * a.sin();
            }
            g.upload_positions(&x, &y, &z).unwrap();
            let (hx0, hy0) = (x[0], y[0]);
            let s1 = (x[1], y[1]);
            for _ in 0..120 {
                x[0] = hx0 + 300.0;
                y[0] = hy0;
                g.update_positions_only(&x, &y, &z).unwrap();
                g.execute(p).unwrap();
                g.stream.synchronize().unwrap();
                let (px, py, pz) = g.get_node_positions().unwrap();
                for i in 1..N {
                    x[i] = px[i];
                    y[i] = py[i];
                    z[i] = pz[i];
                }
            }
            (x[1] - s1.0).hypot(y[1] - s1.1)
        };
        println!(
            "RESPONSE live stored values                         {:7.1} units",
            run(&mut g, base)
        );
        for (name, f) in [
            (
                "global_speed 1.0",
                Box::new(|p: &mut SimParams| p.global_speed = 1.0) as Box<dyn Fn(&mut SimParams)>,
            ),
            ("global_speed 2.0", Box::new(|p| p.global_speed = 2.0)),
            ("global_speed 4.0", Box::new(|p| p.global_speed = 4.0)),
            ("global_speed 8.0", Box::new(|p| p.global_speed = 8.0)),
            ("damping 0.7", Box::new(|p| p.damping = 0.7)),
            ("max_force 1500", Box::new(|p| p.max_force = 1500.0)),
            ("max_velocity 1000", Box::new(|p| p.max_velocity = 1000.0)),
            ("dt 0.032", Box::new(|p| p.dt = 0.032)),
            (
                "speed 1 + force 1500 + vel 1000",
                Box::new(|p| {
                    p.global_speed = 1.0;
                    p.max_force = 1500.0;
                    p.max_velocity = 1000.0;
                }),
            ),
        ] {
            let mut p = base;
            f(&mut p);
            println!("RESPONSE {name:<44} {:7.1} units", run(&mut g, p));
        }
    }

    #[test]
    fn cell_bounds_cover_every_node() {
        let Some((_ctx, mut g)) = gpu() else { return };
        g.repulsion_path_override = Some(RepulsionPath::Grid);
        for frame in 0..3 {
            g.execute(params()).expect("execute");
            g.stream.synchronize().expect("sync");
            let sorted_keys = read(&g.sort_keys_out, N);
            assert_grid_is_populated(&sorted_keys);
            let cells = g.max_grid_cells;
            let (start, end) = (read(&g.cell_start, cells), read(&g.cell_end, cells));

            let mut covered = 0usize;
            let mut bad = 0usize;
            let mut j = 0;
            while j < N {
                let c = sorted_keys[j] as usize;
                let mut k = j;
                while k < N && sorted_keys[k] as usize == c {
                    k += 1;
                }
                if start[c] != j as i32 || end[c] != k as i32 {
                    bad += 1;
                } else {
                    covered += k - j;
                }
                j = k;
            }
            assert_eq!(bad, 0, "frame {frame}: {bad} occupied cells have wrong bounds ({covered}/{N} nodes covered)");
        }
    }
}

/// ADR-2029: the effect of `ENABLE_CONSTRAINTS` on positions, observed on the device.
///
/// The kernel walks the per-node constraint index, which is empty with nothing resident, so the bit is moot;
/// to isolate the *bit* these tests keep the same constraint resident and change only
/// `feature_flags`, calling `execute` directly. Every other force is zero, so only the
/// constraint loop can move a node. A further test shows that the physics-step authority
/// is what sets the bit, since the settings converter's word leaves it clear.
/// Skips, loudly, when no CUDA device or PTX is available.
#[cfg(test)]
mod adr_2029_constraint_gpu_tests {
    use super::*;
    use crate::models::constraints::ConstraintData;
    use crate::models::simulation_params::{FeatureFlags, SimulationParams};

    const N: usize = 64;
    /// Distance constraint between nodes 0 and 1: they start 400 apart, target 10.
    const START_GAP: f32 = 400.0;
    const TARGET_GAP: f32 = 10.0;
    const FRAMES: usize = 30;

    fn engine() -> Option<(cust::context::Context, UnifiedGPUCompute)> {
        let ctx = visionclaw_gpu::test_device::context("adr_2029_constraint_gpu_tests")?;
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let mut g = UnifiedGPUCompute::new(N, N * 2, &ptx).expect("engine");
        // Deterministic layout on a grid; nodes 0 and 1 are the constrained pair.
        let (mut x, mut y, z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        for i in 0..N {
            x[i] = (i % 8) as f32 * 300.0 - 1000.0;
            y[i] = ((i / 8) % 8) as f32 * 300.0 - 1000.0;
        }
        x[0] = -START_GAP / 2.0;
        y[0] = 0.0;
        x[1] = START_GAP / 2.0;
        y[1] = 0.0;
        g.upload_positions(&x, &y, &z).expect("upload positions");
        let offsets: Vec<i32> = (0..=N as i32).collect();
        let cols: Vec<i32> = (0..N as i32).map(|i| (i + 1) % N as i32).collect();
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N])
            .expect("upload edges");
        Some((ctx, g))
    }

    /// Repulsion, springs, centring, gravity and jitter are all zero.
    fn constraint_only_settings() -> SimulationParams {
        SimulationParams {
            repel_k: 0.0,
            spring_k: 0.0,
            center_gravity_k: 0.0,
            gravity: 0.0,
            temperature: 0.0,
            constraint_ramp_frames: 0,
            ..Default::default()
        }
    }

    fn distance_pair() -> ConstraintData {
        ConstraintData {
            kind: 0, // DISTANCE in the live kernel
            count: 2,
            node_idx: [0, 1, -1, -1],
            params: [TARGET_GAP, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            weight: 0.5,
            activation_frame: 0,
        }
    }

    /// The converter's `SimParams` for the constraint-only settings, stability gate off.
    fn converted() -> crate::models::simulation_params::SimParams {
        let mut sp = constraint_only_settings().to_sim_params();
        sp.stability_threshold = 0.0;
        sp
    }

    fn positions(g: &mut UnifiedGPUCompute) -> Vec<[f32; 3]> {
        g.stream.synchronize().expect("sync");
        let (x, y, z) = g.get_node_positions().expect("positions");
        (0..x.len()).map(|i| [x[i], y[i], z[i]]).collect()
    }

    /// Steps `execute` directly with exactly the supplied flag word.
    fn run_with_word(g: &mut UnifiedGPUCompute, word: u32) -> Vec<[f32; 3]> {
        let mut sp = converted();
        sp.feature_flags = word;
        for _ in 0..FRAMES {
            g.execute(sp).expect("execute");
        }
        positions(g)
    }

    fn gap(pos: &[[f32; 3]]) -> f32 {
        let (a, b) = (pos[0], pos[1]);
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    #[test]
    fn bit_4_alone_decides_whether_a_resident_constraint_moves_positions() {
        let Some((_c1, mut off)) = engine() else {
            return;
        };
        let Some((_c2, mut on)) = engine() else {
            return;
        };
        off.upload_constraints(&[distance_pair()])
            .expect("constraints");
        on.upload_constraints(&[distance_pair()])
            .expect("constraints");

        let word = converted().feature_flags;
        let without = run_with_word(&mut off, word & !FeatureFlags::ENABLE_CONSTRAINTS);
        let with = run_with_word(&mut on, word | FeatureFlags::ENABLE_CONSTRAINTS);

        // Same constraint, same forces, same start: only bit 4 differs.
        assert!(
            (gap(&without) - START_GAP).abs() < 1e-3,
            "bit clear: a resident constraint must do nothing (gap {})",
            gap(&without)
        );
        assert!(
            gap(&with) < START_GAP - 1.0 && gap(&with) >= 0.0,
            "bit set: the constraint must pull the pair together (gap {} vs start {START_GAP})",
            gap(&with)
        );
        assert!(with.iter().flatten().all(|v| v.is_finite()));
        // Only the constrained nodes are involved; every other node is untouched.
        for i in 2..N {
            assert_eq!(with[i], without[i], "node {i} is in no constraint");
        }
        assert_ne!(with[0], without[0]);
        assert_ne!(with[1], without[1]);
    }

    #[test]
    fn the_physics_step_authority_sets_the_bit_the_converter_leaves_clear() {
        let Some((_c1, mut explicit)) = engine() else {
            return;
        };
        let Some((_c2, mut authority)) = engine() else {
            return;
        };
        explicit
            .upload_constraints(&[distance_pair()])
            .expect("constraints");
        authority
            .upload_constraints(&[distance_pair()])
            .expect("constraints");

        let word = converted().feature_flags;
        assert_eq!(
            word & FeatureFlags::ENABLE_CONSTRAINTS,
            0,
            "the settings converter cannot know constraint residency"
        );
        let want = run_with_word(&mut explicit, word | FeatureFlags::ENABLE_CONSTRAINTS);

        let settings = constraint_only_settings();
        for _ in 0..FRAMES {
            authority
                .execute_physics_step_with_bypass(&settings, true)
                .expect("step");
        }
        let got = positions(&mut authority);

        assert!(
            gap(&got) < START_GAP - 1.0,
            "the authority enabled the loop"
        );
        assert_eq!(got, want, "authority output == explicit bit-4-set output");
    }

    #[test]
    fn removing_residency_through_the_authority_restores_the_unconstrained_result() {
        let Some((_c1, mut never)) = engine() else {
            return;
        };
        let Some((_c2, mut cleared)) = engine() else {
            return;
        };
        let settings = constraint_only_settings();

        for _ in 0..FRAMES {
            never
                .execute_physics_step_with_bypass(&settings, true)
                .expect("step");
        }
        let baseline = positions(&mut never);
        assert!((gap(&baseline) - START_GAP).abs() < 1e-3);

        // Resident, then removed before any step: the authority derives the bit clear.
        cleared
            .upload_constraints(&[distance_pair()])
            .expect("constraints");
        cleared.upload_constraints(&[]).expect("clear");
        assert_eq!(cleared.num_constraints, 0);
        for _ in 0..FRAMES {
            cleared
                .execute_physics_step_with_bypass(&settings, true)
                .expect("step");
        }
        assert_eq!(positions(&mut cleared), baseline);
    }

    /// A mixed constraint set over most of the 64 nodes: hubs in several constraints, a node in two
    /// slots of one constraint, a padded slot beyond `count`, and all of DISTANCE, SEPARATION and
    /// ALIGNMENT, so every branch of the per-node loop is exercised.
    fn mixed_constraints() -> Vec<ConstraintData> {
        let mut out = Vec::new();
        for i in 0..N as i32 {
            let j = (i * 7 + 3) % N as i32;
            let k = (i * 13 + 5) % N as i32;
            out.push(ConstraintData {
                kind: 0,
                count: 2,
                node_idx: [i, j, -1, -1],
                params: [TARGET_GAP, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                weight: 0.5,
                activation_frame: 0,
            });
            out.push(ConstraintData {
                kind: 6,
                count: 2,
                node_idx: [i, k, -1, -1],
                params: [90.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                weight: 0.5,
                activation_frame: 0,
            });
            out.push(ConstraintData {
                kind: 7,
                count: 2,
                node_idx: [j, k, -1, -1],
                params: [(i % 3) as f32, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                weight: 0.5,
                activation_frame: 0,
            });
        }
        // Node 4 in two slots of one constraint; node 9 only in a padded slot (count 1).
        out.push(ConstraintData {
            kind: 0,
            count: 3,
            node_idx: [4, 4, 11, -1],
            params: [TARGET_GAP, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            weight: 0.5,
            activation_frame: 0,
        });
        out.push(ConstraintData {
            kind: 1,
            count: 1,
            node_idx: [20, 9, -1, -1],
            params: [10.0, 10.0, 10.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            weight: 0.5,
            activation_frame: 0,
        });
        out
    }

    /// An index in which every node lists every constraint, ascending. The kernel's loop body still
    /// tests `node_idx[k] == idx`, so walking this index is the old flat scan, bit for bit. It
    /// exists only here: the production code has no unindexed walk.
    fn every_node_lists_every_constraint(
        g: &UnifiedGPUCompute,
        constraints: usize,
    ) -> crate::utils::unified_gpu_compute::constraint_index::ConstraintIndex {
        let nodes = g.allocated_nodes;
        crate::utils::unified_gpu_compute::constraint_index::ConstraintIndex {
            offsets: (0..=nodes).map(|n| (n * constraints) as i32).collect(),
            ids: (0..nodes).flat_map(|_| 0..constraints as i32).collect(),
        }
    }

    /// Non-zero velocity on every node, so the stability kernel's per-node check passes and it
    /// reaches the constraint loop (a node at rest returns before it).
    fn set_in_motion(g: &mut UnifiedGPUCompute) {
        let n = g.vel_in_x.len();
        let vx: Vec<f32> = (0..n).map(|i| 1.0 + (i % 5) as f32 * 0.25).collect();
        let vy: Vec<f32> = (0..n).map(|i| -1.0 + (i % 3) as f32 * 0.5).collect();
        let vz: Vec<f32> = (0..n).map(|i| 0.5 - (i % 7) as f32 * 0.1).collect();
        g.vel_in_x.copy_from(&vx).expect("vx");
        g.vel_in_y.copy_from(&vy).expect("vy");
        g.vel_in_z.copy_from(&vz).expect("vz");
    }

    /// Settings that keep the system moving under the stability gate: annealing jitter is seeded
    /// (`c_params.seed`), so it is reproducible, and a cooling rate of 0 never lets it fade.
    fn moving_settings() -> SimulationParams {
        SimulationParams {
            constraint_ramp_frames: 0,
            temperature: 2.0,
            cooling_rate: 0.0,
            ..Default::default()
        }
    }

    /// The last step's per-node constraint-force magnitudes, as the kernel wrote them.
    fn constraint_force(g: &UnifiedGPUCompute) -> Vec<f32> {
        g.stream.synchronize().expect("sync");
        let mut out = vec![0f32; g.node_constraint_force.len()];
        g.node_constraint_force
            .copy_to(&mut out)
            .expect("read force");
        out
    }

    /// Steps `g` the same way for both the plain (`bypass`) and the stability-gated kernel.
    fn run_moving(g: &mut UnifiedGPUCompute, bypass: bool) {
        set_in_motion(g);
        let settings = moving_settings();
        for _ in 0..60 {
            g.execute_physics_step_with_bypass(&settings, bypass)
                .expect("step");
        }
    }

    /// The per-node constraint index is an optimisation: the forces with the production index bound
    /// and with the all-constraints oracle bound (the old flat scan, reproduced exactly) must agree
    /// bit for bit, under both the stability-gated kernel and the plain one, and the constraints
    /// must have moved something in both. The nodes are in motion, so the stability kernel reaches
    /// its constraint loop: the per-node constraint-force readback proves it did.
    #[test]
    fn the_constraint_index_changes_no_bit_of_the_result() {
        for stability in [true, false] {
            let bypass = !stability;
            let Some((_c1, mut indexed)) = engine() else {
                return;
            };
            let Some((_c2, mut oracle)) = engine() else {
                return;
            };
            let Some((_c3, mut none)) = engine() else {
                return;
            };
            let constraints = mixed_constraints();
            indexed
                .upload_constraints(&constraints)
                .expect("constraints");
            oracle
                .upload_constraints(&constraints)
                .expect("constraints");
            let all = every_node_lists_every_constraint(&oracle, constraints.len());
            oracle
                .bind_constraint_index(Some(&all))
                .expect("oracle index");
            assert!(
                all.ids.len() > indexed.constraint_node_ids.len(),
                "the oracle lists far more entries than the real index"
            );

            for g in [&mut indexed, &mut oracle, &mut none] {
                run_moving(g, bypass);
            }
            let (a, b, c) = (
                positions(&mut indexed),
                positions(&mut oracle),
                positions(&mut none),
            );
            assert_eq!(a, b, "index vs the old scan (stability gate {stability})");
            assert_ne!(
                a, c,
                "the constraints moved something (stability gate {stability})"
            );

            let (fa, fb) = (constraint_force(&indexed), constraint_force(&oracle));
            assert!(
                fa.iter().any(|&f| f > 0.0),
                "the force kernel reached the constraint loop (stability gate {stability})"
            );
            assert_eq!(
                fa, fb,
                "per-node constraint force (stability gate {stability})"
            );
            assert!(
                constraint_force(&none).iter().all(|&f| f == 0.0),
                "no constraints, no constraint force"
            );
        }
    }

    /// An unbound index means no constraints, never "scan them all": constraints are resident and
    /// counted, the index is unbound, and the forces are those of an engine without constraints.
    #[test]
    fn an_unbound_index_means_no_constraints() {
        for bypass in [true, false] {
            let Some((_c1, mut unbound)) = engine() else {
                return;
            };
            let Some((_c2, mut none)) = engine() else {
                return;
            };
            let Some((_c3, mut bound)) = engine() else {
                return;
            };
            unbound
                .upload_constraints(&mixed_constraints())
                .expect("constraints");
            bound
                .upload_constraints(&mixed_constraints())
                .expect("constraints");
            unbound.bind_constraint_index(None).expect("unbind");
            assert_eq!(unbound.num_constraints, mixed_constraints().len());

            for g in [&mut unbound, &mut none, &mut bound] {
                run_moving(g, bypass);
            }
            assert_eq!(
                positions(&mut unbound),
                positions(&mut none),
                "unbound index, constraints resident (bypass {bypass})"
            );
            assert_ne!(
                positions(&mut bound),
                positions(&mut none),
                "the same constraints with the index bound do act (bypass {bypass})"
            );
        }
    }

    /// The kernel-visible index is one 16-byte object, written once, so its two pointers are bound
    /// together or not at all, and it always matches the resident buffers, through upload, clear
    /// and a node-capacity resize.
    #[test]
    fn the_index_view_is_bound_whole_and_follows_the_buffers() {
        use crate::utils::unified_gpu_compute::constraint_index::ConstraintIndexView;
        let Some((_c, mut g)) = engine() else {
            return;
        };
        let view = |g: &UnifiedGPUCompute| -> ConstraintIndexView {
            let mut out = ConstraintIndexView::default();
            g._module
                .get_global::<ConstraintIndexView>(c"g_constraint_index")
                .expect("g_constraint_index is one 16-byte symbol")
                .copy_to(&mut out)
                .expect("read view");
            out
        };
        assert_eq!(view(&g), ConstraintIndexView::default(), "unbound at start");

        g.upload_constraints(&mixed_constraints())
            .expect("constraints");
        let v = view(&g);
        assert_eq!(
            v.offsets,
            g.constraint_node_offsets.as_device_ptr().as_raw()
        );
        assert_eq!(v.ids, g.constraint_node_ids.as_device_ptr().as_raw());
        assert!(v.offsets != 0 && v.ids != 0);
        assert_eq!(g.constraint_node_offsets.len(), g.allocated_nodes + 1);

        let before = g.allocated_nodes;
        g.resize_buffers(before * 2, before * 4).expect("resize");
        assert!(g.allocated_nodes > before);
        let v = view(&g);
        assert_eq!(
            v.offsets,
            g.constraint_node_offsets.as_device_ptr().as_raw()
        );
        assert_eq!(v.ids, g.constraint_node_ids.as_device_ptr().as_raw());
        assert_eq!(
            g.constraint_node_offsets.len(),
            g.allocated_nodes + 1,
            "the index covers the new node capacity"
        );

        g.clear_constraints().expect("clear");
        assert_eq!(
            view(&g),
            ConstraintIndexView::default(),
            "unbound after clear"
        );
        assert_eq!(g.num_constraints, 0);
    }

    /// The hold overlay reaches the kernels through `g_edge_rest_snapshot`: bound to the snapshot
    /// buffer while the springs run, null otherwise, and re-pointed (never left dangling) when a
    /// resize re-allocates the buffer mid-hold.
    #[test]
    fn the_overlay_pointer_follows_the_hold_and_the_buffer() {
        let Some((_c, mut g)) = engine() else {
            return;
        };
        let bound = |g: &UnifiedGPUCompute| -> u64 {
            let mut out = 0u64;
            g._module
                .get_global::<u64>(c"g_edge_rest_snapshot")
                .expect("g_edge_rest_snapshot in PTX")
                .copy_to(&mut out)
                .expect("read global");
            out
        };
        let settings = moving_settings();
        assert_eq!(bound(&g), 0);
        g.set_hold_overlay(true);
        g.set_hold_springs(true);
        g.execute_physics_step_with_bypass(&settings, true)
            .expect("step");
        assert_eq!(bound(&g), g.edge_rest_snapshot.as_device_ptr().as_raw());
        assert!(bound(&g) != 0);

        let before = g.allocated_nodes;
        g.resize_buffers(before * 2, before * 4).expect("resize");
        assert_eq!(bound(&g), 0, "a resize unbinds the buffer it frees");
        g.execute_physics_step_with_bypass(&settings, true)
            .expect("step");
        assert_eq!(bound(&g), g.edge_rest_snapshot.as_device_ptr().as_raw());

        g.set_hold_springs(false);
        g.execute_physics_step_with_bypass(&settings, true)
            .expect("step");
        assert_eq!(bound(&g), 0, "springs off, overlay off");
    }
}

/// The unified PTX is consumed by a second repository (Codescape), which refuses it unless the
/// force kernels keep the arities it was built against (ADR-2143 I7) and `c_params` stays 212
/// bytes (ADR-2028). Optional per-launch inputs therefore travel in `__device__` globals
/// (ADR-2173), not as new kernel parameters. This reads the built PTX itself, so it needs no
/// device.
#[cfg(test)]
mod codescape_abi_tests {
    /// `.param` count of `.entry <name>(...)` in the PTX text.
    fn arity(ptx: &str, name: &str) -> usize {
        let head = format!(".entry {name}(");
        let start = ptx
            .find(&head)
            .unwrap_or_else(|| panic!("no kernel {name} in the PTX"))
            + head.len();
        let end = start + ptx[start..].find(')').expect("entry parameter list closes");
        ptx[start..end].matches(".param").count()
    }

    #[test]
    fn the_force_kernels_keep_the_arities_codescape_checks() {
        let ptx = crate::utils::ptx::load_ptx_sync().expect("unified PTX");
        assert_eq!(arity(&ptx, "force_pass_kernel"), 30, "ADR-2143 I7");
        assert_eq!(arity(&ptx, "force_pass_with_stability_kernel"), 29);
        assert_eq!(arity(&ptx, "integrate_pass_kernel"), 24);
        assert_eq!(arity(&ptx, "cluster_cohesion_kernel"), 13);
        assert!(
            ptx.contains("c_params[212]"),
            "c_params is the 212-byte SimParams (ADR-2028)"
        );
    }

    /// The optional inputs are globals, and nothing else walks the constraints.
    #[test]
    fn the_optional_inputs_are_globals_and_the_dead_kernel_is_gone() {
        let ptx = crate::utils::ptx::load_ptx_sync().expect("unified PTX");
        for symbol in [
            "g_constraint_index",
            "g_edge_rest_snapshot",
            "g_force_extras",
            "g_force_settings",
            "g_anneal_start",
        ] {
            assert!(
                ptx.lines()
                    .any(|l| l.contains(".global") && l.contains(symbol)),
                "{symbol} is a device global in the PTX"
            );
        }
        assert!(
            !ptx.contains("blend_semantic_physics_forces"),
            "the unlaunched flat constraint walk is deleted"
        );
    }
}

/// ADR-2140 item 1, the GPU receipt: set a layout mode through the physics patch path, then read
/// back what the DEVICE holds (`c_params`, the `__constant__ SimParams` in device memory). Follows
/// the pattern of `the_stored_settings_document_is_what_the_device_holds` in `semantic.rs`.
///
/// The chain is the one `POST /api/layout/mode` runs: a patch is merged onto the stored document
/// (`merge_physics_patch`, the first step of `apply_physics_patch`), validated for the GPU
/// (`validate_for_gpu`), converted once by `From<&PhysicsSettings>`, and uploaded by the physics
/// step. Nothing in between substitutes a value. They skip in a run that does not ask for the GPU (`test_device`).
#[cfg(test)]
mod adr_2140_layout_mode_gpu_tests {
    use super::*;
    use crate::models::simulation_params::FeatureFlags;
    use crate::settings::api::settings_routes::{merge_physics_patch, validate_for_gpu};
    use visionclaw_domain::types::layout::LayoutMode;
    use visionclaw_domain::types::PhysicsSettings;

    const N: usize = 64;

    fn engine() -> Option<(cust::context::Context, UnifiedGPUCompute)> {
        let ctx = visionclaw_gpu::test_device::context("adr_2140_layout_mode_gpu_tests")?;
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let mut g = UnifiedGPUCompute::new(N, N * 2, &ptx).expect("engine");
        let (mut x, mut y, z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        for i in 0..N {
            x[i] = (i % 8) as f32 * 300.0 - 1000.0;
            y[i] = ((i / 8) % 8) as f32 * 300.0 - 1000.0;
        }
        g.upload_positions(&x, &y, &z).expect("upload positions");
        let offsets: Vec<i32> = (0..=N as i32).collect();
        let cols: Vec<i32> = (0..N as i32).map(|i| (i + 1) % N as i32).collect();
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N])
            .expect("upload edges");
        Some((ctx, g))
    }

    /// The device's own copy of `SimParams`, read back from `c_params`.
    fn device_params(g: &UnifiedGPUCompute) -> SimParams {
        let symbol = g
            ._module
            .get_global::<SimParams>(c"c_params")
            .expect("c_params symbol");
        let mut out = <SimParams as bytemuck::Zeroable>::zeroed();
        symbol.copy_to(&mut out).expect("read c_params back");
        out
    }

    /// A stored document with every mode-defaulted number at 0 ("unset") and the SSSP toggle off,
    /// then patched the way the endpoint patches it, and pushed through to the device.
    fn set_mode_and_read_back(
        g: &mut UnifiedGPUCompute,
        stored: serde_json::Value,
        mode_name: &str,
    ) -> (PhysicsSettings, SimParams) {
        let merged = merge_physics_patch(stored, serde_json::json!({ "layoutMode": mode_name }))
            .expect("the patch merges")
            .expect("both sides are objects");
        let sim = validate_for_gpu(&merged).expect("the GPU accepts it");
        g.execute_physics_step_with_bypass(&sim, false)
            .expect("physics step");
        (merged, device_params(g))
    }

    fn zeroed_store(sssp_enabled: bool) -> serde_json::Value {
        let mut doc = serde_json::to_value(PhysicsSettings::default()).unwrap();
        for k in [
            "dagBiasK",
            "dagLevelDistance",
            "layerBiasK",
            "layerSpacing",
            "centerGravityK",
            "ssspAlpha",
            "clusterStrength",
        ] {
            doc[k] = serde_json::json!(0.0);
        }
        doc["ssspEnabled"] = serde_json::json!(sssp_enabled);
        doc
    }

    fn has(flags: u32, bit: u32) -> bool {
        flags & bit != 0
    }

    #[test]
    fn the_mode_set_through_the_patch_path_is_what_the_device_holds() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        // (quality-gate string sent by an old client, mode on the device)
        let cases = [
            ("dag-topdown", LayoutMode::Hierarchical),
            ("dag-leftright", LayoutMode::DagLeftRight),
            ("dag-radial", LayoutMode::Radial),
            ("type-clustering", LayoutMode::TypeClustering),
            ("force-directed", LayoutMode::ForceDirected),
            ("spectral", LayoutMode::Spectral),
            ("clustered", LayoutMode::Clustered),
        ];
        let mut seen = std::collections::HashSet::new();
        for (name, mode) in cases {
            let (stored, dev) = set_mode_and_read_back(&mut g, zeroed_store(false), name);
            assert_eq!(stored.layout_mode, mode, "{name}: stored");
            assert_eq!(dev.layout_mode, mode.as_gpu_u32(), "{name}: device");
            assert!(seen.insert(dev.layout_mode), "{name}: its own discriminant");
            // The stored toggle is obeyed in every mode: false stored, bit clear on the device.
            assert!(
                !has(dev.feature_flags, FeatureFlags::ENABLE_SSSP_SPRING_ADJUST),
                "{name}: ssspEnabled=false stored, SSSP must not run"
            );
            // What /sssp/status reports is the same conversion's value.
            let status = crate::models::simulation_params::SimulationParams::from(&stored);
            assert_eq!(
                status.use_sssp_distances,
                has(dev.feature_flags, FeatureFlags::ENABLE_SSSP_SPRING_ADJUST),
                "{name}: status == device"
            );
        }
        assert_eq!(seen.len(), 7);
    }

    #[test]
    fn a_stored_zero_is_the_mode_default_on_the_device_and_the_store_keeps_the_zero() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        let (stored, dev) = set_mode_and_read_back(&mut g, zeroed_store(true), "dag-radial");
        assert_eq!(
            (stored.dag_bias_k, stored.dag_level_distance),
            (0.0, 0.0),
            "0 stays unset"
        );
        assert_eq!((dev.dag_bias_k, dev.dag_level_distance), (1.0, 60.0));
        assert_eq!(dev.center_gravity_k, 0.1);
        assert_eq!(dev.sssp_alpha, 0.5);
        assert!(has(dev.feature_flags, FeatureFlags::ENABLE_CENTERING));
        assert!(has(
            dev.feature_flags,
            FeatureFlags::ENABLE_SSSP_SPRING_ADJUST
        ));

        for name in ["dag-topdown", "dag-leftright"] {
            let (_, dev) = set_mode_and_read_back(&mut g, zeroed_store(true), name);
            assert_eq!((dev.layer_bias_k, dev.layer_spacing), (1.0, 60.0), "{name}");
            assert_eq!(
                (dev.dag_bias_k, dev.dag_level_distance),
                (0.0, 0.0),
                "{name}: no radial shell, nothing filled"
            );
        }

        let (_, dev) = set_mode_and_read_back(&mut g, zeroed_store(true), "type-clustering");
        assert_eq!(dev.cluster_strength, 0.01);

        // Back to force-directed: nothing from the previous mode is left on the device.
        let (_, dev) = set_mode_and_read_back(&mut g, zeroed_store(true), "force-directed");
        assert_eq!(
            (
                dev.dag_bias_k,
                dev.layer_bias_k,
                dev.cluster_strength,
                dev.center_gravity_k
            ),
            (0.0, 0.0, 0.0, 0.0)
        );
        assert!(!has(dev.feature_flags, FeatureFlags::ENABLE_CENTERING));
    }

    #[test]
    fn a_stored_positive_number_reaches_the_device_unchanged_even_below_the_old_floor() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        let mut doc = zeroed_store(true);
        doc["centerGravityK"] = serde_json::json!(0.05);
        doc["ssspAlpha"] = serde_json::json!(0.3);
        doc["layerBiasK"] = serde_json::json!(2.5);
        doc["layerSpacing"] = serde_json::json!(33.0);
        let (_, dev) = set_mode_and_read_back(&mut g, doc, "dag-leftright");
        assert_eq!(dev.center_gravity_k, 0.05);
        assert_eq!(dev.sssp_alpha, 0.3);
        assert_eq!((dev.layer_bias_k, dev.layer_spacing), (2.5, 33.0));
    }
}

/// ADR-2169 amendment ("spring mode while held", owner-accepted 2026-11-01): the elastic overlay
/// must make a held node's graph neighbours follow it, with no lurch at the moment of grab.
///
/// The fixture is a hub with 12 first-hop neighbours (each with a ring link and 3 leaf nodes,
/// so each neighbour has 4 other springs) and 36 second-hop leaves. It is settled with the
/// stored LinLog and adaptive-speed behaviour, then the hub is pinned and dragged along +X
/// exactly as the actor drags a held node (position rewritten every step, integration skipped).
///
/// These tests need a CUDA device. Like the other GPU modules here they use it only in a run that
/// asks for it, with `VISIONCLAW_GPU_TESTS_REQUIRED=1` for example (`test_device`).
#[cfg(test)]
mod hold_spring_overlay_gpu_tests {
    use super::*;
    use crate::models::simulation_params::SimulationParams;

    /// A hub with `nb` first-hop neighbours, each with `leaves` second-hop leaves and a ring
    /// link, so every neighbour has `leaves + 1` other springs besides the hub's.
    #[derive(Clone, Copy)]
    struct Shape {
        nb: usize,
        leaves: usize,
        /// Edge weight on every link (live median 1.1).
        weight: f32,
        /// Node mass (live: `0.5 + 2w`, about 2.7).
        mass: f32,
        /// Hop-3 nodes, one hung off each of the first `far` leaves: the "far graph" that a
        /// placed node must leave undisturbed.
        far: usize,
    }

    impl Shape {
        fn n(self) -> usize {
            1 + self.nb + self.nb * self.leaves + self.far
        }
        fn far_node(self, k: usize) -> usize {
            1 + self.nb + self.nb * self.leaves + k
        }
        fn leaf(self, nb: usize, k: usize) -> usize {
            1 + self.nb + (nb - 1) * self.leaves + k
        }
    }

    /// The spec's small graph: neighbours with a few other springs.
    const SMALL: Shape = Shape {
        nb: 12,
        leaves: 3,
        weight: 1.0,
        mass: 1.0,
        far: 0,
    };
    /// Live-like: neighbours carry about 30 other springs (the live graph's typical degree).
    const DENSE: Shape = Shape {
        nb: 60,
        leaves: 30,
        weight: 1.0,
        mass: 1.0,
        far: 0,
    };
    /// The live hub probe's shape: a hub of about 1,200 neighbours, each with a ring link and 17
    /// leaves (live median degree 19), the live median weight 1.1 and mass about 2.7.
    const PROBE: Shape = Shape {
        nb: 1200,
        leaves: 17,
        weight: 1.1,
        mass: 2.7,
        far: 4000,
    };

    const DRAG: f32 = 60.0;
    const DRAG_STEPS: usize = 180;
    const HOLD_STEPS: usize = 120;

    /// Stored live values (`data/settings.yaml`): LinLog and adaptive speed on, springK 12,
    /// damping 0.9, maxForce 150, maxVelocity 100, dt 0.016. `global_speed` is the held floor.
    fn stored_params() -> SimulationParams {
        SimulationParams {
            lin_log_mode: true,
            adaptive_speed: true,
            spring_k: 12.0,
            repel_k: 120.0,
            rest_length: 50.0,
            damping: 0.9,
            max_force: 150.0,
            max_velocity: 100.0,
            dt: 0.016,
            temperature: 0.0,
            center_gravity_k: 0.2,
            gravity: 0.002,
            warmup_iterations: 100,
            global_speed: 2.0,
            cluster_strength: 0.0,
            ..SimulationParams::default()
        }
    }

    fn engine(sh: Shape) -> Option<(cust::context::Context, UnifiedGPUCompute)> {
        let ctx = visionclaw_gpu::test_device::context("hold_spring_overlay_gpu_tests")?;
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let mut g = UnifiedGPUCompute::new(sh.n(), sh.n() * 8, &ptx).expect("engine");

        // Directed edge list, both directions (CSR rows list every neighbour).
        let (nbn, leaves, n) = (sh.nb, sh.leaves, sh.n());
        let mut adj: Vec<Vec<i32>> = vec![Vec::new(); n];
        let mut link = |a: usize, b: usize| {
            adj[a].push(b as i32);
            adj[b].push(a as i32);
        };
        for nb in 1..=nbn {
            link(0, nb);
            link(nb, if nb == nbn { 1 } else { nb + 1 });
            for k in 0..leaves {
                link(nb, sh.leaf(nb, k));
            }
        }
        for k in 0..sh.far {
            link(sh.leaf(1 + k / leaves, k % leaves), sh.far_node(k));
        }
        let mut offsets = vec![0i32];
        let (mut cols, mut w) = (Vec::new(), Vec::new());
        for row in &adj {
            cols.extend_from_slice(row);
            w.extend(std::iter::repeat_n(sh.weight, row.len()));
            offsets.push(cols.len() as i32);
        }

        // Fibonacci-sphere directions: neighbours at the rest length, leaves twice as far.
        let (mut x, mut y, mut z) = (vec![0f32; n], vec![0f32; n], vec![0f32; n]);
        let mut lcg = 12345u32;
        let mut jitter = move || {
            lcg = lcg.wrapping_mul(1664525).wrapping_add(1013904223);
            (lcg >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        };
        let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
        for nb in 1..=nbn {
            let t = (nb as f32 - 0.5) / nbn as f32;
            let zz = 1.0 - 2.0 * t;
            let r = (1.0 - zz * zz).max(0.0).sqrt();
            let th = golden * nb as f32;
            let d = (r * th.cos(), r * th.sin(), zz);
            x[nb] = d.0 * 50.0;
            y[nb] = d.1 * 50.0;
            z[nb] = d.2 * 50.0;
            for k in 0..leaves {
                let i = sh.leaf(nb, k);
                x[i] = d.0 * 100.0 + jitter() * 30.0;
                y[i] = d.1 * 100.0 + jitter() * 30.0;
                z[i] = d.2 * 100.0 + jitter() * 30.0;
            }
        }
        g.upload_positions(&x, &y, &z).expect("upload positions");
        g.upload_edges_csr(&offsets, &cols, &w)
            .expect("upload edges");
        if sh.mass != 1.0 {
            // Masses only: -1 keeps the repulsion free of the factors by domain.
            g.upload_class_metadata(&vec![-1i32; n], &vec![sh.mass; n])
                .expect("upload masses");
        }
        Some((ctx, g))
    }

    fn step(g: &mut UnifiedGPUCompute, p: &SimulationParams) {
        g.execute_physics_step_with_bypass(p, true).expect("step");
    }

    fn pos(g: &mut UnifiedGPUCompute) -> Vec<[f32; 3]> {
        let (x, y, z) = g.get_node_positions().expect("positions");
        (0..x.len()).map(|i| [x[i], y[i], z[i]]).collect()
    }

    /// Settle with the stored behaviour (no hold) until it is quiet and past warmup.
    fn settle(g: &mut UnifiedGPUCompute, p: &SimulationParams) {
        for _ in 0..800 {
            step(g, p);
        }
    }

    fn pin_node(g: &mut UnifiedGPUCompute, n: usize, i: usize) {
        let mut mask = vec![0i32; n];
        mask[i] = crate::utils::unified_gpu_compute::HOLD_MASK_HELD;
        g.upload_pinned_mask(&mask).expect("hold node");
    }

    fn pin_hub(g: &mut UnifiedGPUCompute, n: usize) {
        pin_node(g, n, 0);
    }

    fn set_node(g: &mut UnifiedGPUCompute, i: usize, to: [f32; 3]) {
        let (mut x, mut y, mut z) = g.get_node_positions().expect("positions");
        x[i] = to[0];
        y[i] = to[1];
        z[i] = to[2];
        g.upload_positions(&x, &y, &z).expect("move node");
    }

    fn set_hub(g: &mut UnifiedGPUCompute, to: [f32; 3]) {
        set_node(g, 0, to);
    }

    /// Numbers from one run of the drag.
    #[derive(Debug)]
    struct Drag {
        /// Largest displacement of any node over the first `GRAB_STEPS` steps of a zero drag.
        grab_lurch: f32,
        /// Mean +X displacement of the first-hop neighbours, as a fraction of `DRAG`, at the end
        /// of the drag ramp.
        hop1: f32,
        hop2: f32,
        /// The same two, after the extra still-hold steps.
        hop1_held: f32,
        #[allow(dead_code)]
        hop2_held: f32,
    }

    const GRAB_STEPS: usize = 10;

    fn run(sh: Shape, overlay: bool) -> Option<Drag> {
        let (_ctx, mut g) = engine(sh)?;
        let (n, nbn) = (sh.n(), sh.nb);
        let mut p = stored_params();
        settle(&mut g, &p);
        let before = pos(&mut g);
        pin_hub(&mut g, n);
        // The actor's held step: speed floor 2.0 (already in `p.global_speed`), overlay per flag.
        p.global_speed = 2.0;
        g.set_hold_overlay(overlay);
        g.set_hold_springs(overlay);
        g.set_hold_spring_gain(1.0);

        for _ in 0..GRAB_STEPS {
            step(&mut g, &p);
        }
        let after_grab = pos(&mut g);
        let grab_lurch = (0..n)
            .map(|i| {
                (0..3)
                    .map(|a| (after_grab[i][a] - before[i][a]).powi(2))
                    .sum::<f32>()
                    .sqrt()
            })
            .fold(0.0, f32::max);

        let follow = |g: &mut UnifiedGPUCompute| {
            let now = pos(g);
            let mean = |range: std::ops::Range<usize>| {
                range.clone().map(|i| now[i][0] - before[i][0]).sum::<f32>() / range.len() as f32
            };
            let h1 = mean(1..1 + nbn) / DRAG;
            let h2 = mean(1 + nbn..n) / DRAG;
            (h1, h2)
        };

        let origin = before[0];
        for s in 1..=DRAG_STEPS {
            set_hub(
                &mut g,
                [
                    origin[0] + DRAG * s as f32 / DRAG_STEPS as f32,
                    origin[1],
                    origin[2],
                ],
            );
            step(&mut g, &p);
        }
        let (hop1, hop2) = follow(&mut g);
        for _ in 0..HOLD_STEPS {
            set_hub(&mut g, [origin[0] + DRAG, origin[1], origin[2]]);
            step(&mut g, &p);
        }
        let (hop1_held, hop2_held) = follow(&mut g);
        let d = Drag {
            grab_lurch,
            hop1,
            hop2,
            hop1_held,
            hop2_held,
        };
        eprintln!(
            "[hold_spring_overlay] nb={} leaves={} overlay={overlay} {d:?} snapshots={}",
            sh.nb,
            sh.leaves,
            g.hold_overlay_snapshot_count()
        );
        Some(d)
    }

    #[test]
    fn stored_linlog_and_adaptive_speed_barely_move_neighbours() {
        // Overlay off is today's behaviour. The dense fixture is the live-like one: neighbours
        // with about 30 other springs follow the hub by a few percent at most.
        let Some(d) = run(DENSE, false) else { return };
        assert!(
            d.hop1_held < 0.05,
            "today's behaviour, dense graph: first-hop neighbours follow < 5 % of the drag, got {:.4}",
            d.hop1_held
        );
        // The 12-neighbour hub pulls harder per neighbour than the live 904-neighbour hub, so
        // its LinLog baseline is higher (measured 0.12) but still well under the overlay's.
        let Some(d) = run(SMALL, false) else { return };
        assert!(
            d.hop1_held < 0.15,
            "today's behaviour, small graph: got {:.4}",
            d.hop1_held
        );
    }

    fn assert_overlay_follows(sh: Shape, min_hop1: f32) {
        let Some(base) = run(sh, false) else { return };
        let Some(d) = run(sh, true) else { return };
        assert!(
            d.hop1 >= min_hop1,
            "overlay on: first-hop neighbours follow >= {min_hop1} of the drag by the end of the \
             ramp, got {:.4} (off: {:.4})",
            d.hop1,
            base.hop1
        );
        assert!(
            d.hop1_held > 2.0 * base.hop1_held,
            "overlay on must clearly beat the stored behaviour: {:.4} vs {:.4}",
            d.hop1_held,
            base.hop1_held
        );
        assert!(
            d.hop2 > 0.0 && d.hop2 < d.hop1 && d.hop2_held < d.hop1_held,
            "second hop follows less than first, more than zero: hop1 {:.4}/{:.4}, hop2 {:.4}/{:.4}",
            d.hop1,
            d.hop1_held,
            d.hop2,
            d.hop2_held
        );
        assert!(
            d.grab_lurch <= base.grab_lurch.max(0.5),
            "no lurch at the moment of grab: the overlay moved a node {:.4} in {GRAB_STEPS} steps \
             (off: {:.4})",
            d.grab_lurch,
            base.grab_lurch
        );
    }

    #[test]
    fn the_overlay_makes_neighbours_follow_hop_by_hop_without_a_lurch() {
        assert_overlay_follows(SMALL, 0.30);
    }

    #[test]
    fn the_overlay_on_a_live_like_dense_graph() {
        // Each neighbour has about 32 springs, as the live graph's do. A linear spring network
        // gives roughly 1/(1+k) of the drag at equilibrium, so the bar here is lower.
        assert_overlay_follows(DENSE, 0.03);
    }

    /// What one probe-shaped hold and release produced.
    #[derive(Debug, Default)]
    struct Probe {
        /// Median first-hop displacement magnitude over the drag and the hold, as a fraction of
        /// the drag distance (what `hub-probe.mjs` reports).
        hop1: f32,
        hop2: f32,
        /// Largest speed any node reached, in units per step of 1 (position delta per step).
        max_speed: f32,
        finite: bool,
        /// Hub distance from where it was dropped, at the end of the settle span (2 s).
        window_from_drop: f32,
        /// Hub distance from where it was before the grab, at the end of the settle span.
        window_from_start: f32,
        /// Hub distance from where it was dropped, after release and settle.
        hub_from_drop: f32,
        /// Hub distance from where it was before the grab, after release and settle.
        hub_from_start: f32,
        /// Median first-hop displacement from the pre-grab layout, after release and settle,
        /// as a fraction of the drag.
        hop1_rest: f32,
        /// Median hop-3 displacement from the pre-grab layout, after settle, in units.
        far_rest: f32,
        /// Largest node speed in the last 5 steps of the Verlet settle span, over the peak speed
        /// of the hold: below 1 and near 0 means the response decays inside the window.
        decay: f32,
    }

    /// One probe run. `Cfg::live(shape, drag)` is the live step rate: 30 drag steps, 20 held and
    /// a 20-step settle window (2 s at about 10 Hz).
    #[derive(Clone, Copy)]
    struct Cfg {
        shape: Shape,
        drag: f32,
        /// `None` keeps the shipped `HOLD_SPRING_GAIN`.
        gain: Option<f32>,
        spring_k: f32,
        /// Keep the springs on through the settle window, as `1a16d43b3` did.
        keep_springs: bool,
        /// The node that is held (0 is the hub).
        held_node: usize,
        drag_steps: usize,
        held_steps: usize,
        settle_steps: usize,
        rest_steps: usize,
    }

    impl Cfg {
        fn live(shape: Shape, drag: f32) -> Self {
            Cfg {
                shape,
                drag,
                gain: None,
                spring_k: LIVE_SPRING_K,
                keep_springs: false,
                held_node: 0,
                drag_steps: 30,
                held_steps: 20,
                settle_steps: 20,
                rest_steps: 400,
            }
        }
    }

    /// The `springK` recommended for the stored document alongside `HOLD_SPRING_GAIN`.
    const LIVE_SPRING_K: f32 = 30.0;

    fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
    }

    fn median(mut v: Vec<f32>) -> f32 {
        if v.is_empty() {
            return 0.0;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    }

    fn max_speed_now(g: &mut UnifiedGPUCompute) -> f32 {
        let (vx, vy, vz) = g.get_node_velocities().expect("velocities");
        (0..vx.len())
            .map(|i| (vx[i] * vx[i] + vy[i] * vy[i] + vz[i] * vz[i]).sqrt())
            .fold(0.0, |a, b| {
                if b.is_nan() {
                    f32::INFINITY
                } else {
                    f32::max(a, b)
                }
            })
    }

    /// Hold the hub of `sh`, drag it `drag` units along X over `c.drag_steps`, hold it still
    /// for `c.held_steps`, release it, run `c.settle_steps` of the settle span and then
    /// `c.rest_steps` of the stored behaviour. `gain` and `spring_k` are the values under test.
    fn probe(c: Cfg) -> Option<Probe> {
        let Cfg {
            shape: sh,
            drag,
            gain,
            spring_k,
            keep_springs,
            held_node,
            ..
        } = c;
        let (_ctx, mut g) = engine(sh)?;
        let (n, nbn) = (sh.n(), sh.nb);
        let mut p = stored_params();
        p.spring_k = spring_k;
        settle(&mut g, &p);
        let before = pos(&mut g);
        pin_node(&mut g, n, held_node);
        p.global_speed = 2.0;
        g.set_hold_overlay(true);
        g.set_hold_springs(true);
        if let Some(gain) = gain {
            g.set_hold_spring_gain(gain);
        }

        let origin = before[held_node];
        let mut peak = 0.0f32;
        let mut finite = true;
        let mut watch = |g: &mut UnifiedGPUCompute, peak: &mut f32| {
            let v = max_speed_now(g);
            finite &= v.is_finite();
            *peak = peak.max(v);
        };
        for s in 1..=c.drag_steps {
            set_node(
                &mut g,
                held_node,
                [
                    origin[0] + drag * s as f32 / c.drag_steps as f32,
                    origin[1],
                    origin[2],
                ],
            );
            step(&mut g, &p);
            watch(&mut g, &mut peak);
        }
        for _ in 0..c.held_steps {
            set_node(&mut g, held_node, [origin[0] + drag, origin[1], origin[2]]);
            step(&mut g, &p);
            watch(&mut g, &mut peak);
        }
        let held = pos(&mut g);
        let disp = |a: &[[f32; 3]], b: &[[f32; 3]], i: usize| {
            (0..3)
                .map(|k| (a[i][k] - b[i][k]).powi(2))
                .sum::<f32>()
                .sqrt()
        };
        let hop1 = median((1..=nbn).map(|i| disp(&held, &before, i)).collect()) / drag;
        let hop2 = median(
            (1 + nbn..1 + nbn + nbn * sh.leaves)
                .map(|i| disp(&held, &before, i))
                .collect(),
        ) / drag;
        let drop = held[held_node];

        // Release: unpin, springs off, Verlet through the settle span, then the stored behaviour.
        g.upload_pinned_mask(&vec![0i32; n]).expect("unpin");
        // `keep_springs` reproduces the release of `1a16d43b3`, where the springs ran through the
        // settle window and pulled the node back to the shape it had when grabbed.
        g.set_hold_springs(keep_springs);
        let (mut tail, mut hold_peak) = (0.0f32, peak.max(1e-9));
        for s in 0..c.settle_steps {
            step(&mut g, &p);
            let v = max_speed_now(&mut g);
            finite &= v.is_finite();
            hold_peak = hold_peak.max(v);
            if s + 5 >= c.settle_steps {
                tail = tail.max(v);
            }
        }
        let at_window = pos(&mut g);
        g.set_hold_overlay(false);
        for _ in 0..c.rest_steps {
            step(&mut g, &p);
        }
        let rest = pos(&mut g);
        finite &= rest.iter().all(|r| r.iter().all(|c| c.is_finite()));
        let out = Probe {
            hop1,
            hop2,
            max_speed: peak,
            finite,
            window_from_drop: dist3(at_window[held_node], drop),
            window_from_start: dist3(at_window[held_node], before[held_node]),
            hub_from_drop: dist3(rest[held_node], drop),
            hub_from_start: disp(&rest, &before, 0),
            hop1_rest: median((1..=nbn).map(|i| disp(&rest, &before, i)).collect()) / drag,
            far_rest: median(
                (0..sh.far)
                    .map(|k| disp(&rest, &before, sh.far_node(k)))
                    .collect(),
            ),
            decay: tail / hold_peak,
        };
        Some(out)
    }

    /// The calibration sweep (not a gate): `cargo test --lib hold_spring_overlay_gpu_tests::sweep
    /// -- --ignored --nocapture` on GPU 1. Prints one row per gain and `springK`.
    #[test]
    #[ignore = "calibration sweep, prints a table"]
    fn sweep_gain_against_spring_k() {
        for gain in [1.0f32, 20.0] {
            let r = probe(Cfg {
                gain: Some(gain),
                keep_springs: true,
                ..Cfg::live(PROBE, 183.0)
            })
            .expect("gpu");
            eprintln!(
                "SWEEP old-release(springs kept) gain={gain} win_from_drop={:.2} win_from_start={:.2} hub_from_start={:.2} hop1={:.4}",
                r.window_from_drop, r.window_from_start, r.hub_from_start, r.hop1
            );
        }
        let runs: &[(f32, f32, f32)] = &[(183.0, 30.0, 20.0)];
        for &(drag, k, gain) in runs {
            {
                {
                    let Some(r) = probe(Cfg {
                        gain: Some(gain),
                        spring_k: k,
                        ..Cfg::live(PROBE, drag)
                    }) else {
                        return;
                    };
                    eprintln!(
                        "SWEEP drag={drag} k={k} gain={gain} hop1={:.4} hop2={:.4} maxv={:.2} finite={} \
                         win_from_drop={:.2} win_from_start={:.2} hub_from_drop={:.2} hub_from_start={:.2} hop1_rest={:.4} far_rest={:.4} decay={:.3}",
                        r.hop1, r.hop2, r.max_speed, r.finite, r.window_from_drop, r.window_from_start, r.hub_from_drop, r.hub_from_start,
                        r.hop1_rest, r.far_rest, r.decay
                    );
                }
            }
        }
    }

    /// Median first-hop follow, as a share of the drag, for a node with eight neighbours that
    /// each carry `leaves` other links. `mask` is what the dragged node reads in the pinned mask.
    fn follow_with(leaves: usize, share: f32, mask: i32) -> Option<f32> {
        let sh = Shape {
            nb: 8,
            leaves,
            weight: 1.1,
            mass: 2.7,
            far: 0,
        };
        let (_ctx, mut g) = engine(sh)?;
        let p = stored_params();
        settle(&mut g, &p);
        let before = pos(&mut g);
        let mut flags = vec![0i32; sh.n()];
        flags[0] = mask;
        g.upload_pinned_mask(&flags).expect("mask");
        g.set_hold_follow_share(share);
        g.set_hold_overlay(true);
        g.set_hold_springs(true);
        for k in 1..=DRAG_STEPS {
            let f = (k as f32 / 90.0).min(1.0);
            set_hub(
                &mut g,
                [before[0][0] + DRAG * f, before[0][1], before[0][2]],
            );
            step(&mut g, &p);
        }
        let now = pos(&mut g);
        assert!(now.iter().flatten().all(|c| c.is_finite()));
        Some(median((1..=sh.nb).map(|i| now[i][0] - before[i][0]).collect()) / DRAG)
    }

    #[test]
    fn neighbours_follow_the_hand_as_far_in_a_dense_graph_as_in_a_sparse_one() {
        use crate::utils::unified_gpu_compute::{HOLD_FOLLOW_SHARE, HOLD_MASK_HELD};
        let run = |leaves, share| follow_with(leaves, share, HOLD_MASK_HELD);
        let Some(sparse) = run(6, HOLD_FOLLOW_SHARE) else {
            return;
        };
        let dense = run(40, HOLD_FOLLOW_SHARE).expect("gpu");
        let (sparse_off, dense_off) = (run(6, 0.0).expect("gpu"), run(40, 0.0).expect("gpu"));
        eprintln!(
            "[hold_follow] share on {sparse:.3} / {dense:.3}, off {sparse_off:.3} / {dense_off:.3}"
        );
        assert!(
            dense_off < 0.7 * sparse_off,
            "control: without the share a dense neighbour lags, {dense_off:.3} vs {sparse_off:.3}"
        );
        assert!(
            sparse - dense < 0.5 * (sparse_off - dense_off),
            "the share at least halves what density costs: {:.3} vs {:.3}",
            sparse - dense,
            sparse_off - dense_off
        );
    }

    #[test]
    fn an_explicit_pin_does_not_lead_its_neighbours() {
        use crate::utils::unified_gpu_compute::HOLD_FOLLOW_SHARE;
        let Some(pinned) = follow_with(40, HOLD_FOLLOW_SHARE, 1) else {
            return;
        };
        let off = follow_with(40, 0.0, 1).expect("gpu");
        assert!((pinned - off).abs() < 1e-3, "{pinned:.4} vs {off:.4}");
    }

    #[test]
    fn the_probe_hub_drag_moves_neighbours_a_lot_and_stays_stable() {
        // The live hub probe's shape, at the live step rate, with the recommended stored
        // springK. At gain 1 this measures 0.026; the bar is the owner's "big effect".
        let Some(r) = probe(Cfg::live(PROBE, 183.0)) else {
            return;
        };
        assert!(r.finite, "no NaN or infinity anywhere: {r:?}");
        assert!(
            r.hop1 >= 0.30,
            "one-hop median follow >= 0.3 of the drag, got {:.4} ({r:?})",
            r.hop1
        );
        assert!(
            r.hop2 > 0.05 && r.hop2 < r.hop1,
            "two hops follow less than one, and visibly: {:.4} vs {:.4}",
            r.hop2,
            r.hop1
        );
        assert!(
            r.max_speed <= 100.5,
            "no node outruns max_velocity (100): {:.2}",
            r.max_speed
        );
        assert!(
            r.decay < 0.5,
            "the response decays inside the 2 s settle window, tail/peak speed {:.3}",
            r.decay
        );
        assert!(
            r.far_rest < 0.15 * 183.0,
            "hop-3 nodes end within 15 % of the drag of where they were (the layout's own \
             drift is about 11 units), got {:.2}",
            r.far_rest
        );
    }

    #[test]
    fn a_released_leaf_is_placed_where_it_was_dropped() {
        // A low-degree node, so the only strong force on it in the settle window is the
        // snapshot spring: LinLog on one edge is `log1p(183) * 1.1`, about 5.8, far below both
        // `max_force` 150 and the spring. The cap therefore cannot confound the two arms.
        // (A 1,200-neighbour hub is the opposite case: LinLog saturates the cap, and the
        // snapshot makes no measurable difference in the 2 s window, see ADR-2169 item 9.)
        let leaf = PROBE.leaf(1, 0);
        let live = Cfg {
            held_node: leaf,
            settle_steps: 100,
            rest_steps: 0,
            ..Cfg::live(PROBE, 183.0)
        };
        let Some(placed) = probe(live) else { return };
        assert!(placed.finite);
        assert!(
            placed.window_from_drop < 5.0,
            "the leaf stays within 5 units of where it was dropped through the settle window, \
             moved {:.2}",
            placed.window_from_drop
        );
        assert!(
            placed.window_from_start > 0.9 * 183.0,
            "and has not returned towards its pre-grab position: {:.2} of 183 from it",
            placed.window_from_start
        );
        // The release of `1a16d43b3`: springs kept through the window, no gain, stored springK 12.
        let before = Cfg {
            keep_springs: true,
            gain: Some(1.0),
            spring_k: 12.0,
            ..live
        };
        let Some(pulled) = probe(before) else { return };
        eprintln!(
            "[release] placed {:.3} vs springs kept {:.3}",
            placed.window_from_drop, pulled.window_from_drop
        );
        assert!(
            pulled.window_from_drop > 5.0 * placed.window_from_drop.max(0.5),
            "control, the release of 1a16d43b3: the kept springs pull the leaf back {:.2} \
             (placed: {:.2})",
            pulled.window_from_drop,
            placed.window_from_drop
        );
    }
}

/// Layout-balance regression: the DEFAULT stored physics must pull a graph into its communities.
///
/// The live layout once carried no information: with `scaling_ratio` 10 the FA2 repulsion
/// `scaling_ratio * (deg_i + 1) * (deg_j + 1) / d` swamped the LinLog attraction `log1p(d) * w`, the
/// per-node force clamp saturated, and the adaptive speed turned the step into a random walk
/// (kNN graph-neighbour recall equal to random, every edge type about 1x a random pair's distance).
/// This runs a planted-partition graph through the real kernel with parameters taken from
/// `PhysicsSettings::default()` and nothing hand-set, so it pins the shipped defaults.
/// It skips in a run that does not ask for the GPU (`test_device`).
#[cfg(test)]
mod layout_balance_gpu_tests {
    use super::*;
    use visionclaw_domain::types::PhysicsSettings;

    const COMMUNITIES: usize = 12;
    const PER: usize = 500;
    const N: usize = COMMUNITIES * PER;
    const STEPS: usize = 3000;

    fn lcg(seed: &mut u64) -> f32 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*seed >> 33) as f32) / (u32::MAX >> 1) as f32
    }

    /// Dense inside a community (p = 0.04, about 20 neighbours, the live median), sparse between
    /// (p = 0.0009, about a fifth of all edges), three hubs per community wired to half its members. Undirected, unit weights, returned as `(a, b)` with a < b.
    fn planted_partition() -> Vec<(usize, usize)> {
        let mut seed = 2024u64;
        let mut edges = Vec::new();
        for a in 0..N {
            for b in (a + 1)..N {
                let same = a / PER == b / PER;
                let hub = a % PER < 3 && same && b % 2 == 0;
                let p = if same { 0.04 } else { 0.0009 };
                if hub || lcg(&mut seed) < p {
                    edges.push((a, b));
                }
            }
        }
        edges
    }

    #[test]
    fn default_physics_pulls_planted_communities_together() {
        let Some(_ctx) = visionclaw_gpu::test_device::context("layout_balance_gpu_tests") else {
            return;
        };
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let edges = planted_partition();
        let mut g = UnifiedGPUCompute::new(N, edges.len() * 2, &ptx).expect("engine");

        // Symmetric CSR, unit weights.
        let mut adj = vec![Vec::new(); N];
        for &(a, b) in &edges {
            adj[a].push(b as i32);
            adj[b].push(a as i32);
        }
        let mut offsets = vec![0i32];
        let mut cols = Vec::new();
        for row in &adj {
            cols.extend_from_slice(row);
            offsets.push(cols.len() as i32);
        }
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; cols.len()])
            .expect("edges");

        // The live engine has the degree weights uploaded and the repulsion buffer filled by its
        // single producer under the stored default `repulsionMode` (uniform): FA2 repulsion is
        // `scaling_ratio * (deg_i + 1) * (deg_j + 1) / d` with every factor 1. Before ADR-2204 S4a
        // this test filled the buffer with weighted degrees on the belief that live did the same;
        // live only had them after a community-detection run.
        let degree_weights: Vec<f32> = adj.iter().map(|r| (1.0 + r.len() as f32).ln()).collect();
        g.upload_degree_weights(&degree_weights)
            .expect("degree weights");
        g.upload_repulsion(visionclaw_domain::weighting::RepulsionMode::default())
            .expect("repulsion");

        // Random start in a cloud like the live one.
        let mut seed = 11u64;
        let (mut x, mut y, mut z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        for i in 0..N {
            x[i] = (lcg(&mut seed) - 0.5) * 300.0;
            y[i] = (lcg(&mut seed) - 0.5) * 200.0;
            z[i] = (lcg(&mut seed) - 0.5) * 200.0;
        }
        g.upload_positions(&x, &y, &z).expect("positions");

        // The shipped defaults and nothing else; only the stability gate is lifted, as in `params()`.
        let sim = visionclaw_domain::models::SimulationParams::from(&PhysicsSettings::default());
        println!(
            "DEFAULTS scaling_ratio={} global_speed={} lin_log={} adaptive={}",
            sim.scaling_ratio, sim.global_speed, sim.lin_log_mode, sim.adaptive_speed
        );
        for _ in 0..STEPS {
            g.execute_physics_step_with_bypass(&sim, true)
                .expect("physics step");
        }
        g.stream.synchronize().expect("sync");
        g.download_positions(&mut x, &mut y, &mut z)
            .expect("download");

        let dist = |a: usize, b: usize| {
            ((x[a] - x[b]).powi(2) + (y[a] - y[b]).powi(2) + (z[a] - z[b]).powi(2)).sqrt()
        };
        let (mut intra, mut inter) = ((0f64, 0usize), (0f64, 0usize));
        for &(a, b) in &edges {
            let slot = if a / PER == b / PER {
                &mut intra
            } else {
                &mut inter
            };
            slot.0 += dist(a, b) as f64;
            slot.1 += 1;
        }
        assert!(
            intra.1 > 100 && inter.1 > 20,
            "graph must have both edge kinds"
        );
        let (intra_mean, inter_mean) = (intra.0 / intra.1 as f64, inter.0 / inter.1 as f64);

        // kNN (k = 10) same-community share against the base rate (PER - 1) / (N - 1).
        let k = 10;
        let mut same = 0usize;
        for i in 0..N {
            let mut d: Vec<(f32, usize)> = (0..N)
                .filter(|&j| j != i)
                .map(|j| (dist(i, j), j))
                .collect();
            d.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            same += d[..k].iter().filter(|&&(_, j)| j / PER == i / PER).count();
        }
        let share = same as f64 / (N * k) as f64;
        let base = (PER - 1) as f64 / (N - 1) as f64;
        println!(
            "LAYOUT_BALANCE intra {intra_mean:.2} inter {inter_mean:.2} ratio {:.3} knn_share {share:.3} base {base:.3} lift {:.2}",
            intra_mean / inter_mean,
            share / base
        );
        assert!(
            intra_mean < 0.6 * inter_mean,
            "default physics leaves intra-community edges {:.2}x the inter-community length (need < 0.6): the layout carries no structure",
            intra_mean / inter_mean
        );
        assert!(
            share >= 3.0 * base,
            "kNN same-community share {share:.3} is {:.2}x the base rate {base:.3} (need >= 3x)",
            share / base
        );
    }
}

/// ADR-2204 D5/D7: re-uploading edge weights for a new weighting profile writes the weights and
/// nothing else. On a real device, after the layout has run (so velocities are non-zero), the
/// CSR topology, positions, velocities and degree buffers are bit-identical across the upload
/// and only the weights differ. They skip in a run that does not ask for the GPU (`test_device`).
#[cfg(test)]
mod adr_2204_reweight_gpu_tests {
    use super::*;
    use crate::actors::gpu::edge_csr::build_csr;
    use cust::memory::CopyDestination;
    use std::collections::HashMap;
    use visionclaw_domain::models::edge::{Edge, EdgeProvenance};
    use visionclaw_domain::models::node::Node;
    use visionclaw_domain::weighting::{physics_edge_weights, WeightingProfile};

    const N: usize = 90;

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    /// 9 classes under a root, each with 8 children, plus a ring of plain links.
    fn graph() -> (Vec<Node>, Vec<Edge>) {
        let nodes: Vec<Node> = (0..N as u32)
            .map(|i| Node::new_with_id(format!("page-{i}"), Some(i)))
            .collect();
        let mut edges = Vec::new();
        let sub = |c: u32, p: u32| {
            let mut e = Edge::new(c, p, 1.6)
                .with_edge_type("hierarchical".into())
                .with_provenance(EdgeProvenance::Asserted);
            e.owl_property_iri = Some("http://www.w3.org/2000/01/rdf-schema#subClassOf".into());
            e
        };
        for c in 1..=9u32 {
            edges.push(sub(c, 0));
            for k in 0..8u32 {
                edges.push(sub(10 + (c - 1) * 8 + k, c));
            }
        }
        for i in 10..N as u32 {
            edges.push(Edge::new(i, 10 + (i - 9) % (N as u32 - 10), 0.9));
        }
        (nodes, edges)
    }

    #[test]
    fn a_weight_reupload_leaves_topology_positions_velocities_and_degree_buffers_alone() {
        let Some(_ctx) = visionclaw_gpu::test_device::context("adr_2204_reweight_gpu_tests") else {
            return;
        };
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let (nodes, edges) = graph();
        let mut g = UnifiedGPUCompute::new(N, edges.len() * 2, &ptx).expect("engine");
        let index: HashMap<u32, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let csr_for = |a: f32| {
            let w = physics_edge_weights(
                &nodes,
                &edges,
                &WeightingProfile {
                    hierarchy_affinity: a,
                    experiment: None,
                    ..Default::default()
                },
            );
            build_csr(N, &index, &edges, &w)
        };
        let upload = |g: &mut UnifiedGPUCompute, c: &crate::actors::gpu::edge_csr::Csr| {
            let ro: Vec<i32> = c.row_offsets.iter().map(|&x| x as i32).collect();
            let ci: Vec<i32> = c.col_indices.iter().map(|&x| x as i32).collect();
            g.upload_edges_csr(&ro, &ci, &c.weights)
                .expect("upload csr");
        };

        // A deterministic start, a first upload under the off profile, then real steps.
        let (mut x, mut y, mut z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        let mut s = 99u64;
        for i in 0..N {
            for v in [&mut x, &mut y, &mut z] {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                v[i] = ((s >> 33) as f32 / (u32::MAX >> 1) as f32 - 0.5) * 400.0;
            }
        }
        g.upload_positions(&x, &y, &z).expect("positions");
        let off = csr_for(0.0);
        upload(&mut g, &off);
        let degrees: Vec<f32> = (0..N).map(|i| 1.0 + (i % 5) as f32).collect();
        g.upload_degree_weights(&degrees).expect("degree weights");
        g.upload_repulsion(visionclaw_domain::weighting::RepulsionMode::Uniform)
            .expect("repulsion");
        let mut p = crate::models::simulation_params::SimulationParams::new();
        p.dt = 0.016;
        p.damping = 0.9;
        p.repel_k = 343.98535;
        p.spring_k = 12.0;
        p.center_gravity_k = 0.2;
        for _ in 0..20 {
            g.execute_physics_step_with_bypass(&p, true).expect("step");
        }

        let snapshot = |g: &mut UnifiedGPUCompute| {
            let (px, py, pz) = g.get_node_positions().expect("positions");
            let (vx, vy, vz) = g.get_node_velocities().expect("velocities");
            let mut dw = vec![0f32; g.degree_weight.len()];
            g.degree_weight.copy_to(&mut dw).expect("degree weight");
            // The buffers are over-allocated, so read them whole and keep the live prefix.
            let mut ro = vec![0i32; g.edge_row_offsets.len()];
            g.edge_row_offsets.copy_to(&mut ro).expect("row offsets");
            let mut ci = vec![0i32; g.edge_col_indices.len()];
            g.edge_col_indices.copy_to(&mut ci).expect("col indices");
            let mut w = vec![0f32; g.edge_weights.len()];
            g.edge_weights.copy_to(&mut w).expect("edge weights");
            let live = ro[N] as usize;
            ro.truncate(N + 1);
            ci.truncate(live);
            w.truncate(live);
            let w = bits(&w);
            (
                [bits(&px), bits(&py), bits(&pz)],
                [bits(&vx), bits(&vy), bits(&vz)],
                bits(&dw),
                g.degree_weights_available,
                ro,
                ci,
                w,
            )
        };
        let before = snapshot(&mut g);
        assert!(
            before
                .1
                .iter()
                .any(|v| v.iter().any(|&b| f32::from_bits(b) != 0.0)),
            "the layout must have run: non-zero velocities make a vacuous pass impossible"
        );
        assert_eq!(
            bits(&off.weights),
            before.6.clone(),
            "off weights are on the device"
        );

        let on = csr_for(3.0);
        assert_ne!(
            bits(&off.weights),
            bits(&on.weights),
            "the profile must change weights"
        );
        upload(&mut g, &on);
        let after = snapshot(&mut g);

        assert_eq!(before.0, after.0, "positions");
        assert_eq!(before.1, after.1, "velocities");
        assert_eq!(before.2, after.2, "degree_weight buffer");
        assert_eq!(before.3, after.3, "degree_weights_available");
        assert_eq!(before.4, after.4, "row_offsets");
        assert_eq!(before.5, after.5, "col_indices");
        assert_eq!(
            bits(&on.weights),
            after.6,
            "the new weights are on the device"
        );
        assert_ne!(before.6, after.6);
    }
}

/// ADR-2204 D4 / S4a: repulsion has one owner. The degree buffer the force kernel reads for
/// FA2 repulsion is written by the weighting/upload path alone, so running an analytics pass
/// (community detection) never changes the physics. On a real device, in a run that
/// asks for it (`test_device`).
#[cfg(test)]
mod adr_2204_repulsion_gpu_tests {
    use super::*;
    use cust::memory::CopyDestination;
    use visionclaw_domain::weighting::RepulsionMode;

    const N: usize = 90;

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    /// FNV-1a over the position words: a stable fingerprint to pin the pre-change behaviour.
    fn fnv(words: &[u32]) -> u64 {
        words.iter().fold(0xcbf29ce484222325u64, |h, w| {
            (h ^ u64::from(*w)).wrapping_mul(0x100000001b3)
        })
    }

    /// 9 classes under a root with 8 children each, plus a ring of links. Symmetric CSR with
    /// weights 0.5 + (slot % 4) / 2 so row sums differ across nodes.
    fn csr() -> (Vec<i32>, Vec<i32>, Vec<f32>) {
        let mut adj = vec![Vec::<usize>::new(); N];
        let mut link = |a: usize, b: usize| {
            adj[a].push(b);
            adj[b].push(a);
        };
        for c in 1..=9usize {
            link(c, 0);
            for k in 0..8usize {
                link(10 + (c - 1) * 8 + k, c);
            }
        }
        for i in 10..N {
            link(i, 10 + (i - 9) % (N - 10));
        }
        let (mut ro, mut ci, mut w) = (vec![0i32], Vec::new(), Vec::new());
        for row in &adj {
            for &t in row {
                ci.push(t as i32);
                w.push(0.5 + (w.len() % 4) as f32 / 2.0);
            }
            ro.push(ci.len() as i32);
        }
        (ro, ci, w)
    }

    /// An engine configured as the live one is: CSR and degree weights uploaded, then the
    /// repulsion buffer set up by its single producer.
    fn live_engine(ptx: &str) -> UnifiedGPUCompute {
        engine_on(ptx, csr())
    }

    fn engine_on(ptx: &str, (ro, ci, w): (Vec<i32>, Vec<i32>, Vec<f32>)) -> UnifiedGPUCompute {
        // Louvain and Leiden launch kernels from the clustering module, as the live engine has it.
        let clustering = visionclaw_gpu::ptx_loader::load_ptx_module_sync(
            visionclaw_gpu::ptx_loader::PTXModule::GpuClusteringKernels,
        )
        .expect("PTX");
        let mut g = UnifiedGPUCompute::new_with_modules(N, ci.len(), ptx, Some(&clustering))
            .expect("engine");
        // The golden below is the grid path's summation order.
        g.repulsion_path_override = Some(RepulsionPath::Grid);
        g.upload_edges_csr(&ro, &ci, &w).expect("csr");
        let degrees: Vec<f32> = (0..N)
            .map(|i| (1.0 + (ro[i + 1] - ro[i]) as f32).ln())
            .collect();
        g.upload_degree_weights(&degrees).expect("degree weights");
        g.upload_repulsion(RepulsionMode::Uniform)
            .expect("repulsion");
        let (mut x, mut y, mut z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        let mut s = 99u64;
        for i in 0..N {
            for v in [&mut x, &mut y, &mut z] {
                s = s
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                v[i] = ((s >> 33) as f32 / (u32::MAX >> 1) as f32 - 0.5) * 400.0;
            }
        }
        g.upload_positions(&x, &y, &z).expect("positions");
        g
    }

    fn params() -> crate::models::simulation_params::SimulationParams {
        let mut p = crate::models::simulation_params::SimulationParams::new();
        p.dt = 0.016;
        p.damping = 0.9;
        p.repel_k = 343.98535;
        p.spring_k = 12.0;
        p.center_gravity_k = 0.2;
        p.lin_log_mode = true;
        p
    }

    fn step_and_read(g: &mut UnifiedGPUCompute, steps: usize) -> [Vec<u32>; 3] {
        let p = params();
        for _ in 0..steps {
            g.execute_physics_step_with_bypass(&p, true).expect("step");
        }
        let (x, y, z) = g.get_node_positions().expect("positions");
        [bits(&x), bits(&y), bits(&z)]
    }

    fn run(ptx: &str, label_propagation: bool) -> [Vec<u32>; 3] {
        let mut g = live_engine(ptx);
        if label_propagation {
            g.run_community_detection(10, 7).expect("label propagation");
        }
        step_and_read(&mut g, 40)
    }

    macro_rules! gpu_or_skip {
        () => {{
            let Some(ctx) = visionclaw_gpu::test_device::context("adr_2204_repulsion_gpu_tests")
            else {
                return;
            };
            let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
            (ctx, ptx)
        }};
    }

    /// A graph that is one single community has nothing to pull apart. That is an answer: it is
    /// not detected again on the next step, only when the settings or the graph change.
    #[test]
    #[ignore = "needs CUDA device"]
    fn a_single_community_is_detected_once() {
        let (_ctx, ptx) = gpu_or_skip!();
        let everyone_linked = (
            (0..=N).map(|i| (i * (N - 1)) as i32).collect(),
            (0..N)
                .flat_map(|i| (0..N).filter(move |&j| j != i).map(|j| j as i32))
                .collect(),
            vec![1.0; N * (N - 1)],
        );
        let mut g = engine_on(&ptx, everyone_linked);
        let mut p = params();
        p.cluster_strength = 0.02;
        let detected_at = |g: &mut UnifiedGPUCompute| {
            g.execute_physics_step_with_bypass(&p, true).expect("step");
            searched(g);
            g.execute_physics_step_with_bypass(&p, true).expect("step");
            assert!(
                !g.community_search.is_searching(),
                "taken over, and none due"
            );
            assert_eq!(g.community_count_active, 0, "one community is no cohesion");
            g.last_cohesion_refresh_iter.expect("detected")
        };
        let first = detected_at(&mut g);
        assert_eq!(detected_at(&mut g), first);
        assert_eq!(detected_at(&mut g), first);

        g.set_community_detector("louvain", 1.0, 50);
        let after_change = detected_at(&mut g);
        assert!(after_change > first);
        assert_eq!(detected_at(&mut g), after_change);
    }

    /// Wait until the search under way, if any, is done. The next step takes its result over.
    fn searched(g: &UnifiedGPUCompute) {
        while !g.community_search.is_idle() {
            std::thread::yield_now();
        }
    }

    /// The force step of the last search after one more step with cohesion on.
    fn cohesion_step(g: &mut UnifiedGPUCompute) -> i32 {
        let mut p = params();
        p.cluster_strength = 0.02;
        g.execute_physics_step_with_bypass(&p, true).expect("step");
        searched(g);
        g.last_cohesion_refresh_iter.expect("detected")
    }

    /// Weights that change at every step: the groups come from a slightly older search, but they
    /// come. With other nodes the search under way is given up.
    #[test]
    #[ignore = "needs CUDA device"]
    fn groups_arrive_while_the_weights_keep_changing() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let (ro, ci, mut w) = csr();
        for step in 0..4 {
            w[0] += 0.25;
            g.upload_edges_csr(&ro, &ci, &w).expect("weights");
            cohesion_step(&mut g);
            assert!(g.community_search.is_searching(), "one search per change");
            assert_eq!(g.community_count_active > 1, step > 0, "step {step}");
        }
        assert_eq!(
            g.last_communities.len(),
            N,
            "the next search starts from these"
        );
        let epoch = g.graph_epoch;
        g.resize_buffers(N - 1, ci.len()).expect("other graph");
        assert_eq!(
            g.last_communities.len(),
            N,
            "and does so on the changed graph"
        );
        assert!(
            g.graph_epoch > epoch,
            "answers from the old graph are now stale"
        );
        assert!(
            g.community_search.is_searching(),
            "the thread keeps its place"
        );
        assert!(
            g.community_search.done().is_none(),
            "and hands nothing over"
        );
        assert_eq!(g.community_count_active, 0);
    }

    /// The step that takes the groups over applies their forces although the layout is at rest.
    #[test]
    #[ignore = "needs CUDA device"]
    fn the_step_that_takes_the_groups_over_runs() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let mut p = params();
        p.cluster_strength = 0.02;
        g.execute_physics_step_with_bypass(&p, false).expect("step");
        searched(&g);
        let before = g.get_node_positions().expect("positions");
        g.execute_physics_step_with_bypass(&p, false).expect("step");
        assert!(g.community_count_active > 1);
        assert_ne!(before, g.get_node_positions().expect("positions"));
    }

    /// With cohesion off a finished search is still taken over, and a graph without links has
    /// no groups.
    #[test]
    #[ignore = "needs CUDA device"]
    fn switching_cohesion_off_and_losing_the_links() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        cohesion_step(&mut g);
        let mut off = params();
        off.cluster_strength = 0.0;
        g.execute_physics_step_with_bypass(&off, true)
            .expect("step");
        assert!(!g.community_search.is_searching());
        assert!(g.community_count_active > 1);
        g.num_edges = 0;
        g.last_cohesion_refresh_iter = None;
        let mut on = params();
        on.cluster_strength = 0.02;
        g.execute_physics_step_with_bypass(&on, true).expect("step");
        assert_eq!(g.community_count_active, 0);
    }

    /// A layout at rest still takes the groups over, and switching cohesion off ends the wait.
    #[test]
    #[ignore = "needs CUDA device"]
    fn the_stability_check_does_not_keep_groups_out() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let mut p = params();
        let before = g.get_node_positions().expect("positions");
        g.execute_physics_step_with_bypass(&p, false).expect("step");
        let after = g.get_node_positions().expect("positions");
        assert_eq!(before, after, "at rest, the check skips the step");
        for strength in [0.02, 0.0] {
            p.cluster_strength = strength;
            g.set_community_detector("leiden", 1.0 + strength, 50);
            g.execute_physics_step_with_bypass(&p, false).expect("step");
            assert_eq!(g.community_search.is_searching(), strength > 0.0);
            searched(&g);
            g.execute_physics_step_with_bypass(&p, false).expect("step");
            assert!(!g.community_search.is_searching());
            assert_eq!(g.community_count_active > 1, strength > 0.0);
        }
    }

    /// Each detector setting alone detects again; pushing the same settings does not.
    #[test]
    #[ignore = "needs CUDA device"]
    fn each_detector_setting_detects_again() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let mut last = cohesion_step(&mut g);
        for (algorithm, resolution, iterations) in [
            ("louvain", 1.0, 50),
            ("louvain", 2.0, 50),
            ("louvain", 2.0, 7),
        ] {
            g.set_community_detector(algorithm, resolution, iterations);
            let now = cohesion_step(&mut g);
            assert!(now > last, "{algorithm} {resolution} {iterations}");
            g.set_community_detector(algorithm, resolution, iterations);
            assert_eq!(cohesion_step(&mut g), now, "the same settings again");
            last = now;
        }
        assert_eq!(g.last_communities.len(), N);
        g.set_community_detector("bogus", 99.0, 0);
        assert!(
            g.last_communities.is_empty(),
            "other settings start from nothing"
        );
        assert_eq!(g.clustering_algorithm, "leiden");
        assert_eq!(g.clustering_resolution, 10.0);
        assert_eq!(g.clustering_iterations, 1);
        g.set_community_detector("louvain", -5.0, 4_000_000_000);
        assert_eq!(g.clustering_resolution, 0.1);
        assert_eq!(g.clustering_iterations, 1000);
    }

    /// A different graph detects again, with the same counts or fewer nodes; the same graph
    /// uploaded again keeps its labels.
    #[test]
    #[ignore = "needs CUDA device"]
    fn a_changed_graph_is_detected_again() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let (ro, ci, w) = csr();
        let (x, y, z) = g.get_node_positions().expect("positions");
        let at = [&x[..N], &y[..N], &z[..N]];
        g.initialize_graph(&ro, &ci, &w, at, N, ci.len())
            .expect("same graph");
        let first = cohesion_step(&mut g);
        g.initialize_graph(&ro, &ci, &w, at, N, ci.len())
            .expect("unchanged");
        assert_eq!(cohesion_step(&mut g), first, "nothing changed");

        // Same counts, the node indices reversed.
        let (mut ro2, mut ci2) = (vec![0i32], Vec::new());
        for row in (0..N).rev() {
            for &t in &ci[ro[row] as usize..ro[row + 1] as usize] {
                ci2.push((N - 1) as i32 - t);
            }
            ro2.push(ci2.len() as i32);
        }
        g.initialize_graph(&ro2, &ci2, &w, at, N, ci2.len())
            .expect("relabelled");
        let relabelled = cohesion_step(&mut g);
        assert!(relabelled > first, "same counts, other graph");

        // One node fewer (a ring over the rest).
        let m = N - 1;
        let ro3: Vec<i32> = (0..=m as i32).map(|i| i * 2).collect();
        let ci3: Vec<i32> = (0..m)
            .flat_map(|i| [((i + 1) % m) as i32, ((i + m - 1) % m) as i32])
            .collect();
        g.initialize_graph(
            &ro3,
            &ci3,
            &vec![1.0; ci3.len()],
            [&x[..m], &y[..m], &z[..m]],
            m,
            ci3.len(),
        )
        .expect("a page removed");
        assert!(cohesion_step(&mut g) > relabelled, "a node removed");
    }

    /// New weights on the same links detect again: communities depend on them. The same weights
    /// uploaded again do not.
    #[test]
    #[ignore = "needs CUDA device"]
    fn changed_weights_are_detected_again() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let (ro, ci, mut w) = csr();
        g.upload_edges_csr(&ro, &ci, &w).expect("same weights");
        let first = cohesion_step(&mut g);
        g.upload_edges_csr(&ro, &ci, &w).expect("same weights");
        assert_eq!(cohesion_step(&mut g), first, "nothing changed");
        w[0] *= 2.0;
        g.upload_edges_csr(&ro, &ci, &w).expect("one new weight");
        assert!(cohesion_step(&mut g) > first);
    }

    /// An unchanged graph is not searched again, however long the layout runs. A search that failed
    /// is, after a while.
    #[test]
    #[ignore = "needs CUDA device"]
    fn only_a_failed_search_is_repeated() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        g.cohesion_refresh_interval = 3;
        let first = cohesion_step(&mut g);
        assert!(g.community_search_failed, "until labels arrive");
        for _ in 0..7 {
            assert_eq!(cohesion_step(&mut g), first);
            assert!(!g.community_search.is_searching());
        }
        let labels = g.community_count_active;
        g.last_cohesion_refresh_iter = Some(g.iteration);
        g.take_over(None).expect_err("a search that panicked");
        g.community_search_failed = true;
        let failed = g.iteration;
        assert_eq!(cohesion_step(&mut g), failed, "not at every step");
        assert_eq!(cohesion_step(&mut g), failed);
        assert_eq!(cohesion_step(&mut g), failed);
        assert_eq!(cohesion_step(&mut g), failed + 3);
        assert_eq!(g.community_count_active, labels, "the old groups stay");
        cohesion_step(&mut g);
        assert!(!g.community_search_failed, "that one succeeded");
    }

    /// One community has nothing to pull together: the groups of before must not go on pulling.
    #[test]
    #[ignore = "needs CUDA device"]
    fn a_single_community_replaces_the_old_groups() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        cohesion_step(&mut g);
        cohesion_step(&mut g);
        assert!(g.community_count_active > 1);
        let one = crate::utils::communities::Communities {
            labels: vec![0; N],
            sizes: vec![N as i32],
            modularity: 0.0,
            rounds: 1,
            converged: true,
        };
        g.take_over(Some(one)).expect("an answer");
        assert_eq!(g.community_count_active, 0);
    }

    /// K-means works in the buffer that holds the communities: the cohesion force never reads its
    /// labels, and gets the communities back.
    #[test]
    #[ignore = "needs CUDA device"]
    fn k_means_does_not_take_the_communities_place() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        cohesion_step(&mut g);
        cohesion_step(&mut g);
        let read = |g: &UnifiedGPUCompute| {
            let mut labels = vec![0i32; g.cluster_assignments.len()];
            g.cluster_assignments.copy_to(&mut labels).expect("labels");
            labels.truncate(N);
            labels
        };
        let communities = (g.community_count_active, read(&g));
        g.run_kmeans_clustering(3, 5, 0.01, 7).expect("k-means");
        assert_ne!(read(&g), communities.1);
        assert_eq!(g.community_count_active, 0, "no pull to k-means clusters");
        cohesion_step(&mut g);
        cohesion_step(&mut g);
        assert_eq!((g.community_count_active, read(&g)), communities);
    }

    /// Community cohesion pulls towards the mean position of each community, at the positions
    /// the step started from.
    #[test]
    #[ignore = "needs CUDA device"]
    fn cohesion_centres_are_the_community_means() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        cohesion_step(&mut g);
        let (x, y, z) = g.get_node_positions().expect("positions");
        let mut p = params();
        p.cluster_strength = 0.02;
        g.execute_physics_step_with_bypass(&p, true).expect("step");

        let k = g.community_count_active;
        assert!(k > 1, "{k} communities");
        let mut labels = vec![0i32; g.cluster_assignments.len()];
        g.cluster_assignments.copy_to(&mut labels).expect("labels");
        for (axis, buffer) in [
            (&x, &g.community_centroids_x),
            (&y, &g.community_centroids_y),
            (&z, &g.community_centroids_z),
        ] {
            let mut got = vec![0f32; buffer.len()];
            buffer.copy_to(&mut got).expect("centres");
            for c in 0..k {
                let members: Vec<f32> = (0..N)
                    .filter(|&i| labels[i] == c as i32)
                    .map(|i| axis[i])
                    .collect();
                let mean = members.iter().sum::<f32>() / members.len() as f32;
                assert!((got[c] - mean).abs() < 1e-2, "{c}: {} vs {mean}", got[c]);
            }
        }
    }

    /// Fingerprint of 40 steps on this graph before S4a, with community detection never run
    /// (captured on `main` a47379053, GPU 1). Uniform repulsion must reproduce it exactly.
    const GOLDEN_UNIFORM_40_STEPS: u64 = 0x664b_cba8_8bfb_8671;

    #[test]
    fn the_control_run_is_deterministic() {
        let (_ctx, ptx) = gpu_or_skip!();
        let (a, b) = (run(&ptx, false), run(&ptx, false));
        assert_eq!(a, b, "two identical runs must be bit-identical");
        assert!(
            a[0].iter().any(|&w| w != 0),
            "the layout must have produced positions"
        );
    }

    /// (a) Uniform repulsion: no community-detection writer may change subsequent positions.
    #[test]
    fn community_detection_does_not_change_uniform_repulsion() {
        let (_ctx, ptx) = gpu_or_skip!();
        let control = run(&ptx, false);
        assert_eq!(
            control,
            run(&ptx, true),
            "label propagation changed the layout under uniform repulsion"
        );
    }

    /// (b) Uniform repulsion over 40 steps reproduces the pre-change behaviour bit for bit.
    #[test]
    fn uniform_repulsion_matches_the_pre_change_golden() {
        let (_ctx, ptx) = gpu_or_skip!();
        let p = run(&ptx, false);
        let all: Vec<u32> = p.iter().flatten().copied().collect();
        println!("GOLDEN_FINGERPRINT {:#018x}", fnv(&all));
        assert_eq!(fnv(&all), GOLDEN_UNIFORM_40_STEPS);
    }

    fn read_repulsion(g: &UnifiedGPUCompute) -> Vec<f32> {
        let mut v = vec![0f32; g.repulsion_strength.len()];
        g.repulsion_strength.copy_to(&mut v).expect("repulsion");
        v.truncate(N);
        v
    }

    /// (c) Strength mode puts `s_i - 1` on the device, where the kernel's `+ 1` gives
    /// `s_i = 1 + Σ w`; the uniform buffer is all zeros.
    #[test]
    fn strength_buffer_holds_node_strength_minus_one() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        assert!(
            read_repulsion(&g).iter().all(|&b| b == 0.0),
            "uniform is all zeros"
        );
        g.upload_repulsion(RepulsionMode::Strength)
            .expect("strength");
        let (ro, _, w) = csr();
        let got = read_repulsion(&g);
        for i in 0..N {
            let want: f32 = w[ro[i] as usize..ro[i + 1] as usize].iter().sum();
            assert!(
                (got[i] - want).abs() <= 1e-5 * want.max(1.0),
                "node {i}: {} vs {want}",
                got[i]
            );
            assert!(got[i] + 1.0 >= 1.0, "s_i >= 1");
        }
        assert!(got.iter().any(|&b| b > 1.0), "weights must matter");
    }

    /// Strength follows the weights it matches: a CSR re-upload under strength mode rewrites
    /// the buffer in the same call, and under uniform mode leaves it zero.
    #[test]
    fn a_weight_upload_keeps_strength_matched() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let (ro, ci, w) = csr();
        let doubled: Vec<f32> = w.iter().map(|x| x * 2.0).collect();
        g.upload_edges_csr(&ro, &ci, &doubled).expect("csr");
        assert!(
            read_repulsion(&g).iter().all(|&b| b == 0.0),
            "uniform stays zero"
        );
        g.upload_repulsion(RepulsionMode::Strength)
            .expect("strength");
        let before = read_repulsion(&g);
        g.upload_edges_csr(&ro, &ci, &w).expect("csr");
        let after = read_repulsion(&g);
        for i in 0..N {
            assert!(
                (before[i] - 2.0 * after[i]).abs() <= 1e-4 * before[i].max(1.0),
                "node {i}"
            );
        }
    }

    /// Weights that cannot give a valid strength are refused and the buffer is left alone.
    #[test]
    fn invalid_weights_refuse_strength_and_leave_the_buffer() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        let (ro, ci, mut w) = csr();
        w[0] = f32::NAN;
        g.upload_edges_csr(&ro, &ci, &w)
            .expect("uniform accepts any weights");
        assert!(g.upload_repulsion(RepulsionMode::Strength).is_err());
        assert!(read_repulsion(&g).iter().all(|&b| b == 0.0));
        assert_eq!(g.repulsion_mode, RepulsionMode::Uniform);
    }

    /// (d) Switching modes writes the repulsion buffer and nothing else: positions and
    /// velocities are bit-identical across the switch, in both directions.
    #[test]
    fn switching_modes_leaves_positions_and_velocities_untouched() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        step_and_read(&mut g, 20);
        let snap = |g: &mut UnifiedGPUCompute| {
            let (px, py, pz) = g.get_node_positions().expect("positions");
            let (vx, vy, vz) = g.get_node_velocities().expect("velocities");
            (
                [bits(&px), bits(&py), bits(&pz)],
                [bits(&vx), bits(&vy), bits(&vz)],
            )
        };
        let before = snap(&mut g);
        assert!(
            before
                .1
                .iter()
                .any(|v| v.iter().any(|&b| f32::from_bits(b) != 0.0)),
            "the layout must have run: zero velocities would make a pass vacuous"
        );
        for mode in [RepulsionMode::Strength, RepulsionMode::Uniform] {
            g.upload_repulsion(mode).expect("switch");
            assert_eq!(before, snap(&mut g), "switch to {mode:?}");
        }
    }

    /// The setting, not a buffer's history, decides repulsion: strength mode changes the
    /// layout, and uniform returns to the uniform golden.
    #[test]
    fn strength_mode_changes_the_layout_and_uniform_matches_the_golden_after_it() {
        let (_ctx, ptx) = gpu_or_skip!();
        let (mut a, mut b) = (live_engine(&ptx), live_engine(&ptx));
        b.upload_repulsion(RepulsionMode::Strength)
            .expect("strength");
        assert_ne!(step_and_read(&mut a, 40), step_and_read(&mut b, 40));
        let mut c = live_engine(&ptx);
        c.upload_repulsion(RepulsionMode::Strength)
            .expect("strength");
        c.upload_repulsion(RepulsionMode::Uniform).expect("uniform");
        let p = step_and_read(&mut c, 40);
        let all: Vec<u32> = p.iter().flatten().copied().collect();
        assert_eq!(fnv(&all), GOLDEN_UNIFORM_40_STEPS);
    }

    /// Under live strength mode a CSR the strength cannot be derived from is refused before
    /// anything is written, so attraction and repulsion never see different weights.
    #[test]
    fn strength_mode_refuses_unusable_weights_before_writing_any_buffer() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        g.upload_repulsion(RepulsionMode::Strength)
            .expect("strength");
        let read = |g: &UnifiedGPUCompute| {
            let mut w = vec![0f32; g.edge_weights.len()];
            g.edge_weights.copy_to(&mut w).expect("weights");
            (bits(&w), bits(&read_repulsion(g)))
        };
        let before = read(&g);
        let (ro, ci, mut w) = csr();
        w[3] = f32::NAN;
        assert!(g.upload_edges_csr(&ro, &ci, &w).is_err());
        assert_eq!(before, read(&g), "nothing on the device changed");
    }

    /// A graph change discards the repulsion buffer's state like the other node-indexed state:
    /// until the weighting path fills it again the kernel runs classic repulsion, never stale.
    #[test]
    fn a_graph_change_discards_the_repulsion_state() {
        let (_ctx, ptx) = gpu_or_skip!();
        let mut g = live_engine(&ptx);
        assert!(g.repulsion_uploaded);
        g.resize_buffers(N, g.num_edges).expect("resize");
        assert!(!g.repulsion_uploaded);
    }
}

/// What the engine reads back is what the kernels wrote, and a step that failed changes nothing.
#[cfg(test)]
mod step_truth_tests {
    use super::*;
    use cust::error::CudaError;

    /// The answer to a failed query is the failure, not "done".
    #[test]
    fn a_failed_query_fails_the_wait() {
        let got = wait_until_ready(|| Err(CudaError::IllegalAddress), GPU_WAIT_LIMIT);
        assert!(got.is_err(), "a CUDA error was taken for finished work");
    }

    #[test]
    fn work_that_never_ends_is_given_up() {
        let got = wait_until_ready(|| Ok(EventStatus::NotReady), Duration::from_millis(5));
        assert!(got.is_err());
    }

    /// Waiting leaves the processor to others: about one query per sleep, after a short start.
    #[test]
    fn a_long_wait_does_not_spin() {
        let (start, mut queries) = (Instant::now(), 0u32);
        wait_until_ready(
            || {
                queries += 1;
                Ok(if start.elapsed() < Duration::from_millis(40) {
                    EventStatus::NotReady
                } else {
                    EventStatus::Ready
                })
            },
            GPU_WAIT_LIMIT,
        )
        .expect("ready");
        assert!(queries < 1000, "{queries} queries in 40 ms");
    }
}

/// The same on the card. The step stream is held up by a sleeping host function, so a copy that
/// does not wait for the stream always comes too early, not only now and then.
#[cfg(test)]
mod step_truth_gpu_tests {
    use super::*;
    use crate::models::simulation_params::FeatureFlags;
    use cust::error::CudaError;

    /// 12 blocks of 256: halving gives 6, 3, 1 and loses a slot at 3.
    const N: usize = 3000;

    fn engine() -> Option<(cust::context::Context, UnifiedGPUCompute)> {
        let ctx = visionclaw_gpu::test_device::context("step_truth_gpu_tests")?;
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let mut g = UnifiedGPUCompute::new(N, N, &ptx).expect("engine");
        let at =
            |k: usize| -> Vec<f32> { (0..N).map(|i| ((i * k) % 1009) as f32 - 504.0).collect() };
        g.upload_positions(&at(7), &at(11), &at(13))
            .expect("positions");
        let offsets: Vec<i32> = (0..=N as i32).collect();
        let cols: Vec<i32> = (0..N as i32).map(|i| (i + 1) % N as i32).collect();
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N])
            .expect("edges");
        cust::context::CurrentContext::synchronize().expect("sync");
        Some((ctx, g))
    }

    /// No force at all, and no stability check.
    fn quiet() -> SimParams {
        let mut p = SimParams::new();
        p.feature_flags = 0;
        p.stability_threshold = 0.0;
        p.center_gravity_k = 0.0;
        p.gravity = 0.0;
        p.cluster_strength = 0.0;
        p.temperature = 0.0;
        p.viewport_bounds = 0.0;
        p
    }

    fn hold_up(g: &UnifiedGPUCompute) {
        g.stream
            .add_callback(Box::new(|| std::thread::sleep(Duration::from_millis(200))))
            .expect("host function");
    }

    fn read(buf: &DeviceBuffer<f32>) -> Vec<f32> {
        cust::context::CurrentContext::synchronize().expect("sync");
        let mut v = vec![0f32; buf.len()];
        buf.copy_to(&mut v).expect("read");
        v.truncate(N);
        v
    }

    fn quiet_with_repel(repel_k: f32) -> SimParams {
        let mut p = quiet();
        p.repel_k = repel_k;
        p
    }

    #[test]
    #[ignore = "needs CUDA device"]
    fn a_step_whose_wait_fails_changes_nothing() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        let before = (
            g.iteration,
            g.pos_in_x.as_device_ptr(),
            g.vel_in_x.as_device_ptr(),
        );
        let got = g.finish_step(|| Err(CudaError::IllegalAddress));
        let after = (
            g.iteration,
            g.pos_in_x.as_device_ptr(),
            g.vel_in_x.as_device_ptr(),
        );
        assert!(got.is_err(), "the step reported success");
        assert_eq!(before, after, "the buffers were swapped");
    }

    #[test]
    #[ignore = "needs CUDA device"]
    fn the_scene_box_is_read_after_its_kernel() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        // Once before: loading a kernel for its first launch waits for the card by itself.
        g.reduce_scene_aabb().expect("box");
        let one = vec![7.0; N];
        g.upload_positions(&one, &one, &one).expect("positions");
        hold_up(&g);
        let scene = g.reduce_scene_aabb().expect("box");
        assert_eq!(
            (scene.min, scene.max),
            ([7.0; 3], [7.0; 3]),
            "the box of the positions before"
        );
    }

    #[test]
    #[ignore = "needs CUDA device"]
    fn the_stability_answer_is_read_after_its_kernel() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        let mut p = quiet();
        p.stability_threshold = 0.1;
        // Once before, as above.
        g.system_at_rest(&p).expect("check");
        hold_up(&g);
        let at_rest = g.system_at_rest(&p).expect("check");
        assert!(
            at_rest,
            "no node moves, but the check was read as not at rest"
        );
    }

    #[test]
    #[ignore = "needs CUDA device"]
    fn positions_are_read_after_the_work_that_writes_them() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        hold_up(&g);
        // SAFETY: a memset over a whole live allocation, ordered on the step stream.
        unsafe { g.pos_in_x.set_32_async(0, &g.stream).expect("memset") };
        let (x, _, _) = g.get_node_positions().expect("positions");
        assert!(x.iter().all(|&v| v == 0.0), "read before the write");
    }

    /// A step that was given up can still be running when the next one starts, and must keep the
    /// parameters it was started with.
    #[test]
    #[ignore = "needs CUDA device"]
    fn new_parameters_do_not_reach_work_already_queued() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        let mut old = quiet();
        old.feature_flags = FeatureFlags::ENABLE_REPULSION;
        old.repel_k = 100.0;
        old.repulsion_cutoff = 400.0;
        let queue = |g: &UnifiedGPUCompute| {
            let kernel = g
                ._module
                .get_function("repulsion_all_pairs_kernel")
                .unwrap();
            let stream = &g.stream;
            // SAFETY: every buffer holds N elements; the three optional inputs are null.
            unsafe {
                launch!(kernel<<<(N as u32).div_ceil(256), 256, 0, stream>>>(
                    g.degree_weight.as_device_ptr(),
                    g.spring_scale.as_device_ptr(),
                    g.node_rank.as_device_ptr(),
                    g.repulsion_out_x.as_device_ptr(),
                    g.repulsion_out_y.as_device_ptr(),
                    g.repulsion_out_z.as_device_ptr(),
                    N as i32,
                    DevicePointer::<i32>::null(),
                    DevicePointer::<f32>::null(),
                    DevicePointer::<i32>::null(),
                    0i32
                ))
                .expect("launch");
            }
        };
        // Three buffers no quiet step writes stand in for the positions, so that only the
        // parameters differ between the two launches.
        let spread: Vec<f32> = (0..g.degree_weight.len()).map(|i| i as f32).collect();
        g.degree_weight.copy_from(&spread).expect("x");
        g.spring_scale.copy_from(&spread).expect("y");
        g.node_rank.copy_from(&spread).expect("z");
        g.execute(old).expect("step");
        queue(&g);
        let want = read(&g.repulsion_out_x);
        assert!(want.iter().any(|&v| v != 0.0));

        hold_up(&g);
        queue(&g);
        g.execute(quiet_with_repel(0.0)).expect("step");
        assert_eq!(read(&g.repulsion_out_x), want);
    }

    /// Run it with other values of VISIONCLAW_BLOCK_SIZE too.
    #[test]
    #[ignore = "needs CUDA device"]
    fn the_energy_of_every_node_is_counted() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        // Whole numbers, so that the sum is exact in any order.
        let v: Vec<f32> = (0..g.vel_in_x.len())
            .map(|i| (2 * (i % 7)) as f32)
            .collect();
        g.vel_in_x.copy_from(&v).expect("velocities");
        let unit = vec![1.0; g.mass.len()];
        g.mass.copy_from(&unit).expect("mass");
        let mut p = quiet();
        p.stability_threshold = 0.1;
        p.min_velocity_threshold = 0.5;
        g.system_at_rest(&p).expect("check");
        let want: f32 = v[..N].iter().map(|v| 0.5 * v * v).sum();
        cust::context::CurrentContext::synchronize().expect("sync");
        let mut got = [0f32];
        g.system_kinetic_energy.copy_to(&mut got).expect("energy");
        assert_eq!(got[0], want);
    }

    /// "Center Gravity" is a pull toward the origin. With it switched off nothing may push out.
    #[test]
    #[ignore = "needs CUDA device"]
    fn without_centring_no_node_is_pushed_outward() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        // Isolated, lightly linked, and a hub.
        let weight: Vec<f32> = (0..N).map(|i| [0.0, 0.5, 2.0][i % 3]).collect();
        g.upload_degree_weights(&weight).expect("weights");
        let (x, _, _) = g.get_node_positions().expect("positions");
        let mut p = quiet();
        p.center_gravity_k = 0.5;
        g.execute(p).expect("step");
        let off = read(&g.force_x);
        let pushed = off.iter().filter(|f| **f != 0.0).count();
        assert_eq!(
            pushed, 0,
            "{pushed} of {N} nodes are pushed with centring off"
        );

        // Switched on, each linked node is pulled by its own weight.
        g.upload_positions(&x, &x, &x).expect("positions");
        p.feature_flags = FeatureFlags::ENABLE_CENTERING;
        g.execute(p).expect("step");
        for (i, f) in read(&g.force_x)
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 3 != 0)
        {
            let want = -x[i] * 0.5 * weight[i];
            assert!(
                (f - want).abs() < 1e-3 * want.abs().max(1.0),
                "{i}: {f}, not {want}"
            );
        }
    }
}
