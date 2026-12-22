//! Git-ingest write-back endpoint — `POST /api/ingest/writeback` (GOV-4).
//!
//! The agentbox git-bridge (`management-api/routes/git-bridge.js:733`) POSTs an
//! approved-enrichment write-back here after a broker approve. ADR-130
//! Decision 2 made the enrichment-decide handler the single decision core; this
//! endpoint adapts the git-bridge write-back payload onto that core. It does
//! NOT re-implement a git-push saga: it funnels the decision through
//! [`apply_decision`](crate::handlers::enrichment_proposals_handler::apply_decision),
//! which records the durable decision, performs the fenced Oxigraph `:summary`
//! write-back on an approval, emits `broker:case_decided`, and publishes
//! nothing to the forum (there is no signed decision to forward).
//!
//! ## Off by default
//!
//! Its caller was in the retired Agentbox, so the route refuses everything
//! unless the operator sets `VISIONCLAW_ALLOW_UNSIGNED_DECISION_WRITES=1`
//! ([`crate::middleware::unsigned_write_switch`]).
//!
//! ## Who may write, and how the write is recorded
//!
//! An approval reaching this route changes shared knowledge with no signed
//! decision. When it is enabled the write is recorded as exactly what it is:
//!
//! * the caller must be authenticated (NIP-98, verified by `RbacGate` or here)
//!   and hold a role entitled to decide: [`DECIDE_LEVEL`], i.e. Admin or Owner
//!   (or a legacy power user), the same level as the operator decide route.
//!   An Editor or Viewer is refused with 403, an anonymous caller with 401;
//! * the write is an **unsigned administrative write** by that authenticated
//!   key (independent review, 2026-12-21): never attributed, never a
//!   human-signed decision. It carries the label `unsigned-administrative`
//!   (`signed_decision::UNSIGNED_ADMINISTRATIVE_LABEL`) in the stored row,
//!   the API response, the case history, the KPIs (its own signer class) and
//!   the write-back provenance (`approverLabel`), and the middleware records
//!   it in `unsigned_write_audit`. Before that review it was recorded as an
//!   attributed decision, with the caller's roster label (so a human roster
//!   key's write read as a human's signed approval);
//! * `decision.approvedBy` is accepted only when it names the same key (bare
//!   hex or `did:nostr:`); a value that disagrees is refused with 409, not
//!   ignored, so a caller cannot believe it recorded someone else's approval;
//! * a caller identity that is not a canonical key (the development-mode
//!   sentinel) records an unattributed recommendation, which writes nothing.
//!
//! Before 2026-12-20 the route had no handler gate (any Editor passed
//! `RbacGate`, and every unknown key was an Editor) and took the approver from
//! `approvedBy`, so any signed-in key could write a fact under someone else's
//! name.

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
    let case_id = wb.decision.case_id.clone();
    log::info!(
        "[ingest-writeback] case={case_id} decision={} remote={:?}",
        wb.decision.decision,
        wb.remote_id
    );
    let admitted = match writeback_admission(&caller, wb.decision) {
        Ok(a) => a,
        Err((code, reason)) => {
            log::warn!("[ingest-writeback] refused case={case_id}: {code} {reason}");
            return HttpResponse::Conflict().json(serde_json::json!({
                "success": false,
                "code": code,
                "error": reason,
            }));
        }
    };
    apply_decision(
        case_id,
        admitted,
        state.get_ref(),
        client_coordinator.get_ref(),
    )
    .await
}

/// The decision this route hands the decide core for an authenticated
/// `caller`. `Err((code, reason))` (409) when the case is an elevation case
/// or the body's `approvedBy` names someone else.
///
/// An elevation case (`vc-elev-…`, `vc-decelev-…`, any generation) is
/// refused outright: its approval opens a corpus pull request, and only a
/// signed, attributed decision may lead there. Until the third independent
/// review (2026-12-21, finding 1) an Admin's write here approved a
/// `vc-decelev-` case with no signed decision and the next boot opened a pull
/// request from it. Whether this route may write `:summary` triples at all
/// stays the owner's open decision; it never approves an elevation case.
pub(crate) fn writeback_admission(
    caller: &str,
    decision: WritebackDecision,
) -> Result<AdmittedDecision, (&'static str, String)> {
    if crate::adapters::sqlite_enrichment_repository::is_elevation_case_id(&decision.case_id) {
        return Err((
            "elevation_case_needs_signed_decision",
            format!(
                "case {} is an elevation case: it is decided only by a signed kind-31403 (the \
                 decide routes, the headset or the forum), never by a write-back",
                decision.case_id
            ),
        ));
    }
    let caller_key = writeback_attribution(caller, decision.approved_by.as_deref())
        .map_err(|e| ("approver_mismatch", e))?;
    let req = BrokerDecisionRequest {
        outcome: decision.decision,
        reasoning: decision.reasoning,
        effective_tier: None,
        ..Default::default()
    };
    // No signed kind-31403 reaches this route: the write is recorded as an
    // unsigned administrative write by the authenticated key, never as an
    // attributed or human-signed decision.
    Ok(AdmittedDecision::administrative(req, caller_key))
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::resource("/ingest/writeback")
            .wrap(actix_web::middleware::from_fn(
                crate::middleware::unsigned_write_switch::refuse_unless_allowed,
            ))
            // Records every successful write-back: it cites no signed decision
            // (the owner's decision is pending; see `unsigned_write_audit`).
            .wrap(
                crate::middleware::unsigned_write_audit::UnsignedWriteAudit::new(
                    crate::middleware::unsigned_write_audit::Surface::IngestWriteback,
                ),
            )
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

    /// Independent review, finding 2 (HIGH): a write through this route used
    /// to be stored, shown, counted and exported as an ATTRIBUTED decision
    /// (and, for a caller on the roster, as a human's), with no 31403, no
    /// roster, no self-approval check and no custodial guard. The write stays
    /// (whether this route may write is the owner's open decision); the record
    /// must say what it is: an unsigned administrative write by that key.
    #[tokio::test]
    async fn attack_writeback_approval_is_recorded_as_an_attributed_decision() {
        use crate::adapters::sqlite_enrichment_repository::{
            EnrichmentProposal, SqliteEnrichmentRepository,
        };
        use crate::adapters::OxigraphOntologyRepository;
        use crate::handlers::enrichment_proposals_handler::{case_history_body, decide_core};
        use crate::services::kpi_compute::{SignerClass, SignerCounts};

        let dir = tempfile::tempdir().unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxi"))
            .await
            .unwrap();
        let enrich = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        let case_id = "kanban-wb";
        enrich
            .create_or_update(&EnrichmentProposal {
                case_id: case_id.into(),
                category: Some("knowledge_enrichment".into()),
                source_iri: None,
                proposal_json: serde_json::json!({}),
                status: "pending".into(),
                created_at: 0,
                updated_at: 0,
            })
            .await
            .unwrap();

        let admitted = writeback_admission(
            PK,
            WritebackDecision {
                case_id: case_id.into(),
                decision: "approve".into(),
                approved_by: None,
                reasoning: Some("merged upstream".into()),
            },
        )
        .unwrap();
        let done = decide_core(case_id, admitted, &enrich, &onto)
            .await
            .unwrap();

        // The response and broadcast record.
        assert!(!done.record.attributed, "the API reports it attributed");
        let wire = serde_json::to_value(&done.record).unwrap();
        assert_eq!(wire["attribution"], "unsigned-administrative");
        assert_eq!(wire["approver_label"], "unsigned-administrative");
        // The stored row.
        let rows = enrich.decisions_for(case_id).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].attributed, "stored as attributed");
        assert_eq!(rows[0].broker_pubkey.as_deref(), Some(PK));
        assert_eq!(
            rows[0].approver_label.as_deref(),
            Some("unsigned-administrative")
        );
        assert_eq!(rows[0].decision_event_id, None);
        // The write itself still happens, labelled in its provenance.
        assert!(rows[0].writeback_committed, "the write was removed");
        let summary = onto
            .read_derived_graph("summary")
            .await
            .unwrap()
            .to_string();
        assert!(summary.contains("unsigned-administrative"), "{summary}");
        // The case history.
        let history = case_history_body(&enrich, case_id).await.unwrap();
        assert_eq!(history["decisions"][0]["attributed"], false);
        assert_eq!(
            history["decisions"][0]["attribution"],
            "unsigned-administrative"
        );
        // The KPIs: counted apart, never as a human's.
        let kpi = enrich.decisions_since(0).await.unwrap();
        assert_eq!(kpi[0].signer_class(), SignerClass::UnsignedAdministrative);
        let counts = SignerCounts::tally(kpi.iter().map(|r| r.signer_class()));
        assert_eq!((counts.human, counts.unsigned_administrative), (0, 1));
        // The write closes the case, as it always did.
        assert_eq!(
            enrich.get(case_id).await.unwrap().unwrap().status,
            "approved"
        );
    }

    /// The reviewer's steps: (1) an Admin calls
    /// `POST /api/ingest/writeback` approving a pending `vc-decelev-` case;
    /// (2) the server restarts; (3) a corpus pull request is opened. The
    /// route now refuses every elevation case id (both prefixes, any
    /// generation) before anything is recorded; the store refuses an unsigned
    /// write on one even if a caller got past the route; and the boot path
    /// has nothing to resume: an approved case with no signed decision is
    /// never claimed. Before, step (1) moved the case to `approved` and the
    /// boot reconciliation's `ResumePr` opened the pull request.
    #[tokio::test]
    async fn r3_finding1_an_unsigned_writeback_never_leads_to_a_pull_request() {
        use crate::adapters::sqlite_enrichment_repository::{
            EnrichmentProposal, SqliteEnrichmentRepository,
        };
        use crate::adapters::OxigraphOntologyRepository;
        use crate::handlers::enrichment_proposals_handler::{
            decide_core, AdmittedDecision, BrokerDecisionRequest,
        };
        let dir = tempfile::tempdir().unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxi"))
            .await
            .unwrap();
        let enrich = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        for case_id in [
            "vc-decelev-sig",
            "vc-decelev-sig--2",
            "vc-elev-term",
            "vc-elev-term--4",
        ] {
            enrich
                .open_case(&EnrichmentProposal {
                    case_id: case_id.into(),
                    category: Some("decision-elevation".into()),
                    source_iri: None,
                    proposal_json: serde_json::json!({"draft": "# d", "file_path": "d.md"}),
                    status: "pending".into(),
                    created_at: 0,
                    updated_at: 0,
                })
                .await
                .unwrap();
            // (1) The route refuses it.
            let refused = writeback_admission(
                PK,
                WritebackDecision {
                    case_id: case_id.into(),
                    decision: "approve".into(),
                    approved_by: None,
                    reasoning: Some("merged upstream".into()),
                },
            )
            .unwrap_err();
            assert_eq!(
                refused.0, "elevation_case_needs_signed_decision",
                "{case_id}"
            );
            // Even an administrative admission built by hand is refused by
            // the decide core's store write, with nothing recorded.
            let by_hand = AdmittedDecision::administrative(
                BrokerDecisionRequest {
                    outcome: "approve".into(),
                    ..Default::default()
                },
                Some(PK.into()),
            );
            assert!(decide_core(case_id, by_hand, &enrich, &onto).await.is_err());
            assert_eq!(
                enrich.get(case_id).await.unwrap().unwrap().status,
                "pending"
            );
            assert!(enrich.decisions_for(case_id).await.unwrap().is_empty());
            // (2)+(3) Nothing can be claimed for application at boot.
            assert!(!enrich.claim_application(case_id).await.unwrap());
        }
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
