//! # Unified GPU Compute Module with Asynchronous Transfer Support
//!
//! This module provides a high-performance CUDA-based GPU compute engine with advanced
//! asynchronous memory transfer capabilities for physics simulations and graph processing.
//!
//! ## Key Features
//!
//! ### Asynchronous GPU-to-CPU Transfers
//! - **Double-buffered transfers**: Ping-pong buffers eliminate blocking operations
//! - **Continuous data flow**: Always have fresh data available without waiting
//! - **Performance boost**: 2.8-4.4x faster than synchronous transfers in high-frequency scenarios
//!
//! ### Advanced Physics Simulation
//! - Force-directed graph layout with spatial optimization
//! - Constraint-based physics with variable damping
//! - GPU stability gating to skip unnecessary computations
//!
//! ### GPU Memory Management
//! - Dynamic buffer resizing based on node count
//! - Efficient spatial grid acceleration structures
//! - Memory usage tracking and optimization
//!
//! ## Safety Documentation for Unsafe Blocks
//!
//! This module contains multiple `unsafe` blocks, primarily for CUDA kernel launches and
//! FFI calls. All unsafe blocks in this module follow these safety invariants:
//!
//! ### Kernel Launch Safety (via `launch!` macro)
//! All CUDA kernel launches are safe when these invariants hold:
//! 1. **Valid Module**: The kernel function is loaded from a valid PTX module
//! 2. **Valid Buffers**: All `DeviceBuffer` arguments are valid allocations with sufficient capacity
//! 3. **Bounds Check**: `num_nodes <= allocated_nodes` is verified before kernel launches
//! 4. **Grid/Block Size**: Launch configuration uses valid grid and block dimensions
//! 5. **Stream Validity**: The CUDA stream is valid and not destroyed
//! 6. **Type Safety**: All arguments match the kernel's expected types (enforced by DeviceCopy trait)
//!
//! ### FFI Call Safety (thrust_sort_key_value, etc.)
//! External CUDA library calls are safe when:
//! 1. All device pointers are valid CUDA allocations
//! 2. Buffer sizes are sufficient for the requested operation
//! 3. The stream handle is valid or null (for default stream)
//!
//! ### DeviceCopy Trait Implementations
//! Types implementing DeviceCopy are safe for GPU memory operations because:
//! 1. They are repr(C) with stable memory layout
//! 2. They contain no pointers, references, or non-Send types
//! 3. Arbitrary bit patterns represent valid (if potentially meaningless) values
//!
// Submodules
mod buffers;
mod clustering;
mod community;
pub(crate) mod constraint_index;
mod construction;
mod execution;
mod hold_overlay;
#[cfg(test)]
mod lifecycle_gpu_tests;

/// Held-only gain on the elastic overlay (ADR-2169 amendment, owner 2026-11-01: "we need a big
/// effect"). While a node is held, `spring_k` and `max_force` are both multiplied by this, so the
/// overlay's pull is `GAIN` times stronger and its saturation point (`max_force / spring_k`
/// units of stretch) does not move. Nothing stored changes; the multiplier is not applied
/// outside a hold.
pub const HOLD_SPRING_GAIN: f32 = 20.0;
mod leiden;
mod memory;
mod metrics;
pub mod semantic;
pub mod sssp;
mod types;

// Re-export all public types from types module
pub use types::{
    curandState, ComputeMode, GPUPerformanceMetrics, GpuCommunityOutput, GpuKMeansMetricsOutput,
    GpuKMeansOutput,
};

// Re-export the main struct from construction
pub use construction::UnifiedGPUCompute;

// ADR-098 D3: the specialized `ontology_constraints.cu` dispatch path (and its
// GpuOntologyNode / GpuOntologyConstraint / CONSTRAINT_* types) is retired.
// Ontology constraints flow through the generic live force_pass_kernel loop.

// Re-export SimParams (it was `pub use` in the original file)
pub use crate::models::simulation_params::SimParams;
