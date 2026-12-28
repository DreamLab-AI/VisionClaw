//! Addresses of features that have been withdrawn (ADR-2247; the relay and multi-MCP sockets, ADR-2238).
//!
//! Each answers `410 Gone` with a machine-readable code and a sentence saying
//! what to use instead, so a caller learns the feature went away on purpose
//! rather than guessing at a 404. `ADR-2238` says which commit holds the code.
//! The `/api` gate still applies: a write needs the role it always needed.

use actix_web::{web, HttpRequest, HttpResponse};

use crate::middleware::RequireAuth;

const WORKSPACES: &str = "Saved workspaces were withdrawn: no screen ever opened one. A file of \
     workspaces saved earlier is left on the server untouched.";

const PHYSICS: &str = "These addresses drove a stand-in engine, never the layout on screen, and were \
     withdrawn. Layout settings are at /api/settings/physics; nodes are moved and pinned over /wss.";

const STRESS: &str =
    "Stress layout was withdrawn: it was never wired to the layout on screen. Choose a \
     layout mode instead, under /api/layout.";

const SSSP_COMPUTE: &str = "This address computed shortest paths and answered none of them. \
     POST /api/analytics/pathfinding/sssp answers with the distances.";

/// The relay socket that passed text to an orchestrator.
pub const MCP_RELAY: &str = "/ws/mcp-relay";

/// The socket that reported agents found on several MCP servers.
pub const MULTI_MCP: &str = "/api/multi-mcp/ws";

/// The withdrawn addresses that were sockets. A request to upgrade one still has to reach its
/// answer (`middleware::listed_sockets`).
pub const WITHDRAWN_SOCKETS: [&str; 2] = [MCP_RELAY, MULTI_MCP];

const RELAY: &str = "The relay socket to an orchestrator was withdrawn: nothing connected to it.";

/// The answer of [`MCP_RELAY`], to an upgrade as to any other request.
pub async fn mcp_relay(req: HttpRequest) -> HttpResponse {
    gone(&req, RELAY)
}

const DISCOVERY: &str = "Discovery of agents on several MCP servers was withdrawn: nothing \
     connected to it and it never fed the graph. The agents of the graph are at /api/bots/data.";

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
        // The socket opened only to a signed-in caller, and so does its answer.
        web::resource("/multi-mcp/ws")
            .wrap(RequireAuth::authenticated())
            .to(|req: HttpRequest| async move { gone(&req, DISCOVERY) }),
    )
    .service(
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
    log::info!("{} {} was withdrawn", req.method(), req.path());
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

    /// The multi-MCP socket says it is gone to whoever could have opened it: a signed-in
    /// caller. Anybody else is asked to sign in, as before.
    #[actix_web::test]
    async fn the_withdrawn_multi_mcp_socket_answers_410_to_a_signed_in_caller() {
        use crate::services::nostr_service::NostrService;
        use crate::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};

        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(NostrService::new()))
                .service(web::scope("/api").configure(config)),
        )
        .await;
        let unsigned = test::TestRequest::get().uri(MULTI_MCP).to_request();
        assert_eq!(test::call_service(&app, unsigned).await.status(), 401);

        let probe = test::TestRequest::get().uri(MULTI_MCP).to_http_request();
        let signed = Nip98Config {
            url: crate::utils::auth::nip98_request_url(&probe),
            method: "GET".into(),
            body: None,
        };
        let token = generate_nip98_token(&nostr_sdk::prelude::Keys::generate(), &signed).unwrap();
        let req = test::TestRequest::get()
            .uri(MULTI_MCP)
            .insert_header(("Authorization", build_auth_header(&token)))
            .insert_header(("Connection", "upgrade"))
            .insert_header(("Upgrade", "websocket"));
        let res = test::call_service(&app, req.to_request()).await;
        assert_eq!(res.status(), 410);
        let body: serde_json::Value = test::read_body_json(res).await;
        assert_eq!(body["code"], "feature_withdrawn");
    }
}
