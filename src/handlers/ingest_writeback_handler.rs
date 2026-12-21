//! Git-ingest write-back endpoint — `POST /api/ingest/writeback` (GOV-4).
//!
//! The agentbox git-bridge (`management-api/routes/git-bridge.js:733`) POSTs an
//! approved-enrichment write-back here after a broker approve. ADR-130
//! Decision 2 made the enrichment-decide handler the single decision core; this
//! endpoint adapts the git-bridge write-back payload onto that core. It does
//! NOT re-implement a git-push saga: it funnels the decision through
//! [`apply_decision`](crate::handlers::enrichment_proposals_handler::apply_decision),
//! which records the durable decision, performs the fenced Oxigraph `:summary`
//! write-back on an attributed approval, emits `broker:case_decided`, and
//! projects the decision back to the forum.
//!
//! ## Who may decide, and who the decision is attributed to (2026-12-20)
//!
//! An approval reaching this route changes shared knowledge, so it is
//! attributed only to an identity the server has verified:
//!
//! * the caller must be authenticated (NIP-98, verified by `RbacGate` or here)
//!   and hold a role entitled to decide: [`DECIDE_LEVEL`], i.e. Admin or Owner
//!   (or a legacy power user), the same level as the operator decide route.
//!   An Editor or Viewer is refused with 403, an anonymous caller with 401;
//! * the decision is attributed to that authenticated key, never to the body.
//!   `decision.approvedBy` is accepted only when it names the same key (bare
//!   hex or `did:nostr:`); a value that disagrees is refused with 409, not
//!   ignored, so a caller cannot believe it recorded someone else's approval;
//! * a caller identity that is not a canonical key (the development-mode
//!   sentinel) records the decision unattributed, which writes nothing back.
//!
//! Before this change the route had no handler gate (any Editor passed
//! `RbacGate`, and every unknown key was an Editor) and took the approver from
//! `approvedBy`, so any signed-in key could write an attributed fact under
//! someone else's name.

use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use serde::Deserialize;

use crate::actors::ClientCoordinatorActor;
use crate::handlers::enrichment_proposals_handler::{
    apply_decision, AdmittedDecision, BrokerDecisionRequest,
};
use crate::middleware::auth::AuthenticatedUser;
use crate::services::nostr_service::NostrService;
use crate::utils::auth::{verify_access, AccessLevel};
use crate::AppState;

/// The access level entitled to decide a case: Admin or Owner (and the legacy
/// power user, which maps to Admin). Matches the `power_user()` gate on the
/// operator decide route.
pub const DECIDE_LEVEL: AccessLevel = AccessLevel::Admin;

/// The `decision` block of the git-bridge write-back payload
/// (`git-bridge.js:722-731`).
#[derive(Debug, Clone, Deserialize)]
pub struct WritebackDecision {
    #[serde(rename = "caseId")]
    pub case_id: String,
    /// The verdict — always `"approve"` from the git-bridge (it only calls the
    /// write-back on approve), but accept any verb the decide core classifies.
    pub decision: String,
    /// The approver the caller claims. Never a source of attribution: it must
    /// be absent, empty or name the authenticated caller.
    #[serde(default, rename = "approvedBy")]
    pub approved_by: Option<String>,
    #[serde(default)]
    pub reasoning: Option<String>,
}

/// The git-bridge write-back payload. `remoteId` / `enrichment` describe the
/// git-push side the (never-merged) saga owned; the decide core consumes the
/// `decision` block. The extra fields are accepted and ignored, not rejected.
#[derive(Debug, Clone, Deserialize)]
pub struct WritebackRequest {
    #[serde(default, rename = "remoteId")]
    pub remote_id: Option<String>,
    #[serde(default)]
    pub enrichment: Option<serde_json::Value>,
    pub decision: WritebackDecision,
}

/// Normalise a key spelling (bare hex or `did:nostr:`) to lowercase bare hex,
/// or `None` when it is not a canonical x-only key.
fn canonical_key(raw: &str) -> Option<String> {
    let candidate = raw.trim();
    let candidate = candidate.strip_prefix("did:nostr:").unwrap_or(candidate);
    let lower = candidate.to_ascii_lowercase();
    crate::uri::is_pubkey_hex(&lower).then_some(lower)
}

/// The attribution for a write-back: the authenticated caller's key, or `None`
/// (unattributed) when the caller's identity is not a canonical key.
///
/// `approved_by` (the body's claim) never supplies the key. Absent or empty is
/// accepted; a value naming the authenticated key is accepted; anything else
/// is an `Err` with the reason, which the handler refuses with 409.
pub fn writeback_attribution(
    authenticated: &str,
    approved_by: Option<&str>,
) -> Result<Option<String>, String> {
    let caller = canonical_key(authenticated);
    match approved_by.map(str::trim).filter(|v| !v.is_empty()) {
        None => Ok(caller),
        Some(claimed) => match (&caller, canonical_key(claimed)) {
            (Some(c), Some(k)) if *c == k => Ok(caller),
            _ => Err(format!(
                "approvedBy '{claimed}' is not the authenticated caller; an approval is \
                 attributed only to the identity that signed the request"
            )),
        },
    }
}

/// `POST /api/ingest/writeback` — adapt the git-bridge write-back onto the shared
/// enrichment-decide core (GOV-4). Reachability guarded by
/// `tests/gov4_ingest_writeback_route.rs`.
pub async fn writeback(
    req: HttpRequest,
    nostr: web::Data<NostrService>,
    body: web::Json<WritebackRequest>,
) -> HttpResponse {
    // Authenticated, and entitled to decide. `verify_access` reuses the
    // identity RbacGate already verified (NIP-98 tokens are single-use).
    // Checked before the application state is looked up, so the refusal does
    // not depend on anything else being in place.
    let caller = match verify_access(&req, &nostr, DECIDE_LEVEL).await {
        Ok(pubkey) => pubkey,
        Err(resp) => return resp,
    };
    // The unsigned-write audit records this identity.
    req.extensions_mut().insert(AuthenticatedUser {
        pubkey: caller.clone(),
    });
    let (Some(state), Some(client_coordinator)) = (
        req.app_data::<web::Data<AppState>>().cloned(),
        req.app_data::<web::Data<actix::Addr<ClientCoordinatorActor>>>()
            .cloned(),
    ) else {
        log::error!("[ingest-writeback] application state is not configured");
        return HttpResponse::InternalServerError().json(serde_json::json!({
            "success": false,
            "error": "application state is not configured",
        }));
    };
    let wb = body.into_inner();
    let decision = wb.decision;
    let attributed_to = match writeback_attribution(&caller, decision.approved_by.as_deref()) {
        Ok(a) => a,
        Err(reason) => {
            log::warn!(
                "[ingest-writeback] refused case={}: {reason}",
                decision.case_id
            );
            return HttpResponse::Conflict().json(serde_json::json!({
                "success": false,
                "code": "approver_mismatch",
                "error": reason,
            }));
        }
    };
    log::info!(
        "[ingest-writeback] case={} decision={} remote={:?} attributed={}",
        decision.case_id,
        decision.decision,
        wb.remote_id,
        attributed_to.is_some()
    );
    let req = BrokerDecisionRequest {
        outcome: decision.decision,
        broker_pubkey: attributed_to,
        reasoning: decision.reasoning,
        effective_tier: None,
        ..Default::default()
    };
    // The attribution is the authenticated caller's (above); there is no
    // signed kind-31403 on this route.
    apply_decision(
        decision.case_id,
        AdmittedDecision::unsigned(req),
        state.get_ref(),
        client_coordinator.get_ref(),
    )
    .await
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::resource("/ingest/writeback")
            // Records every successful write-back: it cites no signed decision
            // (the owner's decision is pending; see `unsigned_write_audit`).
            .wrap(crate::middleware::unsigned_write_audit::UnsignedWriteAudit::new(
                crate::middleware::unsigned_write_audit::Surface::IngestWriteback,
            ))
            .route(web::post().to(writeback)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::auth::AccessLevel;

    const PK: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn attribution_comes_from_the_authenticated_caller() {
        assert_eq!(writeback_attribution(PK, None), Ok(Some(PK.to_string())));
        // A body that names the same identity, in either spelling, is accepted.
        assert_eq!(
            writeback_attribution(PK, Some(PK)),
            Ok(Some(PK.to_string()))
        );
        let did = format!("did:nostr:{PK}");
        assert_eq!(
            writeback_attribution(PK, Some(&did)),
            Ok(Some(PK.to_string()))
        );
        assert_eq!(
            writeback_attribution(&PK.to_uppercase(), Some(PK)),
            Ok(Some(PK.to_string()))
        );
        // An empty approvedBy (the git-bridge default) names nobody.
        assert_eq!(
            writeback_attribution(PK, Some("")),
            Ok(Some(PK.to_string()))
        );
    }

    #[test]
    fn a_body_approver_that_disagrees_is_refused_not_ignored() {
        assert!(writeback_attribution(PK, Some(OTHER)).is_err());
        assert!(writeback_attribution(PK, Some(&format!("did:nostr:{OTHER}"))).is_err());
        assert!(writeback_attribution(PK, Some("not-a-pubkey")).is_err());
    }

    #[test]
    fn an_unverifiable_caller_identity_is_unattributed() {
        // The dev-mode sentinel is not a key: the approval is recorded
        // unattributed, which never writes back.
        assert_eq!(
            writeback_attribution(crate::utils::auth::DEV_MODE_PUBKEY, None),
            Ok(None)
        );
        // ...and it cannot borrow a key from the body.
        assert!(writeback_attribution(crate::utils::auth::DEV_MODE_PUBKEY, Some(PK)).is_err());
    }

    #[test]
    fn only_a_role_entitled_to_decide_passes_the_gate() {
        assert_eq!(DECIDE_LEVEL, AccessLevel::Admin);
        assert!(AccessLevel::Admin.has_permission(&DECIDE_LEVEL));
        assert!(AccessLevel::PowerUser.has_permission(&DECIDE_LEVEL));
        // Editor (Authenticated) and Viewer (ReadOnly) may not decide.
        assert!(!AccessLevel::Authenticated.has_permission(&DECIDE_LEVEL));
        assert!(!AccessLevel::ReadOnly.has_permission(&DECIDE_LEVEL));
    }

    #[test]
    fn writeback_payload_deserialises_git_bridge_shape() {
        let raw = serde_json::json!({
            "remoteId": "remote-1",
            "enrichment": {"targetPath": "pages/foo.md", "content": "x"},
            "decision": {
                "caseId": "vc-elev-foo",
                "decision": "approve",
                "approvedBy": format!("did:nostr:{PK}"),
                "reasoning": "looks good",
                "serverDid": "did:nostr:server",
                "entityUrn": "urn:ngm:class:foo"
            }
        })
        .to_string();
        let req: WritebackRequest = serde_json::from_str(&raw).unwrap();
        assert_eq!(req.decision.case_id, "vc-elev-foo");
        assert_eq!(req.decision.decision, "approve");
        assert_eq!(req.remote_id.as_deref(), Some("remote-1"));
        assert_eq!(
            writeback_attribution(PK, req.decision.approved_by.as_deref()),
            Ok(Some(PK.to_string()))
        );
    }
}
