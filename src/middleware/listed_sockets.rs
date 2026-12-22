//! Lets a WebSocket upgrade through only to a listed socket route.
//!
//! Every socket admits its caller with `ws_upgrade::admit`, which knows the
//! routes in `SOCKET_ROUTES`. This layer lies in front of the whole route table
//! and refuses an upgrade to any other route before its handler runs, however
//! that handler would answer it.

use actix_web::body::{BoxBody, MessageBody};
use actix_web::dev::{ServiceRequest, ServiceResponse};
use actix_web::http::header::UPGRADE;
use actix_web::middleware::Next;
use actix_web::{Error, HttpResponse};
use log::warn;

use crate::handlers::socket_flow_handler::ws_upgrade::SOCKET_ROUTES;

/// What the refusal says, in `error`.
pub const NOT_A_SOCKET: &str = "not_a_socket_route";

/// The layer, for `actix_web::middleware::from_fn`.
pub async fn listed_sockets_only(
    req: ServiceRequest,
    next: Next<impl MessageBody + 'static>,
) -> Result<ServiceResponse<BoxBody>, Error> {
    let upgrades = req.headers().get_all(UPGRADE).any(|v| {
        v.as_bytes()
            .to_ascii_lowercase()
            .windows(b"websocket".len())
            .any(|w| w == b"websocket")
    });
    if upgrades {
        let route = req.match_pattern();
        if !SOCKET_ROUTES
            .iter()
            .any(|r| Some(r.path) == route.as_deref())
        {
            warn!(
                "WebSocket upgrade refused: {} is not a socket route",
                route.as_deref().unwrap_or("an unknown path")
            );
            let refusal =
                HttpResponse::BadRequest().json(serde_json::json!({ "error": NOT_A_SOCKET }));
            return Ok(req.into_response(refusal));
        }
    }
    Ok(next.call(req).await?.map_into_boxed_body())
}
