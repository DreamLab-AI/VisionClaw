//! Headset decisions through the human's own remote signer (NIP-46).
//!
//! Owner ruling, 2026-12-20: "go with NIP-46 for the headset". See
//! [`crate::services::headset_signer`] for the client. Routes, all inside the
//! power-user-gated `/api/broker` scope (the identity is the NIP-98 signer of
//! each request):
//!
//! * `POST   /api/broker/headset-signer/device-codes` — called by the headset
//!   with its device-key NIP-98 identity: a one-time pairing code bound to that
//!   device key (five minutes, single use), which the headset shows.
//! * `POST   /api/broker/headset-signer/pairings` `{device_pubkey, bunker_uri,
//!   device_code}` — the signed-in human pairs their remote signer for one
//!   headset, binding that headset's device key to themselves. The signer must
//!   report the human's own key; `device_code` must be the headset's live code
//!   (403 `device_proof_required`), and a headset paired to someone else is
//!   refused until they unpair it (409 `device_paired_to_other`).
//! * `POST   /api/broker/headset-signer/nostrconnect` `{device_pubkey, relays,
//!   device_code}` (same two checks)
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
use crate::services::forum_result::ResultDecision;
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
    /// The one-time pairing code the headset shows, obtained by a request the
    /// device signed with its own key: proof the device takes part.
    #[serde(default)]
    pub device_code: String,
}

/// The pair-by-code request body.
#[derive(Debug, Deserialize)]
pub struct NostrConnectRequestBody {
    /// The headset's device key (hex), shown on the headset.
    pub device_pubkey: String,
    /// Relays the signer will answer on (required, at least one).
    #[serde(default)]
    pub relays: Vec<String>,
    /// The one-time pairing code the headset shows (see [`PairRequest`]).
    #[serde(default)]
    pub device_code: String,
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

/// Why a pairing was refused, as an HTTP status and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PairRefusal {
    pub(crate) status: actix_web::http::StatusCode,
    pub(crate) code: String,
    pub(crate) error: String,
}

impl PairRefusal {
    fn new(status: actix_web::http::StatusCode, code: &str, error: impl Into<String>) -> Self {
        Self {
            status,
            code: code.to_string(),
            error: error.into(),
        }
    }

    fn response(&self) -> HttpResponse {
        HttpResponse::build(self.status).json(serde_json::json!({
            "success": false, "code": self.code, "error": self.error,
        }))
    }
}

/// The checks every pairing passes before the human's signer is contacted
/// (independent review, 2026-12-21, finding 4):
///
/// 1. a device paired to a DIFFERENT human is refused (409
///    `device_paired_to_other`): that human must unpair it first;
/// 2. the device must have proved it holds its key: `device_code` must be the
///    live one-time code issued to that device key by a request the device
///    signed ([`headset_signer::DeviceChallenges`]), else 403
///    `device_proof_required`. The code is used up either way it is right.
///
/// The store re-checks the first at save time, in the same statement as the
/// write, so a concurrent pairing cannot slip between.
pub(crate) async fn pairing_gate(
    store: &headset_signer::PairingStore,
    codes: &headset_signer::DeviceChallenges,
    human_hex: &str,
    device_pubkey: &str,
    device_code: &str,
) -> Result<(), PairRefusal> {
    use actix_web::http::StatusCode;
    match store.human_of(device_pubkey).await {
        Ok(Some(owner)) if !owner.eq_ignore_ascii_case(human_hex) => {
            return Err(PairRefusal::new(
                StatusCode::CONFLICT,
                "device_paired_to_other",
                "this headset is paired to someone else; they must unpair it first",
            ))
        }
        Ok(_) => {}
        Err(e) => {
            return Err(PairRefusal::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "headset_signer_store",
                e,
            ))
        }
    }
    if !codes.consume(device_pubkey, human_hex, device_code) {
        return Err(PairRefusal::new(
            StatusCode::FORBIDDEN,
            "device_proof_required",
            "the pairing code is missing, wrong, used or expired; ask the headset for a new one",
        ));
    }
    Ok(())
}

fn save_refusal(e: headset_signer::PairingSaveError) -> PairRefusal {
    use actix_web::http::StatusCode;
    let status = match e {
        headset_signer::PairingSaveError::PairedToOther => StatusCode::CONFLICT,
        headset_signer::PairingSaveError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    PairRefusal::new(status, e.code(), e.to_string())
}

/// Pair `body.device_pubkey` with the signed-in human `human_hex`'s remote
/// signer from a `bunker://` URI and save the pairing, after the
/// [`pairing_gate`].
pub(crate) async fn pair_with_bunker(
    store: &headset_signer::PairingStore,
    codes: &headset_signer::DeviceChallenges,
    transport: &dyn Nip46Transport,
    human_hex: &str,
    body: &PairRequest,
    timeout: Duration,
) -> Result<SignerPairing, PairRefusal> {
    use actix_web::http::StatusCode;
    let Ok(human) = PublicKey::from_hex(human_hex) else {
        return Err(PairRefusal::new(
            StatusCode::BAD_REQUEST,
            "caller_key_invalid",
            "the signed-in identity is not a public key",
        ));
    };
    if body.device_pubkey.trim().eq_ignore_ascii_case(human_hex) {
        return Err(PairRefusal::new(
            StatusCode::BAD_REQUEST,
            "device_key_invalid",
            "the device key is your own key; give the headset's device key",
        ));
    }
    pairing_gate(
        store,
        codes,
        human_hex,
        &body.device_pubkey,
        &body.device_code,
    )
    .await?;
    let pairing = headset_signer::pair(
        transport,
        &body.bunker_uri,
        &human,
        &body.device_pubkey,
        timeout,
    )
    .await
    .map_err(|e| {
        let status = match e {
            SignerError::TimedOut => StatusCode::GATEWAY_TIMEOUT,
            SignerError::Transport(_) => StatusCode::BAD_GATEWAY,
            SignerError::WrongUser { .. } => StatusCode::CONFLICT,
            _ => StatusCode::BAD_REQUEST,
        };
        PairRefusal::new(status, e.code(), e.message())
    })?;
    store.save(&pairing).await.map_err(|e| {
        warn!("[headset-signer] pairing save failed: {e}");
        save_refusal(e)
    })?;
    Ok(pairing)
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
    match pair_with_bunker(
        &hs.store,
        &hs.device_codes,
        hs.transport.as_ref(),
        &user.pubkey,
        &body,
        headset_signer::PAIRING_TIMEOUT,
    )
    .await
    {
        Ok(pairing) => {
            info!(
                "[headset-signer] {} paired device {} with signer {}",
                user.pubkey,
                pairing.device_pubkey,
                pairing.signer_pubkey.to_hex()
            );
            HttpResponse::Created().json(pairing.view())
        }
        Err(refusal) => {
            warn!(
                "[headset-signer] pairing refused for {}: {} {}",
                user.pubkey, refusal.code, refusal.error
            );
            refusal.response()
        }
    }
}

/// `POST /api/broker/headset-signer/device-codes` — called by the HEADSET,
/// whose request is signed with its device key (NIP-98, the identity its
/// decision intents carry). Issues a one-time pairing code bound to that
/// device key, valid for [`headset_signer::DEVICE_CODE_TTL`]; the headset
/// shows it and the human types it into the pairing form.
pub async fn device_code(user: AuthenticatedUser, state: web::Data<AppState>) -> HttpResponse {
    let Some(hs) = signer_of(&state) else {
        return service_unavailable();
    };
    let device = user.pubkey.to_ascii_lowercase();
    if PublicKey::from_hex(&device).is_err() {
        return HttpResponse::BadRequest().json(serde_json::json!({
            "success": false, "code": "device_key_invalid",
            "error": "the request is not signed by a device key",
        }));
    }
    let code = hs.device_codes.issue(&device);
    info!("[headset-signer] issued a pairing code to device {device}");
    HttpResponse::Created().json(serde_json::json!({
        "device_pubkey": device,
        "device_code": code,
        "expires_in_secs": headset_signer::DEVICE_CODE_TTL.as_secs(),
    }))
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
    if let Err(refusal) = pairing_gate(
        &hs.store,
        &hs.device_codes,
        &user.pubkey,
        &body.device_pubkey,
        &body.device_code,
    )
    .await
    {
        warn!(
            "[headset-signer] nostrconnect pairing refused for {}: {} {}",
            user.pubkey, refusal.code, refusal.error
        );
        return refusal.response();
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

/// `GET /api/broker/results`: agents' results in the forum that wait for the human behind
/// this headset (ADR-2262, decision 14).
pub async fn results(user: AuthenticatedUser, state: web::Data<AppState>) -> HttpResponse {
    let Some(forum) = state.forum_results.clone() else {
        return HttpResponse::Ok().json(serde_json::json!({ "set_up": false, "results": [] }));
    };
    HttpResponse::Ok().json(match forum.waiting(&user.pubkey).await {
        Ok(results) => serde_json::json!({ "set_up": true, "results": results }),
        Err((code, error)) => serde_json::json!({
            "set_up": true, "results": [], "code": code, "error": error,
        }),
    })
}

/// `POST /api/broker/results/{request}/signer-decisions`: decide on one. As with a case the
/// answer is 202, and [`decision_state`] tells how it goes.
pub async fn decide_result(
    user: AuthenticatedUser,
    path: web::Path<String>,
    body: web::Json<ResultDecision>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let (Some(hs), Some(forum)) = (signer_of(&state), state.forum_results.clone()) else {
        return service_unavailable();
    };
    let request = path.into_inner();
    let request_id = hs.requests.start(&user.pubkey, &request);
    let answer = serde_json::json!({
        "request_id": request_id,
        "case_id": request,
        "state": "awaiting_signer",
    });
    actix_web::rt::spawn(async move {
        let decided = forum
            .decide(&user.pubkey, &request, body.into_inner())
            .await;
        hs.requests.finish(&request_id, decided);
    });
    HttpResponse::Accepted().json(answer)
}

/// Register the routes inside the broker scope.
pub fn register(scope: actix_web::Scope) -> actix_web::Scope {
    scope
        .route("/headset-signer/pairings", web::post().to(pair))
        .route("/headset-signer/pairings", web::get().to(list))
        .route("/headset-signer/device-codes", web::post().to(device_code))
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
        .route("/results", web::get().to(results))
        .route(
            "/results/{request}/signer-decisions",
            web::post().to(decide_result),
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
            now_s: crate::handlers::enrichment_proposals_handler::now_s(),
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

    /// Independent review, finding 4 (MEDIUM): the device key is public and
    /// pairing needed no proof from the device, so any authenticated user
    /// could re-pair another person's headset to their own signer (the store
    /// replaced the pairing on conflict). The headset's next decision would
    /// then be signed by the attacker's signer.
    #[tokio::test]
    async fn attack_another_user_re_pairs_someone_elses_headset() {
        use crate::services::headset_signer::DeviceChallenges;
        let dir = tempfile::tempdir().unwrap();
        let store = PairingStore::open(&dir.path().join("hs.sqlite3"))
            .await
            .unwrap();
        let codes = DeviceChallenges::default();
        let (owner, attacker, device) = (Keys::generate(), Keys::generate(), Keys::generate());
        let device_hex = device.public_key().to_hex();
        let owners_signer = FakeSigner::new(owner.clone(), None);
        let attackers_signer = FakeSigner::new(attacker.clone(), None);

        // The owner pairs with the code their headset shows.
        let mine = PairRequest {
            device_pubkey: device_hex.clone(),
            bunker_uri: owners_signer.bunker_uri(),
            device_code: codes.issue(&device_hex),
        };
        pair_with_bunker(
            &store,
            &codes,
            &owners_signer,
            &owner.public_key().to_hex(),
            &mine,
            T,
        )
        .await
        .expect("the owner pairs their own headset");

        // The attacker knows the device key (it is public) but not its secret,
        // so has no code; a guessed or reused code fails the same way.
        for guess in ["", "AAAAAAAA", mine.device_code.as_str()] {
            let theirs = PairRequest {
                device_pubkey: device_hex.clone(),
                bunker_uri: attackers_signer.bunker_uri(),
                device_code: guess.into(),
            };
            let taken = pair_with_bunker(
                &store,
                &codes,
                &attackers_signer,
                &attacker.public_key().to_hex(),
                &theirs,
                T,
            )
            .await;
            assert!(taken.is_err(), "the attacker re-paired the headset");
            assert_eq!(taken.unwrap_err().code, "device_paired_to_other");
        }
        let bound = store.for_device(&device_hex).await.unwrap().unwrap();
        assert_eq!(
            bound.human_pubkey,
            owner.public_key(),
            "the headset now signs as someone else"
        );
        // The attacker's signer was never contacted.
        assert!(attackers_signer.seen.lock().unwrap().is_empty());
    }

    /// Neighbours of finding 4: the device proof, the store-level refusal,
    /// re-pairing by the same human, and pairing after an unpair.
    #[tokio::test]
    async fn pairing_needs_the_devices_live_code_and_a_free_device() {
        use crate::services::headset_signer::{
            DeviceChallenges, PairingSaveError, DEVICE_CODE_MAX_FAILURES,
        };
        let dir = tempfile::tempdir().unwrap();
        let store = PairingStore::open(&dir.path().join("hs.sqlite3"))
            .await
            .unwrap();
        let codes = DeviceChallenges::default();
        let (human, other, device, device2) = (
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
        );
        let (dev, dev2) = (device.public_key().to_hex(), device2.public_key().to_hex());
        let signer = FakeSigner::new(human.clone(), None);
        let others = FakeSigner::new(other.clone(), None);
        let me = human.public_key().to_hex();
        let req = |code: String, uri: String, d: &str| PairRequest {
            device_pubkey: d.into(),
            bunker_uri: uri,
            device_code: code,
        };

        // No code, a code for another device, a wrong code: refused, nothing
        // stored, the signer not contacted.
        let code2 = codes.issue(&dev2);
        for code in [String::new(), code2.clone(), "ZZZZZZZZ".into()] {
            let r = pair_with_bunker(
                &store,
                &codes,
                &signer,
                &me,
                &req(code, signer.bunker_uri(), &dev),
                T,
            )
            .await
            .unwrap_err();
            assert_eq!(
                (r.status.as_u16(), r.code.as_str()),
                (403, "device_proof_required")
            );
        }
        assert!(store.for_device(&dev).await.unwrap().is_none());
        assert!(signer.seen.lock().unwrap().is_empty());

        // The right code, typed loosely, pairs; it is single use.
        let code = codes.issue(&dev);
        let typed = format!("{}-{} ", &code[..4], code[4..].to_lowercase());
        pair_with_bunker(
            &store,
            &codes,
            &signer,
            &me,
            &req(typed.clone(), signer.bunker_uri(), &dev),
            T,
        )
        .await
        .unwrap();
        let r = pair_with_bunker(
            &store,
            &codes,
            &signer,
            &me,
            &req(typed, signer.bunker_uri(), &dev),
            T,
        )
        .await
        .unwrap_err();
        assert_eq!(r.code, "device_proof_required");
        // The same human re-pairs with a fresh code.
        pair_with_bunker(
            &store,
            &codes,
            &signer,
            &me,
            &req(codes.issue(&dev), signer.bunker_uri(), &dev),
            T,
        )
        .await
        .unwrap();

        // Repeated wrong guesses lock the guessing human out of a code.
        let code = codes.issue(&dev2);
        for _ in 0..DEVICE_CODE_MAX_FAILURES {
            assert!(!codes.consume(&dev2, &me, "WRONGWRO"));
        }
        assert!(
            !codes.consume(&dev2, &me, &code),
            "a code survived repeated wrong guesses by the same human"
        );

        // The store refuses a different human even past the gate (a race).
        let mut theirs = crate::services::headset_signer::pair(
            &others,
            &others.bunker_uri(),
            &other.public_key(),
            &dev,
            T,
        )
        .await
        .unwrap();
        assert_eq!(
            store.save(&theirs).await,
            Err(PairingSaveError::PairedToOther)
        );
        assert_eq!(
            store.for_device(&dev).await.unwrap().unwrap().human_pubkey,
            human.public_key()
        );

        // After the owner unpairs, the other human may pair it (with a code).
        assert!(store.remove(&me, &dev).await.unwrap());
        pair_with_bunker(
            &store,
            &codes,
            &others,
            &other.public_key().to_hex(),
            &req(codes.issue(&dev), others.bunker_uri(), &dev),
            T,
        )
        .await
        .unwrap();
        theirs = store.for_device(&dev).await.unwrap().unwrap();
        assert_eq!(theirs.human_pubkey, other.public_key());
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
