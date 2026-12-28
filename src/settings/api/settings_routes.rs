// src/settings/api/settings_routes.rs
//! REST API endpoints for settings management.
//! Uses OptimizedSettingsActor (via AppState) as the single source of truth.
//! All PUT routes validate input before applying. (QE Fix #1, #2, #3, #5)

use actix_web::{web, HttpResponse, Responder};
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::actors::messages::{
    BroadcastAudience, BroadcastMessage, ConfigureStream, ForceResumePhysics, GetSettings,
    ResetPositions, SetComputeMode, SetOntologyConstraintPolicy, UpdateClusteringParams,
    UpdateSettings, UpdateSimulationParams,
};
use crate::adapters::SqliteSettingsRepository;
use crate::config::{PhysicsSettings, RenderingSettings};
use crate::settings::auth_extractor::{AuthenticatedUser, OptionalAuth};
use crate::settings::models::{
    AllSettings, ConstraintSettings, NodeFilterSettings, QualityGateSettings,
};
use crate::utils::unified_gpu_compute::ComputeMode;
use visionclaw_domain::types::visual_conversions;
/// Placeholder for the per-user filter record. Full SQLite migration in Phase 2.
// Persisted per-user via the `settings` table's owner layer (ADR-11 §D5) —
// see `update_user_filter` / `get_user_filter`, keyed by `USER_FILTER_KEY`.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize, Clone)]
pub struct UserFilter {
    pub pubkey: String,
    pub enabled: bool,
    pub quality_threshold: f64,
    pub authority_threshold: f64,
    pub filter_by_quality: bool,
    pub filter_by_authority: bool,
    pub filter_mode: String,
    pub max_nodes: Option<i64>,
    /// Opt-in server-side removal; absent in records written before it existed.
    #[serde(default)]
    pub server_remove: bool,
}
use crate::ports::settings_repository::{SettingValue, SettingsRepository};
use crate::AppState;

// ============================================================================
// Request/Response Types
// ============================================================================

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveProfileRequest {
    pub name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileIdResponse {
    pub id: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorResponse {
    pub error: String,
}

// ============================================================================
// Physics Settings Validation (QE Fix #2 + Fix #5)
// ============================================================================

/// Normalize incoming physics JSON keys to the canonical camelCase names
/// expected by PhysicsSettings (which uses `#[serde(rename_all = "camelCase")]`).
///
/// This maps common aliases (snake_case, legacy names, client variants) so that
/// both `{"spring_k": 0.05}` and `{"springK": 0.05}` work correctly.
fn normalize_physics_keys(
    patch: serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut normalized = serde_json::Map::new();
    for (key, value) in patch {
        let canonical = match key.as_str() {
            // snake_case → camelCase mappings
            "spring_k" => "springK",
            "repel_k" => "repelK",
            "spring_strength" => "springK",
            "repulsion_strength" => "repelK",
            "center_gravity_k" => "centerGravityK",
            "max_velocity" => "maxVelocity",
            "max_force" => "maxForce",
            "enable_bounds" => "enableBounds",
            "bounds_size" => "boundsSize",
            "separation_radius" => "separationRadius",
            "boundary_damping" => "boundaryDamping",
            "rest_length" => "restLength",
            "grid_cell_size" => "gridCellSize",
            "warmup_iterations" => "warmupIterations",
            "cooling_rate" => "coolingRate",
            "max_repulsion_dist" => "maxRepulsionDist",
            "auto_balance" => "autoBalance",
            "cluster_strength" => "clusterStrength",
            "sssp_alpha" => "ssspAlpha",
            "sssp_enabled" => "ssspEnabled",
            "layout_mode" => "layoutMode",
            "hierarchy_affinity" => "hierarchyAffinity",
            "weighting_mode" => "weightingMode",
            "repulsion_mode" => "repulsionMode",
            "hub_damping" => "hubDamping",
            "weight_min" => "weightMin",
            "weight_max" => "weightMax",
            "stream_chunk_nodes" => "streamChunkNodes",
            "stream_move_threshold" => "streamMoveThreshold",
            "stream_ack_timeout_ms" => "streamAckTimeoutMs",
            // Legacy/client aliases
            "springStrength" => "springK",
            "repulsionStrength" => "repelK",
            "attractionStrength" => "centerGravityK",
            "attractionK" => "centerGravityK",
            "springStiffness" => "springK",
            "springDamping" => "damping",
            "deltaTime" => "dt",
            // Any other number of the table under its Rust name; the rest is camelCase already.
            other => visionclaw_domain::types::physics_fields::PHYSICS_FIELDS
                .iter()
                .find(|f| f.name == other)
                .map_or(other, |f| f.path),
        };
        // Don't overwrite if the canonical key was already provided explicitly
        if !normalized.contains_key(canonical) {
            normalized.insert(canonical.to_string(), value);
        }
    }
    normalized
}

/// Validates physics settings values are within safe ranges.
/// Rejects NaN, Infinity, and out-of-range values.
/// Run the GPU actor's own validation (`SimulationParams::validate`) BEFORE settings are
/// persisted. The route-level `validate_physics_settings` is a different, partly narrower
/// check (for example it never looked at `ssspAlpha`), so a value could pass it, be stored,
/// then be rejected by the actor, leaving the answer at 200 while the GPU kept the old
/// value and clients were told the new one was applied.
pub fn validate_for_gpu(
    physics: &PhysicsSettings,
) -> Result<crate::models::simulation_params::SimulationParams, String> {
    let sim: crate::models::simulation_params::SimulationParams = physics.into();
    sim.validate()
        .map_err(|e| format!("GPU rejected these values: {e}"))?;
    Ok(sim)
}

pub fn validate_physics_settings(settings: &PhysicsSettings) -> Result<(), String> {
    validate_physics_change(settings, None)
}

/// The same check for a write on top of `stored`: a number out of its range that is already
/// stored is no reason to refuse the change of another setting, even when a client sends the whole
/// document back.
pub fn validate_physics_change(
    settings: &PhysicsSettings,
    stored: Option<&PhysicsSettings>,
) -> Result<(), String> {
    use crate::actors::gpu::physics_bounds as bounds;

    // Every number is checked against the one table both panels are built from.
    let mut errors = bounds::out_of_range(settings, stored);
    if bounds::detector(&settings.clustering_algorithm).is_none() {
        errors.push(format!(
            "clustering_algorithm must be one of {} (got \"{}\")",
            bounds::CLUSTERING_ALGORITHMS.join(", "),
            settings.clustering_algorithm
        ));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

// ============================================================================
// Constraint Settings Validation (QE Fix #1)
// ============================================================================

/// Validates constraint threshold values are finite, non-negative, and properly ordered.
pub fn validate_constraint_settings(settings: &ConstraintSettings) -> Result<(), String> {
    if !settings.far_threshold.is_finite() || settings.far_threshold < 0.0 {
        return Err("far_threshold must be finite and non-negative".into());
    }
    if !settings.medium_threshold.is_finite() || settings.medium_threshold < 0.0 {
        return Err("medium_threshold must be finite and non-negative".into());
    }
    if !settings.near_threshold.is_finite() || settings.near_threshold < 0.0 {
        return Err("near_threshold must be finite and non-negative".into());
    }
    if settings.near_threshold >= settings.medium_threshold
        || settings.medium_threshold >= settings.far_threshold
    {
        return Err("Thresholds must be ordered: near < medium < far".into());
    }
    Ok(())
}

// ============================================================================
// Rendering Settings Validation (QE Fix #1)
// ============================================================================

/// Validates rendering light intensity values are finite and non-negative.
pub fn validate_rendering_settings(settings: &RenderingSettings) -> Result<(), String> {
    let check_finite = |v: f64, name: &str| -> Result<(), String> {
        if !v.is_finite() || v < 0.0 {
            Err(format!("{} must be finite and non-negative", name))
        } else {
            Ok(())
        }
    };
    check_finite(
        settings.ambient_light_intensity as f64,
        "ambient_light_intensity",
    )?;
    check_finite(
        settings.directional_light_intensity as f64,
        "directional_light_intensity",
    )?;
    check_finite(
        settings.environment_intensity as f64,
        "environment_intensity",
    )?;
    Ok(())
}

// ============================================================================
// Node Filter Settings Validation (QE Fix #1)
// ============================================================================

/// Validates node filter thresholds and filter mode.
pub fn validate_node_filter_settings(settings: &NodeFilterSettings) -> Result<(), String> {
    if settings.quality_threshold < 0.0 || settings.quality_threshold > 1.0 {
        return Err("quality_threshold must be 0.0-1.0".into());
    }
    if settings.authority_threshold < 0.0 || settings.authority_threshold > 1.0 {
        return Err("authority_threshold must be 0.0-1.0".into());
    }
    if settings.filter_mode != "and" && settings.filter_mode != "or" {
        return Err("filter_mode must be 'and' or 'or'".into());
    }
    if settings.max_nodes > crate::settings::models::MAX_NODES_CEILING {
        return Err(format!(
            "max_nodes must be 0 (no cap) to {}",
            crate::settings::models::MAX_NODES_CEILING
        ));
    }
    if settings.min_maturity != "off"
        && !crate::settings::models::MATURITY_STAGES.contains(&settings.min_maturity.as_str())
    {
        return Err(format!(
            "min_maturity must be 'off' or one of {:?}",
            crate::settings::models::MATURITY_STAGES
        ));
    }
    Ok(())
}

// ============================================================================
// Quality Gate Settings Validation
// ============================================================================

/// Validates quality gate settings are within safe operational ranges.
pub fn validate_quality_gate_settings(settings: &QualityGateSettings) -> Result<(), String> {
    let mut errors = Vec::new();

    let valid_modes = visionclaw_domain::types::layout::QUALITY_GATE_LAYOUT_MODES;
    if !valid_modes.contains(&settings.layout_mode.as_str()) {
        errors.push(format!(
            "layout_mode must be one of {:?} (got '{}')",
            valid_modes, settings.layout_mode
        ));
    }
    if settings.min_fps_threshold < 10 || settings.min_fps_threshold > 120 {
        errors.push(format!(
            "min_fps_threshold must be between 10 and 120 (got {})",
            settings.min_fps_threshold
        ));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Tell every other connected session that a settings category changed.
///
/// ADR-2047: settings writes used to be split between categories that told other
/// sessions and categories that did not — `rendering` and `node-filter`
/// broadcast, while `physics`, `constraints`, `quality-gates`, `visual` and the
/// profile routes stayed silent, so a second open browser kept stale values
/// until it happened to re-read. The asymmetry was incidental, not a decision:
/// the payload was copy-pasted into the two handlers that needed it first.
///
/// This is the single emitter. It is fire-and-forget by design — a settings
/// write must not fail because a broadcast could not be serialised or the
/// coordinator's mailbox was full, so failures are logged and swallowed.
fn broadcast_settings_change(state: &web::Data<AppState>, category: &str, updated_by: &str) {
    let payload = serde_json::json!({
        "type": "settingsUpdated",
        "category": category,
        "updatedBy": updated_by,
        "timestamp": chrono::Utc::now().timestamp_millis()
    });
    match serde_json::to_string(&payload) {
        Ok(message) => {
            state.client_manager_addr.do_send(BroadcastMessage {
                message,
                audience: BroadcastAudience::Everyone,
            });
            info!("{category} settings change broadcast sent to connected clients");
        }
        Err(e) => warn!("failed to serialise {category} settings broadcast: {e}"),
    }
}

// ============================================================================
// Physics Settings Routes
// ============================================================================

/// The message that applies the stored stream settings to the live client coordinator
/// (`physics.streamChunkNodes` / `streamMoveThreshold` / `streamAckTimeoutMs`).
pub fn stream_settings_message(physics: &PhysicsSettings) -> ConfigureStream {
    ConfigureStream {
        chunk_nodes: physics.stream_chunk_nodes,
        move_threshold: physics.stream_move_threshold,
        ack_timeout_ms: physics.stream_ack_timeout_ms,
    }
}

/// GET /api/settings/physics
pub async fn get_physics_settings(
    state: web::Data<AppState>,
    _auth: OptionalAuth,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
) -> impl Responder {
    // Try SQLite persisted settings first, fall back to in-memory actor
    if let Ok(Some(SettingValue::Json(json))) = settings_repo.get_setting("physics").await {
        if let Ok(physics) = serde_json::from_value::<PhysicsSettings>(json) {
            return HttpResponse::Ok().json(physics);
        }
    }

    match state.settings_addr.send(GetSettings).await {
        Ok(Ok(settings)) => {
            HttpResponse::Ok().json(settings.visualisation.graphs.knowledge.physics)
        }
        Ok(Err(e)) => {
            error!("Failed to get physics settings: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to get physics settings: {}", e),
            })
        }
        Err(e) => {
            error!("Actor mailbox error: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Actor communication error: {}", e),
            })
        }
    }
}

/// The stored physics document: the `physics` row, with the layout mode migrated from the legacy
/// quality-gate string when the row predates it (ADR-2140 decision 1). This is the same document
/// `GET /api/settings/physics` serves and the settings actor is seeded from at startup. Only
/// when the store has no readable row does the actor's snapshot answer, and `None` when it
/// cannot answer either.
pub(crate) async fn stored_physics(state: &AppState) -> Option<PhysicsSettings> {
    if let Some(stored) = crate::actors::gpu::physics_restore::load_saved_physics(
        state.sqlite_settings_repository.as_ref(),
    )
    .await
    {
        return Some(stored);
    }
    match state.settings_addr.send(GetSettings).await {
        Ok(Ok(settings)) => Some(settings.visualisation.graphs.knowledge.physics),
        _ => None,
    }
}

/// The layout mode is stored once, in `physics.layoutMode` (ADR-2140). The legacy
/// `qualityGates.layoutMode` string is reported from it, so the two never disagree on the wire.
/// `temporal` has no quality-gate name, so the persisted string stands for that one mode.
async fn with_stored_layout_mode(
    state: &AppState,
    mut gates: QualityGateSettings,
) -> QualityGateSettings {
    if let Some(name) = stored_physics(state)
        .await
        .and_then(|p| p.layout_mode.quality_gate_str())
    {
        gates.layout_mode = name.to_string();
    }
    gates
}

/// What a quality-gate PUT that carries `layoutMode` should write to the physics document, if
/// anything (ADR-2140). The field is a read-only echo of `physics.layoutMode`, and a client that
/// reads the gates, changes one toggle and PUTs the object back sends the echo along. Only a
/// string that differs from what [`with_stored_layout_mode`] would echo for the current store
/// names a real change; the echo itself writes nothing, so a toggle can never rewrite the mode
/// (`temporal`, which has no quality-gate name, included). `persisted` is the stored
/// quality-gate string that stands for a mode without a name of its own.
pub(crate) fn layout_mode_to_forward(
    named: Option<&str>,
    stored_mode: visionclaw_domain::types::layout::LayoutMode,
    persisted: &str,
) -> Option<String> {
    let named = named?;
    let echo = stored_mode.quality_gate_str().unwrap_or(persisted);
    (named != echo).then(|| named.to_string())
}

/// Why [`apply_physics_patch`] refused or failed.
#[derive(Debug)]
pub(crate) enum PhysicsPatchError {
    /// The patch did not merge or did not validate (HTTP 400).
    BadRequest(String),
    /// The store or an actor failed (HTTP 500).
    Internal(String),
}

impl PhysicsPatchError {
    /// The HTTP answer for this error: 400 for a refused patch, 500 for a failed write.
    pub(crate) fn into_response(self) -> HttpResponse {
        match self {
            Self::BadRequest(error) => HttpResponse::BadRequest().json(ErrorResponse { error }),
            Self::Internal(error) => {
                HttpResponse::InternalServerError().json(ErrorResponse { error })
            }
        }
    }
}

/// PUT /api/settings/physics
/// Validates input before applying (QE Fix #2 + #5).
/// Accepts partial JSON updates -- missing fields retain current values from the actor.
/// Uses single GetSettings call to avoid TOCTOU race (QE Fix #3).
pub async fn update_physics_settings(
    state: web::Data<AppState>,
    body: web::Json<serde_json::Value>,
    auth: AuthenticatedUser,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
) -> impl Responder {
    match apply_physics_patch(
        &state,
        settings_repo.get_ref(),
        body.into_inner(),
        &auth.pubkey,
    )
    .await
    {
        Ok(physics) => HttpResponse::Ok().json(&physics),
        Err(e) => e.into_response(),
    }
}

/// Whether a physics patch names one of the ontology-constraint policy keys (ADR-2192), in
/// either wire spelling. A write that asks for the policy reports a failed application.
pub(crate) fn patch_touches_ontology_policy(patch: &serde_json::Value) -> bool {
    patch.as_object().is_some_and(|o| {
        [
            "ontologyConstraintsEnabled",
            "ontology_constraints_enabled",
            "ontologyConstraintStrength",
            "ontology_constraint_strength",
        ]
        .iter()
        .any(|k| o.contains_key(*k))
    })
}

/// Send the stored ontology-constraint policy (ADR-2192) to the constraint actor.
///
/// Sent on every physics write, not only when the stored value changed: the store is written
/// first, so comparing against it cannot tell whether an earlier application failed. The
/// constraint actor holds the policy it last applied and answers an unchanged one without
/// re-uploading, so a repeat costs one message and a failed application is retried by the next
/// write (or the next supervisor start). Returns the actor's error, if any.
async fn apply_ontology_constraint_policy(
    state: &web::Data<AppState>,
    physics: &PhysicsSettings,
) -> Result<(), String> {
    let policy = SetOntologyConstraintPolicy::from_physics(physics);
    let Some(ref gpu_manager) = state.gpu_manager_addr else {
        return Err("no GPU manager to apply the ontology-constraint policy".to_string());
    };
    match gpu_manager.send(policy).await {
        Ok(Ok(applied)) => {
            debug!("Ontology-constraint policy applied: {}", applied);
            Ok(())
        }
        Ok(Err(e)) => Err(e),
        Err(e) => Err(format!("GPU manager mailbox error: {}", e)),
    }
}

/// `patch` on top of the stored settings, not yet validated. Stored values that could not be run
/// become what is run instead; otherwise they would make every later edit of another setting fail.
fn patched_physics(
    stored: PhysicsSettings,
    patch: serde_json::Value,
) -> Result<PhysicsSettings, serde_json::Error> {
    let (stored, _) = crate::actors::gpu::physics_restore::usable_physics(stored);
    let merged = merge_physics_patch(serde_json::to_value(&stored).unwrap_or_default(), patch)?;
    Ok(merged.unwrap_or(stored))
}

/// The one physics write path (ADR-2140 decision 3): deep-merge `patch` onto the stored
/// document, validate it with the central validators, write the store, push the result to the
/// GPU actors, persist to SQLite and tell other sessions. `PUT /api/settings/physics` and every
/// other control that changes a physics value (for example `POST /sssp/toggle`) go through it.
pub(crate) async fn apply_physics_patch(
    state: &web::Data<AppState>,
    settings_repo: &Arc<SqliteSettingsRepository>,
    patch: serde_json::Value,
    updated_by: &str,
) -> Result<PhysicsSettings, PhysicsPatchError> {
    debug!(
        "User {} updating physics settings — request body: {:?}",
        updated_by, patch
    );

    // Single GetSettings call -- fetch full settings snapshot once to avoid TOCTOU race
    let mut full_settings = match state.settings_addr.send(GetSettings).await {
        Ok(Ok(settings)) => settings,
        Ok(Err(e)) => {
            error!("Failed to fetch current settings: {}", e);
            return Err(PhysicsPatchError::Internal(format!(
                "Failed to fetch current settings: {}",
                e
            )));
        }
        Err(e) => {
            error!("Actor mailbox error: {}", e);
            return Err(PhysicsPatchError::Internal(format!(
                "Actor communication error: {}",
                e
            )));
        }
    };

    // Merge partial patch onto current physics from the same snapshot
    let stored = full_settings.visualisation.graphs.knowledge.physics.clone();
    let asks_for_policy = patch_touches_ontology_policy(&patch);

    let new_physics = match patched_physics(stored.clone(), patch) {
        Ok(merged) => merged,
        Err(e) => {
            warn!("Physics settings merge failed: {}", e);
            return Err(PhysicsPatchError::BadRequest(format!(
                "Invalid settings value: {}",
                e
            )));
        }
    };

    // Validate before applying
    if let Err(validation_err) = validate_physics_change(&new_physics, Some(&stored)) {
        warn!("Physics settings validation failed: {}", validation_err);
        return Err(PhysicsPatchError::BadRequest(format!(
            "Validation failed: {}",
            validation_err
        )));
    }

    // The GPU actor validates again with stricter rules; reject here, before anything is
    // persisted, instead of answering 200 for values the GPU will refuse.
    if let Err(e) = validate_for_gpu(&new_physics) {
        warn!("Physics settings rejected by GPU validation: {}", e);
        return Err(PhysicsPatchError::BadRequest(format!(
            "Validation failed: {}",
            e
        )));
    }

    // ADR-2272: a row the start could not archive is not written over unarchived.
    if let Err(e) =
        crate::actors::gpu::physics_restore::keep_row_before_write(settings_repo.as_ref()).await
    {
        error!("Physics settings not changed, the stored ones could not be archived: {e}");
        return Err(PhysicsPatchError::Internal(
            "Nothing was changed: the stored physics settings could not be archived first"
                .to_string(),
        ));
    }

    // Apply merged physics to the same snapshot and write back atomically
    full_settings.visualisation.graphs.knowledge.physics = new_physics.clone();
    match state
        .settings_addr
        .send(UpdateSettings {
            settings: full_settings,
        })
        .await
    {
        Ok(Ok(())) => {
            info!("Physics settings updated successfully by {}", updated_by);

            // The ontology-constraint policy (ADR-2192) is not a SimParams field: it goes to the
            // constraint actor, first, so a SimParams refusal below cannot leave it unapplied.
            let policy_error = apply_ontology_constraint_policy(state, &new_physics)
                .await
                .err();
            if let Some(ref e) = policy_error {
                warn!("Ontology-constraint policy stored but not applied: {}", e);
            }

            // Propagate physics changes to GPU actors so layout actually responds
            let sim_params: crate::models::simulation_params::SimulationParams =
                (&new_physics).into();
            info!(
                "Propagating SimulationParams: spring_k={}, repel_k={}, damping={}",
                sim_params.spring_k, sim_params.repel_k, sim_params.damping
            );
            let update_msg = UpdateSimulationParams { params: sim_params };

            if let Some(gpu_addr) = state.get_gpu_compute_addr().await {
                info!("Sending UpdateSimulationParams to GPUComputeActor (direct)");
                match gpu_addr.send(update_msg.clone()).await {
                    Ok(Ok(())) => {
                        info!("UpdateSimulationParams sent to GPUComputeActor successfully");
                    }
                    // The actor refused the update: report it, as the SSSP toggle did before it
                    // became a physics patch. The store already holds the value.
                    Ok(Err(e)) => {
                        error!("GPUComputeActor rejected the physics update: {}", e);
                        return Err(PhysicsPatchError::Internal(format!(
                            "GPU update failed: {}",
                            e
                        )));
                    }
                    Err(e) => {
                        error!("Failed to propagate physics to GPUComputeActor: {}", e);
                    }
                }
            } else {
                // Fallback: route through GPUManagerActor when direct address isn't cached yet
                // (first ~6s of startup while async init task completes)
                warn!("Direct GPUComputeActor address not available, routing via GPUManagerActor fallback");
                if let Some(ref gpu_mgr) = state.gpu_manager_addr {
                    if let Err(e) = gpu_mgr.send(update_msg.clone()).await {
                        error!(
                            "Fallback: Failed to route physics via GPUManagerActor: {}",
                            e
                        );
                    } else {
                        info!("Fallback: UpdateSimulationParams routed via GPUManagerActor");
                    }
                } else {
                    error!("No GPUComputeActor or GPUManagerActor available — physics won't propagate to GPU!");
                }
            }

            // Community-detector params (algorithm/resolution/iterations) cannot ride
            // in the 212-byte repr-C SimParams, so dispatch them separately and
            // directly to the ForceComputeActor. This is what makes the Physics-tab
            // "Community Resolution" / "Community Method" controls live: the GPU
            // re-runs Leiden/Louvain with the new params on the next cohesion pass.
            if let Some(gpu_addr) = state.get_gpu_compute_addr().await {
                gpu_addr.do_send(UpdateClusteringParams {
                    algorithm: new_physics.clustering_algorithm.clone(),
                    resolution: new_physics.clustering_resolution,
                    iterations: new_physics.clustering_iterations,
                });
            } else {
                warn!("ForceComputeActor not available; clustering parameters apply at its next boot push");
            }
            // The stream settings are not SimParams fields either: they go straight to the
            // client coordinator that builds each client's chunks (already validated).
            state
                .client_manager_addr
                .do_send(stream_settings_message(&new_physics));

            info!("Sending UpdateSimulationParams to GraphServiceSupervisor");
            if let Err(e) = state.graph_service_addr.send(update_msg).await {
                error!("Failed to propagate physics to GraphServiceActor: {}", e);
            } else {
                info!("UpdateSimulationParams sent to GraphServiceSupervisor successfully");
            }

            // Force-resume physics so the new parameters actually take effect.
            // Without this, a converged system stays paused and param changes are invisible.
            info!("Sending ForceResumePhysics to GraphServiceSupervisor");
            if let Err(e) = state
                .graph_service_addr
                .send(ForceResumePhysics {
                    reason: "Physics settings updated via API".to_string(),
                })
                .await
            {
                warn!("Failed to send ForceResumePhysics: {}", e);
            } else {
                info!("ForceResumePhysics sent to GraphServiceSupervisor successfully");
            }

            // Persist physics settings to SQLite for cross-restart survival
            match serde_json::to_value(&new_physics) {
                Ok(physics_json) => {
                    if let Err(e) = settings_repo
                        .set_setting(
                            "physics",
                            SettingValue::Json(physics_json),
                            Some("Physics simulation settings"),
                        )
                        .await
                    {
                        warn!("Failed to persist physics settings to SQLite: {}", e);
                    }
                }
                Err(e) => {
                    warn!(
                        "Failed to serialize physics settings for persistence: {}",
                        e
                    );
                }
            }

            // ADR-2047: tell the other sessions. Physics is the category most
            // visible to a second viewer — the layout visibly moves — and was
            // the one that never announced itself.
            broadcast_settings_change(state, "physics", updated_by);

            // A write that asked for the policy hears that it was not applied; the store holds
            // it and the next write or supervisor start retries.
            if let (true, Some(e)) = (asks_for_policy, policy_error) {
                return Err(PhysicsPatchError::Internal(format!(
                    "Stored, but the ontology-constraint policy was not applied: {}",
                    e
                )));
            }
            Ok(new_physics)
        }
        Ok(Err(e)) => {
            error!("Failed to update physics settings: {}", e);
            Err(PhysicsPatchError::Internal(format!(
                "Failed to update physics settings: {}",
                e
            )))
        }
        Err(e) => {
            error!("Actor mailbox error: {}", e);
            Err(PhysicsPatchError::Internal(format!(
                "Actor communication error: {}",
                e
            )))
        }
    }
}

// ============================================================================
// Constraint Settings Routes
// ============================================================================

/// GET /api/settings/constraints
/// Loads constraint settings from SQLite repository, falling back to defaults.
pub async fn get_constraint_settings(
    _state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    _auth: OptionalAuth,
) -> impl Responder {
    match settings_repo.get_setting("constraints").await {
        Ok(Some(crate::ports::settings_repository::SettingValue::Json(json))) => {
            match serde_json::from_value::<ConstraintSettings>(json) {
                Ok(settings) => HttpResponse::Ok().json(settings),
                Err(e) => {
                    warn!(
                        "Failed to parse stored constraint settings, returning defaults: {}",
                        e
                    );
                    HttpResponse::Ok().json(ConstraintSettings::default())
                }
            }
        }
        Ok(_) => HttpResponse::Ok().json(ConstraintSettings::default()),
        Err(e) => {
            warn!("Failed to load constraint settings from repository: {}", e);
            HttpResponse::Ok().json(ConstraintSettings::default())
        }
    }
}

/// PUT /api/settings/constraints
/// Validates input before accepting (QE Fix #1). Returns updated state (QE Fix #2).
/// Persists to SQLite repository via set_setting.
///
/// Kept, and read back by GET; nothing else reads them. The layout has no
/// detail levels for constraints, so these values change nothing in it.
pub async fn update_constraint_settings(
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    body: web::Json<ConstraintSettings>,
    auth: AuthenticatedUser,
) -> impl Responder {
    info!("User {} updating constraint settings", auth.pubkey);

    let settings = body.into_inner();

    // Validate before accepting
    if let Err(validation_err) = validate_constraint_settings(&settings) {
        warn!("Constraint settings validation failed: {}", validation_err);
        return HttpResponse::BadRequest().json(ErrorResponse {
            error: format!("Validation failed: {}", validation_err),
        });
    }

    // Persist to SQLite
    let settings_json = match serde_json::to_value(&settings) {
        Ok(json) => json,
        Err(e) => {
            error!("Failed to serialize constraint settings: {}", e);
            return HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to serialize constraint settings: {}", e),
            });
        }
    };

    if let Err(e) = settings_repo
        .set_setting(
            "constraints",
            crate::ports::settings_repository::SettingValue::Json(settings_json),
            Some("Constraint settings for physics simulation"),
        )
        .await
    {
        error!("Failed to persist constraint settings: {}", e);
        return HttpResponse::InternalServerError().json(ErrorResponse {
            error: format!("Failed to persist constraint settings: {}", e),
        });
    }

    info!(
        "Constraint settings updated and persisted for user {}",
        auth.pubkey
    );

    HttpResponse::Ok().json(&settings)
}

// ============================================================================
// Rendering Settings Routes
// ============================================================================

/// GET /api/settings/rendering
pub async fn get_rendering_settings(
    state: web::Data<AppState>,
    _auth: OptionalAuth,
) -> impl Responder {
    match state.settings_addr.send(GetSettings).await {
        Ok(Ok(settings)) => HttpResponse::Ok().json(settings.visualisation.rendering),
        Ok(Err(e)) => {
            error!("Failed to get rendering settings: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to get rendering settings: {}", e),
            })
        }
        Err(e) => {
            error!("Actor mailbox error: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to get rendering settings: {}", e),
            })
        }
    }
}

/// PUT /api/settings/rendering
/// Validates input before applying (QE Fix #1). Returns updated state (QE Fix #2).
pub async fn update_rendering_settings(
    state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    body: web::Json<RenderingSettings>,
    auth: AuthenticatedUser,
) -> impl Responder {
    info!("User {} updating rendering settings", auth.pubkey);

    let new_rendering = body.into_inner();

    // Validate before applying
    if let Err(validation_err) = validate_rendering_settings(&new_rendering) {
        warn!("Rendering settings validation failed: {}", validation_err);
        return HttpResponse::BadRequest().json(ErrorResponse {
            error: format!("Validation failed: {}", validation_err),
        });
    }

    match state.settings_addr.send(GetSettings).await {
        Ok(Ok(mut full_settings)) => {
            full_settings.visualisation.rendering = new_rendering.clone();
            // Persist the document: `UpdateSettings` only replaces the actor's in-memory copy
            // (AppFullSettings::save is a no-op since ADR-11), so without this row every
            // lighting/background change was lost on the next restart.
            let row = match serde_json::to_value(&new_rendering) {
                Ok(json) => json,
                Err(e) => {
                    return HttpResponse::InternalServerError().json(ErrorResponse {
                        error: format!("Failed to serialise rendering settings: {}", e),
                    })
                }
            };
            if let Err(e) = settings_repo
                .set_setting(
                    crate::adapters::sqlite_settings_repository::RENDERING_ROW,
                    SettingValue::Json(row),
                    Some("Rendering settings (lighting, background, AA, shadows)"),
                )
                .await
            {
                error!("Failed to persist rendering settings: {}", e);
                return HttpResponse::InternalServerError().json(ErrorResponse {
                    error: format!("Failed to persist rendering settings: {}", e),
                });
            }
            match state
                .settings_addr
                .send(UpdateSettings {
                    settings: full_settings,
                })
                .await
            {
                Ok(Ok(())) => {
                    info!("Rendering settings updated successfully by {}", auth.pubkey);

                    // ADR-2047: rendering settings (ambient light, shadows,
                    // environment) are applied client-side, so other sessions
                    // must be told. Now routed through the single emitter.
                    broadcast_settings_change(&state, "rendering", &auth.pubkey);

                    HttpResponse::Ok().json(&new_rendering)
                }
                Ok(Err(e)) => {
                    error!("Failed to update rendering settings: {}", e);
                    HttpResponse::InternalServerError().json(ErrorResponse {
                        error: format!("Failed to update rendering settings: {}", e),
                    })
                }
                Err(e) => {
                    error!("Actor mailbox error: {}", e);
                    HttpResponse::InternalServerError().json(ErrorResponse {
                        error: format!("Actor communication error: {}", e),
                    })
                }
            }
        }
        Ok(Err(e)) => {
            error!("Failed to fetch current settings: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to fetch current settings: {}", e),
            })
        }
        Err(e) => {
            error!("Actor mailbox error: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Actor communication error: {}", e),
            })
        }
    }
}

// ============================================================================
// Node Filter Settings Routes
// ============================================================================

/// GET /api/settings/node-filter
/// Loads node filter settings from SQLite repository, falling back to defaults.
pub async fn get_node_filter_settings(
    _state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    _auth: OptionalAuth,
) -> impl Responder {
    match settings_repo.get_setting("node_filter").await {
        Ok(Some(crate::ports::settings_repository::SettingValue::Json(json))) => {
            match serde_json::from_value::<NodeFilterSettings>(json) {
                Ok(settings) => HttpResponse::Ok().json(settings),
                Err(e) => {
                    warn!(
                        "Failed to parse stored node filter settings, returning defaults: {}",
                        e
                    );
                    HttpResponse::Ok().json(NodeFilterSettings::default())
                }
            }
        }
        Ok(_) => HttpResponse::Ok().json(NodeFilterSettings::default()),
        Err(e) => {
            warn!("Failed to load node filter settings from repository: {}", e);
            HttpResponse::Ok().json(NodeFilterSettings::default())
        }
    }
}

/// PUT /api/settings/node-filter
/// Validates input before accepting (QE Fix #1). Returns updated state (QE Fix #2).
/// Persists to SQLite repository via set_setting.
pub async fn update_node_filter_settings(
    state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    body: web::Json<NodeFilterSettings>,
    auth: AuthenticatedUser,
) -> impl Responder {
    info!(
        "User {} updating node filter settings: enabled={}, threshold={}",
        auth.pubkey, body.enabled, body.quality_threshold
    );

    let settings = body.into_inner();

    // Validate before accepting
    if let Err(validation_err) = validate_node_filter_settings(&settings) {
        warn!("Node filter settings validation failed: {}", validation_err);
        return HttpResponse::BadRequest().json(ErrorResponse {
            error: format!("Validation failed: {}", validation_err),
        });
    }

    // Persist to SQLite
    let settings_json = match serde_json::to_value(&settings) {
        Ok(json) => json,
        Err(e) => {
            error!("Failed to serialize node filter settings: {}", e);
            return HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to serialize node filter settings: {}", e),
            });
        }
    };

    if let Err(e) = settings_repo
        .set_setting(
            "node_filter",
            crate::ports::settings_repository::SettingValue::Json(settings_json),
            Some("Node confidence filter settings"),
        )
        .await
    {
        error!("Failed to persist node filter settings: {}", e);
        return HttpResponse::InternalServerError().json(ErrorResponse {
            error: format!("Failed to persist node filter settings: {}", e),
        });
    }

    // The scope of what each socket is streamed, for sessions that sent no filter of their own.
    state
        .client_manager_addr
        .do_send(crate::actors::messages::StoredLinkedPageScope {
            include_linked_pages: settings.include_linked_pages,
        });

    // Propagate node filter changes to all connected clients via broadcast.
    // Clients receiving this message recompute which nodes pass the filter
    // and re-render the visible graph accordingly.
    let broadcast_payload = node_filter_broadcast(
        &settings,
        &auth.pubkey,
        chrono::Utc::now().timestamp_millis(),
    );
    if let Ok(msg_str) = serde_json::to_string(&broadcast_payload) {
        state.client_manager_addr.do_send(BroadcastMessage {
            message: msg_str,
            audience: BroadcastAudience::Everyone,
        });
        info!("Node filter settings change broadcast sent to connected clients");
    }

    info!(
        "Node filter settings updated and persisted for user {}: enabled={}, quality_threshold={}",
        auth.pubkey, settings.enabled, settings.quality_threshold
    );
    HttpResponse::Ok().json(&settings)
}

// ============================================================================
// Quality Gate Settings Routes
// ============================================================================

/// The `settingsUpdated` frame for a node-filter write. The receiver replaces its whole
/// `nodeFilter` object with `settings`, so the payload is the stored document itself
/// (serialised from [`NodeFilterSettings`]): a field cannot be left out and wiped on the other
/// sessions, as `maxNodes` was (ADR-2192).
pub(crate) fn node_filter_broadcast(
    settings: &NodeFilterSettings,
    updated_by: &str,
    timestamp_ms: i64,
) -> serde_json::Value {
    serde_json::json!({
        "type": "settingsUpdated",
        "category": "nodeFilter",
        "settings": serde_json::to_value(settings).unwrap_or_default(),
        "updatedBy": updated_by,
        "timestamp": timestamp_ms
    })
}

/// GET /api/settings/quality-gates
/// Loads quality gate settings from SQLite repository, falling back to defaults.
pub async fn get_quality_gate_settings(
    state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    _auth: OptionalAuth,
) -> impl Responder {
    let gates = match settings_repo.get_setting("quality_gates").await {
        Ok(Some(crate::ports::settings_repository::SettingValue::Json(json))) => {
            serde_json::from_value::<QualityGateSettings>(json).unwrap_or_else(|e| {
                warn!(
                    "Failed to parse stored quality gate settings, returning defaults: {}",
                    e
                );
                QualityGateSettings::default()
            })
        }
        Ok(_) => QualityGateSettings::default(),
        Err(e) => {
            warn!(
                "Failed to load quality gate settings from repository: {}",
                e
            );
            QualityGateSettings::default()
        }
    };
    HttpResponse::Ok().json(with_stored_layout_mode(&state, gates).await)
}

/// The simulation parameters a quality-gate write puts into effect: the stored physics with the
/// compute mode from `gpu_acceleration` (0 = Basic/CPU, 2 = Advanced/GPU). `enabled` stays the
/// stored value: it is the user's freeze switch, and a quality-gate write must not move it.
pub(crate) fn quality_gate_sim_params(
    physics: &PhysicsSettings,
    gates: &QualityGateSettings,
) -> crate::models::simulation_params::SimulationParams {
    let mut params: crate::models::simulation_params::SimulationParams = physics.into();
    params.compute_mode = if gates.gpu_acceleration { 2 } else { 0 };
    params
}

/// PUT /api/settings/quality-gates
/// Accepts partial JSON updates -- missing fields retain their persisted or default values.
/// Returns updated state (QE Fix #2). Persists to SQLite repository.
pub async fn update_quality_gate_settings(
    state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    body: web::Json<serde_json::Value>,
    auth: AuthenticatedUser,
) -> impl Responder {
    // Load current persisted settings as the merge base (instead of hardcoded defaults)
    let current_settings = match settings_repo.get_setting("quality_gates").await {
        Ok(Some(crate::ports::settings_repository::SettingValue::Json(json))) => {
            serde_json::from_value::<QualityGateSettings>(json).unwrap_or_default()
        }
        _ => QualityGateSettings::default(),
    };

    let mut settings = current_settings;
    let current_json = serde_json::to_value(&settings).unwrap_or_default();
    let persisted_echo = settings.layout_mode.clone();
    let named_layout = body
        .get("layoutMode")
        .and_then(|v| v.as_str())
        .map(str::to_owned);

    if let (serde_json::Value::Object(mut base), serde_json::Value::Object(patch)) =
        (current_json, body.into_inner())
    {
        for (k, v) in patch {
            base.insert(k, v);
        }
        match serde_json::from_value::<QualityGateSettings>(serde_json::Value::Object(base)) {
            Ok(merged) => settings = merged,
            Err(e) => {
                warn!("Quality gate settings merge failed: {}", e);
                return HttpResponse::BadRequest().json(ErrorResponse {
                    error: format!("Invalid settings value: {}", e),
                });
            }
        }
    }

    // Validate before persisting
    if let Err(validation_err) = validate_quality_gate_settings(&settings) {
        warn!(
            "Quality gate settings validation failed: {}",
            validation_err
        );
        return HttpResponse::BadRequest().json(ErrorResponse {
            error: format!("Validation failed: {}", validation_err),
        });
    }

    // Persist to SQLite
    let settings_json = match serde_json::to_value(&settings) {
        Ok(json) => json,
        Err(e) => {
            error!("Failed to serialize quality gate settings: {}", e);
            return HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to serialize quality gate settings: {}", e),
            });
        }
    };

    if let Err(e) = settings_repo
        .set_setting(
            "quality_gates",
            crate::ports::settings_repository::SettingValue::Json(settings_json),
            Some("Quality gate settings for feature toggles and performance thresholds"),
        )
        .await
    {
        error!("Failed to persist quality gate settings: {}", e);
        return HttpResponse::InternalServerError().json(ErrorResponse {
            error: format!("Failed to persist quality gate settings: {}", e),
        });
    }

    info!(
        "User {} updated quality gate settings: gpu={}, reasoning={}, domain_roots={}, inferred_edges={}, layout={}",
        auth.pubkey,
        settings.gpu_acceleration,
        settings.ontology_reasoning,
        settings.materialise_domain_roots,
        settings.materialise_inferred_edges,
        settings.layout_mode
    );

    // ADR-2140: the layout mode is `physics.layoutMode`. A client that still names it here (the
    // field is kept on the wire for compatibility) makes this a physics write, through the one
    // write path, before the propagation below reads the stored physics back.
    let stored_mode = stored_physics(&state)
        .await
        .map(|p| p.layout_mode)
        .unwrap_or_default();
    // A body that merely echoes the stored mode back changes nothing (see
    // `layout_mode_to_forward`); a non-string value failed the merge above.
    if let Some(named) =
        layout_mode_to_forward(named_layout.as_deref(), stored_mode, &persisted_echo)
    {
        match visionclaw_domain::types::layout::LayoutMode::from_quality_gate_str(&named) {
            Some(mode) => {
                let patch = serde_json::json!({ "layoutMode": mode });
                if let Err(e) =
                    apply_physics_patch(&state, settings_repo.get_ref(), patch, &auth.pubkey).await
                {
                    return e.into_response();
                }
            }
            // validate_quality_gate_settings has already refused this; defend anyway.
            None => {
                return HttpResponse::BadRequest().json(ErrorResponse {
                    error: format!("unknown layout mode '{}'", named),
                });
            }
        }
    }

    // Propagate GPU-affecting quality gate changes to the physics engine.
    // Fetch current physics from the settings actor so SimulationParams is built
    // from the authoritative snapshot, then overlay quality-gate fields.
    match state.settings_addr.send(GetSettings).await {
        Ok(Ok(full_settings)) => {
            let physics = &full_settings.visualisation.graphs.knowledge.physics;
            let sim_params = quality_gate_sim_params(physics, &settings);

            // The layout mode is not applied here: it is the stored `physics.layoutMode`
            // (ADR-2140), already part of `sim_params`, and a quality-gate PUT that names a
            // layout mode writes it through `apply_physics_patch` above. This overlay no
            // longer forces SSSP on or floors centre gravity, SSSP strength or cluster
            // strength: the device holds what is stored.

            let update_msg = UpdateSimulationParams { params: sim_params };

            if let Some(gpu_addr) = state.get_gpu_compute_addr().await {
                if let Err(e) = gpu_addr.send(update_msg.clone()).await {
                    error!("Quality gates: failed to propagate SimulationParams to ForceComputeActor: {}", e);
                }
                let compute_mode = if settings.gpu_acceleration {
                    ComputeMode::Advanced
                } else {
                    ComputeMode::Basic
                };
                if let Err(e) = gpu_addr.send(SetComputeMode { mode: compute_mode }).await {
                    error!(
                        "Quality gates: failed to propagate ComputeMode to ForceComputeActor: {}",
                        e
                    );
                }
            }

            if let Err(e) = state.graph_service_addr.send(update_msg).await {
                error!(
                    "Quality gates: failed to propagate SimulationParams to GraphServiceActor: {}",
                    e
                );
            }

            info!(
                "Quality gates propagated to physics engine: gpu={}, compute_mode={}, layout={}",
                settings.gpu_acceleration,
                if settings.gpu_acceleration {
                    "Advanced"
                } else {
                    "Basic"
                },
                settings.layout_mode
            );

            // The ontology constraints are not a quality gate any more: they are the stored
            // physics keys `ontologyConstraintsEnabled` / `ontologyConstraintStrength`
            // (ADR-2192), applied by the physics write path.
        }
        Ok(Err(e)) => {
            warn!(
                "Quality gates persisted but failed to read settings for propagation: {}",
                e
            );
        }
        Err(e) => {
            warn!(
                "Quality gates persisted but settings actor unreachable for propagation: {}",
                e
            );
        }
    }

    HttpResponse::Ok().json(with_stored_layout_mode(&state, settings).await)
}

// ============================================================================
// Visual Settings Routes (opaque JSON blob for client visual settings)
// ============================================================================

/// Recursively deep-merge `patch` into `base`. Values in `patch` take priority.
/// Both must be JSON objects; non-object values in `patch` replace `base` wholesale.
fn deep_merge_json(base: &mut serde_json::Value, patch: serde_json::Value) {
    if let (serde_json::Value::Object(base_map), serde_json::Value::Object(patch_map)) =
        (base, patch)
    {
        for (key, value) in patch_map {
            let entry = base_map.entry(key).or_insert(serde_json::Value::Null);
            if value.is_object() && entry.is_object() {
                deep_merge_json(entry, value);
            } else {
                *entry = value;
            }
        }
    }
}

/// Apply a partial physics patch onto the stored document.
///
/// Nested objects are merged DEEPLY. The merge used to replace each top-level key, so a patch of
/// `{"semantic":{"dag":{"levelAttraction":0.1}}}` replaced the whole `semantic` object and serde
/// refilled every other force from its default: one slider silently reset the rest. Returns
/// `Ok(None)` when either side is not a JSON object (nothing to merge).
pub(crate) fn merge_physics_patch(
    current: serde_json::Value,
    patch: serde_json::Value,
) -> Result<Option<PhysicsSettings>, serde_json::Error> {
    let (serde_json::Value::Object(_), serde_json::Value::Object(patch)) =
        (&current, patch.clone())
    else {
        return Ok(None);
    };
    let mut base = current;
    // Normalize incoming keys: map common aliases (snake_case, legacy names) to the canonical
    // camelCase field names used by PhysicsSettings.
    let mut patch = normalize_physics_keys(patch);
    // ADR-2140: a layout mode is strict on write. The stored field reads leniently (a bad value
    // on load is logged and defaulted), so an unknown mode must be refused here, before the
    // merge, or it would be accepted and silently stored as the default. Either vocabulary is
    // accepted and the stored form is always the serde name.
    if let Some(raw) = patch.get("layoutMode") {
        let mode = raw
            .as_str()
            .and_then(visionclaw_domain::types::layout::LayoutMode::parse)
            .ok_or_else(|| {
                <serde_json::Error as serde::de::Error>::custom(format!(
                    "layoutMode {raw} is not a layout mode (expected one of forceDirected, \
                     hierarchical, radial, spectral, temporal, clustered, dagLeftRight, \
                     typeClustering, or a quality-gate name such as dag-topdown)"
                ))
            })?;
        patch.insert("layoutMode".to_string(), serde_json::to_value(mode)?);
    }
    deep_merge_json(&mut base, serde_json::Value::Object(patch));
    serde_json::from_value::<PhysicsSettings>(base).map(Some)
}

/// The visual document as stored, with the keys whose unit changed (ADR-2272) filled from the old
/// ones where they are missing. An absent or unreadable document is an empty one.
async fn stored_visual(settings_repo: &SqliteSettingsRepository) -> serde_json::Value {
    let mut visual = match settings_repo.get_setting("visual").await {
        Ok(Some(SettingValue::Json(json))) if json.is_object() => json,
        Ok(_) => serde_json::json!({}),
        Err(e) => {
            warn!("Failed to load visual settings from repository: {}", e);
            serde_json::json!({})
        }
    };
    visual_conversions::fill_new_keys(&mut visual);
    visual
}

/// Merge a write into the stored visual document. The document is otherwise opaque: a key this
/// server does not know is stored as it is. The headset's settings have their range held here
/// (ADR-2271); a refused write changes nothing. Keys that no longer count are left out (ADR-2272),
/// so an older browser tab cannot change what they once meant.
fn merge_visual_patch(
    current: &mut serde_json::Value,
    mut patch: serde_json::Value,
) -> Result<(), String> {
    visionclaw_domain::types::headset_config::check_visual_patch(&patch)?;
    let dropped = visual_conversions::drop_old_keys(&mut patch);
    if !dropped.is_empty() {
        info!("Visual settings write from an older client: {dropped:?} no longer count");
    }
    visual_conversions::ready_for_patch(current, &patch);
    deep_merge_json(current, patch);
    Ok(())
}

/// GET /api/settings/visual
/// Returns the stored visual settings blob (glow, hologram, graphTypeVisuals,
/// gemMaterial, sceneEffects, clusterHulls, animations, interaction, nodes, edges, labels).
/// Falls back to empty object if nothing stored yet.
pub async fn get_visual_settings(
    _state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    _auth: OptionalAuth,
) -> impl Responder {
    HttpResponse::Ok().json(stored_visual(&settings_repo).await)
}

/// PUT /api/settings/visual
/// Accepts partial JSON updates — deep merges with currently stored values.
/// This is the persistence endpoint for all client-only visual settings.
pub async fn update_visual_settings(
    state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    body: web::Json<serde_json::Value>,
    auth: AuthenticatedUser,
) -> impl Responder {
    info!("User {} updating visual settings", auth.pubkey);

    let patch = body.into_inner();
    if !patch.is_object() {
        return HttpResponse::BadRequest().json(ErrorResponse {
            error: "Visual settings must be a JSON object".to_string(),
        });
    }

    // Load current stored settings as merge base
    let mut current = stored_visual(&settings_repo).await;
    if let Err(error) = merge_visual_patch(&mut current, patch) {
        return HttpResponse::BadRequest().json(ErrorResponse { error });
    }

    // Persist merged result to SQLite
    if let Err(e) = settings_repo.set_setting(
        "visual",
        SettingValue::Json(current.clone()),
        Some("Client visual settings (glow, hologram, graphTypeVisuals, nodes, edges, labels, etc.)"),
    ).await {
        error!("Failed to persist visual settings: {}", e);
        return HttpResponse::InternalServerError().json(ErrorResponse {
            error: format!("Failed to persist visual settings: {}", e),
        });
    }

    info!(
        "Visual settings updated and persisted for user {}",
        auth.pubkey
    );
    // ADR-2047: every write tells the other sessions. The visual bucket was
    // missed, so an edit made by the settings assistant or another browser
    // (edge opacity, glow, labels) never reached an open session.
    broadcast_settings_change(&state, "visual", &auth.pubkey);
    HttpResponse::Ok().json(current)
}

/// The maps of the visual document whose keys may be absent ("not set"), so one may be deleted.
/// Everything else has a value, and a new one replaces it.
const UNSETTABLE_VISUAL_MAPS: [&str; 1] = ["rendering.agentColors."];

/// Take one key of an unsettable map out of the document. The map itself stays, empty if need be,
/// so that a reader can tell "nothing set" from "never stored". `Ok(false)` when it was not there.
fn unset_visual_key(current: &mut serde_json::Value, key: &str) -> Result<bool, String> {
    let name = UNSETTABLE_VISUAL_MAPS
        .iter()
        .find_map(|map| key.strip_prefix(map))
        .filter(|name| !name.is_empty() && !name.contains('.'));
    let Some(name) = name else {
        return Err(format!("'{key}' cannot be unset"));
    };
    let pointer = format!("/{}", key[..key.len() - name.len() - 1].replace('.', "/"));
    Ok(current
        .pointer_mut(&pointer)
        .and_then(serde_json::Value::as_object_mut)
        .and_then(|map| map.remove(name))
        .is_some())
}

/// The visual document without `key`, stored if that changed it. The flag says whether it did.
async fn unset_stored_visual(
    settings_repo: &SqliteSettingsRepository,
    key: &str,
) -> Result<(serde_json::Value, bool), HttpResponse> {
    let mut current = stored_visual(settings_repo).await;
    let removed = unset_visual_key(&mut current, key)
        .map_err(|error| HttpResponse::BadRequest().json(ErrorResponse { error }))?;
    if removed {
        settings_repo
            .set_setting("visual", SettingValue::Json(current.clone()), None)
            .await
            .map_err(|e| {
                error!("Failed to persist visual settings: {}", e);
                HttpResponse::InternalServerError().json(ErrorResponse {
                    error: format!("Failed to persist visual settings: {}", e),
                })
            })?;
    }
    Ok((current, removed))
}

/// DELETE /api/settings/visual/{key}
/// Puts one stored visual setting back to "not set". `key` is the dotted key in the document.
/// The same access rule as writing it.
pub async fn delete_visual_setting(
    state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    key: web::Path<String>,
    auth: AuthenticatedUser,
) -> impl Responder {
    info!("User {} unsetting visual setting {}", auth.pubkey, key);
    match unset_stored_visual(&settings_repo, &key).await {
        Ok((current, removed)) => {
            if removed {
                broadcast_settings_change(&state, "visual", &auth.pubkey);
            }
            HttpResponse::Ok().json(current)
        }
        Err(refusal) => refusal,
    }
}

// ============================================================================
// All Settings Route
// ============================================================================

/// GET /api/settings/all
/// Returns global settings for anonymous users, or user-specific settings for authenticated users
pub async fn get_all_settings(
    state: web::Data<AppState>,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    auth: OptionalAuth,
) -> impl Responder {
    use crate::adapters::sqlite_settings_repository::CURRENT_OWNER_PUBKEY;
    // Per-user layered resolution (ADR-11 §D5): scope the repository reads to
    // the authenticated owner so a user's own overrides win, falling back to
    // the global layer (owner_pubkey = ''). Anonymous requests resolve the
    // global layer only. The layered SELECT lives in SqliteSettingsRepository
    // (`owner_pubkey = ?2 OR owner_pubkey = ''`), so scoping the task-local is
    // all the handler needs to do.
    match auth.0 {
        Some(user) => {
            info!("GET /api/settings/all (per-user layer for {})", user.pubkey);
            CURRENT_OWNER_PUBKEY
                .scope(
                    Some(user.pubkey),
                    get_all_from_actor(&state, &settings_repo),
                )
                .await
        }
        None => {
            info!("GET /api/settings/all (global layer, anonymous)");
            get_all_from_actor(&state, &settings_repo).await
        }
    }
}

async fn get_all_from_actor(
    state: &web::Data<AppState>,
    settings_repo: &web::Data<Arc<SqliteSettingsRepository>>,
) -> HttpResponse {
    match state.settings_addr.send(GetSettings).await {
        Ok(Ok(full_settings)) => {
            // Load persisted settings from SQLite repository (ADR-11), falling back to actor/defaults
            let physics = match settings_repo.get_setting("physics").await {
                Ok(Some(SettingValue::Json(json))) => {
                    serde_json::from_value::<PhysicsSettings>(json)
                        .unwrap_or(full_settings.visualisation.graphs.knowledge.physics)
                }
                _ => full_settings.visualisation.graphs.knowledge.physics,
            };

            let constraints = match settings_repo.get_setting("constraints").await {
                Ok(Some(SettingValue::Json(json))) => {
                    serde_json::from_value::<ConstraintSettings>(json).unwrap_or_default()
                }
                _ => ConstraintSettings::default(),
            };

            let node_filter = match settings_repo.get_setting("node_filter").await {
                Ok(Some(SettingValue::Json(json))) => {
                    serde_json::from_value::<NodeFilterSettings>(json).unwrap_or_default()
                }
                _ => NodeFilterSettings::default(),
            };

            let quality_gates = match settings_repo.get_setting("quality_gates").await {
                Ok(Some(SettingValue::Json(json))) => {
                    serde_json::from_value::<QualityGateSettings>(json).unwrap_or_default()
                }
                _ => QualityGateSettings::default(),
            };

            let visual = stored_visual(&settings_repo).await;

            let all = AllSettings {
                physics,
                constraints,
                rendering: full_settings.visualisation.rendering,
                node_filter,
                quality_gates,
                visual,
            };
            HttpResponse::Ok().json(all)
        }
        Ok(Err(e)) => {
            error!("Failed to get all settings: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to get all settings: {}", e),
            })
        }
        Err(e) => {
            error!("Failed to get all settings: {}", e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to get all settings: {}", e),
            })
        }
    }
}

// ============================================================================
// User Filter Routes
// ============================================================================

/// Storage key for the per-user node visibility filter. The owner layer of the
/// `settings` table (ADR-11 §D5) namespaces this per authenticated pubkey, so a
/// single key resolves to distinct rows per user.
const USER_FILTER_KEY: &str = "user_filter";

/// GET /api/user/filter
/// Reads the authenticated user's persisted filter from SQLite (ADR-11 §D5),
/// scoping the layered read to the caller's owner layer. Falls back to the
/// default filter when the user has never stored one.
pub async fn get_user_filter(
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    auth: AuthenticatedUser,
) -> impl Responder {
    use crate::adapters::sqlite_settings_repository::CURRENT_OWNER_PUBKEY;

    let repo = settings_repo.get_ref().clone();
    let owner = auth.pubkey.clone();
    let stored = CURRENT_OWNER_PUBKEY
        .scope(Some(owner), async move {
            repo.get_setting(USER_FILTER_KEY).await
        })
        .await;

    match stored {
        Ok(Some(SettingValue::Json(json))) => match serde_json::from_value::<UserFilter>(json) {
            Ok(mut filter) => {
                filter.pubkey = auth.pubkey.clone();
                info!(
                    "GET /api/user/filter served persisted filter for user {}",
                    auth.pubkey
                );
                HttpResponse::Ok().json(filter)
            }
            Err(e) => {
                warn!(
                    "Stored user filter for {} failed to deserialize ({}); returning default",
                    auth.pubkey, e
                );
                let filter = UserFilter {
                    pubkey: auth.pubkey.clone(),
                    ..Default::default()
                };
                HttpResponse::Ok().json(filter)
            }
        },
        Ok(_) => {
            info!(
                "GET /api/user/filter no stored filter for user {}; returning default",
                auth.pubkey
            );
            let filter = UserFilter {
                pubkey: auth.pubkey.clone(),
                ..Default::default()
            };
            HttpResponse::Ok().json(filter)
        }
        Err(e) => {
            error!("Failed to read user filter for {}: {}", auth.pubkey, e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to read user filter: {}", e),
            })
        }
    }
}

/// PUT /api/user/filter
/// Persists the authenticated user's filter to SQLite (ADR-11 §D5), scoping the
/// write to the caller's owner layer so `GET /api/user/filter` round-trips it.
pub async fn update_user_filter(
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
    body: web::Json<UserFilter>,
    auth: AuthenticatedUser,
) -> impl Responder {
    use crate::adapters::sqlite_settings_repository::CURRENT_OWNER_PUBKEY;

    let mut filter = body.into_inner();
    filter.pubkey = auth.pubkey.clone();

    let filter_json = match serde_json::to_value(&filter) {
        Ok(v) => v,
        Err(e) => {
            error!("Failed to serialize user filter for {}: {}", auth.pubkey, e);
            return HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to serialize user filter: {}", e),
            });
        }
    };

    let repo = settings_repo.get_ref().clone();
    let owner = auth.pubkey.clone();
    let persisted = CURRENT_OWNER_PUBKEY
        .scope(Some(owner), async move {
            repo.set_setting(
                USER_FILTER_KEY,
                SettingValue::Json(filter_json),
                Some("Per-user node visibility filter (ADR-11 §D5)"),
            )
            .await
        })
        .await;

    match persisted {
        Ok(()) => {
            info!("PUT /api/user/filter persisted for user {}", auth.pubkey);
            HttpResponse::Ok().json(filter)
        }
        Err(e) => {
            error!("Failed to persist user filter for {}: {}", auth.pubkey, e);
            HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to persist user filter: {}", e),
            })
        }
    }
}

// ============================================================================
// Profile Management Routes
// ============================================================================

/// POST /api/settings/profiles
pub async fn save_profile(
    _state: web::Data<AppState>,
    body: web::Json<SaveProfileRequest>,
    auth: AuthenticatedUser,
) -> impl Responder {
    info!(
        "User {} saving settings profile: {}",
        auth.pubkey, body.name
    );
    HttpResponse::Created().json(ProfileIdResponse { id: 1 })
}

/// GET /api/settings/profiles/{id}
pub async fn load_profile(
    _state: web::Data<AppState>,
    path: web::Path<i64>,
    _auth: OptionalAuth,
) -> impl Responder {
    let profile_id = path.into_inner();
    info!("Loading settings profile: {}", profile_id);
    HttpResponse::NotFound().json(ErrorResponse {
        error: "Profile not found".to_string(),
    })
}

/// GET /api/settings/profiles
pub async fn list_profiles(_state: web::Data<AppState>, _auth: OptionalAuth) -> impl Responder {
    HttpResponse::Ok().json(Vec::<crate::settings::models::SettingsProfile>::new())
}

/// DELETE /api/settings/profiles/{id}
pub async fn delete_profile(
    _state: web::Data<AppState>,
    path: web::Path<i64>,
    auth: AuthenticatedUser,
) -> impl Responder {
    let profile_id = path.into_inner();
    info!(
        "User {} deleting settings profile: {}",
        auth.pubkey, profile_id
    );
    HttpResponse::Ok().finish()
}

// ============================================================================
// Physics Reset Layout
// ============================================================================

/// The document a layout reset writes: the canonical defaults with the mode of the stored
/// document, or the default mode when the store cannot answer. The ontology-constraint on/off
/// switch is kept too (ADR-2192): like the mode it is an operator choice, not a tuning value,
/// and an operator who switched the constraints off and then reset a collapsed layout must not
/// get them back. Their strength is tuning and resets. The freeze switch (`enabled`) is kept for
/// the same reason: only the switch itself ends a freeze, so a reset of a frozen layout places the
/// nodes afresh and leaves them still.
pub(crate) fn reset_document_for(stored: Option<&PhysicsSettings>) -> PhysicsSettings {
    let mut doc = reset_document(stored.map(|p| p.layout_mode).unwrap_or_default());
    if let Some(p) = stored {
        doc.ontology_constraints_enabled = p.ontology_constraints_enabled;
        doc.enabled = p.enabled;
    }
    doc
}

/// Put `physics` into the settings actor's in-memory document. The next physics patch and the next
/// quality-gate write both build on that copy, so one left behind the store would bring back the
/// values a reset has just replaced.
async fn mirror_physics_in_memory(state: &AppState, physics: &PhysicsSettings) {
    let mut settings = match state.settings_addr.send(GetSettings).await {
        Ok(Ok(settings)) => settings,
        Ok(Err(e)) => return warn!("Layout reset: settings actor not updated: {}", e),
        Err(e) => return warn!("Layout reset: settings actor unreachable: {}", e),
    };
    settings.visualisation.graphs.knowledge.physics = physics.clone();
    match state.settings_addr.send(UpdateSettings { settings }).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => warn!("Layout reset: settings actor not updated: {}", e),
        Err(e) => warn!("Layout reset: settings actor unreachable: {}", e),
    }
}

/// The canonical physics defaults for a layout reset, keeping the active layout mode.
pub(crate) fn reset_document(
    active_mode: visionclaw_domain::types::layout::LayoutMode,
) -> PhysicsSettings {
    PhysicsSettings {
        layout_mode: active_mode,
        ..PhysicsSettings::default()
    }
}

/// POST /api/settings/physics/reset-layout
/// Re-randomizes all node positions to a uniform sphere, resets physics to safe
/// defaults, and triggers full reheat. Use when the graph has exploded or converged
/// to an unusable state.
pub async fn reset_layout(
    state: web::Data<AppState>,
    _auth: AuthenticatedUser,
    settings_repo: web::Data<Arc<SqliteSettingsRepository>>,
) -> impl Responder {
    info!("Reset layout requested — sending ResetPositions + canonical physics defaults");

    // ADR-2272: a row the start could not archive is not written over unarchived.
    if let Err(e) =
        crate::actors::gpu::physics_restore::keep_row_before_write(settings_repo.get_ref().as_ref())
            .await
    {
        error!("Layout not reset, the stored physics settings could not be archived: {e}");
        return HttpResponse::InternalServerError().json(ErrorResponse {
            error: "Nothing was changed: the stored physics settings could not be archived first"
                .to_string(),
        });
    }

    // 1. Re-apply the canonical physics defaults (the single source of truth)
    // before re-randomizing positions. No hand-coded literals: PhysicsSettings::
    // default() carries enable_dual_disc_layout=false
    // (natural fully-3D layout by default; dual-disc is opt-in). The layout mode is not a
    // tuning value: a reset re-settles in the mode that is active, as it did when the
    // compute actor held the mode itself (ADR-2140).
    let stored_before = stored_physics(&state).await;
    let reset_physics = reset_document_for(stored_before.as_ref());
    // A reset keeps the constraint switch and resets their strength (ADR-2192).
    if let Err(e) = apply_ontology_constraint_policy(&state, &reset_physics).await {
        warn!(
            "Layout reset: ontology-constraint policy not applied: {}",
            e
        );
    }
    let sim_params: crate::models::simulation_params::SimulationParams = (&reset_physics).into();
    info!(
        "Reset physics from canonical default (axis_compression_z={}, enable_dual_disc_layout={}, repel_k={}, center_gravity_k={})",
        sim_params.axis_compression_z,
        sim_params.enable_dual_disc_layout,
        sim_params.repel_k,
        sim_params.center_gravity_k
    );
    let update_msg = UpdateSimulationParams { params: sim_params };

    if let Some(gpu_addr) = state.get_gpu_compute_addr().await {
        if let Err(e) = gpu_addr.send(update_msg.clone()).await {
            warn!(
                "Failed to send canonical physics defaults to ForceComputeActor: {}",
                e
            );
        }
    }
    if let Err(e) = state.graph_service_addr.send(update_msg).await {
        warn!(
            "Failed to propagate canonical physics to GraphServiceSupervisor: {}",
            e
        );
    }

    // Persist the canonical default to SQLite so the persisted store and the live
    // GPU actor cannot diverge after a reset. Same set_setting("physics")
    // pattern as update_physics_settings.
    match serde_json::to_value(&reset_physics) {
        Ok(physics_json) => {
            if let Err(e) = settings_repo
                .set_setting(
                    "physics",
                    SettingValue::Json(physics_json),
                    Some("Physics simulation settings (canonical default, layout reset)"),
                )
                .await
            {
                warn!(
                    "Failed to persist canonical physics to SQLite on reset: {}",
                    e
                );
            } else {
                info!("Persisted canonical physics default to SQLite on reset");
                mirror_physics_in_memory(&state, &reset_physics).await;
            }
        }
        Err(e) => warn!(
            "Failed to serialize canonical physics for persistence on reset: {}",
            e
        ),
    }

    // 2. Re-randomize positions on GPU
    if let Some(gpu_addr) = state.get_gpu_compute_addr().await {
        if let Err(e) = gpu_addr.send(ResetPositions).await {
            error!("Failed to send ResetPositions to ForceComputeActor: {}", e);
            return HttpResponse::InternalServerError().json(ErrorResponse {
                error: format!("Failed to reset layout: {}", e),
            });
        }
        info!("ResetPositions sent successfully");
    } else {
        error!("ForceComputeActor not available to handle ResetPositions");
        return HttpResponse::ServiceUnavailable().json(ErrorResponse {
            error: "GPU physics not available — ForceComputeActor not initialized".to_string(),
        });
    }

    // Tell connected clients the physics settings changed (reset to canonical defaults);
    // without this their sliders kept showing the pre-reset values.
    broadcast_settings_change(&state, "physics", "reset-layout");

    // 3. Force-resume physics so the new layout starts settling
    if let Err(e) = state
        .graph_service_addr
        .send(ForceResumePhysics {
            reason: "Layout reset via API".to_string(),
        })
        .await
    {
        warn!("Failed to send ForceResumePhysics after reset: {}", e);
    }

    HttpResponse::Ok().json(serde_json::json!({
        "status": "ok",
        "message": "Layout reset — positions re-randomized, physics reset to canonical defaults (close dual-disc), persisted to SQLite, full reheat triggered"
    }))
}

// ============================================================================
// Route Configuration
// ============================================================================

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    log::info!("Configuring settings routes (unified via OptimizedSettingsActor)");

    cfg.route("physics", web::get().to(get_physics_settings))
        .route("physics", web::put().to(update_physics_settings))
        .route("physics/reset-layout", web::post().to(reset_layout))
        .route("constraints", web::get().to(get_constraint_settings))
        .route("constraints", web::put().to(update_constraint_settings))
        .route("rendering", web::get().to(get_rendering_settings))
        .route("rendering", web::put().to(update_rendering_settings))
        .route("node-filter", web::get().to(get_node_filter_settings))
        .route("node-filter", web::put().to(update_node_filter_settings))
        .route("quality-gates", web::get().to(get_quality_gate_settings))
        .route("quality-gates", web::put().to(update_quality_gate_settings))
        .route("visual", web::get().to(get_visual_settings))
        .route("visual", web::put().to(update_visual_settings))
        .route("visual/{key}", web::delete().to(delete_visual_setting))
        .route("all", web::get().to(get_all_settings))
        .route("profiles", web::post().to(save_profile))
        .route("profiles", web::get().to(list_profiles))
        .route("profiles/{id}", web::get().to(load_profile))
        .route("profiles/{id}", web::delete().to(delete_profile));

    // User-specific filter settings
    cfg.service(
        web::scope("/user")
            .route("/filter", web::get().to(get_user_filter))
            .route("/filter", web::put().to(update_user_filter)),
    );

    log::info!("Settings routes configuration complete (single actor, validated PUT routes)");
}

#[cfg(test)]
mod tests {
    /// Settings audit 2026-11-06: an unknown maturity name is refused, a known one accepted.
    #[test]
    fn node_filter_validation_checks_min_maturity() {
        let mut f = crate::settings::models::NodeFilterSettings::default();
        f.min_maturity = "draft".into();
        assert!(super::validate_node_filter_settings(&f).is_ok());
        f.min_maturity = "ripe".into();
        assert!(super::validate_node_filter_settings(&f).is_err());
    }

    use super::*;

    /// ADR-2272: an older browser tab still writes the old keys. They are left out, a key the
    /// server never heard of is stored, and what is served for the new keys does not move.
    #[test]
    fn a_visual_write_from_an_old_tab_does_not_change_the_new_values() {
        let mut stored = serde_json::json!({
            "embeddingCloud": {"cloudScale": 8.0}, "edges": {"opacity": 0.075}
        });
        merge_visual_patch(
            &mut stored,
            serde_json::json!({
                "embeddingCloud": {"cloudScale": 1.0, "opacity": 0.3},
                "edges": {"opacity": 0.3},
                "neverHeardOf": {"x": 1}
            }),
        )
        .unwrap();
        assert_eq!(stored["embeddingCloud"]["radiusInGraphs"], 16.0);
        assert_eq!(
            stored["embeddingCloud"]["cloudScale"], 8.0,
            "not written again"
        );
        assert_eq!(stored["embeddingCloud"]["opacity"], 0.3);
        assert_eq!(stored["edges"]["opacity"], 0.3, "still the tubes' setting");
        assert_eq!(stored["graphView"]["overviewEdges"]["opacity"], 0.3);
        assert_eq!(stored["neverHeardOf"]["x"], 1);

        merge_visual_patch(
            &mut stored,
            serde_json::json!({"embeddingCloud": {"radiusInGraphs": 4.0}}),
        )
        .unwrap();
        assert_eq!(stored["embeddingCloud"]["radiusInGraphs"], 4.0);
    }

    /// One write can hold the headset's checked setting (ADR-2271) and a key that no longer counts
    /// (ADR-2272): refused it changes nothing at all, accepted each keeps its own rule.
    #[test]
    fn one_write_obeys_the_headsets_range_and_the_replaced_keys() {
        let mut stored = serde_json::json!({
            "headset": {"roomWidthM": 30},
            "embeddingCloud": {"cloudScale": 8.0, "radiusInGraphs": 16.0}
        });
        let before = stored.clone();
        let write = |width: u32| {
            serde_json::json!({
                "headset": {"roomWidthM": width},
                "embeddingCloud": {"cloudScale": 1.0, "opacity": 0.3}
            })
        };
        assert!(merge_visual_patch(&mut stored, write(600)).is_err());
        assert_eq!(stored, before, "a refused write changes nothing");

        merge_visual_patch(&mut stored, write(12)).unwrap();
        assert_eq!(stored["headset"]["roomWidthM"], 12);
        assert_eq!(stored["embeddingCloud"]["opacity"], 0.3);
        assert_eq!(
            stored["embeddingCloud"]["cloudScale"], 8.0,
            "not written again"
        );
        assert_eq!(stored["embeddingCloud"]["radiusInGraphs"], 16.0);
    }

    /// ADR-2179..2186: the graph-view settings live only in the opaque `visual` blob. A one-slider
    /// patch under `graphView` must merge into the nested group without dropping its siblings,
    /// and the mixed `'auto' | number` capacity must round-trip in either form.
    #[test]
    fn a_graph_view_patch_merges_into_the_visual_blob_without_dropping_siblings() {
        let mut stored = serde_json::json!({
            "glow": {"enabled": true},
            "graphView": {
                "fitTarget": "knowledge",
                "overviewEdges": {"enabled": true, "widthPx": 1, "capacity": "auto"},
                "labels": {"budget": 40, "dynamicBudget": 40, "selectedBudget": 100, "fontPx": 13}
            }
        });
        deep_merge_json(
            &mut stored,
            serde_json::json!({"graphView": {"overviewEdges": {"widthPx": 2, "capacity": 131072}}}),
        );
        let gv = &stored["graphView"];
        assert_eq!(gv["overviewEdges"]["widthPx"], 2, "the patched field");
        assert_eq!(
            gv["overviewEdges"]["capacity"], 131072,
            "a number replaces 'auto'"
        );
        assert_eq!(
            gv["overviewEdges"]["enabled"], true,
            "sibling in the same group survives"
        );
        assert_eq!(gv["fitTarget"], "knowledge", "other graphView keys survive");
        assert_eq!(gv["labels"]["budget"], 40, "other graphView groups survive");
        assert_eq!(
            stored["glow"]["enabled"], true,
            "other visual buckets survive"
        );

        deep_merge_json(
            &mut stored,
            serde_json::json!({"graphView": {"overviewEdges": {"capacity": "auto"}}}),
        );
        assert_eq!(
            stored["graphView"]["overviewEdges"]["capacity"], "auto",
            "and back to 'auto'"
        );
    }

    #[test]
    fn a_room_size_outside_its_range_is_refused_and_changes_nothing() {
        let mut stored =
            serde_json::json!({"headset": {"roomWidthM": 60}, "glow": {"enabled": true}});
        let before = stored.clone();
        let patch =
            |m: f64| serde_json::json!({"headset": {"roomWidthM": m}, "glow": {"enabled": false}});
        for bad in [5.0, 67.0, 600.0] {
            assert!(
                merge_visual_patch(&mut stored, patch(bad)).is_err(),
                "{bad}"
            );
            assert_eq!(stored, before);
        }
        for good in [6.0, 66.0] {
            assert_eq!(merge_visual_patch(&mut stored, patch(good)), Ok(()));
            assert_eq!(stored["headset"]["roomWidthM"], good);
        }
        assert_eq!(stored["glow"]["enabled"], false);
    }

    #[test]
    fn a_nested_patch_changes_only_the_field_it_names() {
        let mut stored = PhysicsSettings::default();
        stored.semantic.dag.level_attraction = 0.9;
        stored.semantic.type_cluster.cluster_radius = 321.0;
        stored.semantic.collision.collision_strength = 0.7;
        let current = serde_json::to_value(&stored).unwrap();

        // What the control panel sends for ONE slider.
        let patch = serde_json::json!({"semantic": {"typeCluster": {"clusterAttraction": 1.5}}});
        let merged = merge_physics_patch(current, patch).unwrap().unwrap();

        assert_eq!(
            merged.semantic.type_cluster.cluster_attraction, 1.5,
            "the patched field"
        );
        assert_eq!(
            merged.semantic.type_cluster.cluster_radius, 321.0,
            "sibling in the same group survives"
        );
        assert_eq!(
            merged.semantic.dag.level_attraction, 0.9,
            "other groups survive"
        );
        assert_eq!(
            merged.semantic.collision.collision_strength, 0.7,
            "other groups survive"
        );
        assert_eq!(merged.repel_k, stored.repel_k, "top-level fields survive");
    }

    #[test]
    fn a_top_level_patch_still_works_and_aliases_are_normalised() {
        let current = serde_json::to_value(PhysicsSettings::default()).unwrap();
        let merged = merge_physics_patch(current, serde_json::json!({"repelK": 77.0}))
            .unwrap()
            .unwrap();
        assert_eq!(merged.repel_k, 77.0);
    }

    #[test]
    fn a_nested_typo_in_a_patch_is_an_error_not_a_silent_no_op() {
        let current = serde_json::to_value(PhysicsSettings::default()).unwrap();
        let err = merge_physics_patch(
            current,
            serde_json::json!({"semantic": {"dag": {"level_attraction": 0.9}}}),
        )
        .expect_err("the control would otherwise do nothing and still answer 200");
        assert!(err.to_string().contains("unknown field"), "{err}");
    }

    #[test]
    fn a_non_object_patch_merges_nothing() {
        let current = serde_json::to_value(PhysicsSettings::default()).unwrap();
        assert!(merge_physics_patch(current, serde_json::json!(5))
            .unwrap()
            .is_none());
    }

    #[test]
    fn semantic_parameters_are_validated_up_front_by_the_one_central_validator() {
        let ok = PhysicsSettings::default();
        assert!(validate_for_gpu(&ok).is_ok());

        let mut nan = PhysicsSettings::default();
        nan.semantic.type_cluster.cluster_radius = f32::NAN;
        let err = validate_for_gpu(&nan).expect_err("NaN must be refused before it is stored");
        assert!(err.contains("typeCluster.clusterRadius"), "{err}");

        let mut range = PhysicsSettings::default();
        range.semantic.dag.level_attraction = 50.0;
        assert!(validate_for_gpu(&range).is_err(), "above the stored range");

        let mut order = PhysicsSettings::default();
        order.semantic.attribute_spring.rest_length_min = 400.0;
        assert!(
            validate_for_gpu(&order).is_err(),
            "inverted rest-length range"
        );
    }

    #[test]
    fn what_the_gpu_actor_rejects_is_refused_before_it_is_stored() {
        // Both checks run on a write; the route's, which walks the settings table, must not let
        // through what `SimulationParams::validate` (the actor) refuses.
        let cases: [(&str, PhysicsSettings); 4] = [
            (
                "rest_length",
                PhysicsSettings {
                    rest_length: 0.0,
                    ..PhysicsSettings::default()
                },
            ),
            (
                "rest_length",
                PhysicsSettings {
                    rest_length: -1.0,
                    ..PhysicsSettings::default()
                },
            ),
            (
                "separation_radius",
                PhysicsSettings {
                    separation_radius: -1.0,
                    ..PhysicsSettings::default()
                },
            ),
            (
                "center_gravity_k",
                PhysicsSettings {
                    center_gravity_k: -1.0,
                    ..PhysicsSettings::default()
                },
            ),
        ];
        for (field, bad) in cases {
            for refused in [
                validate_physics_settings(&bad),
                validate_for_gpu(&bad).map(|_| ()),
            ] {
                let err = refused.expect_err(field);
                assert!(err.contains(field), "{field}: {err}");
            }
        }
    }

    /// A server may hold values from before a range was checked. Another setting can still be
    /// changed, by a patch or by a client that sends the whole document back; a new bad value of
    /// the same field is refused.
    #[test]
    fn a_stored_value_out_of_range_does_not_block_other_writes() {
        let write = |stored: &PhysicsSettings, patch: serde_json::Value| {
            let new = patched_physics(stored.clone(), patch).map_err(|e| e.to_string())?;
            validate_physics_change(&new, Some(stored))?;
            validate_for_gpu(&new).map(|_| new)
        };
        let above = PhysicsSettings {
            spring_k: 900.0,
            ..PhysicsSettings::default()
        };
        let unusable = PhysicsSettings {
            rest_length: 0.0,
            separation_radius: -1.0,
            center_gravity_k: -1.0,
            ..PhysicsSettings::default()
        };
        for stored in [&above, &unusable] {
            let new = write(stored, serde_json::json!({"repelK": 77.0})).unwrap();
            assert_eq!(new.repel_k, 77.0);
        }
        // The whole document back, as the server serves it.
        let mut whole = serde_json::to_value(&above).unwrap();
        whole["repelK"] = 77.0.into();
        assert_eq!(write(&above, whole).unwrap().spring_k, 900.0, "kept");
        let (served, _) = crate::actors::gpu::physics_restore::usable_physics(unusable.clone());
        let mut whole = serde_json::to_value(&served).unwrap();
        whole["repelK"] = 77.0.into();
        assert!(write(&unusable, whole).is_ok());

        assert!(write(&above, serde_json::json!({"springK": 901.0})).is_err());
        assert!(write(&unusable, serde_json::json!({"restLength": -5.0})).is_err());
    }

    /// Numbers as one server holds them, some past the sliders of its day: another setting's
    /// write leaves each as it was, sent alone or with the whole document as it was served.
    #[test]
    fn numbers_past_the_old_sliders_survive_a_neighbours_write() {
        let numbers = serde_json::json!({
            "restLength": 221.57, "maxForce": 841.0, "maxVelocity": 419.0,
            "repelK": 135.26, "boundsSize": 1600.0, "dagLevelDistance": 80.0
        });
        let stored = patched_physics(PhysicsSettings::default(), numbers).unwrap();
        assert!(
            validate_physics_change(&stored, None).is_ok(),
            "all accepted afresh"
        );
        let (served, repaired) =
            crate::actors::gpu::physics_restore::usable_physics(stored.clone());
        assert!(repaired.is_empty());

        let mut expected = serde_json::to_value(&stored).unwrap();
        expected["springK"] = 13.0.into();
        let mut whole = serde_json::to_value(&served).unwrap();
        whole["springK"] = 13.0.into();
        for patch in [serde_json::json!({"springK": 13.0}), whole] {
            let new = patched_physics(stored.clone(), patch).unwrap();
            assert!(validate_physics_change(&new, Some(&stored)).is_ok());
            assert!(validate_for_gpu(&new).is_ok());
            assert_eq!(serde_json::to_value(&new).unwrap(), expected);
        }
    }

    #[test]
    fn defaults_pass_gpu_validation() {
        assert!(validate_for_gpu(&PhysicsSettings::default()).is_ok());
    }

    fn with_stream(chunk: u32, thr: f32, timeout: u32) -> PhysicsSettings {
        PhysicsSettings {
            stream_chunk_nodes: chunk,
            stream_move_threshold: thr,
            stream_ack_timeout_ms: timeout,
            ..PhysicsSettings::default()
        }
    }

    /// The stream settings are validated against the shared bounds, with the field named.
    #[test]
    fn stream_settings_are_validated_against_the_shared_bounds() {
        assert!(validate_physics_settings(&with_stream(2500, 0.25, 500)).is_ok());
        assert!(validate_physics_settings(&with_stream(100, 0.0, 20)).is_ok());
        assert!(validate_physics_settings(&with_stream(20000, 100.0, 10000)).is_ok());
        for (c, t, to, field) in [
            (99, 0.25, 500, "stream_chunk_nodes"),
            (20001, 0.25, 500, "stream_chunk_nodes"),
            (2500, -0.5, 500, "stream_move_threshold"),
            (2500, 100.5, 500, "stream_move_threshold"),
            (2500, 0.25, 5, "stream_ack_timeout_ms"),
            (2500, 0.25, 20000, "stream_ack_timeout_ms"),
        ] {
            let err = validate_physics_settings(&with_stream(c, t, to)).unwrap_err();
            assert!(err.contains(field), "{err}");
        }
    }

    /// ADR-2204 D5: `hierarchyAffinity` is bounded 0..=4 and its snake spelling is normalised.
    #[test]
    fn hierarchy_affinity_is_bounded_and_its_alias_normalised() {
        let with = |a: f32| PhysicsSettings {
            hierarchy_affinity: a,
            ..PhysicsSettings::default()
        };
        assert!(validate_physics_settings(&with(0.0)).is_ok());
        assert!(validate_physics_settings(&with(4.0)).is_ok());
        for bad in [-0.1, 4.1, f32::NAN] {
            let err = validate_physics_settings(&with(bad)).unwrap_err();
            assert!(err.contains("hierarchy_affinity"), "{err}");
        }
        let mut patch = serde_json::Map::new();
        patch.insert("hierarchy_affinity".into(), serde_json::json!(1.0));
        let n = normalize_physics_keys(patch);
        assert!(n.contains_key("hierarchyAffinity"));
    }

    /// Values the detector cannot run are refused; values stored before that are repaired, so they
    /// do not block the next edit.
    #[test]
    fn detector_settings_are_bounded_and_stored_ones_repaired() {
        let with = |algorithm: &str, resolution: f32, iterations: u32| PhysicsSettings {
            clustering_algorithm: algorithm.into(),
            clustering_resolution: resolution,
            clustering_iterations: iterations,
            ..PhysicsSettings::default()
        };
        for good in [
            with("leiden", 0.1, 1),
            with("louvain", 10.0, 1000),
            with("Leiden", 1.0, 50),
        ] {
            assert!(validate_physics_settings(&good).is_ok());
        }
        for (bad, field) in [
            (with("bogus", 1.0, 50), "clustering_algorithm"),
            (with("", 1.0, 50), "clustering_algorithm"),
            (with("leiden", -5.0, 50), "clustering_resolution"),
            (with("leiden", 0.0, 50), "clustering_resolution"),
            (with("leiden", 1.0e9, 50), "clustering_resolution"),
            (with("leiden", 1.0, 0), "clustering_iterations"),
            (with("leiden", 1.0, 4_000_000_000), "clustering_iterations"),
        ] {
            let err = validate_physics_settings(&bad).unwrap_err();
            assert!(err.contains(field), "{err}");
            // Stored earlier, it does not stand in the way of another setting; sent now, it is
            // refused.
            let edited = patched_physics(bad, serde_json::json!({"repelK": 77.0})).unwrap();
            assert_eq!(edited.repel_k, 77.0);
            assert!(validate_physics_settings(&edited).is_ok());
        }
    }

    /// Every value the Physics panel can send is accepted, and a refusal names the field, the
    /// value and the range.
    #[test]
    fn the_panel_detector_values_are_accepted_and_refusals_say_why() {
        for algorithm in ["leiden", "louvain"] {
            // The resolution slider: 0.1 to 5.0 in steps of 0.1, accumulated as a browser does.
            let mut value = 0.1f64;
            while value <= 5.0 + 1e-9 {
                let p = PhysicsSettings {
                    clustering_algorithm: algorithm.into(),
                    clustering_resolution: value as f32,
                    ..PhysicsSettings::default()
                };
                assert!(validate_physics_settings(&p).is_ok(), "{algorithm} {value}");
                value += 0.1;
            }
        }
        let bad = PhysicsSettings {
            clustering_algorithm: "spectral".into(),
            clustering_resolution: 12.5,
            clustering_iterations: 2000,
            ..PhysicsSettings::default()
        };
        let err = validate_physics_settings(&bad).unwrap_err();
        for part in [
            "clustering_resolution must be between 0.1 and 10 (got 12.5)",
            "clustering_iterations must be between 1 and 1000 (got 2000)",
            "clustering_algorithm must be one of leiden, louvain (got \"spectral\")",
        ] {
            assert!(err.contains(part), "{err}");
        }
    }

    /// ADR-2204 D3: the weighting settings are bounded so that `wMin ≤ 1 ≤ wMax` always holds,
    /// the defaults validate, and their snake spellings are normalised.
    #[test]
    fn weighting_settings_are_bounded_and_their_aliases_normalised() {
        let with = |f: &dyn Fn(&mut PhysicsSettings)| {
            let mut s = PhysicsSettings::default();
            f(&mut s);
            validate_physics_settings(&s)
        };
        assert!(with(&|_| {}).is_ok());
        assert!(with(&|s| {
            s.hub_damping = 2.0;
            s.weight_min = 0.01;
            s.weight_max = 100.0;
        })
        .is_ok());
        for (name, f) in [
            (
                "hub_damping",
                (&|s: &mut PhysicsSettings| s.hub_damping = -0.1) as &dyn Fn(&mut PhysicsSettings),
            ),
            ("hub_damping", &|s| s.hub_damping = 2.1),
            ("weight_min", &|s| s.weight_min = 1.1),
            ("weight_min", &|s| s.weight_min = 0.0),
            ("weight_max", &|s| s.weight_max = 0.9),
            ("weight_max", &|s| s.weight_max = f32::NAN),
        ] {
            let err = with(f).unwrap_err();
            assert!(err.contains(name), "{err}");
        }
        let mut patch = serde_json::Map::new();
        for k in [
            "weighting_mode",
            "repulsion_mode",
            "hub_damping",
            "weight_min",
            "weight_max",
        ] {
            patch.insert(k.into(), serde_json::json!(1.0));
        }
        let n = normalize_physics_keys(patch);
        for k in [
            "weightingMode",
            "repulsionMode",
            "hubDamping",
            "weightMin",
            "weightMax",
        ] {
            assert!(n.contains_key(k), "{k}");
        }
    }

    /// The snake_case spellings are normalised like the other physics keys.
    #[test]
    fn stream_setting_snake_case_aliases_are_normalised() {
        let mut patch = serde_json::Map::new();
        patch.insert("stream_chunk_nodes".into(), serde_json::json!(800));
        patch.insert("stream_move_threshold".into(), serde_json::json!(0.5));
        patch.insert("stream_ack_timeout_ms".into(), serde_json::json!(250));
        let n = normalize_physics_keys(patch);
        assert_eq!(n.get("streamChunkNodes"), Some(&serde_json::json!(800)));
        assert_eq!(n.get("streamMoveThreshold"), Some(&serde_json::json!(0.5)));
        assert_eq!(n.get("streamAckTimeoutMs"), Some(&serde_json::json!(250)));
    }

    /// A physics PUT is turned into exactly the message the client coordinator applies.
    #[test]
    fn physics_settings_map_to_the_stream_message() {
        let msg = stream_settings_message(&with_stream(800, 0.5, 250));
        assert_eq!(
            (msg.chunk_nodes, msg.move_threshold, msg.ack_timeout_ms),
            (800, 0.5, 250)
        );
    }
}

#[cfg(test)]
mod layout_mode_patch_tests {
    //! ADR-2140 item 1: the layout mode is a stored physics field, strict on write.
    use super::*;
    use visionclaw_domain::types::layout::{LayoutMode, QUALITY_GATE_LAYOUT_MODES};

    fn merge(patch: serde_json::Value) -> Result<Option<PhysicsSettings>, serde_json::Error> {
        merge_physics_patch(
            serde_json::to_value(PhysicsSettings::default()).unwrap(),
            patch,
        )
    }

    #[test]
    fn every_quality_gate_string_is_a_valid_patch_and_lands_on_its_own_mode() {
        let mut seen = std::collections::HashSet::new();
        for name in QUALITY_GATE_LAYOUT_MODES {
            let merged = merge(serde_json::json!({ "layoutMode": name }))
                .unwrap_or_else(|e| panic!("{name}: {e}"))
                .unwrap();
            assert_eq!(
                Some(merged.layout_mode),
                LayoutMode::from_quality_gate_str(name),
                "{name}"
            );
            seen.insert(merged.layout_mode);
        }
        assert_eq!(
            seen.len(),
            7,
            "seven strings, seven modes, nothing dropped or merged"
        );
    }

    #[test]
    fn the_serde_names_and_the_snake_case_key_are_accepted_and_stored_canonically() {
        let m = merge(serde_json::json!({ "layoutMode": "dagLeftRight" }))
            .unwrap()
            .unwrap();
        assert_eq!(m.layout_mode, LayoutMode::DagLeftRight);
        let m = merge(serde_json::json!({ "layout_mode": "typeClustering" }))
            .unwrap()
            .unwrap();
        assert_eq!(m.layout_mode, LayoutMode::TypeClustering);
        let m = merge(serde_json::json!({ "layoutMode": "dag-leftright" }))
            .unwrap()
            .unwrap();
        let stored = serde_json::to_value(&m).unwrap();
        assert_eq!(
            stored["layoutMode"], "dagLeftRight",
            "stored under the serde name"
        );
    }

    #[test]
    fn an_unknown_or_non_string_mode_is_refused_on_write_never_defaulted() {
        for bad in [
            serde_json::json!("spiral-galaxy"),
            serde_json::json!(""),
            serde_json::json!(3),
            serde_json::json!(null),
            serde_json::json!({"a": 1}),
        ] {
            let err = merge(serde_json::json!({ "layoutMode": bad.clone() }))
                .expect_err(&format!("{bad} must be refused"));
            assert!(err.to_string().contains("layoutMode"), "{err}");
        }
    }

    #[test]
    fn a_mode_patch_changes_only_the_mode() {
        let stored = PhysicsSettings {
            repel_k: 321.0,
            sssp_enabled: false,
            dag_bias_k: 0.0,
            ..Default::default()
        };
        let merged = merge_physics_patch(
            serde_json::to_value(&stored).unwrap(),
            serde_json::json!({ "layoutMode": "radial" }),
        )
        .unwrap()
        .unwrap();
        assert_eq!(merged.layout_mode, LayoutMode::Radial);
        assert_eq!(merged.repel_k, 321.0);
        assert!(!merged.sssp_enabled);
        assert_eq!(
            merged.dag_bias_k, 0.0,
            "the mode default is never written back"
        );
    }

    #[test]
    fn the_quality_gate_validator_accepts_exactly_the_seven_strings() {
        for name in QUALITY_GATE_LAYOUT_MODES {
            let gates = QualityGateSettings {
                layout_mode: name.to_string(),
                ..Default::default()
            };
            assert!(validate_quality_gate_settings(&gates).is_ok(), "{name}");
        }
        let gates = QualityGateSettings {
            layout_mode: "forceDirected".into(),
            ..Default::default()
        };
        assert!(validate_quality_gate_settings(&gates).is_err());
    }

    #[test]
    fn gpu_validation_sees_the_resolved_values_of_the_stored_mode() {
        let stored = PhysicsSettings {
            layout_mode: LayoutMode::Hierarchical,
            ..Default::default()
        };
        let sim = validate_for_gpu(&stored).expect("a DAG mode with stored zeros is valid");
        assert_eq!(sim.layout_mode, LayoutMode::Hierarchical);
        assert_eq!(sim.layer_bias_k, 1.0);
    }
}

#[cfg(test)]
mod reset_layout_mode_tests {
    use super::*;
    use visionclaw_domain::types::layout::LayoutMode;

    #[test]
    fn the_reset_takes_its_mode_from_the_stored_document() {
        let stored = PhysicsSettings {
            layout_mode: LayoutMode::Temporal,
            repel_k: 321.0,
            ..PhysicsSettings::default()
        };
        let doc = reset_document_for(Some(&stored));
        assert_eq!(doc.layout_mode, LayoutMode::Temporal, "the mode is kept");
        assert_eq!(
            doc.repel_k,
            PhysicsSettings::default().repel_k,
            "the rest resets"
        );
        assert_eq!(
            reset_document_for(None).layout_mode,
            LayoutMode::default(),
            "no stored document: the default mode"
        );
    }

    /// ADR-2192: the node-filter broadcast carries every stored field, `maxNodes` included,
    /// under the stored (camelCase) names, so a receiver replacing its object loses nothing.
    #[test]
    fn the_node_filter_broadcast_is_the_stored_document() {
        let stored = NodeFilterSettings {
            enabled: true,
            server_remove: true,
            max_nodes: 2500,
            ..NodeFilterSettings::default()
        };
        let frame = node_filter_broadcast(&stored, "pk", 7);
        assert_eq!(frame["category"], "nodeFilter");
        assert_eq!(frame["settings"]["maxNodes"], 2500);
        assert_eq!(frame["settings"], serde_json::to_value(&stored).unwrap());
        let back: NodeFilterSettings = serde_json::from_value(frame["settings"].clone()).unwrap();
        assert_eq!(back.max_nodes, 2500);
    }

    /// ADR-2192: only a patch naming a policy key reports a failed policy application.
    #[test]
    fn only_policy_patches_report_a_failed_application() {
        use serde_json::json;
        assert!(patch_touches_ontology_policy(
            &json!({ "ontologyConstraintsEnabled": false })
        ));
        assert!(patch_touches_ontology_policy(
            &json!({ "ontology_constraint_strength": 0.3 })
        ));
        assert!(!patch_touches_ontology_policy(&json!({ "repelK": 3.0 })));
        assert!(!patch_touches_ontology_policy(&json!([1, 2])));
    }

    /// ADR-2192: a reset keeps the ontology-constraint switch (an operator choice) and resets
    /// the strength (tuning).
    #[test]
    fn the_reset_keeps_the_constraint_switch_and_resets_its_strength() {
        let stored = PhysicsSettings {
            ontology_constraints_enabled: false,
            ontology_constraint_strength: 0.2,
            ..PhysicsSettings::default()
        };
        let doc = reset_document_for(Some(&stored));
        assert!(!doc.ontology_constraints_enabled, "switched off stays off");
        assert_eq!(doc.ontology_constraint_strength, 0.6);
        assert!(reset_document_for(None).ontology_constraints_enabled);
    }

    /// Only the switch ends a freeze: a reset of a frozen layout must not start it again.
    #[test]
    fn the_reset_leaves_the_freeze_switch_as_it_is() {
        for enabled in [false, true] {
            let stored = PhysicsSettings {
                enabled,
                repel_k: 321.0,
                ..PhysicsSettings::default()
            };
            let doc = reset_document_for(Some(&stored));
            assert_eq!(doc.enabled, enabled);
            assert_eq!(doc.repel_k, PhysicsSettings::default().repel_k);
            let sim = crate::models::simulation_params::SimulationParams::from(&doc);
            assert_eq!(sim.enabled, enabled, "and that is what the device is sent");
        }
        assert!(reset_document_for(None).enabled);
    }

    #[test]
    fn a_layout_reset_keeps_the_active_mode_and_resets_every_other_value() {
        let doc = reset_document(LayoutMode::Hierarchical);
        assert_eq!(doc.layout_mode, LayoutMode::Hierarchical);
        let canonical = PhysicsSettings::default();
        assert_eq!(doc.repel_k, canonical.repel_k);
        assert_eq!(doc.axis_compression_z, canonical.axis_compression_z);
        // And what reaches the device is that mode, resolved.
        let sim = crate::models::simulation_params::SimulationParams::from(&doc);
        assert_eq!(sim.layout_mode, LayoutMode::Hierarchical);
        assert_eq!(sim.layer_bias_k, 1.0);
    }
}

#[cfg(test)]
mod quality_gate_echo_tests {
    //! ADR-2140 (R13 F1): a quality-gate PUT that carries the echoed `layoutMode` rewrites
    //! nothing. `AppState` cannot be built in a unit test, so the handler's decision is the
    //! pure function it calls; the handler adds only the stored mode and the write.
    use super::*;
    use visionclaw_domain::types::layout::LayoutMode;

    fn echo_of(stored: LayoutMode, persisted: &str) -> String {
        stored.quality_gate_str().unwrap_or(persisted).to_string()
    }

    #[test]
    fn toggling_a_gate_with_the_echo_leaves_temporal_alone() {
        // stored temporal has no quality-gate name: the echo is the persisted string.
        let echo = echo_of(LayoutMode::Temporal, "force-directed");
        assert_eq!(echo, "force-directed");
        assert_eq!(
            layout_mode_to_forward(Some(&echo), LayoutMode::Temporal, "force-directed"),
            None,
            "the echo of a temporal store must not become a forceDirected write"
        );
    }

    #[test]
    fn every_echoed_mode_writes_nothing() {
        for mode in [
            LayoutMode::ForceDirected,
            LayoutMode::Hierarchical,
            LayoutMode::Radial,
            LayoutMode::DagLeftRight,
            LayoutMode::TypeClustering,
            LayoutMode::Spectral,
            LayoutMode::Clustered,
            LayoutMode::Temporal,
        ] {
            let echo = echo_of(mode, "force-directed");
            assert_eq!(
                layout_mode_to_forward(Some(&echo), mode, "force-directed"),
                None,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn a_body_without_the_field_or_naming_another_mode_is_decided_correctly() {
        assert_eq!(
            layout_mode_to_forward(None, LayoutMode::Temporal, "force-directed"),
            None
        );
        assert_eq!(
            layout_mode_to_forward(Some("spectral"), LayoutMode::Temporal, "force-directed"),
            Some("spectral".to_string()),
            "a client that names a different mode still changes it"
        );
    }
}

#[cfg(test)]
mod stored_document_is_the_merge_base_tests {
    //! ADR-2140 decision 1 (R13 F2): a store that holds only the `physics` row, as the live
    //! one does, is what the settings actor loads and what a partial patch merges onto.
    use super::*;
    use crate::ports::settings_repository::SettingsRepository;
    use visionclaw_domain::types::layout::LayoutMode;

    #[tokio::test]
    async fn a_blob_only_store_is_seen_whole_and_survives_a_partial_patch() {
        let repo = SqliteSettingsRepository::open(std::path::Path::new(":memory:"))
            .await
            .expect("open in-memory repo");
        let mut blob = serde_json::to_value(PhysicsSettings::default()).unwrap();
        blob["layoutMode"] = serde_json::json!("radial");
        blob["repelK"] = serde_json::json!(321.0);
        repo.set_setting("physics", SettingValue::Json(blob), Some("test"))
            .await
            .unwrap();

        // The actor's startup load.
        let loaded = repo.load_all_settings().await.unwrap().unwrap();
        let snapshot = loaded.visualisation.graphs.knowledge.physics;
        assert_eq!(snapshot.layout_mode, LayoutMode::Radial);
        assert_eq!(snapshot.repel_k, 321.0);

        // The reader the layout endpoints and the quality-gate echo use.
        let stored = crate::actors::gpu::physics_restore::load_saved_physics(&repo)
            .await
            .expect("the blob is readable");
        assert_eq!(
            (stored.layout_mode, stored.repel_k),
            (LayoutMode::Radial, 321.0)
        );

        // A partial patch merges onto the snapshot and keeps the rest of the document.
        for patch in [
            serde_json::json!({ "layoutMode": "radial" }),
            serde_json::json!({ "ssspEnabled": false }),
        ] {
            let merged = merge_physics_patch(serde_json::to_value(&snapshot).unwrap(), patch)
                .expect("merges")
                .expect("changes the document");
            assert_eq!(merged.layout_mode, LayoutMode::Radial);
            assert_eq!(
                merged.repel_k, 321.0,
                "the partial patch must not reset repelK"
            );
        }
    }

    /// One colour goes back to "not set"; its neighbours and the map stay.
    #[tokio::test]
    async fn one_agent_colour_can_be_unset_and_nothing_else() {
        let repo = SqliteSettingsRepository::open(std::path::Path::new(":memory:"))
            .await
            .expect("open in-memory repo");
        let blob = serde_json::json!({
            "rendering": {"agentColors": {"coder": "#112233", "queen": "#445566"}},
            "glow": {"intensity": 0.5}
        });
        repo.set_setting("visual", SettingValue::Json(blob), None)
            .await
            .unwrap();

        let (_, removed) = unset_stored_visual(&repo, "rendering.agentColors.coder")
            .await
            .unwrap();
        assert!(removed);
        let stored = stored_visual(&repo).await;
        assert_eq!(
            stored["rendering"]["agentColors"],
            serde_json::json!({"queen": "#445566"})
        );
        assert_eq!(stored["glow"]["intensity"], 0.5);

        // Again, and for one never set: nothing to do, and no error.
        for key in [
            "rendering.agentColors.coder",
            "rendering.agentColors.tester",
        ] {
            assert!(!unset_stored_visual(&repo, key).await.unwrap().1);
        }
        unset_stored_visual(&repo, "rendering.agentColors.queen")
            .await
            .unwrap();
        assert_eq!(
            stored_visual(&repo).await["rendering"]["agentColors"],
            serde_json::json!({})
        );

        for key in [
            "glow.intensity",
            "rendering",
            "rendering.agentColors",
            "rendering.agentColors.",
            "rendering.agentColors.a.b",
        ] {
            let refused = unset_stored_visual(&repo, key).await.unwrap_err();
            assert_eq!(refused.status(), 400, "{key}");
        }
        assert_eq!(stored_visual(&repo).await["glow"]["intensity"], 0.5);
    }
}
