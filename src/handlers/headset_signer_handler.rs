//! Headset decisions through the human's own remote signer (NIP-46).
//!
//! Owner ruling, 2026-12-20: "go with NIP-46 for the headset". See
//! [`crate::services::headset_signer`] for the client. Routes, all inside the
//! power-user-gated `/api/broker` scope (the identity is the NIP-98 signer of
//! each request):
//!
//! * `POST   /api/broker/headset-signer/pairings` `{device_pubkey, bunker_uri}`
//!   — the signed-in human pairs their remote signer for one headset, binding
//!   that headset's device key to themselves. The signer must report the
//!   human's own key.
//! * `POST   /api/broker/headset-signer/nostrconnect` `{device_pubkey, relays}`
//!   — pair by code instead: the server makes a `nostrconnect://` URI, starts
//!   listening on `relays` for the signer's connect response (up to
//!   [`headset_signer::NOSTRCONNECT_WAIT`], five minutes) and answers 202
//!   `{pairing_id, uri, state: "waiting"}`. The human's signer scans the URI;
//!   the same checks as the `bunker://` route then apply (the signer must
//!   report the human's own key).
//! * `GET    /api/broker/headset-signer/nostrconnect/{pairing_id}` — that
//!   pairing's state, only for the human who started it: `waiting`, `paired`
//!   (with the pairing), `failed` (with `code` and `error`) or `timed_out`.
//! * `GET    /api/broker/headset-signer/pairings` — the caller's pairings
//!   (public data only).
//! * `DELETE /api/broker/headset-signer/pairings/{device_pubkey}` — unpair;
//!   deletes the stored client key.
//! * `POST   /api/broker/cases/{id}/signer-decisions` `{action, reasoning}` —
//!   the headset's decision intent. The pairing is found by the device key the
//!   request authenticated with; an unbound device is refused (403
//!   `device_not_paired`). Answers 202 with a request id while the human's
//!   signer is asked.
//! * `GET    /api/broker/signer-decisions/{request_id}` — the state of that
//!   request, only for the device that made it: `awaiting_signer`, `applied`,
//!   `refused` (with the reason) or `timed_out` (the case stays open).
//!
//! A signed event the signer returns goes through the SAME ingest as any other
//! decision ([`admit_decision`] then [`apply_decision`]): verification, roster,
//! binding to the stored case, the proposer rule and the custodial guard.
//! Nothing is attributed or applied unless that passes.

use std::sync::Arc;
use std::time::Duration;

use actix_web::{web, HttpResponse};
use log::{info, warn};
use nostr_bbs_core::event::NostrEvent;
use nostr_sdk::prelude::{EventBuilder, JsonUtil, Kind, PublicKey, Tag, Timestamp};
use serde::Deserialize;

use crate::actors::ClientCoordinatorActor;
use crate::adapters::sqlite_enrichment_repository::EnrichmentProposal as StoredProposal;
use crate::handlers::enrichment_proposals_handler::{
    admit_decision, apply_decision, AdmittedDecision, BrokerDecisionRequest, DecisionAuthority,
};
use crate::services::headset_signer::{
    self, HeadsetSigner, Nip46Transport, SignerDecisionState, SignerError, SignerPairing,
};
use crate::services::signed_decision::{self, DecisionRefusal, KIND_DECISION};
use crate::settings::auth_extractor::AuthenticatedUser;
use crate::AppState;

/// The pairing request body.
#[derive(Debug, Deserialize)]
pub struct PairRequest {
    /// The headset's device key (hex), shown on the headset.
    pub device_pubkey: String,
    /// The `bunker://` URI the human's signer offers.
    pub bunker_uri: String,
}

/// The pair-by-code request body.
#[derive(Debug, Deserialize)]
pub struct NostrConnectRequestBody {
    /// The headset's device key (hex), shown on the headset.
    pub device_pubkey: String,
    /// Relays the signer will answer on (required, at least one).
    #[serde(default)]
    pub relays: Vec<String>,
}

/// The headset's decision intent.
#[derive(Debug, Deserialize)]
pub struct DecisionIntent {
    /// One of the contract's decision verbs (`approve`, `reject`, …).
    pub action: String,
    /// The human's own reasoning, typed or dictated. Never filled in here.
    #[serde(default)]
    pub reasoning: String,
}

fn refused(code: &str, error: impl Into<String>) -> SignerDecisionState {
    SignerDecisionState::Refused {
        code: code.to_string(),
        error: error.into(),
    }
}

impl From<DecisionRefusal> for SignerDecisionState {
    fn from(r: DecisionRefusal) -> Self {
        refused(r.code(), r.message())
    }
}

impl From<SignerError> for SignerDecisionState {
    fn from(e: SignerError) -> Self {
        match e {
            SignerError::TimedOut => SignerDecisionState::TimedOut,
            other => refused(other.code(), other.message()),
        }
    }
}

/// Ask the paired signer to sign the human's decision on `case_id` and admit
/// the result through the shared ingest. `Err` carries the final state for
/// the headset (refused or timed out); nothing is recorded in that case, so
/// the case stays open.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn sign_and_admit(
    case_id: &str,
    intent: &DecisionIntent,
    pairing: &SignerPairing,
    stored: Option<&StoredProposal>,
    journal: impl Fn(&str) -> Option<NostrEvent>,
    authority: DecisionAuthority,
    transport: &dyn Nip46Transport,
    timeout: Duration,
    now: Timestamp,
) -> Result<AdmittedDecision, SignerDecisionState> {
    let Some(stored) = stored else {
        return Err(refused(
            "decision_binding_mismatch",
            format!("no stored case {case_id}"),
        ));
    };
    let request_id = stored
        .proposal_json
        .get("request_event_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            refused(
                "decision_request_missing",
                "this case was not opened by a signed request, so a decision on it cannot be signed",
            )
        })?;
    let request = journal(request_id).ok_or_else(|| {
        refused(
            "decision_request_missing",
            "the case's signed request is not in this server's journal",
        )
    })?;
    // Do not ask the human to sign what the ingest would refuse.
    signed_decision::check_request_rationale(
        &request,
        intent.action.trim(),
        Some(intent.reasoning.as_str()),
    )?;
    let (tags, content) = signed_decision::decision_template(
        case_id,
        request_id,
        intent.action.trim(),
        &intent.reasoning,
        None,
    )?;
    let unsigned = EventBuilder::new(Kind::Custom(KIND_DECISION), content)
        .tags(
            tags.into_iter()
                .map(|t| Tag::parse(t).map_err(|e| refused("decision_malformed", e.to_string())))
                .collect::<Result<Vec<_>, _>>()?,
        )
        .custom_created_at(now)
        .build(pairing.human_pubkey);
    let signed = headset_signer::request_signature(transport, pairing, unsigned, timeout).await?;
    let body = BrokerDecisionRequest {
        signed_decision: Some(
            serde_json::from_str(&signed.as_json())
                .map_err(|e| refused("decision_malformed", e.to_string()))?,
        ),
        ..Default::default()
    };
    admit_decision(case_id, body, Some(stored), journal, authority)
        .map_err(|r| refused(r.code, r.error))
}

/// The pairing a decision intent from `device_pubkey` may use: the one the
/// human bound to that device from the control centre. An unbound (or
/// unpaired) device gets `device_not_paired`.
pub(crate) async fn bound_pairing(
    store: &headset_signer::PairingStore,
    device_pubkey: &str,
) -> Result<SignerPairing, SignerDecisionState> {
    match store.for_device(device_pubkey).await {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(refused(
            "device_not_paired",
            "this device is not bound to a human's signer; pair it from the web control centre",
        )),
        Err(e) => Err(refused("headset_signer_store", e)),
    }
}

fn service_unavailable() -> HttpResponse {
    HttpResponse::ServiceUnavailable().json(serde_json::json!({
        "success": false,
        "code": "headset_signer_unavailable",
        "error": "the headset signer pairing store is not available on this server",
    }))
}

fn signer_of(state: &AppState) -> Option<Arc<HeadsetSigner>> {
    state.headset_signer.clone()
}

/// `POST /api/broker/headset-signer/pairings`
pub async fn pair(
    user: AuthenticatedUser,
    body: web::Json<PairRequest>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    let Ok(human) = PublicKey::from_hex(&user.pubkey) else {
        return HttpResponse::BadRequest().json(serde_json::json!({
            "success": false, "code": "caller_key_invalid",
            "error": "the signed-in identity is not a public key",
        }));
    };
    if body.device_pubkey.trim().eq_ignore_ascii_case(&user.pubkey) {
        return HttpResponse::BadRequest().json(serde_json::json!({
            "success": false, "code": "device_key_invalid",
            "error": "the device key is your own key; give the headset's device key",
        }));
    }
    match headset_signer::pair(
        hs.transport.as_ref(),
        &body.bunker_uri,
        &human,
        &body.device_pubkey,
        headset_signer::PAIRING_TIMEOUT,
    )
    .await
    {
        Ok(pairing) => {
            if let Err(e) = hs.store.save(&pairing).await {
                warn!("[headset-signer] pairing save failed: {e}");
                return HttpResponse::InternalServerError()
                    .json(serde_json::json!({ "success": false, "error": e }));
            }
            info!(
                "[headset-signer] {} paired device {} with signer {}",
                user.pubkey,
                pairing.device_pubkey,
                pairing.signer_pubkey.to_hex()
            );
            HttpResponse::Created().json(pairing.view())
        }
        Err(e) => {
            warn!("[headset-signer] pairing refused for {}: {e}", user.pubkey);
            let status = match e {
                SignerError::TimedOut => actix_web::http::StatusCode::GATEWAY_TIMEOUT,
                SignerError::Transport(_) => actix_web::http::StatusCode::BAD_GATEWAY,
                SignerError::WrongUser { .. } => actix_web::http::StatusCode::CONFLICT,
                _ => actix_web::http::StatusCode::BAD_REQUEST,
            };
            HttpResponse::build(status).json(serde_json::json!({
                "success": false, "code": e.code(), "error": e.message(),
            }))
        }
    }
}

/// `POST /api/broker/headset-signer/nostrconnect`
pub async fn nostrconnect_start(
    user: AuthenticatedUser,
    body: web::Json<NostrConnectRequestBody>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    let Ok(human) = PublicKey::from_hex(&user.pubkey) else {
        return HttpResponse::BadRequest().json(serde_json::json!({
            "success": false, "code": "caller_key_invalid",
            "error": "the signed-in identity is not a public key",
        }));
    };
    if body.device_pubkey.trim().eq_ignore_ascii_case(&user.pubkey) {
        return HttpResponse::BadRequest().json(serde_json::json!({
            "success": false, "code": "device_key_invalid",
            "error": "the device key is your own key; give the headset's device key",
        }));
    }
    let offer = match headset_signer::begin_nostrconnect(&human, &body.device_pubkey, &body.relays)
    {
        Ok(offer) => offer,
        Err(e) => {
            return HttpResponse::BadRequest().json(serde_json::json!({
                "success": false, "code": e.code(), "error": e.message(),
            }))
        }
    };
    let uri = offer.uri.clone();
    let pairing_id = hs.attempts.start(&user.pubkey);
    info!(
        "[headset-signer] {} offered a nostrconnect code for device {} (pairing {pairing_id})",
        user.pubkey, body.device_pubkey
    );
    let id = pairing_id.clone();
    actix_web::rt::spawn(async move {
        let outcome = headset_signer::run_nostrconnect(
            &hs,
            &id,
            offer,
            headset_signer::NOSTRCONNECT_WAIT,
            headset_signer::PAIRING_TIMEOUT,
        )
        .await;
        info!("[headset-signer] nostrconnect pairing {id}: {outcome:?}");
    });
    HttpResponse::Accepted().json(serde_json::json!({
        "pairing_id": pairing_id,
        "uri": uri,
        "state": "waiting",
        "expires_in_secs": headset_signer::NOSTRCONNECT_WAIT.as_secs(),
    }))
}

/// `GET /api/broker/headset-signer/nostrconnect/{pairing_id}` — for the human
/// who started it.
pub async fn nostrconnect_state(
    user: AuthenticatedUser,
    path: web::Path<String>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    let id = path.into_inner();
    match hs.attempts.state_for(&id, &user.pubkey) {
        Some(s) => {
            let mut body = serde_json::to_value(&s).unwrap_or_default();
            body["pairing_id"] = serde_json::json!(id);
            HttpResponse::Ok().json(body)
        }
        None => HttpResponse::NotFound().json(serde_json::json!({
            "success": false, "code": "nostrconnect_pairing_not_found",
            "error": "no such pairing for you",
        })),
    }
}

/// `GET /api/broker/headset-signer/pairings`
pub async fn list(user: AuthenticatedUser, state: web::Data<AppState>) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    match hs.store.for_human(&user.pubkey).await {
        Ok(p) => HttpResponse::Ok().json(serde_json::json!({ "pairings": p })),
        Err(e) => HttpResponse::InternalServerError()
            .json(serde_json::json!({ "success": false, "error": e })),
    }
}

/// `DELETE /api/broker/headset-signer/pairings/{device_pubkey}`
pub async fn unpair(
    user: AuthenticatedUser,
    path: web::Path<String>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    let device = path.into_inner();
    match hs.store.remove(&user.pubkey, &device).await {
        Ok(true) => {
            info!("[headset-signer] {} unpaired device {device}", user.pubkey);
            HttpResponse::NoContent().finish()
        }
        Ok(false) => HttpResponse::NotFound().json(serde_json::json!({
            "success": false, "code": "pairing_not_found",
            "error": "you have no pairing for that device",
        })),
        Err(e) => HttpResponse::InternalServerError()
            .json(serde_json::json!({ "success": false, "error": e })),
    }
}

/// What the decide core's HTTP answer says, as the headset's final state.
async fn state_from_response(resp: HttpResponse) -> SignerDecisionState {
    let status = resp.status();
    let bytes = actix_web::body::to_bytes(resp.into_body())
        .await
        .unwrap_or_default();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    let text = |k: &str| body.get(k).and_then(|v| v.as_str()).map(str::to_string);
    if status.is_success() {
        SignerDecisionState::Applied {
            decision_event_id: text("decision_event_id").unwrap_or_default(),
            attributed: body["attributed"].as_bool().unwrap_or(false),
            approver_label: text("approver_label"),
            no_human_signer: body["no_human_signer"].as_bool().unwrap_or(false),
            writeback_committed: body["writeback_committed"].as_bool().unwrap_or(false),
        }
    } else {
        refused(
            &text("code").unwrap_or_else(|| format!("http_{}", status.as_u16())),
            text("error").unwrap_or_else(|| format!("refused with HTTP {}", status.as_u16())),
        )
    }
}

/// `POST /api/broker/cases/{id}/signer-decisions` — the headset's intent.
pub async fn decide_intent(
    user: AuthenticatedUser,
    path: web::Path<String>,
    body: web::Json<DecisionIntent>,
    state: web::Data<AppState>,
    client_coordinator: web::Data<actix::Addr<ClientCoordinatorActor>>,
) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    let case_id = path.into_inner();
    let pairing = match bound_pairing(&hs.store, &user.pubkey).await {
        Ok(p) => p,
        Err(SignerDecisionState::Refused { code, error }) => {
            warn!(
                "[headset-signer] refused case={case_id} from device {}: {code}",
                user.pubkey
            );
            let status = if code == "device_not_paired" {
                actix_web::http::StatusCode::FORBIDDEN
            } else {
                actix_web::http::StatusCode::INTERNAL_SERVER_ERROR
            };
            return HttpResponse::build(status)
                .json(serde_json::json!({ "success": false, "code": code, "error": error }));
        }
        Err(other) => {
            return HttpResponse::InternalServerError()
                .json(serde_json::json!({ "success": false, "state": other }))
        }
    };
    let intent = body.into_inner();
    let request_id = hs.requests.start(&user.pubkey, &case_id);
    info!(
        "[headset-signer] case={case_id}: asking {}'s signer to sign '{}' (request {request_id})",
        pairing.human_pubkey.to_hex(),
        intent.action
    );
    let (rid, cid) = (request_id.clone(), case_id.clone());
    actix_web::rt::spawn(async move {
        let stored = state
            .sqlite_enrichment_repository
            .get(&cid)
            .await
            .ok()
            .flatten();
        let acsp = state.acsp_client.clone();
        let outcome = sign_and_admit(
            &cid,
            &intent,
            &pairing,
            stored.as_ref(),
            |id| acsp.as_ref().and_then(|c| c.journaled_request(id)),
            DecisionAuthority::live(&state),
            hs.transport.as_ref(),
            hs.timeout,
            Timestamp::now(),
        )
        .await;
        let final_state = match outcome {
            Ok(admitted) => {
                let resp = apply_decision(cid.clone(), admitted, &state, &client_coordinator).await;
                state_from_response(resp).await
            }
            Err(s) => s,
        };
        info!("[headset-signer] case={cid} request {rid}: {final_state:?}");
        hs.requests.finish(&rid, final_state);
    });
    HttpResponse::Accepted().json(serde_json::json!({
        "request_id": request_id,
        "case_id": case_id,
        "state": "awaiting_signer",
    }))
}

/// `GET /api/broker/signer-decisions/{request_id}` — for the device that asked.
pub async fn decision_state(
    user: AuthenticatedUser,
    path: web::Path<String>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    let id = path.into_inner();
    match hs.requests.state_for(&id, &user.pubkey) {
        Some((case_id, s)) => {
            let mut body = serde_json::to_value(&s).unwrap_or_default();
            body["request_id"] = serde_json::json!(id);
            body["case_id"] = serde_json::json!(case_id);
            HttpResponse::Ok().json(body)
        }
        None => HttpResponse::NotFound().json(serde_json::json!({
            "success": false, "code": "signer_request_not_found",
            "error": "no such request for this device",
        })),
    }
}

/// Register the routes inside the broker scope.
pub fn register(scope: actix_web::Scope) -> actix_web::Scope {
    scope
        .route("/headset-signer/pairings", web::post().to(pair))
        .route("/headset-signer/pairings", web::get().to(list))
        .route(
            "/headset-signer/nostrconnect",
            web::post().to(nostrconnect_start),
        )
        .route(
            "/headset-signer/nostrconnect/{pairing_id}",
            web::get().to(nostrconnect_state),
        )
        .route(
            "/headset-signer/pairings/{device_pubkey}",
            web::delete().to(unpair),
        )
        .route(
            "/cases/{id}/signer-decisions",
            web::post().to(decide_intent),
        )
        .route(
            "/signer-decisions/{request_id}",
            web::get().to(decision_state),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::sqlite_enrichment_repository::SqliteEnrichmentRepository;
    use crate::adapters::OxigraphOntologyRepository;
    use crate::handlers::enrichment_proposals_handler::{commit_decision, record_decision_signed};
    use crate::services::headset_signer::test_support::{Behaviour, FakeSigner};
    use crate::services::headset_signer::PairingStore;
    use crate::services::signed_decision::test_support::request;
    use crate::services::signed_decision::{AgentOnlyPolicy, ApproverRoster};
    use nostr_sdk::prelude::{Keys, NostrConnectRequest};
    use std::collections::BTreeSet;

    const T: Duration = Duration::from_millis(300);

    struct World {
        _dir: tempfile::TempDir,
        enrich: SqliteEnrichmentRepository,
        onto: OxigraphOntologyRepository,
        store: PairingStore,
        human: Keys,
        device: String,
        agent: Keys,
        signer: FakeSigner,
        request: NostrEvent,
        case: StoredProposal,
    }

    async fn world(case_id: &str) -> World {
        let dir = tempfile::tempdir().unwrap();
        let enrich = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxi"))
            .await
            .unwrap();
        let store = PairingStore::open(&dir.path().join("hs.sqlite3"))
            .await
            .unwrap();
        let (human, agent) = (Keys::generate(), Keys::generate());
        let device = Keys::generate().public_key().to_hex();
        let signer = FakeSigner::new(human.clone(), Some("pairing-secret"));
        let request = request(&agent, case_id);
        let case = StoredProposal {
            case_id: case_id.into(),
            category: Some("knowledge_enrichment".into()),
            source_iri: None,
            proposal_json: serde_json::json!({ "request_event_id": request.id }),
            status: "pending".into(),
            created_at: 0,
            updated_at: 0,
        };
        enrich.create_or_update(&case).await.unwrap();
        // Pair from the control centre: the human binds this device.
        let pairing = headset_signer::pair(
            &signer,
            &signer.bunker_uri(),
            &human.public_key(),
            &device,
            T,
        )
        .await
        .unwrap();
        store.save(&pairing).await.unwrap();
        World {
            _dir: dir,
            enrich,
            onto,
            store,
            human,
            device,
            agent,
            signer,
            request,
            case,
        }
    }

    fn roster_authority(keys: &[&Keys], agent: &Keys) -> DecisionAuthority {
        let raw: Vec<String> = keys.iter().map(|k| k.public_key().to_hex()).collect();
        DecisionAuthority {
            roster: ApproverRoster::parse(&raw.join(",")).unwrap(),
            agent_keys: BTreeSet::from([agent.public_key().to_hex()]),
            policy: AgentOnlyPolicy::refused(),
        }
    }

    fn intent(action: &str) -> DecisionIntent {
        DecisionIntent {
            action: action.into(),
            reasoning: "Read the cited notes in the headset; the definition holds.".into(),
        }
    }

    async fn run(
        w: &World,
        authority: DecisionAuthority,
    ) -> Result<AdmittedDecision, SignerDecisionState> {
        let pairing = bound_pairing(&w.store, &w.device).await?;
        let req = w.request.clone();
        sign_and_admit(
            &w.case.case_id,
            &intent("approve"),
            &pairing,
            Some(&w.case),
            move |id| (id == req.id).then(|| req.clone()),
            authority,
            &w.signer,
            T,
            Timestamp::now(),
        )
        .await
    }

    #[tokio::test]
    async fn a_paired_headsets_decision_is_signed_by_the_human_attributed_and_applied() {
        let w = world("vc-elev-hs1").await;
        let admitted = run(&w, roster_authority(&[&w.human], &w.agent))
            .await
            .unwrap();
        let signed = admitted.signed().cloned().unwrap();
        let human = w.human.public_key().to_hex();
        assert_eq!(signed.signer, human);
        assert_eq!(signed.request_event_id, w.request.id);
        assert_eq!(signed.event.kind, 31403);
        // The signer was asked for exactly the control centre's template.
        let seen = w.signer.seen.lock().unwrap().clone();
        let Some(NostrConnectRequest::SignEvent(asked)) = seen.last() else {
            panic!("no sign_event request: {seen:?}");
        };
        assert_eq!(asked.pubkey, w.human.public_key());
        let (tags, content) = signed_decision::decision_template(
            "vc-elev-hs1",
            &w.request.id,
            "approve",
            &intent("approve").reasoning,
            None,
        )
        .unwrap();
        assert_eq!(asked.content, content);
        assert_eq!(signed.event.content, content);
        assert_eq!(signed.event.tags, tags);

        // Through the same commit as any decision: attributed and written back.
        let record = record_decision_signed("vc-elev-hs1", &admitted.body, Some(&signed)).unwrap();
        assert!(record.attributed);
        assert_eq!(record.approver_label.as_deref(), Some("human"));
        let out = commit_decision(&w.enrich, &w.onto, &record, Some(&signed))
            .await
            .unwrap();
        assert!(out.inserted && out.writeback_committed);
        let rows = w.enrich.decisions_for("vc-elev-hs1").await.unwrap();
        assert_eq!(rows[0].broker_pubkey.as_deref(), Some(human.as_str()));
        assert_eq!(
            rows[0].decision_event_id.as_deref(),
            Some(signed.event_id.as_str())
        );
        assert_eq!(
            w.enrich.get("vc-elev-hs1").await.unwrap().unwrap().status,
            "approved"
        );
    }

    #[tokio::test]
    async fn a_signer_that_returns_a_different_event_is_refused() {
        for (b, what) in [
            (Behaviour::AlterContent, "content"),
            (Behaviour::AlterKind, "kind"),
            (Behaviour::AlterTags, "tags"),
            (Behaviour::OtherKey, "signed by"),
        ] {
            let w = world("vc-elev-hs2").await;
            w.signer.set(b);
            let err = run(&w, roster_authority(&[&w.human], &w.agent))
                .await
                .unwrap_err();
            match err {
                SignerDecisionState::Refused { code, error } => {
                    assert_eq!(code, "signer_altered_event", "{b:?}");
                    assert!(error.contains(what), "{b:?}: {error}");
                }
                other => panic!("{b:?}: {other:?}"),
            }
            assert!(w
                .enrich
                .decisions_for("vc-elev-hs2")
                .await
                .unwrap()
                .is_empty());
        }
    }

    #[tokio::test]
    async fn a_signer_off_the_roster_is_refused_and_nothing_is_recorded() {
        let w = world("vc-elev-hs3").await;
        let someone_else = Keys::generate();
        let err = run(&w, roster_authority(&[&someone_else], &w.agent))
            .await
            .unwrap_err();
        assert_eq!(
            err,
            SignerDecisionState::Refused {
                code: "decision_signer_not_approver".into(),
                error: DecisionRefusal::NotOnRoster.message(),
            }
        );
        assert!(w
            .enrich
            .decisions_for("vc-elev-hs3")
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            w.enrich.get("vc-elev-hs3").await.unwrap().unwrap().status,
            "pending"
        );
    }

    #[tokio::test]
    async fn a_timeout_or_a_decline_leaves_the_case_open() {
        let w = world("vc-elev-hs4").await;
        w.signer.set(Behaviour::Silent);
        let err = run(&w, roster_authority(&[&w.human], &w.agent))
            .await
            .unwrap_err();
        assert_eq!(err, SignerDecisionState::TimedOut);
        w.signer.set(Behaviour::Decline);
        let err = run(&w, roster_authority(&[&w.human], &w.agent))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, SignerDecisionState::Refused { code, .. } if code == "signer_refused"),
            "{err:?}"
        );
        assert!(w
            .enrich
            .decisions_for("vc-elev-hs4")
            .await
            .unwrap()
            .is_empty());
        assert_eq!(
            w.enrich.get("vc-elev-hs4").await.unwrap().unwrap().status,
            "pending"
        );
    }

    #[tokio::test]
    async fn an_unbound_device_and_an_unpaired_device_are_refused() {
        let w = world("vc-elev-hs5").await;
        let stranger = Keys::generate().public_key().to_hex();
        let err = bound_pairing(&w.store, &stranger).await.unwrap_err();
        assert!(
            matches!(&err, SignerDecisionState::Refused { code, .. } if code == "device_not_paired")
        );

        // Unpair, then decide: refused, and the signer is never asked.
        let asked_before = w.signer.seen.lock().unwrap().len();
        assert!(w
            .store
            .remove(&w.human.public_key().to_hex(), &w.device)
            .await
            .unwrap());
        let err = run(&w, roster_authority(&[&w.human], &w.agent))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, SignerDecisionState::Refused { code, .. } if code == "device_not_paired")
        );
        assert_eq!(w.signer.seen.lock().unwrap().len(), asked_before);
    }

    #[tokio::test]
    async fn a_short_rationale_on_a_high_tier_case_is_refused_before_the_signer_is_asked() {
        let w = world("vc-elev-hs6").await;
        let high = crate::services::signed_decision::test_support::sign(
            &w.agent,
            31402,
            vec![
                vec!["d".into(), "vc-elev-hs6".into()],
                vec!["risk-tier".into(), "high".into()],
            ],
            r#"{"fields":{}}"#,
        );
        let mut case = w.case.clone();
        case.proposal_json = serde_json::json!({ "request_event_id": high.id });
        let pairing = bound_pairing(&w.store, &w.device).await.unwrap();
        let asked_before = w.signer.seen.lock().unwrap().len();
        let err = sign_and_admit(
            "vc-elev-hs6",
            &DecisionIntent {
                action: "approve".into(),
                reasoning: "ok".into(),
            },
            &pairing,
            Some(&case),
            |id| (id == high.id).then(|| high.clone()),
            roster_authority(&[&w.human], &w.agent),
            &w.signer,
            T,
            Timestamp::now(),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, SignerDecisionState::Refused { code, .. } if code == "rationale_required")
        );
        assert_eq!(w.signer.seen.lock().unwrap().len(), asked_before);
    }

    #[actix_web::test]
    async fn the_decide_cores_answer_becomes_the_headsets_state() {
        let ok = HttpResponse::Ok().json(serde_json::json!({
            "attributed": true, "decision_event_id": "ab", "approver_label": "human",
            "no_human_signer": false, "writeback_committed": true,
        }));
        assert_eq!(
            state_from_response(ok).await,
            SignerDecisionState::Applied {
                decision_event_id: "ab".into(),
                attributed: true,
                approver_label: Some("human".into()),
                no_human_signer: false,
                writeback_committed: true,
            }
        );
        let no = HttpResponse::ServiceUnavailable()
            .json(serde_json::json!({ "code": "forum_not_configured", "error": "no forum" }));
        assert_eq!(
            state_from_response(no).await,
            SignerDecisionState::Refused {
                code: "forum_not_configured".into(),
                error: "no forum".into()
            }
        );
    }
}
