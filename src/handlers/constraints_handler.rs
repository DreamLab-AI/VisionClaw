use crate::app_state::AppState;
use crate::config::LegacyConstraintData;
use crate::handlers::settings_validation_fix::validate_constraint;
use crate::ok_json;
use actix_web::{web, HttpRequest, HttpResponse};
use log::{debug, info};
use serde_json::json;

pub fn config(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/constraints")
            .route(
                "/define",
                web::post().to(crate::handlers::retired_handler::constraints_define),
            )
            .route(
                "/apply",
                web::post().to(crate::handlers::retired_handler::constraints_apply_or_remove),
            )
            .route(
                "/remove",
                web::post().to(crate::handlers::retired_handler::constraints_apply_or_remove),
            )
            .route(
                "/list",
                web::get().to(crate::handlers::retired_handler::constraints_read),
            )
            .route("/validate", web::post().to(validate_constraint_definition)),
    );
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
