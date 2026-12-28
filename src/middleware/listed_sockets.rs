//! Lets a WebSocket upgrade through only to a listed socket route.
//!
//! Every socket admits its caller with `ws_upgrade::admit`, which knows the
//! routes in `SOCKET_ROUTES`. This layer lies in front of the whole route table
//! and refuses an upgrade to any other route before its handler runs, however
//! that handler would answer it.

use crate::handlers::retired_handler::WITHDRAWN_SOCKETS;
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
        // A withdrawn socket's own handler says that it is gone; it upgrades nobody.
        let withdrawn = WITHDRAWN_SOCKETS
            .iter()
            .any(|p| Some(*p) == route.as_deref());
        if !withdrawn
            && !SOCKET_ROUTES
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

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, web, App};

    /// However an upgrade names the protocol, the layer sees it before the
    /// handler does.
    #[actix_web::test]
    async fn an_upgrade_is_seen_however_it_is_written() {
        let app = App::new()
            .wrap(actix_web::middleware::from_fn(listed_sockets_only))
            .route("/other", web::get().to(HttpResponse::Ok));
        let app = test::init_service(app).await;
        for (headers, reaches) in [
            (&["websocket"][..], false),
            (&["WebSocket"], false),
            (&["h2c, websocket"], false),
            (&["websocket/13"], false),
            (&["h2c", "WEBSOCKET"], false),
            (&["h2c"], true),
            (&[], true),
        ] {
            let mut req = test::TestRequest::get().uri("/other");
            for value in headers {
                req = req.append_header((UPGRADE, *value));
            }
            let status = test::call_service(&app, req.to_request()).await.status();
            assert_eq!(status == 200, reaches, "{headers:?}: {status}");
            assert_eq!(status == 400, !reaches, "{headers:?}: {status}");
        }
    }
}
