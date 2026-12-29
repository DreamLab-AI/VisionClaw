//! Physics configuration types — domain representation.
//!
//! Mirrors `src/config/physics.rs` without specta/validator dependencies.
//! Canonical constants are inlined rather than imported from the monolith.

use serde::{Deserialize, Serialize};
use specta::Type;
use validator::Validate;

use super::layout::LayoutMode;
use super::semantic_config::SemanticForces;
use crate::weighting::{RepulsionMode, WeightingMode, WEIGHT_MAX_DEFAULT, WEIGHT_MIN_DEFAULT};

/// Canonical maximum velocity (from `src/config/mod.rs`).
pub const CANONICAL_MAX_VELOCITY: f32 = 200.0;

/// Canonical maximum force (from `src/config/mod.rs`).
pub const CANONICAL_MAX_FORCE: f32 = 50.0;

/// Most nodes in one position chunk (`PhysicsSettings::stream_chunk_nodes`).
///
/// Each client is sent chunks of the nodes that changed since it last acknowledged (ADR-2141); a
/// new client's initial sync is simply every node as "changed", in chunks. 2,500 nodes is ~130 KB:
/// small enough that a chunk lands in one round trip on any link, large enough that the ~9.5k-node
/// corpus graph syncs in four.
pub const DEFAULT_STREAM_CHUNK_NODES: u32 = 2500;

fn default_stream_chunk_nodes() -> u32 {
    DEFAULT_STREAM_CHUNK_NODES
}

/// Display-space distance below which a node counts as unchanged for a client
/// (`PhysicsSettings::stream_move_threshold`). Measured on the live ~9.5k-node graph with an
/// acknowledging client (per-node update interval, p50 / p95): threshold 0.25 gave 318 / 1017 ms
/// (nodes arrive in visible 0.25-unit steps while the layout moves), 0.05 gave 81 / 204 ms at
/// ~4.7 MB/s per client, 0.01 gave 69 / 80 ms at ~7 MB/s. 0.05 is the middle: ~12 updates a second
/// per moving node without paying for sub-pixel changes. Slow drift still accumulates against the
/// acknowledged position, so nothing is lost at any setting.
pub const DEFAULT_STREAM_MOVE_THRESHOLD: f32 = 0.05;

fn default_stream_move_threshold() -> f32 {
    DEFAULT_STREAM_MOVE_THRESHOLD
}

/// How long a chunk may go unacknowledged before it is rebuilt and sent again
/// (`PhysicsSettings::stream_ack_timeout_ms`). A client or frame that vanished costs this much
/// delay once; an acknowledging client never waits for it.
pub const DEFAULT_STREAM_ACK_TIMEOUT_MS: u32 = 500;

fn default_stream_ack_timeout_ms() -> u32 {
    DEFAULT_STREAM_ACK_TIMEOUT_MS
}

fn default_auto_balance_interval() -> u32 {
    500
}

fn default_lin_log_mode() -> bool {
    true
}

fn default_scaling_ratio() -> f32 {
    0.1
}

fn default_adaptive_speed() -> bool {
    true
}

fn default_global_speed() -> f32 {
    1.0
}

fn default_spring_pop_scale() -> f32 {
    1.0
}

/// Load-side reading of `layoutMode` (ADR-2140): a value that is not a known mode is logged and
/// replaced by the default, so one bad field never costs the whole stored physics document. The
/// write side is strict: `merge_physics_patch` refuses an unknown mode with a 400 before this
/// runs. Both vocabularies are read, the serde name and the quality-gate strings.
fn lenient_layout_mode<'de, D>(d: D) -> Result<LayoutMode, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = serde_json::Value::deserialize(d)?;
    match raw.as_str().and_then(LayoutMode::parse) {
        Some(mode) => Ok(mode),
        None => {
            log::warn!(
                "stored physics.layoutMode {raw} is not a known layout mode; using forceDirected"
            );
            Ok(LayoutMode::default())
        }
    }
}

fn default_sssp_alpha() -> f32 {
    1.5
}

/// Default for `ssspEnabled`, the SSSP-driven spring rest-length adjustment: **off** (rework
/// stage S1a, 2026-11-10). SSSP reads the same CSR `edge_weights` the springs use as stiffness
/// as its path length, so a stiffer relation counts as a longer path and gets a longer rest
/// length. The adjustment stays off by default until path length and spring stiffness are
/// separate buffers (stage S3). A stored `true` is still honoured; in LinLog mode the term has
/// no effect, because LinLog attraction has no rest length.
pub const SSSP_SPRING_ADJUST_DEFAULT: bool = false;

fn default_sssp_enabled() -> bool {
    SSSP_SPRING_ADJUST_DEFAULT
}

fn default_constraint_ramp_frames() -> u32 {
    60
}

fn default_constraint_max_force_per_node() -> f32 {
    50.0
}

/// Default for `ontologyConstraintsEnabled`: on, which is what every deployment did before the
/// switch existed (the reasoner-derived constraints were always applied).
pub const ONTOLOGY_CONSTRAINTS_ENABLED_DEFAULT: bool = true;

/// Default for `ontologyConstraintStrength`: 0.6, the strength the constraint actor applied
/// before the value was stored. Full mapper weight (1.0) collapses the mostly attractive
/// constraint set into one dense blob; 0.6 keeps the semantic structure visible.
pub const ONTOLOGY_CONSTRAINT_STRENGTH_DEFAULT: f32 = 0.6;

fn default_ontology_constraints_enabled() -> bool {
    ONTOLOGY_CONSTRAINTS_ENABLED_DEFAULT
}

fn default_ontology_constraint_strength() -> f32 {
    ONTOLOGY_CONSTRAINT_STRENGTH_DEFAULT
}

/// Default for `hierarchyAffinity`: 0, off. The layout then uses each edge's stored weight
/// unchanged (ADR-2204 D5, opt-in ontology mode).
pub const HIERARCHY_AFFINITY_DEFAULT: f32 = 0.0;

fn default_hierarchy_affinity() -> f32 {
    HIERARCHY_AFFINITY_DEFAULT
}

/// Default `repulsionMode`: uniform, what the live engine runs after a restart (ADR-2204 D4).
fn default_repulsion_mode() -> RepulsionMode {
    RepulsionMode::Uniform
}

/// Default `weightingMode`: legacy, the layout then uses each edge's stored weight (ADR-2204 D3).
fn default_weighting_mode() -> WeightingMode {
    WeightingMode::Legacy
}

/// Default `hubDamping` (`α`): 0, off (ADR-2204 D3; enabled only on measured evidence).
pub const HUB_DAMPING_DEFAULT: f32 = 0.0;

fn default_hub_damping() -> f32 {
    HUB_DAMPING_DEFAULT
}

fn default_weight_min() -> f32 {
    WEIGHT_MIN_DEFAULT
}

fn default_weight_max() -> f32 {
    WEIGHT_MAX_DEFAULT
}

fn default_bounds_size() -> f32 {
    1600.0
}

/// Default Z-scale factor: 1.0 = no compression (fully 3D). See the field doc
/// on `PhysicsSettings::axis_compression_z` for the semantic-flip note.
fn default_dag_bias_k() -> f32 {
    0.0
}
fn default_dag_level_distance() -> f32 {
    60.0
}
fn default_plane_bias_k() -> f32 {
    0.0
}
fn default_plane_spacing() -> f32 {
    60.0
}
fn default_layer_bias_k() -> f32 {
    0.0
}
fn default_repulsion_same_domain() -> f32 {
    0.1
}
fn default_repulsion_cross_domain() -> f32 {
    3.0
}
fn default_repulsion_one_without_domain() -> f32 {
    0.72
}
fn default_repulsion_both_without_domain() -> f32 {
    1.44
}
fn default_layer_spacing() -> f32 {
    60.0
}
fn default_alignment_strength() -> f32 {
    0.0
}
fn default_axis_compression_z() -> f32 {
    1.0
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, Type, Validate)]
#[serde(rename_all = "camelCase")]
pub struct AutoPauseConfig {
    /// Read by nothing, kept because stored documents have it: `pause_on_equilibrium` decides.
    #[serde(alias = "enabled")]
    pub enabled: bool,
    #[validate(range(min = 0.0, max = 10.0))]
    /// No node may get away faster than this, measured over the frames below: trembling on the spot
    /// does not count. The mean energy alone hides one node that is still on its way in a large graph.
    #[serde(alias = "equilibrium_velocity_threshold")]
    pub equilibrium_velocity_threshold: f32,
    #[validate(range(min = 1, max = 300))]
    #[serde(alias = "equilibrium_check_frames")]
    pub equilibrium_check_frames: u32,
    #[validate(range(min = 0.0, max = 1.0))]
    #[serde(alias = "equilibrium_energy_threshold")]
    pub equilibrium_energy_threshold: f32,
    /// Stop calculating a layout that has settled, until something changes (both panels' "Rest when
    /// settled").
    #[serde(alias = "pause_on_equilibrium")]
    pub pause_on_equilibrium: bool,
    /// Read by nothing, kept because stored documents have it: taking hold of a node always starts
    /// a resting layout.
    #[serde(alias = "resume_on_interaction")]
    pub resume_on_interaction: bool,
}

impl AutoPauseConfig {
    /// The settings the physics engine ships with, also for a stored document without any. The
    /// derived `Default` (all zero/false) would be a layout that never counts as still.
    pub fn recommended() -> Self {
        Self {
            enabled: true,
            // Measured with 5,000 notes: the graph as a whole creeps at up to 0.8 for an hour, a
            // node just let go starts near 9 (ADR-2169 item 16).
            equilibrium_velocity_threshold: 1.0,
            equilibrium_check_frames: 30,
            equilibrium_energy_threshold: 0.01,
            pause_on_equilibrium: true,
            resume_on_interaction: true,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, Type, Validate)]
#[serde(rename_all = "camelCase")]
pub struct AutoBalanceConfig {
    #[serde(alias = "stability_variance_threshold")]
    pub stability_variance_threshold: f32,
    #[serde(alias = "stability_frame_count")]
    pub stability_frame_count: u32,
    #[serde(alias = "clustering_distance_threshold")]
    pub clustering_distance_threshold: f32,
    #[serde(alias = "clustering_hysteresis_buffer")]
    pub clustering_hysteresis_buffer: f32,
    #[serde(alias = "bouncing_node_percentage")]
    pub bouncing_node_percentage: f32,
    #[serde(alias = "boundary_min_distance")]
    pub boundary_min_distance: f32,
    #[serde(alias = "boundary_max_distance")]
    pub boundary_max_distance: f32,
    #[serde(alias = "extreme_distance_threshold")]
    pub extreme_distance_threshold: f32,
    #[serde(alias = "explosion_distance_threshold")]
    pub explosion_distance_threshold: f32,
    #[serde(alias = "spreading_distance_threshold")]
    pub spreading_distance_threshold: f32,
    #[serde(alias = "spreading_hysteresis_buffer")]
    pub spreading_hysteresis_buffer: f32,
    #[serde(alias = "oscillation_detection_frames")]
    pub oscillation_detection_frames: usize,
    #[serde(alias = "oscillation_change_threshold")]
    pub oscillation_change_threshold: f32,
    #[serde(alias = "min_oscillation_changes")]
    pub min_oscillation_changes: usize,

    #[serde(alias = "parameter_adjustment_rate")]
    pub parameter_adjustment_rate: f32,
    #[serde(alias = "max_adjustment_factor")]
    pub max_adjustment_factor: f32,
    #[serde(alias = "min_adjustment_factor")]
    pub min_adjustment_factor: f32,
    #[serde(alias = "adjustment_cooldown_ms")]
    pub adjustment_cooldown_ms: u64,
    #[serde(alias = "state_change_cooldown_ms")]
    pub state_change_cooldown_ms: u64,
    #[serde(alias = "parameter_dampening_factor")]
    pub parameter_dampening_factor: f32,
    #[serde(alias = "hysteresis_delay_frames")]
    pub hysteresis_delay_frames: u32,

    #[serde(alias = "grid_cell_size_min")]
    pub grid_cell_size_min: f32,
    #[serde(alias = "grid_cell_size_max")]
    pub grid_cell_size_max: f32,
    #[serde(alias = "repulsion_cutoff_min")]
    pub repulsion_cutoff_min: f32,
    #[serde(alias = "repulsion_cutoff_max")]
    pub repulsion_cutoff_max: f32,
    #[serde(alias = "repulsion_softening_min")]
    pub repulsion_softening_min: f32,
    #[serde(alias = "repulsion_softening_max")]
    pub repulsion_softening_max: f32,
    #[serde(alias = "center_gravity_min")]
    pub center_gravity_min: f32,
    #[serde(alias = "center_gravity_max")]
    pub center_gravity_max: f32,

    #[serde(alias = "spatial_hash_efficiency_threshold")]
    pub spatial_hash_efficiency_threshold: f32,
    #[serde(alias = "cluster_density_threshold")]
    pub cluster_density_threshold: f32,
    #[serde(alias = "numerical_instability_threshold")]
    pub numerical_instability_threshold: f32,
}

impl AutoBalanceConfig {
    /// The tuned auto-balance settings the physics engine ships with. Distinct
    /// from the derived `Default` (all zero/false), which serde uses for an
    /// absent field.
    pub fn recommended() -> Self {
        Self {
            stability_variance_threshold: 100.0,
            stability_frame_count: 180,
            clustering_distance_threshold: 20.0,
            clustering_hysteresis_buffer: 5.0,
            bouncing_node_percentage: 0.33,
            boundary_min_distance: 90.0,
            boundary_max_distance: 110.0,
            extreme_distance_threshold: 1000.0,
            explosion_distance_threshold: 10000.0,
            spreading_distance_threshold: 500.0,
            spreading_hysteresis_buffer: 50.0,
            oscillation_detection_frames: 20,
            oscillation_change_threshold: 10.0,
            min_oscillation_changes: 8,

            parameter_adjustment_rate: 0.1,
            max_adjustment_factor: 0.2,
            min_adjustment_factor: -0.2,
            adjustment_cooldown_ms: 2000,
            state_change_cooldown_ms: 1000,
            parameter_dampening_factor: 0.05,
            hysteresis_delay_frames: 30,

            grid_cell_size_min: 1.0,
            grid_cell_size_max: 50.0,
            repulsion_cutoff_min: 5.0,
            repulsion_cutoff_max: 200.0,
            repulsion_softening_min: 1e-6,
            repulsion_softening_max: 1.0,
            center_gravity_min: 0.0,
            center_gravity_max: 0.1,

            spatial_hash_efficiency_threshold: 0.3,
            cluster_density_threshold: 50.0,
            numerical_instability_threshold: 1e-3,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Type, Validate)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsSettings {
    #[serde(default, alias = "auto_balance")]
    pub auto_balance: bool,
    #[serde(
        default = "default_auto_balance_interval",
        alias = "auto_balance_interval_ms"
    )]
    pub auto_balance_interval_ms: u32,
    #[serde(default, alias = "auto_balance_config")]
    #[validate(nested)]
    pub auto_balance_config: AutoBalanceConfig,
    #[serde(default = "AutoPauseConfig::recommended", alias = "auto_pause")]
    #[validate(nested)]
    pub auto_pause: AutoPauseConfig,
    #[serde(default = "default_bounds_size", alias = "bounds_size")]
    pub bounds_size: f32,
    #[serde(alias = "separation_radius")]
    pub separation_radius: f32,
    #[serde(alias = "damping")]
    pub damping: f32,
    #[serde(alias = "enable_bounds")]
    pub enable_bounds: bool,
    #[serde(alias = "enabled")]
    pub enabled: bool,
    #[serde(alias = "iterations")]
    pub iterations: u32,
    #[serde(alias = "max_velocity")]
    pub max_velocity: f32,
    #[serde(alias = "max_force")]
    pub max_force: f32,
    #[serde(alias = "repel_k")]
    pub repel_k: f32,
    #[serde(alias = "spring_k")]
    pub spring_k: f32,
    #[serde(alias = "boundary_damping")]
    pub boundary_damping: f32,
    #[serde(alias = "dt")]
    pub dt: f32,
    #[serde(alias = "temperature")]
    pub temperature: f32,
    #[serde(alias = "gravity")]
    pub gravity: f32,

    #[serde(alias = "cluster_strength")]
    pub cluster_strength: f32,

    #[serde(alias = "rest_length")]
    pub rest_length: f32,
    #[serde(alias = "repulsion_softening_epsilon")]
    pub repulsion_softening_epsilon: f32,
    #[serde(alias = "center_gravity_k")]
    pub center_gravity_k: f32,
    #[serde(alias = "grid_cell_size")]
    pub grid_cell_size: f32,
    #[serde(alias = "warmup_iterations")]
    pub warmup_iterations: u32,
    #[serde(alias = "cooling_rate")]
    pub cooling_rate: f32,

    /// GPU repulsion distance cutoff (also the spatial-hash neighbour radius).
    #[serde(alias = "max_repulsion_dist")]
    pub max_repulsion_dist: f32,

    /// Strength of SSSP-derived rest-length adjustment on spring forces.
    #[serde(default = "default_sssp_alpha", alias = "sssp_alpha")]
    pub sssp_alpha: f32,

    /// Whether the SSSP-derived spring rest-length adjustment is on. Stored here (ADR-2140
    /// decision 1) so `POST /sssp/toggle` writes the one definition instead of patching the
    /// live parameters. Defaults to [`SSSP_SPRING_ADJUST_DEFAULT`] (off since S1a), including
    /// for documents stored before this field existed.
    #[serde(default = "default_sssp_enabled", alias = "sssp_enabled")]
    pub sssp_enabled: bool,

    /// The active layout mode (ADR-2140 item 1). The one definition: `POST /api/layout/mode`
    /// and `PUT /api/settings/physics` write it, `From<&PhysicsSettings> for SimulationParams`
    /// is the only place it reaches the device. Documents stored before the field existed load
    /// as `forceDirected`, which is what the device ran after a restart. Stored `0` in
    /// `dagBiasK`, `dagLevelDistance`, `layerBiasK`, `layerSpacing`, `centerGravityK`,
    /// `ssspAlpha` and `clusterStrength` means "the active mode's default" and is resolved at
    /// that conversion, never written back.
    #[serde(
        default,
        alias = "layout_mode",
        deserialize_with = "lenient_layout_mode"
    )]
    pub layout_mode: LayoutMode,

    #[serde(
        alias = "constraint_ramp_frames",
        default = "default_constraint_ramp_frames"
    )]
    pub constraint_ramp_frames: u32,
    #[serde(
        alias = "constraint_max_force_per_node",
        default = "default_constraint_max_force_per_node"
    )]
    pub constraint_max_force_per_node: f32,

    /// Whether the reasoner-derived ontology constraints (subClassOf attraction, disjointWith
    /// separation, sameAs colocation) act on the layout (ADR-2192). Off removes them from the
    /// GPU; on re-applies the set the last sync produced, without re-reasoning. Not a
    /// `SimParams` field: it reaches the constraint actor, not the kernel parameters.
    #[serde(
        alias = "ontology_constraints_enabled",
        default = "default_ontology_constraints_enabled"
    )]
    pub ontology_constraints_enabled: bool,
    /// Weight multiplier (0..=1) applied to the reasoner-derived constraints when they are on
    /// (ADR-2192). This is the one stored definition: it replaces the constraint actor's
    /// compiled-in 0.6 and the retired quality-gate `ontologyStrength`.
    #[serde(
        alias = "ontology_constraint_strength",
        default = "default_ontology_constraint_strength"
    )]
    pub ontology_constraint_strength: f32,

    /// Ontology layout mode (ADR-2204 D5): how strongly an asserted `subClassOf` edge pulls its
    /// child toward the parent, scaled by the parent's intrinsic information content so broad
    /// classes pull weakly. `0` is off (the default); bounds `0..=4`. It shapes the per-edge
    /// weights the host uploads, not the kernel parameters, so it is not a `SimParams` field.
    #[serde(alias = "hierarchy_affinity", default = "default_hierarchy_affinity")]
    pub hierarchy_affinity: f32,

    /// Edge weighting (ADR-2204 D3): `legacy` (default) keeps every stored edge and weight;
    /// `evidence` collapses each pair's evidence into one normalised physics edge. Host-side
    /// only: it shapes the weights the host uploads, not the kernel parameters.
    #[serde(alias = "weighting_mode", default = "default_weighting_mode")]
    pub weighting_mode: WeightingMode,
    /// FA2 repulsion weighting (ADR-2204 D4): `uniform` (default) repels every node alike;
    /// `strength` weights by node strength `1 + Σ w`. Host-side only: the weighting/upload path
    /// fills the one device buffer the kernel reads, no analytics pass does.
    #[serde(alias = "repulsion_mode", default = "default_repulsion_mode")]
    pub repulsion_mode: RepulsionMode,
    /// Hub damping exponent `α` of evidence mode, `0..=2`; weights scale by
    /// `(deg_u·deg_v)^(−α/2)`. Default 0 (off).
    #[serde(alias = "hub_damping", default = "default_hub_damping")]
    pub hub_damping: f32,
    /// Lower weight bound of evidence mode, `0.01..=1`. Default 0.25.
    #[serde(alias = "weight_min", default = "default_weight_min")]
    pub weight_min: f32,
    /// Upper weight bound of evidence mode, `1..=100`. Default 4.
    #[serde(alias = "weight_max", default = "default_weight_max")]
    pub weight_max: f32,

    #[serde(alias = "clustering_algorithm")]
    pub clustering_algorithm: String,
    #[serde(alias = "cluster_count")]
    pub cluster_count: u32,
    #[serde(alias = "clustering_resolution")]
    pub clustering_resolution: f32,
    #[serde(alias = "clustering_iterations")]
    pub clustering_iterations: u32,

    /// Continuous Z-axis scale factor applied to node positions in the force
    /// sim. `1.0` = no compression (fully 3D — the default); smaller values
    /// squash the layout toward the X-Y plane, down to a clamp floor of 0.05.
    ///
    /// NOTE — semantic flip vs. the pre-2026-08 field: the old `axis_compression_z`
    /// was a *compression amount* (0 = none, 0.9 = the disliked near-flat default).
    /// It is now a *Z-scale factor* (1.0 = none), so the default is 1.0 and the
    /// desktop slider maps directly to how "tall" the layout is. A stored legacy
    /// blob whose value was the old 0.9 default therefore now reads as a gentle
    /// 0.9 z-scale (near-3D), NOT the old flatten — so no migration heuristic is
    /// needed (see the round-trip test).
    #[serde(default = "default_axis_compression_z", alias = "axis_compression_z")]
    pub axis_compression_z: f32,

    /// Opt-in canonical "facing dual-disc" display layout (default OFF → fully
    /// 3D force layout). When enabled, each graph population is shaped as an
    /// X-Y disc facing the centre of the always-on ADR-2135 triangle, with disc
    /// thinness driven by `axis_compression_z`. Complementary to the continuous
    /// `axis_compression_z`: this bool gates the disc *re-centre*, the float is
    /// the Z-scale applied in both modes.
    #[serde(default, alias = "enable_dual_disc_layout")]
    pub enable_dual_disc_layout: bool,

    /// Top-N node cap for the initial graph load pushed to a new/anon client
    /// (quality-ranked). `0` or absent = the built-in default (3000). The
    /// consumer clamps to a sanity ceiling (100_000) and may be raised to the
    /// full graph via the settings API.
    #[serde(default, alias = "initial_node_limit")]
    pub initial_node_limit: u32,

    /// ForceAtlas2 LinLog mode: log(1+d) attraction per edge.
    #[serde(default = "default_lin_log_mode", alias = "lin_log_mode")]
    pub lin_log_mode: bool,

    /// FA2 repulsion scaling ratio.
    #[serde(default = "default_scaling_ratio", alias = "scaling_ratio")]
    pub scaling_ratio: f32,

    /// FA2 per-node adaptive speed convergence (default true).
    #[serde(default = "default_adaptive_speed", alias = "adaptive_speed")]
    pub adaptive_speed: bool,

    /// DAG radial hierarchy bias strength (PHASE 2). `0` = off (default). When
    /// > 0, ranked nodes are pulled onto concentric shells (radius =
    /// > `rank * dag_level_distance`) around the hierarchy root, giving a radialout
    /// > tree layout over SUBCLASS_OF / namespace hierarchy edges.
    #[serde(default = "default_dag_bias_k", alias = "dag_bias_k")]
    pub dag_bias_k: f32,

    /// World-space radius added per hierarchy level for the DAG radial bias
    /// (default 60). Larger = more spread-out concentric rings.
    #[serde(default = "default_dag_level_distance", alias = "dag_level_distance")]
    pub dag_level_distance: f32,

    /// Stratified-plane bias strength (ADR-141 P2). `0` = off (default). When
    /// > 0, each node is sprung along Z toward its assigned plane (target_z =
    /// > plane_offset * plane_spacing), separating node types into parallel strata.
    #[serde(default = "default_plane_bias_k", alias = "plane_bias_k")]
    pub plane_bias_k: f32,

    /// World-space Z distance per plane offset unit for the stratified-plane bias
    /// (default 60). Larger = more separated strata.
    #[serde(default = "default_plane_spacing", alias = "plane_spacing")]
    pub plane_spacing: f32,

    /// Sugiyama Y-by-rank layer spring strength (ADR-141 P4). `0` = off (default).
    /// When > 0, each ranked node is sprung along Y toward `rank * layer_spacing`,
    /// giving a top-down layered (Sugiyama) layout over the DAG rank.
    #[serde(default = "default_layer_bias_k", alias = "layer_bias_k")]
    pub layer_bias_k: f32,

    /// World-space Y distance per rank for the Sugiyama layer spring (default 60).
    /// Larger = more separated layers.
    #[serde(default = "default_layer_spacing", alias = "layer_spacing")]
    pub layer_spacing: f32,

    /// What `repelK` is multiplied by for a pair of nodes of the same domain (default 0.1). The
    /// four numbers act with LinLog off and are applied as stored (ADR-2272).
    #[serde(
        default = "default_repulsion_same_domain",
        alias = "repulsion_same_domain"
    )]
    pub repulsion_same_domain: f32,
    /// The same for two nodes of different domains (default 3).
    #[serde(
        default = "default_repulsion_cross_domain",
        alias = "repulsion_cross_domain"
    )]
    pub repulsion_cross_domain: f32,
    /// The same when one of the two has no known domain (default 0.72).
    #[serde(
        default = "default_repulsion_one_without_domain",
        alias = "repulsion_one_without_domain"
    )]
    pub repulsion_one_without_domain: f32,
    /// The same when neither has one (default 1.44).
    #[serde(
        default = "default_repulsion_both_without_domain",
        alias = "repulsion_both_without_domain"
    )]
    pub repulsion_both_without_domain: f32,

    /// Alignment constraint strength (ADR-141 P4b). `0` = off (default). Scales the
    /// per-axis pull of live-kernel ALIGNMENT constraints (e.g. sibling-class
    /// alignment emitted by the OWL→constraint mapper).
    #[serde(default = "default_alignment_strength", alias = "alignment_strength")]
    pub alignment_strength: f32,

    /// FA2 base integration speed.
    #[serde(default = "default_global_speed", alias = "global_speed")]
    pub global_speed: f32,

    /// Per-population spring strength multipliers (literal kernel coefficient,
    /// 1.0 == current LinLog identity). These drive the independent
    /// Knowledge/Ontology/Agent spring sliders end-to-end into the GPU spring_scale
    /// buffer; the global `spring_k` stays the Hooke-mode stiffness.
    #[serde(default = "default_spring_pop_scale", alias = "spring_k_knowledge")]
    pub spring_k_knowledge: f32,
    #[serde(default = "default_spring_pop_scale", alias = "spring_k_ontology")]
    pub spring_k_ontology: f32,
    #[serde(default = "default_spring_pop_scale", alias = "spring_k_agent")]
    pub spring_k_agent: f32,

    /// Most nodes in one position chunk, 100-20000 (default [`DEFAULT_STREAM_CHUNK_NODES`]).
    /// Not a simulation parameter: how the server delivers positions to each client (ADR-2141).
    /// Applied live through `ConfigureStream`.
    #[serde(default = "default_stream_chunk_nodes", alias = "stream_chunk_nodes")]
    #[validate(range(min = 100, max = 20000))]
    pub stream_chunk_nodes: u32,
    /// A node is sent again once it is this far (display units) from what the client last
    /// acknowledged, 0-100 (default [`DEFAULT_STREAM_MOVE_THRESHOLD`]); 0 sends any change.
    #[serde(
        default = "default_stream_move_threshold",
        alias = "stream_move_threshold"
    )]
    #[validate(range(min = 0.0, max = 100.0))]
    pub stream_move_threshold: f32,
    /// Milliseconds before an unacknowledged chunk is rebuilt and sent again, 20-10000
    /// (default [`DEFAULT_STREAM_ACK_TIMEOUT_MS`]).
    #[serde(
        default = "default_stream_ack_timeout_ms",
        alias = "stream_ack_timeout_ms"
    )]
    #[validate(range(min = 20, max = 10000))]
    pub stream_ack_timeout_ms: u32,
    /// Every semantic force (DAG, type / physicality / role clustering, collision, attribute
    /// springs, maturity, cross-domain) with its own enable flag. One definition, validated
    /// once, applied as stored.
    #[serde(default)]
    #[validate(nested)]
    pub semantic: SemanticForces,
}

impl Default for PhysicsSettings {
    fn default() -> Self {
        Self {
            auto_balance: false,
            auto_balance_interval_ms: 500,
            auto_balance_config: AutoBalanceConfig::recommended(),
            auto_pause: AutoPauseConfig::recommended(),
            // Canonical compact profile (single source of truth). The YAML
            // visualisation.graphs.knowledge.physics block is NOT applied to the
            // running simulation — boot uses these defaults whenever the sqlite
            // "physics" key is absent (app_state.rs). centerGravityK is the
            // dominant scale control: it sets the equilibrium radius against
            // repelK and reins in disconnected nodes springs can't reach.
            // Measured under the earlier 400u bounds: 90% of nodes within ~45u
            // of their cluster centroid. The soft cube is now 1600u
            // (`bounds_size` below), so a 10k-node graph is not crushed into it.
            bounds_size: 1600.0,
            separation_radius: 2.1155233,
            damping: 0.9,
            enable_bounds: true,
            enabled: true,
            iterations: 50,
            max_velocity: 100.0,
            max_force: 150.0,
            repel_k: 120.0,
            spring_k: 12.0,
            boundary_damping: 0.95,
            dt: 0.016,
            temperature: 0.0,
            gravity: 0.002,
            // Community-cohesion force is opt-in: off by default so a fresh graph
            // opens out under repulsion. The detector auto-runs in the force loop
            // only when the user raises this above 0, so a non-zero
            // default would silently compress every community into its centroid.
            cluster_strength: 0.0,

            rest_length: 50.0,
            repulsion_softening_epsilon: 0.0001,
            center_gravity_k: 0.2,
            grid_cell_size: 50.0,
            warmup_iterations: 100,
            cooling_rate: 0.001,

            max_repulsion_dist: 400.0,
            sssp_alpha: default_sssp_alpha(),
            sssp_enabled: default_sssp_enabled(),
            layout_mode: LayoutMode::default(),

            constraint_ramp_frames: default_constraint_ramp_frames(),
            constraint_max_force_per_node: default_constraint_max_force_per_node(),
            ontology_constraints_enabled: default_ontology_constraints_enabled(),
            ontology_constraint_strength: default_ontology_constraint_strength(),
            hierarchy_affinity: default_hierarchy_affinity(),
            weighting_mode: default_weighting_mode(),
            repulsion_mode: default_repulsion_mode(),
            hub_damping: default_hub_damping(),
            weight_min: default_weight_min(),
            weight_max: default_weight_max(),

            clustering_algorithm: "leiden".to_string(),
            cluster_count: 5,
            clustering_resolution: 1.0,
            clustering_iterations: 50,

            // Dual-disc layout is OFF by default → clients get a natural, fully
            // 3D force layout on each vertex of the ADR-2135 triangle, whose
            // separation is fixed (visionclaw_tri_layout::SEPARATION), not a
            // setting.
            // 1.0 = no Z compression → fully 3D by default (was 0.9, the flatten
            // the user disliked).
            axis_compression_z: default_axis_compression_z(),
            enable_dual_disc_layout: false,
            // 0 = defer to the consumer's built-in default (3000).
            initial_node_limit: 0,
            lin_log_mode: true,
            scaling_ratio: 0.1,
            adaptive_speed: true,
            global_speed: 1.0,
            dag_bias_k: default_dag_bias_k(),
            dag_level_distance: default_dag_level_distance(),
            plane_bias_k: default_plane_bias_k(),
            plane_spacing: default_plane_spacing(),
            layer_bias_k: default_layer_bias_k(),
            layer_spacing: default_layer_spacing(),
            repulsion_same_domain: default_repulsion_same_domain(),
            repulsion_cross_domain: default_repulsion_cross_domain(),
            repulsion_one_without_domain: default_repulsion_one_without_domain(),
            repulsion_both_without_domain: default_repulsion_both_without_domain(),
            alignment_strength: default_alignment_strength(),
            spring_k_knowledge: 1.0,
            spring_k_ontology: 1.0,
            spring_k_agent: 1.0,
            stream_chunk_nodes: DEFAULT_STREAM_CHUNK_NODES,
            stream_move_threshold: DEFAULT_STREAM_MOVE_THRESHOLD,
            stream_ack_timeout_ms: DEFAULT_STREAM_ACK_TIMEOUT_MS,
            semantic: SemanticForces::default(),
        }
    }
}

/// Legacy constraint shape used by the web API.
/// Modern constraint storage lives in `models::constraints::ConstraintData`.
#[derive(Debug, Serialize, Deserialize, Clone, Default, Type, Validate)]
#[serde(rename_all = "camelCase")]
pub struct LegacyConstraintData {
    #[serde(alias = "constraint_type")]
    pub constraint_type: i32,
    #[serde(alias = "strength")]
    pub strength: f32,
    #[serde(alias = "param1")]
    pub param1: f32,
    #[serde(alias = "param2")]
    pub param2: f32,
    #[serde(alias = "node_mask")]
    pub node_mask: i32,
    #[serde(alias = "enabled")]
    pub enabled: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, Type, Validate)]
#[serde(rename_all = "camelCase")]
pub struct ClusteringConfiguration {
    #[serde(alias = "algorithm")]
    pub algorithm: String,
    #[serde(alias = "num_clusters")]
    pub num_clusters: u32,
    #[serde(alias = "resolution")]
    pub resolution: f32,
    #[serde(alias = "iterations")]
    pub iterations: u32,
    #[serde(alias = "export_assignments")]
    pub export_assignments: bool,
    #[serde(alias = "auto_update")]
    pub auto_update: bool,
}

/// Partial physics update payload — every field is `Option<T>` so the API
/// can patch only the keys the client specifies.
#[derive(Debug, Serialize, Deserialize, Clone, Default, Type, Validate)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsUpdate {
    #[serde(alias = "damping")]
    pub damping: Option<f32>,
    #[serde(alias = "spring_k")]
    pub spring_k: Option<f32>,
    #[serde(alias = "repel_k")]
    pub repel_k: Option<f32>,
    #[serde(alias = "iterations")]
    pub iterations: Option<u32>,
    #[serde(alias = "enabled")]
    pub enabled: Option<bool>,
    #[serde(alias = "bounds_size")]
    pub bounds_size: Option<f32>,
    #[serde(alias = "enable_bounds")]
    pub enable_bounds: Option<bool>,
    #[serde(alias = "max_velocity")]
    pub max_velocity: Option<f32>,
    #[serde(alias = "max_force")]
    pub max_force: Option<f32>,
    #[serde(alias = "separation_radius")]
    pub separation_radius: Option<f32>,
    #[serde(alias = "boundary_damping")]
    pub boundary_damping: Option<f32>,
    #[serde(alias = "dt")]
    pub dt: Option<f32>,
    #[serde(alias = "temperature")]
    pub temperature: Option<f32>,
    #[serde(alias = "gravity")]
    pub gravity: Option<f32>,
    #[serde(alias = "cluster_strength")]
    pub cluster_strength: Option<f32>,
    #[serde(alias = "sssp_alpha")]
    pub sssp_alpha: Option<f32>,
    #[serde(alias = "max_repulsion_dist")]
    pub max_repulsion_dist: Option<f32>,
    #[serde(alias = "warmup_iterations")]
    pub warmup_iterations: Option<u32>,
    #[serde(alias = "cooling_rate")]
    pub cooling_rate: Option<f32>,
    #[serde(alias = "clustering_algorithm")]
    pub clustering_algorithm: Option<String>,
    #[serde(alias = "cluster_count")]
    pub cluster_count: Option<u32>,
    #[serde(alias = "clustering_resolution")]
    pub clustering_resolution: Option<f32>,
    #[serde(alias = "clustering_iterations")]
    pub clustering_iterations: Option<u32>,
    #[serde(alias = "repulsion_softening_epsilon")]
    pub repulsion_softening_epsilon: Option<f32>,
    #[serde(alias = "center_gravity_k")]
    pub center_gravity_k: Option<f32>,
    #[serde(alias = "grid_cell_size")]
    pub grid_cell_size: Option<f32>,
    #[serde(alias = "rest_length")]
    pub rest_length: Option<f32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR-2192: the two ontology-constraint keys default to what ran before they were stored
    /// (on, 0.6), round-trip under their camelCase wire names, and a stored row without them
    /// still loads, taking those defaults, so nobody's saved tuning is wiped at boot.
    #[test]
    fn ontology_constraint_keys_default_round_trip_and_load_from_rows_without_them() {
        let d = PhysicsSettings::default();
        assert!(d.ontology_constraints_enabled);
        assert_eq!(d.ontology_constraint_strength, 0.6);

        let mut doc = serde_json::to_value(&d).unwrap();
        assert_eq!(doc["ontologyConstraintsEnabled"], serde_json::json!(true));
        doc["ontologyConstraintsEnabled"] = serde_json::json!(false);
        doc["ontologyConstraintStrength"] = serde_json::json!(0.25);
        let back: PhysicsSettings = serde_json::from_value(doc.clone()).unwrap();
        assert!(!back.ontology_constraints_enabled);
        assert_eq!(back.ontology_constraint_strength, 0.25);

        let obj = doc.as_object_mut().unwrap();
        obj.remove("ontologyConstraintsEnabled");
        obj.remove("ontologyConstraintStrength");
        let old: PhysicsSettings = serde_json::from_value(doc).unwrap();
        assert_eq!(
            (
                old.ontology_constraints_enabled,
                old.ontology_constraint_strength
            ),
            (
                ONTOLOGY_CONSTRAINTS_ENABLED_DEFAULT,
                ONTOLOGY_CONSTRAINT_STRENGTH_DEFAULT
            )
        );
    }

    /// ADR-2204 D3: the weighting settings default to the live behaviour, round-trip under their
    /// camelCase names, accept the snake spellings, and an old document without them loads.
    #[test]
    fn weighting_settings_default_to_legacy_and_round_trip() {
        let d = PhysicsSettings::default();
        assert_eq!(d.weighting_mode, WeightingMode::Legacy);
        assert_eq!(d.repulsion_mode, RepulsionMode::Uniform);
        assert_eq!(
            (d.hub_damping, d.weight_min, d.weight_max),
            (0.0, 0.25, 4.0)
        );
        let mut doc = serde_json::to_value(&d).unwrap();
        assert_eq!(doc["weightingMode"], serde_json::json!("legacy"));
        doc["weightingMode"] = serde_json::json!("evidence");
        assert_eq!(doc["repulsionMode"], serde_json::json!("uniform"));
        doc["repulsionMode"] = serde_json::json!("strength");
        doc["hubDamping"] = serde_json::json!(0.5);
        let back: PhysicsSettings = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(back.weighting_mode, WeightingMode::Evidence);
        assert_eq!(back.repulsion_mode, RepulsionMode::Strength);
        assert_eq!(back.hub_damping, 0.5);
        for k in ["weightingMode", "hubDamping", "weightMin", "weightMax"] {
            doc.as_object_mut().unwrap().remove(k);
        }
        let old: PhysicsSettings = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(old.weighting_mode, WeightingMode::Legacy);
        let obj = doc.as_object_mut().unwrap();
        obj.insert("weighting_mode".into(), serde_json::json!("evidence"));
        obj.insert("weight_max".into(), serde_json::json!(3.0));
        let snake: PhysicsSettings = serde_json::from_value(doc).unwrap();
        assert_eq!(
            (snake.weighting_mode, snake.weight_max),
            (WeightingMode::Evidence, 3.0)
        );
    }

    /// ADR-2204 D5: `hierarchyAffinity` defaults to 0 (off), round-trips under its camelCase
    /// name, accepts the snake alias, and a stored row without it loads as off.
    #[test]
    fn hierarchy_affinity_defaults_off_and_round_trips() {
        let d = PhysicsSettings::default();
        assert_eq!(d.hierarchy_affinity, 0.0);
        let mut doc = serde_json::to_value(&d).unwrap();
        assert_eq!(doc["hierarchyAffinity"], serde_json::json!(0.0));
        doc["hierarchyAffinity"] = serde_json::json!(1.5);
        let back: PhysicsSettings = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(back.hierarchy_affinity, 1.5);
        let obj = doc.as_object_mut().unwrap();
        obj.remove("hierarchyAffinity");
        obj.insert("hierarchy_affinity".into(), serde_json::json!(2.0));
        let snake: PhysicsSettings = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(snake.hierarchy_affinity, 2.0);
        doc.as_object_mut().unwrap().remove("hierarchy_affinity");
        let old: PhysicsSettings = serde_json::from_value(doc).unwrap();
        assert_eq!(old.hierarchy_affinity, 0.0);
    }

    /// The stream settings are physics settings with calibrated defaults; a blob persisted before
    /// they existed (it carried `broadcastFps`) still deserialises, taking the defaults.
    #[test]
    fn stream_settings_have_defaults_round_trip_and_ignore_the_retired_broadcast_rate() {
        let d = PhysicsSettings::default();
        assert_eq!(
            (
                d.stream_chunk_nodes,
                d.stream_move_threshold,
                d.stream_ack_timeout_ms
            ),
            (
                DEFAULT_STREAM_CHUNK_NODES,
                DEFAULT_STREAM_MOVE_THRESHOLD,
                DEFAULT_STREAM_ACK_TIMEOUT_MS
            )
        );

        let mut legacy = serde_json::to_value(&d).unwrap();
        let obj = legacy.as_object_mut().unwrap();
        for k in [
            "streamChunkNodes",
            "streamMoveThreshold",
            "streamAckTimeoutMs",
        ] {
            obj.remove(k);
        }
        obj.insert("broadcastFps".into(), serde_json::json!(25));
        obj.insert("interactionBroadcastFps".into(), serde_json::json!(40));
        let ps: PhysicsSettings = serde_json::from_value(legacy).unwrap();
        assert_eq!(
            ps.stream_chunk_nodes, DEFAULT_STREAM_CHUNK_NODES,
            "old blobs take the defaults"
        );

        let custom = PhysicsSettings {
            stream_chunk_nodes: 4000,
            stream_move_threshold: 0.5,
            stream_ack_timeout_ms: 250,
            ..PhysicsSettings::default()
        };
        let json = serde_json::to_value(&custom).unwrap();
        assert_eq!(json["streamChunkNodes"], 4000);
        assert_eq!(json["streamAckTimeoutMs"], 250);
        let back: PhysicsSettings = serde_json::from_value(json).unwrap();
        assert_eq!(back.stream_move_threshold, 0.5);

        let mut snake = serde_json::to_value(&d).unwrap();
        let obj = snake.as_object_mut().unwrap();
        obj.remove("streamChunkNodes");
        obj.insert("stream_chunk_nodes".into(), serde_json::json!(800));
        assert_eq!(
            serde_json::from_value::<PhysicsSettings>(snake)
                .unwrap()
                .stream_chunk_nodes,
            800
        );
    }

    #[test]
    fn stream_settings_are_range_checked() {
        use validator::Validate;
        for (chunk, thr, timeout, ok) in [
            (2500, 0.25, 500, true),
            (100, 0.0, 20, true),
            (20000, 100.0, 10000, true),
            (99, 0.25, 500, false),
            (20001, 0.25, 500, false),
            (2500, -0.1, 500, false),
            (2500, 100.1, 500, false),
            (2500, 0.25, 19, false),
            (2500, 0.25, 10001, false),
        ] {
            let ps = PhysicsSettings {
                stream_chunk_nodes: chunk,
                stream_move_threshold: thr,
                stream_ack_timeout_ms: timeout,
                ..PhysicsSettings::default()
            };
            assert_eq!(
                ps.validate().is_ok(),
                ok,
                "chunk {chunk} thr {thr} timeout {timeout}"
            );
        }
    }

    #[test]
    fn test_physics_settings_default() {
        let ps = PhysicsSettings::default();
        assert_eq!(ps.max_velocity, 100.0);
        // Canonical compact profile (single source of truth): forces tuned so the
        // ~10.7k-node graph settles within the ~400u soft-cube bounds.
        assert_eq!(ps.max_force, 150.0);
        assert_eq!(ps.repel_k, 120.0);
        assert_eq!(ps.spring_k, 12.0);
        assert_eq!(ps.center_gravity_k, 0.2);
        assert_eq!(ps.bounds_size, 1600.0);
        assert!(ps.enable_bounds);
        assert_eq!(ps.max_repulsion_dist, 400.0);
        assert_eq!(ps.sssp_alpha, 1.5);
        assert_eq!(ps.cluster_strength, 0.0);
        assert!(ps.enabled);
        assert!(!ps.auto_balance);
        // Z-scale default is 1.0 = no compression (fully 3D). NOT the old 0.9.
        assert!((ps.axis_compression_z - 1.0).abs() < 1e-9);
        // Dual-disc layout is opt-in; default OFF → fully 3D.
        assert!(!ps.enable_dual_disc_layout);
        // 0 = defer to the consumer default (3000).
        assert_eq!(ps.initial_node_limit, 0);
    }

    #[test]
    fn sssp_spring_adjust_is_off_by_default_and_a_stored_value_is_honoured() {
        assert!(
            !PhysicsSettings::default().sssp_enabled,
            "S1a: off by default"
        );
        let mut stored = serde_json::to_value(PhysicsSettings::default()).unwrap();
        stored.as_object_mut().unwrap().remove("ssspEnabled");
        let loaded: PhysicsSettings = serde_json::from_value(stored).unwrap();
        assert!(
            !loaded.sssp_enabled,
            "a document without the key loads the default (off)"
        );
        let mut on = serde_json::to_value(PhysicsSettings::default()).unwrap();
        on["ssspEnabled"] = serde_json::json!(true);
        let loaded: PhysicsSettings = serde_json::from_value(on).unwrap();
        assert!(loaded.sssp_enabled, "a stored true is honoured");
        let mut snake = serde_json::to_value(PhysicsSettings::default()).unwrap();
        let map = snake.as_object_mut().unwrap();
        map.remove("ssspEnabled");
        map.insert("sssp_enabled".into(), serde_json::json!(true));
        let loaded: PhysicsSettings = serde_json::from_value(snake).unwrap();
        assert!(loaded.sssp_enabled, "the snake_case alias is honoured");
    }

    #[test]
    fn a_document_stored_before_layout_mode_existed_loads_force_directed() {
        use crate::types::layout::LayoutMode;
        let mut stored = serde_json::to_value(PhysicsSettings::default()).unwrap();
        stored.as_object_mut().unwrap().remove("layoutMode");
        let loaded: PhysicsSettings = serde_json::from_value(stored).unwrap();
        assert_eq!(loaded.layout_mode, LayoutMode::ForceDirected);
    }

    #[test]
    fn a_stored_layout_mode_round_trips_under_its_camel_case_name() {
        use crate::types::layout::LayoutMode;
        let ps = PhysicsSettings {
            layout_mode: LayoutMode::DagLeftRight,
            ..Default::default()
        };
        let stored = serde_json::to_value(&ps).unwrap();
        assert_eq!(stored["layoutMode"], "dagLeftRight");
        let loaded: PhysicsSettings = serde_json::from_value(stored).unwrap();
        assert_eq!(loaded.layout_mode, LayoutMode::DagLeftRight);
    }

    #[test]
    fn an_unknown_stored_layout_mode_loads_the_default_and_does_not_drop_the_document() {
        use crate::types::layout::LayoutMode;
        let mut stored = serde_json::to_value(PhysicsSettings::default()).unwrap();
        stored["layoutMode"] = serde_json::json!("spiral-galaxy");
        stored["repelK"] = serde_json::json!(321.0);
        let loaded: PhysicsSettings = serde_json::from_value(stored).expect("never a load failure");
        assert_eq!(loaded.layout_mode, LayoutMode::ForceDirected);
        assert_eq!(loaded.repel_k, 321.0, "the rest of the document survives");
        let mut not_a_string = serde_json::to_value(PhysicsSettings::default()).unwrap();
        not_a_string["layoutMode"] = serde_json::json!(7);
        assert!(serde_json::from_value::<PhysicsSettings>(not_a_string).is_ok());
    }

    #[test]
    fn test_physics_settings_camelcase_sssp_alpha() {
        let ps = PhysicsSettings {
            sssp_alpha: 3.0,
            sssp_enabled: false,
            ..Default::default()
        };
        let stored = serde_json::to_value(&ps).unwrap();
        // serde rename_all = camelCase emits ssspAlpha.
        assert!(stored.get("ssspAlpha").is_some());
        let loaded: PhysicsSettings = serde_json::from_value(stored).unwrap();
        assert!((loaded.sssp_alpha - 3.0).abs() < f32::EPSILON);
    }

    #[test]
    fn test_auto_pause_default() {
        let ap = AutoPauseConfig::recommended();
        assert!(ap.enabled);
        assert!(ap.resume_on_interaction);
    }

    #[test]
    fn test_auto_balance_default() {
        let ab = AutoBalanceConfig::recommended();
        assert_eq!(ab.stability_frame_count, 180);
        assert_eq!(ab.min_oscillation_changes, 8);
    }

    #[test]
    fn test_serde_round_trip() {
        let ps = PhysicsSettings::default();
        let json = serde_json::to_string(&ps).unwrap();
        let back: PhysicsSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.max_velocity, ps.max_velocity);
        assert_eq!(back.damping, ps.damping);
    }
}
