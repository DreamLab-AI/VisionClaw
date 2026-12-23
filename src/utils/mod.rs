// REMOVED: advanced_gpu_compute module - functionality moved to unified_gpu_compute
// REMOVED: gpu_compute module - legacy implementation replaced by unified_gpu_compute
pub mod actor_timeout;
pub mod advanced_logging;
pub mod agent_key;
pub mod audio_processor;
pub mod auth;
pub mod binary_protocol;
pub mod cache;
pub mod client_message_extractor;
pub mod cuda_error_handling;
pub mod edge_data;
pub mod gpu_diagnostics;
pub mod gpu_safety;
pub mod handler_commons;
pub mod response_macros;
// pub mod hybrid_fault_tolerance;
// pub mod hybrid_performance_optimizer;
pub mod json;
// REMOVED: pub mod logging; - Superseded by advanced_logging, archived to archive/legacy_code_2025_11_03/
// Re-export advanced_logging as 'logging' for backwards compatibility
pub mod logging {
    pub use super::advanced_logging::is_debug_enabled;
}
pub mod mcp_client_utils; // Consolidated MCP client utilities (Phase 2, Task 2.6)
pub mod mcp_connection; // Legacy wrapper - to be migrated to mcp_client_utils
pub mod mcp_tcp_client; // Legacy wrapper - to be migrated to mcp_client_utils
pub mod memory_bounds;
pub mod network;
// ADR-090: PTX loader canonical at visionclaw_gpu::ptx_loader. The `ptx`
// alias is preserved so existing `crate::utils::ptx::*` paths in tests
// and downstream crates continue to resolve.
pub use visionclaw_gpu::ptx_loader as ptx;
// The loader refuses force kernels whose `c_params` is not this size, so it must be the size of the
// settings block the server really sends (ADR-2028).
const _: () = assert!(
    std::mem::size_of::<crate::models::simulation_params::SimParams>() == ptx::SIM_PARAMS_BYTES
);
pub mod nip98; // NIP-98 HTTP authentication for Solid Server integration
pub mod public_origin;
pub mod result_helpers;
pub mod socket_flow_constants;
pub mod socket_flow_messages;
pub mod sole_process;
pub mod standard_websocket_messages;
pub mod time;
pub mod unified_gpu_compute;
pub mod validation;
pub mod websocket_heartbeat;
// REMOVED: result_mappers module - no longer exists
