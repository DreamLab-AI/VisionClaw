//! Graph Service Supervisor: starts the graph service actors, forwards messages to them and
//! reports the loss of one.
//!
//! ```text
//! GraphServiceSupervisor
//! ├── GraphStateActor          (state management and persistence)
//! ├── PhysicsOrchestratorActor (physics simulation and GPU compute)
//! └── ClientCoordinatorActor   (WebSocket and client management; started by AppState)
//! ```
//!
//! A child that has stopped is not restarted. Other parts of the server hold its address, so a
//! new instance would leave them talking to the dead one. The health tick finds the loss, logs it
//! and marks the server degraded, and `/readyz` then answers 503 (ADR-2045).

use actix::prelude::*;
use log::{debug, error, info, warn};
use std::sync::Arc;
use std::time::Duration;

use crate::actors::graph_state_actor::GraphStateActor;
use crate::actors::{ClientCoordinatorActor, GPUManagerActor, PhysicsOrchestratorActor};
use crate::app_state::DegradedReason;
// Removed unused import - we don't use graph_messages types for handlers
use crate::actors::messages as msgs;
// Removed graph_messages::GetGraphData import - not used
use crate::errors::{ActorError, VisionClawError};
use visionclaw_domain::models::graph::GraphData;

// ---------------------------------------------------------------------------
// Auto-clustering cadence and parameters
//
// The graph layout is force-directed, so the manual "run clustering" button was
// the only thing populating node_analytics (cluster_id / community_id). Without
// it the V3 wire ships cluster_id == 0 for every node and the client falls back
// to spatial-grid hulls. These constants drive a self-firing community pass so
// real community structure flows automatically. Louvain runs on graph topology
// (edges), not positions, so it only needs the graph uploaded to the GPU — the
// initial delay just covers GPU init, not layout convergence. A pass runs
// Leiden with these parameters, or repeats the last community run somebody chose.
// ---------------------------------------------------------------------------
const AUTO_CLUSTER_INITIAL_DELAY: Duration = Duration::from_secs(8);
const AUTO_CLUSTER_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const AUTO_CLUSTER_COUNT: u32 = 8;
const AUTO_CLUSTER_MAX_ITERATIONS: u32 = 100;
const AUTO_CLUSTER_CONVERGENCE: f32 = 0.001;
const AUTO_CLUSTER_RESOLUTION: f32 = 1.0;
const AUTO_CLUSTER_MIN_SIZE: u32 = 3;

/// Tries at grouping a freshly loaded graph, and the wait between them. The GPU may still be
/// starting, or its card busy, when the first one runs.
const GROUP_ON_LOAD_ATTEMPTS: u32 = 5;
const GROUP_ON_LOAD_RETRY: Duration = Duration::from_secs(15);

/// Whether a loaded graph is grouped once without anyone asking (ADR-2244). On unless
/// `VISIONCLAW_AUTO_COMMUNITY_ENABLED` says no. The repeating pass is a separate opt-in.
fn groups_on_load(enabled_raw: Option<&str>) -> bool {
    AutoTriggerCadence::resolve(
        enabled_raw,
        None,
        None,
        AUTO_CLUSTER_INITIAL_DELAY,
        AUTO_CLUSTER_REFRESH_INTERVAL,
    )
    .enabled
}

/// Whether a failed grouping of a loaded graph is worth another try after `attempt` of them.
fn retry_group_on_load(attempt: u32, error: &str) -> bool {
    attempt < GROUP_ON_LOAD_ATTEMPTS
        && !error.starts_with(crate::actors::gpu::clustering_actor::NO_CLEAR_COMMUNITIES)
}

/// A graph has been loaded and handed to the GPU: group it once.
#[derive(Message)]
#[rtype(result = "()")]
struct GroupLoadedGraph;

// ADR-031 D5 — full topology auto-trigger.
//
// The same gap that left cluster_id/community_id at 0 (no manual button press)
// also leaves centrality@48 and anomaly@40 at 0: PageRank and anomaly detection
// only ran on explicit HTTP calls. This drives a self-firing pass for every
// per-node analytics channel that the V3 wire broadcasts, so the continuous
// visual feed carries real values without any operator action.
//
// Each algorithm is independently gated and paced. Defaults match the Louvain
// cadence (one pass ~8 s after GPU init, then a bounded refresh interval) and
// are overridable per algorithm via env vars so an operator can retune or
// disable any channel without a rebuild — this is the "manifest-configurable"
// surface for the auto-trigger loop:
//
//   VISIONCLAW_AUTO_<ALGO>_ENABLED        = "0" | "false" to disable
//   VISIONCLAW_AUTO_<ALGO>_INTERVAL_SECS  = u64 refresh cadence (0 disables refresh)
//   VISIONCLAW_AUTO_<ALGO>_INITIAL_SECS   = u64 startup delay
//
// where <ALGO> ∈ { COMMUNITY, PAGERANK, ANOMALY, COMPONENTS }.
//
// All four run on graph topology (edges), not positions, so they are fully
// decoupled from the force-directed layout — they need only the graph uploaded
// to the GPU. Connected components has no per-node wire slot; its periodic pass
// keeps the fragmentation-stats cache warm for the analytics API.
const AUTO_PAGERANK_INITIAL_DELAY: Duration = Duration::from_secs(8);
const AUTO_PAGERANK_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const AUTO_ANOMALY_INITIAL_DELAY: Duration = Duration::from_secs(8);
const AUTO_ANOMALY_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const AUTO_ANOMALY_K_NEIGHBORS: i32 = 20;
// The neighbourhood this pass has always searched: the LOF kernel used to receive the threshold
// as its radius.
const AUTO_ANOMALY_RADIUS: f32 = 1.5;
const AUTO_ANOMALY_LOF_THRESHOLD: f32 = 1.5;
const AUTO_COMPONENTS_INITIAL_DELAY: Duration = Duration::from_secs(8);
const AUTO_COMPONENTS_REFRESH_INTERVAL: Duration = Duration::from_secs(120);
const AUTO_COMPONENTS_MAX_ITERATIONS: u32 = 100;

/// One auto-trigger channel's resolved cadence (after env overrides).
#[derive(Debug, Clone, Copy)]
struct AutoTriggerCadence {
    enabled: bool,
    initial_delay: Duration,
    refresh_interval: Option<Duration>,
}

impl AutoTriggerCadence {
    /// Resolve from env, falling back to the compiled defaults. `algo` is the
    /// uppercase token in `VISIONCLAW_AUTO_<algo>_*`.
    fn from_env(algo: &str, default_initial: Duration, default_refresh: Duration) -> Self {
        Self::resolve(
            std::env::var(format!("VISIONCLAW_AUTO_{algo}_ENABLED"))
                .ok()
                .as_deref(),
            std::env::var(format!("VISIONCLAW_AUTO_{algo}_INITIAL_SECS"))
                .ok()
                .as_deref(),
            std::env::var(format!("VISIONCLAW_AUTO_{algo}_INTERVAL_SECS"))
                .ok()
                .as_deref(),
            default_initial,
            default_refresh,
        )
    }

    /// Pure resolution of the three raw env strings against the defaults.
    /// Split out from `from_env` so the parsing rules are unit-testable without
    /// mutating process-global env (which races under parallel test execution).
    fn resolve(
        enabled_raw: Option<&str>,
        initial_raw: Option<&str>,
        interval_raw: Option<&str>,
        default_initial: Duration,
        default_refresh: Duration,
    ) -> Self {
        let enabled = match enabled_raw {
            Some(v) => !matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "0" | "false" | "off" | "no"
            ),
            None => true,
        };
        let initial_delay = initial_raw
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs)
            .unwrap_or(default_initial);
        let refresh_interval = match interval_raw {
            Some(v) => match v.trim().parse::<u64>() {
                Ok(0) => None,
                Ok(secs) => Some(Duration::from_secs(secs)),
                Err(_) => Some(default_refresh),
            },
            None => Some(default_refresh),
        };
        Self {
            enabled,
            initial_delay,
            refresh_interval,
        }
    }
}

/// Resolved cadence for every auto-trigger channel (computed once at startup).
#[derive(Debug, Clone, Copy)]
struct AutoAnalyticsConfig {
    community: AutoTriggerCadence,
    pagerank: AutoTriggerCadence,
    anomaly: AutoTriggerCadence,
    components: AutoTriggerCadence,
}

impl AutoAnalyticsConfig {
    fn from_env() -> Self {
        // The repeating passes are OPT-IN: a channel runs only when its
        // VISIONCLAW_AUTO_<ALGO>_ENABLED env var is set. They were switched off because the
        // GPU analytics kernels read out of bounds (a node count that disagreed with the
        // CSR, 16014 against 10676) and poisoned the CUDA context physics shares, which
        // stops every later force step.
        //
        // Community detection no longer does: `lifecycle_gpu_tests::
        // community_runs_leave_physics_running_as_the_graph_changes_size` runs clean under
        // memcheck, so a loaded graph is grouped once by default (ADR-2244). PageRank,
        // anomaly and connected components have had no such check at these sizes.
        fn channel(
            algo: &str,
            default_initial: Duration,
            default_refresh: Duration,
        ) -> AutoTriggerCadence {
            let mut cadence = AutoTriggerCadence::from_env(algo, default_initial, default_refresh);
            let explicitly_set = std::env::var(format!("VISIONCLAW_AUTO_{algo}_ENABLED")).is_ok();
            if !explicitly_set {
                cadence.enabled = false;
            }
            cadence
        }
        Self {
            community: channel(
                "COMMUNITY",
                AUTO_CLUSTER_INITIAL_DELAY,
                AUTO_CLUSTER_REFRESH_INTERVAL,
            ),
            pagerank: channel(
                "PAGERANK",
                AUTO_PAGERANK_INITIAL_DELAY,
                AUTO_PAGERANK_REFRESH_INTERVAL,
            ),
            anomaly: channel(
                "ANOMALY",
                AUTO_ANOMALY_INITIAL_DELAY,
                AUTO_ANOMALY_REFRESH_INTERVAL,
            ),
            components: channel(
                "COMPONENTS",
                AUTO_COMPONENTS_INITIAL_DELAY,
                AUTO_COMPONENTS_REFRESH_INTERVAL,
            ),
        }
    }
}

#[cfg(test)]
mod cadence_tests {
    use super::{AutoTriggerCadence, Duration};

    const DI: Duration = Duration::from_secs(8);
    const DR: Duration = Duration::from_secs(60);

    #[test]
    fn defaults_when_env_absent() {
        let c = AutoTriggerCadence::resolve(None, None, None, DI, DR);
        assert!(c.enabled);
        assert_eq!(c.initial_delay, DI);
        assert_eq!(c.refresh_interval, Some(DR));
    }

    #[test]
    fn enabled_flag_falsey_tokens_disable() {
        for tok in ["0", "false", "off", "no", "FALSE", " Off "] {
            let c = AutoTriggerCadence::resolve(Some(tok), None, None, DI, DR);
            assert!(!c.enabled, "{tok:?} must disable");
        }
        for tok in ["1", "true", "on", "yes", "anything"] {
            let c = AutoTriggerCadence::resolve(Some(tok), None, None, DI, DR);
            assert!(c.enabled, "{tok:?} must enable");
        }
    }

    #[test]
    fn a_loaded_graph_is_grouped_unless_switched_off() {
        assert!(super::groups_on_load(None));
        assert!(super::groups_on_load(Some("1")));
        assert!(!super::groups_on_load(Some("false")));
    }

    #[test]
    fn grouping_a_loaded_graph_is_retried_a_few_times_but_not_when_it_found_no_groups() {
        let not_ready = "GPU context not initialized";
        assert!(super::retry_group_on_load(1, not_ready));
        assert!(!super::retry_group_on_load(
            super::GROUP_ON_LOAD_ATTEMPTS,
            not_ready
        ));
        assert!(!super::retry_group_on_load(
            1,
            "No clear communities: modularity 0.1"
        ));
    }

    #[test]
    fn interval_zero_means_one_shot_no_refresh() {
        let c = AutoTriggerCadence::resolve(None, None, Some("0"), DI, DR);
        assert_eq!(
            c.refresh_interval, None,
            "interval 0 disables periodic refresh"
        );
    }

    #[test]
    fn initial_and_interval_override() {
        let c = AutoTriggerCadence::resolve(None, Some("3"), Some("90"), DI, DR);
        assert_eq!(c.initial_delay, Duration::from_secs(3));
        assert_eq!(c.refresh_interval, Some(Duration::from_secs(90)));
    }

    #[test]
    fn garbage_falls_back_to_defaults() {
        let c = AutoTriggerCadence::resolve(None, Some("nope"), Some("bad"), DI, DR);
        assert_eq!(c.initial_delay, DI, "unparsable initial -> default");
        assert_eq!(
            c.refresh_interval,
            Some(DR),
            "unparsable interval -> default refresh"
        );
    }
}

/// How often the supervisor checks that its children are still running.
const HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(30);

pub struct GraphServiceSupervisor {
    // Child actor addresses
    graph_state: Option<Addr<GraphStateActor>>,
    physics: Option<Addr<PhysicsOrchestratorActor>>,
    /// AppState's instance, the one clients register with.
    client: Addr<ClientCoordinatorActor>,

    /// The real-agent `0x23` producer (ADR-2142 amendment 2026-11-01): swarm rosters and
    /// the S5 payment projection go to it; agents are not graph nodes.
    agent_beam: Option<Addr<crate::actors::agent_beam_actor::AgentBeamActor>>,

    // GPU manager address for GPU physics initialization
    gpu_manager: Option<Addr<GPUManagerActor>>,

    // Whether the orchestrator / client coordinator are subscribed to
    // ForceComputeActorReplaced (restart re-wiring).
    fc_subscribed_physics: bool,

    // AppState's gpu_compute_addr — kept in sync when ForceComputeActor is respawned
    app_gpu_compute_addr:
        Option<Arc<tokio::sync::RwLock<Option<Addr<crate::actors::gpu::ForceComputeActor>>>>>,

    // Knowledge graph repository
    kg_repo: Option<Arc<dyn crate::ports::knowledge_graph_repository::KnowledgeGraphRepository>>,

    /// Children already reported as stopped, so each loss is logged once.
    lost: Vec<&'static str>,
    /// Why the server is degraded, shared with `AppState`; `/readyz` reads it.
    degraded: DegradedReason,

    // ADR-031 D5 — auto-trigger "in flight" guards. Each analytics pass is
    // dispatched via `.send()` and the flag is cleared in the response handler,
    // so a slow GPU pass cannot stack overlapping requests (skip-if-running).
    auto_community_in_flight: bool,
    /// The pending grouping of the last loaded graph; a newer load replaces it.
    group_on_load: Option<SpawnHandle>,
    auto_pagerank_in_flight: bool,
    auto_anomaly_in_flight: bool,
    auto_components_in_flight: bool,

    // Live-linkage (graphUpdated) broadcast state. Every topology mutation
    // bumps the revision; a debounce window coalesces mutation bursts (bulk
    // sync, bots edge loops) into a single client notification.
    graph_revision: u64,
    graph_update_notify_pending: bool,
    /// Boot gate shared with `AppState`; handed to the graph state actor.
    readiness: Arc<crate::actors::graph_readiness::GraphReadiness>,
    /// The nodes' numbers; they outlive a restart of the graph state actor.
    numbers: crate::actors::node_numbers::NodeNumbers,
    /// The nodes' analytics, which the graph state actor keeps with their nodes.
    analytics: crate::services::node_analytics::SharedNodeAnalytics,
}

impl GraphServiceSupervisor {
    pub fn new(
        kg_repo: Arc<dyn crate::ports::knowledge_graph_repository::KnowledgeGraphRepository>,
        client: Addr<ClientCoordinatorActor>,
    ) -> Self {
        Self {
            graph_state: None,
            physics: None,
            client,
            gpu_manager: None,
            fc_subscribed_physics: false,
            app_gpu_compute_addr: None,
            agent_beam: None,
            kg_repo: Some(kg_repo),
            lost: Vec::new(),
            degraded: DegradedReason::default(),
            auto_community_in_flight: false,
            group_on_load: None,
            auto_pagerank_in_flight: false,
            auto_anomaly_in_flight: false,
            auto_components_in_flight: false,
            graph_revision: 0,
            graph_update_notify_pending: false,
            readiness: Arc::new(crate::actors::graph_readiness::GraphReadiness::new()),
            numbers: Default::default(),
            analytics: Default::default(),
        }
    }

    /// Share the boot gate owned by `AppState` with the graph state actor.
    pub fn with_readiness(
        mut self,
        readiness: Arc<crate::actors::graph_readiness::GraphReadiness>,
    ) -> Self {
        self.readiness = readiness;
        self
    }

    /// Share the node numbers owned by `AppState` with the graph state actor.
    pub fn with_numbers(mut self, numbers: crate::actors::node_numbers::NodeNumbers) -> Self {
        self.numbers = numbers;
        self
    }

    /// Share the analytics owned by `AppState` with the graph state actor.
    pub fn with_analytics(
        mut self,
        analytics: crate::services::node_analytics::SharedNodeAnalytics,
    ) -> Self {
        self.analytics = analytics;
        self
    }

    /// Share `AppState`'s degraded flag, so the loss of a child reaches `/readyz`.
    pub fn with_degraded_reason(mut self, degraded: DegradedReason) -> Self {
        self.degraded = degraded;
        self
    }

    /// Live linkage: debounced "graph topology changed" broadcast.
    ///
    /// Every mutation of the reasoned graph (runtime add-node/edge, bulk
    /// metadata ingest, full database reload after a GitHub sync) bumps a
    /// monotonic revision and schedules ONE `graphUpdated` JSON text frame
    /// per settle window over the existing ClientCoordinatorActor
    /// broadcast_message fan-out. Clients respond by refetching REST
    /// `/api/graph/data`; their topology hash makes a no-change refetch a
    /// no-op, so over-signalling is cheap while under-signalling (the
    /// pre-existing behaviour: never telling clients at all) left connected
    /// clients blind to every structural change until reconnect.
    fn notify_graph_updated(&mut self, ctx: &mut Context<Self>, reason: &'static str) {
        self.graph_revision += 1;
        // The visibility policy goes out NOW, not after the debounce below: a node that turned
        // private must stop being broadcast to other sessions as soon as the change is known.
        actix::spawn(push_node_type_arrays(
            self.graph_state.clone(),
            self.client.clone(),
        ));
        if self.graph_update_notify_pending {
            return;
        }
        self.graph_update_notify_pending = true;
        ctx.run_later(Duration::from_millis(500), move |act, _ctx| {
            act.graph_update_notify_pending = false;
            let payload = format!(
                "{{\"type\":\"graphUpdated\",\"revision\":{},\"reason\":\"{}\"}}",
                act.graph_revision, reason
            );
            act.client.do_send(msgs::BroadcastMessage {
                message: payload,
                audience: msgs::BroadcastAudience::Everyone,
            });
            info!(
                "GraphServiceSupervisor: broadcast graphUpdated rev={} reason={}",
                act.graph_revision, reason
            );
        });
    }

    /// Subscribe the physics orchestrator to ForceComputeActor replacements, so a
    /// supervisor restart re-sends the graph to the new actor at once.
    fn wire_force_compute_subscribers(&mut self) {
        let Some(gpu_manager) = self.gpu_manager.clone() else {
            return;
        };
        if let (false, Some(physics)) = (self.fc_subscribed_physics, &self.physics) {
            gpu_manager.do_send(msgs::SubscribeForceComputeReplaced {
                recipient: physics.clone().recipient(),
            });
            self.fc_subscribed_physics = true;
        }
    }

    /// Fan one step's positions out: to the graph state (REST polling) and to the client
    /// coordinator (the per-client stream).
    fn publish_positions(&self, msg: msgs::UpdateNodePositions) {
        use crate::utils::socket_flow_messages::BinaryNodeDataClient;
        self.client.do_send(msgs::PublishPositions {
            positions: msg
                .positions
                .iter()
                .map(|(id, d)| BinaryNodeDataClient {
                    node_id: *id,
                    x: d.x,
                    y: d.y,
                    z: d.z,
                    vx: d.vx,
                    vy: d.vy,
                    vz: d.vz,
                })
                .collect(),
        });
        if let Some(ref graph_state_addr) = self.graph_state {
            graph_state_addr.do_send(msg);
        }
    }

    fn start_children(&mut self, ctx: &mut Context<Self>) {
        match self.kg_repo {
            Some(ref kg_repo) => {
                self.graph_state = Some(
                    GraphStateActor::new(kg_repo.clone())
                        .with_readiness(self.readiness.clone())
                        .with_numbers(self.numbers.clone())
                        .with_analytics(self.analytics.clone())
                        .start(),
                );
            }
            None => error!("Cannot start GraphStateActor without kg_repo"),
        }
        let params = crate::models::simulation_params::SimulationParams::default();
        self.physics = Some(
            PhysicsOrchestratorActor::new(params, None, None)
                .with_graph_service(ctx.address())
                .start(),
        );

        // The coordinator needs the graph's node classification for the class-flag bits and the
        // visibility policy that gates every position chunk.
        actix::spawn(push_node_type_arrays(
            self.graph_state.clone(),
            self.client.clone(),
        ));

        ctx.run_interval(HEALTH_CHECK_INTERVAL, |act, _ctx| act.check_children());
        info!("GraphServiceSupervisor: children started");
    }

    /// Report each child whose mailbox has closed: the actor stopped or panicked, and every
    /// message to it is lost.
    fn check_children(&mut self) {
        let children = [
            (
                "GraphStateActor",
                self.graph_state.as_ref().is_some_and(Addr::connected),
            ),
            (
                "PhysicsOrchestratorActor",
                self.physics.as_ref().is_some_and(Addr::connected),
            ),
            ("ClientCoordinatorActor", self.client.connected()),
        ];
        for (name, running) in children {
            if running || self.lost.contains(&name) {
                continue;
            }
            self.lost.push(name);
            error!("{name} has stopped; the server needs a restart");
            self.degraded.add(format!("{name} has stopped"));
        }
    }
}

impl GraphServiceSupervisor {
    /// Fire a community-detection pass on the GPU-resident graph.
    ///
    /// The side effect we want is the ClusteringActor writing community labels
    /// into the shared node_analytics map (community_id slot @44), which the V3
    /// binary protocol then streams to clients. Routed through the GPU manager
    /// exactly like the manual /api/analytics/clustering/run path. Skip-if-running:
    /// a pass already in flight is not re-dispatched, so a slow GPU does not stack
    /// overlapping work. No-op (debug log) until the GPU manager is available.
    fn trigger_community_pass(&mut self, ctx: &mut Context<Self>) {
        self.community_pass(ctx, None);
    }

    /// Group a freshly loaded graph after `delay`, replacing any grouping still waiting.
    fn schedule_group_on_load(&mut self, ctx: &mut Context<Self>, delay: Duration, attempt: u32) {
        if let Some(waiting) = self.group_on_load.take() {
            ctx.cancel_future(waiting);
        }
        self.group_on_load = Some(ctx.run_later(delay, move |act, ctx| {
            act.group_on_load = None;
            act.community_pass(ctx, Some(attempt));
        }));
    }

    /// One pass. `on_load` is the attempt number when it groups a freshly loaded graph, which
    /// is tried again if the GPU was not ready; the repeating pass has its own next turn.
    fn community_pass(&mut self, ctx: &mut Context<Self>, on_load: Option<u32>) {
        if self.auto_community_in_flight {
            debug!("Auto-community: previous pass still running, skipping");
            if let Some(attempt) = on_load {
                // The running pass may have started on the previous graph.
                self.schedule_group_on_load(ctx, GROUP_ON_LOAD_RETRY, attempt);
            }
            return;
        }
        let Some(gpu_manager) = self.gpu_manager.clone() else {
            debug!("Auto-community: GPU manager not ready, skipping this pass");
            if let Some(attempt) = on_load.filter(|&a| retry_group_on_load(a, "")) {
                self.schedule_group_on_load(ctx, GROUP_ON_LOAD_RETRY, attempt + 1);
            }
            return;
        };
        self.auto_community_in_flight = true;
        let fut = gpu_manager.send(msgs::PerformGPUClustering {
            // The panel's default method; the clustering actor repeats the last chosen one.
            method: "leiden".to_string(),
            params: crate::handlers::api_handler::analytics::ClusteringParams {
                num_clusters: Some(AUTO_CLUSTER_COUNT),
                max_iterations: Some(AUTO_CLUSTER_MAX_ITERATIONS),
                convergence_threshold: Some(AUTO_CLUSTER_CONVERGENCE),
                resolution: Some(AUTO_CLUSTER_RESOLUTION),
                min_cluster_size: Some(AUTO_CLUSTER_MIN_SIZE),
                similarity: Some("cosine".to_string()),
                tolerance: Some(0.001),
                sigma: Some(1.0),
                min_modularity_gain: Some(0.01),
                eps: None,
                min_samples: None,
                distance_threshold: None,
                linkage: None,
                random_state: None,
                damping: None,
                preference: None,
                seed: None,
            },
            task_id: format!("auto-community_{}", chrono::Utc::now().timestamp_millis()),
            automatic: true,
        });
        ctx.spawn(fut.into_actor(self).map(move |res, act, ctx| {
            act.auto_community_in_flight = false;
            let error = match res {
                Ok(Ok(clusters)) => {
                    info!("Auto-community: {} groups", clusters.len());
                    return;
                }
                Ok(Err(e)) => e,
                Err(e) => format!("GPU manager mailbox error: {e}"),
            };
            warn!("Auto-community: {error}");
            // A newer load that is already waiting covers this one.
            if let (Some(attempt), None) = (on_load, act.group_on_load) {
                if retry_group_on_load(attempt, &error) {
                    act.schedule_group_on_load(ctx, GROUP_ON_LOAD_RETRY, attempt + 1);
                }
            }
        }));
        debug!("Auto-community: dispatched a community pass to the GPU manager");
    }

    /// Fire a PageRank pass; PageRankActor writes centrality@48 into the shared
    /// node_analytics map (ADR-031 D3 single writer). Skip-if-running guarded.
    fn trigger_pagerank(&mut self, ctx: &mut Context<Self>) {
        if self.auto_pagerank_in_flight {
            debug!("Auto-pagerank: previous pass still running, skipping");
            return;
        }
        let Some(gpu_manager) = self.gpu_manager.clone() else {
            debug!("Auto-pagerank: GPU manager not ready, skipping this pass");
            return;
        };
        self.auto_pagerank_in_flight = true;
        // params: None -> PageRankParams::default() (damping 0.85, 100 iters, normalize).
        let fut = gpu_manager.send(msgs::ComputePageRank { params: None });
        ctx.spawn(fut.into_actor(self).map(|res, act, _ctx| {
            act.auto_pagerank_in_flight = false;
            match res {
                Ok(Ok(r)) => debug!(
                    "Auto-pagerank: converged={} in {} iters",
                    r.converged, r.iterations
                ),
                Ok(Err(e)) => warn!("Auto-pagerank: pass failed: {}", e),
                Err(e) => warn!("Auto-pagerank: GPU manager mailbox error: {}", e),
            }
        }));
        debug!("Auto-pagerank: dispatched PageRank pass to GPU manager");
    }

    /// Fire a LOF anomaly pass; AnomalyDetectionActor writes anomaly@40 into the
    /// shared node_analytics map (ADR-031 single writer). Skip-if-running guarded.
    fn trigger_anomaly_detection(&mut self, ctx: &mut Context<Self>) {
        if self.auto_anomaly_in_flight {
            debug!("Auto-anomaly: previous pass still running, skipping");
            return;
        }
        let Some(gpu_manager) = self.gpu_manager.clone() else {
            debug!("Auto-anomaly: GPU manager not ready, skipping this pass");
            return;
        };
        self.auto_anomaly_in_flight = true;
        let fut = gpu_manager.send(msgs::RunAnomalyDetection {
            params: msgs::AnomalyParams {
                method: msgs::AnomalyMethod::LocalOutlierFactor,
                k_neighbors: AUTO_ANOMALY_K_NEIGHBORS,
                radius: Some(AUTO_ANOMALY_RADIUS),
                feature_data: None,
                threshold: AUTO_ANOMALY_LOF_THRESHOLD,
            },
        });
        ctx.spawn(fut.into_actor(self).map(|res, act, _ctx| {
            act.auto_anomaly_in_flight = false;
            match res {
                Ok(Ok(_)) => debug!("Auto-anomaly: LOF pass complete"),
                Ok(Err(e)) => warn!("Auto-anomaly: pass failed: {}", e),
                Err(e) => warn!("Auto-anomaly: GPU manager mailbox error: {}", e),
            }
        }));
        debug!("Auto-anomaly: dispatched LOF pass to GPU manager");
    }

    /// Fire a connected-components pass. No per-node wire slot — this keeps the
    /// fragmentation-stats cache warm for the analytics API. Skip-if-running guarded.
    fn trigger_connected_components(&mut self, ctx: &mut Context<Self>) {
        if self.auto_components_in_flight {
            debug!("Auto-components: previous pass still running, skipping");
            return;
        }
        let Some(gpu_manager) = self.gpu_manager.clone() else {
            debug!("Auto-components: GPU manager not ready, skipping this pass");
            return;
        };
        self.auto_components_in_flight = true;
        let fut = gpu_manager.send(
            crate::actors::gpu::connected_components_actor::ComputeConnectedComponents {
                max_iterations: Some(AUTO_COMPONENTS_MAX_ITERATIONS),
                convergence_threshold: None,
            },
        );
        ctx.spawn(fut.into_actor(self).map(|res, act, _ctx| {
            act.auto_components_in_flight = false;
            match res {
                Ok(Ok(r)) => debug!(
                    "Auto-components: {} components (largest {})",
                    r.num_components, r.largest_component_size
                ),
                Ok(Err(e)) => warn!("Auto-components: pass failed: {}", e),
                Err(e) => warn!("Auto-components: GPU manager mailbox error: {}", e),
            }
        }));
        debug!("Auto-components: dispatched connected-components pass to GPU manager");
    }

    /// Schedule one auto-trigger channel (initial pass + bounded refresh) per its
    /// resolved cadence. A disabled channel logs and is skipped entirely.
    fn schedule_auto_trigger(
        ctx: &mut Context<Self>,
        name: &'static str,
        cadence: AutoTriggerCadence,
        trigger: fn(&mut Self, &mut Context<Self>),
    ) {
        if !cadence.enabled {
            info!("Auto-analytics: '{}' channel disabled by config", name);
            return;
        }
        ctx.run_later(cadence.initial_delay, trigger);
        if let Some(interval) = cadence.refresh_interval {
            ctx.run_interval(interval, trigger);
        }
    }
}

impl Actor for GraphServiceSupervisor {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("GraphServiceSupervisor started");
        self.start_children(ctx);

        // ADR-031 D5 — auto-trigger every per-node analytics channel so the V3
        // wire ships real community_id / centrality / anomaly values without a
        // manual button press. One pass shortly after startup (GPU upload settled),
        // then a bounded refresh so values track nodes added/removed at runtime.
        // Each channel's cadence is resolved from env (manifest-configurable) and
        // is skip-if-running guarded. All run on topology, decoupled from physics.
        let auto_cfg = AutoAnalyticsConfig::from_env();
        info!("Auto-analytics: resolved cadence config {:?}", auto_cfg);
        Self::schedule_auto_trigger(
            ctx,
            "community",
            auto_cfg.community,
            Self::trigger_community_pass,
        );
        Self::schedule_auto_trigger(ctx, "pagerank", auto_cfg.pagerank, Self::trigger_pagerank);
        Self::schedule_auto_trigger(
            ctx,
            "anomaly",
            auto_cfg.anomaly,
            Self::trigger_anomaly_detection,
        );
        Self::schedule_auto_trigger(
            ctx,
            "components",
            auto_cfg.components,
            Self::trigger_connected_components,
        );

        // Periodic GPU address refresh: if ForceComputeActor was respawned by
        // PhysicsSupervisor, re-query the address and forward to PhysicsOrchestratorActor
        // AND update AppState's gpu_compute_addr so HTTP handlers also get the fresh address.
        ctx.run_interval(Duration::from_secs(10), |act, ctx| {
            if let Some(ref gpu_manager) = act.gpu_manager {
                let gpu_manager_clone = gpu_manager.clone();
                let physics_clone = act.physics.clone();
                let app_gpu_addr_clone = act.app_gpu_compute_addr.clone();
                ctx.spawn(
                    async move {
                        match gpu_manager_clone.send(msgs::GetForceComputeActor).await {
                            Ok(Ok(force_compute_addr)) if force_compute_addr.connected() => {
                                // Update PhysicsOrchestratorActor
                                if let Some(physics) = physics_clone {
                                    physics.do_send(msgs::StoreGPUComputeAddress {
                                        addr: Some(force_compute_addr.clone()),
                                    });
                                }
                                // Update AppState's gpu_compute_addr
                                if let Some(app_addr) = app_gpu_addr_clone {
                                    let mut guard = app_addr.write().await;
                                    *guard = Some(force_compute_addr);
                                }
                            }
                            _ => {} // GPU not ready yet, will retry next interval
                        }
                    }
                    .into_actor(act),
                );
            }
        });
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        info!("GraphServiceSupervisor stopped");
    }
}

// ============================================================================
// KEY MESSAGE HANDLERS - Bridge to existing GraphServiceActor functionality
// ============================================================================

/// Handler for GetGraphData - delegates to GraphStateActor
impl Handler<msgs::GetGraphData> for GraphServiceSupervisor {
    type Result = ResponseFuture<Result<Arc<GraphData>, String>>;

    fn handle(&mut self, msg: msgs::GetGraphData, _ctx: &mut Self::Context) -> Self::Result {
        if let Some(ref graph_state_addr) = self.graph_state {
            let addr = graph_state_addr.clone();
            Box::pin(async move {
                addr.send(msg).await.unwrap_or_else(|e| {
                    error!("Failed to forward GetGraphData to GraphStateActor: {}", e);
                    Ok(Arc::new(GraphData::default()))
                })
            })
        } else {
            Box::pin(async { Ok(Arc::new(GraphData::default())) })
        }
    }
}

/// Handler for ReloadGraphFromDatabase - tells GraphStateActor to reload from Oxigraph,
/// then forwards the fresh data to PhysicsOrchestratorActor.
///
/// Previously this handler only read stale cached data from GraphStateActor without
/// triggering an actual reload, causing "0 links" when the actor loaded before
/// a sync had filled Oxigraph.
/// Live-linkage signal: ask the supervisor to run its debounced
/// `graphUpdated` client broadcast. Used internally by async handlers
/// (ReloadGraphFromDatabase) that cannot reach `self` from inside their
/// future, and externally by REST handlers whose writes change the reasoned
/// graph outside the supervisor's own mailbox (e.g. ontology axiom writes).
#[derive(Message)]
#[rtype(result = "()")]
pub struct NotifyGraphUpdated {
    pub reason: &'static str,
}

impl Handler<NotifyGraphUpdated> for GraphServiceSupervisor {
    type Result = ();

    fn handle(&mut self, msg: NotifyGraphUpdated, ctx: &mut Self::Context) -> Self::Result {
        self.notify_graph_updated(ctx, msg.reason);
    }
}

/// Hand the graph's node classification (knowledge / agent / ontology class, individual,
/// property) to the client coordinator so every position broadcast can set the class flag
/// bits in the node ids.
///
/// Nothing used to send `UpdateNodeTypeArrays`, so the coordinator's arrays stayed empty and
/// the steady-state V5 frames carried NO class flags: clients typed nodes correctly on the
/// per-connection initial sync (which pulls the arrays itself), then lost agent/knowledge
/// typing on the first live frame. Measured on the live stream before this fix:
/// initial V3 frame flag bits {1,16}, every V5 frame {0}.
async fn push_node_type_arrays(
    graph_state: Option<Addr<GraphStateActor>>,
    client: Addr<ClientCoordinatorActor>,
) {
    let Some(graph_state) = graph_state else {
        return;
    };
    match graph_state.send(msgs::GetNodeTypeArrays).await {
        Ok(arrays) => client.do_send(msgs::UpdateNodeTypeArrays { arrays }),
        Err(e) => warn!(
            "GraphServiceSupervisor: could not read node type arrays: {}",
            e
        ),
    }
}

impl Handler<msgs::ReloadGraphFromDatabase> for GraphServiceSupervisor {
    type Result = ResponseFuture<Result<(), String>>;

    fn handle(
        &mut self,
        _msg: msgs::ReloadGraphFromDatabase,
        ctx: &mut Self::Context,
    ) -> Self::Result {
        info!("GraphServiceSupervisor: ReloadGraphFromDatabase received");

        let graph_state_addr = self.graph_state.clone();
        let physics_addr = self.physics.clone();
        let _gpu_manager_addr = self.gpu_manager.clone();
        // Live linkage: notify clients AFTER the reload completes (a full
        // GitHub-sync reload can take minutes; signalling up-front would make
        // clients refetch the pre-reload graph and then miss the real change).
        let self_addr = ctx.address();

        Box::pin(async move {
            if let Some(graph_state) = graph_state_addr {
                // Step 1: Tell GraphStateActor to reload its data from Oxigraph.
                // This replaces the old approach of just reading stale cached data.
                debug!(
                    "GraphServiceSupervisor: Sending ReloadGraphFromDatabase to GraphStateActor"
                );
                match graph_state.send(msgs::ReloadGraphFromDatabase).await {
                    Ok(Ok(())) => {
                        info!("GraphServiceSupervisor: GraphStateActor reloaded successfully");
                    }
                    Ok(Err(e)) => {
                        error!(
                            "GraphServiceSupervisor: GraphStateActor reload failed: {}",
                            e
                        );
                        return Err(e);
                    }
                    Err(e) => {
                        error!("GraphServiceSupervisor: Mailbox error during reload: {}", e);
                        return Err(format!("Mailbox error: {}", e));
                    }
                }

                // Step 2: Now read the freshly-loaded data from GraphStateActor
                match graph_state.send(msgs::GetGraphData).await {
                    Ok(Ok(graph_data)) => {
                        info!(
                            "GraphServiceSupervisor: Got fresh graph data with {} nodes, {} edges",
                            graph_data.nodes.len(),
                            graph_data.edges.len()
                        );

                        // Forward to PhysicsOrchestratorActor if available
                        if let Some(ref physics) = physics_addr {
                            use crate::actors::physics_orchestrator_actor::UpdateGraphData;
                            physics.do_send(UpdateGraphData {
                                graph_data: graph_data.clone(),
                            });
                            debug!("GraphServiceSupervisor: Forwarded graph data to PhysicsOrchestratorActor for GPU initialization");

                            // Auto-start physics simulation after graph data is loaded
                            debug!("GraphServiceSupervisor: Auto-starting physics simulation after graph data load");
                            physics.do_send(crate::actors::messages::StartSimulation);
                        } else {
                            warn!("GraphServiceSupervisor: PhysicsOrchestratorActor not available to receive graph data");
                        }

                        // NOTE: Do NOT send UpdateGPUGraphData to GPUManagerActor here.
                        // ForceComputeActor already handles graph upload via InitializeGPU.
                        // Sending to both actors causes concurrent CUDA access on the same
                        // SharedGPUContext, which panics the ForceComputeActor and poisons
                        // the GPU mutex. The single-path through PhysicsOrchestratorActor →
                        // ForceComputeActor is the correct (and sole) graph upload path.

                        // Live linkage: the reasoned graph just changed shape —
                        // tell connected clients to refetch topology.
                        self_addr.do_send(NotifyGraphUpdated {
                            reason: "database_reload",
                        });
                        self_addr.do_send(GroupLoadedGraph);

                        Ok(())
                    }
                    Ok(Err(e)) => {
                        error!(
                            "GraphServiceSupervisor: Failed to get graph data after reload: {}",
                            e
                        );
                        Err(e)
                    }
                    Err(e) => {
                        error!(
                            "GraphServiceSupervisor: Mailbox error getting graph data: {}",
                            e
                        );
                        Err(format!("Mailbox error: {}", e))
                    }
                }
            } else {
                Err("GraphStateActor not initialized".to_string())
            }
        })
    }
}

impl Handler<GroupLoadedGraph> for GraphServiceSupervisor {
    type Result = ();

    fn handle(&mut self, _: GroupLoadedGraph, ctx: &mut Self::Context) {
        let enabled = std::env::var("VISIONCLAW_AUTO_COMMUNITY_ENABLED").ok();
        if groups_on_load(enabled.as_deref()) {
            self.schedule_group_on_load(ctx, AUTO_CLUSTER_INITIAL_DELAY, 1);
        }
    }
}

/// Handler for ComputeShortestPaths - delegates to GraphStateActor
impl Handler<msgs::ComputeShortestPaths> for GraphServiceSupervisor {
    type Result =
        ResponseFuture<Result<crate::ports::gpu_semantic_analyzer::PathfindingResult, String>>;

    fn handle(
        &mut self,
        msg: msgs::ComputeShortestPaths,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        if let Some(ref graph_state_addr) = self.graph_state {
            let addr = graph_state_addr.clone();
            Box::pin(async move {
                addr.send(msg).await.unwrap_or_else(|e| {
                    error!(
                        "Failed to forward ComputeShortestPaths to GraphStateActor: {}",
                        e
                    );
                    Err(format!("Message forwarding failed: {}", e))
                })
            })
        } else {
            Box::pin(async { Err("GraphStateActor not initialized".to_string()) })
        }
    }
}

impl Handler<msgs::UpdateGraphData> for GraphServiceSupervisor {
    type Result = ResponseActFuture<Self, Result<(), String>>;

    fn handle(&mut self, msg: msgs::UpdateGraphData, ctx: &mut Self::Context) -> Self::Result {
        // Live linkage: full topology replacement — signal connected clients, once the new graph
        // is in place: the notification reads each client's streamed node set from it.
        let self_addr = ctx.address();
        if let Some(ref graph_state_addr) = self.graph_state {
            let addr = graph_state_addr.clone();
            Box::pin(
                async move {
                    let result = addr.send(msg).await.unwrap_or_else(|e| {
                        error!(
                            "Failed to forward UpdateGraphData to GraphStateActor: {}",
                            e
                        );
                        Err(format!("Message forwarding failed: {}", e))
                    });
                    self_addr.do_send(NotifyGraphUpdated {
                        reason: "graph_data_replaced",
                    });
                    result
                }
                .into_actor(self),
            )
        } else {
            warn!("UpdateGraphData: GraphStateActor not initialized");
            Box::pin(actix::fut::ready(Err(
                "GraphStateActor not initialized".to_string()
            )))
        }
    }
}

impl Handler<msgs::AddNodesFromMetadata> for GraphServiceSupervisor {
    type Result = ResponseFuture<Result<(), String>>;

    fn handle(&mut self, msg: msgs::AddNodesFromMetadata, ctx: &mut Self::Context) -> Self::Result {
        // Live linkage: bulk node ingest — signal connected clients once the nodes are in.
        let self_addr = ctx.address();
        if let Some(ref graph_state_addr) = self.graph_state {
            let addr = graph_state_addr.clone();
            Box::pin(async move {
                let result = addr.send(msg).await.unwrap_or_else(|e| {
                    error!(
                        "Failed to forward AddNodesFromMetadata to GraphStateActor: {}",
                        e
                    );
                    Err(format!("Message forwarding failed: {}", e))
                });
                self_addr.do_send(NotifyGraphUpdated {
                    reason: "nodes_added",
                });
                result
            })
        } else {
            Box::pin(async { Err("GraphStateActor not initialized".to_string()) })
        }
    }
}

// Removed UpdateNodePosition handler from graph_messages - GraphServiceActor doesn't implement it

// Additional commonly used messages
impl Handler<msgs::StartSimulation> for GraphServiceSupervisor {
    type Result = ResponseActFuture<Self, Result<(), String>>;

    fn handle(&mut self, _msg: msgs::StartSimulation, _ctx: &mut Self::Context) -> Self::Result {
        if let Some(ref physics) = self.physics {
            debug!("Forwarding StartSimulation to PhysicsOrchestratorActor");
            physics.do_send(msgs::StartSimulation);
            Box::pin(actix::fut::ready(Ok(())))
        } else {
            warn!("StartSimulation: PhysicsOrchestratorActor not available");
            Box::pin(actix::fut::ready(Err(
                "Physics actor not initialized".to_string()
            )))
        }
    }
}

impl Handler<msgs::SimulationStep> for GraphServiceSupervisor {
    type Result = ResponseActFuture<Self, Result<(), String>>;

    fn handle(&mut self, msg: msgs::SimulationStep, _ctx: &mut Self::Context) -> Self::Result {
        if let Some(ref physics_addr) = self.physics {
            let addr = physics_addr.clone();
            Box::pin(
                async move {
                    addr.send(msg).await.unwrap_or_else(|e| {
                        error!(
                            "Failed to forward SimulationStep to PhysicsOrchestratorActor: {}",
                            e
                        );
                        Err(format!("Message forwarding failed: {}", e))
                    })
                }
                .into_actor(self),
            )
        } else {
            warn!("SimulationStep: PhysicsOrchestratorActor not initialized");
            Box::pin(actix::fut::ready(Err(
                "Physics actor not initialized".to_string()
            )))
        }
    }
}

impl Handler<msgs::GetBotsGraphData> for GraphServiceSupervisor {
    type Result = ResponseActFuture<
        Self,
        Result<std::sync::Arc<visionclaw_domain::models::graph::GraphData>, String>,
    >;

    /// The `/bots/data` roster view, from the real-agent producer (ADR-2142 amendment).
    fn handle(&mut self, msg: msgs::GetBotsGraphData, _ctx: &mut Self::Context) -> Self::Result {
        let Some(addr) = self.agent_beam.clone() else {
            warn!("GetBotsGraphData: AgentBeamActor not registered");
            return Box::pin(actix::fut::ready(Err(
                "AgentBeamActor not registered".to_string()
            )));
        };
        Box::pin(
            async move {
                addr.send(msg)
                    .await
                    .map_err(|e| format!("Message forwarding failed: {}", e))?
            }
            .into_actor(self),
        )
    }
}

impl Handler<msgs::UpdateSimulationParams> for GraphServiceSupervisor {
    type Result = ResponseActFuture<Self, Result<(), String>>;

    fn handle(
        &mut self,
        msg: msgs::UpdateSimulationParams,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        if let Some(ref physics_addr) = self.physics {
            let addr = physics_addr.clone();
            Box::pin(
                async move {
                    addr.send(msg).await.unwrap_or_else(|e| {
                        error!("Failed to forward UpdateSimulationParams to PhysicsOrchestratorActor: {}", e);
                        Err(format!("Message forwarding failed: {}", e))
                    })
                }
                .into_actor(self),
            )
        } else {
            warn!("UpdateSimulationParams: PhysicsOrchestratorActor not initialized");
            Box::pin(actix::fut::ready(Err(
                "Physics actor not initialized".to_string()
            )))
        }
    }
}

impl Handler<msgs::ForceResumePhysics> for GraphServiceSupervisor {
    type Result = ResponseActFuture<Self, Result<(), VisionClawError>>;

    fn handle(&mut self, msg: msgs::ForceResumePhysics, _ctx: &mut Self::Context) -> Self::Result {
        if let Some(ref physics_addr) = self.physics {
            let addr = physics_addr.clone();
            Box::pin(
                async move {
                    addr.send(msg).await.unwrap_or_else(|e| {
                        error!(
                            "Failed to forward ForceResumePhysics to PhysicsOrchestratorActor: {}",
                            e
                        );
                        Err(VisionClawError::Actor(ActorError::ActorNotAvailable(
                            format!("ForceResumePhysics forwarding failed: {}", e),
                        )))
                    })
                }
                .into_actor(self),
            )
        } else {
            warn!("ForceResumePhysics: PhysicsOrchestratorActor not initialized");
            Box::pin(actix::fut::ready(Err(VisionClawError::Actor(
                ActorError::ActorNotAvailable("Physics".to_string()),
            ))))
        }
    }
}

impl Handler<msgs::InitializeGPUConnection> for GraphServiceSupervisor {
    type Result = ();

    fn handle(
        &mut self,
        msg: msgs::InitializeGPUConnection,
        ctx: &mut Self::Context,
    ) -> Self::Result {
        info!("GraphServiceSupervisor: Initializing GPU connection");

        // Store GPU manager address
        if let Some(ref gpu_manager) = msg.gpu_manager {
            self.gpu_manager = Some(gpu_manager.clone());
            info!("GraphServiceSupervisor: GPU manager address stored");
            self.wire_force_compute_subscribers();
            let client_for_types = self.client.clone();

            // Get ForceComputeActor from GPUManagerActor and forward to PhysicsOrchestratorActor
            let physics_addr = self.physics.clone();
            let gpu_manager_clone = gpu_manager.clone();
            let gpu_manager_for_init = gpu_manager.clone();
            let graph_state_addr = self.graph_state.clone();
            let self_addr = ctx.address();

            ctx.spawn(
                async move {
                    // Query GPUManagerActor for ForceComputeActor address
                    info!("GraphServiceSupervisor: Querying GPUManagerActor for ForceComputeActor");
                    match gpu_manager_clone.send(msgs::GetForceComputeActor).await {
                        Ok(Ok(force_compute_addr)) => {
                            info!("GraphServiceSupervisor: Got ForceComputeActor address from GPUManagerActor");

                            // Forward to PhysicsOrchestratorActor
                            if let Some(physics) = physics_addr {
                                physics.do_send(msgs::StoreGPUComputeAddress {
                                    addr: Some(force_compute_addr),
                                });
                                info!("GraphServiceSupervisor: ForceComputeActor address sent to PhysicsOrchestratorActor");
                            } else {
                                warn!("GraphServiceSupervisor: PhysicsOrchestratorActor not available");
                            }
                        }
                        Ok(Err(e)) => {
                            warn!("GraphServiceSupervisor: Failed to get ForceComputeActor: {}", e);
                        }
                        Err(e) => {
                            error!("GraphServiceSupervisor: GPUManagerActor communication error: {}", e);
                        }
                    }

                    // The graph is loaded by now: give the coordinator its classification.
                    push_node_type_arrays(graph_state_addr.clone(), client_for_types).await;

                    // Also send InitializeGPU to GPUManagerActor to create SharedGPUContext
                    // First, get graph data from GraphStateActor
                    if let Some(graph_state) = graph_state_addr {
                        info!("GraphServiceSupervisor: Fetching graph data for GPU initialization");
                        match graph_state.send(msgs::GetGraphData).await {
                            Ok(Ok(graph_data)) => {
                                info!("GraphServiceSupervisor: Sending InitializeGPU to GPUManagerActor with {} nodes",
                                    graph_data.nodes.len());

                                // Send InitializeGPU to GPUManagerActor
                                // ServiceGraphData is the same type as GraphData, so we can use it directly
                                match gpu_manager_for_init.send(msgs::InitializeGPU {
                                    graph: graph_data,
                                    graph_service_addr: Some(self_addr.clone()),
                                    physics_orchestrator_addr: None,
                                    gpu_manager_addr: Some(gpu_manager_for_init.clone()),
                                    correlation_id: None,
                                }).await {
                                    Ok(Ok(())) => {
                                        info!("GraphServiceSupervisor: GPUManagerActor GPU initialization successful");
                                    }
                                    Ok(Err(e)) => {
                                        error!("GraphServiceSupervisor: GPUManagerActor GPU initialization failed: {}", e);
                                    }
                                    Err(e) => {
                                        error!("GraphServiceSupervisor: GPUManagerActor communication error: {}", e);
                                    }
                                }
                            }
                            Ok(Err(e)) => {
                                warn!("GraphServiceSupervisor: Failed to get graph data for GPU init: {}", e);
                            }
                            Err(e) => {
                                error!("GraphServiceSupervisor: GraphStateActor communication error: {}", e);
                            }
                        }
                    } else {
                        warn!("GraphServiceSupervisor: GraphStateActor not available for GPU initialization");
                    }
                }
                .into_actor(self)
            );
        } else {
            warn!("GraphServiceSupervisor: No GPU manager provided in InitializeGPUConnection");
        }
    }
}

/// Handler for SetAppGpuComputeAddr - stores AppState's gpu_compute_addr Arc
/// so the 10s periodic refresh can keep it in sync with respawned ForceComputeActors.
impl Handler<msgs::SetAppGpuComputeAddr> for GraphServiceSupervisor {
    type Result = ();

    fn handle(
        &mut self,
        msg: msgs::SetAppGpuComputeAddr,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        info!("GraphServiceSupervisor: AppState gpu_compute_addr registered for periodic refresh");
        self.app_gpu_compute_addr = Some(msg.addr);
    }
}

/// Register the real-agent producer (AppState starts it before the supervisor).
#[derive(Message)]
#[rtype(result = "()")]
pub struct SetAgentBeamAddr {
    pub addr: Addr<crate::actors::agent_beam_actor::AgentBeamActor>,
}

impl Handler<SetAgentBeamAddr> for GraphServiceSupervisor {
    type Result = ();

    fn handle(&mut self, msg: SetAgentBeamAddr, _ctx: &mut Self::Context) -> Self::Result {
        self.agent_beam = Some(msg.addr);
    }
}

/// Handler for UpdateBotsGraph: a swarm roster goes to the real-agent producer, which
/// turns it into `0x23` presence and state frames (ADR-2142 amendment). Agents are not
/// graph nodes, so the graph, physics and topology are untouched.
impl Handler<msgs::UpdateBotsGraph> for GraphServiceSupervisor {
    type Result = ();

    fn handle(&mut self, msg: msgs::UpdateBotsGraph, _ctx: &mut Self::Context) -> Self::Result {
        match self.agent_beam {
            Some(ref addr) => addr.do_send(msg),
            None => warn!("Cannot forward UpdateBotsGraph: AgentBeamActor not registered"),
        }
    }
}

/// Handler for UpdateChainPayments (S5): the payment projection rides the roster view.
impl Handler<msgs::UpdateChainPayments> for GraphServiceSupervisor {
    type Result = ();

    fn handle(&mut self, msg: msgs::UpdateChainPayments, _ctx: &mut Self::Context) -> Self::Result {
        match self.agent_beam {
            Some(ref addr) => addr.do_send(msg),
            None => warn!("Cannot forward UpdateChainPayments: AgentBeamActor not registered"),
        }
    }
}

/// Handler for UpdateNodePositions: the physics' full display-position set for this step. It
/// goes to the GraphStateActor (so polling-based position delivery returns GPU positions) and,
/// as one `PublishPositions`, to the client coordinator, which streams each client its next chunk
/// (ADR-2141).
impl Handler<msgs::UpdateNodePositions> for GraphServiceSupervisor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: msgs::UpdateNodePositions, _ctx: &mut Self::Context) -> Self::Result {
        self.publish_positions(msg);
        Ok(())
    }
}
/// Forward NodeInteractionMessage to PhysicsOrchestratorActor for drag resume/pause handling.
impl Handler<msgs::NodeInteractionMessage> for GraphServiceSupervisor {
    type Result = Result<(), crate::errors::VisionClawError>;

    fn handle(
        &mut self,
        msg: msgs::NodeInteractionMessage,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        if let Some(ref physics_addr) = self.physics {
            debug!(
                "Forwarding NodeInteractionMessage ({:?}) to PhysicsOrchestratorActor",
                msg.interaction_type
            );
            physics_addr.do_send(msg);
            Ok(())
        } else {
            debug!(
                "Cannot forward NodeInteractionMessage: PhysicsOrchestratorActor not initialized"
            );
            Err(crate::errors::VisionClawError::Generic {
                message: "PhysicsOrchestratorActor not initialized".to_string(),
                source: None,
            })
        }
    }
}

/// A connection is gone: the orchestrator must stop counting its holds.
impl Handler<msgs::ReleaseHolder> for GraphServiceSupervisor {
    type Result = ();

    fn handle(&mut self, msg: msgs::ReleaseHolder, _ctx: &mut Self::Context) {
        // No orchestrator, no holds: a new one starts with none.
        if let Some(physics_addr) = &self.physics {
            physics_addr.do_send(msg);
        }
    }
}

// Handler to get GraphStateActor from supervisor
impl Handler<msgs::GetGraphStateActor> for GraphServiceSupervisor {
    type Result = Option<Addr<GraphStateActor>>;

    fn handle(&mut self, _msg: msgs::GetGraphStateActor, _ctx: &mut Self::Context) -> Self::Result {
        self.graph_state.clone()
    }
}

// Handler to get PhysicsOrchestratorActor from supervisor (used for CQRS physics handler registration)
impl Handler<msgs::GetPhysicsOrchestratorActor> for GraphServiceSupervisor {
    type Result = Result<Addr<PhysicsOrchestratorActor>, String>;

    fn handle(
        &mut self,
        _msg: msgs::GetPhysicsOrchestratorActor,
        _ctx: &mut Self::Context,
    ) -> Self::Result {
        self.physics
            .clone()
            .ok_or_else(|| "PhysicsOrchestratorActor not available".to_string())
    }
}

/// Handler for GetNodeTypeArrays - forwards to GraphStateActor for binary protocol flag classification
impl Handler<msgs::GetNodeTypeArrays> for GraphServiceSupervisor {
    type Result = ResponseFuture<msgs::NodeTypeArrays>;

    fn handle(&mut self, msg: msgs::GetNodeTypeArrays, _ctx: &mut Self::Context) -> Self::Result {
        if let Some(ref graph_state_addr) = self.graph_state {
            let addr = graph_state_addr.clone();
            Box::pin(async move {
                addr.send(msg).await.unwrap_or_else(|e| {
                    error!(
                        "Failed to forward GetNodeTypeArrays to GraphStateActor: {}",
                        e
                    );
                    msgs::NodeTypeArrays::default()
                })
            })
        } else {
            Box::pin(async { msgs::NodeTypeArrays::default() })
        }
    }
}

/// Handler for GetNodeIdMapping - forwards to GraphStateActor for wire ID remapping
impl Handler<msgs::GetNodeIdMapping> for GraphServiceSupervisor {
    type Result = ResponseFuture<msgs::NodeIdMapping>;

    fn handle(&mut self, msg: msgs::GetNodeIdMapping, _ctx: &mut Self::Context) -> Self::Result {
        if let Some(ref graph_state_addr) = self.graph_state {
            let addr = graph_state_addr.clone();
            Box::pin(async move {
                addr.send(msg).await.unwrap_or_else(|e| {
                    error!(
                        "Failed to forward GetNodeIdMapping to GraphStateActor: {}",
                        e
                    );
                    msgs::NodeIdMapping::default()
                })
            })
        } else {
            Box::pin(async { msgs::NodeIdMapping::default() })
        }
    }
}

/// Handler for AddEdge - delegates to GraphStateActor (used by mock agent injection)
impl Handler<msgs::AddEdge> for GraphServiceSupervisor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: msgs::AddEdge, ctx: &mut Self::Context) -> Self::Result {
        if let Some(ref graph_state_addr) = self.graph_state {
            debug!("Forwarding AddEdge to GraphStateActor");
            graph_state_addr.do_send(msg);
            // Live linkage: runtime edge insert — signal connected clients.
            // The debounce coalesces the bots-visualization tight AddEdge
            // loops into one notification per settle window.
            self.notify_graph_updated(ctx, "edge_added");
            Ok(())
        } else {
            warn!("Cannot forward AddEdge: GraphStateActor not initialized");
            Err("GraphStateActor not initialized".to_string())
        }
    }
}

#[cfg(test)]
mod child_health_tests {
    use super::*;
    use crate::adapters::OxigraphGraphRepository;

    fn repo() -> Arc<OxigraphGraphRepository> {
        let store = oxigraph::store::Store::new().expect("in-memory store");
        Arc::new(OxigraphGraphRepository::from_store(Arc::new(store)))
    }

    #[actix_rt::test]
    async fn a_stopped_child_is_reported_once_and_degrades_readiness() {
        tokio::time::pause();
        // A coordinator that stops after the first health tick has passed.
        let client = ClientCoordinatorActor::create(|ctx| {
            ctx.run_later(HEALTH_CHECK_INTERVAL + Duration::from_secs(5), |_, ctx| {
                ctx.stop()
            });
            ClientCoordinatorActor::new()
        });
        let degraded = DegradedReason::default();
        let _supervisor = GraphServiceSupervisor::new(repo(), client.clone())
            .with_degraded_reason(degraded.clone())
            .start();

        tokio::time::sleep(HEALTH_CHECK_INTERVAL + Duration::from_secs(1)).await;
        assert!(client.connected());
        assert_eq!(degraded.get(), None, "nothing is wrong yet");

        tokio::time::sleep(HEALTH_CHECK_INTERVAL * 3).await;
        assert!(!client.connected());
        assert_eq!(
            degraded.get().as_deref(),
            Some("ClientCoordinatorActor has stopped"),
            "named once, however many ticks pass"
        );
    }

    /// A drag's release can be lost when its socket closes right behind it. The connection's end
    /// clears every hold it had, and nobody else's.
    #[actix_rt::test]
    async fn a_connection_that_ends_leaves_no_hold_behind() {
        let client = ClientCoordinatorActor::new().start();
        let supervisor = GraphServiceSupervisor::new(repo(), client).start();
        let physics = supervisor
            .send(msgs::GetPhysicsOrchestratorActor)
            .await
            .unwrap()
            .unwrap();
        for (node_id, holder) in [(7, 1), (8, 1), (7, 2)] {
            let grab = msgs::NodeInteractionMessage {
                node_id,
                holder,
                interaction_type: msgs::NodeInteractionType::Dragged,
                position: None,
            };
            supervisor.send(grab).await.unwrap().unwrap();
        }
        let holds = || physics.send(crate::actors::physics_orchestrator_actor::ProbeHolds);
        assert_eq!(holds().await.unwrap(), 3);
        supervisor
            .send(msgs::ReleaseHolder { holder: 1 })
            .await
            .unwrap();
        assert_eq!(
            holds().await.unwrap(),
            1,
            "the other person still holds one"
        );
    }

    /// A connected client: keeps the text frames it is sent.
    struct Session(Arc<std::sync::Mutex<Vec<String>>>);
    impl Actor for Session {
        type Context = Context<Self>;
    }
    impl Handler<msgs::SendToClientText> for Session {
        type Result = ();
        fn handle(&mut self, m: msgs::SendToClientText, _: &mut Self::Context) {
            self.0.lock().unwrap().push(m.0);
        }
    }
    impl Handler<msgs::SendToClientBinary> for Session {
        type Result = ();
        fn handle(&mut self, _: msgs::SendToClientBinary, _: &mut Self::Context) {}
    }
    impl Handler<msgs::SendInitialGraphLoad> for Session {
        type Result = ();
        fn handle(&mut self, _: msgs::SendInitialGraphLoad, _: &mut Self::Context) {}
    }
    impl Handler<msgs::CloseClientSession> for Session {
        type Result = ();
        fn handle(&mut self, _: msgs::CloseClientSession, _: &mut Self::Context) {}
    }

    #[actix_rt::test]
    async fn a_graph_change_reaches_a_client_of_the_coordinator_passed_in() {
        tokio::time::pause();
        let client = ClientCoordinatorActor::new().start();
        let frames = Arc::new(std::sync::Mutex::new(Vec::new()));
        let session = Session(frames.clone()).start();
        client
            .send(msgs::RegisterClient {
                recipients: msgs::ClientRecipients::new(
                    session.clone().recipient(),
                    session.clone().recipient(),
                    session.clone().recipient(),
                    session.recipient(),
                ),
            })
            .await
            .unwrap()
            .unwrap();
        let supervisor = GraphServiceSupervisor::new(repo(), client).start();
        supervisor
            .send(NotifyGraphUpdated { reason: "test" })
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        let frames = frames.lock().unwrap();
        assert!(
            frames.iter().any(|f| f.contains("graphUpdated")),
            "{frames:?}"
        );
    }

    /// The numbers the ontology mapper reads are the ones the graph actor gives: the supervisor
    /// has to hand its own to the actor it starts.
    #[actix_rt::test]
    async fn the_graph_actor_numbers_into_the_supervisors_table() {
        use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;
        let repo = repo();
        let mut page = visionclaw_domain::models::node::Node::new_with_id("a".into(), None);
        page.id = 20;
        repo.batch_add_nodes(vec![page]).await.unwrap();
        let numbers = crate::actors::node_numbers::NodeNumbers::default();
        let client = ClientCoordinatorActor::new().start();
        let supervisor = GraphServiceSupervisor::new(repo, client)
            .with_numbers(numbers.clone())
            .start();
        supervisor
            .send(msgs::ReloadGraphFromDatabase)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(numbers.current().get(&20), Some(&0));
    }

    /// The analytics table the server shares has to reach the actor the supervisor starts.
    #[actix_rt::test]
    async fn the_graph_actor_renumbers_the_supervisors_analytics() {
        use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;
        let repo = repo();
        for id in [20, 30, 40] {
            let mut page =
                visionclaw_domain::models::node::Node::new_with_id(format!("n{id}"), None);
            page.id = id;
            repo.batch_add_nodes(vec![page]).await.unwrap();
        }
        let analytics = crate::services::node_analytics::SharedNodeAnalytics::default();
        let client = ClientCoordinatorActor::new().start();
        let supervisor = GraphServiceSupervisor::new(repo.clone(), client)
            .with_analytics(analytics.clone())
            .start();
        let reload = || supervisor.send(msgs::ReloadGraphFromDatabase);
        reload().await.unwrap().unwrap();
        repo.batch_remove_nodes(vec![30]).await.unwrap();
        reload().await.unwrap().unwrap();
        assert!(analytics.read().unwrap().is_numbered(1));
    }
}
