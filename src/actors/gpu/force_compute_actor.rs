//! Force Compute Actor - Handles physics force computation and simulation

use actix::prelude::*;
use log::{debug, error, info, trace, warn};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use super::edge_csr::{build_csr_from_pairs, Csr};
use super::hold_registry::{Hold, HoldRegistry, Release};
use super::saved_layout::{self, Places, SavedLayout};
use super::shared::{GPUOperation, GPUState, SharedGPUContext};
use crate::actors::messages::*;
use crate::models::simulation_params::{SimulationParams, ToSimParams};
use crate::telemetry::agent_telemetry::{
    get_telemetry_logger, CorrelationId, LogLevel, TelemetryEvent,
};
use crate::utils::socket_flow_messages::{glam_to_vec3data, BinaryNodeDataClient};
use crate::utils::unified_gpu_compute::ComputeMode;
use crate::utils::unified_gpu_compute::SimParams;
use glam::Vec3;
use visionclaw_domain::weighting::{
    physics_pairs, LayoutExperiment, RepulsionMode, WeightingProfile,
};

use cudarc::driver::CudaDevice;

use super::display_projection::{
    display_mode, population_centroids, project_display, project_display_about, unproject_point,
    DisplayMode, GraphPopulation, LayoutParams,
};

// ---------------------------------------------------------------------------
// Divergence hardening constants
//
// The CUDA force-directed layout can, under data-load churn, blow positions
// toward infinity ("nodes at infinity / two planes of edges"). These bounds
// are DEFENSIVE: they only clamp *true* divergence, never healthy spread.
// Healthy steady-state radius is ~±2400, so the bounds below are ~40x larger.
// ---------------------------------------------------------------------------

/// Absolute world-coordinate bound (per axis). Any healthy layout sits well
/// inside this (~±2400 observed); we clamp only runaway divergence. Generous
/// so legitimate large graphs are never distorted.
const MAX_COORD: f32 = 100_000.0;

/// Maximum per-node velocity magnitude. A node moving faster than this is
/// diverging, not settling. SimulationParams::max_velocity governs the healthy
/// path on the GPU; this is a hard backstop after readback in case the kernel
/// clamp was bypassed or the value itself was corrupted to NaN/Inf.
const MAX_VELOCITY_MAGNITUDE: f32 = 1_000.0;

/// Average kinetic energy above which the simulation is considered divergent.
/// Healthy KE is small (sub-unity at convergence, single/double digits while
/// reheating). 1e9 is far above any sane transient and only trips on explosion.
const MAX_KINETIC_ENERGY: f64 = 1.0e9;

/// Consecutive divergent/bad frames tolerated before the circuit breaker halts
/// stepping. A handful of bad frames can be transient GPU glitches; sustained
/// divergence means the layout has exploded and must be frozen.
const MAX_CONSECUTIVE_BAD_FRAMES: u32 = 5;

/// The one rule for "may a held node be moved by hand while physics is switched off?". Yes: the
/// held node follows the hand and every other node keeps still (ADR-2169 item 12, accepted by the
/// owner on 2026-12-23). Set it to `false` to make the freeze total.
const HELD_NODES_MOVE_WHILE_FROZEN: bool = true;

/// Steps a changed force keeps the stability gate open (`ForceComputeActor::wake`): about 10 s.
const WAKE_STEPS: u32 = 600;
/// The same for a changed parameter or weighting, which re-lays the whole graph: about 30 s. A
/// dense graph does not finish within `WAKE_STEPS`.
const PARAMETER_WAKE_STEPS: u32 = 1800;

/// Steps after which the initial layout of a graph whose physics is switched off ends, if it has
/// not come to rest before (ADR-2241). Measured on the live graph (9,909 nodes, 179,996 links,
/// about 57 steps a second): kinetic energy per node was 118, 7.4, 2.2 and 1.5 at steps 395, 1,089,
/// 1,766 and 2,445. The descent is over by about step 1,800, and the next 680 steps removed less
/// than 1 % of the first figure. 2,400 (about 42 s there) is past that knee with a margin of a
/// third for a graph that settles more slowly. The energy flattens far above `SETTLE_KE_EPSILON`,
/// so on a large graph this bound, not rest, is what ends the layout. It counts steps and not
/// seconds, so a slow card takes longer but does not stop half way.
const INITIAL_LAYOUT_STEPS: u32 = 2400;

/// How often a layout that has changed is written to disk. It is also written when it freezes and
/// when the server stops, so this bounds what a crash loses.
#[cfg(not(test))]
const LAYOUT_SAVE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);
#[cfg(test)]
const LAYOUT_SAVE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);

/// How long a graph waits for the supervisor's engine before this actor builds one itself.
#[cfg(not(test))]
const ENGINE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
#[cfg(test)]
const ENGINE_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicsStats {
    pub iteration_count: u32,
    pub gpu_failure_count: u32,
    pub current_params: SimulationParams,
    pub compute_mode: ComputeMode,
    pub nodes_count: u32,
    pub edges_count: u32,

    /// Mean speed and summed kinetic energy (`0.5·|v|²`): read from the card now, or from the
    /// last good frame while the card is busy. NaN if neither is there.
    pub average_velocity: f32,
    pub kinetic_energy: f32,
    /// NaN: nobody measures it.
    pub total_forces: f32,

    pub last_step_duration_ms: f32,
    pub fps: f32,

    pub num_edges: u32,
}

/// How fast the fastest node really gets away, over windows of steps. A node in a large graph
/// trembles on the spot for ever, at speeds as high as those of one that is slowly on its way home;
/// where it is some steps later tells the two apart.
struct Travel {
    /// Where the nodes were when the window began.
    from: Vec<(u32, Vec3)>,
    steps: u32,
    /// Distance over the last full window by its time, so in the unit of a velocity. Infinite until
    /// there has been one.
    fastest: f32,
}

impl Default for Travel {
    fn default() -> Self {
        Self {
            from: Vec::new(),
            steps: 0,
            fastest: f32::INFINITY,
        }
    }
}

impl Travel {
    fn step(&mut self, now: &[(u32, Vec3, Vec3)], window: u32, dt: f32) {
        let same = self.from.len() == now.len()
            && self.from.iter().zip(now).all(|(was, is)| was.0 == is.0);
        if same {
            self.steps += 1;
            if self.steps < window {
                return;
            }
            let furthest = self
                .from
                .iter()
                .zip(now)
                .map(|(was, is)| was.1.distance(is.1))
                .fold(0.0, f32::max);
            self.fastest = furthest / (self.steps as f32 * dt);
        } else {
            self.fastest = f32::INFINITY;
        }
        self.steps = 0;
        self.from.clear();
        self.from.extend(now.iter().map(|(id, at, _)| (*id, *at)));
    }
}

/// Nodes that were let go and are still on their way to the others. The limit on `Travel` is for
/// the graph as a whole: a large one creeps on for long, at a speed a returning node also has with a
/// good part of its way to go. So each of these is held against the rest of the graph instead.
#[derive(Default)]
struct Homing {
    nodes: HashSet<u32>,
    /// Where the nodes were when the window began.
    from: Vec<(u32, Vec3)>,
    steps: u32,
}

impl Homing {
    /// Its window is this many of `Travel`'s: a returning node slows down and speeds up on the way.
    const WINDOWS: u32 = 10;

    /// The window starts again, so that it holds no step from before the hand opened.
    fn let_go(&mut self, nodes: impl IntoIterator<Item = u32>) {
        for node in nodes {
            self.nodes.insert(node);
            self.from.clear();
        }
    }

    fn renumber(&mut self, new_number: &HashMap<u32, u32>) {
        self.nodes = self
            .nodes
            .iter()
            .filter_map(|node| new_number.get(node).copied())
            .collect();
        self.from.clear();
    }

    /// Forget every node that gets away no faster than 99 of 100 others do, or no faster than
    /// `still`; but none faster than `limit`, the one for the graph as a whole, because the
    /// neighbours of a node with many links come back with it.
    fn step(&mut self, now: &[(u32, Vec3, Vec3)], window: u32, dt: f32, still: f32, limit: f32) {
        if self.nodes.is_empty() {
            self.from.clear();
            return;
        }
        let same = self.from.len() == now.len()
            && self.from.iter().zip(now).all(|(was, is)| was.0 == is.0);
        if same {
            self.steps += 1;
            if self.steps < window * Self::WINDOWS {
                return;
            }
            let time = self.steps as f32 * dt;
            let (mut returning, mut others) = (Vec::new(), Vec::new());
            for (was, is) in self.from.iter().zip(now) {
                let speed = was.1.distance(is.1) / time;
                match self.nodes.contains(&is.0) {
                    true => returning.push((is.0, speed)),
                    false => others.push(speed),
                }
            }
            others.sort_unstable_by(f32::total_cmp);
            let usual = others
                .get((others.len() * 99 / 100).min(others.len().saturating_sub(1)))
                .map_or(still, |speed| speed.max(still))
                .min(limit);
            returning.retain(|(_, speed)| *speed > usual);
            self.nodes = returning.into_iter().map(|(node, _)| node).collect();
        }
        self.steps = 0;
        self.from.clear();
        self.from.extend(now.iter().map(|(id, at, _)| (*id, *at)));
    }
}

pub struct ForceComputeActor {
    gpu_state: GPUState,

    shared_context: Option<Arc<SharedGPUContext>>,

    simulation_params: SimulationParams,

    unified_params: SimParams,

    compute_mode: ComputeMode,

    last_step_duration_ms: f32,

    is_computing: bool,

    skipped_frames: u32,

    reheat_factor: f32,
    /// A reheat was asked for since the last step: the next one restarts the temperature anneal.
    anneal_restart: bool,

    stability_iterations: u32,

    /// Frames to bypass GPU stability-skip after a parameter change.
    /// When >0, stability_threshold is forced to 0.0 so physics always runs.
    stability_warmup_remaining: u32,

    graph_service_addr: Option<Addr<crate::actors::GraphServiceSupervisor>>,

    /// Cached constraint buffer from OntologyConstraintActor for GPU upload
    cached_constraint_buffer: Vec<crate::models::constraints::ConstraintData>,

    /// The reasoner-derived set (`UpdateOntologyConstraintBuffer`), kept apart from
    /// `user_constraints` so the stored ontology switch removes only its own constraints
    /// (ADR-2192). `cached_constraint_buffer` is the union of the two.
    ontology_constraints: Vec<crate::models::constraints::ConstraintData>,

    /// The user and analytics set (`UpdateConstraints`), which replaces this source only.
    user_constraints: Vec<crate::models::constraints::ConstraintData>,
    /// The cache holds a set the engine has not received. Set by every writer of the cache and
    /// by a new GPU context; cleared only when `set_constraints` returns `Ok`.
    constraints_dirty: bool,

    /// Pre-allocated buffer for position/velocity data (reused every frame to avoid 60Hz allocations)
    position_velocity_buffer: Vec<(Vec3, Vec3)>,

    /// Pre-allocated buffer for node IDs (reused every frame to avoid 60Hz allocations)
    node_id_buffer: Vec<u32>,

    /// Maps GPU buffer index → actual graph node ID (populated during graph upload)
    gpu_index_to_node_id: Vec<u32>,

    /// Who holds which node, and which nodes carry an explicit pin. The effective pinned
    /// positions (`holds.positions()`) are rewritten onto the GPU buffer every step and the
    /// nodes are held there rather than integrated, so the force kernel relaxes their
    /// neighbours around the held location. A released hold leaves the set: the node rejoins
    /// the simulation. Populated by `HoldNodes`, `ReleaseNodes`, `ReleaseHolder` and
    /// `PinNodePositions`.
    holds: HoldRegistry,

    /// End of the post-release settle window. While it is in the future (and nothing is held)
    /// the GPU steps every tick at the held-node speed floor (see `step_overrides`).
    release_settle_until: Option<Instant>,

    /// One-shot velocity kick for the next step (consumed when applied). Replaces the old
    /// per-step reheat for pin events.
    pending_impulse: f32,

    /// Set whenever the pinned set changes (pin/unpin). The next physics step
    /// rebuilds the per-node GPU pinned mask from `holds` and uploads it,
    /// then clears this. Ensures the last unpin still uploads a cleared mask.
    pinned_mask_dirty: bool,

    /// Per-node graph population classification for dual-graph X-axis offset.
    /// Indexed by GPU buffer index. Populated during graph upload from node_type field.
    node_population: Vec<GraphPopulation>,

    /// ADR-141 P3: cached DAG hierarchy ranks (the `node_rank` key vec computed at
    /// upload). Retained so `SetRadialLayout { DagRank }` can re-key on demand
    /// without recomputing. `-1.0` = unranked. Empty until the first graph upload.
    dag_ranks: Vec<f32>,

    /// ADR-141 P3: undirected neighbour indices (GPU index → neighbour GPU indices)
    /// for the RadialMode::Ego BFS hop-distance. Built from the same edge loop that
    /// forms the CSR adjacency. Empty until the first graph upload.
    graph_adjacency: Vec<Vec<u32>>,

    /// ADR-141 P3: node-id → GPU index map, so `SetRadialLayout { Ego }` can resolve
    /// a focus node id to its buffer index. Empty until the first graph upload.
    radial_node_index: std::collections::HashMap<u32, usize>,

    /// Graph data waiting to be uploaded to GPU (set by InitializeGPU/UpdateGPUGraphData,
    /// consumed when shared_context becomes available)
    pending_graph_data: Option<Arc<visionclaw_domain::models::graph::GraphData>>,
    /// Derives the per-node / per-edge metadata the GPU semantic forces read. Re-run on every
    /// graph upload.
    semantic_engine: crate::gpu::semantic_forces::SemanticForcesEngine,
    /// The graph the semantic metadata was derived from (for RecalculateHierarchy).
    semantic_graph: Option<Arc<visionclaw_domain::models::graph::GraphData>>,
    /// Dev-only layout experiment (ADR-2204 D5); `None` outside an experiment.
    layout_experiment: Option<LayoutExperiment>,

    /// Back-channel to PhysicsOrchestratorActor for the sequential pipeline.
    /// When set, a PhysicsStepCompleted message is sent after each ComputeForces
    /// step, enabling the orchestrator to drive the next step instead of using
    /// an independent timer.
    physics_orchestrator_addr:
        Option<Addr<crate::actors::physics_orchestrator_actor::PhysicsOrchestratorActor>>,

    /// The community detector's settings, for each engine that arrives: at start they come first.
    clustering: Option<UpdateClusteringParams>,

    /// Since when a graph has been waiting without an engine, as the check of it saw it.
    waiting_for_engine: Option<Instant>,

    /// Number of GPU self-initialization attempts made so far.
    gpu_self_init_attempts: u32,
    /// Whether to build an engine if none comes from the supervisor.
    builds_own_engine: bool,
    /// Timestamp of the last failed GPU self-init attempt (for exponential backoff).
    gpu_self_init_last_attempt: Option<Instant>,

    /// Consecutive divergent/bad frames seen (NaN/Inf, KE explosion). Reset to 0
    /// on any clean frame. When it reaches `MAX_CONSECUTIVE_BAD_FRAMES` the
    /// circuit breaker trips and stepping halts.
    consecutive_bad_frames: u32,

    /// Set once the circuit breaker has tripped. While true the actor stops
    /// running physics steps and never broadcasts; it must be re-armed
    /// (recovery) before stepping resumes.
    simulation_halted: bool,

    /// An upload of this weight input failed and the previous one could not be put back: the next
    /// parameters upload it whether or not it differs.
    weights_unsure: bool,
    repulsion_unsure: bool,

    /// Uploads of a weight input that a test makes fail: (which, how many more times).
    #[cfg(test)]
    failing_upload: Option<(&'static str, usize)>,

    /// A layout ran away and its last good positions are not back on the card yet. No step runs
    /// before they are, whoever has re-armed it meanwhile.
    recovery_due: bool,

    /// The orchestrator asks for no more steps because too many failed. Until one runs again.
    given_up: bool,

    /// Last frame whose positions were finite and bounded. Reused as the
    /// broadcast payload when the current frame is bad, so clients never see
    /// infinity. Stored as (node_id, position, velocity-zeroed-on-recovery).
    last_good_positions: Vec<(u32, Vec3, Vec3)>,

    /// The population centres a frozen layout is displayed about, by `GraphPopulation::index`.
    /// The display places every node relative to its population's median, so a median that
    /// followed a held node would move the whole population. `None`: not frozen, or no node of
    /// that population yet.
    frozen_centroids: [Option<Vec3>; 3],

    /// The resident positions are an arrangement and not a seed. Read only while physics is
    /// switched off, where a graph that is not laid out gets one initial layout (ADR-2241). It is
    /// true once that layout ends or the user switches physics off, and false again when the
    /// positions are replaced by ones that nothing has laid out.
    laid_out: bool,

    /// Where the layout is kept over a restart (ADR-2252); `None` keeps nothing.
    layout_file: Option<std::path::PathBuf>,

    /// What `layout_file` holds, as far as this actor knows.
    saved_layout: Option<SavedLayout>,

    /// Places of the last run that no node has taken yet. A first graph may be a part of the
    /// whole; the rest find their places here when they come.
    saved_places: Places,

    /// How often the device got other positions than its own steps made. A step that was in
    /// flight meanwhile read those of the previous graph.
    position_uploads: u64,

    /// Steps the initial layout has taken, up to `INITIAL_LAYOUT_STEPS`.
    initial_layout_steps: u32,

    /// Parameters have been received. Until then the actor runs on built-in defaults, so an "off"
    /// in the first ones is the stored value and not the user switching off now.
    params_received: bool,

    /// Consecutive physics ticks whose mean per-node kinetic energy stayed below
    /// `SETTLE_KE_EPSILON`. Reset to 0 the instant KE rises above epsilon (e.g. a
    /// springK reheat). Settlement is declared when this reaches
    /// `SETTLE_FRAME_THRESHOLD`. This is the honest settlement truth the REST
    /// `/api/graph/data` telemetry reports — not the hardcoded `!is_running`.
    settle_stable_frames: u32,

    /// Most recent mean per-node kinetic energy (`0.5·|v|²` averaged over nodes)
    /// from the physics tick loop. The live aggregate surfaced by settlement
    /// telemetry; 0.0 before the first tick.
    last_mean_kinetic_energy: f64,
    /// How far the nodes get, see `PhysicsStepCompleted::fastest`.
    travel: Travel,
    /// Nodes let go that have not come home; the layout does not rest before they have.
    homing: Homing,

    /// Set when the orchestrator signals the physics loop paused at convergence
    /// (energy plateau / auto-pause). While latched, telemetry reports settled
    /// with the measured-final KE — the loop has stopped calling
    /// `update_settlement`, so this is the only truthful "at rest" signal.
    /// Cleared by any real compute tick (motion resumed) or a resume signal.
    settle_paused: bool,
    /// Rolling step timing (period / kernels+readback / total), logged every STEP_TIMING_WINDOW steps.
    step_timing: StepTiming,
}

/// The pause after so many failures to build an engine: 1 s, doubled each time, at most a minute.
pub(crate) fn engine_retry_pause(failures: u32) -> std::time::Duration {
    std::time::Duration::from_secs((1 << failures.saturating_sub(1).min(6)).min(60))
}

impl ForceComputeActor {
    /// A ForceComputeActor that never tries to build its own GPU context, for
    /// tests that exercise supervision and settings without CUDA.
    #[cfg(test)]
    pub(crate) fn headless() -> Self {
        let mut actor = Self::new();
        actor.builds_own_engine = false;
        actor
    }

    pub fn new() -> Self {
        let initial_params = SimulationParams::default();
        info!(
            "ForceComputeActor::new() — initial params: dt={}, damping={}, repel_k={}, spring_k={}, center_gravity_k={}, max_force={}, max_velocity={}",
            initial_params.dt, initial_params.damping, initial_params.repel_k,
            initial_params.spring_k, initial_params.center_gravity_k,
            initial_params.max_force, initial_params.max_velocity
        );

        Self {
            gpu_state: GPUState::default(),
            shared_context: None,
            simulation_params: initial_params,
            unified_params: SimParams::default(),
            compute_mode: ComputeMode::Basic,
            last_step_duration_ms: 0.0,
            is_computing: false,
            skipped_frames: 0,
            reheat_factor: 0.0,
            anneal_restart: false,
            stability_iterations: 0,
            // Start with warmup so the initial random layout converges while
            // broadcasting position updates.  Without this, the stability check
            // quickly declares equilibrium and stops physics before the graph has
            // time to spread out from its random initial positions.
            // 600 frames (~10s at 60fps) — edge-sparse graphs (e.g. 0 edges)
            // reach equilibrium quickly on repulsion+gravity alone and need more
            // runway before the stability kernel is allowed to halt physics.
            stability_warmup_remaining: WAKE_STEPS,
            graph_service_addr: None,
            cached_constraint_buffer: Vec::new(),
            ontology_constraints: Vec::new(),
            user_constraints: Vec::new(),
            constraints_dirty: false,
            position_velocity_buffer: Vec::with_capacity(10000),
            node_id_buffer: Vec::with_capacity(10000),
            gpu_index_to_node_id: Vec::new(),
            node_population: Vec::new(),
            dag_ranks: Vec::new(),
            graph_adjacency: Vec::new(),
            radial_node_index: std::collections::HashMap::new(),
            holds: HoldRegistry::new(),
            release_settle_until: None,
            pending_impulse: 0.0,
            semantic_engine: crate::gpu::semantic_forces::SemanticForcesEngine::new(),
            semantic_graph: None,
            layout_experiment: None,
            pinned_mask_dirty: false,
            pending_graph_data: None,
            physics_orchestrator_addr: None,
            clustering: None,
            waiting_for_engine: None,
            gpu_self_init_attempts: 0,
            builds_own_engine: true,
            gpu_self_init_last_attempt: None,
            consecutive_bad_frames: 0,
            simulation_halted: false,
            recovery_due: false,
            weights_unsure: false,
            repulsion_unsure: false,
            #[cfg(test)]
            failing_upload: None,
            given_up: false,
            last_good_positions: Vec::new(),
            frozen_centroids: [None; 3],
            laid_out: false,
            layout_file: None,
            saved_layout: None,
            saved_places: Places::new(),
            position_uploads: 0,
            initial_layout_steps: 0,
            params_received: false,
            settle_stable_frames: 0,
            last_mean_kinetic_energy: 0.0,
            travel: Travel::default(),
            homing: Homing::default(),
            settle_paused: false,
            step_timing: StepTiming::default(),
        }
    }

    /// Mean per-node kinetic energy below which a tick counts toward settlement.
    /// Matches the physics `stability_threshold` default (1e-4) — a node barely
    /// drifting. Units: energy per node (`0.5·|v|²`).
    const SETTLE_KE_EPSILON: f64 = 1e-4;

    /// Consecutive sub-epsilon ticks required before the graph is declared
    /// settled. Mirrors the auto-balance `stabilityFrameCount` config (180
    /// frames ≈ 3 s at 60 fps) so REST and auto-balance agree on "settled".
    const SETTLE_FRAME_THRESHOLD: u32 = 180;

    /// Pure settlement-counter transition: the new stable-frame count given the
    /// previous count and this tick's mean per-node KE. A finite sub-epsilon KE
    /// increments the run; anything else (KE at/above epsilon, or a non-finite
    /// skip sentinel like `f64::MAX`) resets it to 0. Actor-free for testing.
    fn next_stable_frames(prev: u32, mean_ke: f64, epsilon: f64) -> u32 {
        if mean_ke.is_finite() && mean_ke < epsilon {
            prev.saturating_add(1)
        } else {
            0
        }
    }

    /// Pure settlement decision. Returns `(is_settled, reported_frame_count)`.
    ///
    /// Two truthful paths to "settled":
    /// - **Paused latch** — the orchestrator declared an energy plateau and
    ///   stopped the loop. Authoritative for this no-cooling FA2 layout, whose
    ///   residual energy never crosses an absolute floor. Reported frame count is
    ///   pinned to the threshold so the readout is self-consistent (settled ⇒
    ///   full rest count).
    /// - **Counter** — enough consecutive sub-epsilon ticks accumulated while the
    ///   loop was still running (covers cooled/quiescent layouts).
    ///
    /// Actor-free for testing.
    fn settled_state(paused: bool, frames: u32, threshold: u32) -> (bool, u32) {
        if paused {
            (true, threshold.max(frames))
        } else {
            (frames >= threshold, frames)
        }
    }

    /// Fold one tick's mean per-node KE into the settlement tracker. Called from
    /// the physics loop after the frame's mean energy is computed. A real compute
    /// tick means the loop is running, so it clears any stale pause latch.
    fn update_settlement(&mut self, mean_ke: f64) {
        self.last_mean_kinetic_energy = mean_ke;
        self.settle_stable_frames =
            Self::next_stable_frames(self.settle_stable_frames, mean_ke, Self::SETTLE_KE_EPSILON);
        self.settle_paused = false;
    }

    /// Latch/unlatch settlement when the orchestrator pauses at convergence or
    /// resumes. On resume a fresh settle cycle begins, so the stale rest count is
    /// dropped; the mean KE is left intact for continuity until the first new
    /// tick overwrites it.
    fn set_settlement_paused(&mut self, paused: bool) {
        self.settle_paused = paused;
        if !paused {
            self.settle_stable_frames = 0;
        }
    }

    /// Shake the layout with random velocities for the next steps and take the temperature back to
    /// its full setting.
    fn reheat(&mut self, factor: f32) {
        self.reheat_factor = factor;
        self.anneal_restart = true;
    }

    /// The forces on the graph changed, so the layout has somewhere to go. Keep the stability gate
    /// from skipping the next `steps` steps, and resume the orchestrator if it auto-paused at
    /// equilibrium. Every writer that changes a force calls this; without it a settled layout
    /// ignores the change until something else disturbs it.
    ///
    /// Not for a write that changes no force (an identical save, a damping override), or a client
    /// that saves on a timer would keep the engine awake for ever. While the layout is frozen the
    /// orchestrator refuses the resume, and the steps are taken when it is switched on again.
    /// Reheat is separate: it adds random velocity, which most changes do not need.
    ///
    /// A layout that ran away starts again from its last good positions. Who gives it new positions
    /// calls `clear_divergence_state` first, or those would be put back over them.
    fn wake(&mut self, reason: &str, steps: u32) {
        self.rearm();
        debug!("ForceComputeActor: waking the layout for {steps} steps ({reason})");
        self.stability_warmup_remaining = self.stability_warmup_remaining.max(steps);
        if let Some(ref orchestrator) = self.physics_orchestrator_addr {
            orchestrator.do_send(crate::actors::messages::ForceResumePhysics {
                reason: reason.to_string(),
            });
        }
    }

    /// Nothing asks for further steps, so a settled layout may be paused: see
    /// `PhysicsStepCompleted::may_rest`.
    fn may_rest(&self, now: Instant) -> bool {
        self.stability_warmup_remaining == 0
            && self.pending_impulse == 0.0
            && !self.holds.any_held()
            && self.homing.nodes.is_empty()
            && self.release_settle_until.is_none_or(|until| now >= until)
            && !self.is_searching_communities()
    }

    /// Whether the step is taken even if the engine finds the graph stable. It does when 1 % of the
    /// nodes or fewer still move, which in a large graph includes one that is on its way home.
    fn bypasses_stability(&self, overrides: &StepOverrides) -> bool {
        overrides.bypass_stability || !self.homing.nodes.is_empty()
    }

    /// The groups a search finds act in the step after it. A busy card is asked again next step.
    fn is_searching_communities(&self) -> bool {
        self.shared_context.as_ref().is_some_and(|ctx| {
            ctx.unified_compute
                .try_lock()
                .map_or(true, |compute| compute.community_search.is_searching())
        })
    }

    /// Ask for steps if the orchestrator has paused the settled layout. A grab asks for them
    /// itself; this is for a hand that goes on with a hold which had expired in the meantime.
    fn resume_if_resting(&self, reason: &str) {
        if !self.settle_paused || self.is_frozen() {
            return;
        }
        if let Some(ref orchestrator) = self.physics_orchestrator_addr {
            orchestrator.do_send(crate::actors::messages::ForceResumePhysics {
                reason: reason.to_string(),
            });
        }
    }

    /// The user's freeze switch (`physics.enabled`) is off and the graph is laid out: no step runs
    /// and no node moves, except a held one (`HELD_NODES_MOVE_WHILE_FROZEN`).
    fn is_frozen(&self) -> bool {
        !self.simulation_params.enabled && self.laid_out
    }

    /// Physics is switched off but the uploaded graph has never been laid out: steps run until
    /// `after_step` ends the initial layout (ADR-2241).
    fn is_arranging(&self) -> bool {
        !self.simulation_params.enabled && !self.laid_out && self.gpu_state.num_nodes > 0
    }

    /// An actor that keeps its layout in the server's data directory.
    pub fn with_saved_layout() -> Self {
        Self {
            layout_file: saved_layout::default_path(),
            ..Self::new()
        }
    }

    /// Write the layout if it has visibly changed. Between frames `last_good_positions` holds
    /// finite physics positions; a tripped breaker leaves the last saved layout in place.
    fn save_layout(&mut self) {
        let (Some(path), Some(graph)) = (&self.layout_file, &self.semantic_graph) else {
            return;
        };
        if self.simulation_halted {
            return;
        }
        let positions: Vec<Vec3> = self.last_good_positions.iter().map(|p| p.1).collect();
        let Some(layout) = SavedLayout::capture(&graph.nodes, &positions, self.is_frozen()) else {
            return;
        };
        if self
            .saved_layout
            .as_ref()
            .is_some_and(|old| !layout.differs_from(old))
        {
            return;
        }
        match saved_layout::write(path, &layout) {
            Ok(()) => {
                debug!(
                    "ForceComputeActor: layout of {} nodes saved",
                    positions.len()
                );
                self.saved_layout = Some(layout);
            }
            Err(e) => warn!("ForceComputeActor: layout not saved: {e}"),
        }
    }

    /// The saved layout, for the first graph this actor gets.
    fn load_saved_layout(&mut self) {
        let Some(path) = &self.layout_file else {
            return;
        };
        self.saved_layout = saved_layout::read(path).unwrap_or_else(|e| {
            warn!("ForceComputeActor: saved layout ignored: {e}");
            None
        });
        self.saved_places = self
            .saved_layout
            .as_ref()
            .map(SavedLayout::places)
            .unwrap_or_default();
    }

    /// The resident positions are only a seed. If physics is off, lay them out once from here.
    fn begin_initial_layout(&mut self) {
        self.laid_out = false;
        self.initial_layout_steps = 0;
        // A breaker tripped by the previous positions would skip every step of these.
        self.clear_divergence_state();
        if !self.is_arranging() {
            return;
        }
        info!("ForceComputeActor: physics is off and the graph is not laid out; running one initial layout");
        self.frozen_centroids = [None; 3];
        self.set_settlement_paused(false);
        self.announce_initial_layout();
    }

    /// Tell the orchestrator, which schedules the steps, whether an initial layout is running.
    fn announce_initial_layout(&self) {
        if let Some(ref orchestrator) = self.physics_orchestrator_addr {
            orchestrator.do_send(crate::actors::messages::InitialLayout {
                running: self.is_arranging(),
            });
        }
    }

    /// Called when a step has finished; `ran` is false if it failed. Ends the initial layout when
    /// the graph is at rest, at the step bound, or when the divergence breaker has stopped it.
    fn after_step(&mut self, ran: bool) {
        self.given_up &= !ran;
        if self.is_frozen() {
            // The switch went off while this step was in flight.
            self.freeze();
            return;
        }
        if !self.is_arranging() {
            return;
        }
        self.initial_layout_steps += u32::from(ran);
        // The counter, not the snapshot: that is also "settled" while the orchestrator pauses.
        let at_rest = self.settle_stable_frames >= Self::SETTLE_FRAME_THRESHOLD;
        if !at_rest && !self.simulation_halted && self.initial_layout_steps < INITIAL_LAYOUT_STEPS {
            return;
        }
        info!(
            "ForceComputeActor: initial layout ended after {} steps (at rest: {}, diverged: {}, kinetic energy per node {:.3}); layout frozen",
            self.initial_layout_steps, at_rest, self.simulation_halted, self.last_mean_kinetic_energy
        );
        self.laid_out = true;
        self.set_settlement_paused(true);
        self.frozen_centroids = [None; 3];
        // From the device, as a graph uploaded during this step has other positions than the step
        // read; after a divergence from the last good frame.
        self.publish_frozen_frame(!self.simulation_halted);
        self.save_layout();
        self.announce_initial_layout();
    }

    /// Latch settlement and publish the frame the layout rests at. Called when the switch goes
    /// off, and again by a step that was in flight at that moment, which would otherwise have
    /// cleared the latch. With a step in flight this only latches: the step publishes.
    fn freeze(&mut self) {
        self.set_settlement_paused(true);
        self.frozen_centroids = [None; 3];
        self.publish_frozen_frame(false);
        if !self.is_computing {
            self.save_layout();
        }
    }

    /// Publish one full snapshot of the frozen layout, with zero velocities. The only source of
    /// position broadcasts while no step runs: it carries the final frame, a graph or position
    /// upload (`from_device`: the resident positions replace the last step's), and each move of
    /// a held node.
    fn publish_frozen_frame(&mut self, from_device: bool) {
        let Some(positions) = self.frozen_frame(from_device) else {
            return;
        };
        if let Some(ref graph_addr) = self.graph_service_addr {
            graph_addr.do_send(crate::actors::messages::UpdateNodePositions {
                positions,
                correlation_id: Some(crate::actors::messaging::MessageId::new()),
            });
        }
    }

    /// The display positions `publish_frozen_frame` sends, or `None` when there is nothing to show
    /// or a step in flight will show it.
    fn frozen_frame(
        &mut self,
        from_device: bool,
    ) -> Option<Vec<(u32, crate::utils::socket_flow_messages::BinaryNodeData)>> {
        if self.is_computing || !self.is_frozen() {
            return None;
        }
        if from_device || self.last_good_positions.len() != self.gpu_index_to_node_id.len() {
            self.last_good_positions = match self.read_resident_positions() {
                Ok(positions) => positions,
                Err(e) => {
                    warn!("ForceComputeActor: frozen layout not published: {e}");
                    return None;
                }
            };
        }
        if self.last_good_positions.is_empty() {
            return None; // no graph yet: its upload publishes
        }
        self.node_id_buffer.clear();
        self.position_velocity_buffer.clear();
        for (id, pos, _) in &self.last_good_positions {
            self.node_id_buffer.push(*id);
            self.position_velocity_buffer.push((*pos, Vec3::ZERO));
        }
        // Fixed before the pins are applied, so that they cannot shift the centres.
        let centroids = self.display_centroids();
        for (i, kept) in self.frozen_centroids.iter_mut().enumerate() {
            if kept.is_none() && self.node_population.iter().any(|p| p.index() == i) {
                *kept = Some(centroids[i]);
            }
        }
        if HELD_NODES_MOVE_WHILE_FROZEN {
            self.sync_pinned_mask();
            self.apply_node_pins();
        }
        for (kept, (pos, vel)) in self
            .last_good_positions
            .iter_mut()
            .zip(&self.position_velocity_buffer)
        {
            (kept.1, kept.2) = (*pos, *vel);
        }

        let layout = LayoutParams::new(
            self.simulation_params.axis_compression_z,
            self.simulation_params.enable_dual_disc_layout,
        );
        project_display_about(
            &mut self.position_velocity_buffer,
            &self.node_population,
            &layout,
            &centroids,
        );
        if HELD_NODES_MOVE_WHILE_FROZEN {
            self.show_pinned_at_pin();
        }
        let (positions, omitted) =
            complete_snapshot(&self.node_id_buffer, &self.position_velocity_buffer);
        if omitted > 0 {
            error!("ForceComputeActor: {omitted} nodes of the frozen layout are not finite and were omitted");
        }
        // The buffer holds physics positions between frames; undo the display projection.
        for (shown, (_, pos, vel)) in self
            .position_velocity_buffer
            .iter_mut()
            .zip(&self.last_good_positions)
        {
            *shown = (*pos, *vel);
        }
        Some(positions)
    }

    /// The physics-space population centres the display is placed about: those of the working
    /// buffer, or the fixed ones of a frozen layout.
    fn display_centroids(&self) -> [Vec3; 3] {
        let mut centroids =
            population_centroids(&self.position_velocity_buffer, &self.node_population);
        for (centroid, frozen) in centroids.iter_mut().zip(self.frozen_centroids) {
            *centroid = frozen.unwrap_or(*centroid);
        }
        centroids
    }

    /// Where the nodes of a layout rest, by the identity that outlives a reload (`metadata_id`;
    /// the numeric ids are renumbered). Nodes that share an identity are matched in graph order.
    fn resting_by_identity(
        graph: &visionclaw_domain::models::graph::GraphData,
        resting: &[(u32, Vec3, Vec3)],
    ) -> Places {
        let mut by_identity = Places::new();
        if graph.nodes.len() != resting.len() {
            return by_identity;
        }
        for (node, (_, pos, _)) in graph.nodes.iter().zip(resting) {
            if !node.metadata_id.is_empty() && pos.is_finite() {
                by_identity
                    .entry(node.metadata_id.clone())
                    .or_default()
                    .push_back(*pos);
            }
        }
        by_identity
    }

    /// The positions the engine holds, by node, at rest. Empty before a graph is uploaded.
    fn read_resident_positions(&self) -> Result<Vec<(u32, Vec3, Vec3)>, String> {
        if self.gpu_state.num_nodes == 0 {
            return Ok(Vec::new());
        }
        let ctx = self.shared_context.as_ref().ok_or("no GPU context")?;
        let mut compute = match ctx.unified_compute.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let (xs, ys, zs) = compute
            .get_node_positions()
            .map_err(|e| format!("position read-back failed: {e}"))?;
        Ok(self
            .gpu_index_to_node_id
            .iter()
            .zip(xs.iter().zip(&ys).zip(&zs))
            .map(|(&id, ((&x, &y), &z))| (id, Vec3::new(x, y, z), Vec3::ZERO))
            .collect())
    }

    /// The engine is there and has stopped after errors: too many failed steps, or a layout that ran
    /// away. Not with physics switched off: then nothing is due, and a changed force starts nothing.
    fn has_failed(&self) -> bool {
        !self.is_frozen() && (self.simulation_halted || self.given_up)
    }

    /// Build the live settlement telemetry snapshot from tracked state.
    fn settlement_snapshot(&self) -> crate::actors::messages::SettlementSnapshot {
        // A frozen layout is at rest whatever the latch says: at start-up the orchestrator resumes
        // the engine after the layout has been put back, which clears the latch.
        let resting = self.settle_paused || (self.is_frozen() && self.gpu_state.num_nodes > 0);
        let (is_settled, stable_frame_count) = Self::settled_state(
            resting,
            self.settle_stable_frames,
            Self::SETTLE_FRAME_THRESHOLD,
        );
        crate::actors::messages::SettlementSnapshot {
            is_settled,
            stable_frame_count,
            kinetic_energy: self.last_mean_kinetic_energy,
            physics_running: self.gpu_state.is_initialized
                && self.gpu_state.num_nodes > 0
                && !resting
                && !self.has_failed(),
            iterations: u64::from(self.gpu_state.iteration_count),
            engine_missing: self.is_without_engine(),
            engine_failed: self.has_failed(),
            switched_off: !self.simulation_params.enabled,
        }
    }

    /// Apply client node pins for the current frame (grab→spring support).
    ///
    /// For every pinned node: overwrite its entry in `position_velocity_buffer`
    /// with the client-supplied position (velocity zeroed) so the broadcast shows
    /// it locked to the hand, then re-upload the full position buffer to the GPU so
    /// the NEXT force step computes neighbour springs against the pinned location.
    /// Non-pinned nodes are re-uploaded with the positions the GPU just integrated
    /// (a no-op for them), so normal integration continues. Cheap host→device copy
    /// (~3·N f32); only runs while at least one node is actively pinned.
    /// Start the post-release settle window if nothing is held any more.
    fn begin_release_settle(&mut self) {
        if !self.holds.any_held() {
            self.release_settle_until = Some(Instant::now() + RELEASE_SETTLE_WINDOW);
        }
    }

    /// Book-keeping after one or more holds ended: refresh the GPU mask for the nodes that
    /// rejoined, give the neighbourhood a tiny one-shot kick, and open the settle window.
    fn after_release(&mut self, outcomes: &[(u32, Release)]) {
        // A node that keeps its pin also changes value in the mask: held to pinned.
        if outcomes.iter().any(|(_, r)| *r != Release::Ignored) {
            self.pinned_mask_dirty = true;
        }
        let rejoined = outcomes.iter().filter(|(_, r)| *r == Release::Rejoined);
        self.homing.let_go(rejoined.map(|(node, _)| *node));
        if outcomes.iter().any(|(_, r)| *r == Release::Rejoined) {
            self.travel = Travel::default();
            self.pending_impulse = self.pending_impulse.max(RELEASE_IMPULSE);
        }
        if outcomes.iter().any(|(_, r)| *r != Release::Ignored) {
            self.begin_release_settle();
            self.resume_if_resting("a node was let go");
        }
    }

    /// Backstop: a hold nobody has written for [`HOLD_EXPIRY`] is released, so a release that was
    /// lost or overtaken by its hold cannot leave the graph bypassing the stability skip, without
    /// reheat and at the raised speed for ever. On a timer, not in the step: with physics off there
    /// are no steps.
    fn expire_holds(&mut self, now: Instant) {
        let mut expired: Vec<(u32, Release)> = Vec::new();
        for (node_id, holder, release) in self.holds.expire(now, HOLD_EXPIRY) {
            expired.push((node_id, release));
            // The orchestrator counts holds too, and never pauses the layout while it knows of one.
            if let Some(ref orchestrator) = self.physics_orchestrator_addr {
                orchestrator.do_send(crate::actors::messages::HoldExpired { node_id, holder });
            }
        }
        if !expired.is_empty() {
            warn!(
                "ForceComputeActor: {} hold(s) expired after {:?} without an update; released",
                expired.len(),
                HOLD_EXPIRY
            );
            self.after_release(&expired);
        }
    }

    /// Build the per-node GPU pinned mask aligned to GPU buffer indices: 0 = free, 1 = an
    /// explicit pin, [`HOLD_MASK_HELD`] = somebody is holding it, whose neighbours follow.
    /// `node_ids[i]` is the graph node ID at GPU index `i`. Pure/actor-free for tests.
    ///
    /// [`HOLD_MASK_HELD`]: crate::utils::unified_gpu_compute::HOLD_MASK_HELD
    fn build_pinned_mask(node_ids: &[u32], holds: &HoldRegistry) -> Vec<i32> {
        node_ids
            .iter()
            .map(|id| match holds.holder_of(*id) {
                Some(_) => crate::utils::unified_gpu_compute::HOLD_MASK_HELD,
                None => i32::from(holds.positions().contains_key(id)),
            })
            .collect()
    }

    /// The `(parent_idx, child_idx)` pairs the DAG ranker layers, mapped from
    /// graph node IDs to GPU indices. An edge whose endpoint is not on the GPU
    /// is skipped. Pure/actor-free for unit testing.
    ///
    /// Only class-subsumption edges qualify ([`Edge::asserts_subsumption`]):
    /// the `hierarchical` label is a force category the ingest also writes for
    /// equivalence, sameAs, sub-property and instance-of, and domain membership
    /// has its own label. Ranking any of those would fabricate layers (ADR-2035,
    /// amended 2026-10-02).
    ///
    /// [`Edge::asserts_subsumption`]: visionclaw_domain::models::edge::Edge::asserts_subsumption
    pub(crate) fn hierarchy_pairs(
        edges: &[visionclaw_domain::models::edge::Edge],
        node_indices: &std::collections::HashMap<u32, usize>,
    ) -> Vec<(usize, usize)> {
        edges
            .iter()
            .filter(|edge| edge.asserts_subsumption())
            .filter_map(|edge| {
                match (
                    node_indices.get(&edge.source),
                    node_indices.get(&edge.target),
                ) {
                    (Some(&child_idx), Some(&parent_idx)) => Some((parent_idx, child_idx)),
                    _ => None,
                }
            })
            .collect()
    }

    /// The links the radial shells go by and the shell of each node: the links of the heights
    /// ([`SemanticForcesEngine::hierarchy`]), ranked by the shortest way from a root.
    ///
    /// [`SemanticForcesEngine::hierarchy`]: crate::gpu::semantic_forces::SemanticForcesEngine::hierarchy
    pub(crate) fn radial_ranks(
        graph: &visionclaw_domain::models::graph::GraphData,
        node_indices: &std::collections::HashMap<u32, usize>,
        num_nodes: usize,
    ) -> (Vec<(usize, usize)>, Vec<f32>) {
        use crate::gpu::semantic_forces::SemanticForcesEngine;
        let (pairs, linked) = SemanticForcesEngine::hierarchy(graph, node_indices, num_nodes);
        let mut names = vec![None; num_nodes];
        for node in &graph.nodes {
            if let Some(&i) = node_indices.get(&node.id) {
                names[i] = Some(SemanticForcesEngine::entry_order(node));
            }
        }
        let mut ranks = Self::compute_dag_ranks(&names, &pairs);
        for (rank, _) in ranks.iter_mut().zip(linked).filter(|(_, linked)| !linked) {
            *rank = -1.0;
        }
        (pairs, ranks)
    }

    /// Compute per-node DAG hierarchy ranks via cycle-safe multi-source BFS over
    /// the directed hierarchy edges (PHASE 2). `hierarchy_edges` are `(parent_idx,
    /// child_idx)` pairs (for `subClassOf`: parent = superclass = edge.target,
    /// child = subclass = edge.source). Roots (rank 0) are hierarchy nodes that
    /// are never a child; BFS assigns rank = depth from the nearest root. Back- and
    /// cross-edges are ignored via the visited set (cycle-safe). Nodes not in any
    /// hierarchy edge get rank `-1.0` (no radial bias applied).
    ///
    /// A cycle that nothing outside it leads to counts as a root at its first node in the order of
    /// `names` (one per node), so its ranks are deterministic rather than empty. Pure/actor-free for unit testing.
    fn compute_dag_ranks<T: Ord>(names: &[T], hierarchy_edges: &[(usize, usize)]) -> Vec<f32> {
        let num_nodes = names.len();
        let mut ranks = vec![-1.0f32; num_nodes];
        if num_nodes == 0 || hierarchy_edges.is_empty() {
            return ranks;
        }

        // Defensive: ignore out-of-range indices.
        let mut pairs = hierarchy_edges.to_vec();
        pairs.retain(|&(parent, child)| parent < num_nodes && child < num_nodes);
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); num_nodes];
        for &(parent, child) in &pairs {
            children[parent].push(child);
        }

        // Multi-source BFS: first visit fixes the (shortest-depth) rank; the
        // visited guard (rank already set) skips back-/cross-edges → cycle-safe.
        let tops = crate::gpu::semantic_forces::SemanticForcesEngine::tops(names, &pairs);
        let mut queue = std::collections::VecDeque::from(tops);
        for &top in &queue {
            ranks[top] = 0.0;
        }
        while let Some(node) = queue.pop_front() {
            for &child in &children[node] {
                if ranks[child] < 0.0 {
                    ranks[child] = ranks[node] + 1.0;
                    queue.push_back(child);
                }
            }
        }

        ranks
    }

    /// ADR-141 P3: BFS hop-distance from `focus` over the undirected `adjacency`
    /// (GPU index → neighbour GPU indices). Used as the radial shell KEY for
    /// RadialMode::Ego. The focus node gets distance `0.0`, each reachable node its
    /// hop count, and unreachable nodes `-1.0` (no radial force, matching the
    /// `dag_radial_bias` key < 0 convention). Pure/actor-free for unit testing.
    fn compute_ego_distances(num_nodes: usize, adjacency: &[Vec<u32>], focus: usize) -> Vec<f32> {
        let mut dist = vec![-1.0f32; num_nodes];
        if focus >= num_nodes {
            return dist;
        }
        let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
        dist[focus] = 0.0;
        queue.push_back(focus);
        while let Some(node) = queue.pop_front() {
            let next = dist[node] + 1.0;
            if let Some(neighbours) = adjacency.get(node) {
                for &n in neighbours {
                    let n = n as usize;
                    if n < num_nodes && dist[n] < 0.0 {
                        dist[n] = next;
                        queue.push_back(n);
                    }
                }
            }
        }
        dist
    }

    /// Rebuild and upload the GPU pinned mask from `holds` when dirty.
    /// Runs once per step (cheap: only rebuilds after a pin/unpin). Indexing
    /// mirrors `apply_node_pins` (`node_id_buffer[idx]` = GPU index idx), so the
    /// mask and the pinned-position rewrite always agree on which node is pinned.
    fn sync_pinned_mask(&mut self) {
        if !self.pinned_mask_dirty {
            return;
        }
        let Some(shared_context) = &self.shared_context else {
            return;
        };
        if self.node_id_buffer.is_empty() {
            return; // No graph uploaded yet; retry on a later step (stay dirty).
        }
        let flags = Self::build_pinned_mask(&self.node_id_buffer, &self.holds);
        let mut unified = match shared_context.unified_compute.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        match unified.upload_pinned_mask(&flags) {
            Ok(()) => {
                self.pinned_mask_dirty = false;
                debug!(
                    "ForceComputeActor: uploaded pinned mask ({} pinned / {} nodes)",
                    self.holds.positions().len(),
                    flags.len()
                );
            }
            Err(e) => warn!("ForceComputeActor: pinned mask upload failed: {}", e),
        }
    }

    /// Overwrite the BROADCAST copy of every pinned node with its pin (display space). Called
    /// after the display projection; the physics state is restored separately before the next
    /// step, so this never reaches the integrator.
    fn show_pinned_at_pin(&mut self) {
        if self.holds.positions().is_empty() {
            return;
        }
        for idx in 0..self
            .node_id_buffer
            .len()
            .min(self.position_velocity_buffer.len())
        {
            if let Some(shown) = self
                .holds
                .positions()
                .get(&self.node_id_buffer[idx])
                .copied()
            {
                self.position_velocity_buffer[idx].0 = shown;
            }
        }
    }

    fn apply_node_pins(&mut self) {
        if self.holds.positions().is_empty() {
            return;
        }

        // Pins are DISPLAY-space positions: they are what a client sent, in the same space it
        // sees positions in. The integrator runs in physics space, so each pin is converted
        // through the exact inverse of the display projection before it is written. Without
        // this a pinned node was displayed at projection(command), not at the command.
        let layout = LayoutParams::new(
            self.simulation_params.axis_compression_z,
            self.simulation_params.enable_dual_disc_layout,
        );
        let populations: &[GraphPopulation] =
            if self.node_population.len() == self.position_velocity_buffer.len() {
                &self.node_population
            } else {
                &[]
            };
        let mode = display_mode(&layout, populations.len());
        let centroids = if mode == DisplayMode::Triangle {
            self.display_centroids()
        } else {
            [Vec3::ZERO; 3]
        };

        let mut any = false;
        for idx in 0..self.node_id_buffer.len() {
            let id = self.node_id_buffer[idx];
            if let Some(shown) = self.holds.positions().get(&id).copied() {
                if idx < self.position_velocity_buffer.len() {
                    let pop = populations
                        .get(idx)
                        .copied()
                        .unwrap_or(GraphPopulation::Knowledge);
                    let physics = unproject_point(shown, pop, &centroids, &layout, mode);
                    self.position_velocity_buffer[idx] = (physics, Vec3::ZERO);
                    any = true;
                }
            }
        }

        if !any {
            return;
        }

        // Re-upload the (pin-corrected) positions so the force kernel sees the pin.
        if let Some(shared_context) = &self.shared_context {
            let n = self.position_velocity_buffer.len();
            let mut xs = Vec::with_capacity(n);
            let mut ys = Vec::with_capacity(n);
            let mut zs = Vec::with_capacity(n);
            for (p, _v) in &self.position_velocity_buffer {
                xs.push(p.x);
                ys.push(p.y);
                zs.push(p.z);
            }
            let unified = match shared_context.unified_compute.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            let mut unified = unified;
            if let Err(e) = unified.update_positions_only(&xs, &ys, &zs) {
                warn!("ForceComputeActor: pin re-upload failed: {}", e);
            }
        }
    }

    /// Give the engine the stored clustering settings, or leave them for the one that comes.
    fn apply_clustering(&self) -> Result<(), String> {
        let (Some(ctx), Some(set)) = (&self.shared_context, &self.clustering) else {
            return Ok(());
        };
        let mut compute = ctx
            .unified_compute
            .lock()
            .map_err(|e| format!("GPU lock poisoned: {}", e))?;
        compute.set_community_detector(&set.algorithm, set.resolution, set.iterations);
        Ok(())
    }

    /// The fallback of ADR-2053: if a graph has waited [`ENGINE_WAIT`] and no engine came from the
    /// supervisor, build one here. Called ten times in that span.
    fn stop_waiting_for_engine(&mut self) {
        if self.shared_context.is_some() || self.pending_graph_data.is_none() {
            self.waiting_for_engine = None;
            return;
        }
        let since = *self.waiting_for_engine.get_or_insert_with(Instant::now);
        if since.elapsed() < ENGINE_WAIT {
            return;
        }
        self.initialize_own_gpu_context();
        self.try_upload_pending_graph_data();
    }

    /// Self-initialize the GPU context by creating a CUDA device, loading PTX modules,
    /// and building a SharedGPUContext directly, outside the supervisor chain
    /// (GPUResourceActor -> GPUManagerActor -> ResourceSupervisor -> PhysicsSupervisor ->
    /// ForceComputeActor). Only for when that chain delivers none: its engine is the one the
    /// analytics share.
    ///
    /// If a SharedGPUContext was already set (e.g., via SetSharedGPUContext from the
    /// supervisor chain), this method is a no-op.
    fn initialize_own_gpu_context(&mut self) {
        if self.shared_context.is_some() {
            trace!("ForceComputeActor: GPU context already present, skipping self-init");
            return;
        }

        if !self.own_engine_due() {
            return;
        }
        self.gpu_self_init_attempts += 1;
        self.gpu_self_init_last_attempt = Some(Instant::now());
        debug!(
            "ForceComputeActor: building an own engine, attempt {}",
            self.gpu_self_init_attempts
        );

        // 1. Create UnifiedGPUCompute engine FIRST — it initializes the cust CUDA context
        //    internally. Creating CudaDevice before this causes a dual-context conflict
        //    where Module::from_ptx() fails with "unknown error".
        let ptx_content = match visionclaw_gpu::ptx_loader::load_ptx_module_sync(
            visionclaw_gpu::ptx_loader::PTXModule::VisionflowUnified,
        ) {
            Ok(c) => c,
            Err(e) => {
                let reason = format!("Failed to load main PTX: {}", e);
                self.notify_gpu_init_failed(reason);
                return;
            }
        };

        let clustering_ptx = match visionclaw_gpu::ptx_loader::load_ptx_module_sync(
            visionclaw_gpu::ptx_loader::PTXModule::GpuClusteringKernels,
        ) {
            Ok(c) => Some(c),
            Err(e) => {
                warn!("ForceComputeActor: Clustering PTX not available: {}", e);
                None
            }
        };

        // ADR-098 D3: the separate ontology_constraints.cu PTX is retired;
        // ontology constraints drive the generic live force_pass_kernel loop.

        let unified_compute =
            match crate::utils::unified_gpu_compute::UnifiedGPUCompute::new_with_modules(
                1000,
                1000,
                &ptx_content,
                clustering_ptx.as_deref(),
            ) {
                Ok(c) => {
                    info!("ForceComputeActor: UnifiedGPUCompute engine created successfully");
                    c
                }
                Err(e) => {
                    let reason = format!("Failed to create UnifiedGPUCompute: {}", e);
                    self.notify_gpu_init_failed(reason);
                    return;
                }
            };

        // 2. Now create CudaDevice — attaches to the already-active primary context
        let device = match CudaDevice::new(0) {
            Ok(d) => {
                info!("ForceComputeActor: CUDA device 0 initialized");
                d
            }
            Err(e) => {
                let reason = format!("Failed to create CUDA device: {}", e);
                self.notify_gpu_init_failed(reason);
                return;
            }
        };

        // 3. Create CUDA stream from the device
        let cuda_stream = match device.fork_default_stream() {
            Ok(s) => s,
            Err(e) => {
                let reason = format!("Failed to create CUDA stream: {}", e);
                self.notify_gpu_init_failed(reason);
                return;
            }
        };

        // 4. Build SharedGPUContext
        let safe_stream = super::cuda_stream_wrapper::SafeCudaStream::new(cuda_stream);

        let shared_context = Arc::new(SharedGPUContext {
            device: device.clone(),
            stream: Arc::new(std::sync::Mutex::new(safe_stream)),
            unified_compute: Arc::new(std::sync::Mutex::new(unified_compute)),
            gpu_access_lock: Arc::new(tokio::sync::RwLock::new(())),
            resource_metrics: Arc::new(std::sync::Mutex::new(
                super::shared::GPUResourceMetrics::default(),
            )),
            operation_batch: Arc::new(std::sync::Mutex::new(Vec::new())),
            batch_timeout: std::time::Duration::from_millis(10),
        });

        self.shared_context = Some(shared_context);
        if let Err(e) = self.apply_clustering() {
            warn!("ForceComputeActor: clustering settings not applied: {e}");
        }
        self.constraints_dirty = true; // a new engine holds no constraints
        self.gpu_state.is_initialized = true;
        info!("ForceComputeActor: GPU context self-initialized successfully — GPU physics enabled");
    }

    /// An attempt is due: the first at once, the next ones after a growing pause, without an end.
    fn own_engine_due(&self) -> bool {
        self.builds_own_engine
            && self.gpu_self_init_last_attempt.is_none_or(|last| {
                last.elapsed() >= engine_retry_pause(self.gpu_self_init_attempts)
            })
    }

    /// No engine, and building one has failed or is not wanted. The layout stands still.
    fn is_without_engine(&self) -> bool {
        self.shared_context.is_none()
            && (self.gpu_self_init_attempts > 0 || !self.builds_own_engine)
    }

    /// Tell the orchestrator. Only the first failure is an error in the log.
    fn notify_gpu_init_failed(&self, reason: String) {
        if self.gpu_self_init_attempts <= 1 {
            error!("ForceComputeActor: no engine: {reason}");
        } else {
            debug!("ForceComputeActor: still no engine: {reason}");
        }
        if let Some(ref orchestrator_addr) = self.physics_orchestrator_addr {
            orchestrator_addr.do_send(crate::actors::messages::GPUInitFailed {
                reason,
                attempts: self.gpu_self_init_attempts,
            });
        }
    }

    /// Forget the saved layout, on disk too.
    fn forget_layout(&mut self) {
        if let Some(Err(e)) = self.layout_file.as_deref().map(saved_layout::remove) {
            warn!("ForceComputeActor: saved layout not removed: {e}");
        }
        self.saved_layout = None;
        self.saved_places.clear();
    }

    /// Upload pending graph data to the GPU compute engine.
    /// Called when both shared_context and pending_graph_data become available.
    fn try_upload_pending_graph_data(&mut self) {
        let emptied = self
            .pending_graph_data
            .as_ref()
            .is_some_and(|g| g.nodes.is_empty());
        if self.semantic_graph.is_some() && emptied {
            // Every page is gone, so none may stay named on disk. An empty graph before the first
            // one says nothing: the server is still loading.
            info!("ForceComputeActor: the graph is empty; layout forgotten");
            self.forget_layout();
            self.semantic_graph = None;
            // Nothing stays pinned, but a hand that goes on dragging must not take what comes next.
            self.holds.renumber(&Default::default(), Instant::now());
            self.homing = Homing::default();
        }
        let first = self.semantic_graph.is_none();
        if first && self.shared_context.is_some() && self.pending_graph_data.is_some() {
            self.load_saved_layout();
        }
        if let Some(kept) = self.upload_pending_graph_data() {
            // With physics off, a graph that is mostly new is laid out, as the first one is. One
            // that keeps most of its nodes stays frozen, or carries on with its initial layout
            // within the same bound, so a run of small changes cannot prolong it. A first graph
            // put back from the saved layout is laid out if that one was frozen.
            let mostly_new = 2 * kept < self.gpu_state.num_nodes as usize;
            let restored = first && kept > 0;
            if restored {
                info!(
                    "ForceComputeActor: {kept} of {} nodes put back where they were",
                    self.gpu_state.num_nodes
                );
                self.laid_out = !mostly_new && self.saved_layout.as_ref().is_some_and(|l| l.frozen);
            }
            if (self.is_frozen() && mostly_new) || (self.is_arranging() && (mostly_new || restored))
            {
                self.begin_initial_layout();
            } else if mostly_new {
                // Physics is on. If a stored "off" follows, this graph is still to be laid out.
                self.laid_out = false;
            }
            // The last step's positions are those of the previous graph. A further upload may come
            // before the next step, and keeps places by these.
            self.last_good_positions = self.read_resident_positions().unwrap_or_default();
            self.clear_divergence_state();
            // Fresh graph data needs a full warmup window so the layout can converge before the
            // stability gate may halt it. A graph with no edges has only repulsion and gravity
            // and looks at rest very early: give it extra runway.
            let edgeless = self.gpu_state.num_edges == 0;
            self.wake(
                "graph uploaded",
                if edgeless { 2 * WAKE_STEPS } else { WAKE_STEPS },
            );
            // No step will publish the new graph while the layout is frozen.
            self.publish_frozen_frame(true);
        }
    }

    /// Returns how many nodes kept their resting place, or `None` if nothing was uploaded.
    fn upload_pending_graph_data(&mut self) -> Option<usize> {
        let (Some(ref ctx), Some(ref graph_data)) =
            (&self.shared_context, &self.pending_graph_data)
        else {
            return None;
        };

        let num_nodes = graph_data.nodes.len();
        let num_edges = graph_data.edges.len();
        if num_nodes == 0 {
            warn!("ForceComputeActor: Skipping graph upload — 0 nodes");
            return None;
        }

        info!(
            "ForceComputeActor: Uploading {} nodes, {} edges to GPU",
            num_nodes, num_edges
        );

        // Build CSR representation, GPU-index-to-node-ID mapping, and population classification
        let mut node_indices = std::collections::HashMap::new();
        self.gpu_index_to_node_id = Vec::with_capacity(num_nodes);
        self.node_population = Vec::with_capacity(num_nodes);
        let mut pop_counts = [0usize; 3]; // [knowledge, ontology, agent]
        for (i, node) in graph_data.nodes.iter().enumerate() {
            node_indices.insert(node.id, i);
            // Use compact wire ID (= GPU index) instead of persistent store ID.
            // This keeps IDs within 26 bits so binary protocol type flags
            // in bits 26-31 don't collide with real node IDs.
            self.gpu_index_to_node_id.push(i as u32);

            // Classify node into graph population for dual-graph X-axis separation.
            // SINGLE SOURCE OF TRUTH: Node::population() reads the authoritative
            // metadata["type"] origin field (node_type is non-classifying elevation
            // scaffold, consulted only as a legacy fallback). Centralised in
            // visionclaw_domain so every reader agrees on a node's population.
            let pop = GraphPopulation::from(node.population());
            match pop {
                GraphPopulation::Knowledge => pop_counts[0] += 1,
                GraphPopulation::Ontology => pop_counts[1] += 1,
                GraphPopulation::Agent => pop_counts[2] += 1,
            }
            self.node_population.push(pop);
        }
        debug!(
            "ForceComputeActor: GPU index→wire_id mapping: 0..{} ({} entries, compact IDs)",
            self.gpu_index_to_node_id.len().saturating_sub(1),
            self.gpu_index_to_node_id.len()
        );
        debug!(
            "ForceComputeActor: Node populations — knowledge: {}, ontology: {}, agent: {}",
            pop_counts[0], pop_counts[1], pop_counts[2]
        );

        // ADR-141 P3: retain node-id → GPU-index map for on-demand radial re-keying
        // (SetRadialLayout resolves a focus node id to its buffer index via this).
        self.radial_node_index = node_indices.clone();

        let mut positions_x: Vec<f32> = graph_data.nodes.iter().map(|n| n.data.x).collect();
        let mut positions_y: Vec<f32> = graph_data.nodes.iter().map(|n| n.data.y).collect();
        let mut positions_z: Vec<f32> = graph_data.nodes.iter().map(|n| n.data.z).collect();

        // The incoming positions are the stored ones, which nothing has laid out. Every node that
        // was already here stays where it is, running or frozen; for the first graph the saved
        // layout says where that is. The new ones are placed once their links are known.
        let mut at_rest = vec![false; num_nodes];
        let mut places = match &self.semantic_graph {
            Some(resident) => Self::resting_by_identity(resident, &self.last_good_positions),
            None => Places::new(),
        };
        let mut saved_places = self.saved_places.clone();
        let mut take = |id: &str| {
            [&mut places, &mut saved_places]
                .into_iter()
                .find_map(|places| places.get_mut(id)?.pop_front())
        };
        for (i, node) in graph_data.nodes.iter().enumerate() {
            if let Some(p) = take(&node.metadata_id) {
                (positions_x[i], positions_y[i], positions_z[i]) = (p.x, p.y, p.z);
                at_rest[i] = true;
            }
        }
        let kept_count = at_rest.iter().filter(|&&kept| kept).count();
        // A population none of whose nodes stayed has no resting centre to keep.
        for (p, kept) in self.frozen_centroids.iter_mut().enumerate() {
            let stayed = at_rest
                .iter()
                .zip(&self.node_population)
                .any(|(&stays, pop)| stays && pop.index() == p);
            if !stayed {
                *kept = None;
            }
        }

        // ADR-2204 D3: the per-edge weights come from the one pure weighting function under the
        // current profile (stored `hierarchyAffinity`, optional dev experiment); the CSR is built
        // from them by the same function a live re-weight uses, so the topology is identical.
        let physics_edges = physics_pairs(
            &graph_data.nodes,
            &graph_data.edges,
            &self.weighting_profile(),
        );
        let Csr {
            row_offsets,
            col_indices,
            weights: edge_weights,
            adjacency: adjacency_lists,
        } = build_csr_from_pairs(num_nodes, &node_indices, &physics_edges);
        let edge_count = col_indices.len() as u32;

        // ADR-141 P3: retain the undirected neighbour indices for the
        // RadialMode::Ego BFS hop-distance (weightless projection of adjacency_lists).
        self.graph_adjacency = adjacency_lists
            .iter()
            .map(|adj| adj.iter().map(|&(t, _w)| t).collect())
            .collect();

        // A few new nodes among kept ones go beside their neighbours. In a mostly new graph the
        // seeds are the better start.
        if 2 * kept_count >= num_nodes && kept_count < num_nodes {
            let mut positions: Vec<Vec3> = (0..num_nodes)
                .map(|i| Vec3::new(positions_x[i], positions_y[i], positions_z[i]))
                .collect();
            let links: Vec<Vec<usize>> = adjacency_lists
                .iter()
                .map(|adj| adj.iter().map(|&(t, _w)| t as usize).collect())
                .collect();
            saved_layout::place_beside_neighbours(&links, &mut at_rest, &mut positions);
            for (i, p) in positions.iter().enumerate() {
                (positions_x[i], positions_y[i], positions_z[i]) = (p.x, p.y, p.z);
            }
        }

        // Place isolated nodes (degree 0) on a spherical shell so they don't
        // clump in the center and obscure community structure of connected nodes.
        // The shell radius is set to 2x the average connected-node distance from origin.
        {
            use rand::Rng;
            let mut rng = rand::thread_rng();

            // Compute average distance of connected nodes from origin
            let mut sum_dist = 0.0f64;
            let mut connected_count = 0usize;
            for (i, adj) in adjacency_lists.iter().enumerate() {
                if !adj.is_empty() {
                    let dx = positions_x[i] as f64;
                    let dy = positions_y[i] as f64;
                    let dz = positions_z[i] as f64;
                    sum_dist += (dx * dx + dy * dy + dz * dz).sqrt();
                    connected_count += 1;
                }
            }
            let avg_dist = if connected_count > 0 {
                sum_dist / connected_count as f64
            } else {
                100.0 // fallback if everything is isolated
            };
            let shell_radius = (avg_dist * 2.0).max(200.0) as f32;

            let mut isolated_count = 0usize;
            for (i, adj) in adjacency_lists.iter().enumerate() {
                if adj.is_empty() && !at_rest[i] {
                    // Fibonacci sphere distribution for even spacing
                    let golden_ratio = (1.0 + 5.0f32.sqrt()) / 2.0;
                    let theta = 2.0 * std::f32::consts::PI * (i as f32) / golden_ratio;
                    let phi = (1.0 - 2.0 * (i as f32 + 0.5) / num_nodes as f32).acos();
                    // Add small random jitter to prevent perfect lattice artifacts
                    let r = shell_radius * (1.0 + rng.gen_range(-0.05f32..0.05f32));
                    positions_x[i] = r * phi.sin() * theta.cos();
                    positions_y[i] = r * phi.sin() * theta.sin();
                    positions_z[i] = r * phi.cos();
                    isolated_count += 1;
                }
            }
            if isolated_count > 0 {
                info!(
                    "ForceComputeActor: Placed {} isolated nodes on spherical shell (radius={:.1})",
                    isolated_count, shell_radius
                );
            }
        }

        // Upload to GPU via shared context (recover from poisoned mutex if needed)
        let mut compute = match ctx.unified_compute.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                error!("ForceComputeActor: GPU mutex was POISONED — a previous GPU operation panicked. Recovering for graph upload, but GPU state may be corrupt.");
                poisoned.into_inner()
            }
        };
        match compute.initialize_graph(
            &row_offsets.iter().map(|&x| x as i32).collect::<Vec<_>>(),
            &col_indices.iter().map(|&x| x as i32).collect::<Vec<_>>(),
            &edge_weights,
            [&positions_x, &positions_y, &positions_z],
            num_nodes,
            edge_count as usize,
        ) {
            Ok(_) => {
                info!("ForceComputeActor: Graph data uploaded to GPU successfully ({} nodes, {} CSR edges)", num_nodes, edge_count);

                // Upload node_graph_id mapping so ClusteringActor's ensure_node_id_map
                // can download it.  With compact IDs (node.id == sequential 0..N-1),
                // this is an identity mapping, but initialize_graph's resize_buffers
                // zeroes the buffer so we must re-upload it explicitly.
                compute.numbering = graph_data.numbering;
                debug!("ForceComputeActor: [DIAG] About to upload node_graph_id ({} entries, buffer len {})",
                      self.gpu_index_to_node_id.len(), compute.node_graph_id.len());
                let mut node_graph_ids: Vec<i32> = self
                    .gpu_index_to_node_id
                    .iter()
                    .map(|&id| id as i32)
                    .collect();
                if !node_graph_ids.is_empty() {
                    use cust::memory::CopyDestination;
                    // Pad to allocated_nodes since device buffer may be overallocated
                    if node_graph_ids.len() < compute.node_graph_id.len() {
                        node_graph_ids.resize(compute.node_graph_id.len(), 0);
                    }
                    if let Err(e) = compute.node_graph_id.copy_from(&node_graph_ids) {
                        error!(
                            "ForceComputeActor: Failed to upload node_graph_id buffer: {}",
                            e
                        );
                    } else {
                        debug!(
                            "ForceComputeActor: Uploaded node_graph_id mapping ({} entries)",
                            node_graph_ids.len()
                        );
                    }
                }
                debug!(
                    "ForceComputeActor: [DIAG] node_graph_id done, about to upload class metadata"
                );

                // Upload each node's domain, for the repulsion by domain.
                if let Some(ref graph_data) = self.pending_graph_data {
                    let mut class_ids = Vec::with_capacity(num_nodes);
                    let class_masses = vec![1.0f32; num_nodes];

                    for node in &graph_data.nodes {
                        let domain = node
                            .metadata
                            .get("source_domain")
                            .map(|s| s.as_str())
                            .unwrap_or("");
                        let id = vault_core::domains::domain_class_id(domain);
                        class_ids.push(id);
                    }

                    if let Err(e) = compute.upload_class_metadata(&class_ids, &class_masses) {
                        warn!("ForceComputeActor: Failed to upload class metadata: {}", e);
                    } else {
                        debug!(
                            "ForceComputeActor: Uploaded class metadata ({} entries)",
                            class_ids.len()
                        );
                    }
                }

                // Per-population spring multipliers → spring_scale buffer. Maps each
                // node's classified population to its independent spring strength so
                // the Knowledge/Ontology/Agent sliders steer layout directly (live in
                // both LinLog and Hooke kernel paths). node_population is populated
                // earlier in this same upload pass.
                if self.node_population.len() == num_nodes {
                    let k = self.simulation_params.spring_k_knowledge;
                    let o = self.simulation_params.spring_k_ontology;
                    let a = self.simulation_params.spring_k_agent;
                    let spring_scales: Vec<f32> = self
                        .node_population
                        .iter()
                        .map(|pop| match pop {
                            GraphPopulation::Knowledge => k,
                            GraphPopulation::Ontology => o,
                            GraphPopulation::Agent => a,
                        })
                        .collect();
                    if let Err(e) = compute.upload_spring_scale(&spring_scales) {
                        warn!("ForceComputeActor: Failed to upload spring_scale: {}", e);
                    } else {
                        debug!(
                            "ForceComputeActor: Uploaded spring_scale (k={:.2} o={:.2} a={:.2}, {} nodes)",
                            k, o, a, spring_scales.len()
                        );
                    }
                }

                // PHASE 2: compute + upload per-node DAG hierarchy ranks for the
                // radial bias force. Ranks come from a cycle-safe BFS over the
                // directed subClassOf-family (Hierarchical) edges: parent =
                // superclass = edge.target, child = subclass = edge.source. Node
                // IDs are mapped to GPU indices via node_indices. Namespace edges
                // are excluded — they group by shared prefix and carry no
                // parent/child direction, so they cannot define a rank. The bias
                // itself stays inert until dagBiasK > 0, so uploading ranks
                // unconditionally is safe and keeps them ready for a later toggle.
                if let Some(ref graph_data) = self.pending_graph_data {
                    let (hierarchy_edges, ranks) =
                        Self::radial_ranks(graph_data, &node_indices, num_nodes);
                    if !hierarchy_edges.is_empty() {
                        let ranked = ranks.iter().filter(|&&r| r >= 0.0).count();
                        let max_rank = ranks.iter().cloned().fold(-1.0f32, f32::max);
                        // ADR-141 P3: cache ranks so SetRadialLayout { DagRank } can
                        // re-key on demand without recomputing.
                        self.dag_ranks = ranks.clone();
                        match compute.upload_node_rank(&ranks) {
                            Ok(()) => info!(
                                "ForceComputeActor: Uploaded DAG ranks — {} hierarchy edges, {} ranked nodes, max rank {}",
                                hierarchy_edges.len(), ranked, max_rank
                            ),
                            Err(e) => warn!("ForceComputeActor: DAG rank upload failed: {}", e),
                        }
                    } else {
                        // No hierarchy → all-unranked cache so a later DagRank re-key
                        // is inert rather than reading a stale prior-graph vec.
                        self.dag_ranks = vec![-1.0; num_nodes];
                        debug!("ForceComputeActor: No hierarchy edges — DAG ranks left at -1 (bias inert)");
                    }
                }

                // ADR-141 P2: compute + upload per-node centered plane offsets for
                // the stratified-plane bias. Each node's population maps to a target
                // Z-plane (Knowledge = -1, Ontology = 0, Agent = +1), so node types
                // separate into parallel horizontal strata. Unknown population = NaN
                // (no force). The bias stays inert until planeBiasK > 0, so uploading
                // planes unconditionally is safe and keeps them ready for a later toggle.
                if self.node_population.len() == num_nodes {
                    let planes: Vec<f32> = self
                        .node_population
                        .iter()
                        .map(|pop| match pop {
                            GraphPopulation::Knowledge => -1.0,
                            GraphPopulation::Ontology => 0.0,
                            GraphPopulation::Agent => 1.0,
                        })
                        .collect();
                    match compute.upload_node_plane(&planes) {
                        Ok(()) => info!(
                            "ForceComputeActor: Uploaded stratified planes for {} nodes",
                            planes.len()
                        ),
                        Err(e) => warn!("ForceComputeActor: node plane upload failed: {}", e),
                    }
                } else {
                    debug!("ForceComputeActor: node_population len mismatch — planes left at NaN (bias inert)");
                }

                // Compute and upload degree weights for degree-weighted gravity.
                // degree_weight[i] = log(1 + degree[i]), where degree is computed
                // from the CSR row_offsets. This causes hubs to be pulled toward
                // the center more strongly and isolates (degree 0) to receive
                // peripheral shell forces instead of uniform centering.
                {
                    let degree_weights: Vec<f32> = (0..num_nodes)
                        .map(|i| {
                            let start = row_offsets[i] as usize;
                            let end = row_offsets[i + 1] as usize;
                            let degree = end - start;
                            (1.0f32 + degree as f32).ln()
                        })
                        .collect();

                    // Normalize so the median-degree node gets weight ~1.0
                    // This preserves the overall gravity magnitude while redistributing it
                    let mut sorted_weights: Vec<f32> = degree_weights
                        .iter()
                        .copied()
                        .filter(|&w| w > 1e-6)
                        .collect();
                    sorted_weights
                        .sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                    let median_weight = if sorted_weights.is_empty() {
                        1.0f32
                    } else {
                        sorted_weights[sorted_weights.len() / 2]
                    };
                    let norm_factor = if median_weight > 1e-6 {
                        1.0 / median_weight
                    } else {
                        1.0
                    };

                    let normalized_weights: Vec<f32> = degree_weights
                        .iter()
                        .map(|&w| if w < 1e-6 { 0.0 } else { w * norm_factor })
                        .collect();

                    let isolated_count = normalized_weights.iter().filter(|&&w| w < 1e-6).count();
                    info!(
                        "ForceComputeActor: Degree weights computed — {} isolated nodes, median_weight={:.3}, norm_factor={:.3}",
                        isolated_count, median_weight, norm_factor
                    );

                    if let Err(e) = compute.upload_degree_weights(&normalized_weights) {
                        warn!("ForceComputeActor: Failed to upload degree weights: {}", e);
                    }

                    // ADR-2204 D4: the FA2 repulsion buffer has one producer, this upload,
                    // filled for the stored `repulsionMode` from the CSR just uploaded. Weights
                    // that cannot give a valid strength fall back to uniform, loudly.
                    let mode = self.simulation_params.repulsion_mode;
                    if let Err(e) = compute.upload_repulsion(mode) {
                        error!(
                            "ForceComputeActor: repulsionMode {:?} not applied ({e:#}); using uniform",
                            mode
                        );
                        if let Err(e) = compute.upload_repulsion(RepulsionMode::Uniform) {
                            warn!("ForceComputeActor: uniform repulsion upload failed: {e:#}");
                        }
                    }

                    if let Err(e) = compute.upload_node_masses(&normalized_weights) {
                        warn!("ForceComputeActor: Failed to upload the node masses: {e:#}");
                    }
                }

                debug!("ForceComputeActor: [DIAG] class metadata done, about to update gpu_state");
                // Derive the ontology metadata for THIS graph and upload it for the semantic
                // forces, configured exactly as the central settings store says. Failure is an
                // error in the log and leaves semantic forces off; there is no fallback.
                refresh_semantic(
                    &mut compute,
                    &mut self.semantic_engine,
                    graph_data,
                    &self.simulation_params.semantic,
                );
                self.semantic_engine
                    .tell_if_too_tall(&self.simulation_params);
                if let Some(before) = &self.semantic_graph {
                    let numbers = new_numbers(before, graph_data);
                    self.holds.renumber(&numbers, Instant::now());
                    self.homing.renumber(&numbers);
                }
                self.semantic_graph = Some(graph_data.clone());
                self.saved_places = saved_places;
                self.position_uploads += 1;

                let was_uninitialized = self.gpu_state.num_nodes == 0;
                self.gpu_state.num_nodes = num_nodes as u32;
                self.gpu_state.num_edges = edge_count;
                self.pending_graph_data = None;

                // The mask goes by index and stays on the device when the graph does not grow, so it
                // is written for every new graph, also when the last pin has just ended: otherwise
                // whatever has its index now would stay fixed. Written HERE, while the `compute`
                // lock is held: a resize zeroes it, and the first step would move pinned nodes.
                // On failure, fall back to the dirty-flag path.
                let flags = Self::build_pinned_mask(&self.gpu_index_to_node_id, &self.holds);
                self.pinned_mask_dirty = match compute.upload_pinned_mask(&flags) {
                    Ok(()) => false,
                    Err(e) => {
                        warn!("ForceComputeActor: pinned mask after a graph upload failed ({e}); the next step tries again");
                        true
                    }
                };

                // If this is the first successful upload (deferred from InitializeGPU
                // because shared_context wasn't available yet), send the GPUInitialized
                // confirmation now so PhysicsOrchestratorActor can start the pipeline.
                if was_uninitialized {
                    if let Some(ref orchestrator_addr) = self.physics_orchestrator_addr {
                        orchestrator_addr.do_send(crate::actors::messages::GPUInitialized);
                        debug!("ForceComputeActor: Deferred GPUInitialized confirmation sent after successful graph upload");
                    }
                }
                Some(kept_count)
            }
            Err(e) => {
                error!("ForceComputeActor: Failed to upload graph to GPU: {}", e);
                None
            }
        }
    }

    fn sync_simulation_to_unified_params(&self, unified_params: &mut SimParams) {
        unified_params.spring_k = self.simulation_params.spring_k;
        unified_params.repel_k = self.simulation_params.repel_k;
        unified_params.damping = self.simulation_params.damping;
        unified_params.dt = self.simulation_params.dt;
        unified_params.max_velocity = self.simulation_params.max_velocity;
        unified_params.center_gravity_k = self.simulation_params.center_gravity_k;

        match self.compute_mode {
            ComputeMode::Basic => {}
            ComputeMode::Advanced => {
                unified_params.temperature = self.simulation_params.temperature;
                unified_params.alignment_strength = self.simulation_params.alignment_strength;
                unified_params.cluster_strength = self.simulation_params.cluster_strength;
            }
            ComputeMode::DualGraph => {
                unified_params.temperature = self.simulation_params.temperature;
                unified_params.alignment_strength = self.simulation_params.alignment_strength;
                unified_params.cluster_strength = self.simulation_params.cluster_strength;
            }
            ComputeMode::Constraints => {
                unified_params.temperature = self.simulation_params.temperature;
                unified_params.alignment_strength = self.simulation_params.alignment_strength;
                unified_params.cluster_strength = self.simulation_params.cluster_strength;
                unified_params.constraint_ramp_frames =
                    self.simulation_params.constraint_ramp_frames;
                unified_params.constraint_max_force_per_node =
                    self.simulation_params.constraint_max_force_per_node;
            }
        }

        trace!("Unified params updated: spring_k={:.3}, repel_k={:.3}, center_gravity_k={:.3}, damping={:.3}",
               unified_params.spring_k, unified_params.repel_k, unified_params.center_gravity_k, unified_params.damping);
    }

    fn iteration_count(&self) -> u32 {
        self.gpu_state.iteration_count
    }

    /// Re-derive the per-edge physics weights for the uploaded graph under `profile` and
    /// upload them (ADR-2204 D3/D7).
    ///
    /// Only the CSR arrays go to the device (`upload_edges_csr`), built by the same stage as the
    /// first upload. Within one weighting mode `row_offsets` and `col_indices` are identical and
    /// only the weights differ; a mode switch changes the topology (one edge per pair), which
    /// `upload_edges_csr` accepts while the edge count fits the allocation. Positions, velocities, warmup, the constraint state and the degree
    /// buffers are not written; the one exception is the repulsion buffer under `repulsionMode`
    /// `strength`, which the CSR upload rewrites from the same weights (an unusable weight set is
    /// refused before anything reaches the device). Before any graph is uploaded there is nothing to do: the first
    /// upload reads the stored profile. A device failure is returned and nothing is recorded.
    fn reweight_edges(&mut self, profile: &WeightingProfile) -> Result<(), String> {
        #[cfg(test)]
        self.fail_upload_if_told("edge weights")?;
        let (Some(graph), Some(ctx)) = (self.semantic_graph.clone(), self.shared_context.clone())
        else {
            return Ok(());
        };
        let node_indices: std::collections::HashMap<u32, usize> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let pairs = physics_pairs(&graph.nodes, &graph.edges, profile);
        let csr = build_csr_from_pairs(graph.nodes.len(), &node_indices, &pairs);
        let row_offsets: Vec<i32> = csr.row_offsets.iter().map(|&x| x as i32).collect();
        let col_indices: Vec<i32> = csr.col_indices.iter().map(|&x| x as i32).collect();
        let mut compute = match ctx.unified_compute.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        compute
            .upload_edges_csr(&row_offsets, &col_indices, &csr.weights)
            .map_err(|e| format!("edge weight upload failed: {e}"))?;
        drop(compute);
        // Evidence mode changes the topology (one edge per pair), so everything derived from the
        // uploaded CSR follows it.
        self.gpu_state.num_edges = csr.col_indices.len() as u32;
        self.graph_adjacency = csr
            .adjacency
            .iter()
            .map(|adj| adj.iter().map(|&(t, _w)| t).collect())
            .collect();
        info!(
            "ForceComputeActor: re-weighted {} CSR edges (mode {:?}, hierarchyAffinity {}, hubDamping {}, experiment {})",
            csr.weights.len(),
            profile.mode,
            profile.hierarchy_affinity,
            profile.hub_damping,
            profile.experiment.is_some()
        );
        Ok(())
    }

    /// Fill the device's repulsion buffer for `mode` (ADR-2204 D4); nothing else on the device
    /// is written. Before any graph is uploaded there is nothing to do: the first upload reads
    /// the stored mode. A device failure (including weights that cannot give a valid strength)
    /// is returned and the stored mode is not changed.
    fn apply_repulsion_mode(&mut self, mode: RepulsionMode) -> Result<(), String> {
        #[cfg(test)]
        self.fail_upload_if_told("repulsion")?;
        let Some(ctx) = self.shared_context.clone() else {
            return Ok(());
        };
        let mut compute = match ctx.unified_compute.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        compute
            .upload_repulsion(mode)
            .map_err(|e| format!("repulsion upload failed: {e:#}"))?;
        info!("ForceComputeActor: repulsionMode {:?} applied", mode);
        Ok(())
    }

    /// Upload the weight inputs `params` changes, both or neither. They are not kernel
    /// parameters, so `same_gpu_inputs` does not see them: the weighting profile (ADR-2204
    /// D3/D5: `hierarchyAffinity`, `weightingMode`, `hubDamping`, `weightMin`, `weightMax`)
    /// re-uploads the CSR, and `repulsionMode` (D4) the one repulsion buffer. Positions and
    /// velocities are not touched and the layout is not reset or reheated.
    ///
    /// A failed upload may leave part of itself on the card, so the previous value is sent
    /// back; one that will not go back is sent again with the next parameters.
    fn upload_weight_inputs(&mut self, params: &SimulationParams) -> Result<(), String> {
        let old_profile = self.weighting_profile();
        let new_profile = params.weighting_profile(self.layout_experiment);
        let old_mode = self.simulation_params.repulsion_mode;
        let reweight = self.weights_unsure || new_profile != old_profile;
        let repulse = self.repulsion_unsure || params.repulsion_mode != old_mode;

        let mut uploaded = Ok(());
        if reweight {
            uploaded = self.reweight_edges(&new_profile);
        }
        let weights_done = uploaded.is_ok();
        if weights_done && repulse {
            uploaded = self.apply_repulsion_mode(params.repulsion_mode);
        }
        if let Err(why) = uploaded {
            if reweight {
                self.weights_unsure = self.reweight_edges(&old_profile).is_err();
            }
            if repulse && weights_done {
                self.repulsion_unsure = self.apply_repulsion_mode(old_mode).is_err();
            }
            return Err(why);
        }

        (self.weights_unsure, self.repulsion_unsure) = (false, false);
        if reweight {
            self.simulation_params.hierarchy_affinity = params.hierarchy_affinity;
            self.simulation_params.weighting_mode = params.weighting_mode;
            self.simulation_params.hub_damping = params.hub_damping;
            self.simulation_params.weight_min = params.weight_min;
            self.simulation_params.weight_max = params.weight_max;
            self.wake("edge weighting", PARAMETER_WAKE_STEPS);
            self.consecutive_bad_frames = 0;
        }
        if repulse {
            self.simulation_params.repulsion_mode = params.repulsion_mode;
            self.wake("repulsion mode", PARAMETER_WAKE_STEPS);
            self.consecutive_bad_frames = 0;
        }
        Ok(())
    }

    #[cfg(test)]
    fn fail_upload_if_told(&mut self, which: &'static str) -> Result<(), String> {
        match &mut self.failing_upload {
            Some((named, times)) if *named == which && *times > 0 => {
                *times -= 1;
                Err(format!("{which} upload failed"))
            }
            _ => Ok(()),
        }
    }

    /// The weighting profile the stored settings and the dev experiment describe.
    fn weighting_profile(&self) -> WeightingProfile {
        self.simulation_params
            .weighting_profile(self.layout_experiment)
    }

    fn update_simulation_parameters(&mut self, params: SimulationParams) {
        debug!("ForceComputeActor: Updating simulation parameters");
        info!(
            "  spring_k: {:.3} -> {:.3}",
            self.simulation_params.spring_k, params.spring_k
        );
        info!(
            "  repel_k: {:.3} -> {:.3}",
            self.simulation_params.repel_k, params.repel_k
        );
        info!(
            "  damping: {:.3} -> {:.3}",
            self.simulation_params.damping, params.damping
        );
        info!(
            "  center_gravity_k: {:.3} -> {:.3}",
            self.simulation_params.center_gravity_k, params.center_gravity_k
        );
        info!(
            "  cluster_strength: {:.3} -> {:.3}",
            self.simulation_params.cluster_strength, params.cluster_strength
        );
        info!(
            "  alignment_strength: {:.3} -> {:.3}",
            self.simulation_params.alignment_strength, params.alignment_strength
        );
        info!(
            "  temperature: {:.4} -> {:.4}",
            self.simulation_params.temperature, params.temperature
        );

        self.simulation_params = params;

        // Sync ALL GPU-relevant fields to unified_params
        {
            let unified_params = &mut self.unified_params;
            unified_params.spring_k = self.simulation_params.spring_k;
            unified_params.repel_k = self.simulation_params.repel_k;
            unified_params.damping = self.simulation_params.damping;
            unified_params.dt = self.simulation_params.dt;
            unified_params.max_velocity = self.simulation_params.max_velocity;
            unified_params.max_force = self.simulation_params.max_force;
            unified_params.center_gravity_k = self.simulation_params.center_gravity_k;
            unified_params.temperature = self.simulation_params.temperature;
            unified_params.cluster_strength = self.simulation_params.cluster_strength;
            unified_params.alignment_strength = self.simulation_params.alignment_strength;
            unified_params.separation_radius = self.simulation_params.separation_radius;
            unified_params.cooling_rate = self.simulation_params.cooling_rate;
            unified_params.warmup_iterations = self.simulation_params.warmup_iterations;
            unified_params.viewport_bounds = self.simulation_params.viewport_bounds;
            unified_params.boundary_damping = self.simulation_params.boundary_damping;
            unified_params.constraint_ramp_frames = self.simulation_params.constraint_ramp_frames;
            unified_params.constraint_max_force_per_node =
                self.simulation_params.constraint_max_force_per_node;
            // Rebuild feature flags from current params
            let new_sim_params = self.simulation_params.to_sim_params();
            unified_params.feature_flags = new_sim_params.feature_flags;
            if let Some(alpha) = self.simulation_params.sssp_alpha {
                unified_params.sssp_alpha = alpha;
            }
        }
    }

    fn get_physics_stats(&self) -> PhysicsStats {
        let (average_velocity, kinetic_energy) = self.calculate_physics_metrics();

        let fps = if self.last_step_duration_ms > 0.0 {
            1000.0 / self.last_step_duration_ms
        } else {
            0.0
        };

        PhysicsStats {
            iteration_count: self.gpu_state.iteration_count,
            gpu_failure_count: self.gpu_state.gpu_failure_count,
            current_params: self.simulation_params.clone(),
            compute_mode: self.compute_mode,
            nodes_count: self.gpu_state.num_nodes,
            edges_count: self.gpu_state.num_edges,

            average_velocity,
            kinetic_energy,
            total_forces: f32::NAN,

            last_step_duration_ms: self.last_step_duration_ms,
            fps,

            num_edges: self.gpu_state.num_edges,
        }
    }

    /// Mean speed and summed kinetic energy, as measured: from the card, or from the last good
    /// frame if the card is busy or cannot be read, or NaN if there is none. Never waits.
    fn calculate_physics_metrics(&self) -> (f32, f32) {
        let now = self
            .shared_context
            .as_ref()
            .and_then(|ctx| lock_unless_busy(&ctx.unified_compute))
            .and_then(|engine| Self::extract_gpu_metrics(&engine));
        now.or_else(|| speed_and_energy(self.last_good_positions.iter().map(|&(_, _, v)| v)))
            .unwrap_or((f32::NAN, f32::NAN))
    }

    fn extract_gpu_metrics(
        engine: &crate::utils::unified_gpu_compute::UnifiedGPUCompute,
    ) -> Option<(f32, f32)> {
        let [mut x, mut y, mut z] = [0; 3].map(|_| vec![0.0f32; engine.num_nodes]);
        engine
            .download_velocities(&mut x, &mut y, &mut z)
            .inspect_err(|e| warn!("ForceComputeActor: velocities not read: {e:#}"))
            .ok()?;
        speed_and_energy((0..x.len()).map(|i| Vec3::new(x[i], y[i], z[i])))
    }

    fn calculate_gpu_utilization(&self, execution_time_ms: f64) -> f32 {
        const TARGET_FRAME_TIME_MS: f64 = 16.67;

        let utilization_percent = (execution_time_ms / TARGET_FRAME_TIME_MS * 100.0) as f32;

        utilization_percent.clamp(0.0, 100.0)
    }

    /// Recover from a tripped divergence circuit breaker.
    ///
    /// Drains the runaway kinetic energy (zero all GPU velocities) and restores
    /// the last-known-good positions to the GPU so the simulation can re-settle
    /// from a sane layout instead of re-exploding. Uses `try_lock` to avoid
    /// blocking the Tokio worker: if the GPU mutex is held this frame,
    /// `recovery_due` stays set and the next step tries again before it runs.
    ///
    /// This does NOT clear `simulation_halted`: re-arming is an explicit action
    /// (`rearm`, `clear_divergence_state`), so a recovered graph stays frozen at
    /// its good positions and never re-broadcasts garbage.
    fn recover_from_divergence(&mut self) {
        let shared_context = match &self.shared_context {
            Some(ctx) => ctx.clone(),
            None => {
                warn!("ForceComputeActor: recover_from_divergence called with no GPU context");
                return;
            }
        };

        let Some(mut unified_compute) = lock_unless_busy(&shared_context.unified_compute) else {
            warn!("ForceComputeActor: GPU mutex busy during divergence recovery — will retry");
            return;
        };
        self.recovery_due = false;

        // 1. Drain kinetic energy: zero all velocities.
        if let Err(e) = unified_compute.reset_velocities() {
            error!(
                "ForceComputeActor: failed to zero velocities during recovery: {}",
                e
            );
        } else {
            info!("ForceComputeActor: divergence recovery — velocities zeroed");
        }

        // 2. Restore last-known-good positions if the GPU buffer size matches.
        if !self.last_good_positions.is_empty() {
            let n = self.last_good_positions.len();
            let mut px = Vec::with_capacity(n);
            let mut py = Vec::with_capacity(n);
            let mut pz = Vec::with_capacity(n);
            for (_id, pos, _vel) in self.last_good_positions.iter() {
                px.push(pos.x);
                py.push(pos.y);
                pz.push(pos.z);
            }
            match unified_compute.upload_positions(&px, &py, &pz) {
                Ok(()) => info!(
                    "ForceComputeActor: divergence recovery — restored {} last-known-good positions",
                    n
                ),
                Err(e) => warn!(
                    "ForceComputeActor: could not restore last-good positions during recovery \
                     (likely a node-count change since last good frame): {}",
                    e
                ),
            }
        }
    }

    /// A new attempt after a layout that ran away: from its last good positions, at rest. While
    /// it is not halted the count of bad frames goes on, or a pin moved often would keep the
    /// breaker from ever tripping.
    fn rearm(&mut self) {
        if self.simulation_halted {
            self.clear_divergence_state();
            self.recovery_due = true;
            self.recover_from_divergence();
        }
    }

    /// Clear divergence/circuit-breaker state and re-arm the simulation.
    /// Called on recovery triggers (e.g. a parameter change) so a previously
    /// halted layout resumes stepping. The positions on the card are kept: who
    /// calls this has just written them, or goes on through `rearm`.
    fn clear_divergence_state(&mut self) {
        if self.simulation_halted || self.consecutive_bad_frames > 0 {
            info!(
                "ForceComputeActor: re-arming simulation (was halted={}, bad_frames={})",
                self.simulation_halted, self.consecutive_bad_frames
            );
        }
        self.simulation_halted = false;
        self.recovery_due = false;
        self.consecutive_bad_frames = 0;
    }

    /// Replace the user source (the user, analytics and orchestrator constraints) and mark
    /// the union for upload. Kept for the writers that predate the split (ADR-2192).
    pub(crate) fn replace_constraint_cache(
        &mut self,
        set: Vec<crate::models::constraints::ConstraintData>,
    ) {
        self.replace_constraint_source(ConstraintSource::User, set);
    }

    /// Replace one constraint source and mark the union of both for upload (ADR-2192). Only
    /// that source changes: switching the ontology constraints off leaves the user set on the
    /// device, and an empty `UpdateConstraints` leaves the ontology set.
    pub(crate) fn replace_constraint_source(
        &mut self,
        source: ConstraintSource,
        set: Vec<crate::models::constraints::ConstraintData>,
    ) {
        let held = match source {
            ConstraintSource::Ontology => &mut self.ontology_constraints,
            ConstraintSource::User => &mut self.user_constraints,
        };
        let changed = *held != set;
        *held = set;
        self.cached_constraint_buffer =
            constraint_union(&self.user_constraints, &self.ontology_constraints);
        self.constraints_dirty = true;
        if changed {
            self.wake("constraints", WAKE_STEPS);
        }
    }

    /// How many constraints of each source the cache holds: (ontology, user).
    pub(crate) fn constraint_source_counts(&self) -> (usize, usize) {
        (self.ontology_constraints.len(), self.user_constraints.len())
    }

    /// Bring `gpu` in line with the cached set: upload it if the engine does not already hold
    /// it, or clear the engine when a writer replaced the cache with the empty set (the stored
    /// ontology-constraint policy switched off, ADR-2192). The decision is
    /// [`constraint_sync_action`]; see it for the cases.
    ///
    /// A step with an unchanged set does no upload work: no clone, no allocation, no
    /// synchronisation. The count compare is an integer read under the lock the caller already
    /// holds. Returns whether the engine was written; on `Err` the set stays pending.
    pub(crate) fn sync_constraints(
        &mut self,
        gpu: &mut crate::utils::unified_gpu_compute::UnifiedGPUCompute,
    ) -> Result<bool, String> {
        match constraint_sync_action(
            self.cached_constraint_buffer.len(),
            self.constraints_dirty,
            gpu.num_constraints,
        ) {
            ConstraintSyncAction::None => {
                // An empty, dirty cache over an empty engine has nothing to do: settle it.
                if self.cached_constraint_buffer.is_empty() {
                    self.constraints_dirty = false;
                }
                Ok(false)
            }
            ConstraintSyncAction::Upload => {
                gpu.set_constraints(self.cached_constraint_buffer.clone())
                    .map_err(|e| format!("Failed to upload ontology constraints to GPU: {}", e))?;
                self.constraints_dirty = false;
                Ok(true)
            }
            ConstraintSyncAction::Clear => {
                gpu.clear_constraints()
                    .map_err(|e| format!("Failed to clear ontology constraints on GPU: {}", e))?;
                self.constraints_dirty = false;
                Ok(true)
            }
        }
    }

    /// Apply ontology-derived constraint forces to the physics simulation: before each step,
    /// upload the cached set if the engine does not hold it (`sync_constraints`). Once uploaded,
    /// the constraints act at their stored strength on every step, held, settling, warming up or
    /// idle; `set_constraints` stamps `activation_frame` once, so the engine's linear ramp-in
    /// (`constraint_ramp_frames`) runs once per upload.
    ///
    /// # Thread Safety
    /// This uses `try_lock()` so it never blocks a Tokio thread. If the GPU mutex is held the
    /// upload waits for the next frame: the set is still pending, so nothing is lost.
    fn apply_ontology_forces(&mut self) -> Result<(), String> {
        trace!("ForceComputeActor: Applying ontology constraint forces");

        // Check if we have a shared context with access to the GPU compute system
        let shared_context = match &self.shared_context {
            Some(ctx) => Arc::clone(ctx),
            None => {
                trace!("ForceComputeActor: No shared context available for ontology forces");
                return Ok(()); // Not an error, just not available yet
            }
        };

        // Nothing cached and nothing pending: nothing to upload or clear.
        if self.cached_constraint_buffer.is_empty() && !self.constraints_dirty {
            return Ok(());
        }

        // Use try_lock() to avoid blocking Tokio threads
        // If the mutex is held by a spawn_blocking task, try again next frame (the set stays pending)
        let mut unified_compute = match shared_context.unified_compute.try_lock() {
            Ok(guard) => guard,
            Err(_) => {
                trace!(
                    "ForceComputeActor: GPU mutex busy, deferring constraint upload to next frame"
                );
                return Ok(()); // Not an error, will retry next frame
            }
        };

        if self.sync_constraints(&mut unified_compute)? {
            debug!(
                "ForceComputeActor: Uploaded {} ontology constraints to GPU",
                self.cached_constraint_buffer.len()
            );
        }

        Ok(())
    }
}

/// The number in `after` of each node of `before` that is still there, by identity. Nodes that
/// share an identity are matched in graph order, as their places are.
fn new_numbers(
    before: &visionclaw_domain::models::graph::GraphData,
    after: &visionclaw_domain::models::graph::GraphData,
) -> std::collections::HashMap<u32, u32> {
    let mut numbers: std::collections::HashMap<&str, std::collections::VecDeque<u32>> =
        Default::default();
    for (i, node) in after.nodes.iter().enumerate() {
        numbers
            .entry(&node.metadata_id)
            .or_default()
            .push_back(i as u32);
    }
    before
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(i, node)| {
            let number = numbers.get_mut(node.metadata_id.as_str())?.pop_front()?;
            Some((i as u32, number))
        })
        .collect()
}

/// Which writer a constraint set came from (ADR-2192). The device holds their union.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConstraintSource {
    /// The reasoner-derived set, governed by `physics.ontologyConstraintsEnabled`.
    Ontology,
    /// User, analytics and orchestrator constraints.
    User,
}

/// The device set: the user constraints, then the ontology constraints.
pub(crate) fn constraint_union(
    user: &[crate::models::constraints::ConstraintData],
    ontology: &[crate::models::constraints::ConstraintData],
) -> Vec<crate::models::constraints::ConstraintData> {
    let mut all = Vec::with_capacity(user.len() + ontology.len());
    all.extend_from_slice(user);
    all.extend_from_slice(ontology);
    all
}

/// What [`ForceComputeActor::sync_constraints`] does to the engine before a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConstraintSyncAction {
    /// The engine already holds the cached set (or there is nothing to change).
    None,
    /// Upload the cached set.
    Upload,
    /// Clear the engine's constraint set.
    Clear,
}

/// Decide how to bring the engine in line with the cached constraint set.
///
/// - A non-empty cache is uploaded when it is pending (`dirty`: a writer replaced it, or the GPU
///   context is new) or when the engine's resident count differs (the engine dropped its
///   constraints, for instance after a failed resize rebuild, or another writer replaced them).
/// - An empty cache clears the engine only when it is pending and the engine still holds
///   constraints: a writer explicitly replaced the set with nothing (ADR-2192, the stored policy
///   switched the ontology constraints off). Before that rule an empty cache uploaded nothing,
///   so the engine kept, or got back, the old set: the cached copy was re-uploaded whenever the
///   resident count differed from it.
/// - An empty cache that is not pending never clears: the actor did not ask for it, and another
///   writer may own the engine's set.
pub(crate) fn constraint_sync_action(
    cached: usize,
    dirty: bool,
    resident: usize,
) -> ConstraintSyncAction {
    if cached == 0 {
        if dirty && resident > 0 {
            ConstraintSyncAction::Clear
        } else {
            ConstraintSyncAction::None
        }
    } else if dirty || resident != cached {
        ConstraintSyncAction::Upload
    } else {
        ConstraintSyncAction::None
    }
}

impl Default for ForceComputeActor {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for ForceComputeActor {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("ForceComputeActor: Started — waiting for the supervisor's GPU context");

        ctx.run_interval(ENGINE_WAIT / 10, |actor, _| actor.stop_waiting_for_engine());
        ctx.run_interval(LAYOUT_SAVE_INTERVAL, |actor, _| actor.save_layout());
        ctx.run_interval(HOLD_EXPIRY / 5, |actor, _| {
            actor.expire_holds(Instant::now())
        });
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        self.save_layout();
        info!("[ForceComputeActor] Stopped — cleaning up CUDA stability buffers");

        // Drop the shared GPU context reference. When the last Arc<SharedGPUContext>
        // drops, the CudaDevice and all associated DeviceBuffers (positions,
        // velocities, forces, CSR edges, and the stability scratch buffers
        // partial_kinetic_energy / active_node_count / should_skip_physics owned
        // by UnifiedGPUCompute) are freed by the CUDA driver context teardown.
        if self.shared_context.take().is_some() {
            info!("[ForceComputeActor] Released SharedGPUContext reference");
        }
    }
}

// === Message Handlers ===

impl Handler<ComputeForces> for ForceComputeActor {
    type Result = ResponseActFuture<Self, Result<(), String>>;

    fn handle(&mut self, _msg: ComputeForces, _ctx: &mut Self::Context) -> Self::Result {
        // Helper: notify orchestrator on early exit so the pipeline doesn't stall.
        macro_rules! notify_skip {
            ($self:ident) => {
                if let Some(ref orch_addr) = $self.physics_orchestrator_addr {
                    orch_addr.do_send(crate::actors::messages::PhysicsStepCompleted {
                        step_duration_ms: 0.0,
                        nodes_broadcast: 0,
                        iteration: $self.gpu_state.iteration_count,
                        kinetic_energy: f64::MAX, // Unknown — don't trigger false convergence
                        skipped: true, // benign skip, NOT a GPU failure — must not trip the breaker
                        may_rest: false,
                        fastest: f32::INFINITY,
                    });
                }
            };
        }

        // The freeze switch is off-limits to every caller, not only the orchestrator's scheduler.
        if self.is_frozen() {
            notify_skip!(self);
            return Box::pin(futures::future::ready(Ok(())).into_actor(self));
        }

        // Circuit breaker: if the simulation has been halted due to sustained
        // divergence, do not step the GPU or broadcast. The layout is frozen at
        // the last-known-good positions until a recovery (UpdateSimulationParams
        // or an explicit reset) re-arms it.
        if self.simulation_halted {
            self.skipped_frames += 1;
            if self.skipped_frames.is_multiple_of(300) {
                error!(
                    "ForceComputeActor: simulation HALTED (divergence circuit breaker tripped) — \
                     stepping suspended, last-known-good positions retained. \
                     Apply a parameter change to recover."
                );
            }
            notify_skip!(self);
            return Box::pin(futures::future::ready(Ok(())).into_actor(self));
        }

        if self.recovery_due {
            self.recover_from_divergence();
            if self.recovery_due {
                notify_skip!(self);
                return Box::pin(futures::future::ready(Ok(())).into_actor(self));
            }
        }

        // Early checks that don't need async
        if self.gpu_state.is_gpu_overloaded() {
            self.skipped_frames += 1;
            if self.skipped_frames.is_multiple_of(60) {
                debug!("ForceComputeActor: Skipped {} frames due to GPU overload (utilization: {:.1}%, concurrent ops: {})",
                      self.skipped_frames, self.gpu_state.get_average_utilization(), self.gpu_state.concurrent_access_count);
            }
            notify_skip!(self);
            return Box::pin(futures::future::ready(Ok(())).into_actor(self));
        }

        if self.is_computing {
            self.skipped_frames += 1;
            if self.skipped_frames.is_multiple_of(60) {
                info!(
                    "ForceComputeActor: Skipped {} frames due to ongoing GPU computation",
                    self.skipped_frames
                );
            }
            notify_skip!(self);
            return Box::pin(futures::future::ready(Ok(())).into_actor(self));
        }

        let shared_context = match &self.shared_context {
            Some(ctx) => ctx.clone(),
            None => {
                if self.skipped_frames.is_multiple_of(300) {
                    error!(
                        "ForceComputeActor: step asked for without a GPU context (frame {})",
                        self.skipped_frames
                    );
                }
                self.skipped_frames += 1;
                notify_skip!(self);
                return Box::pin(
                    futures::future::ready(Err("GPU context not initialized".to_string()))
                        .into_actor(self),
                );
            }
        };

        // Guard: skip compute when graph data hasn't been uploaded to GPU yet
        if self.gpu_state.num_nodes == 0 {
            if self.skipped_frames.is_multiple_of(60) {
                debug!("ForceComputeActor: Skipping compute — no graph data uploaded to GPU yet (waiting for InitializeGPU)");
            }
            self.skipped_frames += 1;
            notify_skip!(self);
            return Box::pin(futures::future::ready(Ok(())).into_actor(self));
        }

        self.is_computing = true;
        self.gpu_state
            .start_operation(GPUOperation::ForceComputation);

        // Apply ontology forces before async GPU access
        if let Err(e) = self.apply_ontology_forces() {
            warn!("ForceComputeActor: Failed to apply ontology forces: {}", e);
        }

        let step_start = Instant::now();
        self.step_timing.begin(step_start);
        let correlation_id = CorrelationId::new();
        let iteration = self.iteration_count();

        if iteration.is_multiple_of(60) {
            debug!(
                "ForceComputeActor: Computing forces (iteration {}), nodes: {}",
                iteration, self.gpu_state.num_nodes
            );
        }

        // Log telemetry event
        if let Some(logger) = get_telemetry_logger() {
            let event = TelemetryEvent::new(
                correlation_id.clone(),
                LogLevel::DEBUG,
                "gpu_compute",
                "force_computation_start",
                &format!(
                    "Starting force computation iteration {} for {} nodes",
                    iteration, self.gpu_state.num_nodes
                ),
                "force_compute_actor",
            )
            .with_metadata("iteration", serde_json::json!(iteration))
            .with_metadata("node_count", serde_json::json!(self.gpu_state.num_nodes))
            .with_metadata("edge_count", serde_json::json!(self.gpu_state.num_edges))
            .with_metadata(
                "compute_mode",
                serde_json::json!(format!("{:?}", self.compute_mode)),
            );

            logger.log_event(event);
        }

        // Capture values needed for async block
        let overrides = step_overrides(
            self.stability_warmup_remaining,
            self.holds.any_held(),
            self.release_settle_until,
            Instant::now(),
            self.simulation_params.damping,
            self.simulation_params.global_speed,
            self.reheat_factor,
        );
        let elastic_overlay = overrides.elastic_overlay;
        let hold_springs = overrides.hold_springs;
        let mut sim_params = self.simulation_params.clone();
        sim_params.damping = overrides.damping;
        sim_params.global_speed = overrides.global_speed;
        let stability_bypass = self.bypasses_stability(&overrides);
        if self.stability_warmup_remaining > 0 {
            self.stability_warmup_remaining -= 1;
        }
        let reheat_factor = overrides.reheat;
        let impulse = std::mem::take(&mut self.pending_impulse);
        let anneal_restart = std::mem::take(&mut self.anneal_restart);
        let current_iteration = self.gpu_state.iteration_count;
        let uploads_before = self.position_uploads;

        // Log GPU params on first iteration to verify non-zero values
        if current_iteration == 0 {
            info!(
                "ForceComputeActor: FIRST GPU step — dt={}, damping={}, repel_k={}, spring_k={}, center_gravity_k={}, stability_bypass={}",
                sim_params.dt, sim_params.damping, sim_params.repel_k,
                sim_params.spring_k, sim_params.center_gravity_k, stability_bypass
            );
        }

        // Use spawn_blocking to prevent Tokio thread starvation from blocking mutex locks
        // GPU operations are inherently blocking (waiting for GPU kernels), so we move them
        // to the blocking thread pool to keep async executor threads responsive
        let fut = async move {
            // Acquire GPU access asynchronously (this uses tokio::sync::RwLock - non-blocking)
            let gate_wait = Instant::now();
            let _gpu_guard = match shared_context.acquire_gpu_access().await {
                Ok(guard) => guard,
                Err(e) => {
                    let error_msg = format!("Failed to acquire GPU lock: {}", e);
                    return Err(error_msg);
                }
            };

            add_phase(0, gate_wait);

            // Clone Arc for move into spawn_blocking
            let unified_compute_arc = shared_context.unified_compute.clone();

            // Move blocking GPU operations to dedicated blocking thread pool
            // This prevents std::sync::Mutex::lock() from blocking Tokio worker threads
            let blocking_result = tokio::task::spawn_blocking(move || {
                let mutex_wait = Instant::now();
                let mut unified_compute = match unified_compute_arc.lock() {
                    Ok(guard) => guard,
                    Err(poisoned) => {
                        error!("ForceComputeActor: GPU mutex was POISONED by previous panic — recovering for physics step. GPU state may be corrupt.");
                        poisoned.into_inner()
                    }
                };

                if anneal_restart {
                    unified_compute.restart_annealing();
                }
                if reheat_factor > 0.0 {
                    // Debug, not info: this runs once per step for minutes after a settings
                    // change, and at info it buried every other line of the log.
                    debug!(
                        "Reheating physics with factor {:.2} to break equilibrium after parameter change",
                        reheat_factor
                    );
                }
                for factor in [reheat_factor, impulse] {
                    if factor > 0.0 && velocity_carries_over(&sim_params, elastic_overlay) {
                        if let Err(e) = unified_compute.inject_velocity_perturbation(factor) {
                            warn!("Failed to inject velocity perturbation: {}", e);
                        }
                    }
                }

                add_phase(1, mutex_wait);
                let exec_timer = Instant::now();
                unified_compute.set_hold_overlay(elastic_overlay);
                unified_compute.set_hold_springs(hold_springs);
                let gpu_result = unified_compute.execute_physics_step_with_bypass(&sim_params, stability_bypass);
                add_phase(2, exec_timer);
                let execution_duration = step_start.elapsed().as_secs_f64() * 1000.0;

                // Get positions and velocities for broadcast
                let read_timer = Instant::now();
                let positions_result = unified_compute.get_node_positions();
                let velocities_result = unified_compute.get_node_velocities();
                add_phase(3, read_timer);

                Ok((gpu_result, execution_duration, positions_result, velocities_result))
            }).await;

            // Handle spawn_blocking join result
            match blocking_result {
                Ok(inner_result) => inner_result.map(
                    |(gpu_result, execution_duration, positions_result, velocities_result)| {
                        (
                            gpu_result,
                            execution_duration,
                            positions_result,
                            velocities_result,
                            correlation_id,
                            iteration,
                            step_start,
                        )
                    },
                ),
                Err(join_err) => Err(format!("GPU blocking task panicked: {}", join_err)),
            }
        };

        Box::pin(fut.into_actor(self).map(move |result, actor, _ctx| {
            let outcome = match result {
                Ok((gpu_result, execution_duration, positions_result, velocities_result, _correlation_id, _iteration, step_start)) => {
                    // Decay reheat factor gradually over ~30 steps so the layout has
                    // enough iterations to explore structure before settling. Multiply
                    // by 0.95 each step: step 0: 1.0, step 10: 0.60, step 20: 0.36,
                    // step 30: 0.21, step 50: 0.08 → cleared.
                    // (Previously 0.7x which decayed in ~10 steps — too fast for
                    // 2000+ node graphs to find community structure.)
                    if actor.reheat_factor > 0.0 {
                        // Decay 0.997 gives a ~230-step half-life: a reheat of 1.0 sustains
                        // ~21s at 60fps before hitting the 0.02 floor — matched to the 30s
                        // stability_warmup_remaining window. The previous 0.985 (~46-step
                        // half-life) burned out in ~4s, so the orchestrator's settle
                        // detector paused physics before a new equilibrium could form and
                        // every slider change looked dead at deep convergence.
                        actor.reheat_factor *= 0.997;
                        if actor.reheat_factor < 0.02 {
                            actor.reheat_factor = 0.0;
                        }
                    }
                    actor.stability_iterations += 1;
                    actor.last_step_duration_ms = execution_duration as f32;

                    match gpu_result {
                        Ok(_) => {
                            let gpu_utilization = actor.calculate_gpu_utilization(execution_duration);
                            actor.gpu_state.record_utilization(gpu_utilization);

                            if let Some(ctx) = &actor.shared_context {
                                if let Err(e) = ctx.update_utilization(gpu_utilization) {
                                    log::warn!("Failed to update shared GPU utilization metrics: {}", e);
                                }
                            }

                            // Log telemetry
                            if let Some(logger) = get_telemetry_logger() {
                                let gpu_memory_mb = (actor.gpu_state.num_nodes as f32 * 48.0 +
                                                    actor.gpu_state.num_edges as f32 * 24.0) / (1024.0 * 1024.0);

                                logger.log_gpu_execution(
                                    "force_computation_kernel",
                                    actor.gpu_state.num_nodes,
                                    execution_duration,
                                    gpu_memory_mb
                                );
                            }

                            // Mean kinetic energy per node. A failed read-back leaves no new
                            // figure, so the last one stands.
                            let mut mean_energy = actor.last_mean_kinetic_energy;

                            // Process positions for broadcast
                            // Process them only if they are still of this graph: it may have been
                            // replaced, or its layout reset, while the step ran.
                            let current = actor.position_uploads == uploads_before;
                            if let (true, Ok((pos_x, pos_y, pos_z)), Ok((vel_x, vel_y, vel_z))) =
                                (current, positions_result, velocities_result) {

                                // Reuse pre-allocated buffers to avoid 60Hz allocations
                                actor.position_velocity_buffer.clear();
                                actor.node_id_buffer.clear();

                                // Guard: GPU may have resized during graph reload.
                                // Clamp iteration count to the id map to prevent
                                // out-of-bounds access on gpu_index_to_node_id.
                                let usable_len = pos_x.len().min(pos_y.len()).min(pos_z.len())
                                    .min(vel_x.len()).min(vel_y.len()).min(vel_z.len());

                                if usable_len == 0 {
                                    warn!("ForceComputeActor: GPU returned 0-length position arrays — skipping broadcast");
                                } else {
                                    if usable_len != actor.gpu_index_to_node_id.len() {
                                        warn!(
                                            "ForceComputeActor: GPU buffer size ({}) != node id map size ({}) — clamping to min",
                                            usable_len, actor.gpu_index_to_node_id.len()
                                        );
                                    }
                                    let safe_len = usable_len.min(actor.gpu_index_to_node_id.len());

                                    // Reserve capacity if graph grew beyond initial allocation
                                    if safe_len > actor.position_velocity_buffer.capacity() {
                                        actor.position_velocity_buffer.reserve(safe_len - actor.position_velocity_buffer.capacity());
                                        actor.node_id_buffer.reserve(safe_len - actor.node_id_buffer.capacity());
                                    }

                                    for i in 0..safe_len {
                                        let position = Vec3::new(pos_x[i], pos_y[i], pos_z[i]);
                                        let velocity = Vec3::new(vel_x[i], vel_y[i], vel_z[i]);
                                        actor.position_velocity_buffer.push((position, velocity));
                                        let node_id = actor.gpu_index_to_node_id.get(i).copied().unwrap_or(i as u32);
                                        actor.node_id_buffer.push(node_id);
                                    }

                                // Grab→spring: hold any client-pinned (dragged) nodes at
                                // their client position and push those positions back to the
                                // GPU so the NEXT force step relaxes their neighbours around
                                // the moved node. Runs before the display-only projection
                                // (which is undone before the next step), so the re-uploaded
                                // buffer carries true physics positions with the pin applied.
                                // Upload the GPU pinned mask if pins changed, so the
                                // integrate kernel holds pinned nodes (skips their
                                // integration) while they still exert forces. Must run
                                // before apply_node_pins so the mask is live for the
                                // position rewrite + next force step.
                                actor.sync_pinned_mask();
                                actor.apply_node_pins();

                                // Two complementary Z controls:
                                //  * `axis_compression_z` (clamped) is the continuous
                                //    Z-scale, applied ALWAYS as the Z multiplier — 1.0 = no
                                //    compression (fully 3D, default). It drives the disc
                                //    face thinness when dual-disc is on, and squashes the
                                //    plain 3D layout when it is off.
                                //  * the ADR-2135 triangle is always on (operator decision
                                //    2026-10-08): knowledge, ontology (and, client-side, the
                                //    memory cloud) on the vertices of a ground-plane triangle
                                //    at the fixed separation, agents at the centroid drifting
                                //    towards the graphs they work on. Dual-disc adds the rim
                                //    clamp. See display_projection.rs.
                                let layout = LayoutParams::new(
                                    actor.simulation_params.axis_compression_z,
                                    actor.simulation_params.enable_dual_disc_layout,
                                );
                                // Once-per-300-iter diagnostic to verify the params reach this site.
                                if actor.gpu_state.iteration_count % 300 == 0 && !actor.node_population.is_empty() {
                                    debug!(
                                        "ForceComputeActor: triangle projection iter={} separation={:.1} face_scale={:.2} dual_disc={} populations={}",
                                        actor.gpu_state.iteration_count, visionclaw_tri_layout::SEPARATION, layout.face_scale,
                                        layout.dual_disc, actor.node_population.len()
                                    );
                                }
                                // NOTE: projection is applied DISPLAY-ONLY, after the
                                // divergence guard and last-known-good capture, then undone
                                // before the next physics step (see below). It must NOT feed
                                // back into the simulation buffer: doing so makes the 56k
                                // KG<->ontology cross-links (restLength ~30) span the full
                                // separation gap every frame and yank both populations back
                                // together, so the discs never actually separate.

                                // ---------------------------------------------------------
                                // Divergence guard: detect corrupted/exploding GPU output
                                // BEFORE broadcasting. Three failure modes are caught:
                                //   1. NaN/Inf in positions OR velocities (corrupt state).
                                //   2. Position beyond MAX_COORD on any axis (runaway).
                                //   3. Velocity magnitude beyond MAX_VELOCITY_MAGNITUDE.
                                // A frame failing any of these is "bad": its positions are
                                // never broadcast (clients would see infinity), the last
                                // known-good frame is re-broadcast instead, and the circuit
                                // breaker counter advances. After MAX_CONSECUTIVE_BAD_FRAMES
                                // the simulation halts and recovery resets velocities.
                                // ---------------------------------------------------------
                                let mut nan_count = 0usize;
                                let mut oob_count = 0usize;
                                for (p, v) in actor.position_velocity_buffer.iter() {
                                    if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite()
                                        || !v.x.is_finite() || !v.y.is_finite() || !v.z.is_finite()
                                    {
                                        nan_count += 1;
                                    } else if p.x.abs() > MAX_COORD || p.y.abs() > MAX_COORD || p.z.abs() > MAX_COORD
                                        || v.length() > MAX_VELOCITY_MAGNITUDE
                                    {
                                        oob_count += 1;
                                    }
                                }

                                // Average kinetic energy of this frame (used both as a
                                // divergence signal and reported to the orchestrator).
                                let frame_ke: f64 = if actor.position_velocity_buffer.is_empty() {
                                    0.0
                                } else {
                                    let total: f64 = actor.position_velocity_buffer.iter()
                                        .map(|(_p, v)| 0.5 * (v.x as f64 * v.x as f64
                                            + v.y as f64 * v.y as f64
                                            + v.z as f64 * v.z as f64))
                                        .sum();
                                    total / actor.position_velocity_buffer.len() as f64
                                };
                                mean_energy = frame_ke;
                                let ke_diverged = !frame_ke.is_finite() || frame_ke > MAX_KINETIC_ENERGY;

                                let frame_is_bad = nan_count > 0 || oob_count > 0 || ke_diverged;

                                if frame_is_bad {
                                    actor.travel = Travel::default();
                                    actor.homing.from.clear();
                                    actor.consecutive_bad_frames += 1;
                                    error!(
                                        "[ForceComputeActor] Divergent frame at iter {} \
                                         (nan/inf={}, out-of-bounds={}, ke={:.3e}, ke_diverged={}) \
                                         — skipping broadcast, re-using last-known-good. \
                                         Consecutive bad frames: {}/{}",
                                        actor.gpu_state.iteration_count,
                                        nan_count, oob_count, frame_ke, ke_diverged,
                                        actor.consecutive_bad_frames, MAX_CONSECUTIVE_BAD_FRAMES
                                    );

                                    // Re-broadcast the last known-good positions so clients
                                    // hold a sane layout instead of receiving garbage. Only
                                    // possible once we have captured at least one good frame.
                                    if !actor.last_good_positions.is_empty() {
                                        {
                                            let mut node_updates =
                                                Vec::with_capacity(actor.last_good_positions.len());
                                            // Apply the IDENTICAL display projection as the healthy
                                            // path to a copy of the last-known-good layout, so a bad
                                            // frame never briefly re-orients or collapses the layout.
                                            let mut fallback = actor.last_good_positions.clone();
                                            project_display(&mut fallback, &actor.node_population, &layout);
                                            for (node_id, pos, vel) in fallback.iter() {
                                                node_updates.push((*node_id, BinaryNodeDataClient::new(
                                                    *node_id,
                                                    glam_to_vec3data(*pos),
                                                    glam_to_vec3data(*vel),
                                                )));
                                            }
                                            if let Some(ref graph_addr) = actor.graph_service_addr {
                                                graph_addr.do_send(crate::actors::messages::UpdateNodePositions {
                                                    positions: node_updates,
                                                    correlation_id: Some(crate::actors::messaging::MessageId::new()),
                                                });
                                            }
                                        }
                                    }

                                    // Trip the circuit breaker on sustained divergence.
                                    if actor.consecutive_bad_frames >= MAX_CONSECUTIVE_BAD_FRAMES {
                                        actor.simulation_halted = true;
                                        error!(
                                            "[ForceComputeActor] CIRCUIT BREAKER TRIPPED at iter {} — \
                                             {} consecutive divergent frames. HALTING simulation. \
                                             Velocities will be zeroed and last-known-good positions \
                                             restored to the GPU on next recovery.",
                                            actor.gpu_state.iteration_count, actor.consecutive_bad_frames
                                        );
                                        actor.recover_from_divergence();
                                    }
                                    // Skip all normal broadcast logic for this frame.
                                } else {

                                // Frame is good. Defensive clamp as a backstop (no-op for the
                                // healthy ~±2400 range) so any value that slipped just past a
                                // GPU-side clamp is corrected before it is stored/broadcast.
                                for (pos, vel) in actor.position_velocity_buffer.iter_mut() {
                                    pos.x = pos.x.clamp(-MAX_COORD, MAX_COORD);
                                    pos.y = pos.y.clamp(-MAX_COORD, MAX_COORD);
                                    pos.z = pos.z.clamp(-MAX_COORD, MAX_COORD);
                                    let speed = vel.length();
                                    if speed > MAX_VELOCITY_MAGNITUDE {
                                        *vel *= MAX_VELOCITY_MAGNITUDE / speed;
                                    }
                                }

                                // Reset the divergence counter — we have a healthy frame.
                                actor.consecutive_bad_frames = 0;

                                // Snapshot this frame as the last-known-good layout for
                                // recovery / bad-frame fallback. Reuse the buffer capacity.
                                actor.last_good_positions.clear();
                                if actor.last_good_positions.capacity() < actor.position_velocity_buffer.len() {
                                    actor.last_good_positions.reserve(
                                        actor.position_velocity_buffer.len() - actor.last_good_positions.capacity()
                                    );
                                }
                                for idx in 0..actor.position_velocity_buffer.len() {
                                    let node_id = actor.node_id_buffer[idx];
                                    let (pos, vel) = actor.position_velocity_buffer[idx];
                                    actor.last_good_positions.push((node_id, pos, vel));
                                }
                                let window = actor.simulation_params.auto_pause_config.equilibrium_check_frames;
                                let dt = actor.simulation_params.dt;
                                actor.travel.step(&actor.last_good_positions, window, dt);
                                // The speed at which a node's own energy is what the layout may rest with.
                                let still = (2.0 * actor.simulation_params.auto_pause_config.equilibrium_energy_threshold).sqrt();
                                let limit = actor.simulation_params.auto_pause_config.equilibrium_velocity_threshold;
                                actor.homing.step(&actor.last_good_positions, window, dt, still, limit);

                                // Display-only projection (ADR-2135). The pristine physics
                                // state is now safely captured in last_good_positions; rewrite
                                // the broadcast buffer in place, broadcast, then restore it from
                                // last_good_positions before the next physics step so the
                                // integrator never sees the offsets.
                                let display_mode = project_display(
                                    &mut actor.position_velocity_buffer,
                                    &actor.node_population,
                                    &layout,
                                );

                                // A held node is shown exactly where the hand holds it (its pin is a
                                // display-space position), not at the projection of the converted pin.
                                actor.show_pinned_at_pin();

                                // Diagnostic: log first few positions on early frames (6 decimal places for velocity)
                                if actor.gpu_state.iteration_count < 5 || actor.gpu_state.iteration_count % 300 == 0 {
                                    let n = actor.position_velocity_buffer.len().min(3);
                                    for i in 0..n {
                                        let (p, v) = actor.position_velocity_buffer[i];
                                        debug!("ForceComputeActor: iter={} node[{}] pos=({:.2},{:.2},{:.2}) vel=({:.6},{:.6},{:.6})",
                                            actor.gpu_state.iteration_count, actor.node_id_buffer[i],
                                            p.x, p.y, p.z, v.x, v.y, v.z);
                                    }
                                }

                                // Publish this step's display positions. The client coordinator
                                // decides, per client, which of them to send and when (ADR-2141):
                                // nothing here paces, throttles or caps.
                                let (node_updates, omitted) = complete_snapshot(&actor.node_id_buffer, &actor.position_velocity_buffer);
                                if omitted > 0 {
                                    error!(
                                        "ForceComputeActor: position snapshot is INCOMPLETE: {} of {} nodes have non-finite positions and were omitted (iter {}). This is a physics fault, not a delta.",
                                        omitted, actor.node_id_buffer.len(), actor.gpu_state.iteration_count
                                    );
                                }
                                if let Some(ref graph_addr) = actor.graph_service_addr {
                                    graph_addr.do_send(crate::actors::messages::UpdateNodePositions {
                                        positions: node_updates,
                                        correlation_id: Some(crate::actors::messaging::MessageId::new()),
                                    });
                                }

                                // Undo the display-only projection/Z-scale: restore the
                                // pristine physics positions captured in last_good_positions
                                // so the next integration step computes forces on the true,
                                // un-separated, un-flattened layout. CRITICAL: this must
                                // cover the continuous Z-scale branch too (DisplayMode::ZScale:
                                // separation 0 with face_scale != 1.0) — otherwise the compression compounds
                                // every frame and collapses the graph to z=0.
                                if display_mode != DisplayMode::Identity {
                                    for idx in 0..actor.position_velocity_buffer.len() {
                                        let (_node_id, pos, vel) = actor.last_good_positions[idx];
                                        actor.position_velocity_buffer[idx] = (pos, vel);
                                    }
                                }
                                } // end NaN guard else (clean positions)
                                }
                            }

                            actor.gpu_state.iteration_count += 1;
                            actor.last_step_duration_ms = step_start.elapsed().as_millis() as f32;
                            if let Some(line) = actor.step_timing.finish(
                                execution_duration,
                                step_start.elapsed().as_secs_f64() * 1000.0,
                                actor.gpu_state.iteration_count,
                            ) {
                                info!("{}", line);
                            }

                            if actor.iteration_count() % 300 == 0 {
                                debug!("ForceComputeActor: {} iterations completed, {} GPU failures, {} skipped frames, last step: {:.2}ms",
                                      actor.iteration_count(), actor.gpu_state.gpu_failure_count, actor.skipped_frames, actor.last_step_duration_ms);
                            }

                            // Fold this tick's mean KE into the honest settlement
                            // tracker (consecutive sub-epsilon frames). Surfaced by
                            // GetSettlementState / GetCurrentPositions.
                            actor.update_settlement(mean_energy);

                            // Sequential pipeline: notify orchestrator that this step is done
                            // so it can trigger broadcast and schedule the next step.
                            if let Some(ref orch_addr) = actor.physics_orchestrator_addr {
                                orch_addr.do_send(crate::actors::messages::PhysicsStepCompleted {
                                    step_duration_ms: actor.last_step_duration_ms,
                                    nodes_broadcast: actor.position_velocity_buffer.len() as u32,
                                    iteration: actor.gpu_state.iteration_count,
                                    kinetic_energy: mean_energy,
                                    skipped: false,
                                    may_rest: actor.may_rest(Instant::now()),
                                    fastest: actor.travel.fastest,
                                });
                            }

                            actor.is_computing = false;
                            actor.gpu_state.complete_operation(&GPUOperation::ForceComputation);
                            Ok(())
                        }
                        Err(e) => {
                            let error_msg = format!("GPU force computation failed: {}", e);
                            error!("{}", error_msg);
                            actor.gpu_state.gpu_failure_count += 1;

                            // Sequential pipeline: notify orchestrator even on failure
                            // so the pipeline doesn't stall.
                            if let Some(ref orch_addr) = actor.physics_orchestrator_addr {
                                orch_addr.do_send(crate::actors::messages::PhysicsStepCompleted {
                                    step_duration_ms: actor.last_step_duration_ms,
                                    nodes_broadcast: 0,
                                    iteration: actor.gpu_state.iteration_count,
                                    kinetic_energy: f64::MAX,
                                    skipped: false, // real GPU compute failure
                                    may_rest: false,
                                    fastest: f32::INFINITY,
                                });
                            }

                            actor.is_computing = false;
                            actor.gpu_state.complete_operation(&GPUOperation::ForceComputation);
                            Err(error_msg)
                        }
                    }
                }
                Err(e) => {
                    error!("GPU access failed: {}", e);

                    // Sequential pipeline: notify orchestrator even on failure.
                    // Note: step_start is not in scope here (only destructured in Ok arm),
                    // so we report 0.0 since the GPU step never actually executed.
                    if let Some(ref orch_addr) = actor.physics_orchestrator_addr {
                        orch_addr.do_send(crate::actors::messages::PhysicsStepCompleted {
                            step_duration_ms: 0.0,
                            nodes_broadcast: 0,
                            iteration: actor.gpu_state.iteration_count,
                            kinetic_energy: f64::MAX,
                            skipped: false, // real GPU access failure
                            may_rest: false,
                            fastest: f32::INFINITY,
                        });
                    }

                    actor.is_computing = false;
                    actor.gpu_state.complete_operation(&GPUOperation::ForceComputation);
                    Err(e)
                }
            };
            actor.after_step(outcome.is_ok());
            outcome
        }))
    }
}

/// ADR-141 P3: re-key the `dag_radial_bias` radial shells. Reuses the existing
/// shell term — only the per-node KEY (uploaded via the `node_rank` buffer) and
/// the shell CENTRE (`SimulationParams.radial_center`) change per RadialMode:
///   - DagRank : key = cached DAG hierarchy rank;      centre = origin (legacy).
///   - TypeTier: key = node-type tier (Agent 0 → Knowledge 1 → Ontology 2);
///     centre = origin.
///   - Ego     : key = BFS hop-distance from `focus_node`; centre = the focus
///     node's live GPU position (origin if unreadable).
///
/// The centre is actor-authoritative (preserved through settings PUTs by the
/// UpdateSimulationParams handler). Applied through the same UpdateSimulationParams
/// path as a settings write so validation, resync and reheat behave identically.
impl Handler<SetRadialLayout> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: SetRadialLayout, ctx: &mut Self::Context) -> Self::Result {
        use crate::layout::types::RadialMode;

        // Prime the shell strength/spacing when Radial re-keying is requested with
        // the DAG bias still at its off-default, so the shells actually engage. The
        // defaults are the stored-0 defaults of the radial layout mode (ADR-2140), kept
        // in one place in the domain crate. This acts on the device only, as an action on
        // the active shells, whichever layout mode is stored.
        use visionclaw_domain::models::simulation_params::{
            RADIAL_DEFAULT_DAG_BIAS_K, RADIAL_DEFAULT_DAG_LEVEL_DISTANCE,
        };

        let num_nodes = self.node_population.len();
        if num_nodes == 0 {
            return Err("no graph uploaded — radial layout cannot be keyed".to_string());
        }

        // Build the per-node shell KEY vec and the shell CENTRE for the mode.
        let (keys, center): (Vec<f32>, [f32; 3]) = match msg.mode {
            RadialMode::DagRank => {
                let keys = if self.dag_ranks.len() == num_nodes {
                    self.dag_ranks.clone()
                } else {
                    // No cached ranks (no hierarchy) → all-unranked (bias inert).
                    vec![-1.0; num_nodes]
                };
                (keys, [0.0, 0.0, 0.0])
            }
            RadialMode::TypeTier => {
                let keys = if self.node_population.len() == num_nodes {
                    self.node_population
                        .iter()
                        .map(|pop| match pop {
                            GraphPopulation::Agent => 0.0,
                            GraphPopulation::Knowledge => 1.0,
                            GraphPopulation::Ontology => 2.0,
                        })
                        .collect()
                } else {
                    vec![-1.0; num_nodes]
                };
                (keys, [0.0, 0.0, 0.0])
            }
            RadialMode::Ego => {
                let focus = msg
                    .focus_node
                    .ok_or_else(|| "ego radial mode requires focus_node".to_string())?;
                let focus_idx = *self
                    .radial_node_index
                    .get(&focus)
                    .ok_or_else(|| "focus node not in graph".to_string())?;
                let keys = Self::compute_ego_distances(num_nodes, &self.graph_adjacency, focus_idx);
                // Centre the shells on the focus node's live position; fall back to
                // the origin if positions are unreadable.
                let mut center = [0.0f32, 0.0, 0.0];
                if let Some(shared) = &self.shared_context {
                    let mut unified = match shared.unified_compute.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    if let Ok((xs, ys, zs)) = unified.get_node_positions() {
                        if focus_idx < xs.len() {
                            center = [xs[focus_idx], ys[focus_idx], zs[focus_idx]];
                        }
                    }
                }
                (keys, center)
            }
        };

        // Upload the shell keys via the existing node_rank buffer.
        if let Some(shared) = &self.shared_context {
            let mut unified = match shared.unified_compute.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if let Err(e) = unified.upload_node_rank(&keys) {
                return Err(format!("radial key upload failed: {}", e));
            }
        } else {
            return Err("GPU context unavailable — radial layout not applied".to_string());
        }

        // Commit the actor-authoritative shell centre FIRST so the
        // UpdateSimulationParams handler (which preserves radial_center) carries it.
        // NOTE: the per-step physics rebuilds `sim_params` from `self.simulation_params`
        // via a fresh clone every step (see the ComputeForces path, ~`let sim_params =
        // self.simulation_params.clone()`), so this centre reaches the GPU on the next
        // step even when the UpdateSimulationParams idempotency guard skips the reheat —
        // and the forced reheat below guarantees the graph re-settles onto it.
        self.simulation_params.radial_center = center;

        let mut params = self.simulation_params.clone();
        params.radial_center = center;
        if params.dag_bias_k <= 0.0 {
            params.dag_bias_k = RADIAL_DEFAULT_DAG_BIAS_K;
        }
        if params.dag_level_distance <= 0.0 {
            params.dag_level_distance = RADIAL_DEFAULT_DAG_LEVEL_DISTANCE;
        }

        info!(
            "ForceComputeActor: SetRadialLayout -> {:?} (focus={:?}, center=[{:.1},{:.1},{:.1}], dag_bias_k={:.3})",
            msg.mode, msg.focus_node, center[0], center[1], center[2], params.dag_bias_k
        );

        let result = <Self as Handler<UpdateSimulationParams>>::handle(
            self,
            UpdateSimulationParams { params },
            ctx,
        );

        // Re-keying the shells only changes the per-node node_rank buffer (already
        // uploaded above), which UpdateSimulationParams' idempotency guard cannot see
        // — a pure key-source switch (e.g. DagRank→TypeTier) with unchanged SimParams
        // would otherwise skip reheat and leave the new shells un-engaged at deep
        // equilibrium. Force a modest reheat + stability-bypass so the graph always
        // re-settles onto the new shells.
        if result.is_ok() {
            self.reheat(self.reheat_factor.max(1.5));
            self.wake("radial layout", 900);
        }

        result
    }
}

impl Handler<UpdateSimulationParams> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateSimulationParams, _ctx: &mut Self::Context) -> Self::Result {
        self.receive_params(msg.params)
    }
}

impl ForceComputeActor {
    /// Apply `params` and act on the freeze switch in them.
    fn receive_params(&mut self, params: SimulationParams) -> Result<(), String> {
        let was_on = self.simulation_params.enabled;
        let result = self.apply_simulation_params(UpdateSimulationParams { params });
        match (was_on, self.simulation_params.enabled) {
            // The user switched off: freeze at once, however far the layout has come. The stored
            // "off" that a new actor receives is not that; there an initial layout is due, unless
            // the graph came first and took up a finished one.
            (true, false)
                if (self.params_received || self.laid_out) && self.gpu_state.num_nodes > 0 =>
            {
                self.laid_out = true;
                self.freeze();
            }
            (true, false) => self.begin_initial_layout(),
            (false, true) => {
                self.frozen_centroids = [None; 3];
                self.set_settlement_paused(false);
                self.wake("physics switched on", WAKE_STEPS);
                self.announce_initial_layout();
            }
            _ => {}
        }
        self.params_received |= result.is_ok();
        result
    }

    fn apply_simulation_params(&mut self, mut msg: UpdateSimulationParams) -> Result<(), String> {
        // The layout mode is the stored `physics.layoutMode` (ADR-2140) and arrives with the
        // parameters, already resolved by `From<&PhysicsSettings>`; the actor neither
        // preserves nor fills it.

        // ADR-141 P3: the radial shell centre is owned by SetRadialLayout (Ego mode
        // centres it on the focus node). A settings-driven update is built from
        // PhysicsSettings, which has no radial_center source and defaults it to the
        // origin — preserve the actor's current centre so a physics PUT never resets
        // an active Ego centre. SetRadialLayout commits the new centre to `self`
        // before delegating here, so this preserves the *new* centre on that path.
        msg.params.radial_center = self.simulation_params.radial_center;

        // Validate incoming parameters before applying — reject unsafe values
        // that could cause GPU explosion (dt=1000), infinite energy (damping=0),
        // or gravitational collapse (repel_k=-1).
        if let Err(validation_errors) = msg.params.validate() {
            error!(
                "ForceComputeActor: UpdateSimulationParams REJECTED — validation failed: {}",
                validation_errors
            );
            return Err(format!(
                "Parameter validation failed: {}",
                validation_errors
            ));
        }

        // First, so that a refusal leaves everything as it was.
        self.upload_weight_inputs(&msg.params)?;

        // The freeze switch is not a force input, so it is applied before the "unchanged" gate
        // below, which does not look at it.
        self.simulation_params.enabled = msg.params.enabled;

        // Idempotency: skip reset if ALL GPU-relevant params haven't changed.
        // The client autoSaveManager may fire redundant updates (GET-merge-PUT with same values).
        // Compare the full set of GPU-relevant fields, not just the original 6.
        //
        // CRITICAL: fields used by post-GPU Rust position-modification code (eg.
        // axis_compression_z, enable_dual_disc_layout) and
        // feature-flag-derived fields (eg. adaptive_speed) MUST appear here —
        // otherwise their value gets silently dropped when no other field changed.
        let cur = &self.simulation_params;
        let eps = 1e-5_f32;
        // A write that moves ONLY damping is the orchestrator's FastSettle override or restore
        // (or a damping slider). It must take effect, but it is not a force-coefficient change:
        // it must not re-arm the reheat and the 30 s stability warmup, which each cost minutes
        // of per-step random velocity noise (see `step_overrides`).
        let mut probe = msg.params.clone();
        probe.damping = cur.damping;
        let physics_unchanged =
            same_gpu_inputs(cur, &probe) && (cur.damping - msg.params.damping).abs() < eps;
        let damping_only = same_gpu_inputs(cur, &probe) && !physics_unchanged;

        if damping_only {
            debug!(
                "ForceComputeActor: UpdateSimulationParams — damping-only change ({:.3} -> {:.3}), applied without reheat",
                cur.damping, msg.params.damping
            );
            self.rearm();
            self.consecutive_bad_frames = 0;
            self.update_simulation_parameters(msg.params);
            return Ok(());
        }

        if physics_unchanged {
            debug!(
                "ForceComputeActor: UpdateSimulationParams — GPU-relevant fields unchanged, skipping reset"
            );
            return Ok(());
        }

        info!(
            "ForceComputeActor: UpdateSimulationParams received — params CHANGED (fields: {:?})",
            changed_gpu_fields(&self.simulation_params, &msg.params)
        );
        debug!(
            "  New params - spring_k: {:.3}, repel_k: {:.3}, damping: {:.3}, center_gravity_k: {:.3}, cluster: {:.3}, align: {:.3}",
            msg.params.spring_k, msg.params.repel_k, msg.params.damping,
            msg.params.center_gravity_k, msg.params.cluster_strength, msg.params.alignment_strength
        );

        // Capture prior force coefficients BEFORE update_simulation_parameters overwrites
        // self.simulation_params. Used below to scale reheat energy proportional to the
        // magnitude of the user's change — spring changes must reheat too, or the spring
        // sliders appear dead at deep equilibrium (one 4s nudge, no visible relayout).
        let prior_repel_k = self.simulation_params.repel_k.max(1.0);
        let new_repel_k = msg.params.repel_k.max(1.0);
        let prior_spring_k = self.simulation_params.spring_k.max(0.01);
        let new_spring_k = msg.params.spring_k.max(0.01);

        // Detect per-population spring changes so we re-upload the spring_scale buffer
        // (it is otherwise only set on graph load). These drive the independent
        // Knowledge/Ontology/Agent spring sliders.
        let spring_pop_changed =
            (self.simulation_params.spring_k_knowledge - msg.params.spring_k_knowledge).abs()
                >= eps
                || (self.simulation_params.spring_k_ontology - msg.params.spring_k_ontology).abs()
                    >= eps
                || (self.simulation_params.spring_k_agent - msg.params.spring_k_agent).abs() >= eps;

        let semantic_changed = self.simulation_params.semantic != msg.params.semantic;
        let bounds_changed = self.simulation_params.viewport_bounds != msg.params.viewport_bounds;
        self.update_simulation_parameters(msg.params);
        if semantic_changed || bounds_changed {
            self.semantic_engine
                .tell_if_too_tall(&self.simulation_params);
        }

        // The stored semantic group goes to the device as it is: no scaling, no clamping.
        if semantic_changed {
            if let Some(ref ctx) = self.shared_context {
                if let Ok(mut compute) = ctx.unified_compute.lock() {
                    if compute.semantic.is_some() {
                        match compute.set_semantic_config(&self.simulation_params.semantic) {
                            Ok(()) => info!(
                                "ForceComputeActor: semantic config applied (active={})",
                                compute.semantic_active
                            ),
                            Err(e) => {
                                error!("ForceComputeActor: semantic config NOT applied: {e:#}")
                            }
                        }
                    }
                }
            }
        }

        // Re-upload spring_scale on any per-population spring change so the new
        // coefficients reach the GPU without requiring a full graph re-upload.
        if spring_pop_changed && !self.node_population.is_empty() {
            if let Some(ref ctx) = self.shared_context {
                if let Ok(mut compute) = ctx.unified_compute.lock() {
                    if self.node_population.len() == compute.num_nodes {
                        let k = self.simulation_params.spring_k_knowledge;
                        let o = self.simulation_params.spring_k_ontology;
                        let a = self.simulation_params.spring_k_agent;
                        let spring_scales: Vec<f32> = self
                            .node_population
                            .iter()
                            .map(|pop| match pop {
                                GraphPopulation::Knowledge => k,
                                GraphPopulation::Ontology => o,
                                GraphPopulation::Agent => a,
                            })
                            .collect();
                        if let Err(e) = compute.upload_spring_scale(&spring_scales) {
                            warn!("ForceComputeActor: spring_scale re-upload failed: {}", e);
                        } else {
                            info!(
                                "ForceComputeActor: spring_scale re-uploaded (k={:.2} o={:.2} a={:.2})",
                                k, o, a
                            );
                        }
                    }
                }
            }
        }

        // Recovery: a deliberate parameter change re-arms a divergence-halted
        // simulation. If the breaker was tripped, restore last-good positions and
        // zero velocities before resuming so the layout re-settles cleanly.
        self.wake("simulation parameters", PARAMETER_WAKE_STEPS);
        // The new forces get the full number of frames, whatever the old ones had used up.
        self.consecutive_bad_frames = 0;

        // Scale reheat by the log-ratio of the LARGEST force-coefficient change in
        // either direction (repel_k or spring_k). A 10x bump produces reheat
        // ≈ 1 + ln(10)*2 = 5.6 → clamped to 5.0; a 1.5x change produces ≈ 1.8.
        // Direction-agnostic: weakening springs 40→6 must relayout just as much as
        // strengthening them. Capped at 5.0 to stay bounded by max_velocity.
        let repel_ratio = (new_repel_k / prior_repel_k).max(prior_repel_k / new_repel_k);
        let spring_ratio = (new_spring_k / prior_spring_k).max(prior_spring_k / new_spring_k);
        let ratio = repel_ratio.max(spring_ratio);
        let reheat = if ratio > 1.0 {
            (1.0 + ratio.ln() * 2.0).clamp(1.0, 5.0)
        } else {
            1.0
        };
        self.reheat(reheat);

        // The new parameters take effect on the NEXT step (a snapshot taken now would just be
        // the pre-reheat layout); the stream then carries the morph to every client as the
        // positions move.
        info!(
            "ForceComputeActor: Stability warmup={} steps, reheat={:.2} (scaled by repel_k change); streaming full snapshots during settle",
            PARAMETER_WAKE_STEPS, reheat
        );

        debug!(
            "ForceComputeActor: Parameters updated (iteration_count={}, stability={})",
            self.gpu_state.iteration_count, self.stability_iterations
        );

        Ok(())
    }
}

#[cfg(any(debug_assertions, feature = "dev-auth"))]
impl Handler<SetLayoutExperiment> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: SetLayoutExperiment, _ctx: &mut Self::Context) -> Self::Result {
        if let Some(x) = msg.experiment {
            if !x.is_valid() {
                return Err("holdoutFraction must be a finite number in 0..=1".into());
            }
        }
        let profile = self.simulation_params.weighting_profile(msg.experiment);
        self.reweight_edges(&profile)?;
        self.layout_experiment = msg.experiment;
        self.wake("layout experiment", PARAMETER_WAKE_STEPS);
        Ok(())
    }
}

#[cfg(any(debug_assertions, feature = "dev-auth"))]
impl Handler<GetLayoutExperiment> for ForceComputeActor {
    type Result = Result<LayoutExperimentReport, String>;

    fn handle(&mut self, _msg: GetLayoutExperiment, _ctx: &mut Self::Context) -> Self::Result {
        let Some(graph) = self.semantic_graph.as_ref() else {
            return Ok(LayoutExperimentReport {
                experiment: self.layout_experiment,
                hierarchy_affinity: self.simulation_params.hierarchy_affinity,
                hierarchy_edge_count: 0,
                withheld: Vec::new(),
                withheld_count: 0,
            });
        };
        // Compact id = GPU index = position in `graph.nodes` (the id REST and the wire use).
        let compact: std::collections::HashMap<u32, u32> = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i as u32))
            .collect();
        let withheld: Vec<[u32; 2]> = match self.layout_experiment {
            Some(x) => visionclaw_domain::weighting::withheld_pairs(&graph.nodes, &graph.edges, &x)
                .iter()
                .filter_map(|p| Some([*compact.get(&p.source)?, *compact.get(&p.target)?]))
                .collect(),
            None => Vec::new(),
        };
        Ok(LayoutExperimentReport {
            experiment: self.layout_experiment,
            hierarchy_affinity: self.simulation_params.hierarchy_affinity,
            hierarchy_edge_count: visionclaw_domain::weighting::asserted_hierarchy_edge_count(
                &graph.nodes,
                &graph.edges,
            ),
            withheld_count: withheld.len(),
            withheld,
        })
    }
}

impl Handler<UpdateClusteringParams> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateClusteringParams, _ctx: &mut Self::Context) -> Self::Result {
        // The next community pass uses them, and there is none while the layout rests.
        let changed = self.clustering.as_ref().is_some_and(|now| {
            (&now.algorithm, now.resolution, now.iterations)
                != (&msg.algorithm, msg.resolution, msg.iterations)
        });
        self.clustering = Some(msg);
        self.apply_clustering()?;
        if changed {
            self.wake("community settings", WAKE_STEPS);
        }
        Ok(())
    }
}

impl Handler<SetComputeMode> for ForceComputeActor {
    type Result = ResponseActFuture<Self, Result<(), String>>;

    fn handle(&mut self, msg: SetComputeMode, _ctx: &mut Self::Context) -> Self::Result {
        info!("ForceComputeActor: Setting compute mode to {:?}", msg.mode);

        self.compute_mode = msg.mode;

        let mut temp_params = self.unified_params;
        self.sync_simulation_to_unified_params(&mut temp_params);
        self.unified_params = temp_params;

        use futures::future::ready;
        Box::pin(ready(Ok(())).into_actor(self))
    }
}

impl Handler<GetPhysicsStats> for ForceComputeActor {
    type Result = Result<PhysicsStats, String>;

    fn handle(&mut self, _msg: GetPhysicsStats, _ctx: &mut Self::Context) -> Self::Result {
        Ok(self.get_physics_stats())
    }
}

/// Re-derive the semantic metadata from the graph last uploaded and put it on the GPU.
impl Handler<RecalculateHierarchy> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, _msg: RecalculateHierarchy, _ctx: &mut Self::Context) -> Self::Result {
        let graph = self
            .semantic_graph
            .clone()
            .ok_or_else(|| "no graph has been uploaded yet".to_string())?;
        let ctx = self
            .shared_context
            .clone()
            .ok_or_else(|| "GPU context not ready".to_string())?;
        let mut compute = ctx
            .unified_compute
            .lock()
            .map_err(|e| format!("GPU lock poisoned: {e}"))?;
        refresh_semantic(
            &mut compute,
            &mut self.semantic_engine,
            &graph,
            &self.simulation_params.semantic,
        );
        let uploaded = compute.semantic.is_some();
        drop(compute);
        if !uploaded {
            return Err("semantic metadata could not be uploaded (see the server log)".to_string());
        }
        self.wake("hierarchy recalculated", WAKE_STEPS);
        Ok(())
    }
}

/// Replace the ontology relationship table on the device.
impl Handler<SetRelationshipTable> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: SetRelationshipTable, _ctx: &mut Self::Context) -> Self::Result {
        let ctx = self
            .shared_context
            .clone()
            .ok_or_else(|| "GPU context not ready".to_string())?;
        let mut compute = ctx
            .unified_compute
            .lock()
            .map_err(|e| format!("GPU lock poisoned: {e}"))?;
        let sem = compute
            .semantic
            .as_mut()
            .ok_or_else(|| "semantic forces are not initialised for this graph".to_string())?;
        sem.set_relationships(&msg.configs, !msg.configs.is_empty(), msg.version)
            .map_err(|e| format!("{e:#}"))?;
        drop(compute);
        self.wake("relationship table", WAKE_STEPS);
        Ok(())
    }
}

impl Handler<SaveLayout> for ForceComputeActor {
    type Result = ();

    fn handle(&mut self, _: SaveLayout, _ctx: &mut Self::Context) {
        self.save_layout();
    }
}

/// Grab→spring: pin/unpin client-dragged nodes on the GPU compute buffer.
///
/// Pinned nodes are held at their client position every step (see
/// `apply_node_pins`) so the force kernel relaxes their neighbours around the
/// moved node. `reheat` injects a mild global velocity perturbation so a settled
/// graph has energy to visibly react to the grab (set on drag-start only).
impl Handler<PinNodePositions> for ForceComputeActor {
    type Result = ();

    fn handle(&mut self, msg: PinNodePositions, _ctx: &mut Self::Context) -> Self::Result {
        // Explicit pins and unpins only. A live grab goes through `HoldNodes`/`ReleaseNodes`,
        // so a pin here survives any number of drags.
        let mut changed = false;
        for (id, p) in &msg.pins {
            changed |= self.holds.pin(*id, *p);
        }
        let mut freed = false;
        for id in &msg.unpin {
            if self.holds.unpin(*id) {
                self.homing.let_go([*id]);
                freed = true;
            }
        }
        if changed || freed {
            self.pinned_mask_dirty = true;
            self.wake("explicit pins", WAKE_STEPS);
        }
        if freed {
            self.travel = Travel::default();
            self.begin_release_settle();
        }
        // Without a change no impulse: it would tell everybody of an unpin that did nothing.
        if msg.reheat && (changed || freed) {
            self.pending_impulse = self.pending_impulse.max(RELEASE_IMPULSE);
        }
        if changed {
            self.publish_frozen_frame(false);
        }
        debug!(
            "ForceComputeActor: PinNodePositions — {} pinned total (this msg: +{} pins, -{} unpins, reheat={})",
            self.holds.positions().len(),
            msg.pins.len(),
            msg.unpin.len(),
            msg.reheat
        );
    }
}

/// A connection takes hold of nodes, or moves ones it holds. A node in another's hand stays there.
impl Handler<HoldNodes> for ForceComputeActor {
    type Result = MessageResult<HoldNodes>;

    fn handle(&mut self, msg: HoldNodes, _ctx: &mut Self::Context) -> Self::Result {
        let mut refused = Vec::new();
        for (id, p) in &msg.holds {
            match self.holds.hold(msg.holder, *id, *p, Instant::now()) {
                Hold::Changed => self.pinned_mask_dirty = true,
                Hold::Unchanged => {}
                Hold::Refused => refused.push(*id),
            }
        }
        if refused.len() == msg.holds.len() {
            return MessageResult(refused);
        }
        // A standing reheat would keep injecting random velocity into every node for as long as
        // it lasts and fight the hand. `step_overrides` already withholds it during a hold;
        // clearing it here stops it resuming the moment the hand lets go.
        self.reheat_factor = 0.0;
        self.pending_impulse = 0.0;
        self.release_settle_until = None;
        self.resume_if_resting("a node is held");
        // No step will show the move while the layout is frozen.
        self.publish_frozen_frame(false);
        MessageResult(refused)
    }
}

/// The same, with the answer sent apart, so that the sender keeps its place in the queue.
impl Handler<AskHoldNodes> for ForceComputeActor {
    type Result = ();

    fn handle(&mut self, msg: AskHoldNodes, ctx: &mut Self::Context) -> Self::Result {
        let MessageResult(refused) = self.handle(msg.hold, ctx);
        let _ = msg.answer.send(refused); // the connection may be gone
    }
}

/// A connection lets go of nodes: the ones it still owns rejoin the simulation.
impl Handler<ReleaseNodes> for ForceComputeActor {
    type Result = ();

    fn handle(&mut self, msg: ReleaseNodes, _ctx: &mut Self::Context) -> Self::Result {
        let outcomes: Vec<(u32, Release)> = msg
            .nodes
            .iter()
            .map(|n| {
                let node = self.holds.current(msg.holder, *n);
                (node, self.holds.release(msg.holder, *n))
            })
            .collect();
        self.after_release(&outcomes);
    }
}

/// A connection is gone: everything it held rejoins the simulation.
impl Handler<ReleaseHolder> for ForceComputeActor {
    type Result = ();

    fn handle(&mut self, msg: ReleaseHolder, _ctx: &mut Self::Context) -> Self::Result {
        let outcomes = self.holds.release_holder(msg.holder);
        self.after_release(&outcomes);
    }
}

// === Additional Message Handlers for Compatibility ===

impl Handler<InitializeGPU> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: InitializeGPU, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "ForceComputeActor: InitializeGPU received with {} nodes, {} edges",
            msg.graph.nodes.len(),
            msg.graph.edges.len()
        );

        // NOTE: Do NOT set gpu_state.num_nodes here — only set it after successful GPU upload
        // in try_upload_pending_graph_data(). This prevents ComputeForces from running on
        // uninitialized GPU buffers (which causes a CUDA panic and mutex poisoning).

        if msg.graph_service_addr.is_some() {
            self.graph_service_addr = msg.graph_service_addr;
            info!("ForceComputeActor: GraphServiceActor address stored for position updates");
        }

        // Store physics orchestrator address for sequential pipeline back-channel
        if msg.physics_orchestrator_addr.is_some() && self.physics_orchestrator_addr.is_none() {
            self.physics_orchestrator_addr = msg.physics_orchestrator_addr.clone();
            info!("ForceComputeActor: PhysicsOrchestratorActor address stored for sequential pipeline");
        }

        // Store graph data for GPU upload
        self.pending_graph_data = Some(msg.graph);

        self.try_upload_pending_graph_data();

        // Send GPUInitialized confirmation ONLY if graph data was successfully uploaded
        // to GPU (gpu_state.num_nodes > 0 means try_upload_pending_graph_data succeeded).
        // If shared_context is not yet available, the upload is deferred and
        // GPUInitialized will be sent later from try_upload_pending_graph_data()
        // when the context arrives via SetSharedGPUContext.
        if self.gpu_state.num_nodes > 0 {
            if let Some(ref orchestrator_addr) = msg.physics_orchestrator_addr {
                orchestrator_addr.do_send(crate::actors::messages::GPUInitialized);
                info!("ForceComputeActor: GPUInitialized confirmation sent to PhysicsOrchestratorActor");
            }
        } else if self.is_without_engine() {
            if let Some(ref orchestrator_addr) = self.physics_orchestrator_addr {
                orchestrator_addr.do_send(crate::actors::messages::GPUInitFailed {
                    reason: "no engine could be built".to_string(),
                    attempts: self.gpu_self_init_attempts,
                });
            }
        } else {
            info!("ForceComputeActor: Deferring GPUInitialized — graph not yet uploaded (shared_context={}, pending_data={}, init_attempts={})",
                  self.shared_context.is_some(), self.pending_graph_data.is_some(),
                  self.gpu_self_init_attempts);
        }

        // H4: Send acknowledgment
        if let Some(correlation_id) = msg.correlation_id {
            use crate::actors::messaging::MessageAck;
            if let Some(ref orchestrator_addr) = msg.physics_orchestrator_addr {
                orchestrator_addr.do_send(
                    MessageAck::success(correlation_id)
                        .with_metadata("nodes", self.gpu_state.num_nodes.to_string())
                        .with_metadata("edges", self.gpu_state.num_edges.to_string()),
                );
            }
        }

        Ok(())
    }
}

impl Handler<UpdateGPUGraphData> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateGPUGraphData, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "ForceComputeActor: UpdateGPUGraphData received with {} nodes, {} edges",
            msg.graph.nodes.len(),
            msg.graph.edges.len()
        );

        // Store graph data and attempt upload (num_nodes set only after successful upload)
        self.pending_graph_data = Some(msg.graph);
        self.try_upload_pending_graph_data();

        // H4: acknowledge to the orchestrator, whose MessageTracker otherwise
        // times the message out and logs "exhausted retries" for a graph that
        // was handled. A graph still pending (no GPU context yet, or an upload
        // error) is stored and uploads on SetSharedGPUContext; the ack says so.
        if let Some(correlation_id) = msg.correlation_id {
            let uploaded = self.pending_graph_data.is_none();
            debug!(
                "UpdateGPUGraphData {} handled (uploaded={})",
                correlation_id, uploaded
            );
            if let Some(ref orchestrator_addr) = self.physics_orchestrator_addr {
                use crate::actors::messaging::MessageAck;
                orchestrator_addr.do_send(
                    MessageAck::success(correlation_id)
                        .with_metadata("uploaded", uploaded.to_string())
                        .with_metadata("nodes", self.gpu_state.num_nodes.to_string()),
                );
            }
        }

        Ok(())
    }
}

impl Handler<GetNodeData> for ForceComputeActor {
    type Result = Result<Vec<crate::utils::socket_flow_messages::BinaryNodeData>, String>;

    fn handle(&mut self, _msg: GetNodeData, _ctx: &mut Self::Context) -> Self::Result {
        Ok(Vec::new())
    }
}

impl Handler<GetGPUStatus> for ForceComputeActor {
    type Result = GPUStatus;

    fn handle(&mut self, _msg: GetGPUStatus, _ctx: &mut Self::Context) -> Self::Result {
        GPUStatus {
            is_initialized: self.shared_context.is_some(),
            failure_count: self.gpu_state.gpu_failure_count,
            iteration_count: self.gpu_state.iteration_count,
            num_nodes: self.gpu_state.num_nodes,
        }
    }
}

/// The node id of GPU slot `i`, or `None` when the slot has no mapping (the buffer outran the
/// id map, e.g. mid-upload).
pub(crate) fn slot_node_id(gpu_index_to_node_id: &[u32], i: usize) -> Option<u32> {
    gpu_index_to_node_id.get(i).copied()
}

#[cfg(test)]
mod slot_node_id_tests {
    use super::slot_node_id;

    #[test]
    fn an_unmapped_slot_has_no_node_id() {
        let map = [7u32, 9];
        assert_eq!(slot_node_id(&map, 1), Some(9));
        assert_eq!(
            slot_node_id(&map, 2),
            None,
            "never label a slot with its own index"
        );
    }
}

impl Handler<GetCurrentPositions> for ForceComputeActor {
    type Result = Result<CurrentPositionsSnapshot, String>;

    fn handle(&mut self, _msg: GetCurrentPositions, _ctx: &mut Self::Context) -> Self::Result {
        if self.position_velocity_buffer.is_empty() {
            return Err("No GPU-computed positions available yet".to_string());
        }

        let num = self.position_velocity_buffer.len();
        let mut positions = Vec::with_capacity(num);
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut min_z = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        let mut max_z = f32::MIN;
        let mut total_ke: f64 = 0.0;

        let mut mapped: usize = 0;
        for (i, (pos, vel)) in self.position_velocity_buffer.iter().enumerate() {
            // A slot with no node id is skipped: labelling it with its index could name a
            // different, visible node (review L2).
            let Some(node_id) = slot_node_id(&self.gpu_index_to_node_id, i) else {
                continue;
            };
            mapped += 1;
            positions.push((node_id, pos.x, pos.y, pos.z));

            if pos.x < min_x {
                min_x = pos.x;
            }
            if pos.y < min_y {
                min_y = pos.y;
            }
            if pos.z < min_z {
                min_z = pos.z;
            }
            if pos.x > max_x {
                max_x = pos.x;
            }
            if pos.y > max_y {
                max_y = pos.y;
            }
            if pos.z > max_z {
                max_z = pos.z;
            }

            let v2 = (vel.x as f64).powi(2) + (vel.y as f64).powi(2) + (vel.z as f64).powi(2);
            total_ke += 0.5 * v2;
        }

        let avg_ke = if mapped > 0 {
            total_ke / mapped as f64
        } else {
            0.0
        };
        // Honest settlement: the pause latch (energy plateau) or a sub-epsilon
        // frame run — not the instantaneous single-frame KE. `avg_ke` (this
        // frame's mean per-node KE) is still reported as the live energy.
        let (settled, stable_frame_count) = Self::settled_state(
            self.settle_paused,
            self.settle_stable_frames,
            Self::SETTLE_FRAME_THRESHOLD,
        );

        Ok(CurrentPositionsSnapshot {
            positions,
            num_nodes: num as u32,
            settled,
            kinetic_energy: avg_ke,
            stable_frame_count,
            bounding_box: BoundingBox {
                min_x,
                min_y,
                min_z,
                max_x,
                max_y,
                max_z,
            },
        })
    }
}

/// Cheap settlement telemetry query — no position payload, just the honest
/// convergence readout for the REST `/api/graph/data` status panel.
impl Handler<crate::actors::messages::GetSettlementState> for ForceComputeActor {
    type Result = Result<crate::actors::messages::SettlementSnapshot, String>;

    fn handle(
        &mut self,
        _msg: crate::actors::messages::GetSettlementState,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        Ok(self.settlement_snapshot())
    }
}

/// Settlement pause/resume latch driven by the PhysicsOrchestratorActor. Keeps
/// the telemetry truthful once the physics loop stops ticking at convergence.
impl Handler<crate::actors::messages::StepsGivenUp> for ForceComputeActor {
    type Result = ();

    fn handle(
        &mut self,
        _msg: crate::actors::messages::StepsGivenUp,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        self.given_up = true;
    }
}

impl Handler<crate::actors::messages::SetPhysicsSettled> for ForceComputeActor {
    type Result = ();

    fn handle(
        &mut self,
        msg: crate::actors::messages::SetPhysicsSettled,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        self.set_settlement_paused(msg.settled);
    }
}

impl Handler<GetGPUMetrics> for ForceComputeActor {
    type Result = Result<serde_json::Value, String>;

    fn handle(&mut self, _msg: GetGPUMetrics, _ctx: &mut Self::Context) -> Self::Result {
        use serde_json::json;

        Ok(json!({
            // Nobody measures these.
            "memory_usage_mb": null,
            "gpu_utilization": null,
            "temperature_c": null,
            "power_usage_w": null,
            "compute_units": null,
            "max_threads": null,
            "clock_speed_mhz": null,
        }))
    }
}

impl Handler<UpdateVisualAnalyticsParams> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(
        &mut self,
        _msg: UpdateVisualAnalyticsParams,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        info!("ForceComputeActor: UpdateVisualAnalyticsParams received (no-op, handled by other actors)");
        Ok(())
    }
}

impl Handler<UpdateConstraints> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: UpdateConstraints, _ctx: &mut Self::Context) -> Self::Result {
        // ADR-098 break #4/#5: parse the JSON constraint payload into the
        // lossless GPU ConstraintData buffer and cache it. The next physics step
        // uploads it via apply_ontology_forces → set_constraints (the live path).
        let constraints: Vec<crate::models::constraints::ConstraintData> =
            serde_json::from_value(msg.constraint_data)
                .map_err(|e| format!("Failed to parse constraint_data: {}", e))?;

        info!(
            "ForceComputeActor: UpdateConstraints cached {} constraints for the live force_pass_kernel loop",
            constraints.len()
        );
        self.replace_constraint_cache(constraints);
        Ok(())
    }
}

impl Handler<PerformGPUClustering> for ForceComputeActor {
    type Result = Result<Vec<crate::handlers::api_handler::analytics::Cluster>, String>;

    fn handle(&mut self, _msg: PerformGPUClustering, _ctx: &mut Self::Context) -> Self::Result {
        info!("ForceComputeActor: PerformGPUClustering received - forwarding to ClusteringActor would be done by GPUManagerActor");

        Err("Clustering should be handled by ClusteringActor, not ForceComputeActor".to_string())
    }
}

impl Handler<GetClusteringResults> for ForceComputeActor {
    type Result = Result<serde_json::Value, String>;

    fn handle(&mut self, _msg: GetClusteringResults, _ctx: &mut Self::Context) -> Self::Result {
        info!("ForceComputeActor: GetClusteringResults received - forwarding to ClusteringActor would be done by GPUManagerActor");

        Err(
            "Clustering results should be retrieved from ClusteringActor, not ForceComputeActor"
                .to_string(),
        )
    }
}

impl Handler<crate::actors::messages::GetDeviceConstraintCounts> for ForceComputeActor {
    type Result = crate::actors::messages::DeviceConstraintCounts;

    fn handle(
        &mut self,
        _msg: crate::actors::messages::GetDeviceConstraintCounts,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        let (ontology, user) = self.constraint_source_counts();
        crate::actors::messages::DeviceConstraintCounts {
            ontology,
            user,
            synced: !self.constraints_dirty,
        }
    }
}

/// Handler for UpdateOntologyConstraintBuffer
/// Updates the cached constraint buffer when ontology constraints change
impl Handler<crate::actors::messages::UpdateOntologyConstraintBuffer> for ForceComputeActor {
    type Result = ();

    fn handle(
        &mut self,
        msg: crate::actors::messages::UpdateOntologyConstraintBuffer,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        info!(
            "ForceComputeActor: Received updated ontology constraint buffer with {} constraints",
            msg.constraint_buffer.len()
        );

        // Update the cached constraint buffer
        self.replace_constraint_source(ConstraintSource::Ontology, msg.constraint_buffer);

        debug!("ForceComputeActor: Ontology constraint buffer cached, will be uploaded to GPU on next physics step");
    }
}

impl Handler<SetSharedGPUContext> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: SetSharedGPUContext, _ctx: &mut Self::Context) -> Self::Result {
        // The supervisor may deliver the same context more than once.
        let replaced = self
            .shared_context
            .as_ref()
            .is_some_and(|old| !Arc::ptr_eq(old, &msg.context));
        info!("ForceComputeActor: Received SharedGPUContext from supervisor chain (replaces another engine: {replaced})");
        if replaced && self.pending_graph_data.is_none() {
            // The new engine holds no graph, or one on its seeds. It gets the resident graph, whose
            // nodes keep the places they have now.
            self.pending_graph_data = self.semantic_graph.clone();
        }

        // Accept the externally-provided context. This replaces any self-created
        // context and ensures all GPU actors share the same CUDA device/stream,
        // which is important for clustering and analytics actors that also need
        // the same SharedGPUContext.
        self.shared_context = Some(msg.context);
        if let Err(e) = self.apply_clustering() {
            warn!("ForceComputeActor: clustering settings not applied: {e}");
        }
        self.constraints_dirty = true; // a new engine holds no constraints

        if let Some(addr) = msg.graph_service_addr {
            self.graph_service_addr = Some(addr);
            info!("ForceComputeActor: GraphServiceActor address stored for position broadcasts");
        } else if self.graph_service_addr.is_none() {
            debug!("ForceComputeActor: No GraphServiceActor address provided with context");
        }

        self.gpu_state.is_initialized = true;

        info!("ForceComputeActor: SharedGPUContext stored successfully — GPU physics enabled");

        // If graph data was received before the context, upload it now
        if self.pending_graph_data.is_some() {
            info!("ForceComputeActor: Pending graph data found — uploading to GPU now");
            self.try_upload_pending_graph_data();
        }

        info!(
            "ForceComputeActor: Physics can now run with {} nodes and {} edges",
            self.gpu_state.num_nodes, self.gpu_state.num_edges
        );

        // H4: Send acknowledgment
        if let Some(correlation_id) = msg.correlation_id {
            debug!(
                "SetSharedGPUContext completed with correlation_id: {}",
                correlation_id
            );
        }

        Ok(())
    }
}

/// Handler for SetPhysicsOrchestratorAddr — wires up the back-channel for the
/// sequential physics pipeline so that PhysicsStepCompleted messages flow back
/// to the orchestrator after each GPU step.
impl Handler<crate::actors::messages::SetPhysicsOrchestratorAddr> for ForceComputeActor {
    type Result = ();

    fn handle(
        &mut self,
        msg: crate::actors::messages::SetPhysicsOrchestratorAddr,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        info!("ForceComputeActor: PhysicsOrchestratorActor address set for sequential pipeline");
        self.physics_orchestrator_addr = Some(msg.addr);
        // It may be a new orchestrator, which has not heard that an initial layout is running.
        if self.is_arranging() {
            self.announce_initial_layout();
        }
    }
}

/// Handler for ResetPositions — re-randomizes all positions on a uniform 3D sphere,
/// re-uploads to GPU, and reheats the simulation so it re-converges from a fresh layout.
impl Handler<crate::actors::messages::ResetPositions> for ForceComputeActor {
    type Result = Result<(), String>;

    fn handle(
        &mut self,
        _msg: crate::actors::messages::ResetPositions,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        let ctx = match &self.shared_context {
            Some(c) => c.clone(),
            None => {
                warn!(
                    "ForceComputeActor: ResetPositions received but GPU context is not initialized"
                );
                return Err("GPU context not available".to_string());
            }
        };

        let num_nodes = self.gpu_state.num_nodes as usize;
        if num_nodes == 0 {
            warn!("ForceComputeActor: ResetPositions received but no nodes are loaded");
            return Err("No nodes loaded in GPU".to_string());
        }

        // Generate uniform sphere distribution for all nodes. Seed the sphere
        // inside the soft-cube envelope (viewport_bounds, the single source of
        // the layout scale) so the reset re-settles compactly instead of
        // spraying to a radius unrelated to the configured bounds. Fall back to
        // a node-count heuristic only when bounds are disabled.
        use rand::Rng;
        let mut rng = rand::thread_rng();
        let sphere_radius = if self.simulation_params.viewport_bounds > 0.0 {
            self.simulation_params.viewport_bounds * 0.6
        } else {
            (num_nodes as f32).cbrt() * 50.0 + 100.0
        };

        let mut positions_x = Vec::with_capacity(num_nodes);
        let mut positions_y = Vec::with_capacity(num_nodes);
        let mut positions_z = Vec::with_capacity(num_nodes);

        for _ in 0..num_nodes {
            // Rejection sampling for uniform sphere distribution
            loop {
                let x: f32 = rng.gen_range(-1.0f32..1.0f32);
                let y: f32 = rng.gen_range(-1.0f32..1.0f32);
                let z: f32 = rng.gen_range(-1.0f32..1.0f32);
                let r2 = x * x + y * y + z * z;
                if r2 <= 1.0 && r2 > 0.0 {
                    let r = r2.sqrt();
                    positions_x.push(x / r * sphere_radius * rng.gen_range(0.1f32..1.0f32));
                    positions_y.push(y / r * sphere_radius * rng.gen_range(0.1f32..1.0f32));
                    positions_z.push(z / r * sphere_radius * rng.gen_range(0.1f32..1.0f32));
                    break;
                }
            }
        }

        // Upload randomized positions to GPU
        let mut compute = match ctx.unified_compute.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                error!("ForceComputeActor: ResetPositions — GPU mutex poisoned, recovering");
                poisoned.into_inner()
            }
        };

        compute
            .upload_positions(&positions_x, &positions_y, &positions_z)
            .map_err(|e| format!("Failed to upload reset positions to GPU: {}", e))?;

        drop(compute);

        // Trigger a full reheat so the simulation re-explores from the new positions
        self.clear_divergence_state();
        self.wake("positions reset", WAKE_STEPS);
        self.reheat(1.0);
        self.stability_iterations = 0;
        self.gpu_state.iteration_count = 0;
        self.position_uploads += 1;
        // The user asked for a new layout: a restart must not bring the old one back.
        self.forget_layout();
        self.last_good_positions = self.read_resident_positions().unwrap_or_default();
        // The random sphere is a seed: with physics off it is laid out once, not shown for ever.
        self.begin_initial_layout();

        info!(
            "ForceComputeActor: Positions reset to uniform sphere (r={:.1}, {} nodes) — full reheat triggered",
            sphere_radius, num_nodes
        );

        Ok(())
    }
}

// =============================================================================
// Phase 7: Broadcast Optimization Message Handlers
// =============================================================================

// =============================================================================
// Phase 5: GPU Backpressure - Token Bucket Flow Control Handler
// =============================================================================

/// The same detection as `AnomalyDetectionActor`, which the server asks. Only that actor writes
/// the scores to the shared node analytics.
impl Handler<RunAnomalyDetection> for ForceComputeActor {
    type Result = ResponseActFuture<Self, Result<AnomalyResult, String>>;

    fn handle(&mut self, msg: RunAnomalyDetection, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "ForceComputeActor: RunAnomalyDetection received for method {:?}",
            msg.params.method
        );

        let shared_context = match &self.shared_context {
            Some(ctx) => ctx.clone(),
            None => {
                return Box::pin(
                    futures::future::ready(Err("GPU context not initialized".to_string()))
                        .into_actor(self),
                );
            }
        };

        if self.gpu_state.num_nodes == 0 {
            return Box::pin(
                futures::future::ready(Err("No graph data uploaded to GPU".to_string()))
                    .into_actor(self),
            );
        }

        let params = msg.params;
        let threshold = params.threshold;
        let started = Instant::now();
        let detection = async move {
            let detection = super::anomaly_detection_actor::detect(shared_context, params).await?;
            Ok(detection.into_result(threshold, started.elapsed().as_millis() as u64))
        };
        Box::pin(detection.into_actor(self))
    }
}

/// Test probe: what this actor has been given.
#[cfg(test)]
#[derive(actix::Message)]
#[rtype(result = "ProbeReceivedReply")]
pub(crate) struct ProbeReceived;

#[cfg(test)]
#[derive(Debug, actix::MessageResponse)]
pub(crate) struct ProbeReceivedReply {
    /// Nodes in the graph it was last given (pending or uploaded).
    pub graph_nodes: Option<usize>,
}

#[cfg(test)]
impl Handler<ProbeReceived> for ForceComputeActor {
    type Result = ProbeReceivedReply;

    fn handle(&mut self, _: ProbeReceived, _: &mut Self::Context) -> Self::Result {
        ProbeReceivedReply {
            graph_nodes: self
                .pending_graph_data
                .as_ref()
                .map(|g| g.nodes.len())
                .or((self.gpu_state.num_nodes > 0).then_some(self.gpu_state.num_nodes as usize)),
        }
    }
}

/// Test probe: the simulation parameters the actor holds.
#[cfg(test)]
#[derive(actix::Message)]
#[rtype(result = "Result<SimulationParams, ()>")]
pub(crate) struct ProbeSimulationParams;

#[cfg(test)]
impl Handler<ProbeSimulationParams> for ForceComputeActor {
    type Result = Result<SimulationParams, ()>;

    fn handle(&mut self, _: ProbeSimulationParams, _: &mut Self::Context) -> Self::Result {
        Ok(self.simulation_params.clone())
    }
}

/// Test probe: the drag/reheat state the actor holds.
#[cfg(test)]
#[derive(actix::Message)]
#[rtype(result = "DragProbe")]
pub(crate) enum ProbeDragState {
    /// Read the state.
    Read,
    /// Clear the reheat so a later write shows whether it re-armed it.
    ClearReheat,
    /// Be busy for so long: messages wait meanwhile.
    Busy(std::time::Duration),
}

#[cfg(test)]
#[derive(Debug, Clone, actix::MessageResponse)]
pub(crate) struct DragProbe {
    pub reheat: f32,
    pub warmup: u32,
    /// Node ids currently pinned on the GPU (held or explicit), sorted.
    pub pinned: Vec<u32>,
    /// Nodes held by a live grab.
    pub held: usize,
    /// True while the post-release settle window is open.
    pub settling: bool,
    /// One-shot velocity kick waiting for the next step.
    pub impulse: f32,
}

#[cfg(test)]
impl Handler<ProbeDragState> for ForceComputeActor {
    type Result = DragProbe;

    fn handle(&mut self, m: ProbeDragState, _: &mut Self::Context) -> Self::Result {
        if matches!(m, ProbeDragState::ClearReheat) {
            self.reheat_factor = 0.0;
            self.stability_warmup_remaining = 0;
        }
        if let ProbeDragState::Busy(time) = m {
            std::thread::sleep(time);
        }
        let mut pinned: Vec<u32> = self.holds.positions().keys().copied().collect();
        pinned.sort_unstable();
        DragProbe {
            reheat: self.reheat_factor,
            warmup: self.stability_warmup_remaining,
            pinned,
            held: self.holds.held_count(),
            settling: self
                .release_settle_until
                .is_some_and(|t| Instant::now() < t),
            impulse: self.pending_impulse,
        }
    }
}

#[cfg(test)]
mod reheat_loop_tests {
    //! The live server re-armed a 2-minute reheat on every settings PUT. These drive the real
    //! `UpdateSimulationParams` handler with the live settings document.
    use super::*;
    use visionclaw_domain::types::PhysicsSettings;

    fn live() -> SimulationParams {
        let ps: PhysicsSettings =
            serde_json::from_str(include_str!("test_fixtures/live_physics_settings.json"))
                .expect("live physics settings fixture parses");
        SimulationParams::from(&ps)
    }

    #[actix::test]
    async fn a_repeated_identical_settings_write_does_not_re_arm_the_reheat() {
        let actor = ForceComputeActor::headless().start();
        actor
            .send(UpdateSimulationParams { params: live() })
            .await
            .unwrap()
            .unwrap();
        actor.send(ProbeDragState::ClearReheat).await.unwrap();
        // The client autosave PUTs the same document again.
        actor
            .send(UpdateSimulationParams { params: live() })
            .await
            .unwrap()
            .unwrap();
        let after = actor.send(ProbeDragState::Read).await.unwrap();
        assert_eq!(after.reheat, 0.0, "an identical write re-armed the reheat");
        assert_eq!(after.warmup, 0, "an identical write re-armed the warmup");
    }

    #[actix::test]
    async fn an_orchestrator_damping_only_write_does_not_re_arm_the_reheat() {
        let actor = ForceComputeActor::headless().start();
        actor
            .send(UpdateSimulationParams { params: live() })
            .await
            .unwrap()
            .unwrap();
        actor.send(ProbeDragState::ClearReheat).await.unwrap();
        // FastSettle override / restore: the orchestrator writes its copy with only damping moved.
        let mut p = live();
        p.damping = 0.4;
        actor
            .send(UpdateSimulationParams { params: p })
            .await
            .unwrap()
            .unwrap();
        let after = actor.send(ProbeDragState::Read).await.unwrap();
        assert_eq!(
            after.reheat, 0.0,
            "a damping-only write re-armed the reheat"
        );
    }
}

#[cfg(test)]
mod hold_physics_tests {
    //! Drag semantics as the physics actor sees them: a release rejoins, an explicit pin
    //! survives, two hands and two clients hold at once, and the GPU steps while held.
    use super::*;

    async fn read(a: &Addr<ForceComputeActor>) -> DragProbe {
        a.send(ProbeDragState::Read).await.unwrap()
    }

    fn hold(holder: u64, node: u32) -> HoldNodes {
        HoldNodes {
            holder,
            holds: vec![(node, [1.0, 2.0, 3.0])],
        }
    }

    #[actix::test]
    async fn drag_end_unpins_the_node_and_opens_the_settle_window() {
        let a = ForceComputeActor::headless().start();
        a.send(hold(1, 7)).await.unwrap();
        assert_eq!(read(&a).await.pinned, vec![7]);
        a.send(ReleaseNodes {
            holder: 1,
            nodes: vec![7],
        })
        .await
        .unwrap();
        let p = read(&a).await;
        assert!(
            p.pinned.is_empty(),
            "a released node must rejoin the physics, not stay pinned"
        );
        assert!(p.settling, "the graph must settle after the release");
        assert!(p.impulse > 0.0, "the release kicks the neighbourhood once");
    }

    #[actix::test]
    async fn an_explicit_pin_survives_a_drag_and_its_release() {
        let a = ForceComputeActor::headless().start();
        a.send(PinNodePositions {
            pins: vec![(7, [0.0; 3])],
            unpin: vec![],
            reheat: false,
        })
        .await
        .unwrap();
        a.send(hold(1, 7)).await.unwrap();
        a.send(ReleaseNodes {
            holder: 1,
            nodes: vec![7],
        })
        .await
        .unwrap();
        assert_eq!(
            read(&a).await.pinned,
            vec![7],
            "the explicit pin must outlive the drag"
        );
        a.send(PinNodePositions {
            pins: vec![],
            unpin: vec![7],
            reheat: true,
        })
        .await
        .unwrap();
        assert!(
            read(&a).await.pinned.is_empty(),
            "an explicit unpin still frees it"
        );
    }

    #[actix::test]
    async fn one_connection_holds_two_nodes_at_once() {
        let a = ForceComputeActor::headless().start();
        a.send(HoldNodes {
            holder: 1,
            holds: vec![(10, [0.0; 3]), (20, [1.0; 3])],
        })
        .await
        .unwrap();
        let p = read(&a).await;
        assert_eq!((p.held, p.pinned), (2, vec![10, 20]));
        a.send(ReleaseNodes {
            holder: 1,
            nodes: vec![10],
        })
        .await
        .unwrap();
        let p = read(&a).await;
        assert_eq!(
            (p.held, p.pinned, p.settling),
            (1, vec![20], false),
            "one hand is still holding"
        );
    }

    #[actix::test]
    async fn two_connections_hold_one_node_each_and_a_disconnect_frees_only_its_own() {
        let a = ForceComputeActor::headless().start();
        a.send(hold(1, 10)).await.unwrap();
        a.send(hold(2, 20)).await.unwrap();
        assert_eq!(read(&a).await.pinned, vec![10, 20]);
        a.send(ReleaseHolder { holder: 1 }).await.unwrap();
        assert_eq!(
            read(&a).await.pinned,
            vec![20],
            "connection 2 keeps its grab"
        );
    }

    #[actix::test]
    async fn the_first_keeps_a_node_that_two_connections_grab() {
        let a = ForceComputeActor::headless().start();
        let release = |holder| ReleaseNodes {
            holder,
            nodes: vec![5],
        };
        assert!(a.send(hold(1, 5)).await.unwrap().is_empty());
        let both = HoldNodes {
            holder: 2,
            holds: vec![(5, [9.0; 3]), (6, [9.0; 3])],
        };
        assert_eq!(a.send(both).await.unwrap(), vec![5], "only 6 was free");
        a.send(release(2)).await.unwrap();
        assert_eq!(read(&a).await.pinned, vec![5, 6], "5 is not 2's to free");
        a.send(release(1)).await.unwrap();
        assert_eq!(read(&a).await.pinned, vec![6]);
        assert!(a.send(hold(2, 5)).await.unwrap().is_empty(), "free again");
    }

    #[actix::test]
    async fn grabbing_cancels_a_standing_reheat() {
        let a = ForceComputeActor::headless().start();
        a.send(UpdateSimulationParams {
            params: SimulationParams::default(),
        })
        .await
        .unwrap()
        .unwrap();
        a.send(hold(1, 5)).await.unwrap();
        assert_eq!(
            read(&a).await.reheat,
            0.0,
            "random per-step noise must not fight the hand"
        );
    }

    #[test]
    fn the_gpu_steps_while_a_node_is_held_even_after_equilibrium() {
        let now = Instant::now();
        // No warmup left (the layout reached equilibrium long ago) and no reheat.
        let o = step_overrides(0, true, None, now, 0.9, 0.4, 0.0);
        assert!(
            o.bypass_stability,
            "the stability kernel must not skip a held step"
        );
        // And without a hold, an equilibrium graph is allowed to skip, as before.
        let idle = step_overrides(0, false, None, now, 0.9, 0.4, 0.0);
        assert!(!idle.bypass_stability);
    }

    #[test]
    fn the_settle_window_steps_and_damps_then_ends() {
        let t0 = Instant::now();
        let until = Some(t0 + std::time::Duration::from_secs(2));
        let during = step_overrides(
            0,
            false,
            until,
            t0 + std::time::Duration::from_millis(500),
            0.9,
            0.4,
            1.0,
        );
        assert!(during.bypass_stability);
        assert_eq!(
            during.damping, 0.9,
            "damping is always the stored value (owner, 2026-11-01)"
        );
        assert_eq!(
            during.global_speed, HOLD_GLOBAL_SPEED,
            "the settle window keeps the speed floor (owner, 2026-11-01)"
        );
        assert_eq!(
            during.reheat, 0.0,
            "no settings noise while the graph is settling"
        );
        let after = step_overrides(
            0,
            false,
            until,
            t0 + std::time::Duration::from_secs(3),
            0.9,
            0.4,
            0.0,
        );
        assert!(!after.bypass_stability);
        assert_eq!(after.damping, 0.9);
        assert_eq!(
            after.global_speed, 0.4,
            "the stored speed returns after the window"
        );
    }

    #[test]
    fn a_hold_withholds_the_settings_reheat_and_keeps_the_configured_damping() {
        let o = step_overrides(100, true, None, Instant::now(), 0.9, 0.4, 1.0);
        assert_eq!(o.reheat, 0.0);
        assert_eq!(
            o.damping, 0.9,
            "the damping is not touched while the hand moves"
        );
        assert_eq!(
            o.global_speed, HOLD_GLOBAL_SPEED,
            "the whole graph answers the hand faster"
        );
        // A configured damping already below the settle value is not weakened.
        let strong = step_overrides(
            0,
            false,
            Some(Instant::now() + std::time::Duration::from_secs(1)),
            Instant::now(),
            0.3,
            3.0,
            0.0,
        );
        assert_eq!(strong.damping, 0.3);
        assert_eq!(
            strong.global_speed, 3.0,
            "a stored speed above the floor is not lowered"
        );
    }

    #[test]
    fn the_elastic_overlay_is_on_for_a_hold_and_its_settle_window_only() {
        let t0 = Instant::now();
        let until = Some(t0 + std::time::Duration::from_secs(2));
        let ov = |held: bool, settle: Option<Instant>, now: Instant| {
            step_overrides(0, held, settle, now, 0.9, 0.4, 0.0).elastic_overlay
        };
        assert!(
            !ov(false, None, t0),
            "idle: stored LinLog and adaptive speed"
        );
        assert!(ov(true, None, t0), "held");
        assert!(
            ov(true, until, t0),
            "a re-grab inside the settle window stays on"
        );
        assert!(
            ov(false, until, t0 + std::time::Duration::from_millis(1999)),
            "settling"
        );
        assert!(
            !ov(false, until, t0 + std::time::Duration::from_secs(2)),
            "off the moment the window ends"
        );
        assert!(
            !ov(false, None, t0 + std::time::Duration::from_secs(1)),
            "a cancelled settle window (release_settle_until = None) ends it at once"
        );
    }

    #[test]
    fn the_springs_run_while_held_and_stop_at_release_though_verlet_runs_on() {
        let t0 = Instant::now();
        let until = Some(t0 + std::time::Duration::from_secs(2));
        let o = |held: bool, settle: Option<Instant>| {
            step_overrides(0, held, settle, t0, 0.9, 0.4, 0.0)
        };
        assert!(o(true, None).hold_springs, "held: springs on");
        assert!(
            o(true, until).hold_springs,
            "a re-grab inside the window: springs on"
        );
        let released = o(false, until);
        assert!(
            released.elastic_overlay && !released.hold_springs,
            "settling: Verlet runs, nothing pulls the node back to its pre-grab shape"
        );
        assert!(!o(false, None).hold_springs, "idle: springs off");
    }
}

#[cfg(test)]
mod stored_layout_mode_tests {
    //! ADR-2140: the actor holds the layout mode and bias terms it is given. It neither
    //! preserves a mode of its own nor fills defaults.
    use super::*;
    use visionclaw_domain::types::layout::LayoutMode;
    use visionclaw_domain::types::PhysicsSettings;

    async fn held_after(update: SimulationParams) -> SimulationParams {
        let actor = ForceComputeActor::headless().start();
        actor
            .send(UpdateSimulationParams { params: update })
            .await
            .unwrap()
            .expect("the headless actor accepts a valid update");
        actor.send(ProbeSimulationParams).await.unwrap().unwrap()
    }

    fn stored(mode: LayoutMode) -> SimulationParams {
        let ps = PhysicsSettings {
            layout_mode: mode,
            sssp_enabled: false,
            ..Default::default()
        };
        SimulationParams::from(&ps)
    }

    #[actix::test]
    async fn the_actor_holds_the_stored_mode_with_its_resolved_numbers_and_stored_toggle() {
        let held = held_after(stored(LayoutMode::DagLeftRight)).await;
        assert_eq!(held.layout_mode, LayoutMode::DagLeftRight);
        assert_eq!(held.layer_bias_k, 1.0);
        assert_eq!(held.layer_spacing, 60.0);
        assert_eq!(
            held.center_gravity_k, 0.2,
            "the stored 0.2 is above the old floor"
        );
        assert!(
            !held.use_sssp_distances,
            "a stored false is obeyed in a DAG mode"
        );
    }

    #[actix::test]
    async fn an_update_that_names_another_mode_is_not_overridden_by_the_actor() {
        // The actor used to keep its own mode and ignore the one it was given.
        let actor = ForceComputeActor::headless().start();
        for mode in [
            LayoutMode::Radial,
            LayoutMode::ForceDirected,
            LayoutMode::TypeClustering,
        ] {
            actor
                .send(UpdateSimulationParams {
                    params: stored(mode),
                })
                .await
                .unwrap()
                .unwrap();
            let held = actor.send(ProbeSimulationParams).await.unwrap().unwrap();
            assert_eq!(held.layout_mode, mode);
        }
    }

    #[actix::test]
    async fn the_actor_fills_no_default_of_its_own() {
        // A bare update in Radial mode with zero biases stays zero: resolution is the
        // conversion's job, and this update did not come from it.
        let raw = SimulationParams {
            layout_mode: LayoutMode::Radial,
            dag_bias_k: 0.0,
            dag_level_distance: 0.0,
            ..Default::default()
        };
        let held = held_after(raw).await;
        assert_eq!((held.dag_bias_k, held.dag_level_distance), (0.0, 0.0));
    }

    #[test]
    fn a_mode_only_switch_changes_the_gpu_image_the_gate_compares() {
        let a = stored(LayoutMode::ForceDirected);
        let b = stored(LayoutMode::TypeClustering);
        assert!(gpu_image_changed(&a, &b));
    }
}

/// After the last release the graph is stepped every tick at the speed floor for this long, so it
/// is visibly at rest about two seconds after the hand lets go.
const RELEASE_SETTLE_WINDOW: std::time::Duration = std::time::Duration::from_secs(2);

/// A hold not written for this long is released by the actor itself. Longer than the socket's
/// own 2 s drag timeout, so that normally fires first.
const HOLD_EXPIRY: std::time::Duration = std::time::Duration::from_secs(5);

/// Floor for `global_speed` while any node is held and through the settle window.
///
/// Measured on the GPU (`held_node_response_by_parameter`, live FA2 integrator): the integrator
/// sets velocity from `force * global_speed`, so this is the only stored parameter that moves the
/// neighbours of a held node faster. `damping`, `max_force` and `max_velocity` change nothing
/// there. Over 120 steps a neighbour of a node held 300 units out moves 4.5 units at the stored
/// 0.4, 19 at 2.0 and 55 at 8.0. 2.0 is five times the stored value and the response is about
/// four times higher. It applies while something is held and through the settle window (owner,
/// 2026-11-01, keeping the original span despite R16's ring-graph measurement of more residual
/// motion in the window).
const HOLD_GLOBAL_SPEED: f32 = 2.0;

/// One-shot velocity kick (a random vector of magnitude up to `2 * RELEASE_IMPULSE` per node)
/// applied once when a node rejoins, so a graph at exact rest is not skipped by the stability
/// kernel. It replaces the old per-step reheat for pin events.
const RELEASE_IMPULSE: f32 = 0.05;

/// What one physics step runs with, given who is holding what.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StepOverrides {
    /// Force the GPU to step (disable the stability-skip kernel).
    pub bypass_stability: bool,
    /// Damping the integrator uses this step (inert under the FA2 integrator, which sets velocity
    /// from force directly; effective in the Verlet mode).
    pub damping: f32,
    /// `global_speed` the integrator uses this step.
    pub global_speed: f32,
    /// Per-step random velocity noise (the settings reheat).
    pub reheat: f32,
    /// Spring mode while held (ADR-2169 amendment, owner-accepted 2026-11-01): the GPU adds a
    /// linear spring overlay and integrates with Verlet. On for a hold and its settle window.
    pub elastic_overlay: bool,
    /// The overlay's spring term: a hold only. A release ends it so the node is placed where it
    /// was dropped; the Verlet integrator still runs through the settle window.
    pub hold_springs: bool,
}

/// Whether the next step reads the velocities it starts from. ForceAtlas2 adaptive speed sets each
/// velocity from the force alone, so a perturbation written before such a step is discarded, and
/// writing one costs a round trip of all three velocity arrays. The elastic overlay (a hold and its
/// settle window) always integrates with Verlet, which accumulates velocity.
fn velocity_carries_over(params: &SimulationParams, elastic_overlay: bool) -> bool {
    elastic_overlay || !params.adaptive_speed
}

/// Decide the stability bypass, damping and reheat for one step.
///
/// * While any node is held, by any client, the GPU steps every tick and the settings reheat is
///   withheld: random per-step noise would fight the hand.
/// * For `RELEASE_SETTLE_WINDOW` after the last release the GPU still steps every tick at the
///   same speed floor. Damping is always the stored value (owner, 2026-11-01).
/// * The elastic spring overlay is on for exactly the same two spans (a hold, then the settle
///   window) and off otherwise, so LinLog and adaptive speed return when it ends.
/// * Otherwise the settings warmup and reheat apply as they always did.
pub(crate) fn step_overrides(
    warmup_remaining: u32,
    any_held: bool,
    settle_until: Option<Instant>,
    now: Instant,
    base_damping: f32,
    base_global_speed: f32,
    reheat: f32,
) -> StepOverrides {
    let settling = !any_held && settle_until.is_some_and(|t| now < t);
    StepOverrides {
        bypass_stability: warmup_remaining > 0 || any_held || settling,
        global_speed: if any_held || settling {
            base_global_speed.max(HOLD_GLOBAL_SPEED)
        } else {
            base_global_speed
        },
        damping: base_damping,
        reheat: if any_held || settling { 0.0 } else { reheat },
        elastic_overlay: any_held || settling,
        hold_springs: any_held,
    }
}

/// Names of the fields that make two parameter sets differ, for the "params CHANGED" log. A
/// repeated settings write that the gate keeps calling a change shows here which field it is.
fn changed_gpu_fields(cur: &SimulationParams, new: &SimulationParams) -> Vec<&'static str> {
    let (a, b) = (SimParams::from(cur), SimParams::from(new));
    let (ab, bb) = (bytemuck::bytes_of(&a), bytemuck::bytes_of(&b));
    let mut out: Vec<&'static str> = crate::models::simulation_params::simparams_actual_layout()
        .iter()
        .filter(|f| ab[f.offset..f.offset + 4] != bb[f.offset..f.offset + 4])
        .map(|f| f.name)
        .collect();
    let (a, b) = (cur.force_settings.fields(), new.force_settings.fields());
    out.extend(a.iter().zip(&b).filter(|(a, b)| a != b).map(|(a, _)| a.0));
    if cur.semantic != new.semantic {
        out.push("semantic");
    }
    if out.is_empty() {
        out.push("(a host-side field outside the GPU image)");
    }
    out
}

#[cfg(test)]
mod changed_fields_tests {
    use super::*;

    #[test]
    fn the_log_names_the_field_that_differs() {
        let cur = SimulationParams::default();
        let mut new = cur.clone();
        new.damping = 0.5;
        new.rest_length += 3.0;
        let names = changed_gpu_fields(&cur, &new);
        assert!(
            names.contains(&"damping") && names.contains(&"rest_length"),
            "{names:?}"
        );
        assert_eq!(names.len(), 2, "{names:?}");
        let mut new = cur.clone();
        new.force_settings.repulsion_cross_domain += 1.0;
        assert_eq!(changed_gpu_fields(&cur, &new), ["repulsion_cross_domain"]);
    }
}

/// The mean speed and the summed kinetic energy (`0.5·|v|²`). `None` without any node.
fn speed_and_energy(velocities: impl ExactSizeIterator<Item = Vec3>) -> Option<(f32, f32)> {
    let nodes = velocities.len();
    let (speed, energy) = velocities.fold((0.0, 0.0), |(speed, energy), v| {
        (speed + v.length(), energy + 0.5 * v.length_squared())
    });
    (nodes > 0).then(|| (speed / nodes as f32, energy))
}

/// The lock, or `None` while another thread holds it. A panic elsewhere poisons a lock for good,
/// so that must not read as busy.
fn lock_unless_busy<T>(lock: &std::sync::Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    match lock.try_lock() {
        Ok(guard) => Some(guard),
        Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// True when `new` lays the graph out as `cur` does: everything this actor reads from the settings.
pub(crate) fn same_layout_inputs(cur: &SimulationParams, new: &SimulationParams) -> bool {
    same_gpu_inputs(cur, new)
        && cur.repulsion_mode == new.repulsion_mode
        && cur.weighting_profile(None) == new.weighting_profile(None)
}

/// True when every GPU-relevant field of `new` equals `cur` (the idempotency gate of
/// `UpdateSimulationParams`). Pure, so the gate is unit-testable without an actor.
fn same_gpu_inputs(cur: &SimulationParams, new: &SimulationParams) -> bool {
    let eps = 1e-5_f32; // Slightly larger than EPSILON to catch floating-point round-trips
    (cur.spring_k - new.spring_k).abs() < eps
            && (cur.repel_k - new.repel_k).abs() < eps
            && (cur.damping - new.damping).abs() < eps
            && (cur.dt - new.dt).abs() < eps
            && (cur.max_velocity - new.max_velocity).abs() < eps
            && (cur.max_force - new.max_force).abs() < eps
            && (cur.center_gravity_k - new.center_gravity_k).abs() < eps
            && (cur.temperature - new.temperature).abs() < eps
            && (cur.cluster_strength - new.cluster_strength).abs() < eps
            && (cur.alignment_strength - new.alignment_strength).abs() < eps
            && (cur.separation_radius - new.separation_radius).abs() < eps
            && (cur.cooling_rate - new.cooling_rate).abs() < eps
            && (cur.viewport_bounds - new.viewport_bounds).abs() < eps
            && (cur.boundary_damping - new.boundary_damping).abs() < eps
            && (cur.gravity - new.gravity).abs() < eps
            && (cur.axis_compression_z - new.axis_compression_z).abs() < eps
            && cur.enable_dual_disc_layout == new.enable_dual_disc_layout
            && cur.adaptive_speed == new.adaptive_speed
            && cur.iterations == new.iterations
            && cur.use_sssp_distances == new.use_sssp_distances
            && cur.warmup_iterations == new.warmup_iterations
            && cur.constraint_ramp_frames == new.constraint_ramp_frames
            && (cur.constraint_max_force_per_node - new.constraint_max_force_per_node).abs()
                < eps
            && (cur.spring_k_knowledge - new.spring_k_knowledge).abs() < eps
            && (cur.spring_k_ontology - new.spring_k_ontology).abs() < eps
            && (cur.spring_k_agent - new.spring_k_agent).abs() < eps
            // DAG radial bias (PHASE 2) is GPU-relevant — omitting these fields
            // silently drops DAG-only settings changes at the early return below.
            && (cur.dag_bias_k - new.dag_bias_k).abs() < eps
            && (cur.dag_level_distance - new.dag_level_distance).abs() < eps
            // Stratified planes (ADR-141 P2) are GPU-relevant — omitting these fields
            // silently drops plane-only settings changes at the early return below.
            && (cur.plane_bias_k - new.plane_bias_k).abs() < eps
            && (cur.plane_spacing - new.plane_spacing).abs() < eps
            // Sugiyama layer spring (ADR-141 P4) is GPU-relevant — omitting these
            // fields silently drops layer-only settings changes at the early return.
            && (cur.layer_bias_k - new.layer_bias_k).abs() < eps
            && (cur.layer_spacing - new.layer_spacing).abs() < eps
            // Radial shell centre (ADR-141 P3) rides SimParams.radial_center — omitting
            // it would silently drop an Ego re-centre at the early return below.
            && (cur.radial_center[0] - new.radial_center[0]).abs() < eps
            && (cur.radial_center[1] - new.radial_center[1]).abs() < eps
            && (cur.radial_center[2] - new.radial_center[2]).abs() < eps
            // Layout mode (ADR-141 P1) is GPU-relevant — it rides SimParams.layout_mode.
            // Omitting it would silently drop a mode-only switch at the early return.
            && cur.layout_mode == new.layout_mode
            // The semantic group is not part of the SimParams image: compare it directly.
            && cur.semantic == new.semantic
            // Nor are the numbers the kernels read beside it.
            && cur.force_settings == new.force_settings
            // Catch-all: anything else the GPU would receive differently (see gpu_image_changed).
            && !gpu_image_changed(cur, new)
}

/// True when the two parameter sets would put different bytes on the GPU.
///
/// The settings gate used to compare a hand-maintained field list, so every GPU field
/// someone forgot to add (ten of them: `rest_length`, `global_speed`, `scaling_ratio`,
/// `grid_cell_size`, ...) was silently dropped while the PUT still answered 200 and
/// broadcast the value as applied. Comparing the exact `SimParams` image the kernels
/// receive cannot miss a field. Conversion is deterministic (fixed seed, iteration 0),
/// so equal settings give equal bytes.
fn gpu_image_changed(cur: &SimulationParams, new: &SimulationParams) -> bool {
    let (a, b) = (SimParams::from(cur), SimParams::from(new));
    bytemuck::bytes_of(&a) != bytemuck::bytes_of(&b)
}

#[cfg(test)]
mod gpu_image_gate_tests {
    use super::*;

    fn changed(mutate: impl FnOnce(&mut SimulationParams)) -> bool {
        let cur = SimulationParams::default();
        let mut new = cur.clone();
        mutate(&mut new);
        gpu_image_changed(&cur, &new)
    }

    #[test]
    fn identical_settings_are_unchanged_so_redundant_autosaves_do_not_reheat() {
        let cur = SimulationParams::default();
        assert!(!gpu_image_changed(&cur, &cur.clone()));
    }

    #[test]
    fn every_field_the_old_gate_dropped_is_now_seen() {
        assert!(changed(|p| p.rest_length += 10.0), "rest_length");
        assert!(changed(|p| p.global_speed += 0.1), "global_speed");
        assert!(
            changed(|p| p.lin_log_mode = !p.lin_log_mode),
            "lin_log_mode"
        );
        assert!(changed(|p| p.grid_cell_size += 5.0), "grid_cell_size");
        assert!(
            changed(|p| p.sssp_alpha = Some(p.sssp_alpha.unwrap_or(0.0) + 0.2)),
            "sssp_alpha"
        );
        assert!(
            changed(|p| p.enable_bounds = !p.enable_bounds),
            "enable_bounds"
        );
        // min_distance is deliberately absent: it never reaches a kernel (the semantic-forces
        // actor keeps its own collision.min_distance), so it is a dead setting, not a dropped one.
        assert!(changed(|p| p.scaling_ratio += 1.0), "scaling_ratio");
        assert!(
            changed(|p| p.max_repulsion_dist += 10.0),
            "max_repulsion_dist"
        );
    }

    /// The numbers beside `SimParams` are in no image of it: without a comparison of their own, a
    /// slider would be stored and shown and move nothing.
    #[test]
    fn a_change_of_the_numbers_beside_sim_params_is_seen() {
        use crate::models::simulation_params::ForceSettings;
        let cur = SimulationParams::default();
        for (name, value) in ForceSettings::default().fields() {
            let camel = visionclaw_domain::types::physics_fields::PHYSICS_FIELDS
                .iter()
                .find(|f| f.name == name)
                .unwrap()
                .path;
            let mut doc = serde_json::to_value(&cur).unwrap();
            doc["forceSettings"][camel] = serde_json::json!(value + 0.01);
            let new: SimulationParams = serde_json::from_value(doc).unwrap();
            assert!(!same_layout_inputs(&cur, &new), "{name}");
        }
        assert!(same_layout_inputs(&cur, &cur.clone()));
    }

    #[test]
    fn ordinary_fields_are_still_seen() {
        assert!(changed(|p| p.repel_k += 5.0), "repel_k");
        assert!(changed(|p| p.damping -= 0.05), "damping");
    }
}

/// Derive the semantic metadata for `graph` and put it on the GPU with `cfg` (the stored
/// `physics.semantic` group). On any failure the semantic state is cleared and the error is
/// logged: semantic forces are then OFF for this graph, visibly, never silently approximated.
fn refresh_semantic(
    compute: &mut crate::utils::unified_gpu_compute::UnifiedGPUCompute,
    engine: &mut crate::gpu::semantic_forces::SemanticForcesEngine,
    graph: &visionclaw_domain::models::graph::GraphData,
    cfg: &visionclaw_domain::types::SemanticForces,
) {
    use crate::services::semantic_type_registry::SEMANTIC_TYPE_REGISTRY;
    use crate::utils::unified_gpu_compute::semantic::SemanticInputs;
    let result = (|| -> anyhow::Result<()> {
        engine.initialize(graph).map_err(|e| anyhow::anyhow!(e))?;
        let inputs = SemanticInputs::from_engine(engine, graph)?;
        let ptx = visionclaw_gpu::ptx_loader::load_ptx_module_sync(
            visionclaw_gpu::ptx_loader::PTXModule::SemanticForces,
        )
        .map_err(|e| anyhow::anyhow!(e))?;
        compute.enable_semantic(&ptx, &inputs, cfg)?;
        let table = SEMANTIC_TYPE_REGISTRY.build_gpu_buffer();
        if let Some(sem) = compute.semantic.as_mut() {
            sem.set_relationships(
                &table,
                !table.is_empty(),
                SEMANTIC_TYPE_REGISTRY.version() as i32,
            )?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => info!(
            "ForceComputeActor: semantic forces ready for {} nodes (active={})",
            graph.nodes.len(),
            compute.semantic_active
        ),
        Err(e) => {
            error!("ForceComputeActor: semantic forces UNAVAILABLE for this graph: {e:#}");
            compute.semantic = None;
            compute.semantic_active = false;
        }
    }
}

/// Build the complete position snapshot from the GPU readback: one entry per node, in node order.
///
/// Every position broadcast is a FULL snapshot. A node whose position is not finite (a physics
/// fault) cannot be sent, so it is omitted and COUNTED: the caller logs an error naming the
/// shortfall rather than letting an incomplete frame pass as complete. On a healthy run the
/// count is always 0 (verified on the live stream: every frame carries every node).
fn complete_snapshot(
    node_ids: &[u32],
    pv: &[(Vec3, Vec3)],
) -> (Vec<(u32, BinaryNodeDataClient)>, usize) {
    let mut out = Vec::with_capacity(node_ids.len());
    let mut omitted = 0usize;
    for (idx, &node_id) in node_ids.iter().enumerate() {
        let Some(&(position, velocity)) = pv.get(idx) else {
            omitted += 1;
            continue;
        };
        if !position.x.is_finite() || !position.y.is_finite() || !position.z.is_finite() {
            omitted += 1;
            continue;
        }
        out.push((
            node_id,
            BinaryNodeDataClient::new(
                node_id,
                glam_to_vec3data(position),
                glam_to_vec3data(velocity),
            ),
        ));
    }
    (out, omitted)
}

#[cfg(test)]
mod complete_snapshot_tests {
    use super::*;

    #[test]
    fn a_healthy_readback_yields_every_node_in_order() {
        let ids = [10u32, 11, 12];
        let pv = [
            (Vec3::new(1.0, 2.0, 3.0), Vec3::ZERO),
            (Vec3::new(4.0, 5.0, 6.0), Vec3::ZERO),
            (Vec3::new(7.0, 8.0, 9.0), Vec3::ZERO),
        ];
        let (out, omitted) = complete_snapshot(&ids, &pv);
        assert_eq!(omitted, 0);
        assert_eq!(
            out.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            vec![10, 11, 12]
        );
    }

    #[test]
    fn a_non_finite_position_is_counted_not_hidden() {
        let ids = [1u32, 2, 3, 4];
        let pv = [
            (Vec3::new(f32::NAN, 0.0, 0.0), Vec3::ZERO),
            (Vec3::ZERO, Vec3::ZERO),
            (Vec3::new(0.0, f32::INFINITY, 0.0), Vec3::ZERO),
            (Vec3::ZERO, Vec3::ZERO),
        ];
        let (out, omitted) = complete_snapshot(&ids, &pv);
        assert_eq!(
            omitted, 2,
            "the shortfall is reported so the caller can raise an error"
        );
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn a_short_readback_is_a_shortfall_too() {
        let (out, omitted) = complete_snapshot(&[1, 2, 3], &[(Vec3::ZERO, Vec3::ZERO)]);
        assert_eq!((out.len(), omitted), (1, 2));
    }
}

/// Steps per timing log line.
const STEP_TIMING_WINDOW: u32 = 120;

/// Microseconds accumulated inside the step's blocking section since the last timing line:
/// [waiting for the GPU access gate, waiting for the compute mutex, kernels (`execute`), readback].
/// Statics because the blocking closure runs on another thread and the line is logged by the actor.
static PHASE_US: [std::sync::atomic::AtomicU64; 4] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

fn add_phase(slot: usize, since: Instant) {
    PHASE_US[slot].fetch_add(
        since.elapsed().as_micros() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Sub-phases of the `execute` kernel bucket, in launch order. Opt-in (see
/// [`kernel_stage_profiling`]) because attributing time to a stage means synchronising the stream
/// at every boundary, which serialises work the GPU would otherwise overlap.
pub(crate) const KERNEL_STAGE_NAMES: [&str; 10] = [
    "stability gate",
    "aabb reduce",
    "build_grid",
    "thrust sort",
    "cell bounds",
    "force pass",
    "cohesion",
    "degree gravity",
    "semantic",
    "integrate",
];

static KERNEL_STAGE_US: [std::sync::atomic::AtomicU64; 10] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 10];
static KERNEL_STAGE_LAST_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static KERNEL_STAGE_FORCED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn kernel_stage_epoch() -> Instant {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// True when per-stage kernel timing is on: `VISIONCLAW_STEP_STAGES=1` in the environment (read
/// once), or [`set_kernel_stage_profiling`] (tests).
pub(crate) fn kernel_stage_profiling() -> bool {
    static ENV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    KERNEL_STAGE_FORCED.load(std::sync::atomic::Ordering::Relaxed)
        || *ENV.get_or_init(|| std::env::var("VISIONCLAW_STEP_STAGES").is_ok_and(|v| v == "1"))
}

/// Force per-stage kernel timing on or off regardless of the environment.
#[cfg(test)]
pub(crate) fn set_kernel_stage_profiling(on: bool) {
    KERNEL_STAGE_FORCED.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Open a profiled step: stage 0 starts now. No-op unless profiling is on.
pub(crate) fn kernel_stage_begin() {
    if kernel_stage_profiling() {
        KERNEL_STAGE_LAST_US.store(
            kernel_stage_epoch().elapsed().as_micros() as u64,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
}

/// Close stage `idx`: wait for the stream, charge the time since the previous mark.
pub(crate) fn kernel_stage_mark(stream: &cust::stream::Stream, idx: usize) {
    use std::sync::atomic::Ordering::Relaxed;
    if !kernel_stage_profiling() {
        return;
    }
    let _ = stream.synchronize();
    let now = kernel_stage_epoch().elapsed().as_micros() as u64;
    let last = KERNEL_STAGE_LAST_US.swap(now, Relaxed);
    KERNEL_STAGE_US[idx].fetch_add(now.saturating_sub(last), Relaxed);
}

/// Drain the per-stage accumulators (microseconds since the last drain).
pub(crate) fn take_kernel_stage_us() -> [u64; 10] {
    let mut out = [0u64; 10];
    for (o, a) in out.iter_mut().zip(KERNEL_STAGE_US.iter()) {
        *o = a.swap(0, std::sync::atomic::Ordering::Relaxed);
    }
    out
}

/// Rolling timing of the compute step, so "why is the physics tick slow" is a log line and not a
/// guess. `period` is start-to-start (what the stream rate follows), `gpu` is handler start to
/// kernels + readback done (includes waiting for the GPU lock), `total` adds the CPU
/// post-processing on the actor thread. period - total is time spent outside this actor.
#[derive(Default)]
struct StepTiming {
    last_begin: Option<Instant>,
    period_ms: f64,
    gpu_ms: f64,
    total_ms: f64,
    n: u32,
}

impl StepTiming {
    fn begin(&mut self, now: Instant) {
        if let Some(prev) = self.last_begin {
            self.period_ms += now.duration_since(prev).as_secs_f64() * 1000.0;
        }
        self.last_begin = Some(now);
    }

    /// Record one finished step; returns a log line every `STEP_TIMING_WINDOW` steps.
    fn finish(&mut self, gpu_ms: f64, total_ms: f64, iteration: u32) -> Option<String> {
        self.gpu_ms += gpu_ms;
        self.total_ms += total_ms;
        self.n += 1;
        if self.n < STEP_TIMING_WINDOW {
            return None;
        }
        let n = f64::from(self.n);
        let ph: Vec<f64> = PHASE_US
            .iter()
            .map(|a| a.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / 1000.0 / n)
            .collect();
        let stages_us = take_kernel_stage_us();
        let stages = if stages_us.iter().any(|&u| u > 0) {
            let parts: Vec<String> = KERNEL_STAGE_NAMES
                .iter()
                .zip(stages_us)
                .map(|(name, u)| format!("{name} {:.2}", u as f64 / 1000.0 / n))
                .collect();
            format!(", execute stages (synchronised) [{}]", parts.join(", "))
        } else {
            String::new()
        };
        let line = format!(
            "ForceComputeActor: step timing (last {} steps, iter {}): period {:.1} ms ({:.1} Hz), kernels+readback {:.1} ms [gate wait {:.1}, mutex wait {:.1}, execute {:.1}, readback {:.1}], total in actor {:.1} ms, outside actor {:.1} ms{}",
            self.n, iteration, self.period_ms / n, 1000.0 * n / self.period_ms.max(1e-9), self.gpu_ms / n, ph[0], ph[1], ph[2], ph[3], self.total_ms / n, (self.period_ms - self.total_ms) / n, stages
        );
        self.period_ms = 0.0;
        self.gpu_ms = 0.0;
        self.total_ms = 0.0;
        self.n = 0;
        Some(line)
    }
}

#[cfg(test)]
mod step_timing_tests {
    use super::*;

    #[test]
    fn a_line_is_logged_once_per_window_with_the_right_averages() {
        let mut t = StepTiming::default();
        let t0 = Instant::now();
        let mut line = None;
        for i in 0..STEP_TIMING_WINDOW {
            t.begin(t0 + std::time::Duration::from_millis(70 * u64::from(i)));
            line = t.finish(20.0, 25.0, i);
            if i + 1 < STEP_TIMING_WINDOW {
                assert!(line.is_none(), "no line before the window fills");
            }
        }
        let line = line.expect("a line at the end of the window");
        // 119 intervals of 70 ms over 120 steps: ~69 ms period, kernels 20, total 25
        assert!(line.contains("kernels+readback 20.0 ms ["), "{line}");
        assert!(line.contains("total in actor 25.0 ms"), "{line}");
        assert!(line.contains("period 69."), "{line}");
        assert!(t.n == 0 && t.gpu_ms == 0.0, "the window resets");
    }
}

#[cfg(test)]
mod pinning_tests {
    //! Pure, actor-free tests for the pinned-node mask bookkeeping (PHASE 1):
    //! GPU mask construction (the pin set itself is `HoldRegistry`), tested without a live
    //! actor or GPU context (mirrors the settlement_tests precedent).
    use super::ForceComputeActor as FCA;
    use super::HoldRegistry;
    use crate::utils::unified_gpu_compute::HOLD_MASK_HELD;
    use std::time::Instant;

    #[test]
    fn the_mask_tells_a_held_node_from_a_pinned_one_at_its_gpu_index() {
        let mut holds = HoldRegistry::new();
        holds.pin(20, [0.0; 3]);
        holds.hold(7, 40, [0.0; 3], Instant::now());
        let mask = FCA::build_pinned_mask(&[10, 20, 30, 40, 50], &holds);
        assert_eq!(mask, vec![0, 1, 0, HOLD_MASK_HELD, 0]);
    }

    #[test]
    fn a_pinned_node_reads_as_held_only_while_it_is_held() {
        let mut holds = HoldRegistry::new();
        holds.pin(20, [0.0; 3]);
        holds.hold(7, 20, [1.0; 3], Instant::now());
        assert_eq!(FCA::build_pinned_mask(&[20], &holds), vec![HOLD_MASK_HELD]);
        holds.release(7, 20);
        assert_eq!(FCA::build_pinned_mask(&[20], &holds), vec![1]);
    }

    #[test]
    fn a_stale_pin_or_an_empty_set_marks_nothing() {
        let mut holds = HoldRegistry::new();
        assert_eq!(FCA::build_pinned_mask(&[1, 2, 3], &holds), vec![0, 0, 0]);
        holds.pin(999, [0.0; 3]);
        assert_eq!(FCA::build_pinned_mask(&[1, 2, 3], &holds), vec![0, 0, 0]);
    }
}

#[cfg(test)]
mod dag_rank_tests {
    //! Pure, actor-free tests for the PHASE 2 DAG rank BFS: root detection,
    //! layered depth, cycle-safety, unreachable/unranked handling.
    use super::ForceComputeActor as FCA;
    use std::collections::HashMap;

    /// The ranks of nodes whose names have the order of their places.
    fn ranks_of(nodes: usize, pairs: &[(usize, usize)]) -> Vec<f32> {
        FCA::compute_dag_ranks(&(0..nodes).collect::<Vec<_>>(), pairs)
    }

    #[test]
    fn empty_hierarchy_yields_all_unranked() {
        let ranks = ranks_of(4, &[]);
        assert_eq!(ranks, vec![-1.0, -1.0, -1.0, -1.0]);
    }

    // ── ADR-2035 amendment (N-14): rank from provenance, not the force label ──

    const SUBCLASS: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
    const EQUIVALENT: &str = "http://www.w3.org/2002/07/owl#equivalentClass";
    const SUB_PROPERTY: &str = "http://www.w3.org/2000/01/rdf-schema#subPropertyOf";

    /// The edge `relation_edges` writes for an `is-a` frontmatter relation:
    /// the collapsed force label plus the predicate it was folded from.
    fn ingested(
        source: u32,
        target: u32,
        predicate: &str,
    ) -> visionclaw_domain::models::edge::Edge {
        visionclaw_domain::models::edge::Edge::new(source, target, 1.6)
            .with_edge_type("hierarchical".to_string())
            .with_owl_property_iri(predicate.to_string())
    }

    fn identity_indices(ids: &[u32]) -> HashMap<u32, usize> {
        ids.iter().enumerate().map(|(i, &id)| (id, i)).collect()
    }

    #[test]
    fn a_domain_root_never_ranks_below_its_own_members() {
        // The live inversion. Members A ⊑ B (an asserted subclass edge), and the
        // synthetic domain root that `materialise_domain_roots` hangs over both.
        // Membership is not subsumption: the root must not become a CHILD of
        // the pages it groups.
        const A: u32 = 1;
        const B: u32 = 2;
        const ROOT: u32 = 900;
        let edges = vec![
            ingested(A, B, SUBCLASS),
            crate::services::github_sync_service::domain_membership_edge(ROOT, A),
            crate::services::github_sync_service::domain_membership_edge(ROOT, B),
        ];
        let idx = identity_indices(&[A, B, ROOT]);
        let ranks = ranks_of(3, &FCA::hierarchy_pairs(&edges, &idx));

        assert_eq!(ranks[idx[&B]], 0.0, "B is the superclass: the top layer");
        assert_eq!(ranks[idx[&A]], 1.0, "A ⊑ B sits one layer down");
        assert!(
            !(ranks[idx[&ROOT]] > ranks[idx[&A]] || ranks[idx[&ROOT]] > ranks[idx[&B]]),
            "domain root ranked below its members: {ranks:?}"
        );
        assert_eq!(
            ranks[idx[&ROOT]], -1.0,
            "membership contributes no layer, so the root takes no DAG bias"
        );
    }

    #[test]
    fn folded_non_subsumption_predicates_do_not_rank() {
        // The ingest folds owl:equivalentClass and rdfs:subPropertyOf into the
        // same `hierarchical` force label as rdfs:subClassOf. Neither is class
        // subsumption (one is symmetric, the other is a property hierarchy), so
        // the provenance must keep them out of the rank space.
        let edges = vec![ingested(1, 2, EQUIVALENT), ingested(3, 4, SUB_PROPERTY)];
        let idx = identity_indices(&[1, 2, 3, 4]);
        assert!(FCA::hierarchy_pairs(&edges, &idx).is_empty());
    }

    #[test]
    fn asserted_and_inferred_subclass_edges_rank_child_below_parent() {
        // Asserted (ingest) and entailed (Whelk materialiser) subsumption both
        // carry the subClassOf provenance and rank as (parent, child).
        let edges = vec![
            ingested(1, 2, SUBCLASS),
            crate::services::inferred_edge_materialiser::build_inferred_edge(3, 2),
        ];
        let idx = identity_indices(&[1, 2, 3]);
        let mut pairs = FCA::hierarchy_pairs(&edges, &idx);
        pairs.sort();
        assert_eq!(pairs, vec![(1, 0), (1, 2)]);
    }

    #[test]
    fn simple_chain_ranks_by_depth() {
        // (parent, child): 0→1→2→3. Root 0 = rank 0, then 1,2,3.
        let ranks = ranks_of(4, &[(0, 1), (1, 2), (2, 3)]);
        assert_eq!(ranks, vec![0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn tree_assigns_shared_depth_to_siblings() {
        // 0 is root; 1 and 2 are its children (rank 1); 3 is child of 1 (rank 2).
        let ranks = ranks_of(4, &[(0, 1), (0, 2), (1, 3)]);
        assert_eq!(ranks, vec![0.0, 1.0, 1.0, 2.0]);
    }

    #[test]
    fn unreachable_node_stays_unranked() {
        // Node 3 participates in no hierarchy edge → rank -1 (no bias).
        let ranks = ranks_of(4, &[(0, 1), (1, 2)]);
        assert_eq!(ranks, vec![0.0, 1.0, 2.0, -1.0]);
    }

    #[test]
    fn diamond_takes_shortest_depth() {
        // 0→1, 0→2, 1→3, 2→3. Node 3 reachable at depth 2 via both paths.
        let ranks = ranks_of(4, &[(0, 1), (0, 2), (1, 3), (2, 3)]);
        assert_eq!(ranks[3], 2.0);
        assert_eq!(ranks[0], 0.0);
    }

    #[test]
    fn back_edge_does_not_inflate_or_loop() {
        // 0→1→2 plus a back-edge 2→0. Root 0 is never a child (the back-edge makes
        // 0 a child too), so this is a pure cycle → deterministic seed at index 0.
        let ranks = ranks_of(3, &[(0, 1), (1, 2), (2, 0)]);
        // Terminates (cycle-safe) and every participant gets a finite layered rank.
        assert_eq!(ranks[0], 0.0);
        assert_eq!(ranks[1], 1.0);
        assert_eq!(ranks[2], 2.0);
    }

    #[test]
    fn multiple_roots_form_a_forest() {
        // Two independent trees: 0→1 and 2→3. Both roots at rank 0.
        let ranks = ranks_of(4, &[(0, 1), (2, 3)]);
        assert_eq!(ranks, vec![0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn out_of_range_indices_are_ignored() {
        // A stale edge referencing index >= num_nodes must not panic.
        let ranks = ranks_of(2, &[(0, 1), (5, 9)]);
        assert_eq!(ranks, vec![0.0, 1.0]);
    }

    #[test]
    fn only_subsumption_provenance_ranks() {
        // ADR-2035, amended 2026-10-02. The 2026-09-05 contract accepted the
        // bare `hierarchical` label and claimed no consumer could tell a
        // subclass edge from anything else folded into it. That was wrong: the
        // ingest keeps the folded predicate in `owl_property_iri`. Rank on that.
        let edge = |label: &str, iri: Option<&str>| {
            let e = visionclaw_domain::models::edge::Edge::new(1, 2, 1.0)
                .with_edge_type(label.to_string());
            match iri {
                Some(i) => e.with_owl_property_iri(i.to_string()),
                None => e,
            }
        };
        for label in ["is_subclass_of", "subclass_of", "SUBCLASS_OF"] {
            assert!(
                edge(label, None).asserts_subsumption(),
                "{label} names the relation"
            );
        }
        for label in ["hierarchical", "HIERARCHICAL"] {
            assert!(
                edge(label, Some(SUBCLASS)).asserts_subsumption(),
                "{label} folded from rdfs:subClassOf ranks"
            );
            assert!(
                !edge(label, None).asserts_subsumption(),
                "{label} with no provenance is a force category, not a relation"
            );
            for iri in [
                EQUIVALENT,
                SUB_PROPERTY,
                "http://www.w3.org/2002/07/owl#sameAs",
                "https://narrativegoldmine.com/ns/v1#instanceOf",
            ] {
                assert!(
                    !edge(label, Some(iri)).asserts_subsumption(),
                    "{label} folded from {iri} must not rank"
                );
            }
        }
        for label in [
            "domain_member",
            "chain_payment",
            "equivalent_class",
            "same_as",
            "sub_property_of",
            "relates_to",
            "has_part",
            "namespace",
            "member_of",
            "",
        ] {
            assert!(
                !edge(label, Some(SUBCLASS)).asserts_subsumption(),
                "{label}"
            );
        }
    }

    #[test]
    fn a_subclass_fixture_ranks_by_depth_from_its_root() {
        // Entity -> Animal -> {Dog, Cat}, as the ingest writes it (child -> parent).
        const ENTITY: u32 = 10;
        const ANIMAL: u32 = 11;
        const DOG: u32 = 12;
        const CAT: u32 = 13;
        let edges = vec![
            ingested(ANIMAL, ENTITY, SUBCLASS),
            ingested(DOG, ANIMAL, SUBCLASS),
            ingested(CAT, ANIMAL, SUBCLASS),
        ];
        let idx = identity_indices(&[ENTITY, ANIMAL, DOG, CAT]);
        let ranks = ranks_of(4, &FCA::hierarchy_pairs(&edges, &idx));
        assert_eq!(ranks[idx[&ENTITY]], 0.0, "the root sits at rank 0");
        assert_eq!(ranks[idx[&ANIMAL]], 1.0);
        assert_eq!(ranks[idx[&DOG]], 2.0, "depth from the nearest root");
        assert_eq!(ranks[idx[&CAT]], 2.0, "siblings share a layer");
    }

    #[test]
    fn membership_edges_neither_rank_nor_shortcut_a_subclass_chain() {
        // Before the amendment a membership edge under `hierarchical` joined the
        // rank space, and shortest-depth BFS let it lift a deep class a layer.
        // Domain root R groups every node of the chain C0 <- C1 <- C2.
        const R: u32 = 99;
        let edges = vec![
            ingested(1, 0, SUBCLASS),
            ingested(2, 1, SUBCLASS),
            crate::services::github_sync_service::domain_membership_edge(R, 0),
            crate::services::github_sync_service::domain_membership_edge(R, 1),
            crate::services::github_sync_service::domain_membership_edge(R, 2),
        ];
        let idx = identity_indices(&[0, 1, 2, R]);
        let ranks = ranks_of(4, &FCA::hierarchy_pairs(&edges, &idx));
        assert_eq!(ranks, vec![0.0, 1.0, 2.0, -1.0]);
    }

    #[test]
    fn shortest_depth_wins_when_two_subclass_paths_reach_a_node() {
        // A BFS property, independent of labels: a node reachable at two depths
        // takes the shallower one.
        //  0 -> 1 -> 2 -> 3, plus 0 -> 3
        let ranks = ranks_of(4, &[(0, 1), (1, 2), (2, 3), (0, 3)]);
        assert_eq!(ranks, vec![0.0, 1.0, 2.0, 1.0]);
    }
    #[test]
    fn nodes_outside_any_hierarchy_edge_stay_unranked() {
        // Rank -1 means "apply no radial bias", which is how a disconnected or
        // non-hierarchical node opts out of the layout term entirely.
        let ranks = ranks_of(4, &[(0, 1)]);
        assert_eq!(ranks[0], 0.0);
        assert_eq!(ranks[1], 1.0);
        assert_eq!(ranks[2], -1.0, "not in any hierarchy edge");
        assert_eq!(ranks[3], -1.0);

        // An empty hierarchy leaves everything unranked rather than seeding a
        // spurious root.
        assert_eq!(ranks_of(3, &[]), vec![-1.0, -1.0, -1.0]);
    }

    #[test]
    fn a_wholly_cyclic_hierarchy_is_seeded_deterministically() {
        // Ingest is not guaranteed acyclic: a pure cycle has no natural root, so
        // the lowest participating index is seeded rather than leaving the whole
        // component unranked. Rank is a layout projection, not a proof of DAG-ness.
        let ranks = ranks_of(3, &[(0, 1), (1, 2), (2, 0)]);
        assert_eq!(ranks[0], 0.0, "lowest index seeded as the root");
        assert_eq!(ranks[1], 1.0);
        assert_eq!(ranks[2], 2.0);
        assert!(ranks.iter().all(|r| *r >= 0.0), "no node left unranked");

        // Another part of the graph, with a root of its own, changes nothing about it.
        let ranks = ranks_of(5, &[(0, 1), (1, 2), (2, 0), (3, 4)]);
        assert_eq!(ranks, vec![0.0, 1.0, 2.0, 0.0, 1.0]);

        // 0 hangs below the cycle of 1 and 2: the lowest index of all, and yet no root.
        assert_eq!(ranks_of(3, &[(1, 2), (2, 1), (1, 0)]), vec![1.0, 0.0, 1.0]);
    }
}

#[cfg(test)]
mod settlement_tests {
    //! Pure, actor-free tests for the settlement decision logic (epsilon /
    //! threshold / counter-reset semantics), following the `ingest::process_frame`
    //! precedent of testing the transition function without a live actor.
    use super::ForceComputeActor as FCA;

    const EPS: f64 = FCA::SETTLE_KE_EPSILON;
    const THRESH: u32 = FCA::SETTLE_FRAME_THRESHOLD;

    #[test]
    fn sub_epsilon_ke_increments_the_run() {
        // A tick below epsilon advances the consecutive-stable counter by one.
        assert_eq!(FCA::next_stable_frames(0, EPS / 2.0, EPS), 1);
        assert_eq!(FCA::next_stable_frames(41, 0.0, EPS), 42);
    }

    #[test]
    fn ke_at_or_above_epsilon_resets_the_run() {
        // Epsilon is a strict floor: exactly-epsilon does NOT count as settled.
        assert_eq!(FCA::next_stable_frames(100, EPS, EPS), 0);
        // A reheat (KE spikes well above epsilon) zeroes the counter.
        assert_eq!(FCA::next_stable_frames(179, 5.0, EPS), 0);
    }

    #[test]
    fn non_finite_ke_resets_the_run() {
        // Skip/failure sentinels (`f64::MAX`, NaN, inf) must never be read as
        // "settled" — they reset the run so a stalled pipeline can't fake rest.
        assert_eq!(FCA::next_stable_frames(150, f64::MAX, EPS), 0);
        assert_eq!(FCA::next_stable_frames(150, f64::NAN, EPS), 0);
        assert_eq!(FCA::next_stable_frames(150, f64::INFINITY, EPS), 0);
    }

    #[test]
    fn settled_only_at_or_past_threshold_when_running() {
        // Not paused: settlement is driven purely by the sub-epsilon counter.
        assert_eq!(
            FCA::settled_state(false, THRESH - 1, THRESH),
            (false, THRESH - 1)
        );
        assert_eq!(FCA::settled_state(false, THRESH, THRESH), (true, THRESH));
        assert_eq!(
            FCA::settled_state(false, THRESH + 50, THRESH),
            (true, THRESH + 50)
        );
    }

    #[test]
    fn pause_latch_reports_settled_with_full_count() {
        // The plateau-pause path: the loop stopped at a residual KE far above
        // epsilon (counter == 0), yet the graph IS at rest. Must report settled
        // with the count pinned to the threshold for a self-consistent readout.
        assert_eq!(FCA::settled_state(true, 0, THRESH), (true, THRESH));
        // A larger live count is preserved rather than clamped down.
        assert_eq!(
            FCA::settled_state(true, THRESH + 5, THRESH),
            (true, THRESH + 5)
        );
    }

    #[test]
    fn reheat_flips_settled_false_and_resets_counter() {
        // Drive the counter to settled, then perturb (springK reheat): KE rises,
        // the counter resets, and the graph is no longer settled — the exact
        // live semantics the telemetry must show during a perturbation.
        let mut frames = 0u32;
        for _ in 0..THRESH {
            frames = FCA::next_stable_frames(frames, 0.0, EPS);
        }
        assert_eq!(frames, THRESH);
        assert_eq!(FCA::settled_state(false, frames, THRESH), (true, THRESH));

        // Reheat.
        frames = FCA::next_stable_frames(frames, 12.5, EPS);
        assert_eq!(frames, 0);
        assert_eq!(FCA::settled_state(false, frames, THRESH), (false, 0));

        // Re-settling then re-accumulates from zero.
        frames = FCA::next_stable_frames(frames, EPS / 10.0, EPS);
        assert_eq!(frames, 1);
        assert_eq!(FCA::settled_state(false, frames, THRESH), (false, 1));
    }

    #[test]
    fn pause_then_resume_end_to_end() {
        // Mirrors the live defect the queen caught: plateau at KE≈2.9 (counter 0),
        // loop pauses → must read settled; then a springK reheat resumes ticks →
        // must read unsettled with the counter reset.
        let mut ctor = FcaSettlement::default();

        // Converging ticks keep KE above epsilon → counter stays 0, not settled.
        ctor.tick(2.9039521);
        assert_eq!(ctor.snapshot(), (false, 0, 2.9039521));

        // Orchestrator declares the energy plateau and pauses the loop.
        ctor.pause(true);
        assert_eq!(ctor.snapshot(), (true, THRESH, 2.9039521));

        // 60s later, still paused, no ticks: readout stays honestly settled
        // (was previously frozen at false).
        assert_eq!(ctor.snapshot(), (true, THRESH, 2.9039521));

        // springK perturbation → resume. First live tick clears the latch and
        // reports the rising energy as unsettled.
        ctor.pause(false);
        assert_eq!(ctor.snapshot(), (false, 0, 2.9039521));
        ctor.tick(26.1);
        assert_eq!(ctor.snapshot(), (false, 0, 26.1));
    }

    /// Actor-free replica of the settlement fields + transitions, so the
    /// pause/tick interplay is exercised without a live GPU actor.
    #[derive(Default)]
    struct FcaSettlement {
        frames: u32,
        ke: f64,
        paused: bool,
    }
    impl FcaSettlement {
        fn tick(&mut self, mean_ke: f64) {
            self.ke = mean_ke;
            self.frames = FCA::next_stable_frames(self.frames, mean_ke, EPS);
            self.paused = false;
        }
        fn pause(&mut self, paused: bool) {
            self.paused = paused;
            if !paused {
                self.frames = 0;
            }
        }
        fn snapshot(&self) -> (bool, u32, f64) {
            let (s, f) = FCA::settled_state(self.paused, self.frames, THRESH);
            (s, f, self.ke)
        }
    }

    #[test]
    fn counter_saturates_without_overflow() {
        // A graph parked at rest indefinitely must not panic on counter overflow.
        assert_eq!(FCA::next_stable_frames(u32::MAX, 0.0, EPS), u32::MAX);
    }
}

/// Constraint scheduling at the actor: a set is uploaded when it changes and stays active
/// through holds, the settle window and warm-up. Each test drives the same two calls the live
/// step makes (`sync_constraints`, then a physics step) against a real engine.
#[cfg(test)]
mod constraint_schedule_tests {
    use super::*;
    use crate::models::constraints::ConstraintData;
    use crate::models::simulation_params::SimulationParams;
    use crate::utils::unified_gpu_compute::UnifiedGPUCompute;
    use cust::memory::CopyDestination;

    const N: usize = 64;

    fn engine() -> Option<(cust::context::Context, UnifiedGPUCompute)> {
        let ctx = visionclaw_gpu::test_device::context("constraint_schedule_tests")?;
        let ptx = crate::utils::ptx::load_ptx_sync().expect("PTX");
        let mut g = UnifiedGPUCompute::new(N, N * 2, &ptx).expect("engine");
        let (mut x, mut y, z) = (vec![0f32; N], vec![0f32; N], vec![0f32; N]);
        for i in 0..N {
            // Inside the default viewport bounds, so nothing is clamped onto a wall.
            x[i] = (i % 8) as f32 * 60.0 - 210.0;
            y[i] = ((i / 8) % 8) as f32 * 60.0 - 210.0;
        }
        g.upload_positions(&x, &y, &z).expect("positions");
        let offsets: Vec<i32> = (0..=N as i32).collect();
        let cols: Vec<i32> = (0..N as i32).map(|i| (i + 1) % N as i32).collect();
        g.upload_edges_csr(&offsets, &cols, &vec![1.0; N])
            .expect("edges");
        Some((ctx, g))
    }

    /// Only constraints can move a node; the ramp is the live default (60 frames).
    fn settings() -> SimulationParams {
        SimulationParams {
            repel_k: 0.0,
            spring_k: 0.0,
            center_gravity_k: 0.0,
            gravity: 0.0,
            temperature: 0.0,
            cooling_rate: 0.0,
            warmup_iterations: 0,
            constraint_ramp_frames: 60,
            ..Default::default()
        }
    }

    fn pair(a: i32, b: i32) -> ConstraintData {
        ConstraintData {
            kind: 0,
            count: 2,
            node_idx: [a, b, -1, -1],
            params: [10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            weight: 0.5,
            activation_frame: 0,
        }
    }

    fn position(node: i32, target: [f32; 3]) -> ConstraintData {
        ConstraintData {
            kind: 1,
            count: 1,
            node_idx: [node, -1, -1, -1],
            params: [target[0], target[1], target[2], 0.0, 0.0, 0.0, 0.0, 0.0],
            weight: 1.0,
            activation_frame: 0,
        }
    }

    fn set_in_motion(g: &mut UnifiedGPUCompute) {
        let n = g.vel_in_x.len();
        let vx: Vec<f32> = (0..n).map(|i| 1.0 + (i % 5) as f32 * 0.25).collect();
        let vy: Vec<f32> = (0..n).map(|i| -1.0 + (i % 3) as f32 * 0.5).collect();
        let vz: Vec<f32> = (0..n).map(|i| 0.5 - (i % 7) as f32 * 0.1).collect();
        g.vel_in_x.copy_from(&vx).expect("vx");
        g.vel_in_y.copy_from(&vy).expect("vy");
        g.vel_in_z.copy_from(&vz).expect("vz");
    }

    /// One live step: the actor's upload decision, then the engine step.
    fn step(
        actor: &mut ForceComputeActor,
        g: &mut UnifiedGPUCompute,
        s: &SimulationParams,
        bypass: bool,
    ) {
        actor.sync_constraints(g).expect("sync");
        g.execute_physics_step_with_bypass(s, bypass).expect("step");
    }

    fn node_force(g: &UnifiedGPUCompute) -> Vec<f32> {
        g.stream.synchronize().expect("sync");
        let mut out = vec![0f32; g.node_constraint_force.len()];
        g.node_constraint_force.copy_to(&mut out).expect("read");
        out
    }

    fn pos(g: &mut UnifiedGPUCompute, node: usize) -> [f32; 3] {
        g.stream.synchronize().expect("sync");
        let (x, y, z) = g.get_node_positions().expect("positions");
        [x[node], y[node], z[node]]
    }

    /// The claim behind `velocity_carries_over`: a perturbation written before an adaptive step
    /// changes nothing, and before a Verlet step (adaptive speed off, or a hold) it does.
    #[test]
    #[ignore = "needs a CUDA device; see tests/force_kernel_baseline/README.md"]
    fn a_velocity_perturbation_matters_only_where_the_step_reads_velocity() {
        for (adaptive_speed, overlay) in [(true, false), (true, true), (false, false)] {
            let s = SimulationParams {
                adaptive_speed,
                spring_k: 5.0,
                ..settings()
            };
            let run = |perturb: bool| -> Option<[f32; 3]> {
                let (_ctx, mut g) = engine()?;
                for _ in 0..3 {
                    if perturb {
                        g.inject_velocity_perturbation(1.0).expect("perturb");
                    }
                    g.set_hold_overlay(overlay);
                    g.execute_physics_step_with_bypass(&s, true).expect("step");
                }
                Some(pos(&mut g, 9))
            };
            let (Some(calm), Some(shaken)) = (run(false), run(true)) else {
                return;
            };
            assert_eq!(
                calm != shaken,
                velocity_carries_over(&s, overlay),
                "adaptive {adaptive_speed}, overlay {overlay}"
            );
        }
    }

    /// A layout at rest is skipped by the stability gate, so a changed force does nothing until
    /// the actor's wake opens the gate: changing only a constraint, or only the edge weighting,
    /// moves the nodes within a few steps.
    #[test]
    #[ignore = "needs a CUDA device; see tests/force_kernel_baseline/README.md"]
    fn a_constraint_or_weighting_change_alone_moves_a_settled_layout() {
        let Some((_ctx, mut g)) = engine() else {
            return;
        };
        let s = SimulationParams {
            spring_k: 5.0,
            rest_length: 10.0,
            ..settings()
        };
        let mut actor = ForceComputeActor::headless();
        actor.simulation_params = s.clone();
        actor.stability_warmup_remaining = 0;
        fn live_steps(
            actor: &mut ForceComputeActor,
            g: &mut UnifiedGPUCompute,
            s: &SimulationParams,
        ) {
            for _ in 0..5 {
                let bypass = actor.stability_warmup_remaining > 0;
                actor.stability_warmup_remaining =
                    actor.stability_warmup_remaining.saturating_sub(1);
                step(actor, g, s, bypass);
            }
        }
        let rest = |g: &mut UnifiedGPUCompute| {
            let zeros = vec![0f32; g.vel_in_x.len()];
            g.vel_in_x.copy_from(&zeros).expect("vx");
            g.vel_in_y.copy_from(&zeros).expect("vy");
            g.vel_in_z.copy_from(&zeros).expect("vz");
        };

        rest(&mut g);
        let home = pos(&mut g, 9);
        live_steps(&mut actor, &mut g, &s);
        assert_eq!(
            pos(&mut g, 9),
            home,
            "control: the gate holds a layout at rest"
        );

        actor
            .replace_constraint_source(ConstraintSource::User, vec![position(9, [0.0, 0.0, 90.0])]);
        live_steps(&mut actor, &mut g, &s);
        let pulled = pos(&mut g, 9);
        assert_ne!(pulled, home, "a constraint alone must move it");

        actor.replace_constraint_source(ConstraintSource::User, Vec::new());
        actor.stability_warmup_remaining = 0;
        rest(&mut g);
        live_steps(&mut actor, &mut g, &s);
        let home = pos(&mut g, 9);
        let offsets: Vec<i32> = (0..=N as i32).collect();
        let cols: Vec<i32> = (0..N as i32).map(|i| (i + 1) % N as i32).collect();
        g.upload_edges_csr(&offsets, &cols, &[3.0; N])
            .expect("re-weight");
        let mut params = s.clone();
        params.hierarchy_affinity += 0.5;
        actor
            .apply_simulation_params(UpdateSimulationParams { params })
            .expect("weighting change");
        live_steps(&mut actor, &mut g, &s);
        assert_ne!(pos(&mut g, 9), home, "a re-weight alone must move it");
    }

    /// ADR-2192, on a device: switching the ontology constraints off removes the ontology set
    /// from the engine and leaves the user set; switching back on restores the union; with no
    /// user set, off leaves the engine empty. Ignored by default so a run without a device
    /// reports it as ignored, not passed; run it with `--ignored` on a GPU (it fails without one).
    #[test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    fn switching_the_ontology_source_off_and_on_leaves_the_user_set_on_the_device() {
        let (_c, mut g) = engine().expect("a CUDA device");
        let mut actor = ForceComputeActor::headless();
        let s = settings();
        actor.replace_constraint_cache(vec![pair(4, 5)]); // user
        actor.replace_constraint_source(ConstraintSource::Ontology, vec![pair(0, 1), pair(2, 3)]);
        step(&mut actor, &mut g, &s, false);
        assert_eq!(g.num_constraints, 3, "user + ontology");
        actor.replace_constraint_source(ConstraintSource::Ontology, Vec::new());
        for _ in 0..10 {
            step(&mut actor, &mut g, &s, false);
        }
        assert_eq!(g.num_constraints, 1, "off: only the user constraint stays");
        actor.replace_constraint_source(ConstraintSource::Ontology, vec![pair(0, 1), pair(2, 3)]);
        step(&mut actor, &mut g, &s, false);
        assert_eq!(g.num_constraints, 3, "on: the union returns");
        // No user set: off empties the engine and it stays empty.
        actor.replace_constraint_cache(Vec::new());
        actor.replace_constraint_source(ConstraintSource::Ontology, Vec::new());
        for _ in 0..10 {
            step(&mut actor, &mut g, &s, false);
        }
        assert_eq!(g.num_constraints, 0, "nothing left: the engine holds none");
    }

    #[test]
    fn an_unchanged_set_is_uploaded_once_and_a_change_uploads_once_more() {
        let Some((_c, mut g)) = engine() else { return };
        let mut actor = ForceComputeActor::headless();
        let s = settings();
        actor.replace_constraint_cache(vec![pair(0, 1)]);
        for _ in 0..50 {
            step(&mut actor, &mut g, &s, false);
        }
        assert_eq!(
            g.constraint_uploads, 1,
            "50 steps of one set must upload it once"
        );
        actor.replace_constraint_cache(vec![pair(0, 1), pair(2, 3)]);
        for _ in 0..50 {
            step(&mut actor, &mut g, &s, false);
        }
        assert_eq!(
            g.constraint_uploads, 2,
            "one real change must add exactly one upload"
        );
        assert_eq!(g.num_constraints, 2);
    }

    #[test]
    fn constraints_act_through_a_hold_the_settle_window_and_warmup() {
        let t0 = Instant::now();
        // (label, warmup_remaining, any_held, settle_until)
        let cases = [
            ("hold", 0u32, true, None),
            (
                "settle window",
                0,
                false,
                Some(t0 + std::time::Duration::from_secs(2)),
            ),
            ("warm-up", 30, false, None),
        ];
        for (label, warmup, held, settle) in cases {
            let ov = step_overrides(warmup, held, settle, t0, 0.9, 1.0, 0.0);
            assert!(ov.bypass_stability, "{label}: the plain kernel runs");
            let Some((_c, mut g)) = engine() else { return };
            let mut actor = ForceComputeActor::headless();
            actor.replace_constraint_cache(vec![pair(0, 1)]);
            let s = settings();
            // Read the per-node force on every step after the 60-frame ramp has finished, while
            // the pair is still closing on its target, and keep the last one that was non-zero.
            let mut at_full_weight = Vec::new();
            for i in 0..90 {
                step(&mut actor, &mut g, &s, ov.bypass_stability);
                if i >= 60 {
                    let f = node_force(&g);
                    if f[0] > 0.0 {
                        at_full_weight = f;
                    }
                }
            }
            eprintln!(
                "{label}: force at full weight {:?}",
                at_full_weight.get(..2)
            );
            assert!(
                !at_full_weight.is_empty(),
                "{label}: constrained nodes felt no force after the ramp"
            );
            assert!(
                at_full_weight[1] > 0.0,
                "{label}: the second node of the pair felt no force"
            );
            assert!(
                at_full_weight
                    .iter()
                    .enumerate()
                    .all(|(i, v)| i < 2 || *v == 0.0),
                "{label}: no other node feels constraint force"
            );
        }
    }

    #[test]
    fn a_position_constraint_moves_its_node_toward_the_target() {
        for bypass in [true, false] {
            let target = [-300.0, -300.0, 0.0];
            let node = 63usize;
            let run = |constrained: bool| -> f32 {
                let Some((_c, mut g)) = engine() else {
                    return f32::NAN;
                };
                let mut actor = ForceComputeActor::headless();
                if constrained {
                    actor.replace_constraint_cache(vec![position(node as i32, target)]);
                }
                set_in_motion(&mut g);
                // Seeded annealing jitter keeps the system above the stability gate, as the
                // engine tests do; both runs see the same jitter, so only the constraint differs.
                let s = SimulationParams {
                    temperature: 2.0,
                    ..settings()
                };
                for _ in 0..120 {
                    step(&mut actor, &mut g, &s, bypass);
                }
                let p = pos(&mut g, node);
                ((p[0] - target[0]).powi(2)
                    + (p[1] - target[1]).powi(2)
                    + (p[2] - target[2]).powi(2))
                .sqrt()
            };
            let (with, without) = (run(true), run(false));
            if with.is_nan() {
                return;
            }
            assert!(
                with < without - 1.0,
                "bypass={bypass}: constrained node ends {with} from its target, control {without}"
            );
        }
    }
}

/// ADR-2192: the per-step constraint decision, without a device.
#[cfg(test)]
mod constraint_sync_action_tests {
    use super::{constraint_sync_action, ConstraintSyncAction as A};

    #[test]
    fn a_pending_set_or_a_resident_mismatch_uploads_and_a_held_set_does_nothing() {
        assert_eq!(constraint_sync_action(5, true, 5), A::Upload);
        assert_eq!(constraint_sync_action(5, false, 0), A::Upload);
        assert_eq!(constraint_sync_action(5, false, 3), A::Upload);
        assert_eq!(constraint_sync_action(5, false, 5), A::None);
    }

    #[test]
    fn the_empty_set_clears_the_engine_only_when_a_writer_asked_for_it() {
        // The stored policy switched the constraints off: clear what the engine holds.
        assert_eq!(constraint_sync_action(0, true, 18_000), A::Clear);
        // Already clear (a fresh context, or cleared last step): nothing to do.
        assert_eq!(constraint_sync_action(0, true, 0), A::None);
        // Nobody asked: never clear a set another writer may own.
        assert_eq!(constraint_sync_action(0, false, 7), A::None);
        assert_eq!(constraint_sync_action(0, false, 0), A::None);
    }
}

/// ADR-2192: the two constraint sources, without a device.
#[cfg(test)]
mod constraint_source_tests {
    use super::{ConstraintSource, ForceComputeActor};
    use crate::models::constraints::ConstraintData;

    fn c(a: i32, b: i32) -> ConstraintData {
        ConstraintData {
            kind: 0,
            count: 2,
            node_idx: [a, b, -1, -1],
            params: [10.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            weight: 1.0,
            activation_frame: 0,
        }
    }

    #[test]
    fn each_writer_replaces_only_its_own_source_and_the_cache_is_the_union() {
        let mut a = ForceComputeActor::headless();
        a.replace_constraint_cache(vec![c(1, 2)]);
        a.replace_constraint_source(ConstraintSource::Ontology, vec![c(3, 4), c(5, 6)]);
        assert_eq!(a.constraint_source_counts(), (2, 1));
        assert_eq!(a.cached_constraint_buffer.len(), 3);
        assert_eq!(a.cached_constraint_buffer[0].node_idx[0], 1, "user first");

        // Ontology off: the user constraint stays.
        a.replace_constraint_source(ConstraintSource::Ontology, Vec::new());
        assert_eq!(a.constraint_source_counts(), (0, 1));
        assert_eq!(a.cached_constraint_buffer.len(), 1);
        assert!(a.constraints_dirty);

        // An empty UpdateConstraints clears only the user source.
        a.replace_constraint_source(ConstraintSource::Ontology, vec![c(3, 4)]);
        a.replace_constraint_cache(Vec::new());
        assert_eq!(a.constraint_source_counts(), (1, 0));
        assert_eq!(a.cached_constraint_buffer.len(), 1);
    }
}

#[cfg(test)]
mod freeze_tests {
    //! `physics.enabled = false` as the GPU actor sees it: no step runs, rest is latched, and only
    //! a node a hand is holding moves.
    use super::*;

    /// A frozen-frame probe: the resting positions and whether the layout reports itself settled.
    #[derive(actix::Message)]
    #[rtype(result = "Result<(Vec<(u32, Vec3, Vec3)>, bool, u32), ()>")]
    struct ProbeFrame;

    impl Handler<ProbeFrame> for ForceComputeActor {
        type Result = Result<(Vec<(u32, Vec3, Vec3)>, bool, u32), ()>;
        fn handle(&mut self, _: ProbeFrame, _: &mut Self::Context) -> Self::Result {
            Ok((
                self.last_good_positions.clone(),
                self.settlement_snapshot().is_settled,
                self.gpu_state.iteration_count,
            ))
        }
    }

    const HOME: [Vec3; 3] = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(50.0, 0.0, 0.0),
        Vec3::new(0.0, 50.0, 0.0),
    ];

    /// An actor whose last step left three moving nodes.
    fn moving() -> ForceComputeActor {
        let mut actor = ForceComputeActor::headless();
        actor.gpu_index_to_node_id = vec![0, 1, 2];
        actor.gpu_state.num_nodes = 3;
        actor.last_good_positions = (0..3)
            .map(|i| (i as u32, HOME[i], Vec3::new(1.0, 2.0, 3.0)))
            .collect();
        actor
    }

    /// The impulse moves every node of a running layout, so an unpin that does nothing must not
    /// give one: it would differ from the unpin of a hidden page that stays pinned.
    #[test]
    fn only_a_pin_that_changes_gives_an_impulse() {
        let mut actor = moving();
        let mut tell = |pins, unpin| {
            let reheat = true;
            let message = PinNodePositions {
                pins,
                unpin,
                reheat,
            };
            actor.handle(message, &mut Context::new());
            std::mem::take(&mut actor.pending_impulse)
        };
        assert_eq!(tell(vec![], vec![1]), 0.0, "nothing pinned");
        assert_eq!(tell(vec![], vec![u32::MAX]), 0.0, "a page that is gone");
        assert_eq!(tell(vec![(1, [0.0; 3])], vec![]), RELEASE_IMPULSE, "pinned");
        assert_eq!(tell(vec![(1, [0.0; 3])], vec![]), 0.0, "the same pin");
        assert_eq!(tell(vec![(1, [9.0; 3])], vec![]), RELEASE_IMPULSE, "moved");
        assert_eq!(tell(vec![], vec![1]), RELEASE_IMPULSE, "freed");
        assert_eq!(tell(vec![], vec![1]), 0.0, "a second time");
    }

    #[test]
    fn a_node_unpinned_in_a_hand_gives_its_impulse_when_the_hand_lets_go() {
        let mut actor = moving();
        let ctx = &mut Context::new();
        let pin = |pins, unpin| PinNodePositions {
            pins,
            unpin,
            reheat: true,
        };
        actor.handle(pin(vec![(1, [0.0; 3])], vec![]), ctx);
        let holds = vec![(1, [5.0; 3])];
        actor.handle(HoldNodes { holder: 7, holds }, ctx);
        actor.handle(pin(vec![], vec![1]), ctx);
        actor.pending_impulse = 0.0;
        let nodes = vec![1];
        actor.handle(ReleaseNodes { holder: 7, nodes }, ctx);
        assert_eq!(actor.pending_impulse, RELEASE_IMPULSE);
    }

    fn params(enabled: bool) -> SimulationParams {
        SimulationParams {
            enabled,
            ..Default::default()
        }
    }

    async fn set(a: &Addr<ForceComputeActor>, params: SimulationParams) {
        a.send(UpdateSimulationParams { params })
            .await
            .unwrap()
            .unwrap();
    }

    #[actix::test]
    async fn switching_off_latches_rest_and_leaves_a_still_final_frame() {
        let a = moving().start();
        set(&a, params(true)).await;
        set(&a, params(false)).await;
        let (frame, settled, _) = a.send(ProbeFrame).await.unwrap().unwrap();
        assert!(settled, "a frozen layout reports itself settled");
        for (i, (id, pos, vel)) in frame.iter().enumerate() {
            assert_eq!((*id, *pos, *vel), (i as u32, HOME[i], Vec3::ZERO));
        }

        // Changing a force while frozen neither moves anything nor clears the latch.
        let mut p = params(false);
        p.repel_k += 100.0;
        set(&a, p.clone()).await;
        a.send(ComputeForces {
            correlation_id: None,
        })
        .await
        .unwrap()
        .unwrap();
        let (after, settled, steps) = a.send(ProbeFrame).await.unwrap().unwrap();
        assert_eq!((after, settled, steps), (frame, true, 0));

        p.enabled = true;
        set(&a, p).await;
        assert!(
            !a.send(ProbeFrame).await.unwrap().unwrap().1,
            "running again"
        );
    }

    #[actix::test]
    async fn a_held_node_follows_the_hand_while_every_other_node_keeps_still() {
        let a = moving().start();
        set(&a, params(true)).await;
        set(&a, params(false)).await;
        let target = Vec3::new(10.0, -20.0, 30.0);
        a.send(HoldNodes {
            holder: 1,
            holds: vec![(1, target.to_array())],
        })
        .await
        .unwrap();
        a.send(ReleaseNodes {
            holder: 1,
            nodes: vec![1],
        })
        .await
        .unwrap();
        let (frame, settled, _) = a.send(ProbeFrame).await.unwrap().unwrap();
        assert!(settled);
        let moved = if HELD_NODES_MOVE_WHILE_FROZEN {
            target
        } else {
            HOME[1]
        };
        assert!(frame[1].1.distance(moved) < 1e-3, "{:?}", frame[1]);
        assert_eq!((frame[0].1, frame[2].1), (HOME[0], HOME[2]));
    }

    /// Moving the node that is its population's median must not move the population on screen.
    #[test]
    fn dragging_the_median_node_of_a_frozen_population_shifts_nobody_else() {
        let mut actor = moving();
        actor.node_population = vec![GraphPopulation::Ontology; 3];
        actor.last_good_positions[0].1.x = -40.0; // x: -40, 0, 50, so node 2 is the median
        actor.laid_out = true;
        actor.simulation_params.enabled = false;
        actor.freeze();
        let shown = |actor: &mut ForceComputeActor| -> Vec<Vec3> {
            let frame = actor.frozen_frame(false).expect("a frozen frame");
            frame
                .iter()
                .map(|(_, d)| Vec3::new(d.x, d.y, d.z))
                .collect()
        };
        let before = shown(&mut actor);
        let median = |a: &ForceComputeActor| {
            population_centroids(&a.last_good_positions, &a.node_population)
        };
        let old_median = median(&actor);
        // Two frames of one drag: the second starts from the median the first one left.
        for reach in [400.0, 500.0] {
            let hand = before[2] + Vec3::new(reach, 0.0, 0.0);
            actor.holds.hold(1, 2, hand.to_array(), Instant::now());
            let after = shown(&mut actor);
            assert_ne!(median(&actor), old_median, "the drag did move the median");
            assert_eq!((after[0], after[1]), (before[0], before[1]));
            assert!(after[2].distance(hand) < 1e-2, "shown at the hand");
        }
    }

    /// A sync while frozen: the ids are renumbered, one page is new and one is gone, and the
    /// incoming positions are the stored ones. Every page that was there stays where it rests,
    /// the isolated one included, on the device and on screen.
    #[test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    fn a_graph_change_leaves_a_frozen_layout_in_place() {
        use visionclaw_domain::models::{edge::Edge, graph::GraphData, node::Node};
        let graph = |names: &[&str], links: &[(u32, u32)]| {
            let mut g = GraphData::new();
            for (i, name) in names.iter().enumerate() {
                let mut node = Node::new_with_id((*name).to_string(), None);
                node.id = i as u32; // compact, as the graph actor sends them
                (node.data.x, node.data.y, node.data.z) = (900.0 + i as f32, 0.0, 0.0);
                g.nodes.push(node);
            }
            g.edges = links.iter().map(|&(s, t)| Edge::new(s, t, 1.0)).collect();
            Arc::new(g)
        };
        let Some(_cuda) =
            visionclaw_gpu::test_device::context("a_graph_change_leaves_a_frozen_layout_in_place")
        else {
            return;
        };
        let mut actor = ForceComputeActor::new();
        actor.simulation_params.enabled = false;
        // One pair per stored edge, whatever its type.
        actor.simulation_params.weighting_mode =
            visionclaw_domain::weighting::WeightingMode::Legacy;
        actor.initialize_own_gpu_context();
        assert!(actor.shared_context.is_some(), "needs a CUDA device");
        actor.pending_graph_data = Some(graph(&["a", "b", "gone", "alone"], &[(0, 1), (1, 2)]));
        actor.try_upload_pending_graph_data();
        assert!(actor.pending_graph_data.is_none(), "first upload");
        assert!(actor.is_arranging(), "nothing has laid this graph out");

        // The arrangement the user froze.
        actor.laid_out = true;
        let rest = [
            Vec3::new(10.0, 20.0, 30.0),
            Vec3::new(-40.0, 5.0, 0.0),
            Vec3::new(7.0, 7.0, 7.0),
            Vec3::new(60.0, -60.0, 1.0),
        ];
        let axis = |f: fn(&Vec3) -> f32| rest.iter().map(f).collect::<Vec<_>>();
        let ctx = actor.shared_context.clone().unwrap();
        ctx.unified_compute
            .lock()
            .unwrap()
            .update_positions_only(&axis(|p| p.x), &axis(|p| p.y), &axis(|p| p.z))
            .unwrap();
        actor.frozen_centroids = [None; 3];
        actor.publish_frozen_frame(true);
        let centres = actor.frozen_centroids;

        actor.pending_graph_data = Some(graph(&["new", "alone", "b", "a"], &[(2, 3), (0, 3)]));
        actor.try_upload_pending_graph_data();
        assert!(actor.pending_graph_data.is_none(), "second upload");
        let now = actor.read_resident_positions().unwrap();
        assert_eq!(
            [now[1].1, now[2].1, now[3].1],
            [rest[3], rest[1], rest[0]],
            "alone, b and a keep their places"
        );
        let from_a = now[0].1.distance(rest[0]);
        assert!((1.0..50.0).contains(&from_a), "the new page is beside a");
        assert_eq!(
            actor.last_good_positions, now,
            "and that is what is published"
        );
        assert_eq!(actor.frozen_centroids, centres, "about the same centres");

        // A graph with no page in common has no resting place to keep: it is laid out.
        assert!(actor.is_frozen());
        actor.pending_graph_data = Some(graph(&["x", "y"], &[(0, 1)]));
        actor.try_upload_pending_graph_data();
        assert!(actor.is_arranging());

        // During that layout a change that keeps most pages is the same graph.
        actor.initial_layout_steps = 100;
        actor.pending_graph_data = Some(graph(&["y", "x", "z"], &[(0, 1), (1, 2)]));
        actor.try_upload_pending_graph_data();
        assert_eq!(actor.initial_layout_steps, 100, "the bound is not extended");
        actor.pending_graph_data = Some(graph(&["p", "q", "r", "x"], &[(0, 1), (1, 2)]));
        actor.try_upload_pending_graph_data();
        assert_eq!(actor.initial_layout_steps, 0, "mostly another graph");

        // The same frozen graph grown to mostly new pages is laid out as well.
        actor.laid_out = true;
        actor.pending_graph_data = Some(graph(&["x", "1", "2", "3"], &[(0, 1), (2, 3)]));
        actor.try_upload_pending_graph_data();
        assert!(
            actor.is_arranging(),
            "a large import is not left on its seeds"
        );

        // Running, an upload keeps places too, and unknown pages start from the incoming ones.
        actor.simulation_params.enabled = true;
        let before = actor.read_resident_positions().unwrap();
        actor.pending_graph_data = Some(graph(&["2", "3", "1", "x"], &[(0, 1), (2, 3)]));
        actor.try_upload_pending_graph_data();
        let after = actor.read_resident_positions().unwrap();
        assert_eq!(
            [after[0].1, after[1].1, after[2].1, after[3].1],
            [before[2].1, before[3].1, before[1].1, before[0].1]
        );
        actor.pending_graph_data = Some(graph(&["a", "b"], &[(0, 1)]));
        actor.try_upload_pending_graph_data();
        assert_eq!(
            actor.read_resident_positions().unwrap()[0].1,
            Vec3::new(900.0, 0.0, 0.0)
        );
    }

    #[derive(actix::Message)]
    #[rtype(result = "()")]
    struct Stall;

    impl actix::Handler<Stall> for ForceComputeActor {
        type Result = ();

        fn handle(&mut self, _: Stall, _: &mut Self::Context) {
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }

    /// Review: physics is switched off while a step is in flight and a graph that lost a page is
    /// uploaded. The step's read-back is of the old graph, and must not be saved under the names
    /// of the new one.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn a_step_in_flight_over_a_graph_change_saves_each_page_at_its_own_place() {
        use visionclaw_domain::models::{edge::Edge, graph::GraphData, node::Node};
        let graph = |names: &[&str]| {
            let mut g = GraphData::new();
            for (i, name) in names.iter().enumerate() {
                let mut node = Node::new_with_id((*name).to_string(), None);
                node.id = i as u32;
                // Far apart, by name, so that one step cannot confuse them.
                let at = 200.0 * f32::from(name.as_bytes()[0] - b'a');
                (node.data.x, node.data.y, node.data.z) = (at, 10.0, 10.0);
                g.nodes.push(node);
            }
            g.edges = (1..names.len() as u32)
                .map(|i| Edge::new(i - 1, i, 1.0))
                .collect();
            Arc::new(g)
        };
        let Some(_cuda) = visionclaw_gpu::test_device::context(
            "a_step_in_flight_over_a_graph_change_saves_each_page_at_its_own_place",
        ) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let mut actor = ForceComputeActor::new();
        actor.layout_file = Some(file.clone());
        actor.receive_params(params(true)).unwrap();
        actor.initialize_own_gpu_context();
        actor.pending_graph_data = Some(graph(&["a", "b", "c", "d", "e"]));
        actor.try_upload_pending_graph_data();
        assert!(actor.pending_graph_data.is_none(), "uploaded");
        let a = actor.start();

        a.do_send(ComputeForces {
            correlation_id: None,
        });
        // Once this is answered the step is on the blocking pool. `Stall` then keeps the actor
        // busy while the step reads the old graph, so its result waits behind the two messages.
        a.send(GetSettlementState).await.unwrap().unwrap();
        a.do_send(Stall);
        a.do_send(UpdateSimulationParams {
            params: params(false),
        });
        a.send(UpdateGPUGraphData {
            graph: graph(&["b", "c", "d", "e"]),
            correlation_id: None,
        })
        .await
        .unwrap()
        .unwrap();
        actix::clock::sleep(std::time::Duration::from_secs(2)).await;

        let saved = saved_layout::read(&file).unwrap().expect("saved");
        let places = saved.places();
        for (name, at) in [("b", 200.0), ("c", 400.0), ("d", 600.0), ("e", 800.0)] {
            let x = places[name][0].x;
            assert!(
                (x - at).abs() < 100.0,
                "{name} saved at x={x}, it is at {at}"
            );
        }
    }

    /// ADR-2252: a new process puts the graph back where the last one left it, by identity, and
    /// does not lay a frozen one out again.
    #[test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    fn a_restart_keeps_the_layout() {
        use visionclaw_domain::models::{edge::Edge, graph::GraphData, node::Node};
        let graph = |names: &[&str]| {
            let mut g = GraphData::new();
            for (i, name) in names.iter().enumerate() {
                let mut node = Node::new_with_id((*name).to_string(), None);
                node.id = i as u32;
                (node.data.x, node.data.y, node.data.z) = (900.0 + i as f32, 0.0, 0.0);
                g.nodes.push(node);
            }
            g.edges = vec![Edge::new(0, 1, 1.0)];
            Arc::new(g)
        };
        let Some(_cuda) = visionclaw_gpu::test_device::context("a_restart_keeps_the_layout") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let boot = |physics: bool, names: &[&str]| {
            let mut actor = ForceComputeActor::new();
            actor.layout_file = Some(file.clone());
            actor.simulation_params.enabled = physics;
            actor.initialize_own_gpu_context();
            assert!(actor.shared_context.is_some(), "needs a CUDA device");
            actor.pending_graph_data = Some(graph(names));
            actor.try_upload_pending_graph_data();
            assert!(actor.pending_graph_data.is_none(), "uploaded");
            actor
        };
        let at = |actor: &ForceComputeActor| -> Vec<Vec3> {
            let resident = actor.read_resident_positions().unwrap();
            resident.iter().map(|p| p.1).collect()
        };
        let rest = [
            Vec3::new(10.0, 20.0, 30.0),
            Vec3::new(-40.0, 5.0, 0.0),
            Vec3::new(60.0, -60.0, 1.0),
        ];

        let mut first = boot(false, &["a", "b", "alone"]);
        assert!(first.is_arranging(), "nothing saved: laid out");
        first.save_layout();
        let unfinished = boot(false, &["a", "b", "alone"]);
        assert!(unfinished.is_arranging(), "an unfinished layout goes on");
        drop(unfinished);
        for (kept, p) in first.last_good_positions.iter_mut().zip(rest) {
            kept.1 = p;
        }
        first.laid_out = true;
        first.freeze();
        drop(first);

        // The ids of the next boot are in another order.
        let off = boot(false, &["alone", "a", "b"]);
        assert!(off.is_frozen(), "not laid out again");
        assert_eq!(at(&off), [rest[2], rest[0], rest[1]]);
        let mut on = boot(true, &["b", "a", "alone"]);
        assert_eq!(at(&on), [rest[1], rest[0], rest[2]], "running starts there");

        // The breaker keeps the good layout; a reset gives it up.
        on.last_good_positions[0].1.x = 500.0;
        on.simulation_halted = true;
        on.save_layout();
        assert_eq!(at(&boot(false, &["a", "b", "alone"])), rest);
        let reset = crate::actors::messages::ResetPositions;
        Handler::handle(&mut on, reset, &mut Context::new()).unwrap();
        assert!(!file.exists(), "a reset removes the file");
        assert!(boot(false, &["a", "b", "alone"]).is_arranging());
        std::fs::write(&file, "damaged").unwrap();
        assert!(boot(false, &["a", "b", "alone"]).is_arranging());
    }

    /// An engine that replaces another takes the graph over where it stands: a frozen layout stays,
    /// and nothing of it is written from the seeds the new engine may have been given.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn a_replaced_engine_hands_its_layout_on() {
        let Some(_cuda) =
            visionclaw_gpu::test_device::context("a_replaced_engine_hands_its_layout_on")
        else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let names = ["a", "b", "c"];
        let places: Vec<Vec3> = (0..3)
            .map(|i| Vec3::new(100.0 * i as f32, 5.0, 5.0))
            .collect();
        let saved = SavedLayout::capture(&named(&names).nodes, &places, true).unwrap();
        saved_layout::write(&file, &saved).unwrap();
        let engine = || {
            let mut maker = ForceComputeActor::new();
            maker.initialize_own_gpu_context();
            maker.shared_context.expect("an engine")
        };

        let mut actor = ForceComputeActor::new();
        actor.layout_file = Some(file.clone());
        actor.simulation_params.enabled = false;
        for context in [engine(), engine()] {
            actor.pending_graph_data = actor.semantic_graph.is_none().then(|| named(&names));
            let given = SetSharedGPUContext {
                context,
                graph_service_addr: None,
                correlation_id: None,
            };
            Handler::handle(&mut actor, given, &mut Context::new()).unwrap();
            let resident = actor.read_resident_positions().unwrap();
            assert_eq!(resident.iter().map(|p| p.1).collect::<Vec<_>>(), places);
            assert!(actor.is_frozen());
            actor.save_layout();
            assert_eq!(saved_layout::read(&file).unwrap().as_ref(), Some(&saved));
        }
    }

    /// Test probe: lose the layout as the breaker does, with the card busy or not, and look at it.
    #[derive(actix::Message)]
    #[rtype(result = "()")]
    struct RunAway;

    #[derive(actix::Message)]
    #[rtype(result = "(Vec<Vec3>, bool)")]
    struct ResidentAndDue;

    impl Handler<RunAway> for ForceComputeActor {
        type Result = ();
        fn handle(&mut self, _: RunAway, _: &mut Self::Context) {
            self.simulation_halted = true;
            self.recovery_due = true;
        }
    }

    impl Handler<ResidentAndDue> for ForceComputeActor {
        type Result = MessageResult<ResidentAndDue>;
        fn handle(&mut self, _: ResidentAndDue, _: &mut Self::Context) -> Self::Result {
            let resident = self.read_resident_positions().unwrap();
            MessageResult((resident.iter().map(|p| p.1).collect(), self.recovery_due))
        }
    }

    #[derive(actix::Message)]
    #[rtype(result = "(bool, bool)")]
    struct HaltedAndDue;

    impl Handler<HaltedAndDue> for ForceComputeActor {
        type Result = MessageResult<HaltedAndDue>;
        fn handle(&mut self, _: HaltedAndDue, _: &mut Self::Context) -> Self::Result {
            MessageResult((self.simulation_halted, self.recovery_due))
        }
    }

    /// Hold the card for half a second from another thread, so that a call which waits for it is
    /// late and does not hang the test.
    fn busy(context: &Arc<SharedGPUContext>) -> std::thread::JoinHandle<()> {
        let engine = context.unified_compute.clone();
        let (holds, held) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let _engine = engine.lock().unwrap();
            holds.send(()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(500));
        });
        held.recv().unwrap();
        thread
    }

    /// The breaker itself: five frames that are not finite stop the layout, and its last good
    /// positions are on the card again. A card that is busy just then gets them when the layout
    /// is re-armed (`rearm`).
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn the_breaker_stops_a_layout_and_brings_the_last_good_positions_back() {
        let Some(_cuda) = visionclaw_gpu::test_device::context(
            "the_breaker_stops_a_layout_and_brings_the_last_good_positions_back",
        ) else {
            return;
        };
        let mut maker = ForceComputeActor::new();
        maker.initialize_own_gpu_context();
        let context = maker.shared_context.expect("an engine");
        let mut actor = ForceComputeActor::new();
        actor.pending_graph_data = Some(named(&["a", "b", "c"]));
        let given = SetSharedGPUContext {
            context: context.clone(),
            graph_service_addr: None,
            correlation_id: None,
        };
        Handler::handle(&mut actor, given, &mut Context::new()).unwrap();
        let addr = actor.start();
        let step = || async {
            addr.send(ComputeForces {
                correlation_id: None,
            })
            .await
            .unwrap()
            .unwrap()
        };
        step().await;
        for frame in 1..=MAX_CONSECUTIVE_BAD_FRAMES {
            assert_eq!(addr.send(HaltedAndDue).await.unwrap(), (false, false));
            let nan = [f32::NAN; 3];
            context
                .unified_compute
                .lock()
                .unwrap()
                .update_positions_only(&nan, &nan, &nan)
                .unwrap();
            step().await;
            let (halted, _) = addr.send(HaltedAndDue).await.unwrap();
            assert_eq!(halted, frame == MAX_CONSECUTIVE_BAD_FRAMES, "{frame}");
        }
        let (resident, due) = addr.send(ResidentAndDue).await.unwrap();
        assert!(
            !due && resident.iter().all(|p| p.is_finite()),
            "{resident:?}"
        );
    }

    /// After a layout ran away, a reset gives it new positions, any other change brings the last
    /// good ones back, and a card that is busy just then only puts that off.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn a_layout_that_ran_away_starts_from_new_positions_or_from_the_last_good_ones() {
        let Some(_cuda) = visionclaw_gpu::test_device::context(
            "a_layout_that_ran_away_starts_from_new_positions_or_from_the_last_good_ones",
        ) else {
            return;
        };
        let mut maker = ForceComputeActor::new();
        maker.initialize_own_gpu_context();
        let context = maker.shared_context.expect("an engine");
        let mut actor = ForceComputeActor::new();
        actor.simulation_params.enabled = false;
        actor.pending_graph_data = Some(named(&["a", "b", "c"]));
        let given = SetSharedGPUContext {
            context: context.clone(),
            graph_service_addr: None,
            correlation_id: None,
        };
        Handler::handle(&mut actor, given, &mut Context::new()).unwrap();
        let good = [1.0, 2.0, 3.0].map(|x| Vec3::new(x, 0.0, 0.0));
        actor.last_good_positions = (0..).zip(good).map(|(i, p)| (i, p, Vec3::ZERO)).collect();
        let addr = actor.start();
        let far = [70.0, 80.0, 90.0];
        let mut engine = context.unified_compute.lock().unwrap();
        engine.update_positions_only(&far, &far, &far).unwrap();
        drop(engine);

        addr.send(RunAway).await.unwrap();
        let pin = |x| crate::actors::messages::PinNodePositions {
            pins: vec![(1, [x, 0.0, 0.0])],
            unpin: vec![],
            reheat: false,
        };
        let holder = busy(&context);
        addr.send(pin(2.0)).await.unwrap();
        assert_eq!(
            addr.send(HaltedAndDue).await.unwrap(),
            (false, true),
            "the card was busy"
        );
        holder.join().unwrap();
        let (resident, due) = addr.send(ResidentAndDue).await.unwrap();
        assert!(due && resident[0].x == 70.0, "{resident:?}");
        let mut on = params(true);
        on.repel_k = 321.0;
        addr.send(crate::actors::messages::UpdateSimulationParams { params: on })
            .await
            .unwrap()
            .unwrap();
        addr.send(ComputeForces {
            correlation_id: None,
        })
        .await
        .unwrap()
        .unwrap();
        let (resident, due) = addr.send(ResidentAndDue).await.unwrap();
        assert!(!due, "made up for before the step");
        assert!(resident.iter().all(|p| p.x < 60.0), "{resident:?}");

        addr.send(RunAway).await.unwrap();
        addr.send(crate::actors::messages::ResetPositions)
            .await
            .unwrap()
            .unwrap();
        let (resident, _) = addr.send(ResidentAndDue).await.unwrap();
        assert!(
            resident.iter().zip(good).all(|(p, g)| *p != g),
            "{resident:?}"
        );
    }

    /// The first failed start is told, and the actor lives on, also where the toolkit's stub stands
    /// in for a driver and no error of the CUDA library can be printed.
    #[test]
    fn an_engine_that_cannot_start_is_told_and_harms_nothing() {
        if cust::init(cust::CudaFlags::empty()).is_ok() {
            println!("SKIPPED: this machine has a CUDA device");
            return;
        }
        let mut actor = ForceComputeActor::new();
        actor.pending_graph_data = Some(named(&["a", "b"]));
        actor.initialize_own_gpu_context();
        assert_eq!(actor.gpu_self_init_attempts, 1);
        assert!(actor.settlement_snapshot().engine_missing);
    }

    /// Without a card the attempts go on for ever, but ever more rarely, and a client can tell this
    /// layout from a paused one.
    #[test]
    fn a_missing_engine_is_told_and_tried_again_more_rarely() {
        let pauses: Vec<u64> = (1..9).map(|n| engine_retry_pause(n).as_secs()).collect();
        assert_eq!(pauses, [1, 2, 4, 8, 16, 32, 60, 60]);

        let mut actor = ForceComputeActor::new();
        assert!(actor.own_engine_due());
        assert!(!actor.settlement_snapshot().engine_missing, "not tried yet");
        actor.gpu_self_init_attempts = 1;
        assert!(
            actor.settlement_snapshot().engine_missing,
            "the first tells"
        );
        actor.gpu_self_init_attempts = 1000;
        for (ago, due) in [(59, false), (61, true)] {
            let last = Instant::now() - std::time::Duration::from_secs(ago);
            actor.gpu_self_init_last_attempt = Some(last);
            assert_eq!(actor.own_engine_due(), due, "{ago} s after the last");
        }
        assert!(actor.settlement_snapshot().engine_missing);
    }

    /// No engine is built while the supervisor's may still come; without one the graph gets its own.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn an_engine_is_built_here_only_if_none_comes() {
        let Some(_cuda) =
            visionclaw_gpu::test_device::context("an_engine_is_built_here_only_if_none_comes")
        else {
            return;
        };
        let mut actor = ForceComputeActor::new();
        // At start the stored settings come before any engine.
        let set = UpdateClusteringParams {
            algorithm: "louvain".into(),
            resolution: 2.5,
            iterations: 7,
        };
        Handler::handle(&mut actor, set, &mut Context::new()).unwrap();
        actor.stop_waiting_for_engine();
        actor.pending_graph_data = Some(named(&["a", "b"]));
        actor.stop_waiting_for_engine();
        assert!(actor.shared_context.is_none(), "it has only begun to wait");
        actix::clock::sleep(2 * ENGINE_WAIT).await;
        actor.stop_waiting_for_engine();
        assert!(actor.pending_graph_data.is_none(), "uploaded");
        let engine = actor.shared_context.as_ref().expect("an engine");
        let compute = engine.unified_compute.lock().unwrap();
        assert_eq!(
            (
                compute.clustering_algorithm.as_str(),
                compute.clustering_resolution,
                compute.clustering_iterations
            ),
            ("louvain", 2.5, 7)
        );
        drop(compute);

        // The running actor asks by itself.
        let running = ForceComputeActor::new().start();
        let graph = UpdateGPUGraphData {
            graph: named(&["a", "b"]),
            correlation_id: None,
        };
        running.send(graph).await.unwrap().unwrap();
        for _ in 0..200 {
            if running.send(GetGPUStatus).await.unwrap().is_initialized {
                return;
            }
            actix::clock::sleep(ENGINE_WAIT).await;
        }
        panic!("no engine");
    }

    /// The first graph after a start may be only a part of the whole, and the stored settings may
    /// come after it. Neither may cost the saved layout.
    #[test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    fn a_restart_in_pieces_keeps_the_layout() {
        let Some(_cuda) =
            visionclaw_gpu::test_device::context("a_restart_in_pieces_keeps_the_layout")
        else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let names = ["a", "b", "c", "d", "e"];
        let at = |i: usize| Vec3::new(100.0 * i as f32, -7.0, 3.0);
        let places: Vec<Vec3> = (0..names.len()).map(at).collect();
        let saved = SavedLayout::capture(&named(&names).nodes, &places, true).unwrap();
        saved_layout::write(&file, &saved).unwrap();

        let mut actor = ForceComputeActor::new();
        actor.layout_file = Some(file);
        actor.initialize_own_gpu_context();
        let upload = |actor: &mut ForceComputeActor, names: &[&str]| {
            actor.pending_graph_data = Some(named(names));
            actor.try_upload_pending_graph_data();
            assert!(actor.pending_graph_data.is_none(), "uploaded");
        };
        upload(&mut actor, &names[..2]);
        actor.receive_params(params(false)).unwrap();
        assert!(actor.is_frozen(), "a finished layout is not laid out again");
        // Fewer than half of these are resident.
        upload(&mut actor, &names);
        assert!(actor.is_frozen());
        let resident = actor.read_resident_positions().unwrap();
        assert_eq!(resident.iter().map(|p| p.1).collect::<Vec<_>>(), places);
    }

    /// Review: a restored layout must not count as the layout of a much larger graph that replaces
    /// it before the stored "physics off" arrives: that one has never been laid out.
    #[test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    fn a_mostly_new_graph_before_the_stored_settings_is_still_laid_out() {
        let Some(_cuda) = visionclaw_gpu::test_device::context(
            "a_mostly_new_graph_before_the_stored_settings_is_still_laid_out",
        ) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let saved =
            SavedLayout::capture(&named(&["a", "b"]).nodes, &[Vec3::X, Vec3::Y], true).unwrap();
        saved_layout::write(&file, &saved).unwrap();

        let mut actor = ForceComputeActor::new();
        actor.layout_file = Some(file);
        actor.initialize_own_gpu_context();
        for names in [
            &["a", "b"][..],
            &["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"][..],
        ] {
            actor.pending_graph_data = Some(named(names));
            actor.try_upload_pending_graph_data();
            assert!(actor.pending_graph_data.is_none(), "uploaded");
        }
        actor.receive_params(params(false)).unwrap();
        assert!(
            actor.is_arranging(),
            "eight of ten nodes are on their seeds and the graph is frozen"
        );
    }

    fn named(names: &[&str]) -> Arc<visionclaw_domain::models::graph::GraphData> {
        use visionclaw_domain::models::{edge::Edge, graph::GraphData, node::Node};
        let mut graph = GraphData::new();
        for (i, name) in names.iter().enumerate() {
            let mut node = Node::new_with_id((*name).to_string(), None);
            node.id = i as u32;
            (node.data.x, node.data.y, node.data.z) = (900.0 + i as f32, 0.0, 0.0);
            graph.nodes.push(node);
        }
        graph.edges = (1..names.len() as u32)
            .map(|i| Edge::new(i - 1, i, 1.0))
            .collect();
        Arc::new(graph)
    }

    fn saved_names(file: &std::path::Path) -> Option<Vec<String>> {
        let mut names: Vec<_> = saved_layout::read(file)
            .unwrap()?
            .places()
            .into_keys()
            .collect();
        names.sort();
        Some(names)
    }

    #[actix::test]
    async fn a_running_layout_is_saved_on_a_timer_on_request_and_as_the_engine_stops() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let keeping = || {
            let mut actor = moving();
            actor.layout_file = Some(file.clone());
            actor.semantic_graph = Some(named(&["a", "b", "c"]));
            actor
        };
        let running = keeping().start();
        assert_eq!(saved_names(&file), None);
        actix::clock::sleep(3 * LAYOUT_SAVE_INTERVAL).await;
        let all = Some(["a", "b", "c"].map(String::from).to_vec());
        assert_eq!(saved_names(&file), all, "on the timer");

        saved_layout::remove(&file).unwrap();
        let mut asked = keeping();
        asked.handle(SaveLayout, &mut Context::new());
        assert_eq!(saved_names(&file), all, "when it is asked to");

        saved_layout::remove(&file).unwrap();
        let mut stopping = keeping();
        stopping.stopped(&mut Context::new());
        assert_eq!(saved_names(&file), all, "as it stops");
        drop(running);
    }

    /// Start a step, let it finish on the device, and replace the graph before the actor hears of it.
    #[derive(actix::Message)]
    #[rtype(result = "()")]
    struct ReplaceDuringStep(Arc<visionclaw_domain::models::graph::GraphData>);

    impl Handler<ReplaceDuringStep> for ForceComputeActor {
        type Result = ();
        fn handle(&mut self, msg: ReplaceDuringStep, ctx: &mut Self::Context) {
            let mut step = Handler::<ComputeForces>::handle(
                self,
                ComputeForces {
                    correlation_id: None,
                },
                ctx,
            );
            let mut idle = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(step.as_mut().poll(self, ctx, &mut idle).is_pending());
            assert!(self.is_computing, "the step runs");
            std::thread::sleep(std::time::Duration::from_millis(500));
            self.pending_graph_data = Some(msg.0);
            self.try_upload_pending_graph_data();
            assert!(self.pending_graph_data.is_none(), "uploaded");
            ctx.spawn(step.map(|result, _, _| result.unwrap()));
        }
    }

    /// The positions a step read belong to the graph it ran on. Under the names of the next one
    /// they would be shown and saved in the wrong places.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn a_step_from_before_a_graph_change_moves_nothing_after_it() {
        let Some(_cuda) = visionclaw_gpu::test_device::context(
            "a_step_from_before_a_graph_change_moves_nothing_after_it",
        ) else {
            return;
        };
        let names = ["a", "b", "c", "d"];
        let place = |i: usize| Vec3::new(400.0 * i as f32 - 600.0, 0.0, 0.0);
        let places: Vec<Vec3> = (0..names.len()).map(place).collect();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let saved = SavedLayout::capture(&named(&names).nodes, &places, false).unwrap();
        saved_layout::write(&file, &saved).unwrap();
        let mut actor = ForceComputeActor::new();
        actor.layout_file = Some(file);
        actor.initialize_own_gpu_context();
        actor.pending_graph_data = Some(named(&names));
        actor.try_upload_pending_graph_data();
        assert!(actor.pending_graph_data.is_none(), "uploaded");

        let actor = actor.start();
        actor
            .send(ReplaceDuringStep(named(&["d", "c"])))
            .await
            .unwrap();
        actix::clock::sleep(std::time::Duration::from_millis(200)).await;
        let (shown, ..) = actor.send(ProbeFrame).await.unwrap().unwrap();
        for (id, at, _) in shown {
            let home = places[3 - id as usize];
            assert!(
                at.distance(home) < 100.0,
                "node {id} is at {at}, not near {home}"
            );
        }
    }

    /// Nodes are matched by identity, in graph order when they share one, and a node
    /// that is gone has no new number. Needs no device.
    #[test]
    fn new_numbers_go_by_identity_in_graph_order() {
        let numbers = super::new_numbers(
            &named(&["a", "twin", "gone", "twin", "b"]),
            &named(&["b", "twin", "new", "twin", "a"]),
        );
        assert_eq!(
            numbers,
            std::collections::HashMap::from([(0, 4), (1, 1), (3, 3), (4, 0)])
        );
    }

    /// A hand that goes on dragging after its page is gone does not take a page that comes next,
    /// and a hold nobody refreshes ends with physics off too.
    #[test]
    fn a_hold_ends_with_its_graph_and_without_physics() {
        let mut actor = ForceComputeActor::new();
        actor.simulation_params.enabled = false;
        actor.semantic_graph = Some(named(&["a"]));
        actor.holds.hold(7, 0, [1.0; 3], Instant::now());
        actor.pending_graph_data = Some(named(&[]));
        actor.try_upload_pending_graph_data();
        actor.semantic_graph = Some(named(&["b"]));
        actor.holds.hold(7, 0, [2.0; 3], Instant::now());
        assert!(!actor.holds.any_held(), "b is not in the hand");

        actor.holds.hold(8, 0, [2.0; 3], Instant::now());
        actor.expire_holds(Instant::now());
        assert!(actor.holds.any_held(), "not yet due");
        actor.expire_holds(Instant::now() + HOLD_EXPIRY * 2);
        assert!(!actor.holds.any_held());
    }

    /// Once every page is gone, no pin or hold waits for whatever takes its number.
    /// Needs no device.
    #[test]
    fn an_emptied_graph_ends_every_pin_and_hold() {
        let mut actor = ForceComputeActor::new();
        actor.semantic_graph = Some(named(&["a", "b"]));
        actor.holds.pin(0, [1.0; 3]);
        actor.holds.hold(7, 1, [2.0; 3], Instant::now());
        actor.pending_graph_data = Some(named(&[]));
        actor.try_upload_pending_graph_data();
        assert!(actor.holds.positions().is_empty() && !actor.holds.any_held());
        assert!(!actor.holds.is_explicit(0));
    }

    /// One change that removes a pinned page and adds another: the new one takes the
    /// freed number and inherits nothing. Needs no device.
    #[test]
    fn a_new_page_in_a_removed_pages_number_inherits_nothing() {
        let numbers = super::new_numbers(&named(&["a", "old"]), &named(&["a", "new"]));
        assert_eq!(numbers, std::collections::HashMap::from([(0, 0)]));
        let mut holds = HoldRegistry::new();
        holds.pin(1, [1.0; 3]);
        holds.hold(7, 1, [2.0; 3], Instant::now());
        holds.renumber(&numbers, Instant::now());
        holds.hold(7, 1, [3.0; 3], Instant::now());
        assert!(holds.positions().is_empty() && !holds.is_explicit(1));
    }

    /// The engine holds by index and keeps its mask when the graph does not grow. When a graph
    /// change ends the last pin, whatever has the freed index now must move.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn a_pin_that_ends_leaves_nothing_fixed_on_the_device() {
        use cust::memory::CopyDestination;
        /// How far each node goes in 20 steps of the engine as it stands.
        fn travel(actor: &ForceComputeActor) -> Vec<f32> {
            let ctx = actor.shared_context.clone().expect("context");
            let mut engine = ctx.unified_compute.lock().expect("engine");
            let sim = params(true);
            let before = engine.get_node_positions().expect("positions");
            for _ in 0..20 {
                engine
                    .execute_physics_step_with_bypass(&sim, true)
                    .expect("step");
            }
            let after = engine.get_node_positions().expect("positions");
            (0..actor.gpu_state.num_nodes as usize)
                .map(|i| {
                    let d = |a: &[f32], b: &[f32]| b[i] - a[i];
                    Vec3::new(
                        d(&before.0, &after.0),
                        d(&before.1, &after.1),
                        d(&before.2, &after.2),
                    )
                    .length()
                })
                .collect()
        }
        let Some(_cuda) = visionclaw_gpu::test_device::context(
            "a_pin_that_ends_leaves_nothing_fixed_on_the_device",
        ) else {
            return;
        };
        for after in [["a", "c", "new"].as_slice(), &["a", "c"]] {
            let mut actor = ForceComputeActor::new();
            actor.initialize_own_gpu_context();
            actor.pending_graph_data = Some(named(&["a", "old", "c"]));
            actor.try_upload_pending_graph_data();
            actor.holds.pin(1, [2.0; 3]);
            actor.pinned_mask_dirty = true;
            actor.node_id_buffer = actor.gpu_index_to_node_id.clone();
            actor.sync_pinned_mask();
            let moved = travel(&actor);
            assert!(moved[1] == 0.0 && moved[0] > 0.0, "pinned: {moved:?}");

            actor.pending_graph_data = Some(named(after));
            actor.try_upload_pending_graph_data();
            assert!(actor.pending_graph_data.is_none(), "uploaded");
            let mask = {
                let ctx = actor.shared_context.clone().expect("context");
                let engine = ctx.unified_compute.lock().expect("engine");
                let mut mask = vec![0i32; engine.pinned_mask.len()];
                engine
                    .pinned_mask
                    .copy_to(&mut mask)
                    .expect("read the mask");
                mask
            };
            assert!(mask[..after.len()].iter().all(|&m| m == 0), "{mask:?}");
            let moved = travel(&actor);
            assert!(moved.iter().all(|&d| d > 0.0), "{after:?}: {moved:?}");
        }
    }

    /// A page added or removed gives the nodes after it new numbers. A pin and a hold follow
    /// their node; those of a removed node end instead of landing on its neighbour.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn pins_and_holds_follow_their_nodes_through_a_graph_change() {
        let Some(_cuda) = visionclaw_gpu::test_device::context(
            "pins_and_holds_follow_their_nodes_through_a_graph_change",
        ) else {
            return;
        };
        let mut actor = ForceComputeActor::new();
        actor.initialize_own_gpu_context();
        actor.pending_graph_data = Some(named(&["a", "b", "c", "d"]));
        actor.try_upload_pending_graph_data();
        actor.holds.pin(0, [1.0; 3]); // a
        actor.holds.pin(1, [2.0; 3]); // b
        actor.holds.hold(7, 3, [4.0; 3], Instant::now()); // d

        actor.pending_graph_data = Some(named(&["b", "c", "new", "d"]));
        actor.try_upload_pending_graph_data();
        assert!(actor.pending_graph_data.is_none(), "uploaded");
        let mut at: Vec<_> = actor.holds.positions().iter().collect();
        at.sort_by_key(|(node, _)| **node);
        assert_eq!(at, [(&0, &Vec3::splat(2.0)), (&3, &Vec3::splat(4.0))]);
        assert!(actor.holds.is_explicit(0) && !actor.holds.is_explicit(1));
        assert_eq!(actor.holds.holder_of(3), Some(7));

        actor.pending_graph_data = Some(named(&["d", "b"]));
        actor.try_upload_pending_graph_data();
        assert_eq!(actor.holds.holder_of(0), Some(7), "still in the same hand");
        actor.holds.hold(7, 3, [5.0; 3], Instant::now());
        assert_eq!(
            actor.holds.positions()[&0],
            Vec3::splat(5.0),
            "by its old number"
        );
        assert_eq!(actor.holds.release(7, 3), Release::Rejoined);
        assert!(actor.holds.is_explicit(1));
    }

    /// Erasure: once every page is gone, none stays named on disk. An empty graph before the first
    /// real one is only a server that has not loaded yet.
    #[test]
    fn an_emptied_graph_takes_the_saved_layout_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let mut actor = moving();
        actor.layout_file = Some(file.clone());
        actor.semantic_graph = Some(named(&["a", "b", "c"]));
        actor.save_layout();

        let mut starting = ForceComputeActor::headless();
        starting.layout_file = Some(file.clone());
        starting.pending_graph_data = Some(named(&[]));
        starting.try_upload_pending_graph_data();
        assert!(saved_names(&file).is_some(), "still loading");

        actor.pending_graph_data = Some(named(&[]));
        actor.try_upload_pending_graph_data();
        actor.save_layout();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// A boot as the server does it, with physics stored off: the actors start first, the stored
    /// settings follow, and the graph comes last. The layout moves off its seed, says so while it
    /// does, ends within its bound, and then nothing but the switch moves it.
    #[actix::test]
    #[ignore = "needs a CUDA device, about 45 s: run with --ignored on a GPU"]
    async fn a_boot_with_physics_stored_off_lays_the_graph_out_once_and_freezes() {
        use crate::actors::physics_orchestrator_actor::{
            GetPhysicsStatus, PhysicsOrchestratorActor, UpdateGraphData,
        };
        use visionclaw_domain::models::{edge::Edge, graph::GraphData, node::Node};
        // Kept for the process: the actor is dropped with the test's runtime, after every local,
        // and its buffers must still have a context to be freed in.
        let Some(cuda) = visionclaw_gpu::test_device::context(
            "a_boot_with_physics_stored_off_lays_the_graph_out_once_and_freezes",
        ) else {
            return;
        };
        std::mem::forget(cuda);
        let mut graph = GraphData::new();
        for i in 0..300u32 {
            let mut node = Node::new_with_id(format!("page{i}"), None);
            node.id = i;
            let turn = i as f32 * 2.4;
            (node.data.x, node.data.y, node.data.z) =
                (300.0 * turn.cos(), 300.0 * turn.sin(), i as f32 - 150.0);
            graph.nodes.push(node);
            graph.edges.push(Edge::new(i, (i + 1) % 300, 1.0));
            graph.edges.push(Edge::new(i, i % 10, 1.0));
        }
        let seed: Vec<Vec3> = graph
            .nodes
            .iter()
            .map(|n| Vec3::new(n.data.x, n.data.y, n.data.z))
            .collect();

        let gpu = ForceComputeActor::new().start();
        let orchestrator =
            PhysicsOrchestratorActor::new(SimulationParams::default(), None, None).start();
        orchestrator
            .send(UpdateSimulationParams {
                params: params(false),
            })
            .await
            .unwrap()
            .unwrap();
        orchestrator
            .send(StoreGPUComputeAddress {
                addr: Some(gpu.clone()),
            })
            .await
            .unwrap();
        set(&gpu, params(false)).await;
        orchestrator
            .send(UpdateGraphData {
                graph_data: Arc::new(graph),
            })
            .await
            .unwrap();

        let pause = |ms| actix::clock::sleep(std::time::Duration::from_millis(ms));
        pause(2000).await;
        let early = gpu.send(GetSettlementState).await.unwrap().unwrap();
        assert!(
            early.physics_running && !early.is_settled && early.iterations > 0,
            "arranging, and reported so: {early:?}"
        );

        // The resume the settings route sends after every write, and the write itself.
        let deadline = Instant::now() + std::time::Duration::from_secs(90);
        let rest = loop {
            orchestrator
                .send(UpdateSimulationParams {
                    params: params(false),
                })
                .await
                .unwrap()
                .unwrap();
            orchestrator
                .send(ForceResumePhysics {
                    reason: "test".into(),
                })
                .await
                .unwrap()
                .unwrap();
            let now = gpu.send(GetSettlementState).await.unwrap().unwrap();
            if !now.physics_running {
                break now;
            }
            assert!(Instant::now() < deadline, "never came to rest: {now:?}");
            pause(500).await;
        };
        assert!(rest.is_settled, "{rest:?}");
        let (frame, _, steps) = gpu.send(ProbeFrame).await.unwrap().unwrap();
        println!(
            "initial layout: {steps} steps, kinetic energy per node {} -> {}",
            early.kinetic_energy, rest.kinetic_energy
        );
        let moved = frame
            .iter()
            .zip(&seed)
            .filter(|((_, p, _), s)| p.distance(**s) > 1.0)
            .count();
        assert!(moved > 270, "only {moved} of 300 left the seed");
        assert!(frame.iter().all(|(_, _, v)| *v == Vec3::ZERO));

        pause(1500).await;
        let after = gpu.send(ProbeFrame).await.unwrap().unwrap();
        assert_eq!(after, (frame, true, steps), "frozen");
        assert!(orchestrator.send(GetPhysicsStatus).await.unwrap().is_paused);

        // A reset leaves a random sphere, so it is laid out in turn.
        gpu.send(crate::actors::messages::ResetPositions)
            .await
            .unwrap()
            .unwrap();
        pause(1000).await;
        let again = gpu.send(GetSettlementState).await.unwrap().unwrap();
        assert!(
            again.physics_running && !again.is_settled && again.iterations > 0,
            "a reset is arranged: {again:?}"
        );
        // Switching on and then off ends it early, where it has got to.
        for on in [true, false] {
            orchestrator
                .send(UpdateSimulationParams { params: params(on) })
                .await
                .unwrap()
                .unwrap();
        }
        pause(500).await;
        let (frame, settled, steps) = gpu.send(ProbeFrame).await.unwrap().unwrap();
        assert!(settled && steps < INITIAL_LAYOUT_STEPS);
        pause(1000).await;
        assert_eq!(
            gpu.send(ProbeFrame).await.unwrap().unwrap(),
            (frame, true, steps)
        );
    }

    /// The stored "off" a new actor is given is not the user switching off: the seed is laid out,
    /// and says so. It ends at the bound though the energy never falls to rest.
    #[actix::test]
    async fn a_seed_with_physics_stored_off_is_laid_out_within_the_bound() {
        let mut actor = moving();
        actor.receive_params(params(false)).unwrap();
        assert!(actor.is_arranging() && !actor.is_frozen());

        for step in 1..INITIAL_LAYOUT_STEPS {
            actor.update_settlement(1.5);
            actor.after_step(true);
            assert!(actor.is_arranging(), "ended at step {step}");
        }
        let shown = actor.settlement_snapshot();
        assert!(!shown.is_settled, "arranging is not at rest");

        // A failed step is not progress.
        actor.after_step(false);
        assert!(actor.is_arranging());

        // A settings write, a hold and a kick do not extend it.
        let mut p = params(false);
        p.repel_k += 100.0;
        actor.receive_params(p).unwrap();
        actor.holds.hold(1, 1, [1.0, 2.0, 3.0], Instant::now());
        actor.pending_impulse = 1.0;
        actor.update_settlement(1.5);
        actor.after_step(true);
        assert!(actor.is_frozen());
        assert!(actor.settlement_snapshot().is_settled);
    }

    #[test]
    fn an_initial_layout_ends_early_at_rest_or_when_it_diverges() {
        let mut actor = moving();
        actor.simulation_params.enabled = false;
        for _ in 0..ForceComputeActor::SETTLE_FRAME_THRESHOLD {
            assert!(actor.is_arranging());
            actor.update_settlement(0.0);
            actor.after_step(true);
        }
        assert!(actor.is_frozen(), "at rest");

        let mut actor = moving();
        actor.simulation_params.enabled = false;
        actor.simulation_halted = true;
        actor.after_step(true);
        assert!(actor.is_frozen(), "the breaker tripped");
    }

    /// The layout that came to rest is on disk at once, marked as laid out (ADR-2252): a server
    /// killed before the next timed save does not lay the graph out again.
    #[test]
    fn the_end_of_the_first_layout_saves_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("layout.json");
        let mut actor = moving();
        let nodes = (0..actor.last_good_positions.len())
            .map(|i| {
                let name = format!("page {i}");
                visionclaw_domain::models::node::Node::new_with_id(name, Some(i as u32))
            })
            .collect::<Vec<_>>();
        assert!(!nodes.is_empty());
        let mut graph = visionclaw_domain::models::graph::GraphData::new();
        graph.nodes = nodes;
        actor.semantic_graph = Some(Arc::new(graph));
        actor.layout_file = Some(file.clone());
        actor.simulation_params.enabled = false;
        for _ in 0..ForceComputeActor::SETTLE_FRAME_THRESHOLD {
            assert!(!file.exists(), "saved before it came to rest");
            actor.update_settlement(0.0);
            actor.after_step(true);
        }
        let saved = saved_layout::read(&file).unwrap().expect("saved");
        assert!(saved.frozen);
        assert_eq!(saved.places().len(), actor.last_good_positions.len());
    }

    /// An engine that stopped after errors is neither running nor merely paused, until a step runs.
    #[test]
    fn an_engine_that_keeps_failing_is_told() {
        let told = |a: &ForceComputeActor| {
            let s = a.settlement_snapshot();
            (s.physics_running, s.engine_failed)
        };
        let mut actor = moving();
        actor.gpu_state.is_initialized = true;
        actor.after_step(false);
        assert_eq!(told(&actor), (true, false), "a few may pass");
        actor.given_up = true;
        assert_eq!(told(&actor), (false, true));
        actor.after_step(false);
        assert_eq!(told(&actor), (false, true), "tried again, in vain");
        actor.after_step(true);
        assert_eq!(told(&actor), (true, false), "it runs again");

        // Switched off it is off, whatever happened before.
        actor.given_up = true;
        actor.simulation_halted = true;
        actor.params_received = true;
        actor.receive_params(params(false)).unwrap();
        assert!(actor.is_frozen());
        assert_eq!(told(&actor), (false, false));
    }

    /// Whatever starts a layout also lets one that ran away start again.
    #[test]
    fn a_layout_that_ran_away_gets_a_new_attempt() {
        let ran_away = || {
            let mut actor = moving();
            actor.receive_params(params(true)).unwrap();
            actor.simulation_halted = true;
            assert!(actor.has_failed());
            actor
        };
        let mut damped = params(true);
        damped.damping *= 0.9;
        let mut actor = ran_away();
        actor.receive_params(damped).unwrap();
        assert!(!actor.simulation_halted, "damping alone");

        let mut actor = ran_away();
        actor.receive_params(params(false)).unwrap();
        assert!(actor.is_frozen());
        actor.receive_params(params(true)).unwrap();
        assert!(!actor.simulation_halted, "off and on");

        let mut actor = ran_away();
        actor.wake("any other change", WAKE_STEPS);
        assert!(!actor.simulation_halted);

        let mut actor = ran_away();
        actor.begin_initial_layout();
        assert!(!actor.simulation_halted, "new positions");
    }

    /// A pin moved again and again must not keep the breaker from tripping; a changed setting is a
    /// new attempt with the full number of frames.
    #[test]
    fn only_a_changed_setting_starts_the_count_of_bad_frames_again() {
        let mut actor = moving();
        actor.receive_params(params(true)).unwrap();
        actor.consecutive_bad_frames = 2;
        actor.wake("explicit pins", WAKE_STEPS);
        assert_eq!(actor.consecutive_bad_frames, 2);
        let mut damped = params(true);
        damped.damping *= 0.9;
        actor.receive_params(damped.clone()).unwrap();
        assert_eq!(actor.consecutive_bad_frames, 0, "damping");
        actor.consecutive_bad_frames = 2;
        damped.repel_k *= 2.0;
        actor.receive_params(damped.clone()).unwrap();
        assert_eq!(actor.consecutive_bad_frames, 0, "a force");
        actor.consecutive_bad_frames = 2;
        actor.receive_params(damped.clone()).unwrap();
        assert_eq!(actor.consecutive_bad_frames, 2, "the same again");
        damped.hub_damping += 0.1;
        actor.receive_params(damped.clone()).unwrap();
        assert_eq!(actor.consecutive_bad_frames, 0, "edge weighting");
        actor.consecutive_bad_frames = 2;
        damped.repulsion_mode = visionclaw_domain::weighting::RepulsionMode::Strength;
        actor.receive_params(damped).unwrap();
        assert_eq!(actor.consecutive_bad_frames, 0, "repulsion mode");
    }

    /// A panic elsewhere must not put a recovery off for ever.
    #[test]
    fn a_poisoned_lock_is_not_a_busy_one() {
        let lock = std::sync::Mutex::new(7);
        {
            let _held = lock.lock().unwrap();
            assert!(lock_unless_busy(&lock).is_none());
        }
        std::thread::scope(|s| {
            let panics = s.spawn(|| {
                let _held = lock.lock().unwrap();
                panic!("while holding it");
            });
            assert!(panics.join().is_err());
        });
        assert_eq!(lock_unless_busy(&lock).as_deref(), Some(&7));
    }

    /// The switch wins at once: on carries on as normal running, and off then freezes there.
    #[test]
    fn the_switch_overrides_an_initial_layout() {
        let mut actor = moving();
        actor.receive_params(params(false)).unwrap();
        actor.after_step(true);
        actor.receive_params(params(true)).unwrap();
        for _ in 0..=INITIAL_LAYOUT_STEPS {
            actor.after_step(true);
        }
        assert!(!actor.is_frozen() && !actor.is_arranging(), "running");
        actor.receive_params(params(false)).unwrap();
        assert!(actor.is_frozen());

        // Off before there is a graph leaves nothing frozen; its arrival is still laid out.
        let mut actor = ForceComputeActor::headless();
        actor.receive_params(params(true)).unwrap();
        actor.receive_params(params(false)).unwrap();
        actor.gpu_state.num_nodes = 3;
        assert!(actor.is_arranging());
    }

    /// Test probe: finish a step with the layout at rest.
    #[derive(actix::Message)]
    #[rtype(result = "()")]
    struct ComeToRest;

    impl Handler<ComeToRest> for ForceComputeActor {
        type Result = ();
        fn handle(&mut self, _: ComeToRest, _: &mut Self::Context) {
            self.settle_stable_frames = Self::SETTLE_FRAME_THRESHOLD;
            self.after_step(true);
        }
    }

    /// The orchestrator is frozen until the GPU actor says it is laying a graph out, whether the
    /// stored settings or the orchestrator's address reach that actor last, and is frozen again
    /// once the layout ends or the user takes over.
    #[actix::test]
    async fn the_orchestrator_hears_of_an_initial_layout_and_of_its_end() {
        use crate::actors::messages::SetPhysicsOrchestratorAddr;
        use crate::actors::physics_orchestrator_actor::{
            GetPhysicsStatus, PhysicsOrchestratorActor,
        };
        for settings_last in [true, false] {
            let gpu = moving().start();
            // No graph of its own, so it asks for no step: only its state is read.
            let orchestrator =
                PhysicsOrchestratorActor::new(params(false), Some(gpu.clone()), None).start();
            let paused = || async {
                actix::clock::sleep(std::time::Duration::from_millis(30)).await;
                orchestrator.send(GetPhysicsStatus).await.unwrap().is_paused
            };
            assert!(paused().await, "stored off");

            let addr = SetPhysicsOrchestratorAddr {
                addr: orchestrator.clone(),
            };
            if settings_last {
                gpu.send(addr).await.unwrap();
                set(&gpu, params(false)).await;
            } else {
                set(&gpu, params(false)).await;
                gpu.send(addr).await.unwrap();
            }
            assert!(!paused().await, "arranging, settings last: {settings_last}");

            gpu.send(ComeToRest).await.unwrap();
            assert!(paused().await, "laid out");

            // A reset would arrange it again; switching on and off ends that too.
            set(&gpu, params(true)).await;
            for on in [true, false] {
                orchestrator
                    .send(UpdateSimulationParams { params: params(on) })
                    .await
                    .unwrap()
                    .unwrap();
            }
            assert!(paused().await, "switched off");
        }

        // Switched on during the layout, the orchestrator must forget it, or a later off would
        // not stop the steps.
        let gpu = moving().start();
        let orchestrator =
            PhysicsOrchestratorActor::new(params(false), Some(gpu.clone()), None).start();
        gpu.send(SetPhysicsOrchestratorAddr {
            addr: orchestrator.clone(),
        })
        .await
        .unwrap();
        set(&gpu, params(false)).await;
        for on in [true, false] {
            orchestrator
                .send(UpdateSimulationParams { params: params(on) })
                .await
                .unwrap()
                .unwrap();
            actix::clock::sleep(std::time::Duration::from_millis(30)).await;
        }
        assert!(
            orchestrator.send(GetPhysicsStatus).await.unwrap().is_paused,
            "off after on"
        );
    }

    /// Clients stop asking for positions once the layout reports rest.
    #[test]
    fn a_frozen_layout_reports_rest_whatever_the_latch_says() {
        let mut actor = moving();
        actor.gpu_state.is_initialized = true;
        actor.laid_out = true;
        actor.set_settlement_paused(false);
        assert!(actor.settlement_snapshot().physics_running);
        actor.simulation_params.enabled = false;
        let shown = actor.settlement_snapshot();
        assert!(shown.is_settled && !shown.physics_running);
    }

    /// A breaker tripped by the previous positions would skip every step of the new ones.
    #[test]
    fn a_new_initial_layout_re_arms_a_tripped_breaker() {
        let mut actor = moving();
        actor.simulation_params.enabled = false;
        actor.simulation_halted = true;
        actor.begin_initial_layout();
        assert!(!actor.simulation_halted && actor.is_arranging());
    }

    /// The step that was in flight when the switch went off finishes as a live step does, which
    /// clears the latch; freezing again at its end restores it.
    #[test]
    fn a_step_in_flight_does_not_undo_the_freeze() {
        let mut actor = moving();
        actor.is_computing = true;
        actor.laid_out = true;
        actor.simulation_params.enabled = false;
        actor.freeze();
        assert_ne!(
            actor.last_good_positions[0].2,
            Vec3::ZERO,
            "left to the step"
        );
        actor.update_settlement(5.0);
        actor.is_computing = false;
        actor.after_step(true);
        assert!(actor.settlement_snapshot().is_settled);
        assert_eq!(actor.last_good_positions[0].2, Vec3::ZERO);
    }
}

#[cfg(test)]
mod wake_tests {
    //! A settled layout answers every change to its forces, and ignores a write that changes none.
    use super::*;
    use crate::models::constraints::ConstraintData;
    use visionclaw_domain::weighting::WeightingMode;

    fn constraint(rest: f32) -> ConstraintData {
        ConstraintData {
            kind: 1,
            count: 2,
            node_idx: [0, 1, -1, -1],
            params: [rest, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            weight: 1.0,
            activation_frame: 0,
        }
    }

    async fn settle(a: &Addr<ForceComputeActor>) {
        a.send(ProbeDragState::ClearReheat).await.unwrap();
    }

    async fn warmup(a: &Addr<ForceComputeActor>) -> u32 {
        a.send(ProbeDragState::Read).await.unwrap().warmup
    }

    async fn set_params(a: &Addr<ForceComputeActor>, params: SimulationParams) {
        a.send(UpdateSimulationParams { params })
            .await
            .unwrap()
            .unwrap();
    }

    async fn set_ontology(a: &Addr<ForceComputeActor>, set: Vec<ConstraintData>) {
        a.send(crate::actors::messages::UpdateOntologyConstraintBuffer {
            constraint_buffer: set,
        })
        .await
        .unwrap();
    }

    #[actix::test]
    async fn a_weighting_or_repulsion_mode_change_alone_wakes_without_reheat() {
        let a = ForceComputeActor::headless().start();
        let mut p = SimulationParams::default();
        set_params(&a, p.clone()).await;

        settle(&a).await;
        p.weighting_mode = match p.weighting_mode {
            WeightingMode::Evidence => WeightingMode::Legacy,
            _ => WeightingMode::Evidence,
        };
        set_params(&a, p.clone()).await;
        let after = a.send(ProbeDragState::Read).await.unwrap();
        assert!(after.warmup > 0, "the weighting change did not wake");
        assert_eq!(after.reheat, 0.0, "a re-weight adds no random velocity");

        settle(&a).await;
        p.repulsion_mode = match p.repulsion_mode {
            RepulsionMode::Strength => RepulsionMode::Uniform,
            _ => RepulsionMode::Strength,
        };
        set_params(&a, p.clone()).await;
        assert!(warmup(&a).await > 0, "the repulsion mode did not wake");

        settle(&a).await;
        set_params(&a, p).await;
        assert_eq!(warmup(&a).await, 0, "an identical write must not wake");
    }

    #[actix::test]
    async fn every_constraint_writer_wakes_on_a_different_set_only() {
        let a = ForceComputeActor::headless().start();
        settle(&a).await;
        set_ontology(&a, vec![constraint(10.0)]).await;
        assert!(warmup(&a).await > 0, "an ontology set did not wake");

        settle(&a).await;
        set_ontology(&a, vec![constraint(10.0)]).await;
        assert_eq!(warmup(&a).await, 0, "a repeated set must not wake");

        a.send(UpdateConstraints {
            constraint_data: serde_json::to_value([constraint(20.0)]).unwrap(),
        })
        .await
        .unwrap()
        .unwrap();
        assert!(warmup(&a).await > 0, "a user set did not wake");

        settle(&a).await;
        a.send(UpdateConstraints {
            constraint_data: serde_json::json!([]),
        })
        .await
        .unwrap()
        .unwrap();
        assert!(warmup(&a).await > 0, "clearing the user set did not wake");
    }

    #[actix::test]
    async fn an_explicit_pin_and_unpin_wake() {
        let a = ForceComputeActor::headless().start();
        for (pins, unpin) in [(vec![(7, [1.0, 2.0, 3.0])], vec![]), (vec![], vec![7])] {
            settle(&a).await;
            a.send(PinNodePositions {
                pins,
                unpin,
                reheat: false,
            })
            .await
            .unwrap();
            assert!(warmup(&a).await > 0);
        }
    }

    /// Changed community settings act at the next community pass, and a resting layout has none.
    #[actix::test]
    async fn changed_community_settings_wake() {
        let a = ForceComputeActor::headless().start();
        let set = |resolution| UpdateClusteringParams {
            algorithm: "leiden".into(),
            resolution,
            iterations: 50,
        };
        settle(&a).await;
        a.send(set(1.0)).await.unwrap().unwrap();
        assert_eq!(warmup(&a).await, 0, "the first ones come at start-up");
        a.send(set(1.0)).await.unwrap().unwrap();
        assert_eq!(warmup(&a).await, 0, "the same again");
        a.send(set(1.5)).await.unwrap().unwrap();
        assert!(warmup(&a).await > 0);
    }

    #[test]
    fn a_trembling_node_is_still_and_one_on_its_way_is_not() {
        let dt = 0.016;
        let at = |step: u32| {
            let shake = if step % 2 == 0 { 0.005 } else { -0.005 };
            let (tremble, home) = (Vec3::X * shake, Vec3::Y * step as f32 * 0.02);
            // Their speeds do not differ.
            [(1, tremble, Vec3::X * 1.25), (2, home, Vec3::Y * 1.25)]
        };
        let mut both = Travel::default();
        let mut trembling = Travel::default();
        for step in 0..=30 {
            assert_eq!(both.fastest, f32::INFINITY, "no window yet");
            both.step(&at(step), 30, dt);
            trembling.step(&at(step)[..1], 30, dt);
        }
        assert!((both.fastest - 1.25).abs() < 1e-3, "{}", both.fastest);
        assert!(trembling.fastest < 0.03, "{}", trembling.fastest);
        both.step(&at(31)[..1], 30, dt);
        assert_eq!(both.fastest, f32::INFINITY, "another graph");
    }

    /// What `PhysicsStepCompleted::may_rest` says while a wake is worked off, while somebody holds
    /// a node, and just after the last of two hands let go.
    #[test]
    fn a_layout_may_rest_once_nothing_is_under_way() {
        let mut a = ForceComputeActor::headless();
        let now = Instant::now();
        a.stability_warmup_remaining = 0;
        assert!(a.may_rest(now));
        a.wake("test", 2);
        assert!(!a.may_rest(now), "a change is worked in");
        a.stability_warmup_remaining = 0;

        a.holds.hold(1, 7, [1.0; 3], now);
        a.holds.hold(2, 8, [2.0; 3], now);
        assert!(!a.may_rest(now));
        let first = a.holds.release(1, 7);
        a.after_release(&[(7, first)]);
        assert!(!a.may_rest(now), "the second person still holds");
        let second = a.holds.release(2, 8);
        a.after_release(&[(8, second)]);
        assert!(!a.may_rest(now), "just let go");
        let later = now + RELEASE_SETTLE_WINDOW * 2;
        assert!(!a.may_rest(later), "its kick has not been given");
        a.pending_impulse = 0.0;
        assert!(!a.may_rest(later), "both are still on their way");
        let idle = step_overrides(0, false, None, now, 0.9, 0.4, 0.0);
        assert!(
            a.bypasses_stability(&idle),
            "or they would stop where they are"
        );
        a.homing.nodes.clear();
        assert!(!a.bypasses_stability(&idle));
        assert!(a.may_rest(later));

        a.holds.pin(7, [1.0; 3]);
        a.holds.hold(1, 7, [2.0; 3], now);
        let kept = a.holds.release(1, 7);
        a.after_release(&[(7, kept)]);
        assert!(a.homing.nodes.is_empty(), "a pinned node goes nowhere");
    }

    /// 200 nodes creep at up to 0.8, one of them at 5; a returning node counts as home only when it
    /// goes no faster than the rest, also when it stops for a moment on the way.
    #[test]
    fn a_node_let_go_is_home_when_it_moves_like_the_rest() {
        let (dt, window) = (0.016, 3);
        let mut at: Vec<(u32, Vec3, Vec3)> =
            (0..201).map(|i| (i, Vec3::ZERO, Vec3::ZERO)).collect();
        let mut homing = Homing::default();
        let mut run = |homing: &mut Homing, speed: &dyn Fn(u32) -> f32| {
            for step in 0..window * Homing::WINDOWS {
                for node in &mut at {
                    node.1.x += dt
                        * match node.0 {
                            200 => speed(step),
                            199 => 5.0,
                            i => 0.8 * i as f32 / 198.0,
                        };
                }
                homing.step(&at, window, dt, 0.14, 1.0);
            }
        };
        run(&mut homing, &|_| 9.0);
        homing.let_go([200]);
        run(&mut homing, &|_| 9.0);
        run(&mut homing, &|_| 0.95);
        assert!(
            homing.nodes.contains(&200),
            "0.95 is below the limit for the graph, not home"
        );
        run(&mut homing, &|step| if step < 20 { 0.0 } else { 3.0 });
        assert!(homing.nodes.contains(&200), "it only stopped for a moment");
        run(&mut homing, &|_| 0.5);
        run(&mut homing, &|_| 0.5);
        assert!(homing.nodes.is_empty());
    }

    /// The neighbours of a hub are more than 1 % of a small graph and come back with it.
    #[test]
    fn a_hub_is_not_home_because_its_neighbours_travel_with_it() {
        let mut homing = Homing::default();
        homing.let_go([0]);
        let mut run = |homing: &mut Homing, hub: f32, neighbours: f32| {
            for step in 0..=3 * Homing::WINDOWS {
                let x = |speed: f32| Vec3::X * speed * step as f32 * 0.016;
                let speed = |i| match i {
                    0 => hub,
                    1..=9 => neighbours,
                    _ => 0.0,
                };
                let at: Vec<_> = (0..100).map(|i| (i, x(speed(i)), Vec3::ZERO)).collect();
                homing.step(&at, 3, 0.016, 0.14, 1.0);
            }
        };
        run(&mut homing, 8.0, 9.0);
        assert!(homing.nodes.contains(&0));
        homing.from.clear();
        run(&mut homing, 0.5, 0.6);
        assert!(homing.nodes.is_empty());
    }

    #[test]
    fn a_returning_node_is_followed_to_its_new_number() {
        let mut homing = Homing::default();
        homing.let_go([1, 2]);
        homing.renumber(&HashMap::from([(1, 5)]));
        assert_eq!(homing.nodes, HashSet::from([5]));
    }
}

#[cfg(test)]
mod measured_figures_tests {
    use super::super::clustering_actor::gpu_fixture::{context, lcg};
    use super::*;

    fn figures(actor: &mut ForceComputeActor) -> [f32; 3] {
        let stats = actor.get_physics_stats();
        [
            stats.average_velocity,
            stats.kinetic_energy,
            stats.total_forces,
        ]
    }

    #[test]
    fn without_a_reading_the_last_frame_is_reported_or_nothing() {
        let mut actor = ForceComputeActor::headless();
        actor.gpu_state.num_nodes = 2;
        actor.gpu_state.num_edges = 2;
        let unmeasured = figures(&mut actor);
        assert!(
            unmeasured.iter().all(|f| f.is_nan()),
            "nothing was measured, yet: {unmeasured:?}"
        );

        actor.last_good_positions = vec![
            (0, Vec3::ZERO, Vec3::new(3.0, 4.0, 0.0)),
            (1, Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0)),
        ];
        let last = figures(&mut actor);
        assert_eq!(last[..2], [3.0, 13.0], "speeds 5 and 1");
        assert!(last[2].is_nan(), "nobody measures the forces");
    }

    /// The card is read from a thread that never used it, then is busy, then is read again.
    #[test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    fn a_busy_card_gives_the_last_frame_and_a_free_one_its_own_figures() {
        use cust::memory::CopyDestination;
        let engine = context(&[7, 9], &[[0.0; 3], [9.0; 3]], &[(0, 1)]);
        {
            let mut gpu = engine.unified_compute.lock().unwrap();
            let mut speeds = vec![0.0f32; gpu.vel_in_x.len()];
            speeds[..2].copy_from_slice(&[2.0, 4.0]);
            gpu.vel_in_x.copy_from(&speeds).unwrap();
        }
        let mut actor = ForceComputeActor::headless();
        actor.gpu_state.num_nodes = 2;
        actor.shared_context = Some(engine.clone());
        actor.last_good_positions = vec![(7, Vec3::ZERO, Vec3::X), (9, Vec3::ZERO, Vec3::X)];
        let read = |actor: &mut ForceComputeActor| {
            std::thread::scope(|s| s.spawn(|| figures(actor)).join().unwrap())
        };
        let free = read(&mut actor);
        let busy = {
            let _held = engine.unified_compute.lock().unwrap();
            read(&mut actor)
        };
        println!("free {free:?}, busy {busy:?}");
        assert_eq!(free[..2], [3.0, 10.0], "speeds 2 and 4");
        assert_eq!(busy[..2], [1.0, 1.0], "the last frame's speeds, 1 and 1");
    }

    /// The same request to this actor and to the one the server asks.
    #[actix::test]
    #[ignore = "needs a CUDA device: run with --ignored on a GPU"]
    async fn both_anomaly_routes_find_the_same_node() {
        use super::super::anomaly_detection_actor::AnomalyDetectionActor;
        let mut seed = 3u64;
        let mut points: Vec<[f32; 3]> = (0..400)
            .map(|_| [0; 3].map(|_: i32| (lcg(&mut seed) - 0.5) * 200.0))
            .collect();
        points[7] = [390.0; 3];
        let ids: Vec<u32> = (0..400).map(|slot| 5_000 + slot * 3).collect();
        let engine = context(&ids, &points, &[(0, 1)]);
        let mut actor = ForceComputeActor::headless();
        actor.gpu_state.num_nodes = 400;
        actor.shared_context = Some(engine.clone());
        let actor = actor.start();
        let other = AnomalyDetectionActor::new().start();
        let given = other.send(SetSharedGPUContext {
            context: engine,
            graph_service_addr: None,
            correlation_id: None,
        });
        given.await.unwrap().unwrap();
        for method in [AnomalyMethod::LocalOutlierFactor, AnomalyMethod::ZScore] {
            let request = || RunAnomalyDetection {
                params: AnomalyParams {
                    method: method.clone(),
                    k_neighbors: 20,
                    radius: None,
                    feature_data: None,
                    threshold: 2.0,
                },
            };
            let nodes = |result: AnomalyResult| -> Vec<(u32, f32)> {
                let found = result.anomalies.iter();
                found.map(|a| (a.node_id, a.anomaly_score)).collect()
            };
            let here = nodes(actor.send(request()).await.unwrap().unwrap());
            let there = nodes(other.send(request()).await.unwrap().unwrap());
            println!("{method:?}: here {here:?}, there {there:?}");
            assert!(there.iter().any(|&(id, _)| id == 5_021), "{method:?}");
            assert_eq!(here, there, "{method:?}");
        }
    }
}

#[cfg(test)]
mod failed_upload_tests {
    use super::*;

    /// Parameters that switch the layout off and change both weight inputs.
    fn changed(from: &SimulationParams) -> SimulationParams {
        let mut params = from.clone();
        params.enabled = !from.enabled;
        params.hierarchy_affinity = if from.hierarchy_affinity == 0.5 {
            0.25
        } else {
            0.5
        };
        params.repulsion_mode = match from.repulsion_mode {
            RepulsionMode::Uniform => RepulsionMode::Strength,
            _ => RepulsionMode::Uniform,
        };
        params
    }

    #[test]
    fn an_update_whose_second_upload_fails_changes_nothing() {
        let mut actor = ForceComputeActor::headless();
        actor.failing_upload = Some(("repulsion", 1));
        let before = actor.simulation_params.clone();

        let why = actor.receive_params(changed(&before)).unwrap_err();

        assert!(why.contains("repulsion upload failed"), "{why}");
        let now = &actor.simulation_params;
        assert_eq!(now.enabled, before.enabled);
        assert_eq!(now.hierarchy_affinity, before.hierarchy_affinity);
        assert_eq!(now.repulsion_mode, before.repulsion_mode);
        assert!(!actor.weights_unsure && !actor.repulsion_unsure);
    }

    #[test]
    fn a_weight_that_will_not_go_back_is_sent_again_with_the_same_parameters() {
        let mut actor = ForceComputeActor::headless();
        actor.failing_upload = Some(("edge weights", 4));
        let before = actor.simulation_params.clone();

        actor.receive_params(changed(&before)).unwrap_err();
        assert!(actor.weights_unsure);
        // The way back the route takes: the previous parameters, which differ in nothing.
        actor
            .receive_params(before.clone())
            .expect_err("the card still refuses");
        actor.failing_upload = None;
        actor.receive_params(before).expect("taken back");
        assert!(!actor.weights_unsure);
    }
}
