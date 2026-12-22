//! Two unsigned write routes are off unless the operator turns them on.
//!
//! `POST /api/ingest/writeback` and `POST /api/decisions/record` change shared
//! knowledge with no human-signed decision. Their only callers were in the
//! retired Agentbox, so by default both answer 403 `unsigned_write_disabled`
//! and name the signed paths. `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1`
//! ([`ALLOW_ENV`]) restores them, with the authorisation and the
//! [`unsigned_write_audit`](super::unsigned_write_audit) they had before.
//!
//! Wrap it *inside* the authentication layer, so an anonymous caller is told
//! only that it is not signed in. The setting is read on each request.

use actix_web::body::{BoxBody, MessageBody};
use actix_web::dev::{ServiceRequest, ServiceResponse};
use actix_web::middleware::Next;
use actix_web::{Error, HttpResponse};

/// Set to exactly `1` to allow the two unsigned write routes.
pub const ALLOW_ENV: &str = "VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES";

/// What a caller of a disabled route is told.
const REFUSAL: &str = "this route writes shared knowledge without a human-signed decision and is \
     disabled. To change the corpus use `vault propose`, then `vault apply` once a person has \
     signed the decision; to decide a case send the signed decision to \
     POST /api/enrichment-proposals/{id}/decide. An operator can enable this route with \
     VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1";

/// Middleware function (`actix_web::middleware::from_fn`): refuse the request
/// before its body is read, unless [`ALLOW_ENV`] is `1`.
pub async fn refuse_unless_allowed(
    req: ServiceRequest,
    next: Next<impl MessageBody + 'static>,
) -> Result<ServiceResponse<BoxBody>, Error> {
    if std::env::var(ALLOW_ENV).as_deref() == Ok("1") {
        return Ok(next.call(req).await?.map_into_boxed_body());
    }
    log::warn!(
        "refused {} {}: unsigned decision writes are disabled ({ALLOW_ENV} is not 1)",
        req.method(),
        req.path()
    );
    Ok(
        req.into_response(HttpResponse::Forbidden().json(serde_json::json!({
            "success": false,
            "code": "unsigned_write_disabled",
            "error": REFUSAL,
        }))),
    )
}
