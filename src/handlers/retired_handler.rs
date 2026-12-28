//! Addresses of features that have been withdrawn (ADR-2247).
//!
//! Each answers `410 Gone` with a machine-readable code and a sentence saying
//! what to use instead, so a caller learns the feature went away on purpose
//! rather than guessing at a 404. `ADR-2238` says which commit holds the code.
//! The `/api` gate still applies: a write needs the role it always needed.

use actix_web::{web, HttpRequest, HttpResponse};

const WORKSPACES: &str = "Saved workspaces were withdrawn: no screen ever opened one. A file of \
     workspaces saved earlier is left on the server untouched.";

const PHYSICS: &str = "These addresses drove a stand-in engine, never the layout on screen, and were \
     withdrawn. Layout settings are at /api/settings/physics; nodes are moved and pinned over /wss.";

const STRESS: &str =
    "Stress layout was withdrawn: it was never wired to the layout on screen. Choose a \
     layout mode instead, under /api/layout.";

const SSSP_COMPUTE: &str = "This address computed shortest paths and answered none of them. \
     POST /api/analytics/pathfinding/sssp answers with the distances.";

const CONSTRAINTS_READ: &str = "The layout engine keeps no set it can answer with, so this \
     address never read one. GET /api/ontology-physics/constraints counts what is on the card.";

const CONSTRAINTS_DEFINE: &str = "This address never gave the engine a constraint. \
     POST /api/analytics/constraints writes them.";

/// The answer of `GET /api/analytics/constraints` and `GET /api/constraints/list`, which their
/// scopes mount.
pub async fn constraints_read(req: HttpRequest) -> HttpResponse {
    gone(&req, CONSTRAINTS_READ)
}

/// The answer of `/api/constraints/define`, which the constraints scope mounts. It was a write, so
/// it still asks who is writing.
pub async fn constraints_define(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    req: HttpRequest,
) -> HttpResponse {
    gone(&req, CONSTRAINTS_DEFINE)
}

const CONSTRAINTS_APPLY: &str = "These addresses changed no constraint, whatever they answered. \
     POST /api/analytics/constraints writes the whole set.";

/// The answer of `/api/constraints/apply` and `/remove`, which the constraints scope mounts. They
/// were writes, so they still ask who is writing.
pub async fn constraints_apply_or_remove(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    req: HttpRequest,
) -> HttpResponse {
    gone(&req, CONSTRAINTS_APPLY)
}

/// The answer of `/api/analytics/sssp/compute`, which the analytics scope mounts.
pub async fn sssp_compute(req: HttpRequest) -> HttpResponse {
    gone(&req, SSSP_COMPUTE)
}

/// The answer under `/api/analytics/stress-majorization`, which the analytics scope mounts.
pub async fn stress_layout(req: HttpRequest) -> HttpResponse {
    gone(&req, STRESS)
}

/// Mount the withdrawn addresses under the caller's `/api` scope.
pub fn config(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/workspace").default_service(web::to(|req: HttpRequest| async move {
            gone(&req, WORKSPACES)
        })),
    )
    .service(
        web::scope("/physics").default_service(web::to(|req: HttpRequest| async move {
            gone(&req, PHYSICS)
        })),
    );
}

/// The answer of a withdrawn address.
fn gone(req: &HttpRequest, message: &str) -> HttpResponse {
    log::info!("{} {} was withdrawn (ADR-2247)", req.method(), req.path());
    HttpResponse::Gone().json(serde_json::json!({
        "success": false,
        "code": "feature_withdrawn",
        "error": message,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{http::Method, test, App};

    /// The writes under `/api/constraints` that changed nothing, called as their signed-in caller.
    #[actix_web::test]
    async fn a_constraint_write_that_wrote_nothing_is_gone() {
        for path in [
            "/api/constraints/define",
            "/api/constraints/apply",
            "/api/constraints/remove",
        ] {
            let caller = crate::settings::auth_extractor::AuthenticatedUser {
                pubkey: "caller".to_string(),
                is_power_user: true,
            };
            let req = test::TestRequest::post().uri(path).to_http_request();
            let res = if path.ends_with("define") {
                constraints_define(caller, req).await
            } else {
                constraints_apply_or_remove(caller, req).await
            };
            assert_eq!(res.status(), 410, "{path}");
        }
    }

    #[actix_web::test]
    async fn every_withdrawn_address_says_it_is_gone() {
        let app = test::init_service(
            App::new().service(
                web::scope("/api")
                    .configure(config)
                    .configure(crate::handlers::constraints_handler::config)
                    .configure(crate::handlers::api_handler::analytics::config),
            ),
        )
        .await;
        for (method, path) in [
            (Method::GET, "/api/workspace/list"),
            (Method::POST, "/api/workspace/create"),
            (Method::GET, "/api/workspace/count"),
            (Method::PUT, "/api/workspace/some-id"),
            (Method::DELETE, "/api/workspace/some-id"),
            (Method::POST, "/api/workspace/some-id/favorite"),
            (Method::POST, "/api/workspace/some-id/archive"),
            (Method::GET, "/api/physics/status"),
            (Method::POST, "/api/physics/start"),
            (Method::POST, "/api/physics/nodes/pin"),
            (Method::GET, "/api/physics/settle-mode"),
            (Method::GET, "/api/analytics/stress-majorization/stats"),
            (Method::GET, "/api/analytics/constraints"),
            (Method::GET, "/api/constraints/list"),
            // A write is asked to sign in first, as everywhere in this scope.
            (Method::GET, "/api/analytics/sssp/compute"),
        ] {
            let req = test::TestRequest::default()
                .method(method.clone())
                .uri(path);
            let res = test::call_service(&app, req.to_request()).await;
            assert_eq!(res.status(), 410, "{method} {path}");
            let body: serde_json::Value = test::read_body_json(res).await;
            assert_eq!(body["code"], "feature_withdrawn");
        }
    }
}
