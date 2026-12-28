use crate::app_state::AppState;
use crate::config::LegacyConstraintData;
use crate::handlers::settings_validation_fix::validate_constraint;
use crate::{bad_request, error_json, ok_json, service_unavailable};
use actix_web::{web, HttpRequest, HttpResponse};
use log::{debug, error, info, warn};
use serde_json::{json, Value};

pub fn config(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/constraints")
            .route(
                "/define",
                web::post().to(crate::handlers::retired_handler::constraints_define),
            )
            .route("/apply", web::post().to(apply_constraints))
            .route("/remove", web::post().to(remove_constraints))
            .route(
                "/list",
                web::get().to(crate::handlers::retired_handler::constraints_read),
            )
            .route("/validate", web::post().to(validate_constraint_definition)),
    );
}

async fn apply_constraints(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    _req: HttpRequest,
    state: web::Data<AppState>,
    payload: web::Json<Value>,
) -> Result<HttpResponse, actix_web::Error> {
    let apply_request = payload.into_inner();

    info!("Constraint application request received");
    debug!(
        "Apply request: {}",
        serde_json::to_string_pretty(&apply_request).unwrap_or_default()
    );

    let constraint_type = apply_request
        .get("constraintType")
        .and_then(|v| v.as_str())
        .ok_or_else(|| actix_web::error::ErrorBadRequest("constraintType is required"))?;

    let node_ids = apply_request
        .get("nodeIds")
        .and_then(|v| v.as_array())
        .ok_or_else(|| actix_web::error::ErrorBadRequest("nodeIds array is required"))?;

    if !["separation", "boundary", "alignment", "cluster"].contains(&constraint_type) {
        return bad_request!("constraintType must be separation, boundary, alignment, or cluster");
    }

    let nodes: Result<Vec<u32>, _> = node_ids
        .iter()
        .map(|v| v.as_u64().map(|n| n as u32))
        .collect::<Option<Vec<_>>>()
        .ok_or("Invalid node IDs");

    let nodes = match nodes {
        Ok(n) => n,
        Err(e) => {
            return Ok(HttpResponse::BadRequest().json(json!({
                "error": e
            })));
        }
    };

    let strength = apply_request
        .get("strength")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.0) as f32;

    info!(
        "Constraint application recorded: {} to {} nodes with strength {}",
        constraint_type,
        nodes.len(),
        strength
    );

    ok_json!(json!({
        "status": "Constraints recorded successfully",
        "constraintType": constraint_type,
        "nodeCount": nodes.len(),
        "strength": strength,
        "gpuAvailable": state.try_get_gpu_compute_addr().is_some(),
        "note": "Ready for GPU constraint processing integration"
    }))
}

async fn remove_constraints(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    _req: HttpRequest,
    state: web::Data<AppState>,
    payload: web::Json<Value>,
) -> Result<HttpResponse, actix_web::Error> {
    let remove_request = payload.into_inner();

    info!("Constraint removal request received");
    debug!(
        "Remove request: {}",
        serde_json::to_string_pretty(&remove_request).unwrap_or_default()
    );

    let constraint_type = remove_request
        .get("constraintType")
        .and_then(|v| v.as_str());

    let node_ids = remove_request.get("nodeIds").and_then(|v| v.as_array());

    let removal_count = node_ids.map(|arr| arr.len()).unwrap_or(0);

    info!(
        "Constraint removal recorded: {:?} affecting {} nodes",
        constraint_type, removal_count
    );

    ok_json!(json!({
        "status": "Constraint removal recorded successfully",
        "removedCount": removal_count,
        "gpuAvailable": state.try_get_gpu_compute_addr().is_some(),
        "note": "Ready for GPU constraint removal integration"
    }))
}

async fn validate_constraint_definition(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    _req: HttpRequest,
    _state: web::Data<AppState>,
    payload: web::Json<LegacyConstraintData>,
) -> Result<HttpResponse, actix_web::Error> {
    let constraint = payload.into_inner();

    info!("Constraint validation request received");
    debug!("Constraint to validate: {:?}", constraint);

    match validate_single_constraint(&constraint) {
        Ok(()) => ok_json!(json!({
            "valid": true,
            "message": "Constraint definition is valid"
        })),
        Err(e) => Ok(HttpResponse::BadRequest().json(json!({
            "valid": false,
            "error": e
        }))),
    }
}

fn validate_single_constraint(constraint: &LegacyConstraintData) -> Result<(), String> {
    let constraint_json = serde_json::to_value(constraint).map_err(|e| e.to_string())?;
    validate_constraint(&constraint_json)?;

    if constraint.constraint_type < 0 || constraint.constraint_type > 4 {
        return Err("constraint_type must be between 0 and 4".to_string());
    }

    if constraint.strength < 0.0 || constraint.strength > 10.0 {
        return Err("strength must be between 0.0 and 10.0".to_string());
    }

    match constraint.constraint_type {
        1 => {
            if constraint.param1 <= 0.0 {
                return Err("separation distance (param1) must be positive".to_string());
            }
        }
        2 => {
            if constraint.param1 <= 0.0 || constraint.param2 <= 0.0 {
                return Err("boundary dimensions (param1, param2) must be positive".to_string());
            }
        }
        3 => {
            if constraint.param1 < 0.0 || constraint.param1 > 360.0 {
                return Err(
                    "alignment angle (param1) must be between 0 and 360 degrees".to_string()
                );
            }
        }
        4 if (constraint.param1.abs() > 1000.0 || constraint.param2.abs() > 1000.0) => {
            return Err("cluster center coordinates must be within reasonable bounds".to_string());
        }
        _ => {}
    }

    Ok(())
}
