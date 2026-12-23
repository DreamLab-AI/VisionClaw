//! Physics-domain messages: simulation lifecycle, GPU initialization, force computation,
//! position synchronization, stress majorization, semantic forces, broadcast optimization,
//! backpressure, visual analytics, and constraint GPU upload.

use actix::prelude::*;
use serde::{Deserialize, Serialize};

use crate::actors::gpu::force_compute_actor::PhysicsStats;
use crate::actors::messaging::MessageId;
use crate::errors::VisionClawError;
use crate::gpu::visual_analytics::{IsolationLayer, VisualAnalyticsParams};
use crate::models::simulation_params::SimulationParams;
use crate::utils::socket_flow_messages::BinaryNodeData;
use crate::utils::unified_gpu_compute::ComputeMode;
use visionclaw_domain::models::constraints::{AdvancedParams, ConstraintSet};
use visionclaw_domain::models::graph::GraphData as ModelsGraphData;

// ---------------------------------------------------------------------------
// Simulation lifecycle
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct StartSimulation;

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct SimulationStep;

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct StopSimulation;

// ---------------------------------------------------------------------------
// GPU initialization & context
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct InitializeGPU {
    pub graph: std::sync::Arc<ModelsGraphData>,
    pub graph_service_addr: Option<Addr<crate::actors::GraphServiceSupervisor>>,
    pub physics_orchestrator_addr:
        Option<Addr<crate::actors::physics_orchestrator_actor::PhysicsOrchestratorActor>>,
    pub gpu_manager_addr: Option<Addr<crate::actors::GPUManagerActor>>,
    /// Optional correlation ID for message tracking (H4)
    pub correlation_id: Option<MessageId>,
}

#[derive(Message)]
#[rtype(result = "()")]
pub struct GPUInitialized;

/// Sent by ForceComputeActor to PhysicsOrchestratorActor when GPU self-initialization
/// fails after exhausting all retry attempts. This unblocks the orchestrator's
/// `gpu_init_in_progress` state so it does not wait indefinitely.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct GPUInitFailed {
    /// Human-readable reason for the failure
    pub reason: String,
    /// Number of attempts made before giving up
    pub attempts: u32,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct SetSharedGPUContext {
    pub context: std::sync::Arc<crate::actors::gpu::shared::SharedGPUContext>,
    pub graph_service_addr: Option<Addr<crate::actors::GraphServiceSupervisor>>,
    /// Optional correlation ID for message tracking (H4)
    pub correlation_id: Option<MessageId>,
}

#[derive(Message)]
#[rtype(result = "()")]
pub struct StoreGPUComputeAddress {
    /// ForceComputeActor address for GPU physics computation
    pub addr: Option<Addr<crate::actors::gpu::ForceComputeActor>>,
}

#[derive(Message)]
#[rtype(result = "Result<Addr<crate::actors::gpu::ForceComputeActor>, String>")]
pub struct GetForceComputeActor;

#[derive(Message)]
#[rtype(
    result = "Result<Addr<crate::actors::physics_orchestrator_actor::PhysicsOrchestratorActor>, String>"
)]
pub struct GetPhysicsOrchestratorActor;

#[derive(Message)]
#[rtype(result = "()")]
pub struct InitializeGPUConnection {
    pub gpu_manager: Option<Addr<crate::actors::GPUManagerActor>>,
}

/// Message to provide AppState's gpu_compute_addr Arc to the supervisor
/// so it can keep it in sync when ForceComputeActor is respawned.
#[derive(Message)]
#[rtype(result = "()")]
pub struct SetAppGpuComputeAddr {
    pub addr:
        std::sync::Arc<tokio::sync::RwLock<Option<Addr<crate::actors::gpu::ForceComputeActor>>>>,
}

#[derive(Message)]
#[rtype(result = "()")]
pub struct SetAdvancedGPUContext {
    pub initialize: bool,
}

#[derive(Message)]
#[rtype(result = "()")]
pub struct ResetGPUInitFlag;

#[derive(Message)]
#[rtype(result = "()")]
pub struct StoreAdvancedGPUContext {
    pub context: crate::utils::unified_gpu_compute::UnifiedGPUCompute,
}

// ---------------------------------------------------------------------------
// GPU graph/position data upload
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateGPUGraphData {
    pub graph: std::sync::Arc<ModelsGraphData>,
    /// Optional correlation ID for message tracking (H4)
    pub correlation_id: Option<MessageId>,
}

impl Clone for UpdateGPUGraphData {
    fn clone(&self) -> Self {
        Self {
            graph: self.graph.clone(),
            correlation_id: self.correlation_id,
        }
    }
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateGPUPositions {
    pub positions: Vec<(f32, f32, f32)>,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UploadPositions {
    pub positions_x: Vec<f32>,
    pub positions_y: Vec<f32>,
    pub positions_z: Vec<f32>,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UploadConstraintsToGPU {
    pub constraint_data: Vec<crate::models::constraints::ConstraintData>,
    /// Optional correlation ID for message tracking (H4)
    pub correlation_id: Option<MessageId>,
}

/// Message to set the ForceComputeActor address in OntologyConstraintActor
#[derive(Message)]
#[rtype(result = "()")]
pub struct SetForceComputeAddr {
    pub addr: actix::Addr<crate::actors::gpu::force_compute_actor::ForceComputeActor>,
}

// ---------------------------------------------------------------------------
// Force computation & simulation params
// ---------------------------------------------------------------------------

#[derive(Message, Clone)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateSimulationParams {
    pub params: SimulationParams,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct ComputeForces {
    /// Optional correlation ID for message tracking (H4)
    pub correlation_id: Option<MessageId>,
}

#[derive(Message)]
#[rtype(result = "Result<Vec<BinaryNodeData>, String>")]
pub struct GetNodeData;

#[derive(Message)]
#[rtype(result = "GPUStatus")]
pub struct GetGPUStatus;

#[derive(Debug, Clone, MessageResponse)]
pub struct GPUStatus {
    pub is_initialized: bool,
    pub failure_count: u32,
    pub iteration_count: u32,
    pub num_nodes: u32,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct SetComputeMode {
    pub mode: ComputeMode,
}

#[derive(Message)]
#[rtype(result = "Result<PhysicsStats, String>")]
pub struct GetPhysicsStats;

#[derive(Message)]
#[rtype(result = "Result<serde_json::Value, String>")]
pub struct GetGPUMetrics;

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateForceParams {
    pub repulsion: f32,
    pub attraction: f32,
    pub damping: f32,
    pub temperature: f32,
    pub spring: f32,
    pub gravity: f32,
    pub time_step: f32,
    pub max_velocity: f32,
}

/// Set the live community-cohesion detector at runtime. Drives the GPU
/// `refresh_community_cohesion_labels` partition (Leiden default / Louvain),
/// so the Physics-tab "Community Resolution" control takes effect without a
/// graph reload. Independent of analytics clustering (node coloring / hulls,
/// which run task-based via `/api/analytics/clustering/run`).
#[derive(Message, Clone)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateClusteringParams {
    pub algorithm: String,
    pub resolution: f32,
    pub iterations: u32,
}

// ---------------------------------------------------------------------------
// Position synchronization
// ---------------------------------------------------------------------------

#[derive(Message, Clone)]
#[rtype(result = "Result<PositionSnapshot, String>")]
pub struct RequestPositionSnapshot {
    pub include_knowledge_graph: bool,
    pub include_agent_graph: bool,
}

#[derive(Debug, Clone)]
pub struct PositionSnapshot {
    pub knowledge_nodes: Vec<(u32, BinaryNodeData)>,
    pub agent_nodes: Vec<(u32, BinaryNodeData)>,
    pub timestamp: std::time::Instant,
}

// ---------------------------------------------------------------------------
// Advanced physics & constraints
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateConstraintData {
    pub constraint_data: serde_json::Value,
}

#[derive(Message)]
#[rtype(result = "Result<ConstraintSet, String>")]
pub struct GetConstraints;

/// Get constraint buffer from OntologyConstraintActor for GPU upload
#[derive(Message)]
#[rtype(result = "Result<Vec<crate::models::constraints::ConstraintData>, String>")]
pub struct GetConstraintBuffer;

/// What the device writer holds per constraint source (ADR-2192), answered by
/// ForceComputeActor: the ontology and user counts in its cache, and whether the
/// engine holds that cache (`synced`: no upload or clear is pending).
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[rtype(result = "DeviceConstraintCounts")]
pub struct GetDeviceConstraintCounts;

/// Answer to [`GetDeviceConstraintCounts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, actix::MessageResponse)]
pub struct DeviceConstraintCounts {
    pub ontology: usize,
    pub user: usize,
    pub synced: bool,
}

/// Update cached ontology constraint buffer in ForceComputeActor
#[derive(Message)]
#[rtype(result = "()")]
pub struct UpdateOntologyConstraintBuffer {
    pub constraint_buffer: Vec<crate::models::constraints::ConstraintData>,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateConstraints {
    pub constraint_data: serde_json::Value,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct ApplyConstraintsToNodes {
    pub constraint_type: String,
    pub node_ids: Vec<u32>,
    pub strength: f32,
}

#[derive(Message)]
#[rtype(result = "Result<u32, String>")]
pub struct RemoveConstraints {
    pub constraint_type: Option<String>,
    pub node_ids: Option<Vec<u32>>,
}

#[derive(Message)]
#[rtype(result = "Result<Vec<serde_json::Value>, String>")]
pub struct GetActiveConstraints;

// ---------------------------------------------------------------------------
// Stress majorization
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct TriggerStressMajorization;

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct ResetStressMajorizationSafety;

#[derive(Message)]
#[rtype(
    result = "Result<crate::actors::gpu::stress_majorization_actor::StressMajorizationStats, String>"
)]
pub struct GetStressMajorizationStats;

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateStressMajorizationParams {
    pub params: AdvancedParams,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct RegenerateSemanticConstraints;

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<(), String>")]
pub struct ConfigureStressMajorization {
    pub learning_rate: Option<f32>,
    pub momentum: Option<f32>,
    pub max_iterations: Option<usize>,
    pub auto_run_interval: Option<usize>,
}

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<StressMajorizationConfig, String>")]
pub struct GetStressMajorizationConfig;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StressMajorizationConfig {
    pub learning_rate: f32,
    pub momentum: f32,
    pub max_iterations: usize,
    pub auto_run_interval: usize,
    pub current_stress: f32,
    pub converged: bool,
    pub iterations_completed: usize,
}

// ---------------------------------------------------------------------------
// Visual analytics
// ---------------------------------------------------------------------------

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct InitializeVisualAnalytics {
    pub max_nodes: usize,
    pub max_edges: usize,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct UpdateVisualAnalyticsParams {
    pub params: VisualAnalyticsParams,
}

#[derive(Message)]
#[rtype(result = "Result<(), String>")]
pub struct AddIsolationLayer {
    pub layer: IsolationLayer,
}

#[derive(Message)]
#[rtype(result = "Result<bool, String>")]
pub struct RemoveIsolationLayer {
    pub layer_id: i32,
}

#[derive(Message)]
#[rtype(result = "Result<String, String>")]
pub struct GetKernelMode;

// ---------------------------------------------------------------------------
// Semantic forces
// ---------------------------------------------------------------------------

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<HierarchyLevels, String>")]
pub struct GetHierarchyLevels;

/// Node hierarchy level assignment derived from the graph's `hierarchy` edges.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HierarchyLevels {
    /// Hierarchy level for each node (-1 = not in a hierarchy)
    pub node_levels: Vec<i32>,
    pub max_level: i32,
    /// Number of nodes at each level
    pub level_counts: Vec<usize>,
}

/// Replace the ontology relationship table (edge type id -> spring parameters) on the GPU.
/// The table is built from the semantic type registry; the strengths are registry data, not
/// request parameters, so there is nothing to scale.
#[derive(Message, Debug, Clone)]
#[rtype(result = "Result<(), String>")]
pub struct SetRelationshipTable {
    pub configs: Vec<crate::services::semantic_type_registry::RelationshipForceConfig>,
    pub version: i32,
}

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<(), String>")]
pub struct RecalculateHierarchy;

/// Apply the stored ontology-constraint policy (ADR-2192): `physics.ontologyConstraintsEnabled`
/// and `physics.ontologyConstraintStrength`. Sent by the physics write path and at every
/// physics-supervisor (re)start; routed GPUManagerActor -> PhysicsSupervisor ->
/// OntologyConstraintActor. Off empties the live constraint buffer, so the GPU holds none; on
/// rebuilds it from the retained unscaled set at `strength`, without re-reasoning.
#[derive(Message, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[rtype(result = "Result<serde_json::Value, String>")]
pub struct SetOntologyConstraintPolicy {
    pub enabled: bool,
    pub strength: f32,
}

impl SetOntologyConstraintPolicy {
    /// The policy a stored physics document holds.
    pub fn from_physics(physics: &crate::config::PhysicsSettings) -> Self {
        Self {
            enabled: physics.ontology_constraints_enabled,
            strength: physics.ontology_constraint_strength,
        }
    }
}

// ---------------------------------------------------------------------------
// Auto-pause / equilibrium detection
// ---------------------------------------------------------------------------

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<(), VisionClawError>")]
pub struct PhysicsPauseMessage {
    pub pause: bool,
    pub reason: String,
}

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<(), VisionClawError>")]
pub struct NodeInteractionMessage {
    pub node_id: u32,
    /// Connection owning this hold; stale releases cannot clear another hold.
    pub holder: u64,
    pub interaction_type: NodeInteractionType,
    pub position: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum NodeInteractionType {
    Dragged,
    Selected,
    Released,
}

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<(), VisionClawError>")]
pub struct ForceResumePhysics {
    pub reason: String,
}

#[derive(Message, Debug, Clone, Serialize, Deserialize)]
#[rtype(result = "Result<bool, VisionClawError>")]
pub struct GetEquilibriumStatus;

/// The PhysicsSupervisor replaced its ForceComputeActor (a restart). Sent to
/// every `SubscribeForceComputeReplaced` subscriber so actors holding the old
/// address re-point to the new one: the physics orchestrator re-sends its
/// graph to it.
#[derive(Message, Clone)]
#[rtype(result = "()")]
pub struct ForceComputeActorReplaced {
    pub addr: actix::Addr<crate::actors::gpu::force_compute_actor::ForceComputeActor>,
}

/// Subscribe to `ForceComputeActorReplaced` on the PhysicsSupervisor.
#[derive(Message, Clone)]
#[rtype(result = "()")]
pub struct SubscribeForceComputeReplaced {
    pub recipient: actix::Recipient<ForceComputeActorReplaced>,
}

/// Tells the physics supervisor where the saved physics settings live, so a
/// restarted ForceComputeActor can be given them back.
#[derive(Message, Clone)]
#[rtype(result = "()")]
pub struct SetPhysicsSettingsSource {
    pub repo: std::sync::Arc<dyn crate::ports::settings_repository::SettingsRepository>,
}

// ---------------------------------------------------------------------------
// GPU position snapshot (REST API)
// ---------------------------------------------------------------------------

/// Retrieve the current GPU-computed node positions (not the initial Oxigraph-loaded positions).
/// Returns a tuple per node: (node_id, x, y, z).
#[derive(Message)]
#[rtype(result = "Result<CurrentPositionsSnapshot, String>")]
pub struct GetCurrentPositions;

/// Snapshot of GPU-computed positions returned by `GetCurrentPositions`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrentPositionsSnapshot {
    /// Per-node positions: (node_id, x, y, z)
    pub positions: Vec<(u32, f32, f32, f32)>,
    pub num_nodes: u32,
    pub settled: bool,
    pub kinetic_energy: f64,
    /// Consecutive physics ticks whose mean per-node kinetic energy has stayed
    /// below the settle epsilon. `settled` is derived from this crossing the
    /// settle-frame threshold (not the instantaneous KE).
    pub stable_frame_count: u32,
    pub bounding_box: BoundingBox,
}

/// Query the live physics settlement telemetry. Cheap: unlike
/// `GetCurrentPositions` it carries no position payload, just the honest
/// convergence readout surfaced by the REST `/api/graph/data` status panel.
#[derive(Message)]
#[rtype(result = "Result<SettlementSnapshot, String>")]
pub struct GetSettlementState;

/// Live physics settlement telemetry.
///
/// - `kinetic_energy` — mean per-node kinetic energy `0.5·|v|²` (energy units,
///   averaged over node count) from the most recent physics tick.
/// - `stable_frame_count` — consecutive ticks whose mean KE stayed below the
///   settle epsilon; resets to 0 the moment KE rises (e.g. a springK reheat).
/// - `is_settled` — true iff `stable_frame_count` has reached the settle
///   threshold. During a reheat KE rises, the counter resets, and this flips
///   false.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementSnapshot {
    pub is_settled: bool,
    pub stable_frame_count: u32,
    pub kinetic_energy: f64,
    /// The GPU loop is initialised, has a graph, and is not latched paused at convergence.
    /// This is the ONLY honest source of "running": the graph repository's physics state is a
    /// stub that always answers default (not running).
    #[serde(default)]
    pub physics_running: bool,
    /// GPU steps executed since the graph was loaded.
    #[serde(default)]
    pub iterations: u64,
}

/// Latch/unlatch the settlement telemetry when the physics loop pauses at
/// convergence or resumes. Essential because the loop stops calling
/// `update_settlement` once paused (FastSettle plateau → `is_physics_paused`),
/// so without an explicit signal the snapshot would freeze at the last compute
/// tick's mid-decay value and never report `settled`. The plateau latch — not an
/// absolute KE floor — is the authoritative "at rest" signal for this
/// no-global-cooling FA2 layout, which floors at a non-zero residual energy.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct SetPhysicsSettled {
    /// True: the loop paused at rest (energy plateau / auto-pause). The current
    /// mean KE is retained as the honest measured-final energy. False: the loop
    /// resumed (reheat / param change); a fresh settle cycle begins.
    pub settled: bool,
}

/// Sent by ForceComputeActor to PhysicsOrchestratorActor: the initial layout that runs while
/// physics is switched off has begun or ended (ADR-2241). The GPU actor holds the positions, so it
/// alone knows whether they have been laid out; the orchestrator steps only while told to.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct InitialLayout {
    pub running: bool,
}

/// Pin/unpin nodes directly on the GPU compute buffer so a client-dragged node's
/// position enters the force computation and neighbours spring around it.
///
/// Sent by the socket drag handlers to `ForceComputeActor`. Pinned nodes have
/// their GPU position rewritten to the client-supplied location every step (and
/// are held there rather than integrated), so the spring/repulsion kernel sees
/// the moved node and relaxes its neighbours around it. Unpinning releases the
/// node back to normal integration.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct PinNodePositions {
    /// `(node_id, [x, y, z])` positions to pin or update.
    pub pins: Vec<(u32, [f32; 3])>,
    /// `node_id`s to release from pinning.
    pub unpin: Vec<u32>,
    /// When true, inject a mild global velocity perturbation (reheat) so a
    /// settled graph has energy to visibly react to the grab. Set on drag-start
    /// only, not on every per-frame update.
    pub reheat: bool,
}

/// A connection takes hold of nodes, or moves nodes it already holds.
///
/// Unlike [`PinNodePositions`] (an explicit, lasting pin), a hold belongs to one `holder` and
/// ends with it: the node rejoins the simulation on [`ReleaseNodes`], [`ReleaseHolder`] or a
/// drag timeout. The last write wins when two holders touch the same node.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct HoldNodes {
    /// Connection identity. Only this holder's release frees these nodes.
    pub holder: u64,
    /// `(node_id, [x, y, z])` display-space positions the hand is at.
    pub holds: Vec<(u32, [f32; 3])>,
}

/// A connection lets go of nodes. Honoured only for nodes `holder` still owns.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct ReleaseNodes {
    /// Connection identity.
    pub holder: u64,
    /// Nodes released.
    pub nodes: Vec<u32>,
}

/// A connection is gone: release everything it held.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct ReleaseHolder {
    /// Connection identity.
    pub holder: u64,
}

/// Axis-aligned bounding box.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoundingBox {
    pub min_x: f32,
    pub min_y: f32,
    pub min_z: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub max_z: f32,
}

// ---------------------------------------------------------------------------
// GPU Backpressure (Phase 5)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Sequential physics pipeline (Step 5)
// ---------------------------------------------------------------------------

/// Sent by ForceComputeActor to PhysicsOrchestratorActor after a physics step
/// completes. This enables a sequential pipeline:
///   [Physics Step] -> [Read Positions] -> [Broadcast] -> [Wait] -> repeat
/// instead of two independent timers that can race.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct PhysicsStepCompleted {
    /// How long the physics step took (GPU compute + position readback)
    pub step_duration_ms: f32,
    /// Number of nodes broadcast in this step (0 if broadcast was skipped)
    pub nodes_broadcast: u32,
    /// Current physics iteration count
    pub iteration: u32,
    /// Average kinetic energy from the velocity buffers after this step.
    /// `KE = 0.5 * sum(vx^2 + vy^2 + vz^2)` averaged over node count.
    /// Used by the convergence controller to detect equilibrium.
    pub kinetic_energy: f64,
    /// True when the step was a benign skip (no graph uploaded yet, a step
    /// already in flight, or GPU context still initialising) rather than an
    /// actual GPU compute failure. Skips report `kinetic_energy: f64::MAX`
    /// to avoid a false convergence reading, so the orchestrator MUST consult
    /// this flag instead of inferring failure from the sentinel — otherwise
    /// startup skips trip the consecutive-failure circuit breaker and latch a
    /// permanent DEGRADED halt before the first real step ever completes.
    pub skipped: bool,
}

/// Sent by PhysicsOrchestratorActor to ForceComputeActor to wire up the
/// back-channel for PhysicsStepCompleted messages.
#[derive(Message)]
#[rtype(result = "()")]
pub struct SetPhysicsOrchestratorAddr {
    pub addr: Addr<crate::actors::physics_orchestrator_actor::PhysicsOrchestratorActor>,
}

/// Re-randomize all node positions using a uniform 3D sphere distribution,
/// re-upload to GPU, and trigger a full reheat so the simulation re-converges
/// from a fresh layout. Used by `POST /api/layout/reset`.
#[derive(Message, Debug, Clone)]
#[rtype(result = "Result<(), String>")]
pub struct ResetPositions;

/// Set or clear the dev-only layout experiment (ADR-2204 D5) and re-weight the uploaded graph.
/// Weights only: positions, velocities and every other device buffer are untouched.
#[cfg(any(debug_assertions, feature = "dev-auth"))]
#[derive(Message, Debug, Clone)]
#[rtype(result = "Result<(), String>")]
pub struct SetLayoutExperiment {
    /// The experiment to run, or `None` to clear it.
    pub experiment: Option<visionclaw_domain::weighting::LayoutExperiment>,
}

/// Read the dev-only layout experiment and the hierarchy pairs it withholds.
#[cfg(any(debug_assertions, feature = "dev-auth"))]
#[derive(Message, Debug, Clone)]
#[rtype(result = "Result<LayoutExperimentReport, String>")]
pub struct GetLayoutExperiment;

/// The current experiment and its withheld pairs, as compact ids (the ids REST and the wire use).
#[cfg(any(debug_assertions, feature = "dev-auth"))]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutExperimentReport {
    /// The active experiment, if any.
    pub experiment: Option<visionclaw_domain::weighting::LayoutExperiment>,
    /// The `hierarchyAffinity` the force actor holds (and weighted the device with).
    pub hierarchy_affinity: f32,
    /// Asserted hierarchy edges in the uploaded graph.
    pub hierarchy_edge_count: usize,
    /// Withheld pairs as `[child, parent]` compact ids.
    pub withheld: Vec<[u32; 2]>,
    /// `withheld.len()`.
    pub withheld_count: usize,
}

// ---------------------------------------------------------------------------
// Phase 5 (ADR-01 D9): event emission only
// ---------------------------------------------------------------------------
//
// Per ADR-01 D9 and ADR-02 D2, `ForceComputeActor` emits state-transition
// events only. Wall-clock heartbeat cadence is owned by the broadcast actor.
// These four events are the complete physics-side output.

/// Reason for a numerical-safety clamp (ADR-01 D8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClampKind {
    /// Position component was NaN; replaced with the centroid coordinate.
    NaN,
    /// Position component was +/-Inf; replaced with the centroid coordinate.
    Inf,
    /// Velocity magnitude exceeded MAX_VELOCITY; scaled to the cap.
    VelocityCap,
}

/// Complete set of events physics emits to the broadcast layer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PhysicsEvent {
    /// Emitted when the actor begins simulating a new graph (initial load,
    /// `ResetPositions`, or engine switch).
    LayoutStarted {
        node_count: usize,
        engine_name: &'static str,
        params_hash: u64,
    },
    /// Emitted when RMS velocity has stayed below the settlement threshold
    /// for `PhysicsConfig::settlement_window` consecutive ticks.
    LayoutSettled { iteration: u64, rms_velocity: f32 },
    /// Emitted when RMS velocity crosses back above the settlement threshold
    /// after a previous `LayoutSettled` — typically following parameter
    /// changes, a `ResetPositions`, or an engine switch.
    LayoutDestabilised { iteration: u64, rms_velocity: f32 },
    /// Emitted (at most once per kind per tick) when the `numerical_safety`
    /// kernel clamps positions or velocities.
    PhysicsClamped { kind: ClampKind, count: u32 },
}

/// Actor message wrapping a `PhysicsEvent` for delivery to the broadcast
/// orchestrator. Kept separate from the enum so the enum can be serialised
/// and forwarded across process boundaries.
#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct EmitPhysicsEvent {
    pub event: PhysicsEvent,
}

/// Re-key the `dag_radial_bias` radial shells (ADR-141 P3). Selects the per-node
/// shell KEY source (DAG rank / node-type tier / BFS ego-distance) and, for the
/// Ego mode, centres the shells on `focus_node`'s live position. The key vec is
/// uploaded via the existing `node_rank` buffer and the shell centre is set on the
/// actor-authoritative `SimulationParams.radial_center`; the change is committed
/// through the same `UpdateSimulationParams` path as a settings write so validation,
/// resync and reheat behave identically. `focus_node` is required for `Ego`.
#[derive(Message, Debug, Clone)]
#[rtype(result = "Result<(), String>")]
pub struct SetRadialLayout {
    pub mode: crate::layout::types::RadialMode,
    pub focus_node: Option<u32>,
}
