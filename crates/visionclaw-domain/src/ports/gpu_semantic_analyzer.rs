//! The result of a shortest-path query, shared by the graph and analytics actors.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Paths from one source node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathfindingResult {
    pub source_node: u32,
    pub distances: HashMap<u32, f32>,
    pub paths: HashMap<u32, Vec<u32>>,
    pub computation_time_ms: f32,
}
