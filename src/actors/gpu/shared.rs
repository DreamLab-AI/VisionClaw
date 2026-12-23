//! Shared data structures and utilities for GPU actors

use super::cuda_stream_wrapper::SafeCudaStream;
use actix::Addr;
use cudarc::driver::CudaDevice;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

use crate::models::simulation_params::SimulationParams;
use visionclaw_domain::models::constraints::Constraint;

// Public re-exports for GPU compute types
pub use crate::utils::unified_gpu_compute::{SimParams, UnifiedGPUCompute};

// Import the child actors for address storage
// use super::{GPUResourceActor, ForceComputeActor, ClusteringActor,
//            AnomalyDetectionActor, ConstraintActor};

#[derive(Debug, Clone)]
pub struct GPUResourceMetrics {
    pub kernel_launch_count: u64,
    pub total_wait_time_ms: u64,
    pub average_utilization_percent: f32,
    pub concurrent_access_attempts: u64,
    pub batched_operations_count: u64,
    pub last_operation_timestamp: Option<Instant>,
}

impl Default for GPUResourceMetrics {
    fn default() -> Self {
        Self {
            kernel_launch_count: 0,
            total_wait_time_ms: 0,
            average_utilization_percent: 0.0,
            concurrent_access_attempts: 0,
            batched_operations_count: 0,
            last_operation_timestamp: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GPUOperationBatch {
    pub operations: Vec<GPUOperation>,
    pub priority: GPUOperationPriority,
    pub batch_size_limit: usize,
    pub flush_timeout_ms: u64,
    pub created_at: Instant,
}

#[derive(Debug, Clone)]
pub enum GPUOperation {
    ForceComputation,
    PositionUpdate,
    VelocityUpdate,
    Clustering,
    AnomalyDetection,
    OntologyConstraints,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum GPUOperationPriority {
    Low = 0,
    Normal = 1,
    High = 2,
    Critical = 3,
}

impl GPUOperationBatch {
    pub fn new(priority: GPUOperationPriority) -> Self {
        Self {
            operations: Vec::new(),
            priority,
            batch_size_limit: 10,
            flush_timeout_ms: 16,
            created_at: Instant::now(),
        }
    }

    pub fn should_flush(&self) -> bool {
        self.operations.len() >= self.batch_size_limit
            || self.created_at.elapsed().as_millis() >= self.flush_timeout_ms as u128
    }

    pub fn add_operation(&mut self, operation: GPUOperation) {
        self.operations.push(operation);
    }
}

/// Shared GPU context for all GPU actors
/// # Thread Safety Architecture
/// This struct uses `std::sync::Mutex` (not `tokio::sync::Mutex`) for GPU resources because:
/// 1. GPU operations are inherently blocking (they wait for GPU kernels to complete)
/// 2. CUDA streams and compute kernels are not async-aware
/// 3. Holding a `tokio::sync::Mutex` across `.await` points would be incorrect
///
/// To prevent Tokio worker thread starvation, callers MUST wrap blocking GPU operations
/// in `tokio::task::spawn_blocking()`. This moves the blocking work to a dedicated thread pool
/// while keeping async executor threads responsive.
/// ## Correct Usage Pattern
/// ```ignore
/// let unified_compute_arc = shared_context.unified_compute.clone();
/// let result = tokio::task::spawn_blocking(move || {
///     let mut guard = unified_compute_arc.lock().unwrap();
///     guard.execute_physics_step(&params)
/// }).await;
/// ```
/// ## Incorrect Usage (causes thread starvation)
/// ```ignore
/// // DON'T do this in async handlers!
/// let guard = shared_context.unified_compute.lock().unwrap();
/// guard.execute_physics_step(&params);
/// ```
/// For non-critical operations that can be skipped if the GPU is busy,
/// use `try_lock()` instead to avoid blocking entirely.
// Note: SafeCudaStream provides thread safety guarantees
pub struct SharedGPUContext {
    pub device: Arc<CudaDevice>,
    /// CUDA stream for GPU operations. Use spawn_blocking() for access in async contexts.
    pub stream: Arc<std::sync::Mutex<SafeCudaStream>>,
    /// Unified GPU compute engine. Use spawn_blocking() for access in async contexts.
    pub unified_compute: Arc<std::sync::Mutex<UnifiedGPUCompute>>,

    pub gpu_access_lock: Arc<RwLock<()>>,
    pub resource_metrics: Arc<Mutex<GPUResourceMetrics>>,
    pub operation_batch: Arc<Mutex<Vec<GPUOperation>>>,
    pub batch_timeout: Duration,
}

/// Type alias for SharedGPUContext for backwards compatibility
pub type GPUContext = SharedGPUContext;

#[derive(Debug, Clone)]
pub struct GPUState {
    pub num_nodes: u32,
    pub num_edges: u32,
    pub node_indices: HashMap<u32, usize>,
    pub simulation_params: SimulationParams,
    pub unified_params: SimParams,
    pub constraints: Vec<Constraint>,
    pub iteration_count: u32,
    pub gpu_failure_count: u32,
    pub is_initialized: bool,

    pub graph_structure_hash: u64,
    pub positions_hash: u64,
    pub csr_structure_uploaded: bool,

    pub active_operations: Vec<GPUOperation>,
    pub last_sync_timestamp: Option<Instant>,
    pub gpu_utilization_history: Vec<f32>,
    pub operation_queue_depth: usize,
    pub average_kernel_time_ms: f32,
    pub peak_memory_usage_bytes: usize,
    pub concurrent_access_count: u32,
}

impl Default for GPUState {
    fn default() -> Self {
        Self {
            num_nodes: 0,
            num_edges: 0,
            node_indices: HashMap::new(),
            simulation_params: SimulationParams::default(),
            unified_params: SimParams::default(),
            constraints: Vec::new(),
            iteration_count: 0,
            gpu_failure_count: 0,
            is_initialized: false,
            graph_structure_hash: 0,
            positions_hash: 0,
            csr_structure_uploaded: false,

            active_operations: Vec::new(),
            last_sync_timestamp: None,
            gpu_utilization_history: Vec::with_capacity(60),
            operation_queue_depth: 0,
            average_kernel_time_ms: 0.0,
            peak_memory_usage_bytes: 0,
            concurrent_access_count: 0,
        }
    }
}

impl SharedGPUContext {
    pub async fn acquire_gpu_access_qos(
        &self,
        operation: GPUOperation,
        priority: GPUOperationPriority,
    ) -> Result<(), String> {
        let start_time = Instant::now();

        {
            let mut metrics = self
                .resource_metrics
                .lock()
                .map_err(|e| format!("Failed to lock metrics: {}", e))?;
            metrics.concurrent_access_attempts += 1;
        }

        if matches!(priority, GPUOperationPriority::Critical) {
            let _guard = self.gpu_access_lock.write().await;
            drop(_guard);
        } else {
            let _guard = self.gpu_access_lock.read().await;
            drop(_guard);
        }

        let should_batch = self.should_batch_operation(&operation);
        if should_batch {
            self.add_to_batch(operation.clone())?;
            return Ok(());
        }

        let wait_time = start_time.elapsed();
        {
            let mut metrics = self
                .resource_metrics
                .lock()
                .map_err(|e| format!("Failed to lock metrics: {}", e))?;
            metrics.total_wait_time_ms += wait_time.as_millis() as u64;
            metrics.kernel_launch_count += 1;
            metrics.last_operation_timestamp = Some(Instant::now());
        }

        Ok(())
    }

    fn should_batch_operation(&self, operation: &GPUOperation) -> bool {
        match operation {
            GPUOperation::ForceComputation => false,
            GPUOperation::PositionUpdate | GPUOperation::VelocityUpdate => true,
            GPUOperation::Clustering | GPUOperation::AnomalyDetection => false,
            GPUOperation::OntologyConstraints => false,
        }
    }

    fn add_to_batch(&self, operation: GPUOperation) -> Result<(), String> {
        let mut batch = self
            .operation_batch
            .lock()
            .map_err(|e| format!("Failed to lock batch: {}", e))?;
        batch.push(operation);

        if let Ok(mut metrics) = self.resource_metrics.lock() {
            metrics.batched_operations_count += 1;
        }

        Ok(())
    }

    pub fn try_flush_batch(&self) -> Result<Vec<GPUOperation>, String> {
        let mut batch = self
            .operation_batch
            .lock()
            .map_err(|e| format!("Failed to lock batch: {}", e))?;

        if !batch.is_empty() {
            let operations = batch.clone();
            batch.clear();
            Ok(operations)
        } else {
            Ok(Vec::new())
        }
    }

    pub fn update_utilization(&self, utilization_percent: f32) -> Result<(), String> {
        let mut metrics = self
            .resource_metrics
            .lock()
            .map_err(|e| format!("Failed to lock metrics: {}", e))?;

        if metrics.average_utilization_percent == 0.0 {
            metrics.average_utilization_percent = utilization_percent;
        } else {
            metrics.average_utilization_percent =
                metrics.average_utilization_percent * 0.9 + utilization_percent * 0.1;
        }

        Ok(())
    }

    pub async fn acquire_gpu_access(&self) -> Result<tokio::sync::RwLockReadGuard<'_, ()>, String> {
        let start_time = Instant::now();
        let guard = self.gpu_access_lock.read().await;

        if let Ok(mut metrics) = self.resource_metrics.lock() {
            metrics.total_wait_time_ms += start_time.elapsed().as_millis() as u64;
        }

        Ok(guard)
    }

    pub async fn batch_operations(&self) -> Result<Vec<GPUOperation>, String> {
        let start_time = Instant::now();

        tokio::time::sleep(self.batch_timeout).await;

        let operations = self.try_flush_batch()?;

        if !operations.is_empty() {
            let _guard = self.gpu_access_lock.read().await;

            if let Ok(mut metrics) = self.resource_metrics.lock() {
                metrics.kernel_launch_count += 1;
                metrics.total_wait_time_ms += start_time.elapsed().as_millis() as u64;
                metrics.last_operation_timestamp = Some(Instant::now());
            }
        }

        Ok(operations)
    }

    pub async fn acquire_exclusive_access(
        &self,
    ) -> Result<tokio::sync::RwLockWriteGuard<'_, ()>, String> {
        let start_time = Instant::now();

        let guard = self.gpu_access_lock.write().await;

        if let Ok(mut metrics) = self.resource_metrics.lock() {
            metrics.total_wait_time_ms += start_time.elapsed().as_millis() as u64;
            metrics.concurrent_access_attempts += 1;
        }

        Ok(guard)
    }
}

impl GPUState {
    pub fn start_operation(&mut self, operation: GPUOperation) {
        self.active_operations.push(operation);
        self.concurrent_access_count += 1;
        self.last_sync_timestamp = Some(Instant::now());
    }

    pub fn complete_operation(&mut self, operation: &GPUOperation) {
        self.active_operations.retain(|op| {
            !matches!(
                (op, operation),
                (
                    GPUOperation::ForceComputation,
                    GPUOperation::ForceComputation
                ) | (GPUOperation::PositionUpdate, GPUOperation::PositionUpdate)
                    | (GPUOperation::VelocityUpdate, GPUOperation::VelocityUpdate)
                    | (GPUOperation::Clustering, GPUOperation::Clustering)
                    | (
                        GPUOperation::AnomalyDetection,
                        GPUOperation::AnomalyDetection
                    )
                    | (
                        GPUOperation::OntologyConstraints,
                        GPUOperation::OntologyConstraints
                    )
            )
        });
        if self.concurrent_access_count > 0 {
            self.concurrent_access_count -= 1;
        }
    }

    pub fn record_utilization(&mut self, utilization_percent: f32) {
        self.gpu_utilization_history.push(utilization_percent);

        if self.gpu_utilization_history.len() > 60 {
            self.gpu_utilization_history.remove(0);
        }
    }

    pub fn get_average_utilization(&self) -> f32 {
        if self.gpu_utilization_history.is_empty() {
            0.0
        } else {
            self.gpu_utilization_history.iter().sum::<f32>()
                / self.gpu_utilization_history.len() as f32
        }
    }

    pub fn is_gpu_overloaded(&self) -> bool {
        self.concurrent_access_count > 5 && self.get_average_utilization() > 80.0
    }
}
