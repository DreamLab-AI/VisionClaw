//! GPU computation modules for visual analytics and high-performance graph processing
//!
//! All GPU modules now include comprehensive safety measures, bounds checking,
//! and error handling by default.

// Canonical GPU type definitions (AUTHORITATIVE)
pub mod types;

// Phase 5 (ADR-01 D1): consolidated per-node GPU buffer ownership.
// REMOVED (ADR-2055): `buffers` (`PhysicsGpuBuffers`, ADR-01 D1/D3) was gated behind the
// `physics-v2` feature, which is retired. Its own header recorded that the legacy
// `UnifiedGPUCompute` (`src/utils/unified_gpu_compute/construction.rs`) "still owns the
// production path", so the module never ran in a shipped build. The ADR-01 acceptance
// tests that exercised it (`tests/physics_actor_test.rs`) were removed with it.
// UnifiedGPUCompute remains the sole owner of per-node GPU buffers.

// Primary safe implementations (formerly safe_*)
pub mod semantic_forces;
pub mod visual_analytics;

// REMOVED: hybrid_sssp module - contained only stub implementations, archived to archive/legacy_code_2025_11_03/

// Canonical type exports (AUTHORITATIVE SOURCE)
pub use types::{BinaryNodeData, RenderData};

// Primary exports (safe by default)
// REMOVED (ADR-2054): TSNode, TSEdge, VisualAnalyticsGPU, VisualAnalyticsEngine — dead code,
// never instantiated outside their own module. Vec4/IsolationLayer/VisualAnalyticsParams/
// VisualAnalyticsBuilder/PerformanceMetrics kept (live external consumers).
pub use visual_analytics::{
    IsolationLayer, PerformanceMetrics, Vec4, VisualAnalyticsBuilder, VisualAnalyticsParams,
};

// REMOVED: StreamingPipeline module - dead code, never instantiated outside its own module
// (ADR-2054). Types removed: StreamingPipeline, ClientConnection, ClientLOD, ClientStats,
// CompressedEdge, DeltaCompressor, FrameBuffer, PipelineStats, SimplifiedNode, StreamMessage.

// REMOVED: Hybrid SSSP exports - module contained only stub implementations

// Semantic metadata derivation (the forces themselves run on the GPU from the central settings)
pub use semantic_forces::SemanticForcesEngine;
