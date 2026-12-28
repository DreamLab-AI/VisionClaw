//! Semantic Forces API Handler
//!
//! Force PARAMETERS are not configured here: they are the central physics settings' `semantic`
//! group (`PUT /api/settings/physics`), validated and applied to the GPU by that one path. This
//! module serves the derived hierarchy, a read-only view of the stored parameters, and the
//! ontology relationship type registry.
//!
//! ## Hot-Reload Support
//!
//! The dynamic relationship endpoints enable ontology changes without CUDA recompilation:
//! - `POST /api/semantic-forces/relationship-types` - Register new relationship type
//! - `PUT /api/semantic-forces/relationship-types/:id` - Update force parameters
//! - `POST /api/semantic-forces/relationship-types/reload` - Sync registry to GPU

use actix_web::{web, HttpResponse, Responder};
use log::{debug, error, info};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::actors::messages::{RecalculateHierarchy, SetRelationshipTable};
use crate::handlers::graph_access;
use crate::services::semantic_type_registry::{RelationshipForceConfig, SEMANTIC_TYPE_REGISTRY};
use crate::AppState;
use crate::{error_json, ok_json};
use visionclaw_domain::models::graph::GraphData;

/// The hierarchy levels of `view`, the part of the graph its caller sees: derived from that, not
/// picked from the levels of the whole graph, and keyed by node id, so a hidden node reads
/// exactly as an absent one, also in the level of a node below it (ADR-060).
fn levels_reply(view: &GraphData) -> serde_json::Value {
    let levels = crate::gpu::semantic_forces::SemanticForcesEngine::levels(view);
    let max_level = levels.iter().copied().max().unwrap_or(-1).max(0);
    let mut level_counts = vec![0usize; max_level as usize + 1];
    for &l in levels.iter().filter(|l| **l >= 0) {
        level_counts[l as usize] += 1;
    }
    let ids = view.nodes.iter().map(|n| n.id);
    let node_levels: std::collections::BTreeMap<u32, i32> = ids.zip(levels).collect();
    json!({
        "status": "success",
        "maxLevel": max_level,
        "nodeLevels": node_levels,
        "levelCounts": level_counts
    })
}

/// Get hierarchy level assignments for the nodes the caller sees
/// GET /api/semantic-forces/hierarchy-levels
pub async fn get_hierarchy_levels(
    state: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> impl Responder {
    let graph = match graph_access::current_graph(&state.graph_service_addr).await {
        Ok(graph) => graph,
        Err(e) => {
            return error_json!(json!({ "error": "Graph state not available", "details": e }))
        }
    };
    let gate = graph_access::gate_for_graph(&graph, graph_access::caller_pubkey(&caller));
    ok_json!(levels_reply(gate.as_ref().map_or(&graph, |g| g.view())))
}

/// Get the stored semantic forces configuration (read-only view of `physics.semantic`).
/// GET /api/semantic-forces/config
pub async fn get_semantic_config(state: web::Data<AppState>) -> impl Responder {
    use crate::config::PhysicsSettings;
    use crate::ports::settings_repository::{SettingValue, SettingsRepository};
    let stored = state
        .sqlite_settings_repository
        .get_setting("physics")
        .await;
    let semantic = match stored {
        Ok(Some(SettingValue::Json(json))) => serde_json::from_value::<PhysicsSettings>(json)
            .map(|p| p.semantic)
            .unwrap_or_default(),
        _ => PhysicsSettings::default().semantic,
    };
    ok_json!(json!({ "status": "success", "config": semantic }))
}

/// Recalculate hierarchy levels (useful after graph structure changes)
/// POST /api/semantic-forces/hierarchy/recalculate
pub async fn recalculate_hierarchy(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    state: web::Data<AppState>,
) -> impl Responder {
    info!("Hierarchy recalculation request received");

    let gpu_manager = match state.gpu_manager_addr.as_ref() {
        Some(manager) => manager,
        None => {
            error!("GPU manager not available");
            return error_json!("GPU manager not initialized");
        }
    };

    match gpu_manager.send(RecalculateHierarchy).await {
        Ok(Ok(())) => {
            ok_json!(json!({
                "status": "success",
                "message": "Hierarchy levels recalculated"
            }))
        }
        Ok(Err(e)) => {
            error!("Failed to recalculate hierarchy: {}", e);
            error_json!(json!({
                "error": "Hierarchy recalculation failed",
                "details": e
            }))
        }
        Err(e) => {
            error!("GPU Manager mailbox error: {}", e);
            error_json!(json!({
                "error": "Actor communication failed",
                "details": e.to_string()
            }))
        }
    }
}

// =============================================================================
// Dynamic Relationship Type Management (Hot-Reload)
// =============================================================================

/// Request payload for registering a new relationship type
#[derive(Debug, Deserialize, Serialize)]
pub struct RegisterRelationshipTypeRequest {
    pub uri: String,
    pub strength: f32,
    pub rest_length: f32,
    pub is_directional: bool,
    #[serde(default)]
    pub force_type: u32, // 0=spring, 1=orbit, 2=cross-domain, 3=repulsion
}

/// Request payload for updating a relationship type's force parameters
#[derive(Debug, Deserialize, Serialize)]
pub struct UpdateRelationshipForceRequest {
    pub strength: Option<f32>,
    pub rest_length: Option<f32>,
    pub is_directional: Option<bool>,
    pub force_type: Option<u32>,
}

/// Response for relationship type operations
#[derive(Debug, Serialize)]
pub struct RelationshipTypeResponse {
    pub id: u32,
    pub uri: String,
    pub strength: f32,
    pub rest_length: f32,
    pub is_directional: bool,
    pub force_type: u32,
}

/// The bounds of a relationship type's force, for the values a caller gives.
fn check_force(strength: Option<f32>, rest_length: Option<f32>) -> Result<(), &'static str> {
    if strength.is_some_and(|s| !(0.0..=10.0).contains(&s)) {
        return Err("strength must be a finite number in range 0.0..=10.0");
    }
    if rest_length.is_some_and(|r| !(0.0..=1000.0).contains(&r)) {
        return Err("rest_length must be a finite number in range 0.0..=1000.0");
    }
    Ok(())
}

/// Register a new relationship type (hot-reload without CUDA recompilation). It lasts until the
/// server stops: the lasting values are the registry's own (ADR-2140).
/// POST /api/semantic-forces/relationship-types
pub async fn register_relationship_type(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    payload: web::Json<RegisterRelationshipTypeRequest>,
) -> HttpResponse {
    if let Err(message) = check_force(Some(payload.strength), Some(payload.rest_length)) {
        return HttpResponse::BadRequest().json(serde_json::json!({
            "status": "error",
            "message": message
        }));
    }

    info!("Registering new relationship type: {}", payload.uri);

    let config = RelationshipForceConfig {
        strength: payload.strength,
        rest_length: payload.rest_length,
        is_directional: payload.is_directional,
        force_type: payload.force_type,
    };

    let id = SEMANTIC_TYPE_REGISTRY.register(&payload.uri, config);

    info!(
        "Registered relationship type '{}' with ID {}",
        payload.uri, id
    );

    HttpResponse::Ok().json(serde_json::json!({
        "status": "success",
        "message": "Relationship type registered",
        "type": {
            "id": id,
            "uri": payload.uri,
            "strength": config.strength,
            "rest_length": config.rest_length,
            "is_directional": config.is_directional,
            "force_type": config.force_type,
        }
    }))
}

/// Update force parameters for an existing relationship type, until the server stops
/// PUT /api/semantic-forces/relationship-types/{uri}
pub async fn update_relationship_type(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    path: web::Path<String>,
    payload: web::Json<UpdateRelationshipForceRequest>,
) -> HttpResponse {
    let uri = path.into_inner();
    info!("Updating relationship type: {}", uri);

    if let Err(message) = check_force(payload.strength, payload.rest_length) {
        return HttpResponse::BadRequest().json(serde_json::json!({
            "success": false,
            "error": message
        }));
    }

    // Get existing config
    let id = match SEMANTIC_TYPE_REGISTRY.get_id(&uri) {
        Some(id) => id,
        None => {
            error!("Relationship type not found: {}", uri);
            return HttpResponse::BadRequest().json(serde_json::json!({
                "success": false,
                "error": format!("Relationship type '{}' not found", uri)
            }));
        }
    };

    let existing = match SEMANTIC_TYPE_REGISTRY.get_config(id) {
        Some(config) => config,
        None => {
            error!("Configuration not found for type: {}", uri);
            return HttpResponse::InternalServerError().json(serde_json::json!({
                "success": false,
                "error": "Configuration not found"
            }));
        }
    };

    // Merge updates
    let updated = RelationshipForceConfig {
        strength: payload.strength.unwrap_or(existing.strength),
        rest_length: payload.rest_length.unwrap_or(existing.rest_length),
        is_directional: payload.is_directional.unwrap_or(existing.is_directional),
        force_type: payload.force_type.unwrap_or(existing.force_type),
    };

    if SEMANTIC_TYPE_REGISTRY.update_config(&uri, updated) {
        info!("Updated relationship type '{}' (ID {})", uri, id);
        HttpResponse::Ok().json(serde_json::json!({
            "status": "success",
            "message": "Relationship type updated",
            "type": {
                "id": id,
                "uri": uri,
                "strength": updated.strength,
                "rest_length": updated.rest_length,
                "is_directional": updated.is_directional,
                "force_type": updated.force_type,
            }
        }))
    } else {
        HttpResponse::InternalServerError().json(serde_json::json!({
            "success": false,
            "error": "Failed to update relationship type"
        }))
    }
}

/// Get all registered relationship types
/// GET /api/semantic-forces/relationship-types
pub async fn list_relationship_types() -> HttpResponse {
    debug!("Listing all relationship types");

    let uris = SEMANTIC_TYPE_REGISTRY.registered_uris();
    let types: Vec<serde_json::Value> = uris
        .iter()
        .filter_map(|uri| {
            let id = SEMANTIC_TYPE_REGISTRY.get_id(uri)?;
            let config = SEMANTIC_TYPE_REGISTRY.get_config(id)?;
            Some(json!({
                "id": id,
                "uri": uri,
                "strength": config.strength,
                "rest_length": config.rest_length,
                "is_directional": config.is_directional,
                "force_type": config.force_type,
            }))
        })
        .collect();

    HttpResponse::Ok().json(serde_json::json!({
        "status": "success",
        "count": types.len(),
        "types": types,
    }))
}

/// Get a specific relationship type by URI
/// GET /api/semantic-forces/relationship-types/{uri}
pub async fn get_relationship_type(path: web::Path<String>) -> HttpResponse {
    let uri = path.into_inner();
    debug!("Getting relationship type: {}", uri);

    let id = match SEMANTIC_TYPE_REGISTRY.get_id(&uri) {
        Some(id) => id,
        None => {
            return HttpResponse::BadRequest().json(serde_json::json!({
                "success": false,
                "error": format!("Relationship type '{}' not found", uri)
            }));
        }
    };

    let config = match SEMANTIC_TYPE_REGISTRY.get_config(id) {
        Some(config) => config,
        None => {
            return HttpResponse::InternalServerError().json(serde_json::json!({
                "success": false,
                "error": "Configuration not found"
            }));
        }
    };

    HttpResponse::Ok().json(serde_json::json!({
        "status": "success",
        "type": {
            "id": id,
            "uri": uri,
            "strength": config.strength,
            "rest_length": config.rest_length,
            "is_directional": config.is_directional,
            "force_type": config.force_type,
        }
    }))
}

/// Trigger GPU buffer reload from registry (hot-reload)
/// POST /api/semantic-forces/relationship-types/reload
pub async fn reload_relationship_buffer(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    state: web::Data<AppState>,
) -> HttpResponse {
    info!("Triggering GPU relationship table reload");

    let version = SEMANTIC_TYPE_REGISTRY.version();
    let configs = SEMANTIC_TYPE_REGISTRY.build_gpu_buffer();
    let count = configs.len();

    let Some(gpu_manager) = state.gpu_manager_addr.as_ref() else {
        return HttpResponse::ServiceUnavailable().json(serde_json::json!({
            "status": "error",
            "message": "GPU manager not initialized",
            "version": version,
        }));
    };
    match gpu_manager
        .send(SetRelationshipTable {
            configs,
            version: version as i32,
        })
        .await
    {
        Ok(Ok(())) => {
            info!(
                "Relationship table reloaded to GPU: {} types, version {}",
                count, version
            );
            HttpResponse::Ok().json(serde_json::json!({
                "status": "success",
                "message": "GPU relationship table reloaded",
                "count": count,
                "version": version,
            }))
        }
        Ok(Err(e)) => {
            error!("GPU relationship table upload failed: {}", e);
            HttpResponse::InternalServerError().json(serde_json::json!({
                "status": "error",
                "message": format!("GPU relationship table upload failed: {}", e),
                "version": version,
            }))
        }
        Err(e) => HttpResponse::InternalServerError().json(serde_json::json!({
            "status": "error",
            "message": format!("GPU manager unreachable: {}", e),
            "version": version,
        })),
    }
}

/// Configure routes for semantic forces API
pub fn config(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/semantic-forces")
            .route("/hierarchy-levels", web::get().to(get_hierarchy_levels))
            .route("/config", web::get().to(get_semantic_config))
            .route(
                "/hierarchy/recalculate",
                web::post().to(recalculate_hierarchy),
            )
            // Dynamic relationship type management (hot-reload)
            .route(
                "/relationship-types",
                web::get().to(list_relationship_types),
            )
            .route(
                "/relationship-types",
                web::post().to(register_relationship_type),
            )
            .route(
                "/relationship-types/reload",
                web::post().to(reload_relationship_buffer),
            )
            .route(
                "/relationship-types/{uri:.*}",
                web::get().to(get_relationship_type),
            )
            .route(
                "/relationship-types/{uri:.*}",
                web::put().to(update_relationship_type),
            ),
    );
}

#[cfg(test)]
mod hierarchy_gate_tests {
    use super::*;
    use crate::handlers::graph_access::gate_for_graph_with;
    use std::sync::Arc;
    use visionclaw_domain::models::edge::{Edge, RDFS_SUBCLASS_OF_IRI};
    use visionclaw_domain::models::graph::GraphData;
    use visionclaw_domain::models::node::Node;

    /// Classes 1 to 4 in a chain, 4 at the top, and those of `hidden` not public.
    fn chain(hidden: &[u32]) -> Arc<GraphData> {
        let mut graph = GraphData::default();
        for id in 1..=4 {
            let mut n = Node::new_with_id(format!("n{id}"), Some(id));
            let public = !hidden.contains(&id);
            n.metadata.insert("public".into(), public.to_string());
            graph.nodes.push(n);
        }
        for id in 1..4 {
            let link = Edge::new(id, id + 1, 1.0).with_edge_type("hierarchical".to_string());
            let link = link.with_owl_property_iri(RDFS_SUBCLASS_OF_IRI.to_string());
            graph.edges.push(link);
        }
        Arc::new(graph)
    }

    fn reply(hidden: &[u32]) -> serde_json::Value {
        let gate = gate_for_graph_with(&chain(hidden), None, true).expect("something is hidden");
        levels_reply(gate.view())
    }

    #[test]
    fn a_hidden_node_reads_in_hierarchy_levels_exactly_as_an_absent_one() {
        // The class above all others is hidden: the next one is the top.
        let top = reply(&[4]);
        assert_eq!(top["nodeLevels"], json!({"1": 2, "2": 1, "3": 0}));
        assert_eq!(top["levelCounts"], json!([1, 1, 1]));
        // One in the middle: what is left on either side stands for itself.
        let middle = reply(&[3]);
        assert_eq!(middle["nodeLevels"], json!({"1": 1, "2": 0, "4": -1}));
        assert_eq!(middle["maxLevel"], json!(1));
    }
}

#[cfg(test)]
mod relationship_bounds_tests {
    use super::check_force;

    #[test]
    fn only_the_values_a_caller_gives_are_held_to_the_bounds() {
        assert!(check_force(None, None).is_ok());
        assert!(check_force(Some(0.0), Some(1000.0)).is_ok());
        for strength in [-0.1, 10.1, f32::NAN, f32::INFINITY] {
            assert!(check_force(Some(strength), None).is_err(), "{strength}");
        }
        for rest_length in [-1.0, 1000.5, f32::NAN, f32::INFINITY] {
            assert!(check_force(None, Some(rest_length)).is_err());
        }
    }
}
