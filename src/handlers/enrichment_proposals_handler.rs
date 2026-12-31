//! Enrichment-proposals governance decision endpoint — closes the broker
//! write-back loop with a DURABLE store and a REAL KG write.
//!
//! agentbox `management-api/routes/broker-bridge.js:361` POSTs broker decisions
//! to VisionClaw at `POST /api/enrichment-proposals/:id/decide`. This handler
//!   1. validates the broker decision payload,
//!   2. mints PROV-O provenance URNs through the converged `crate::uri` minter
//!      (an `execution` activity URN content-addressed over the decision, and a
//!      `kg` proposal URN when the broker pubkey scopes it),
//!   3. PERSISTS the decision into the durable [`SqliteEnrichmentRepository`]
//!      (`data/enrichment.sqlite3`) — INSERT decision + UPDATE proposal status,
//!      atomically — and
//!   4. on an *attributed approval*, performs a REAL fenced Oxigraph write into
//!      `:summary` via [`OxigraphOntologyRepository::append_derived_summary`],
//!      then flips `writeback_committed`.
//!
//! ## writeback_triggered vs writeback_committed
//!
//! The previous in-memory ghost (a `Lazy<Mutex<Vec>>` + a `writeback_triggered`
//! flag) CLAIMED a write-back but performed no write — `triggered` was a lie.
//! That is deleted. Now the two facts are separated and both persisted:
//!   * `writeback_triggered` — outcome qualifies (approve) AND attributed.
//!   * `writeback_committed`  — the Oxigraph derived write actually returned Ok.
//!
//! The agentbox broker-bridge should key true closure off `committed`.
//!
//! Unattributed approvals are recorded durably (status transitions) but
//! `writeback_committed` stays `false`: there is no owner DID to scope an
//! owner-less KG node, so no fact is written. This preserves the loop while
//! refusing to write owner-less facts — by design, not a bug.

use actix_web::{web, HttpRequest, HttpResponse};
use log::{debug, info, warn};
use serde::{Deserialize, Serialize};

use crate::actors::messages::{BroadcastAudience, BroadcastMessage};
use crate::actors::ClientCoordinatorActor;
use crate::adapters::sqlite_enrichment_repository::{
    CaseState, DecisionProvenance, EnrichmentProposal as StoredProposal, EnrichmentStoreError,
    SqliteEnrichmentRepository, StoredDecision, UnsignedDecision,
};
use crate::adapters::OxigraphOntologyRepository;
use crate::domain::broker::{
    BrokerCase, CaseCategory, DecisionOrchestrator, DecisionOutcome, SubjectKind, SubjectRef,
};
use crate::services::broker_events;
use crate::services::liveness_harness::CANARY_REC2_CASE;
use crate::services::signed_decision::{
    self, AgentOnlyPolicy, ApproverRoster, DecisionRefusal, VerifiedDecision,
    UNSIGNED_ADMINISTRATIVE_LABEL,
};
use crate::uri;
use crate::utils::log_filter::{forum_addresses, stored_reason};
use crate::AppState;
use nostr_bbs_core::event::NostrEvent;
use std::collections::BTreeSet;

/// Broker decision payload (the body the decide routes accept).
///
/// Attribution (2026-12-20): a decision is attributed only when it carries a
/// signed kind-31403 (`signed_decision`) that verifies, binds to the signed
/// kind-31402 it answers and is signed by a roster approver
/// ([`crate::services::signed_decision`]). `broker_pubkey` in the body never
/// attributes a decision on the decide routes; it is accepted for wire
/// compatibility and dropped with a warning.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BrokerDecisionRequest {
    /// The verdict: "approve" / "reject" / etc. Accepts `outcome` (agentbox
    /// field name) or `decision`/`verdict` as aliases. With a signed decision
    /// it may be omitted (the signed content supplies it) and, if present,
    /// must equal the signed action.
    #[serde(default, alias = "decision", alias = "verdict")]
    pub outcome: String,
    /// The attribution the decide core records. Set by the server only: on the
    /// decide routes from a verified signed decision, on the ingest write-back
    /// route from the authenticated caller. A value in a decide-route body is
    /// discarded.
    #[serde(default, alias = "pubkey")]
    pub broker_pubkey: Option<String>,
    /// Free-text rationale.
    #[serde(default, alias = "note")]
    pub reasoning: Option<String>,
    /// The forum's effective tier for this case, when the bridge forwards it:
    /// `nostr_bbs_core::governance::effective_tier`, the operator's task
    /// properties bounding the agent's declaration from below (forum
    /// ADR-2011). The gate takes the stricter of this and the declared tier,
    /// so a forwarded tier can only tighten it (estate register ER-7).
    #[serde(default)]
    pub effective_tier: Option<String>,
    /// The human's signed kind-31403 decision, as a NIP-01 event object.
    #[serde(default, alias = "signedDecision")]
    pub signed_decision: Option<serde_json::Value>,
    /// The agent's signed kind-31402 request the decision answers. Optional
    /// when VisionClaw published the request itself: it is then read from the
    /// ACSP request journal by the decision's `e` tag.
    #[serde(default, alias = "signedRequest")]
    pub signed_request: Option<serde_json::Value>,
}

/// Classify an outcome → `(writeback, status)`. `writeback` is true for
/// approval verbs; `status` is the coarse decided sub-state mirrored from the
/// durable store's mapping. Shared by `record_decision` and the persistence path.
fn classify(outcome: &str) -> (bool, &'static str) {
    let o = outcome.trim().to_ascii_lowercase();
    match o.as_str() {
        "approve" | "approved" | "accept" | "accepted" | "promote" => (true, "approved"),
        s if s.starts_with("reject") => (false, "rejected"),
        _ => (false, "reviewed"),
    }
}

/// What a recorded decision's attribution rests on. Serialised as `signed`,
/// `unsigned-administrative` or `none`, and shown as such wherever a decision
/// appears.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum AttributionKind {
    /// A verified signed kind-31403 from a roster approver.
    Signed,
    /// An unsigned administrative write through `POST /api/ingest/writeback`
    /// by the authenticated key that made it: no 31403, no roster, no
    /// self-approval check, no custodial guard. Never attributed.
    UnsignedAdministrative,
    /// A decide-route recommendation with no signed event; never applied.
    None,
}

impl AttributionKind {
    /// The wire and history name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Signed => "signed",
            Self::UnsignedAdministrative => UNSIGNED_ADMINISTRATIVE_LABEL,
            Self::None => "none",
        }
    }

    /// Whether a decision of this kind closes the case and may write back.
    /// A recommendation does neither.
    pub fn applies(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// A recorded governance decision (the durable audit record).
#[derive(Clone, Serialize, PartialEq)]
pub struct RecordedDecision {
    pub case_id: String,
    pub outcome: String,
    /// True only for a verified signed kind-31403 ([`AttributionKind::Signed`]).
    pub attributed: bool,
    /// What the attribution rests on.
    pub attribution: AttributionKind,
    pub broker_pubkey: Option<String>,
    pub reasoning: Option<String>,
    /// Whether this outcome triggers a KG write-back (approve + later gated on
    /// attribution at the write site).
    pub writeback_triggered: bool,
    /// PROV-O activity URN (`urn:visionclaw:execution:<sha256-12>`).
    pub activity_urn: String,
    /// `urn:visionclaw:kg:<pubkey>:<sha256-12>` when attributed, else `None`.
    pub proposal_urn: Option<String>,
    /// Owner DID when attributed (`did:nostr:<pubkey>`).
    pub owner_did: Option<String>,
    pub decided_at_ms: u64,
    /// The roster label of the deciding key, `human` or `custodial`, or
    /// [`UNSIGNED_ADMINISTRATIVE_LABEL`] for an unsigned administrative write;
    /// `None` for an unattributed recommendation.
    pub approver_label: Option<String>,
    /// True when no human signed anywhere: a custodial key approved a
    /// proposal no human roster key signed.
    pub no_human_signer: bool,
    /// Hex public key that signed the proposal (kind 31402) the decision
    /// answers, when it arrived signed.
    pub request_signer: Option<String>,
}

/// Every field but the words of the reasoning, which can name pages that not everybody may see:
/// this is what the log prints.
impl std::fmt::Debug for RecordedDecision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = serde_json::to_value(self).map_err(|_| std::fmt::Error)?;
        if let Some(words) = &self.reasoning {
            shown["reasoning"] = format!("{} characters", words.chars().count()).into();
        }
        write!(f, "RecordedDecision {shown}")
    }
}

/// JSON response — mirrors the shape the agentbox broker-bridge expects, now
/// with the truthful `writeback_committed` bit alongside `writeback_triggered`.
#[derive(Debug, Serialize)]
struct DecideResponse {
    success: bool,
    decision: String,
    attributed: bool,
    /// `signed`, `unsigned-administrative` or `none`.
    attribution: AttributionKind,
    writeback_triggered: bool,
    /// True only when the Oxigraph derived write actually landed.
    writeback_committed: bool,
    activity_urn: String,
    proposal_urn: Option<String>,
    owner_did: Option<String>,
    /// gap-close item 2 (ADR-130 Decision 2): whether the human's signed
    /// kind-31403 was forwarded to the forum. `published` — the relay accepted
    /// it; `failed` — an AcspClient is configured but the publish was
    /// rejected/errored; `skipped` — no AcspClient is configured (the loop is
    /// degraded and this bit makes it visible rather than silent);
    /// `not_signed` — the decision carried no signed event, so nothing is
    /// published (VisionClaw signs no decision of its own).
    forum_projection: &'static str,
    /// The signed kind-31403's event id when the decision arrived signed.
    decision_event_id: Option<String>,
    /// True when this exact signed decision was already recorded; nothing was
    /// recorded or written by this call.
    replayed: bool,
    /// `human` or `custodial` (an agent-held backup key), `null` when
    /// unattributed or off the roster.
    approver_label: Option<String>,
    /// True when no human signed anywhere (agent-only sign-off).
    no_human_signer: bool,
}

/// WS broadcast envelope for the audit surface.
#[derive(Debug, Serialize)]
struct DecisionBroadcast<'a> {
    #[serde(rename = "type")]
    type_: &'static str,
    data: &'a RecordedDecision,
}

// Shared service credential for unattended service-to-service callers: the
// agentbox broker-bridge authenticates against the same `VISIONCLAW_AGENT_KEY`
// the image-gen agent-submit route uses. Both now fail closed (ADR-2093).

/// Returns `Ok(())` when the request bears the valid service credential, else
/// an `Unauthorized` response the caller can short-circuit on.
fn require_agent_key(req: &HttpRequest) -> Result<(), HttpResponse> {
    let provided = req
        .headers()
        .get("x-agent-key")
        .and_then(|v| v.to_str().ok());
    if !crate::utils::agent_key::check_agent_key(
        std::env::var("VISIONCLAW_AGENT_KEY").ok().as_deref(),
        provided,
    ) {
        warn!("[enrichment-decide] rejected: invalid or missing X-Agent-Key");
        return Err(HttpResponse::Unauthorized().json(serde_json::json!({
            "success": false,
            "error": "Invalid or missing X-Agent-Key header",
        })));
    }
    Ok(())
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Pure core: validate + mint provenance + build the durable record. Unit-
/// testable without the actix actor or the store.
pub(crate) fn record_decision(
    case_id: &str,
    req: &BrokerDecisionRequest,
) -> Result<RecordedDecision, &'static str> {
    record_decision_signed(case_id, req, None)
}

/// [`record_decision`] for a decision that may carry a verified signed event.
///
/// The decision is attributed if and only if `signed` is given, to its signer.
/// [`VerifiedDecision`] can only be built by
/// [`signed_decision::verify_signed_decision`], so nothing else can make this
/// record attributed: `req.broker_pubkey` is never read here. The signed
/// event's id joins the activity URN, so two distinct signed decisions with
/// the same verb and signer never share an activity, and its roster label and
/// no-human-signer mark travel into the record.
pub(crate) fn record_decision_signed(
    case_id: &str,
    req: &BrokerDecisionRequest,
    signed: Option<&VerifiedDecision>,
) -> Result<RecordedDecision, &'static str> {
    let outcome = checked_outcome(case_id, req)?;
    let (writeback_triggered, _status) = classify(outcome);
    let signer = signed.map(|v| v.signer.as_str());
    let (owner_did, proposal_urn) = owner_scope(case_id, signer);
    // PROV-O activity: content-addressed over the full decision tuple so the
    // same decision is idempotent and the crossing round-trips via BC20.
    let activity_urn = match signed {
        None => uri::execution(format!("enrichment-decide:{case_id}:{outcome}:anon")),
        Some(v) => uri::execution(format!(
            "enrichment-decide:{case_id}:{outcome}:{}:{}",
            v.signer, v.event_id
        )),
    };
    Ok(RecordedDecision {
        case_id: case_id.to_string(),
        outcome: outcome.to_string(),
        attributed: signed.is_some(),
        attribution: if signed.is_some() {
            AttributionKind::Signed
        } else {
            AttributionKind::None
        },
        broker_pubkey: signer.map(str::to_string),
        reasoning: req.reasoning.clone(),
        writeback_triggered,
        activity_urn,
        proposal_urn,
        owner_did,
        decided_at_ms: now_ms(),
        approver_label: signed.map(|v| v.approver_label.as_str().to_string()),
        no_human_signer: signed.is_some_and(|v| v.no_human_signer),
        request_signer: signed.map(|v| v.request_signer.clone()),
    })
}

/// The record of an unsigned administrative write through
/// `POST /api/ingest/writeback` by the authenticated key `caller` (canonical
/// 64-hex). It is NOT attributed: it carries
/// [`UNSIGNED_ADMINISTRATIVE_LABEL`] as its label in the stored row, the API,
/// the case history, the KPIs and the write-back provenance. The write is
/// scoped to `caller` exactly as before (owner DID and proposal URN), so where
/// it lands is unchanged; whether the route may write at all is the owner's
/// open decision.
pub(crate) fn record_administrative_write(
    case_id: &str,
    req: &BrokerDecisionRequest,
    caller: &str,
) -> Result<RecordedDecision, &'static str> {
    let outcome = checked_outcome(case_id, req)?;
    if !uri::is_pubkey_hex(caller) {
        return Err("an administrative write needs the caller's canonical key");
    }
    let (writeback_triggered, _status) = classify(outcome);
    let (owner_did, proposal_urn) = owner_scope(case_id, Some(caller));
    Ok(RecordedDecision {
        case_id: case_id.to_string(),
        outcome: outcome.to_string(),
        attributed: false,
        attribution: AttributionKind::UnsignedAdministrative,
        broker_pubkey: Some(caller.to_string()),
        reasoning: req.reasoning.clone(),
        writeback_triggered,
        activity_urn: uri::execution(format!(
            "enrichment-decide:{case_id}:{outcome}:{caller}:{UNSIGNED_ADMINISTRATIVE_LABEL}"
        )),
        proposal_urn,
        owner_did,
        decided_at_ms: now_ms(),
        approver_label: Some(UNSIGNED_ADMINISTRATIVE_LABEL.to_string()),
        no_human_signer: false,
        request_signer: None,
    })
}

/// The trimmed outcome, refusing an empty case id or outcome.
fn checked_outcome<'a>(
    case_id: &str,
    req: &'a BrokerDecisionRequest,
) -> Result<&'a str, &'static str> {
    if case_id.trim().is_empty() {
        return Err("empty case id");
    }
    let outcome = req.outcome.trim();
    if outcome.is_empty() {
        return Err("empty decision outcome");
    }
    Ok(outcome)
}

/// The owner DID and the owner-scoped proposal URN for a write by `key`.
fn owner_scope(case_id: &str, key: Option<&str>) -> (Option<String>, Option<String>) {
    match key {
        Some(pk) if uri::is_pubkey_hex(pk) => (
            uri::did_nostr(pk).ok(),
            uri::kg(pk, format!("enrichment-proposal:{case_id}")).ok(),
        ),
        _ => (None, None),
    }
}

/// Build the summary triples emitted into `:summary` on an approved + attributed
/// decision. Uses the minted proposal URN as the subject so the KG node is
/// owner-scoped + content-addressed.
fn summary_triples_for(record: &RecordedDecision) -> Vec<(String, String, String)> {
    summary_triples(
        record.proposal_urn.as_deref(),
        &record.case_id,
        &record.outcome,
        record.approver_label.as_deref(),
        record.no_human_signer,
    )
}

/// Predicate recording a decision's outcome on its write-back subject.
pub const P_ENRICHMENT_DECISION: &str = "https://narrativegoldmine.com/ns/v1#enrichmentDecision";
/// Predicate naming the roster label of the key that approved a write-back.
pub const P_APPROVER_LABEL: &str = "https://narrativegoldmine.com/ns/v1#approverLabel";
/// Predicate marking a write-back that no human signed (agent-only sign-off).
pub const P_NO_HUMAN_SIGNER: &str = "https://narrativegoldmine.com/ns/v1#noHumanSigner";

/// The `:summary` triples for one approved decision, from the columns that are
/// persisted in `enrichment_decisions`. Shared by the decide path and by the
/// regenerate replay so both produce byte-identical writes.
///
/// The write-back's provenance carries the approver's roster label
/// ([`P_APPROVER_LABEL`], `human` or `custodial`) and, for an approval no
/// human signed, [`P_NO_HUMAN_SIGNER`] `true`, so a reader of the graph cannot
/// take a custodial (agent-held) key's approval for a human's. A decision
/// recorded before labels existed has no label and gets neither triple, so its
/// replay is unchanged.
pub(crate) fn summary_triples(
    proposal_urn: Option<&str>,
    case_id: &str,
    outcome: &str,
    approver_label: Option<&str>,
    no_human_signer: bool,
) -> Vec<(String, String, String)> {
    let subject = proposal_urn
        .map(str::to_string)
        .unwrap_or_else(|| crate::uri::ngm::enrichment_proposal_iri(case_id));
    let mut triples = vec![(
        subject.clone(),
        P_ENRICHMENT_DECISION.to_string(),
        outcome.to_string(),
    )];
    if let Some(label) = approver_label {
        triples.push((
            subject.clone(),
            P_APPROVER_LABEL.to_string(),
            label.to_string(),
        ));
    }
    if no_human_signer {
        triples.push((subject, P_NO_HUMAN_SIGNER.to_string(), "true".to_string()));
    }
    triples
}

/// Route the decision through the broker domain kernel (ADR-130 Decision 2) to
/// obtain the canonical action vocabulary and any contributor-mesh-share
/// transition plan, so `broker:case_decided` carries the same
/// [`DecisionOutcome`] the ACSP producer and the forum consumer speak.
///
/// The durable [`SqliteEnrichmentRepository`](crate::adapters::sqlite_enrichment_repository)
/// stays the persistence adapter; the kernel is the storage-agnostic domain
/// model behind the decision. Returns `(action, share_plan_json)`.
///
/// This preserves the REST fallback's deliberate record-don't-reject posture: a
/// decision the kernel would flag on a domain invariant still degrades to the
/// mapped action rather than failing the already-persisted decision — the note
/// is logged, not fatal. A verb the kernel does not recognise (e.g. the coarse
/// `reviewed` sub-state) degrades to the raw outcome string.
fn derive_kernel_decision(record: &RecordedDecision) -> (String, Option<serde_json::Value>) {
    let Some(outcome) = DecisionOutcome::from_action(&record.outcome, None) else {
        return (record.outcome.clone(), None);
    };
    let broker = record
        .broker_pubkey
        .clone()
        .unwrap_or_else(|| "anon".to_string());
    // KnowledgeEnrichment cases carry no share-state ladder (no from/to), so the
    // orchestrator produces no share plan; the kernel still owns the canonical
    // action vocabulary. The creator is a sentinel URN no broker pubkey can
    // equal, so the no-self-review invariant never spuriously fires here.
    let mut case = BrokerCase::new(
        record.case_id.clone(),
        CaseCategory::KnowledgeEnrichment,
        SubjectRef {
            kind: SubjectKind::WorkArtifact,
            id: record
                .proposal_urn
                .clone()
                .unwrap_or_else(|| record.case_id.clone()),
            from_state: None,
            to_state: None,
        },
        record.case_id.clone(),
        record.reasoning.clone().unwrap_or_default(),
        "urn:visionclaw:broker-bridge",
        50,
    );
    let orchestrator = DecisionOrchestrator::new();
    match orchestrator.decide(
        &mut case,
        record.activity_urn.clone(),
        outcome.clone(),
        broker,
        record.reasoning.clone().unwrap_or_default(),
    ) {
        Ok(report) => {
            let share_plan = report.share_plan.and_then(|p| serde_json::to_value(p).ok());
            (report.entry.outcome.action_str().to_string(), share_plan)
        }
        Err(e) => {
            warn!(
                "[enrichment-decide] kernel invariant note case={}: {e}",
                record.case_id
            );
            (outcome.action_str().to_string(), None)
        }
    }
}

// ---------------------------------------------------------------------------
// FR2.2 — the server-side rationale gate (EXP-AC-002, ADR-2110 follow-on 1)
// ---------------------------------------------------------------------------
//
// The case queue disables its controls below `MIN_RATIONALE_CHARS` on a
// `high`/`critical` case, but a client-side gate is a courtesy, not a rule: any
// caller with the credential could POST a tiered decision carrying no rationale
// at all, and the 31403 would record a signed judgement in nobody's words. The
// same rule therefore runs HERE, on the one shared decide core both routes
// funnel through, and it refuses — it never fills the rationale in. A rationale
// the server authored is exactly the fabricated judgement DDD invariant 1
// forbids, and a 422 naming what is missing is the honest answer.
//
// Scope note: the tier consulted is the tier RECORDED ON THE CASE, which today
// is the proposing agent's declared `risk_tier`. PRD FR3's `effective_tier`
// (operator task properties bounding the agent's declaration from below) is a
// nostr-rust-forum clause and has not landed; when it does, this gate should
// read the effective tier from the case row instead, and tighten rather than
// loosen. Reading the declared tier in the meantime is strictly better than
// reading nothing.

/// Minimum length of a human rationale on a tier that requires one, counted
/// after trimming. Must match the client's `MIN_RATIONALE_CHARS`
/// (`client/src/features/control-center/governance/brokerCaseQueue.ts`) — the
/// two are one rule enforced in two places, not two rules.
pub const MIN_RATIONALE_CHARS: usize = 20;

/// Machine-readable code on the 422 body, so a caller can distinguish "you must
/// supply a rationale" from every other rejection without parsing prose.
pub const RATIONALE_REQUIRED_CODE: &str = "rationale_required";

/// Why a decision was refused, as the 422 body.
///
/// Carries what is missing and what would satisfy it. It deliberately carries NO
/// `reasoning` field: the server states the requirement, never a draft the human
/// could accept without writing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RationaleRejection {
    /// Always `false`, matching the shape every other rejection on this route uses.
    pub success: bool,
    pub code: &'static str,
    pub error: String,
    /// The tier that made the rationale mandatory, lowercased.
    pub tier: String,
    pub min_chars: usize,
    /// How many characters the request actually supplied, after trimming.
    pub received_chars: usize,
}

/// Does this outcome record a HUMAN's judgement on a case?
///
/// `approve`/`reject`/`amend`/`delegate`/`promote`/`demote` (in any spelling the broker uses)
/// do, as in the forum's `outcome_requires_rationale`.
/// System-produced terminal states do not — they are not a human's judgement and
/// there is no rationale to demand of them.
fn is_human_outcome(outcome: &str) -> bool {
    let o = outcome.trim().to_ascii_lowercase();
    o.starts_with("approve")
        || o.starts_with("accept")
        || o.starts_with("reject")
        || o.starts_with("amend")
        || o.starts_with("delegate")
        || o.starts_with("promote")
        || o.starts_with("demote")
}

/// Does this tier require a typed human rationale? `high` and `critical` do.
fn tier_requires_rationale(tier: Option<&str>) -> bool {
    matches!(
        tier.map(|t| t.trim().to_ascii_lowercase()).as_deref(),
        Some("high") | Some("critical")
    )
}

/// The tier recorded on a case, read from the proposal body. `None` when the
/// body names none — an unlabelled case is not silently promoted to `critical`,
/// nor silently demoted; it simply carries no tier and the gate does not fire.
pub fn declared_tier_of(proposal_json: &serde_json::Value) -> Option<String> {
    ["risk_tier", "tier"]
        .into_iter()
        .filter_map(|k| proposal_json.get(k).and_then(|v| v.as_str()))
        .map(str::trim)
        .find(|t| !t.is_empty())
        .map(|t| t.to_string())
}

/// The tier the rationale gate consults: the stricter of the tier declared on
/// the case and the forum's effective tier, using the forum's own ordering
/// (`RiskTier`: low < medium < high < critical). `None` only when neither is
/// known, so an unlabelled case is still neither promoted nor demoted.
pub fn gate_tier(declared: Option<&str>, effective: Option<&str>) -> Option<String> {
    use nostr_bbs_core::governance::RiskTier;
    let parse = |t: &str| RiskTier::parse(&t.trim().to_ascii_lowercase());
    match (declared.map(parse), effective.map(parse)) {
        (None, None) => None,
        (Some(t), None) | (None, Some(t)) => Some(t.as_str().to_string()),
        (Some(d), Some(e)) => Some(d.max(e).as_str().to_string()),
    }
}

/// The gate itself: `Ok(())` to proceed, `Err(rejection)` to refuse with 422.
///
/// A predicate, not a transformer — it returns permission and nothing else, so
/// it is structurally incapable of supplying the text it is demanding.
pub fn check_rationale(
    tier: Option<&str>,
    outcome: &str,
    reasoning: Option<&str>,
) -> std::result::Result<(), RationaleRejection> {
    if !tier_requires_rationale(tier) || !is_human_outcome(outcome) {
        return Ok(());
    }
    let received_chars = reasoning.map(|r| r.trim().chars().count()).unwrap_or(0);
    if received_chars >= MIN_RATIONALE_CHARS {
        return Ok(());
    }
    let tier = tier.unwrap_or_default().trim().to_ascii_lowercase();
    Err(RationaleRejection {
        success: false,
        code: RATIONALE_REQUIRED_CODE,
        error: format!(
            "a '{tier}' case needs the deciding human's own rationale: at least \
             {MIN_RATIONALE_CHARS} characters, {received_chars} supplied"
        ),
        tier,
        min_chars: MIN_RATIONALE_CHARS,
        received_chars,
    })
}

// ---------------------------------------------------------------------------
// Signed decision admission (golden thread, 2026-12-20)
// ---------------------------------------------------------------------------
//
// A decision is attributed only when it arrives with a signed kind-31403 that
// verifies, binds to the signed kind-31402 it answers and to the stored case,
// and is signed by a roster approver. Neither the body's `broker_pubkey` nor
// the identity that authenticated the HTTP request (the bridge's service key,
// the operator's session) confers attribution on these routes: a decision
// without a signed event is recorded unattributed and writes nothing back.
// This is the design held on `held/decider-attribution-86c6227f2` (which made
// bridge decisions unattributed) completed with the signed path it lacked.

/// What a decision's attribution rests on, as admission established it.
#[derive(Debug, Clone)]
pub(crate) enum Attribution {
    /// No verified identity: an unattributed recommendation.
    None,
    /// A verified signed kind-31403.
    Signed(VerifiedDecision),
    /// An unsigned administrative write by this authenticated key (canonical
    /// 64-hex), through the ingest write-back route only.
    UnsignedAdministrative { caller: String },
}

/// A decision that passed admission: the body the decide core records, with
/// the attribution the server established.
#[derive(Debug, Clone)]
pub(crate) struct AdmittedDecision {
    pub(crate) body: BrokerDecisionRequest,
    pub(crate) attribution: Attribution,
    /// Whether deciding may create the case when it is not stored. False on
    /// the decide routes: a decision answers a case that was proposed, so an
    /// unknown case id is refused rather than opened by the decision itself.
    pub(crate) may_open_case: bool,
}

impl AdmittedDecision {
    /// A write through `POST /api/ingest/writeback` by the authenticated
    /// `caller`: an unsigned administrative write when the caller is a
    /// canonical key, an unattributed recommendation otherwise (the
    /// development sentinel). It may still open a case it has not seen.
    pub(crate) fn administrative(body: BrokerDecisionRequest, caller: Option<String>) -> Self {
        let attribution = match caller {
            Some(c) if uri::is_pubkey_hex(&c) => Attribution::UnsignedAdministrative { caller: c },
            _ => Attribution::None,
        };
        Self {
            body,
            attribution,
            may_open_case: true,
        }
    }

    /// A decide-route decision with no signed event: an unattributed
    /// recommendation on a stored case. It never creates a case.
    pub(crate) fn recommendation(body: BrokerDecisionRequest) -> Self {
        Self {
            body,
            attribution: Attribution::None,
            may_open_case: false,
        }
    }

    /// The verified signed event, when the decision carries one.
    pub(crate) fn signed(&self) -> Option<&VerifiedDecision> {
        match &self.attribution {
            Attribution::Signed(v) => Some(v),
            _ => None,
        }
    }
}

/// Why a decision was refused at admission, as an HTTP status and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AdmissionRefusal {
    pub(crate) status: actix_web::http::StatusCode,
    pub(crate) code: &'static str,
    pub(crate) error: String,
}

impl AdmissionRefusal {
    fn new(status: actix_web::http::StatusCode, code: &'static str, error: String) -> Self {
        Self {
            status,
            code,
            error,
        }
    }

    fn response(&self) -> HttpResponse {
        HttpResponse::build(self.status).json(serde_json::json!({
            "success": false,
            "code": self.code,
            "error": self.error,
        }))
    }
}

impl From<DecisionRefusal> for AdmissionRefusal {
    fn from(r: DecisionRefusal) -> Self {
        use actix_web::http::StatusCode;
        let status = match r {
            DecisionRefusal::Malformed(_) => StatusCode::BAD_REQUEST,
            DecisionRefusal::BadSignature(_) | DecisionRefusal::RationaleRequired(_) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            DecisionRefusal::BindingMismatch(_)
            | DecisionRefusal::Stale(_)
            | DecisionRefusal::FutureDated(_)
            | DecisionRefusal::Expired(_) => StatusCode::CONFLICT,
            DecisionRefusal::SelfApproval
            | DecisionRefusal::NotOnRoster
            | DecisionRefusal::AgentOnlySignoff
            | DecisionRefusal::SupersessionUnauthorised(_) => StatusCode::FORBIDDEN,
        };
        Self::new(status, r.code(), r.message())
    }
}

/// Who may approve, and under which rules: the labelled roster, this
/// service's own agent keys (the ACSP panel key that signs VisionClaw's own
/// proposals) and the agent-only sign-off policy.
#[derive(Debug, Clone)]
pub(crate) struct DecisionAuthority {
    pub(crate) roster: ApproverRoster,
    pub(crate) agent_keys: BTreeSet<String>,
    pub(crate) policy: AgentOnlyPolicy,
    /// This server's clock (epoch seconds) for the future-skew bound.
    pub(crate) now_s: u64,
}

/// The current time in epoch seconds.
pub(crate) fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl DecisionAuthority {
    /// The live authority: the roster and policy from the environment, and the
    /// ACSP panel key when a forum client is configured.
    pub(crate) fn live(state: &AppState) -> Self {
        Self {
            roster: ApproverRoster::from_env(),
            agent_keys: state
                .acsp_client
                .as_ref()
                .map(|c| c.pubkey_hex().to_ascii_lowercase())
                .into_iter()
                .collect(),
            policy: AgentOnlyPolicy::from_env(),
            now_s: now_s(),
        }
    }
}

/// A roster on its own: no agent keys known and agent-only sign-off refused.
impl From<&ApproverRoster> for DecisionAuthority {
    fn from(roster: &ApproverRoster) -> Self {
        Self {
            roster: roster.clone(),
            agent_keys: BTreeSet::new(),
            policy: AgentOnlyPolicy::refused(),
            now_s: now_s(),
        }
    }
}

/// The id of the signed kind-31402 a stored case was opened with, recorded by
/// the trusted intake (the elevation actor, after this server published the
/// request). `None` for a case with no such record (older rows, cases opened
/// by other paths): no signed decision can be bound to it.
pub(crate) fn stored_request_id(stored: &StoredProposal) -> Option<String> {
    stored
        .proposal_json
        .get("request_event_id")
        .and_then(|v| v.as_str())
        .map(str::to_ascii_lowercase)
        .filter(|id| uri::is_pubkey_hex(id))
}

/// Admit a decide-route body for `case_id`.
///
/// * Any body `broker_pubkey` is discarded: it never attributes.
/// * Without `signed_decision` the decision is admitted unattributed.
/// * With one, it goes through [`admit_signed_decision`], the one admission
///   every path shares (decide routes, headset, relay): the case must be
///   stored and record the request it was opened with, the 31402 is that
///   stored request, the 31403 must verify against it, must not be dated in
///   the future, and passes the custodial guard. A body `outcome` or
///   `reasoning` that disagrees with the signed content is refused. The
///   admitted decision is attributed to the signer.
/// * A superseding decision (`supersedes` e tag) is refused here
///   (`decision_supersession_via_forum`): it must be published to the forum,
///   whose relay checks the superseder's governance role, and is recorded
///   when the forum relays it ([`admit_supersession`]).
pub(crate) fn admit_decision(
    case_id: &str,
    mut body: BrokerDecisionRequest,
    stored: Option<&StoredProposal>,
    journal: impl Fn(&str) -> Option<NostrEvent>,
    authority: impl Into<DecisionAuthority>,
) -> Result<AdmittedDecision, AdmissionRefusal> {
    use actix_web::http::StatusCode;
    let authority: DecisionAuthority = authority.into();
    if body.broker_pubkey.take().is_some() {
        warn!(
            "[enrichment-decide] case={case_id}: ignoring body broker_pubkey; only a signed \
             kind-31403 decision attributes"
        );
    }
    let signed_request = body.signed_request.take();
    let Some(raw_decision) = body.signed_decision.take() else {
        return Ok(AdmittedDecision::recommendation(body));
    };

    let decision = signed_decision::parse_event(&raw_decision, "signed_decision")?;
    if signed_decision::supersedes_target(&decision.tags).is_some() {
        return Err(AdmissionRefusal::new(
            StatusCode::CONFLICT,
            "decision_supersession_via_forum",
            "a superseding decision is not taken on this route: publish it to the forum, whose \
             relay checks the superseder's authority; VisionClaw records it when the forum \
             relays it"
                .into(),
        ));
    }
    let supplied = signed_request
        .map(|raw| signed_decision::parse_event(&raw, "signed_request"))
        .transpose()?;
    let verified =
        admit_signed_decision(case_id, &decision, supplied, stored, journal, &authority)?;

    let claimed = body.outcome.trim();
    if !claimed.is_empty() && !claimed.eq_ignore_ascii_case(&verified.action) {
        return Err(AdmissionRefusal::new(
            StatusCode::CONFLICT,
            "decision_outcome_mismatch",
            format!(
                "the body says '{claimed}' but the signed decision says '{}'",
                verified.action
            ),
        ));
    }
    if let Some(r) = body
        .reasoning
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
    {
        if r != verified.reasoning.trim() {
            return Err(AdmissionRefusal::new(
                StatusCode::CONFLICT,
                "decision_reasoning_mismatch",
                "the body's reasoning differs from the signed decision's".into(),
            ));
        }
    }

    body.outcome = verified.action.clone();
    body.reasoning = Some(verified.reasoning.clone()).filter(|r| !r.trim().is_empty());
    body.broker_pubkey = Some(verified.signer.clone());
    Ok(AdmittedDecision {
        body,
        attribution: Attribution::Signed(verified),
        may_open_case: false,
    })
}

/// THE admission of a signed first-order kind-31403, shared by every path a
/// decision can arrive on: the decide routes and the headset ([`admit_decision`])
/// and the forum relay subscription (`acsp::client`'s intake). Nothing else
/// produces a [`VerifiedDecision`] that reaches the store.
///
/// * The case must be stored and record the id of the request it was opened
///   with ([`stored_request_id`]); otherwise `decision_binding_mismatch` (no
///   case) or `decision_request_unbound` (an older row).
/// * The 31402 is that stored request: `supplied` only when its id equals the
///   stored id, else read from `journal` by the stored id. A decision citing
///   any other request, even one this server once signed for the same case
///   id, is refused (`decision_binding_mismatch`). Until the independent
///   review of 2026-12-21 (second, finding 1) the relay path skipped this and
///   took any request still in the journal whose `d` matched.
/// * The 31403 must verify against it under the roster, must not be dated
///   more than [`signed_decision::FUTURE_SKEW_SECS`] ahead (finding 10), and
///   passes the custodial guard.
pub(crate) fn admit_signed_decision(
    case_id: &str,
    decision: &NostrEvent,
    supplied: Option<NostrEvent>,
    stored: Option<&StoredProposal>,
    journal: impl Fn(&str) -> Option<NostrEvent>,
    authority: &DecisionAuthority,
) -> Result<VerifiedDecision, AdmissionRefusal> {
    use actix_web::http::StatusCode;
    let roster = &authority.roster;
    // The case must be stored, and must record the request it was opened
    // with: a proposal that arrived through the trusted intake (this server's
    // own signed 31402, stamped on the case when it was published). A request
    // supplied in the body may only match what is stored, never establish it,
    // so a proposal signed by anyone else cannot open the way to a decision.
    let Some(stored) = stored else {
        return Err(AdmissionRefusal::new(
            StatusCode::CONFLICT,
            "decision_binding_mismatch",
            format!("no stored case {case_id} for the decision to bind to"),
        ));
    };
    let Some(opened_with) = stored_request_id(stored) else {
        return Err(AdmissionRefusal::new(
            StatusCode::CONFLICT,
            "decision_request_unbound",
            format!(
                "case {case_id} records no request from this server's intake, so no signed \
                 decision can be bound to it; the case must be re-proposed"
            ),
        ));
    };
    let request = match supplied {
        Some(supplied) => {
            if !supplied.id.eq_ignore_ascii_case(&opened_with) {
                return Err(AdmissionRefusal::new(
                    StatusCode::CONFLICT,
                    "decision_binding_mismatch",
                    format!(
                        "case {case_id} was opened by request {opened_with}, not {}",
                        supplied.id
                    ),
                ));
            }
            supplied
        }
        None => match journal(&opened_with) {
            Some(r) => r,
            // The journal entry of a closed case is pruned: say why the
            // decision is refused rather than that a request is missing. A
            // case whose request is kept (`pending`, `approved`, `applying`,
            // `failed`) has lost it: say so
            // (before, a re-admission at application time reported the
            // `applying` case as "not pending").
            None if !crate::adapters::sqlite_enrichment_repository::CaseState::parse(
                &stored.status,
            )
            .is_some_and(|s| s.keeps_request()) =>
            {
                return Err(AdmissionRefusal::new(
                    StatusCode::CONFLICT,
                    "decision_case_closed",
                    format!(
                        "case {case_id} is '{}', not pending: a decision moves only an open case",
                        stored.status
                    ),
                ))
            }
            None => {
                return Err(AdmissionRefusal::new(
                    StatusCode::CONFLICT,
                    "decision_request_missing",
                    format!(
                        "the request (kind 31402) {opened_with} that opened case {case_id} was \
                         neither supplied as signed_request nor found in this server's journal"
                    ),
                ))
            }
        },
    };
    if let Some(cited) = signed_decision::request_reference(&decision.tags) {
        if !cited.eq_ignore_ascii_case(&opened_with) {
            return Err(AdmissionRefusal::new(
                StatusCode::CONFLICT,
                "decision_binding_mismatch",
                format!(
                    "the decision answers request {cited}, but case {case_id} is bound to \
                     request {opened_with}"
                ),
            ));
        }
    }
    check_vault_subject(case_id, decision, stored)?;
    signed_decision::check_not_future_dated(decision.created_at, authority.now_s)?;
    let verified = signed_decision::verify_signed_decision(case_id, decision, &request, roster)?;
    // Whether the case is still open is checked where the decision is
    // recorded, in the same transaction (`decision_case_closed`), after a
    // replay of an already-recorded event has been recognised as one.
    Ok(signed_decision::custodial_guard(
        verified,
        roster,
        &authority.agent_keys,
        &authority.policy,
    )?)
}

/// For a vault case (`vault-<digest>`, ADR-2234): the subject the human
/// signed must be the proposal's. The forum contract puts `iri` in the signed
/// bytes of `promote` and `demote` so that "the apply path can never be
/// pointed at a different page"; those two must therefore name it, and any
/// other action that names a subject must name this one, byte for byte. A key
/// given twice is refused: readers differ on which one counts. Every other case
/// is left as it was.
fn check_vault_subject(
    case_id: &str,
    decision: &NostrEvent,
    stored: &StoredProposal,
) -> Result<(), AdmissionRefusal> {
    if !case_id.starts_with(vault_core::apply::VAULT_CASE_PREFIX) {
        return Ok(());
    }
    /// The two fields read here, as the forum contract types them: a key
    /// given twice, or a subject that is not a string, is no decision.
    #[derive(serde::Deserialize)]
    struct Signed {
        action: String,
        #[serde(default)]
        iri: Option<String>,
    }
    let refuse = |code: &'static str, why: String| {
        Err(AdmissionRefusal::new(
            actix_web::http::StatusCode::CONFLICT,
            code,
            format!("the decision {} on case {case_id} {why}", decision.id),
        ))
    };
    let Signed { action, iri } = match serde_json::from_str(&decision.content) {
        Ok(signed) => signed,
        Err(e) => {
            return refuse(
                "decision_content_ambiguous",
                format!("does not state one verb and at most one subject (`iri`): {e}"),
            )
        }
    };
    let verb = action.trim().to_ascii_lowercase();
    if verb != action {
        return refuse(
            "decision_content_ambiguous",
            format!("spells its verb {action:?}, which is not the contract's {verb:?}"),
        );
    }
    let subject = stored
        .proposal_json
        .pointer("/proposal/iri")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let what = match iri.as_deref() {
        Some(signed) if signed == subject && !subject.is_empty() => return Ok(()),
        None if !subject.is_empty() && !matches!(verb.as_str(), "promote" | "demote") => {
            return Ok(())
        }
        None => "names no subject (`iri`)",
        Some(_) => "names another subject (`iri`)",
    };
    refuse(
        "decision_subject_mismatch",
        format!("('{verb}') {what}, but the subject the case proposes to change is {subject:?}"),
    )
}

/// Admit a superseding kind-31403 for `case_id` that arrived on `channel`.
/// `decisions` are the decisions recorded on the case and `chain` the
/// supersessions recorded on it. The superseded event must be a signed
/// decision among `decisions`, or a supersession in `chain` (a supersession
/// of a supersession); authority, roster,
/// custodial guard, rationale and future-skew are checked by
/// [`signed_decision::verify_signed_supersession`] against it.
pub(crate) fn admit_supersession(
    case_id: &str,
    event: &NostrEvent,
    stored: Option<&StoredProposal>,
    decisions: &[crate::adapters::sqlite_enrichment_repository::StoredDecision],
    chain: &[crate::adapters::sqlite_enrichment_repository::StoredSupersession],
    authority: &DecisionAuthority,
    channel: signed_decision::DecisionChannel,
) -> Result<signed_decision::VerifiedSupersession, AdmissionRefusal> {
    use actix_web::http::StatusCode;
    let Some(stored) = stored else {
        return Err(AdmissionRefusal::new(
            StatusCode::CONFLICT,
            "decision_binding_mismatch",
            format!("no stored case {case_id} for the supersession to bind to"),
        ));
    };
    check_vault_subject(case_id, event, stored)?;
    let target = signed_decision::supersedes_target(&event.tags).unwrap_or_default();
    let signed_decision_row = decisions.iter().find(|d| {
        d.decision_event_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case(target))
    });
    let target = match signed_decision_row {
        Some(superseded) => signed_decision::SupersededDecision {
            case_id: superseded.case_id.clone(),
            event_id: target.to_ascii_lowercase(),
            signer: superseded.broker_pubkey.clone(),
            created_at: superseded.decision_created_at_s.map(|t| t.max(0) as u64),
            request_signer: superseded.request_signer.clone(),
        },
        None => {
            let Some(link) = chain
                .iter()
                .find(|s| s.superseding_event_id.eq_ignore_ascii_case(target))
            else {
                return Err(AdmissionRefusal::new(
                    StatusCode::CONFLICT,
                    "decision_supersession_target",
                    format!(
                        "the decision {target} it supersedes is not recorded on case {case_id}"
                    ),
                ));
            };
            // The proposal the chain started from: the request signer of the
            // case's signed decision (the custodial guard reads it).
            let request_signer = decisions
                .iter()
                .find(|d| d.decision_event_id.is_some())
                .and_then(|d| d.request_signer.clone());
            signed_decision::SupersededDecision {
                case_id: link.case_id.clone(),
                event_id: target.to_ascii_lowercase(),
                signer: Some(link.signer.clone()),
                created_at: Some(link.signed_at_s.max(0) as u64),
                request_signer,
            }
        }
    };
    let tier = declared_tier_of(&stored.proposal_json);
    let expiry = stored_expiry(case_id, stored);
    Ok(signed_decision::verify_signed_supersession(
        case_id,
        event,
        &target,
        &authority.roster,
        &authority.agent_keys,
        &authority.policy,
        channel,
        tier.as_deref(),
        expiry,
        authority.now_s,
    )?)
}

/// The expiry of the proposal under `case_id`, from the stored row, which
/// holds the proposal of the request the case is bound to. Only a vault
/// proposal signed before expiries were dropped (owner, 2026-12-28) has one:
/// this is for those, so that VisionClaw and the forum cannot disagree about
/// them. A proposal without `stale_after` never expires, and the other cases
/// this server opens declare none. A vault case whose stored date cannot be
/// read, or that holds no proposal, admits no approval.
fn stored_expiry(case_id: &str, stored: &StoredProposal) -> signed_decision::ProposalExpiry {
    use signed_decision::ProposalExpiry;
    if !case_id.starts_with(vault_core::apply::VAULT_CASE_PREFIX) {
        return ProposalExpiry::Never;
    }
    let proposal = stored.proposal_json.get("proposal");
    let Some(proposal) = proposal.filter(|p| p.is_object()) else {
        return ProposalExpiry::Unreadable;
    };
    if proposal.get("stale_after").is_none() {
        return ProposalExpiry::Never;
    }
    nostr_bbs_core::ontology_governance::stale_after_from_content(&proposal.to_string())
        .map_or(ProposalExpiry::Unreadable, ProposalExpiry::At)
}

/// Admit `body` for `case_id` against the live store, request journal and the
/// configured approver roster.
async fn admit_live(
    case_id: &str,
    body: BrokerDecisionRequest,
    state: &AppState,
) -> Result<AdmittedDecision, HttpResponse> {
    let stored = state
        .sqlite_enrichment_repository
        .get(case_id)
        .await
        .ok()
        .flatten();
    let authority = DecisionAuthority::live(state);
    let acsp = state.acsp_client.clone();
    admit_decision(
        case_id,
        body,
        stored.as_ref(),
        |id| acsp.as_ref().and_then(|c| c.journaled_request(id)),
        authority,
    )
    .map_err(|refusal| {
        warn!(
            "[enrichment-decide] refused case={case_id}: {} {}",
            refusal.code, refusal.error
        );
        refusal.response()
    })
}

/// `POST /api/enrichment-proposals/{id}/decide` — the service-to-service decide
/// route (gated by `X-Agent-Key`). The key authenticates a service, not a
/// human: the decision is attributed only through a signed kind-31403.
pub async fn decide(
    req: HttpRequest,
    path: web::Path<String>,
    body: web::Json<BrokerDecisionRequest>,
    state: web::Data<AppState>,
    client_coordinator: web::Data<actix::Addr<ClientCoordinatorActor>>,
) -> HttpResponse {
    if let Err(resp) = require_agent_key(&req) {
        return resp;
    }
    let case_id = path.into_inner();
    let admitted = match admit_live(&case_id, body.into_inner(), &state).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    apply_decision(case_id, admitted, &state, &client_coordinator).await
}

/// `POST /api/broker/cases/{id}/decide` — the control-centre operator decide
/// path (REC-2 / D3, PRD-023 WP-4), mounted inside the `power_user()`-gated
/// broker scope. The operator's session gates the route; it no longer
/// attributes the decision. Attribution needs the operator's signed kind-31403
/// (`signed_decision`); without it the decision is recorded unattributed and
/// writes nothing back.
pub async fn decide_as_operator(
    user: crate::settings::auth_extractor::AuthenticatedUser,
    path: web::Path<String>,
    body: web::Json<BrokerDecisionRequest>,
    state: web::Data<AppState>,
    client_coordinator: web::Data<actix::Addr<ClientCoordinatorActor>>,
) -> HttpResponse {
    let case_id = path.into_inner();
    debug!(
        "[enrichment-decide] operator {} deciding case={case_id}",
        user.pubkey
    );
    let admitted = match admit_live(&case_id, body.into_inner(), &state).await {
        Ok(a) => a,
        Err(resp) => return resp,
    };
    apply_decision(case_id, admitted, &state, &client_coordinator).await
}

/// The event the decide path forwards to the forum: the human's signed
/// kind-31403 exactly as received, or nothing. VisionClaw never builds or signs
/// a decision event of its own.
pub(crate) fn forum_forward(signed: Option<&VerifiedDecision>) -> Option<&NostrEvent> {
    signed.map(|v| &v.event)
}

/// Whether a recorded decision writes back into `:summary`: an approval-class
/// outcome that applies (a verified signed decision, or an unsigned
/// administrative write, labelled as such). A recommendation is recorded but
/// never written.
pub(crate) fn should_write_back(record: &RecordedDecision) -> bool {
    record.writeback_triggered && record.attribution.applies()
}

/// What persisting a decision did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CommitOutcome {
    /// False when a decision with the same signed event id was already
    /// recorded: a replay, which records and writes nothing.
    pub(crate) inserted: bool,
    /// True only when the Oxigraph `:summary` write landed.
    pub(crate) writeback_committed: bool,
}

/// Why [`commit_decision`] persisted nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CommitError {
    /// The store refused the decision (409): the case is no longer pending,
    /// or a newer signed decision is already recorded on it.
    Refused { code: &'static str, error: String },
    /// The store failed (500).
    Store(String),
}

impl From<EnrichmentStoreError> for CommitError {
    fn from(e: EnrichmentStoreError) -> Self {
        match e {
            EnrichmentStoreError::CaseNotOpen { .. } => Self::Refused {
                code: "decision_case_closed",
                error: e.to_string(),
            },
            EnrichmentStoreError::StaleDecision(_) => Self::Refused {
                code: "decision_stale",
                error: e.to_string(),
            },
            EnrichmentStoreError::ElevationNeedsSignedDecision(_) => Self::Refused {
                code: "elevation_needs_signed_decision",
                error: e.to_string(),
            },
            other => Self::Store(format!("failed to persist decision: {other}")),
        }
    }
}

impl std::fmt::Display for CommitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused { code, error } => write!(f, "{code}: {error}"),
            Self::Store(e) => f.write_str(e),
        }
    }
}

/// Persist `record` (with the signed event's id when there is one), then, only
/// for a newly inserted attributed approval, write it back into `:summary` and
/// mark it committed.
pub(crate) async fn commit_decision(
    repo: &SqliteEnrichmentRepository,
    ontology: &OxigraphOntologyRepository,
    record: &RecordedDecision,
    signed: Option<&VerifiedDecision>,
) -> Result<CommitOutcome, CommitError> {
    let stored = StoredDecision {
        case_id: record.case_id.clone(),
        outcome: record.outcome.clone(),
        attributed: record.attributed,
        broker_pubkey: record.broker_pubkey.clone(),
        reasoning: record.reasoning.clone(),
        writeback_triggered: record.writeback_triggered,
        writeback_committed: false,
        activity_urn: record.activity_urn.clone(),
        proposal_urn: record.proposal_urn.clone(),
        owner_did: record.owner_did.clone(),
        decided_at_ms: record.decided_at_ms as i64,
        // ADR-2006: the signed kind-31403's id and timestamp, NULL for a
        // decision that arrived without one. The partial unique index makes a
        // replayed signed decision a no-op.
        decision_event_id: signed.map(|v| v.event_id.clone()),
        decision_created_at_s: signed.map(|v| v.created_at as i64),
        approver_label: record.approver_label.clone(),
        no_human_signer: record.no_human_signer,
        request_signer: record.request_signer.clone(),
    };
    // Through the case state machine: a signed decision is recorded from the
    // sealed `VerifiedDecision` and closes the case; an unsigned
    // administrative write closes it only when it is not an elevation case;
    // a recommendation is recorded and the
    // case stays open for a signed decision.
    let persisted = match (signed, record.attribution) {
        (Some(v), _) => {
            repo.record_signed_decision(
                v,
                DecisionProvenance {
                    activity_urn: record.activity_urn.clone(),
                    proposal_urn: record.proposal_urn.clone(),
                    owner_did: record.owner_did.clone(),
                    decided_at_ms: record.decided_at_ms as i64,
                },
            )
            .await
        }
        (None, AttributionKind::UnsignedAdministrative) => {
            repo.record_unsigned_decision(&stored, UnsignedDecision::Administrative)
                .await
        }
        (None, _) => {
            repo.record_unsigned_decision(&stored, UnsignedDecision::Recommendation)
                .await
        }
    };
    let (_, inserted) = persisted.map_err(CommitError::from)?;
    if !inserted {
        return Ok(CommitOutcome {
            inserted,
            writeback_committed: false,
        });
    }

    let mut writeback_committed = false;
    if should_write_back(record) {
        // Until the commit mark is in, a regeneration would not know of this
        // write-back and would erase it.
        let _derived = ontology.lock_derived().await;
        match ontology
            .append_derived_summary(
                record.owner_did.as_deref(),
                &record.activity_urn,
                summary_triples_for(record),
            )
            .await
        {
            Ok(()) => {
                // REC-10: stamp the merged-enrichment stage instant so Mesh
                // Velocity (insight-to-integration time) is computable.
                if let Err(e) = repo
                    .mark_writeback_committed(
                        &record.case_id,
                        &record.activity_urn,
                        now_ms() as i64,
                    )
                    .await
                {
                    warn!(
                        "[enrichment-decide] commit-mark failed case={}: {e}",
                        record.case_id
                    );
                }
                writeback_committed = true;
            }
            Err(e) => warn!(
                "[enrichment-decide] derived write failed case={}: {e}",
                record.case_id
            ),
        }
    }
    Ok(CommitOutcome {
        inserted,
        writeback_committed,
    })
}

/// Environment variable that opts a production deployment out of the
/// forum-required decide gate (see [`forum_gate`]). Any non-empty value other
/// than `0`/`false` counts as set.
pub const ALLOW_DECIDE_WITHOUT_FORUM_ENV: &str = "ALLOW_DECIDE_WITHOUT_FORUM";

/// Is this a production profile? The one determination
/// ([`crate::config::security_profile::determine_production`]): a production
/// artefact, a declared `VISIONCLAW_SECURITY_PROFILE`, or `APP_ENV` /
/// `NODE_ENV` = `production`. Used by the forum gate, the agent-only sign-off
/// default and the elevation actors' opt-in defaults.
pub(crate) fn is_production_profile() -> bool {
    crate::config::security_profile::production_determination().production
}

/// Pure decision for [`forum_gate`]: `Some(message)` when a decision must be
/// refused, i.e. production, no forum client, and no explicit opt-out.
fn forum_gate_refusal(
    production: bool,
    forum_configured: bool,
    opted_out: bool,
) -> Option<&'static str> {
    if production && !forum_configured && !opted_out {
        Some(
            "decisions are refused: no forum (ACSP) client is configured, so a decision \
             would never reach the single authority. Set FORUM_RELAY_URL and \
             ACSP_PANEL_NOSTR_KEY_FILE (or ACSP_PANEL_NOSTR_PRIVKEY), or set \
             ALLOW_DECIDE_WITHOUT_FORUM=1 to accept local-only decisions.",
        )
    } else {
        None
    }
}

/// Refuse a decision with 503 when running in production without a forum client
/// (unless [`ALLOW_DECIDE_WITHOUT_FORUM_ENV`] is set). Development profiles are
/// unchanged: the projection is skipped and logged as degraded.
fn forum_gate(forum_configured: bool) -> Option<HttpResponse> {
    let opted_out = std::env::var(ALLOW_DECIDE_WITHOUT_FORUM_ENV)
        .map(|v| {
            let v = v.trim();
            !(v.is_empty() || v == "0" || v.eq_ignore_ascii_case("false"))
        })
        .unwrap_or(false);
    forum_gate_refusal(is_production_profile(), forum_configured, opted_out).map(|msg| {
        warn!("[enrichment-decide] refused: {msg}");
        HttpResponse::ServiceUnavailable().json(serde_json::json!({
            "success": false,
            "code": "forum_not_configured",
            "error": msg,
        }))
    })
}

/// The shared decide core (REC-2 / D3): validate → mint provenance → persist →
/// optional Oxigraph write-back → broadcast → `broker:new_case` /
/// `broker:case_decided` → `CANARY-VC-REC2-CASE`. Both the service route
/// (`decide`) and the operator route (`decide_as_operator`) funnel through here
/// after their own auth gate, so there is exactly one decision path.
pub(crate) async fn apply_decision(
    case_id: String,
    admitted: AdmittedDecision,
    state: &AppState,
    client_coordinator: &actix::Addr<ClientCoordinatorActor>,
) -> HttpResponse {
    // Production without a forum client would record decisions that never reach
    // the single authority; refuse before anything is minted or persisted.
    if let Some(resp) = forum_gate(state.acsp_client.is_some()) {
        return resp;
    }
    let Decided {
        record,
        outcome,
        is_new_case,
        signed,
    } = match decide_core(
        &case_id,
        admitted,
        &state.sqlite_enrichment_repository,
        &state.ontology_repository,
    )
    .await
    {
        Ok(d) => d,
        Err(resp) => return resp,
    };
    if !outcome.inserted {
        info!(
            "[enrichment-decide] case={case_id}: signed decision {} already recorded; replay is a no-op",
            signed.as_ref().map(|v| v.event_id.as_str()).unwrap_or("")
        );
        return HttpResponse::Ok().json(DecideResponse {
            success: true,
            decision: record.outcome.clone(),
            attributed: record.attributed,
            attribution: record.attribution,
            writeback_triggered: record.writeback_triggered,
            writeback_committed: false,
            activity_urn: record.activity_urn.clone(),
            proposal_urn: record.proposal_urn.clone(),
            owner_did: record.owner_did.clone(),
            forum_projection: "skipped",
            decision_event_id: signed.as_ref().map(|v| v.event_id.clone()),
            replayed: true,
            approver_label: record.approver_label.clone(),
            no_human_signer: record.no_human_signer,
        });
    }
    let writeback_committed = outcome.writeback_committed;
    finish_decision(
        &case_id,
        record,
        writeback_committed,
        is_new_case,
        signed,
        state,
        client_coordinator,
    )
    .await
}

/// What [`decide_core`] did: the record, what persisting it did, whether the
/// case entered the queue in this call, and the verified signed event.
#[derive(Debug)]
pub(crate) struct Decided {
    pub(crate) record: RecordedDecision,
    pub(crate) outcome: CommitOutcome,
    pub(crate) is_new_case: bool,
    pub(crate) signed: Option<VerifiedDecision>,
}

/// The storage half of the decide core, shared by every decide route: build
/// the record, apply the rationale gate, persist, and write back. Needs only
/// the two stores, so the whole path from an admitted body to the stored row
/// and the `:summary` graph runs in tests without the actor system. `Err` is
/// the HTTP refusal the route returns; nothing was persisted.
pub(crate) async fn decide_core(
    case_id: &str,
    admitted: AdmittedDecision,
    repo: &SqliteEnrichmentRepository,
    ontology: &OxigraphOntologyRepository,
) -> Result<Decided, HttpResponse> {
    let case_id = case_id.to_string();
    let AdmittedDecision {
        body,
        attribution,
        may_open_case,
    } = admitted;
    let (recorded, signed) = match attribution {
        Attribution::Signed(v) => (record_decision_signed(&case_id, &body, Some(&v)), Some(v)),
        Attribution::None => (record_decision_signed(&case_id, &body, None), None),
        Attribution::UnsignedAdministrative { caller } => {
            (record_administrative_write(&case_id, &body, &caller), None)
        }
    };
    let record = match recorded {
        Ok(r) => r,
        Err(e) => {
            warn!("[enrichment-decide] rejected case={case_id}: {e}");
            return Err(HttpResponse::BadRequest().json(serde_json::json!({
                "success": false,
                "error": e,
            })));
        }
    };

    // Read the case ONCE: its presence decides the `broker:new_case` round-trip
    // below, and its recorded tier drives the FR2.2 rationale gate.
    let existing = repo.get(&case_id).await.ok().flatten();
    if existing.is_none() && !may_open_case {
        warn!("[enrichment-decide] refused case={case_id}: no such case");
        return Err(HttpResponse::NotFound().json(serde_json::json!({
            "success": false,
            "code": "case_not_found",
            "error": format!(
                "no stored case {case_id}: a decision answers a proposed case and never opens one"
            ),
        })));
    }

    // FR2.2 (EXP-AC-002): a `high`/`critical` case may not be decided without
    // the deciding human's own rationale. Refused BEFORE anything is minted or
    // persisted, so a gated request leaves no trace and no partial state — and
    // refused, never filled in. Both routes funnel through here, so the service
    // bridge is held to the same rule as the operator UI.
    //
    // A case with no row yet carries no tier, so the gate does not fire on it;
    // a first-contact decision from the bridge is not something this route can
    // tier, and inventing one would be as dishonest as inventing the rationale.
    let declared_tier = existing
        .as_ref()
        .and_then(|p| declared_tier_of(&p.proposal_json));
    let tier = gate_tier(declared_tier.as_deref(), body.effective_tier.as_deref());
    if let Err(rejection) =
        check_rationale(tier.as_deref(), &body.outcome, body.reasoning.as_deref())
    {
        warn!(
            "[enrichment-decide] refused case={case_id}: {} ({} of {} chars)",
            rejection.code, rejection.received_chars, rejection.min_chars
        );
        return Err(HttpResponse::UnprocessableEntity().json(rejection));
    }

    // Ensure a proposal row exists. Only the ingest write-back route may still
    // decide a case VisionClaw has not ingested (whether it may write at all
    // is the owner's open decision); it creates a pending stub with no
    // request id, so no signed decision can ever be bound to that stub. The
    // decide routes were refused above.
    // A freshly-created stub is a case entering the queue this call, so it also
    // drives the `broker:new_case` event below (REC-2 round-trip).
    let is_new_case = existing.is_none();
    if is_new_case {
        let stub = StoredProposal {
            case_id: case_id.clone(),
            category: Some("knowledge_enrichment".to_string()),
            source_iri: record.proposal_urn.clone(),
            proposal_json: serde_json::json!({
                "broker_pubkey": record.broker_pubkey,
                "reasoning": record.reasoning,
            }),
            status: "pending".to_string(),
            created_at: 0,
            updated_at: 0,
        };
        // Insert-only, in one statement: a case opened in between by its
        // owning actor is never overwritten.
        if let Err(e) = repo.insert_stub_if_absent(&stub).await {
            warn!("[enrichment-decide] stub create failed case={case_id}: {e}");
        }
    }

    // Persist the decision (atomic INSERT decision + UPDATE proposal.status),
    // then, for a newly recorded attributed approval only, the REAL fenced
    // Oxigraph :summary write-back. Unattributed approvals are recorded but NOT
    // written (no owner DID to scope an owner-less KG node). A replayed signed
    // decision is recognised by its event id and records and writes nothing.
    let outcome = match commit_decision(repo, ontology, &record, signed.as_ref()).await {
        Ok(o) => o,
        Err(CommitError::Refused { code, error }) => {
            warn!("[enrichment-decide] refused case={case_id}: {code} {error}");
            return Err(HttpResponse::Conflict().json(serde_json::json!({
                "success": false,
                "code": code,
                "error": error,
            })));
        }
        Err(CommitError::Store(e)) => {
            warn!("[enrichment-decide] persist failed case={case_id}: {e}");
            return Err(HttpResponse::InternalServerError().json(serde_json::json!({
                "success": false,
                "error": e,
            })));
        }
    };
    Ok(Decided {
        record,
        outcome,
        is_new_case,
        signed,
    })
}

/// Record what forwarding a signed decision to the forum did, against it.
async fn record_forward(state: &AppState, event_id: &str, outcome: &str) {
    if let Err(e) = state
        .sqlite_enrichment_repository
        .record_forum_forward(event_id, outcome)
        .await
    {
        warn!("[enrichment-decide] forum-forward outcome not recorded for {event_id}: {e}");
    }
}

/// The tail of the decide path after persisting: broadcasts, the forum
/// projection, the REC-2 canary and the response.
async fn finish_decision(
    case_id: &str,
    record: RecordedDecision,
    writeback_committed: bool,
    is_new_case: bool,
    signed: Option<VerifiedDecision>,
    state: &AppState,
    client_coordinator: &actix::Addr<ClientCoordinatorActor>,
) -> HttpResponse {
    // Broadcast to the sessions that may read the broker inbox, so the loop is
    // observable to them.
    if let Ok(json) = serde_json::to_string(&DecisionBroadcast {
        type_: "enrichment_decision",
        data: &record,
    }) {
        client_coordinator.do_send(BroadcastMessage {
            message: json,
            audience: BroadcastAudience::BrokerReaders,
        });
    }

    // REC-2 / D3: publish the broker case-queue events over the multiplexed
    // graph socket, threaded through the domain kernel (ADR-130 Decision 2) for
    // the canonical action vocabulary and any share-transition plan. A case that
    // entered the queue this call also emits `broker:new_case` first, giving the
    // control-centre queue (P1) a `new_case → case_decided` round-trip.
    let (kernel_action, share_plan) = derive_kernel_decision(&record);
    if is_new_case {
        broker_events::broadcast_new_case(
            client_coordinator,
            &case_id,
            &case_id,
            "knowledge_enrichment",
        );
    }
    // Only a decision that applies decides the case; a recommendation leaves
    // it open, so the queues must not be told it closed.
    if record.attribution.applies() {
        broker_events::broadcast_case_decided(
            client_coordinator,
            &case_id,
            &record.activity_urn,
            &kernel_action,
            share_plan,
        );
    }

    // gap-close item 2 (ADR-130 Decision 2): the forum is the single authority
    // for decisions, so a signed decision is forwarded to it exactly as the
    // human signed it. VisionClaw produces no kind-31403 of its own (golden
    // thread, 2026-12-20): an unsigned decision is a local recommendation and
    // is not published; a service-signed 31403 would put VisionClaw's panel
    // key where a human's signature belongs. With no AcspClient configured a
    // signed decision cannot be forwarded: a LOUD skip, degraded not silent.
    let forum_projection: &'static str = match (forum_forward(signed.as_ref()), &state.acsp_client)
    {
        (None, _) => {
            info!(
                "[enrichment-decide] case={case_id}: unsigned decision recorded as a recommendation; nothing published to the forum"
            );
            "not_signed"
        }
        (Some(event), Some(client)) => {
            // A supersession of this decision that the relay delivered first
            // is applied now, before any claim;
            // the claim is refused until it is.
            client
                .settle_parked_supersessions(&state.sqlite_enrichment_repository)
                .await;
            match client.publish_signed(event).await {
                Ok(id) => {
                    info!(
                        "[enrichment-decide] forum projection published case={case_id} kind=31403 event={id}"
                    );
                    record_forward(state, &event.id, "published").await;
                    "published"
                }
                Err(e) => {
                    // S2: a roster key that is not a
                    // forum admin has its decision applied here while the
                    // forum refuses it, so no forum supersession can ever name
                    // it. Recorded against the decision and shown in the case
                    // history and on the lifecycle status route.
                    warn!(
                        "[enrichment-decide] DEGRADED: forum projection FAILED case={case_id}: {e} — decision recorded locally but NOT visible in the forum broker_decisions, so no forum supersession can name it"
                    );
                    record_forward(state, &event.id, &format!("refused: {e}")).await;
                    "failed"
                }
            }
        }
        (Some(event), None) => {
            warn!(
                "[enrichment-decide] DEGRADED: forum projection SKIPPED for case={case_id} — no AcspClient configured (set FORUM_RELAY_URL + ACSP_PANEL_NOSTR_KEY_FILE or ACSP_PANEL_NOSTR_PRIVKEY). The decision is recorded + written locally but is INVISIBLE to the forum broker_decisions."
            );
            record_forward(state, &event.id, "skipped: no forum client configured").await;
            "skipped"
        }
    };

    // REC-2 canary: a real decision over live traffic round-tripped the case
    // queue. Observed traffic only — never a synthetic probe (DDD invariant 5).
    let evidence = format!(
        "case={case_id} action={kernel_action} new_case={is_new_case} activity={}",
        record.activity_urn
    );
    if let Err(e) = state
        .liveness_harness
        .observe(CANARY_REC2_CASE, &evidence)
        .await
    {
        debug!("[enrichment-decide] REC-2 canary observe skipped: {e}");
    }

    info!(
        "[enrichment-decide] case={case_id} outcome={} attributed={} approver_label={} no_human_signer={} triggered={} committed={} forum_projection={} activity={}",
        record.outcome,
        record.attributed,
        record.approver_label.as_deref().unwrap_or("-"),
        record.no_human_signer,
        record.writeback_triggered,
        writeback_committed,
        forum_projection,
        record.activity_urn
    );
    debug!("[enrichment-decide] full record: {record:?}");

    HttpResponse::Ok().json(DecideResponse {
        success: true,
        decision: record.outcome.clone(),
        attributed: record.attributed,
        attribution: record.attribution,
        writeback_triggered: record.writeback_triggered,
        writeback_committed,
        activity_urn: record.activity_urn.clone(),
        proposal_urn: record.proposal_urn.clone(),
        owner_did: record.owner_did.clone(),
        forum_projection,
        decision_event_id: signed.as_ref().map(|v| v.event_id.clone()),
        replayed: false,
        approver_label: record.approver_label.clone(),
        no_human_signer: record.no_human_signer,
    })
}

// ---------------------------------------------------------------------------
// Decision history reads (owner rulings, 2026-12-20)
// ---------------------------------------------------------------------------

/// One decision as the control centre's case history shows it.
#[derive(Debug, Serialize, PartialEq)]
pub(crate) struct HistoryDecision {
    outcome: String,
    /// True only for a decision that cites a verified signed kind-31403.
    attributed: bool,
    /// `signed`, `unsigned-administrative`, `unverified` (recorded as
    /// attributed before signed ingest, with no signed event to show for it)
    /// or `none`.
    attribution: &'static str,
    /// `human`, `custodial` (an agent-held backup key) or `null`.
    approver_label: Option<String>,
    no_human_signer: bool,
    decided_by: Option<String>,
    request_signer: Option<String>,
    reasoning: Option<String>,
    decided_at_ms: i64,
    decision_event_id: Option<String>,
    writeback_committed: bool,
    activity_urn: String,
    proposal_urn: Option<String>,
}

impl From<&StoredDecision> for HistoryDecision {
    fn from(d: &StoredDecision) -> Self {
        let attribution = stored_attribution(d);
        Self {
            outcome: d.outcome.clone(),
            attributed: attribution == AttributionKind::Signed.as_str(),
            attribution,
            approver_label: d.approver_label.clone(),
            no_human_signer: d.no_human_signer,
            decided_by: d.broker_pubkey.clone(),
            request_signer: d.request_signer.clone(),
            reasoning: d.reasoning.clone(),
            decided_at_ms: d.decided_at_ms,
            decision_event_id: d.decision_event_id.clone(),
            writeback_committed: d.writeback_committed,
            activity_urn: d.activity_urn.clone(),
            proposal_urn: d.proposal_urn.clone(),
        }
    }
}

/// What a stored decision's attribution rests on, read from its columns. A
/// row stored as attributed but with no signed event id predates signed
/// ingest (or is an ingest write-back recorded before 2026-12-21): its
/// attribution cannot be shown as verified, so it reads `unverified`.
pub(crate) fn stored_attribution(d: &StoredDecision) -> &'static str {
    let has_event = d
        .decision_event_id
        .as_deref()
        .is_some_and(|e| !e.is_empty());
    if d.approver_label.as_deref() == Some(UNSIGNED_ADMINISTRATIVE_LABEL) {
        AttributionKind::UnsignedAdministrative.as_str()
    } else if d.attributed && has_event {
        AttributionKind::Signed.as_str()
    } else if d.attributed {
        "unverified"
    } else {
        AttributionKind::None.as_str()
    }
}

/// One `{s, p, o}` triple a write-back put into `:summary`.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub(crate) struct WrittenTriple {
    s: String,
    p: String,
    o: String,
}

/// One approval with no human signer, as the review list shows it.
#[derive(Debug, Serialize, PartialEq)]
pub(crate) struct AgentOnlyRow {
    case_id: String,
    outcome: String,
    /// The key that signed the proposal (a custodial or agent key).
    request_signer: Option<String>,
    /// The custodial key that approved it.
    approving_key: Option<String>,
    decided_at_ms: i64,
    decision_event_id: Option<String>,
    writeback_committed: bool,
    activity_urn: String,
    /// What the write-back put into `:summary`; empty when nothing was written.
    written_back: Vec<WrittenTriple>,
}

impl From<&StoredDecision> for AgentOnlyRow {
    fn from(d: &StoredDecision) -> Self {
        let written_back = if d.writeback_committed {
            summary_triples(
                d.proposal_urn.as_deref(),
                &d.case_id,
                &d.outcome,
                d.approver_label.as_deref(),
                d.no_human_signer,
            )
            .into_iter()
            .map(|(s, p, o)| WrittenTriple { s, p, o })
            .collect()
        } else {
            Vec::new()
        };
        Self {
            case_id: d.case_id.clone(),
            outcome: d.outcome.clone(),
            request_signer: d.request_signer.clone(),
            approving_key: d.broker_pubkey.clone(),
            decided_at_ms: d.decided_at_ms,
            decision_event_id: d.decision_event_id.clone(),
            writeback_committed: d.writeback_committed,
            activity_urn: d.activity_urn.clone(),
            written_back,
        }
    }
}

/// Take the addresses in `addresses` out of the stored reasons in `body`, a finished answer
/// ([`stored_reason`]). Done last: the class of a failure and what may be tried again are read
/// from the reasons as they are stored. What a person signed (`reasoning`) is not touched.
fn show_stored_reasons(body: &mut serde_json::Value, addresses: &[String]) {
    use serde_json::Value;
    match body {
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| show_stored_reasons(item, addresses)),
        Value::Object(fields) => {
            for (name, value) in fields {
                match (name.as_str(), value) {
                    (
                        "reason" | "status_reason" | "detail" | "forum_forward",
                        Value::String(reason),
                    ) => *reason = stored_reason(addresses, reason),
                    // In the history: the outcome of each decision, by its event id.
                    ("forum_forward", Value::Object(outcomes)) => {
                        for outcome in outcomes.values_mut() {
                            if let Value::String(outcome) = outcome {
                                *outcome = stored_reason(addresses, outcome);
                            }
                        }
                    }
                    (_, value) => show_stored_reasons(value, addresses),
                }
            }
        }
        _ => {}
    }
}

/// The case-history body for `case_id`. Its reasons are shown without the forum's addresses
/// ([`show_stored_reasons`]).
pub(crate) async fn case_history_body(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
) -> Result<serde_json::Value, String> {
    let rows = repo
        .decisions_for(case_id)
        .await
        .map_err(|e| e.to_string())?;
    let decisions: Vec<HistoryDecision> = rows.iter().map(HistoryDecision::from).collect();
    let supersessions: Vec<SupersessionRow> = repo
        .supersessions(Some(case_id))
        .await
        .map_err(|e| e.to_string())?
        .iter()
        .map(SupersessionRow::from)
        .collect();
    let superseded_pending_review = supersessions.iter().any(|s| s.pending_review);
    // The case's own lifecycle: every transition with
    // its cause and reason, the status now, and why it is there when it
    // failed; what forwarding each signed decision to the forum did (S2); and
    // supersessions parked or refused for it.
    let transitions = repo
        .transitions_for(case_id)
        .await
        .map_err(|e| e.to_string())?;
    let forwards: serde_json::Map<String, serde_json::Value> = repo
        .forum_forwards_for(case_id)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|(id, outcome)| (id, serde_json::Value::String(outcome)))
        .collect();
    let inbox: Vec<_> = repo
        .supersession_inbox(None)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|p| p.case_id == case_id)
        .map(|p| {
            serde_json::json!({
                "superseding_event_id": p.superseding_event_id,
                "superseded_event_id": p.superseded_event_id,
                "state": p.state,
                "reason": p.reason,
                "signed_at_s": p.signed_at_s,
            })
        })
        .collect();
    let stored = repo.get(case_id).await.map_err(|e| e.to_string())?;
    let status = stored.as_ref().map(|p| p.status.clone());
    let status_reason = transitions
        .last()
        .filter(|t| Some(&t.to_status) == status.as_ref())
        .and_then(|t| t.reason.clone());
    // Whether the Retry button may be offered, and why not:
    // the same refusal the retry route gives.
    let outcome_in_force = repo
        .outcome_in_force(case_id)
        .await
        .map_err(|e| e.to_string())?;
    let retry = if crate::adapters::sqlite_enrichment_repository::lifecycle::is_elevation_case_id(
        case_id,
    ) {
        repo.retry_refusal(case_id)
            .await
            .map_err(|e| e.to_string())?
    } else {
        Some((
            "not_an_elevation_case",
            "only an elevation case is applied".to_string(),
        ))
    };
    let mut body = serde_json::json!({
        "case_id": case_id,
        "status": status,
        "status_reason": status_reason,
        "outcome_in_force": outcome_in_force,
        "retry": {
            "retryable": retry.is_none(),
            "code": retry.as_ref().map(|r| r.0),
            "reason": retry.as_ref().map(|r| r.1.clone()),
        },
        "request_unbound": stored.as_ref().is_some_and(crate::adapters::sqlite_enrichment_repository::lifecycle::is_unbound_pending),
        // The unconfirmed marker of a pending case
        // (before, only the logs showed it).
        "request_unconfirmed": stored
            .as_ref()
            .and_then(crate::adapters::sqlite_enrichment_repository::lifecycle::unconfirmed_marker_of)
            .map(|(reason, since_ms, checks)| serde_json::json!({
                "reason": reason, "since_ms": since_ms, "checks": checks,
            })),
        "decisions": decisions,
        "forum_forward": forwards,
        "supersessions": supersessions,
        "supersession_inbox": inbox,
        "superseded_pending_review": superseded_pending_review,
        "transitions": transitions,
    });
    show_stored_reasons(&mut body, forum_addresses());
    Ok(body)
}

/// The lifecycle status body: the state machine itself, and every elevation
/// case that needs a person: failed applications and refused publications
/// with their reasons, approved cases waiting to be applied, approved cases
/// that record no signed decision (never applied), pending cases that record
/// no request (data from before requests were recorded: re-propose them),
/// supersessions parked or refused, and signed decisions the forum did not
/// take. Also pending cases whose request the relay
/// has not confirmed, with the marker's reason, since and checks, and rows
/// whose body cannot be read (every other read skips them). A failed case
/// the forum did not confirm at the point of use carries `forum_unconfirmed`:
/// its tries, when it is tried again, or `stuck` (after independent review
/// 12).
pub(crate) async fn lifecycle_status_body(
    repo: &SqliteEnrichmentRepository,
) -> Result<serde_json::Value, String> {
    lifecycle_status_body_with(
        repo,
        &crate::services::acsp::forum_confirmation::process_health(),
    )
    .await
}

/// [`lifecycle_status_body`] with the forum confirmation's `health` (tests
/// give each fake forum its own): its top-level `forum_confirmation` says
/// whether applying is enabled and, when not, why,
/// and counts answers that did not verify. The reasons are shown without the
/// forum's addresses ([`show_stored_reasons`]).
pub(crate) async fn lifecycle_status_body_with(
    repo: &SqliteEnrichmentRepository,
    health: &crate::services::acsp::forum_confirmation::ForumHealth,
) -> Result<serde_json::Value, String> {
    use crate::adapters::sqlite_enrichment_repository::lifecycle::{
        is_unbound_pending, unconfirmed_marker_of, CaseState as S, Cause, ELEVATION_CASE_PREFIXES,
        TRANSITIONS,
    };
    let mut failed = Vec::new();
    let mut publish_failed = Vec::new();
    let mut awaiting_application = Vec::new();
    let mut approved_without_signed_decision = Vec::new();
    let mut unbound = Vec::new();
    let mut applying = Vec::new();
    let mut elevating_without_pull_request = Vec::new();
    let mut legacy_reconciled = Vec::new();
    let mut pending_unconfirmed = Vec::new();
    let mut unreadable = Vec::new();
    for prefix in ELEVATION_CASE_PREFIXES {
        for (case_id, error) in repo
            .unreadable_cases_with_prefix(prefix)
            .await
            .map_err(|e| e.to_string())?
        {
            unreadable.push(serde_json::json!({ "case_id": case_id, "error": error }));
        }
        for p in repo
            .cases_with_prefix(prefix)
            .await
            .map_err(|e| e.to_string())?
        {
            if let Some((reason, since_ms, checks)) = unconfirmed_marker_of(&p) {
                pending_unconfirmed.push(serde_json::json!({
                    "case_id": p.case_id, "reason": reason, "since_ms": since_ms, "checks": checks,
                }));
            }
            let transitions = repo
                .transitions_for(&p.case_id)
                .await
                .map_err(|e| e.to_string())?;
            let reason = transitions.last().and_then(|t| t.reason.clone());
            for t in transitions
                .iter()
                .filter(|t| t.cause == Cause::Legacy.as_str())
            {
                legacy_reconciled.push(serde_json::json!({
                    "case_id": t.case_id, "from": t.from_status, "to": t.to_status,
                    "reason": t.reason, "detail": t.detail, "at_ms": t.at_ms,
                }));
            }
            match S::parse(&p.status) {
                Some(S::Failed) => {
                    let refusal = repo.retry_refusal(&p.case_id).await.map_err(|e| e.to_string())?;
                    // A case the forum did not confirm at the point of use:
                    // when it is tried again by itself, or that it is stuck
                    // and waits for a person.
                    // Given with its class: an outage,
                    // a configuration fault (not aged), a verified
                    // disagreement (a person must look) or an answer that
                    // did not verify (possible tampering).
                    let unconfirmed = crate::actors::case_application::unconfirmed_plan(&transitions, crate::services::acsp::forum_confirmation::wall_ms()).map(|plan| {
                        serde_json::json!({
                            "class": plan.class,
                            "attempts": plan.attempts,
                            "first_at_ms": plan.first_at_ms,
                            "last_at_ms": plan.last_at_ms,
                            "next_at_ms": plan.next_at_ms,
                            "stuck": plan.stuck,
                            "needs_person": plan.needs_person,
                            "possible_tampering": plan.possible_tampering,
                        })
                    });
                    failed.push(serde_json::json!({
                        "case_id": p.case_id, "reason": reason,
                        "retryable": refusal.is_none(),
                        "retry_refusal": refusal.map(|(code, reason)| serde_json::json!({ "code": code, "reason": reason })),
                        "forum_unconfirmed": unconfirmed,
                    }))
                }
                Some(S::PublishFailed) => publish_failed.push(serde_json::json!({
                    "case_id": p.case_id,
                    "reason_class": crate::services::acsp::client::publish_refusal_class(reason.as_deref().unwrap_or_default()),
                    "reason": reason,
                })),
                Some(S::Applying) => {
                    let claim = transitions.iter().rev().find(|t| t.cause == Cause::Claim.as_str());
                    applying.push(serde_json::json!({
                        "case_id": p.case_id,
                        "claimed_by": claim.and_then(|t| t.detail.clone()),
                        "at_ms": claim.map(|t| t.at_ms),
                    }))
                }
                Some(S::Elevating)
                    if repo.pull_request_of(&p.case_id).await.map_err(|e| e.to_string())?.is_none() =>
                {
                    elevating_without_pull_request.push(serde_json::json!({ "case_id": p.case_id }))
                }
                Some(S::Approved) => {
                    let signed = repo
                        .signed_approval_event(&p.case_id)
                        .await
                        .map_err(|e| e.to_string())?;
                    if signed.is_some() {
                        // Why it waits, if it does.
                        awaiting_application
                            .push(serde_json::json!({ "case_id": p.case_id, "reason": reason }));
                    } else {
                        approved_without_signed_decision
                            .push(serde_json::json!({ "case_id": p.case_id }));
                    }
                }
                Some(S::Pending) if is_unbound_pending(&p) => unbound.push(serde_json::json!({
                    "case_id": p.case_id, "created_at": p.created_at,
                })),
                _ => {}
            }
        }
    }
    let inbox = repo
        .supersession_inbox(None)
        .await
        .map_err(|e| e.to_string())?;
    let forwards: Vec<_> = repo
        .forum_forward_refusals()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|(case_id, event_id, outcome)| {
            serde_json::json!({ "case_id": case_id, "decision_event_id": event_id, "forum_forward": outcome })
        })
        .collect();
    let not_now = crate::actors::elevation_sight::NOT_NOW;
    let mut body = serde_json::json!({
        "forum_confirmation": health.snapshot(),
        // Why the elevation actor opens no cases now, if it cannot.
        "nothing_proposed": repo.proposes_nothing().then_some(not_now),
        "transitions": TRANSITIONS
            .iter()
            .map(|(f, t, c)| serde_json::json!({ "from": f, "to": t, "cause": c }))
            .collect::<Vec<_>>(),
        "failed": failed,
        "publish_failed": publish_failed,
        "awaiting_application": awaiting_application,
        "approved_without_signed_decision": approved_without_signed_decision,
        "pending_without_request": unbound,
        "applying": applying,
        "elevating_without_pull_request": elevating_without_pull_request,
        "legacy_reconciled": legacy_reconciled,
        "supersessions_awaiting_target": inbox.iter().filter(|p| p.state == "awaiting-target").collect::<Vec<_>>(),
        "supersessions_refused": inbox.iter().filter(|p| p.state == "refused").collect::<Vec<_>>(),
        "forum_forward_not_published": forwards,
        "pending_unconfirmed": pending_unconfirmed,
        "unreadable_cases": unreadable,
    });
    show_stored_reasons(&mut body, forum_addresses());
    Ok(body)
}

/// Add `exact_reason` to what a view says of a case whose text was not
/// published, if the person asking may see what the text names.
async fn add_exact_reason(
    req: &actix_web::HttpRequest,
    state: &AppState,
    shown: &mut serde_json::Value,
) {
    use crate::adapters::sqlite_enrichment_repository::lifecycle::is_to_propose_anew;
    use crate::ports::graph_repository::GraphRepository;
    let Some(reader) = crate::middleware::auth::get_authenticated_user(req) else {
        return;
    };
    let case_id = shown["case_id"].as_str().unwrap_or_default();
    let Ok(Some(case)) = state.sqlite_enrichment_repository.get(case_id).await else {
        return;
    };
    if !is_to_propose_anew(&case) {
        return;
    }
    let Ok(graph) = state.graph_repository.get_graph().await else {
        return;
    };
    let withheld = visionclaw_domain::utils::withheld_names::withheld_names();
    let reason = tokio::task::spawn_blocking(move || {
        crate::actors::elevation_sight::exact_reason(&graph, withheld, &reader.pubkey, &case)
    });
    if let Ok(Some(reason)) = reason.await {
        shown["exact_reason"] = reason.into();
    }
}

/// `GET /api/broker/cases/lifecycle` — [`lifecycle_status_body`]. Read-only;
/// mounted in the power-user-gated broker scope.
pub async fn lifecycle_status(
    req: actix_web::HttpRequest,
    state: web::Data<AppState>,
) -> HttpResponse {
    match lifecycle_status_body(&state.sqlite_enrichment_repository).await {
        Ok(mut body) => {
            for case in body["failed"].as_array_mut().into_iter().flatten() {
                add_exact_reason(&req, &state, case).await;
            }
            HttpResponse::Ok().json(body)
        }
        Err(e) => {
            warn!("[enrichment-decide] lifecycle status read failed: {e}");
            HttpResponse::InternalServerError()
                .json(serde_json::json!({ "success": false, "error": e }))
        }
    }
}

/// What a retry request did, as an HTTP response. Refused, with the reason
/// from [`SqliteEnrichmentRepository::retry_refusal`], unless the case is a
/// failed elevation case whose approval is still in force and that was not
/// re-proposed; `approval_superseded` when the forum overturned the approval
/// (before, the retry needed only that an approval
/// row existed, and re-applied an overturned approval). The store checks the
/// outcome in force again inside the retry's own transaction.
pub(crate) async fn retry_application_body(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    by: &str,
) -> (actix_web::http::StatusCode, serde_json::Value) {
    use crate::adapters::sqlite_enrichment_repository::lifecycle::is_elevation_case_id;
    use actix_web::http::StatusCode;
    if !is_elevation_case_id(case_id) {
        return (
            StatusCode::CONFLICT,
            serde_json::json!({ "success": false, "code": "not_an_elevation_case",
                "error": "only an elevation case is applied, so only one can be retried" }),
        );
    }
    match repo.retry_refusal(case_id).await {
        Ok(Some((code, reason))) => {
            return (
                StatusCode::CONFLICT,
                serde_json::json!({ "success": false, "code": code, "error": reason }),
            )
        }
        Ok(None) => {}
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({ "success": false, "error": e.to_string() }),
            )
        }
    }
    match repo.retry_application(case_id, by).await {
        Ok(true) => (
            StatusCode::OK,
            serde_json::json!({ "success": true, "case_id": case_id, "status": CaseState::Approved }),
        ),
        // Moved between the check and the transition (a supersession or a
        // concurrent retry): say what it is now.
        Ok(false) => {
            let (code, reason) = repo.retry_refusal(case_id).await.ok().flatten().unwrap_or((
                "case_not_failed",
                format!("case {case_id} is no longer a failed application"),
            ));
            (
                StatusCode::CONFLICT,
                serde_json::json!({ "success": false, "code": code, "error": reason }),
            )
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "success": false, "error": e.to_string() }),
        ),
    }
}

/// `POST /api/broker/cases/{id}/retry` — a deliberate retry of a failed
/// application (`failed → approved`); the owning elevation actor then applies
/// the case again, re-admitting its signed approval. Mounted in the
/// power-user-gated broker scope.
pub async fn retry_application(
    user: crate::settings::auth_extractor::AuthenticatedUser,
    path: web::Path<String>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let case_id = path.into_inner();
    let (status, body) =
        retry_application_body(&state.sqlite_enrichment_repository, &case_id, &user.pubkey).await;
    info!(
        "[enrichment-decide] retry of case={case_id} by {}: {status}",
        user.pubkey
    );
    HttpResponse::build(status).json(body)
}

/// The agent-only sign-off list body, newest first.
pub(crate) async fn agent_only_body(
    repo: &SqliteEnrichmentRepository,
) -> Result<serde_json::Value, String> {
    let rows = repo
        .agent_only_signoffs()
        .await
        .map_err(|e| e.to_string())?;
    let decisions: Vec<AgentOnlyRow> = rows.iter().map(AgentOnlyRow::from).collect();
    // The effective state, always, so the view says whether agent-only
    // sign-off is ON in this server and why.
    Ok(serde_json::json!({
        "total": decisions.len(),
        "decisions": decisions,
        "policy": crate::services::signed_decision::agent_only_status(),
    }))
}

/// One recorded supersession on the wire.
#[derive(Debug, Serialize)]
struct SupersessionRow {
    case_id: String,
    case_status: String,
    superseding_event_id: String,
    superseded_event_id: String,
    superseded_outcome: String,
    superseded_signer: Option<String>,
    signer: String,
    approver_label: Option<String>,
    action: String,
    reasoning: Option<String>,
    signed_at_s: i64,
    recorded_at_ms: i64,
    authority: String,
    effect: &'static str,
    pending_review: bool,
}

impl From<&crate::adapters::sqlite_enrichment_repository::StoredSupersession> for SupersessionRow {
    fn from(s: &crate::adapters::sqlite_enrichment_repository::StoredSupersession) -> Self {
        Self {
            case_id: s.case_id.clone(),
            case_status: s.case_status.clone(),
            superseding_event_id: s.superseding_event_id.clone(),
            superseded_event_id: s.superseded_event_id.clone(),
            superseded_outcome: s.superseded_outcome.clone(),
            superseded_signer: s.superseded_signer.clone(),
            signer: s.signer.clone(),
            approver_label: s.approver_label.clone(),
            action: s.action.clone(),
            reasoning: s.reasoning.clone(),
            signed_at_s: s.signed_at_s,
            recorded_at_ms: s.recorded_at_ms,
            authority: s.authority.clone(),
            effect: s.effect.as_str(),
            pending_review: s.pending_review(),
        }
    }
}

/// The superseded-decisions body, newest first: every verified supersession
/// the forum relayed against a case already decided here, with what was done.
pub(crate) async fn superseded_body(
    repo: &SqliteEnrichmentRepository,
) -> Result<serde_json::Value, String> {
    let rows = repo.supersessions(None).await.map_err(|e| e.to_string())?;
    let supersessions: Vec<SupersessionRow> = rows.iter().map(SupersessionRow::from).collect();
    Ok(serde_json::json!({
        "total": supersessions.len(),
        "pending_review": supersessions.iter().filter(|s| s.pending_review).count(),
        "supersessions": supersessions,
    }))
}

/// `GET /api/broker/decisions/superseded` — decisions the forum superseded
/// after VisionClaw decided them. A row
/// with `pending_review` marks a case where VisionClaw had ALREADY applied
/// what the forum overturned: nothing was undone, a human must review.
/// Read-only; mounted in the power-user-gated broker scope.
pub async fn superseded_decisions(state: web::Data<AppState>) -> HttpResponse {
    match superseded_body(&state.sqlite_enrichment_repository).await {
        Ok(body) => HttpResponse::Ok().json(body),
        Err(e) => {
            warn!("[enrichment-decide] superseded list read failed: {e}");
            HttpResponse::InternalServerError()
                .json(serde_json::json!({ "success": false, "error": e }))
        }
    }
}

/// `GET /api/broker/cases/{id}/history` — the case's decisions, newest first,
/// each with its approver label (`human`/`custodial`) and no-human-signer
/// mark. Read-only; mounted in the power-user-gated broker scope.
pub async fn case_history(
    req: actix_web::HttpRequest,
    path: web::Path<String>,
    state: web::Data<AppState>,
) -> HttpResponse {
    let case_id = path.into_inner();
    match case_history_body(&state.sqlite_enrichment_repository, &case_id).await {
        Ok(mut body) => {
            add_exact_reason(&req, &state, &mut body).await;
            HttpResponse::Ok().json(body)
        }
        Err(e) => {
            warn!("[enrichment-decide] history read failed case={case_id}: {e}");
            HttpResponse::InternalServerError()
                .json(serde_json::json!({ "success": false, "error": e }))
        }
    }
}

/// `GET /api/broker/decisions/agent-only` — every approval no human signed
/// (agent-only sign-off), newest first, with case, proposal signer, approving
/// key, time and what was written back, so each can be reviewed. Read-only;
/// mounted in the power-user-gated broker scope.
pub async fn agent_only_signoffs(state: web::Data<AppState>) -> HttpResponse {
    match agent_only_body(&state.sqlite_enrichment_repository).await {
        Ok(body) => HttpResponse::Ok().json(body),
        Err(e) => {
            warn!("[enrichment-decide] agent-only list read failed: {e}");
            HttpResponse::InternalServerError()
                .json(serde_json::json!({ "success": false, "error": e }))
        }
    }
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.route("/enrichment-proposals/{id}/decide", web::post().to(decide));
}

/// Broker-facing projection of the durable enrichment store (WS-12 dependency).
///
/// WS-12's `broker_inbox_handler` imports `store::{EnrichmentProposal,
/// ProposalStatus}` and projects them into the `{cases:[...],total:N}` wire
/// shape the agentbox broker-bridge consumes. The accessors here map the durable
/// [`crate::adapters::sqlite_enrichment_repository`] rows into this stable
/// broker-facing shape; the inbox handler reads `state.sqlite_enrichment_repository`
/// and converts via [`EnrichmentProposal::from_stored`].
pub mod store {
    use super::StoredProposal;
    use crate::adapters::sqlite_enrichment_repository::SqliteEnrichmentRepository;
    use once_cell::sync::OnceCell;
    use serde::Serialize;
    use std::sync::Arc;

    /// Process-global handle to the durable enrichment repository, set once at
    /// startup from `AppState`. Lets the broker read accessors (`all`/`get`)
    /// reach the SINGLE durable store without threading `web::Data<AppState>`
    /// through every read call site — the read and write surfaces share one
    /// source of truth (the SQLite store), not two.
    static REPO: OnceCell<Arc<SqliteEnrichmentRepository>> = OnceCell::new();

    /// Install the durable repository handle. Idempotent; later calls are no-ops.
    /// Called from `AppState::new` after the repo is opened.
    pub fn init(repo: Arc<SqliteEnrichmentRepository>) {
        let _ = REPO.set(repo);
    }

    /// Page bound for `all()` reads — the bridge paginates client-side, but cap
    /// the projection to avoid unbounded reads.
    const ALL_LIMIT: i64 = 500;

    /// All proposals (newest-updated first), projected into the broker-facing
    /// shape. Empty when the store handle is not yet installed.
    pub async fn all() -> Vec<EnrichmentProposal> {
        match REPO.get() {
            Some(repo) => repo
                .list(None, ALL_LIMIT, 0)
                .await
                .unwrap_or_default()
                .iter()
                .map(EnrichmentProposal::from_stored)
                .collect(),
            None => Vec::new(),
        }
    }

    /// One proposal by id, projected into the broker-facing shape.
    pub async fn get(id: &str) -> Option<EnrichmentProposal> {
        let repo = REPO.get()?;
        repo.get(id)
            .await
            .ok()
            .flatten()
            .map(|p| EnrichmentProposal::from_stored(&p))
    }

    /// Coarse broker case status. `as_str` returns the lowercase strings the
    /// agentbox broker-bridge filters on (`broker-bridge.js:204`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
    pub enum ProposalStatus {
        Pending,
        Claimed,
        Decided,
    }

    impl ProposalStatus {
        pub fn as_str(&self) -> &'static str {
            match self {
                ProposalStatus::Pending => "pending",
                ProposalStatus::Claimed => "claimed",
                ProposalStatus::Decided => "decided",
            }
        }

        /// Map the durable fine-grained status string to the coarse enum.
        /// `pending` → Pending; anything decided (`approved`/`rejected`/
        /// `reviewed`) → Decided; `claimed` → Claimed.
        pub fn from_durable(s: &str) -> Self {
            match s {
                "pending" => ProposalStatus::Pending,
                "claimed" => ProposalStatus::Claimed,
                _ => ProposalStatus::Decided,
            }
        }
    }

    /// Broker-facing proposal projection. Field names are the WS-12 contract;
    /// the inbox handler's `From` impl depends on them.
    #[derive(Debug, Clone, Serialize)]
    pub struct EnrichmentProposal {
        pub id: String,
        pub status: ProposalStatus,
        pub target_path: Option<String>,
        pub content: Option<String>,
        pub enrichment_type: Option<String>,
        pub proposer_did: Option<String>,
        pub reasoning_summary: Option<String>,
        pub reasoning_hash: Option<String>,
        pub broker_did: Option<String>,
        pub proposal_urn: Option<String>,
        pub activity_urn: Option<String>,
        /// FR2.3 (EXP-AC-002): the proposing agent's SELF-DECLARED risk tier.
        /// Telemetry only — it gates the reviewer's mandatory rationale; it does
        /// not decide who may resolve the case.
        pub risk_tier: Option<String>,
        /// FR2.4 (EXP-AC-002): the agent's SELF-ASSESSED confidence, present
        /// only when a model actually produced one. Never defaulted.
        pub confidence: Option<f64>,
        /// FR2.3: generation provenance (`model`, `source_excerpt`,
        /// `confidence`) as the proposal recorded it, or `None`.
        pub provenance: Option<serde_json::Value>,
        /// The id of the signed kind-31402 that opened the case, when this
        /// server published it. A human's signed kind-31403 must reference it
        /// (`e` tag) to be attributed; `None` means no decision on the case
        /// can be signed against a request this server holds.
        pub request_event_id: Option<String>,
        pub created_at_ms: u64,
        pub decided_at_ms: Option<u64>,
    }

    impl EnrichmentProposal {
        /// Project a durable store row into the broker-facing shape. Metadata
        /// fields are pulled from the `proposal_json` blob best-effort.
        pub fn from_stored(p: &StoredProposal) -> Self {
            let j = &p.proposal_json;
            let s = |k: &str| j.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
            EnrichmentProposal {
                id: p.case_id.clone(),
                status: ProposalStatus::from_durable(&p.status),
                target_path: s("target_path").or_else(|| s("source_file")),
                content: s("content").or_else(|| s("proposed_enrichment")),
                enrichment_type: s("enrichment_type"),
                proposer_did: s("proposed_by").or_else(|| s("agent_did")),
                reasoning_summary: s("reasoning_summary").or_else(|| s("reasoning")),
                reasoning_hash: s("reasoning_hash"),
                broker_did: s("broker_did").or_else(|| s("broker_pubkey")),
                proposal_urn: p.source_iri.clone().or_else(|| s("proposal_urn")),
                activity_urn: s("activity_urn"),
                risk_tier: s("risk_tier").or_else(|| s("tier")),
                // Absence stays absence: a body with no confidence yields None,
                // never a default the agent did not author (FR2.4).
                confidence: j.get("confidence").and_then(|v| v.as_f64()),
                provenance: j.get("provenance").filter(|v| v.is_object()).cloned(),
                request_event_id: s("request_event_id"),
                created_at_ms: (p.created_at.max(0) as u64) * 1000,
                decided_at_ms: if p.status == "pending" {
                    None
                } else {
                    Some((p.updated_at.max(0) as u64) * 1000)
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_tier_takes_the_stricter_and_never_loosens() {
        assert_eq!(gate_tier(None, None), None);
        assert_eq!(
            gate_tier(Some("low"), Some("high")).as_deref(),
            Some("high")
        );
        assert_eq!(
            gate_tier(Some("critical"), Some("medium")).as_deref(),
            Some("critical")
        );
        assert_eq!(gate_tier(None, Some("High ")).as_deref(), Some("high"));
        assert_eq!(gate_tier(Some("high"), None).as_deref(), Some("high"));
    }

    #[test]
    fn no_effective_tier_can_loosen_the_gate() {
        let tiers = [
            None,
            Some("low"),
            Some("medium"),
            Some("high"),
            Some("critical"),
            Some("High "),
            Some("CRITICAL"),
            Some("severe"),
            Some(""),
        ];
        for declared in tiers {
            for effective in tiers {
                let before = tier_requires_rationale(declared);
                let after = tier_requires_rationale(gate_tier(declared, effective).as_deref());
                assert!(
                    after || !before,
                    "declared {declared:?} with effective {effective:?} loosened the gate"
                );
            }
        }
    }

    #[test]
    fn a_forwarded_effective_tier_makes_the_gate_fire_on_an_untiered_case() {
        let tier = gate_tier(None, Some("high"));
        assert!(check_rationale(tier.as_deref(), "approve", Some("ok")).is_err());
        let tier = gate_tier(Some("low"), Some("medium"));
        assert!(check_rationale(tier.as_deref(), "approve", Some("ok")).is_ok());
    }

    #[test]
    fn forum_gate_refuses_in_production_without_a_forum_client() {
        assert!(forum_gate_refusal(true, false, false).is_some());
    }

    #[test]
    fn forum_gate_allows_production_with_a_forum_client_or_explicit_opt_out() {
        assert!(forum_gate_refusal(true, true, false).is_none());
        assert!(forum_gate_refusal(true, false, true).is_none());
    }

    #[test]
    fn forum_gate_leaves_development_unchanged() {
        assert!(forum_gate_refusal(false, false, false).is_none());
        assert!(forum_gate_refusal(false, true, false).is_none());
    }

    /// One test owns every env mutation (APP_ENV, opt-out) so parallel tests
    /// cannot race on process-global state.
    #[test]
    fn forum_gate_reads_the_profile_and_opt_out_from_the_environment() {
        use actix_web::http::StatusCode;
        let keys = ["APP_ENV", "NODE_ENV", ALLOW_DECIDE_WITHOUT_FORUM_ENV];
        let saved: Vec<_> = keys.iter().map(|k| (*k, std::env::var(k).ok())).collect();
        for k in keys {
            std::env::remove_var(k);
        }

        // Development build, no production signal: allowed. (A release
        // artefact is production by construction, so only assert on dev builds.)
        if !crate::config::security_profile::BuildIdentity::current().is_production_artefact() {
            assert!(forum_gate(false).is_none());
        }

        // Production by runtime profile: refused with 503.
        std::env::set_var("APP_ENV", "Production");
        let resp = forum_gate(false).expect("production without forum must refuse");
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        // A configured forum client passes.
        assert!(forum_gate(true).is_none());
        // The explicit opt-out passes, but "0" is not an opt-in.
        std::env::set_var(ALLOW_DECIDE_WITHOUT_FORUM_ENV, "0");
        assert!(forum_gate(false).is_some());
        std::env::set_var(ALLOW_DECIDE_WITHOUT_FORUM_ENV, "1");
        assert!(forum_gate(false).is_none());

        for (k, v) in saved {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }

    const PK: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    // -----------------------------------------------------------------
    // FR2.2 server-side rationale gate (EXP-AC-002, ADR-2110 follow-on 1).
    // A decision on a high/critical case must carry the human's own words; the
    // server must never fill them in, and must never accept their absence.
    // -----------------------------------------------------------------

    #[test]
    fn min_rationale_chars_matches_the_client_gate() {
        assert_eq!(
            MIN_RATIONALE_CHARS, 20,
            "the server and client thresholds are one rule; they must not drift"
        );
    }

    #[test]
    fn an_untiered_or_low_case_may_be_decided_without_a_rationale() {
        for tier in [None, Some("low"), Some("medium"), Some("LOW")] {
            assert!(
                check_rationale(tier, "approve", None).is_ok(),
                "tier {tier:?}"
            );
            assert!(
                check_rationale(tier, "reject", Some("")).is_ok(),
                "tier {tier:?}"
            );
        }
    }

    #[test]
    fn a_high_or_critical_case_is_rejected_without_a_rationale() {
        for tier in ["high", "critical", "High", "CRITICAL"] {
            let rejection = check_rationale(Some(tier), "approve", None)
                .expect_err("a tiered case with no rationale must be refused");
            assert_eq!(rejection.tier, tier.to_ascii_lowercase());
            assert_eq!(rejection.received_chars, 0);
            assert_eq!(rejection.min_chars, MIN_RATIONALE_CHARS);
        }
    }

    #[test]
    fn a_short_or_whitespace_rationale_does_not_satisfy_the_gate() {
        assert!(check_rationale(Some("high"), "approve", Some("too short")).is_err());
        assert!(check_rationale(Some("high"), "approve", Some(&"x".repeat(19))).is_err());
        let ws = check_rationale(Some("critical"), "reject", Some("          \t  \n   "))
            .expect_err("whitespace is not a judgement");
        assert_eq!(ws.received_chars, 0, "the count is of TRIMMED characters");
    }

    #[test]
    fn a_real_rationale_passes_and_is_never_rewritten_by_the_gate() {
        // Exactly at the threshold, and a real sentence beyond it.
        assert!(check_rationale(Some("high"), "approve", Some(&"x".repeat(20))).is_ok());
        let typed = "  Checked the axioms; the draft definition matches the corpus.  ";
        assert!(check_rationale(Some("critical"), "amend", Some(typed)).is_ok());
        // The gate is a predicate. It returns no text, so it cannot supply any.
        assert_eq!(
            check_rationale(Some("critical"), "amend", Some(typed)),
            Ok(()),
            "a passing gate yields nothing but permission"
        );
    }

    #[test]
    fn every_human_outcome_family_is_gated() {
        for outcome in [
            "approve", "approved", "reject", "rejected", "amend", "delegate", "DELEGATE",
            "promote", "Promoted", "demote",
        ] {
            assert!(
                check_rationale(Some("critical"), outcome, None).is_err(),
                "outcome {outcome} must be gated"
            );
        }
    }

    /// What the forum asks a rationale for is never decided here without one.
    #[test]
    fn the_gate_covers_every_outcome_the_forum_gates() {
        use nostr_bbs_core::governance::outcome_requires_rationale;
        for verb in crate::services::signed_decision::DECISION_ACTIONS {
            assert!(
                !outcome_requires_rationale(verb) || is_human_outcome(verb),
                "{verb}"
            );
        }
        assert!(outcome_requires_rationale("promote"));
    }

    #[test]
    fn a_non_human_outcome_is_not_gated() {
        // System-produced terminal states (e.g. an expiry receipt) are not a
        // human's judgement and have no rationale to demand.
        assert!(check_rationale(Some("critical"), "expired", None).is_ok());
        assert!(check_rationale(Some("critical"), "precedent", None).is_ok());
    }

    #[test]
    fn the_declared_tier_is_read_from_the_proposal_body() {
        assert_eq!(
            declared_tier_of(&serde_json::json!({ "risk_tier": "critical" })).as_deref(),
            Some("critical")
        );
        assert_eq!(
            declared_tier_of(&serde_json::json!({ "tier": "high" })).as_deref(),
            Some("high")
        );
        assert_eq!(declared_tier_of(&serde_json::json!({})), None);
        assert_eq!(
            declared_tier_of(&serde_json::json!({ "risk_tier": "  " })),
            None
        );
    }

    #[test]
    fn the_rejection_serialises_as_a_structured_422_body() {
        let rejection = check_rationale(Some("high"), "approve", Some("nope")).unwrap_err();
        let body = serde_json::to_value(&rejection).unwrap();
        assert_eq!(body["success"], serde_json::json!(false));
        assert_eq!(body["code"], serde_json::json!(RATIONALE_REQUIRED_CODE));
        assert_eq!(body["tier"], serde_json::json!("high"));
        assert_eq!(body["min_chars"], serde_json::json!(20));
        assert_eq!(body["received_chars"], serde_json::json!(4));
        // The body explains what is missing; it does not offer a substitute.
        assert!(body.get("reasoning").is_none());
    }

    /// A pubkey in the body never attributes, whatever function records it:
    /// only a verified signed event can (independent review, finding 2).
    #[test]
    fn a_body_pubkey_never_attributes_a_decision() {
        let req = BrokerDecisionRequest {
            outcome: "approve".into(),
            broker_pubkey: Some(PK.into()),
            reasoning: Some("looks good".into()),
            effective_tier: None,
            ..Default::default()
        };
        let rec = record_decision("case-7", &req).expect("record");
        assert!(!rec.attributed);
        assert_eq!(rec.attribution, AttributionKind::None);
        assert_eq!(rec.broker_pubkey, None);
        assert_eq!(
            (rec.owner_did.clone(), rec.proposal_urn.clone()),
            (None, None)
        );
        assert!(rec.writeback_triggered && !should_write_back(&rec));
    }

    /// An ingest write-back keeps its write and its owner-scoped provenance,
    /// labelled as an unsigned administrative write, never attributed.
    #[test]
    fn an_administrative_write_mints_provenance_and_writes_back_unattributed() {
        let req = BrokerDecisionRequest {
            outcome: "approve".into(),
            reasoning: Some("looks good".into()),
            ..Default::default()
        };
        let rec = record_administrative_write("case-7", &req, PK).expect("record");
        assert!(!rec.attributed);
        assert_eq!(rec.attribution, AttributionKind::UnsignedAdministrative);
        assert_eq!(
            rec.approver_label.as_deref(),
            Some(UNSIGNED_ADMINISTRATIVE_LABEL)
        );
        assert!(rec.writeback_triggered && should_write_back(&rec));
        assert_eq!(rec.owner_did.as_deref(), Some(&*format!("did:nostr:{PK}")));
        assert!(rec
            .proposal_urn
            .as_deref()
            .unwrap()
            .starts_with(&format!("urn:visionclaw:kg:{PK}:sha256-12-")));
        assert!(uri::parse(&rec.activity_urn).is_ok());
        assert!(uri::parse(rec.proposal_urn.as_deref().unwrap()).is_ok());
        // A non-canonical caller cannot make an administrative write.
        assert!(record_administrative_write("case-7", &req, "not-a-key").is_err());
        // The provenance written back carries the label.
        let triples = summary_triples_for(&rec);
        assert!(triples
            .iter()
            .any(|(_, p, o)| p == P_APPROVER_LABEL && o == UNSIGNED_ADMINISTRATIVE_LABEL));
    }

    #[test]
    fn unattributed_decision_is_recorded_not_rejected() {
        let req = BrokerDecisionRequest {
            outcome: "reject".into(),
            broker_pubkey: None,
            reasoning: None,
            effective_tier: None,
            ..Default::default()
        };
        let rec = record_decision("case-9", &req).expect("record");
        assert!(!rec.attributed);
        assert!(!rec.writeback_triggered);
        assert!(rec.owner_did.is_none());
        assert!(rec.proposal_urn.is_none());
        assert!(uri::parse(&rec.activity_urn).is_ok());
    }

    #[test]
    fn malformed_pubkey_downgrades_to_unattributed() {
        let req = BrokerDecisionRequest {
            outcome: "approve".into(),
            broker_pubkey: Some("not-a-real-pubkey".into()),
            reasoning: None,
            effective_tier: None,
            ..Default::default()
        };
        let rec = record_decision("case-1", &req).expect("record");
        assert!(
            !rec.attributed,
            "malformed pubkey ⇒ unattributed, not error"
        );
        assert!(rec.proposal_urn.is_none());
    }

    #[test]
    fn empty_inputs_are_rejected() {
        let ok = BrokerDecisionRequest {
            outcome: "approve".into(),
            broker_pubkey: None,
            reasoning: None,
            effective_tier: None,
            ..Default::default()
        };
        assert!(record_decision("", &ok).is_err());
        let empty_outcome = BrokerDecisionRequest {
            outcome: "  ".into(),
            broker_pubkey: None,
            reasoning: None,
            effective_tier: None,
            ..Default::default()
        };
        assert!(record_decision("case-x", &empty_outcome).is_err());
    }

    #[test]
    fn outcome_alias_decision_deserialises() {
        let from_decision: BrokerDecisionRequest =
            serde_json::from_str(r#"{"decision":"accepted","pubkey":null}"#).unwrap();
        assert_eq!(from_decision.outcome, "accepted");
        let rec = record_decision("case-2", &from_decision).unwrap();
        assert!(rec.writeback_triggered);
    }

    #[test]
    fn classify_matches_status_mapping() {
        assert_eq!(classify("approve"), (true, "approved"));
        assert_eq!(classify("Accepted"), (true, "approved"));
        assert_eq!(classify("reject"), (false, "rejected"));
        assert_eq!(classify("amend"), (false, "reviewed"));
        assert_eq!(classify("delegate"), (false, "reviewed"));
    }

    #[test]
    fn kernel_decision_yields_canonical_action() {
        // An approval routes through the kernel to the canonical
        // "approve" action; KnowledgeEnrichment carries no share plan.
        let req = BrokerDecisionRequest {
            outcome: "accepted".into(),
            broker_pubkey: Some(PK.into()),
            reasoning: Some("ok".into()),
            effective_tier: None,
            ..Default::default()
        };
        let rec = record_decision("case-7", &req).unwrap();
        let (action, plan) = derive_kernel_decision(&rec);
        assert_eq!(
            action, "approve",
            "approval synonyms collapse to the canonical verb"
        );
        assert!(
            plan.is_none(),
            "knowledge enrichment has no share-state ladder"
        );
    }

    #[test]
    fn kernel_decision_degrades_for_unknown_verb() {
        // The coarse `reviewed` sub-state is not a kernel outcome; it degrades
        // to the raw outcome rather than fabricating a decision.
        let req = BrokerDecisionRequest {
            outcome: "reviewed".into(),
            broker_pubkey: None,
            reasoning: None,
            effective_tier: None,
            ..Default::default()
        };
        let rec = record_decision("case-8", &req).unwrap();
        let (action, plan) = derive_kernel_decision(&rec);
        assert_eq!(action, "reviewed");
        assert!(plan.is_none());
    }
}

/// Signed decision ingest (golden thread, 2026-12-20): admission and commit.
#[cfg(test)]
mod signed_decision_tests {
    use super::*;
    use crate::services::signed_decision::test_support::{decision, request};
    use actix_web::http::StatusCode;
    use nostr_sdk::prelude::Keys;

    const CASE: &str = "vc-elev-golden";

    fn roster_of(keys: &[&Keys]) -> ApproverRoster {
        let raw: Vec<String> = keys.iter().map(|k| k.public_key().to_hex()).collect();
        ApproverRoster::parse(&raw.join(",")).unwrap()
    }

    fn stored_case(request_event_id: Option<&str>) -> StoredProposal {
        let mut json = serde_json::json!({ "risk_tier": "low" });
        if let Some(id) = request_event_id {
            json["request_event_id"] = serde_json::json!(id);
        }
        StoredProposal {
            case_id: CASE.into(),
            category: Some("knowledge_enrichment".into()),
            source_iri: None,
            proposal_json: json,
            status: "pending".into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn signed_body(dec: &NostrEvent, req: Option<&NostrEvent>) -> BrokerDecisionRequest {
        BrokerDecisionRequest {
            signed_decision: Some(serde_json::to_value(dec).unwrap()),
            signed_request: req.map(|r| serde_json::to_value(r).unwrap()),
            ..Default::default()
        }
    }

    fn no_journal(_: &str) -> Option<NostrEvent> {
        None
    }

    /// Finding 1: the decide routes and
    /// the relay share one admission. A decision citing another request than
    /// the one the case is bound to is refused on this path too, before any
    /// signature work; a decision on a closed case whose journal entry was
    /// pruned is refused as closed.
    #[test]
    fn the_decide_route_refuses_a_decision_citing_another_request_of_the_same_case() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let r1 = request(&agent, CASE);
        let r2 = request(&agent, CASE);
        let stored = stored_case(Some(&r2.id));
        let journal = |id: &str| [&r1, &r2].into_iter().find(|r| r.id == id).cloned();
        let stale = decision(&human, CASE, &r1.id, "approve");
        let r = admit_decision(
            CASE,
            signed_body(&stale, None),
            Some(&stored),
            journal,
            &roster_of(&[&human]),
        )
        .unwrap_err();
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_binding_mismatch")
        );
        let current = decision(&human, CASE, &r2.id, "approve");
        assert!(admit_decision(
            CASE,
            signed_body(&current, None),
            Some(&stored),
            journal,
            &roster_of(&[&human])
        )
        .is_ok());
        let mut closed = stored_case(Some(&r2.id));
        closed.status = "expired".into();
        let r = admit_decision(
            CASE,
            signed_body(&current, None),
            Some(&closed),
            no_journal,
            &roster_of(&[&human]),
        )
        .unwrap_err();
        assert_eq!(r.code, "decision_case_closed");
    }

    /// Finding 10 on the decide route: the same future-skew bound.
    #[test]
    fn the_decide_route_refuses_a_future_dated_decision() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let stored = stored_case(Some(&req.id));
        let ahead: NostrEvent = {
            use nostr_sdk::prelude::{EventBuilder, JsonUtil, Kind, Tag, Timestamp};
            let ev = EventBuilder::new(
                Kind::Custom(31403),
                r#"{"action":"approve","reasoning":"fine"}"#,
            )
            .tags([
                Tag::identifier(CASE),
                Tag::parse(["e", req.id.as_str()]).unwrap(),
            ])
            .custom_created_at(Timestamp::from(now_s() + 86_400))
            .sign_with_keys(&human)
            .unwrap();
            serde_json::from_str(&ev.as_json()).unwrap()
        };
        let r = admit_decision(
            CASE,
            signed_body(&ahead, Some(&req)),
            Some(&stored),
            no_journal,
            &roster_of(&[&human]),
        )
        .unwrap_err();
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_future_dated")
        );
    }

    /// Finding 3 on the decide route: a superseding decision is refused here
    /// with a reason, and recorded only when the forum relays it.
    #[test]
    fn the_decide_route_sends_a_supersession_to_the_forum() {
        use crate::services::signed_decision::test_support::sign;
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let stored = stored_case(Some(&req.id));
        let sup = sign(
            &human,
            31403,
            vec![
                vec!["d".into(), CASE.into()],
                vec!["e".into(), "a".repeat(64), "".into(), "supersedes".into()],
            ],
            r#"{"action":"reject","reasoning":"withdrawn"}"#,
        );
        let r = admit_decision(
            CASE,
            signed_body(&sup, None),
            Some(&stored),
            no_journal,
            &roster_of(&[&human]),
        )
        .unwrap_err();
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_supersession_via_forum")
        );
    }

    /// Finding 3: what the API and the control centre read. The supersession
    /// list, the case history's `superseded_pending_review`, and the
    /// agent-only list's effective policy (item 5).
    #[tokio::test]
    async fn supersessions_and_the_agent_only_policy_are_visible_on_the_status_routes() {
        use crate::adapters::sqlite_enrichment_repository::{
            StoredSupersession, SupersessionEffect, SupersessionOutcome,
        };
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human) = (Keys::generate(), Keys::generate());
        let auth = || authority(&[&human], &[], &[&agent], AgentOnlyPolicy::refused());
        // A decide-route approval, written back.
        decide_signed(&enrich, &onto, "vc-elev-sv", &agent, &human, auth())
            .await
            .unwrap();
        let rows = enrich.decisions_for("vc-elev-sv").await.unwrap();
        let superseded = rows[0].decision_event_id.clone().unwrap();
        let out = enrich
            .record_supersession(&StoredSupersession {
                superseding_event_id: "b".repeat(64),
                case_id: "vc-elev-sv".into(),
                superseded_event_id: superseded.clone(),
                superseded_outcome: String::new(),
                superseded_signer: None,
                signer: human.public_key().to_hex(),
                approver_label: Some("human".into()),
                action: "reject".into(),
                reasoning: Some("overturned".into()),
                // Dated after the decision it supersedes, as admission requires.
                signed_at_s: rows[0].decision_created_at_s.unwrap() + 1,
                recorded_at_ms: 20,
                authority: "original-signer".into(),
                effect: SupersessionEffect::Recorded,
                case_status: String::new(),
            })
            .await
            .unwrap();
        let SupersessionOutcome::Recorded(s) = out else {
            panic!("not recorded")
        };
        // The `:summary` write-back had landed, but for an elevation case the
        // application is the pull request, which had not been requested: the
        // application is stopped (H1 path 2; before,
        // the write-back counted as applied and the case stayed `approved`).
        assert_eq!(s.effect, SupersessionEffect::ApplicationStopped);
        let body = superseded_body(&enrich).await.unwrap();
        assert_eq!(body["total"], 1);
        assert_eq!(body["pending_review"], 0);
        let row = &body["supersessions"][0];
        assert_eq!(row["case_id"], "vc-elev-sv");
        assert_eq!(row["effect"], "application-stopped");
        assert_eq!(row["pending_review"], false);
        assert_eq!(row["superseded_outcome"], "approve");
        assert_eq!(row["superseded_event_id"], serde_json::json!(superseded));
        assert_eq!(row["authority"], "original-signer");
        assert_eq!(row["case_status"], "superseded");
        let history = case_history_body(&enrich, "vc-elev-sv").await.unwrap();
        assert_eq!(history["superseded_pending_review"], false);
        assert_eq!(history["supersessions"][0]["action"], "reject");
        assert_eq!(history["outcome_in_force"]["outcome"], "reject");
        assert_eq!(history["outcome_in_force"]["depth"], 1);
        assert_eq!(history["retry"]["retryable"], false);
        // The agent-only list always carries the effective policy.
        let list = agent_only_body(&enrich).await.unwrap();
        for key in ["allowed", "production", "overridden", "determined_from"] {
            assert!(
                list["policy"].get(key).is_some(),
                "policy lacks {key}: {list}"
            );
        }
    }

    #[test]
    fn a_roster_humans_signed_decision_is_attributed_to_the_signer() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        let stored = stored_case(Some(&req.id));
        let admitted = admit_decision(
            CASE,
            signed_body(&dec, Some(&req)),
            Some(&stored),
            no_journal,
            &roster_of(&[&human]),
        )
        .unwrap();
        let signer = human.public_key().to_hex();
        assert_eq!(
            admitted.body.broker_pubkey.as_deref(),
            Some(signer.as_str())
        );
        assert_eq!(admitted.body.outcome, "approve");
        assert_eq!(admitted.signed().unwrap().event_id, dec.id);

        // The request may instead come from this server's own journal.
        let journal = |id: &str| (id == req.id).then(|| req.clone());
        let admitted = admit_decision(
            CASE,
            signed_body(&dec, None),
            Some(&stored),
            journal,
            &roster_of(&[&human]),
        )
        .unwrap();
        assert_eq!(
            admitted.body.broker_pubkey.as_deref(),
            Some(signer.as_str())
        );
    }

    #[test]
    fn only_the_humans_signed_event_is_forwarded_to_the_forum() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        let admitted = admit_decision(
            CASE,
            signed_body(&dec, Some(&req)),
            Some(&stored_case(Some(&req.id))),
            no_journal,
            &roster_of(&[&human]),
        )
        .unwrap();
        // Forwarded byte for byte: same id and signature, the human's key.
        let forwarded = forum_forward(admitted.signed()).unwrap();
        assert_eq!(
            serde_json::to_value(forwarded).unwrap(),
            serde_json::to_value(&dec).unwrap()
        );
        assert_eq!(forwarded.pubkey, human.public_key().to_hex());
        // An unsigned decision produces no forum event at all.
        assert!(forum_forward(None).is_none());
    }

    #[test]
    fn body_and_header_identities_never_attribute() {
        // The bridge's body pubkey: discarded, the decision is unattributed.
        let body = BrokerDecisionRequest {
            outcome: "approve".into(),
            broker_pubkey: Some("a".repeat(64)),
            ..Default::default()
        };
        let admitted = admit_decision(
            CASE,
            body,
            Some(&stored_case(None)),
            no_journal,
            &ApproverRoster::parse(&"a".repeat(64)).unwrap(),
        )
        .unwrap();
        assert_eq!(admitted.body.broker_pubkey, None);
        assert!(admitted.signed().is_none());
        let rec = record_decision(CASE, &admitted.body).unwrap();
        assert!(rec.writeback_triggered && !rec.attributed);
        assert!(!should_write_back(&rec));
    }

    /// A request missing from the journal of a case that keeps
    /// it (`applying` at re-admission, `approved`, `failed`) is reported as
    /// missing, not as "not pending"; a closed case still says it is closed.
    #[test]
    fn a_missing_request_of_a_case_that_keeps_it_is_reported_as_missing() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        let roster = roster_of(&[&human]);
        for (status, code) in [
            ("applying", "decision_request_missing"),
            ("approved", "decision_request_missing"),
            ("failed", "decision_request_missing"),
            ("pending", "decision_request_missing"),
            ("rejected", "decision_case_closed"),
            ("elevated", "decision_case_closed"),
        ] {
            let mut stored = stored_case(Some(&req.id));
            stored.status = status.into();
            let r = admit_decision(
                CASE,
                signed_body(&dec, None),
                Some(&stored),
                no_journal,
                &roster,
            )
            .unwrap_err();
            assert_eq!(r.code, code, "{status}");
        }
    }

    #[test]
    fn refusals_carry_their_status_and_code() {
        let (agent, human, other) = (Keys::generate(), Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let roster = roster_of(&[&human]);
        let stored = stored_case(Some(&req.id));
        let refuse = |body: BrokerDecisionRequest,
                      stored: Option<&StoredProposal>,
                      roster: &ApproverRoster| {
            admit_decision(CASE, body, stored, no_journal, roster).unwrap_err()
        };

        // Wrong signature.
        let mut bad = decision(&human, CASE, &req.id, "approve");
        bad.content = bad.content.replace("approve", "reject");
        let r = refuse(signed_body(&bad, Some(&req)), Some(&stored), &roster);
        assert_eq!(
            (r.status, r.code),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "decision_signature_invalid"
            )
        );

        // Signer not on the roster.
        let dec = decision(&other, CASE, &req.id, "approve");
        let r = refuse(signed_body(&dec, Some(&req)), Some(&stored), &roster);
        assert_eq!(
            (r.status, r.code),
            (StatusCode::FORBIDDEN, "decision_signer_not_approver")
        );

        // Signer equal to the proposal's signer.
        let dec = decision(&agent, CASE, &req.id, "approve");
        let r = refuse(
            signed_body(&dec, Some(&req)),
            Some(&stored),
            &roster_of(&[&agent]),
        );
        assert_eq!(
            (r.status, r.code),
            (StatusCode::FORBIDDEN, "decision_self_approval")
        );

        // Binding mismatch: the event's e tag, the stored case's request, no case.
        let other_req = request(&agent, CASE);
        let dec = decision(&human, CASE, &other_req.id, "approve");
        let r = refuse(signed_body(&dec, Some(&req)), Some(&stored), &roster);
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_binding_mismatch")
        );
        let dec = decision(&human, CASE, &other_req.id, "approve");
        let r = refuse(signed_body(&dec, Some(&other_req)), Some(&stored), &roster);
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_binding_mismatch")
        );
        let dec = decision(&human, CASE, &req.id, "approve");
        let r = refuse(signed_body(&dec, Some(&req)), None, &roster);
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_binding_mismatch")
        );

        // No request supplied and none journaled.
        let r = refuse(signed_body(&dec, None), Some(&stored), &roster);
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_request_missing")
        );

        // A body verb that disagrees with the signed one.
        let mut body = signed_body(&dec, Some(&req));
        body.outcome = "reject".into();
        let r = refuse(body, Some(&stored), &roster);
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_outcome_mismatch")
        );

        // Not an event at all.
        let body = BrokerDecisionRequest {
            signed_decision: Some(serde_json::json!({"kind": 31403})),
            ..Default::default()
        };
        let r = refuse(body, Some(&stored), &roster);
        assert_eq!(
            (r.status, r.code),
            (StatusCode::BAD_REQUEST, "decision_malformed")
        );
    }

    async fn repos(
        dir: &std::path::Path,
    ) -> (OxigraphOntologyRepository, SqliteEnrichmentRepository) {
        let onto = OxigraphOntologyRepository::open(&dir.join("oxi"))
            .await
            .expect("open oxigraph");
        let enrich = SqliteEnrichmentRepository::open(&dir.join("enrich.sqlite3"))
            .await
            .expect("open sqlite");
        (onto, enrich)
    }

    async fn summary_text(onto: &OxigraphOntologyRepository) -> String {
        onto.read_derived_graph("summary")
            .await
            .unwrap()
            .to_string()
    }

    #[tokio::test]
    async fn a_signed_approval_is_applied_once_and_a_replay_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let stored = stored_case(Some(&req.id));
        enrich.create_or_update(&stored).await.unwrap();
        let dec = decision(&human, CASE, &req.id, "approve");
        let admitted = admit_decision(
            CASE,
            signed_body(&dec, Some(&req)),
            Some(&stored),
            no_journal,
            &roster_of(&[&human]),
        )
        .unwrap();
        let signed = admitted.signed().cloned().unwrap();
        let record = record_decision_signed(CASE, &admitted.body, Some(&signed)).unwrap();
        let signer = human.public_key().to_hex();
        assert_eq!(
            record.owner_did.as_deref(),
            Some(format!("did:nostr:{signer}").as_str())
        );

        let first = commit_decision(&enrich, &onto, &record, Some(&signed))
            .await
            .unwrap();
        assert_eq!(
            first,
            CommitOutcome {
                inserted: true,
                writeback_committed: true
            }
        );
        let rows = enrich.decisions_for(CASE).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].attributed && rows[0].writeback_committed);
        assert_eq!(rows[0].broker_pubkey.as_deref(), Some(signer.as_str()));
        assert_eq!(rows[0].decision_event_id.as_deref(), Some(dec.id.as_str()));
        let after_first = summary_text(&onto).await;
        assert!(after_first.contains("enrichmentDecision"), "{after_first}");

        // The same signed event again: recognised, nothing recorded or written.
        let again = commit_decision(&enrich, &onto, &record, Some(&signed))
            .await
            .unwrap();
        assert_eq!(
            again,
            CommitOutcome {
                inserted: false,
                writeback_committed: false
            }
        );
        assert_eq!(enrich.decisions_for(CASE).await.unwrap().len(), 1);
        assert_eq!(summary_text(&onto).await, after_first);
    }

    /// The body the web client posts, produced by its own code path
    /// (`client/src/features/control-center/governance/signedDecision.ts`,
    /// checked by `signedDecision.test.ts` against that code), with the
    /// agent's signed request it answers.
    const CLIENT_FIXTURE: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/client/src/features/control-center/governance/__fixtures__/client-signed-decision.json"
    ));

    #[tokio::test]
    async fn client_signed_decision_from_a_roster_key_is_applied_and_attributed() {
        let fixture: serde_json::Value = serde_json::from_str(CLIENT_FIXTURE).unwrap();
        let human = fixture["human_pubkey"].as_str().unwrap().to_string();
        let request: NostrEvent = serde_json::from_value(fixture["request"].clone()).unwrap();
        let case_id = "vc-elev-client-fixture";
        // The client sends only the body; the request comes from this
        // server's journal by the decision's `e` tag, as in production.
        let body: BrokerDecisionRequest = serde_json::from_value(fixture["body"].clone()).unwrap();
        assert!(body.signed_request.is_none());

        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let stored = StoredProposal {
            case_id: case_id.into(),
            category: Some("knowledge_enrichment".into()),
            source_iri: None,
            proposal_json: serde_json::json!({
                "risk_tier": "high",
                "request_event_id": request.id,
            }),
            status: "pending".into(),
            created_at: 0,
            updated_at: 0,
        };
        enrich.create_or_update(&stored).await.unwrap();
        let journal = |id: &str| (id == request.id).then(|| request.clone());

        // Off the roster: refused, nothing recorded.
        let off = admit_decision(
            case_id,
            body.clone(),
            Some(&stored),
            journal,
            &ApproverRoster::default(),
        )
        .unwrap_err();
        assert_eq!(off.code, "decision_signer_not_approver");

        let roster = ApproverRoster::parse(&human).unwrap();
        let admitted = admit_decision(case_id, body, Some(&stored), journal, &roster).unwrap();
        let signed = admitted.signed().cloned().unwrap();
        assert_eq!(signed.signer, human);
        assert_eq!(signed.request_event_id, request.id);
        // The high-tier rationale gate passes on the human's own words.
        let tier = gate_tier(declared_tier_of(&stored.proposal_json).as_deref(), None);
        check_rationale(
            tier.as_deref(),
            &admitted.body.outcome,
            admitted.body.reasoning.as_deref(),
        )
        .unwrap();

        let record = record_decision_signed(case_id, &admitted.body, Some(&signed)).unwrap();
        assert!(record.attributed);
        assert_eq!(
            record.owner_did.as_deref(),
            Some(format!("did:nostr:{human}").as_str())
        );
        let outcome = commit_decision(&enrich, &onto, &record, Some(&signed))
            .await
            .unwrap();
        assert_eq!(
            outcome,
            CommitOutcome {
                inserted: true,
                writeback_committed: true
            }
        );
        let rows = enrich.decisions_for(case_id).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].attributed && rows[0].writeback_committed);
        assert_eq!(rows[0].broker_pubkey.as_deref(), Some(human.as_str()));
        assert_eq!(
            rows[0].decision_event_id.as_deref(),
            fixture["body"]["signed_decision"]["id"].as_str()
        );
        assert!(summary_text(&onto).await.contains("enrichmentDecision"));
    }

    fn authority(
        human: &[&Keys],
        custodial: &[&Keys],
        agents: &[&Keys],
        policy: AgentOnlyPolicy,
    ) -> DecisionAuthority {
        let mut raw: Vec<String> = human.iter().map(|k| k.public_key().to_hex()).collect();
        raw.extend(
            custodial
                .iter()
                .map(|k| format!("{}:custodial", k.public_key().to_hex())),
        );
        DecisionAuthority {
            roster: ApproverRoster::parse(&raw.join(",")).unwrap(),
            agent_keys: agents.iter().map(|k| k.public_key().to_hex()).collect(),
            policy,
            now_s: now_s(),
        }
    }

    /// Admit, record and commit one signed decision on a fresh stored case,
    /// as `apply_decision` does.
    async fn decide_signed(
        enrich: &SqliteEnrichmentRepository,
        onto: &OxigraphOntologyRepository,
        case_id: &str,
        proposer: &Keys,
        decider: &Keys,
        authority: DecisionAuthority,
    ) -> Result<RecordedDecision, AdmissionRefusal> {
        let req = request(proposer, case_id);
        let mut stored = stored_case(Some(&req.id));
        stored.case_id = case_id.into();
        enrich.create_or_update(&stored).await.unwrap();
        let dec = decision(decider, case_id, &req.id, "approve");
        let admitted = admit_decision(
            case_id,
            signed_body(&dec, Some(&req)),
            Some(&stored),
            no_journal,
            authority,
        )?;
        let signed = admitted.signed().cloned().unwrap();
        let record = record_decision_signed(case_id, &admitted.body, Some(&signed)).unwrap();
        let outcome = commit_decision(enrich, onto, &record, Some(&signed))
            .await
            .unwrap();
        assert!(outcome.inserted && outcome.writeback_committed);
        Ok(record)
    }

    /// The write-back takes the lock a regeneration of `:summary` holds, so it
    /// cannot land where the regeneration would erase it.
    #[tokio::test]
    async fn a_write_back_waits_for_a_regeneration_under_way() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human) = (Keys::generate(), Keys::generate());
        let auth = authority(&[&human], &[], &[&agent], AgentOnlyPolicy::refused());
        let regenerating = onto.lock_derived().await;
        let decide = decide_signed(&enrich, &onto, "vc-elev-w1", &agent, &human, auth);
        tokio::pin!(decide);
        let early = tokio::time::timeout(std::time::Duration::from_millis(500), &mut decide).await;
        assert!(early.is_err(), "the write-back did not wait");
        drop(regenerating);
        decide.await.unwrap();
    }

    /// What the API shows: a signed decision the
    /// forum refused to take (a roster key that is not a forum admin) is
    /// recorded against the decision and shown in the case history and on
    /// the lifecycle status route; a failed application is listed with its
    /// reason and can be retried through the retry route once, never on a
    /// case that was re-proposed.
    #[tokio::test]
    async fn r3_refused_forwards_and_failed_applications_are_visible_and_retryable() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human) = (Keys::generate(), Keys::generate());
        let auth = || authority(&[&human], &[], &[&agent], AgentOnlyPolicy::refused());
        decide_signed(&enrich, &onto, "vc-elev-s2", &agent, &human, auth())
            .await
            .unwrap();
        let event_id = enrich.decisions_for("vc-elev-s2").await.unwrap()[0]
            .decision_event_id
            .clone()
            .unwrap();
        enrich
            .record_forum_forward(&event_id, "refused: forum rejected: blocked: admin only")
            .await
            .unwrap();
        let history = case_history_body(&enrich, "vc-elev-s2").await.unwrap();
        assert_eq!(
            history["forum_forward"][&event_id],
            "refused: forum rejected: blocked: admin only"
        );
        assert_eq!(history["status"], "approved");
        let status = lifecycle_status_body(&enrich).await.unwrap();
        assert_eq!(
            status["forum_forward_not_published"][0]["decision_event_id"],
            event_id
        );
        assert_eq!(status["awaiting_application"][0]["case_id"], "vc-elev-s2");
        assert_eq!(
            status["transitions"].as_array().unwrap().len(),
            20,
            "the transition table"
        );

        // A failed application: listed with its reason, retried once.
        assert!(enrich.claim_application("vc-elev-s2").await.unwrap());
        assert!(enrich
            .mark_application_failed("vc-elev-s2", "no GitHub token")
            .await
            .unwrap());
        let status = lifecycle_status_body(&enrich).await.unwrap();
        assert_eq!(status["failed"][0]["reason"], "no GitHub token");
        assert_eq!(status["failed"][0]["retryable"], true);
        assert_eq!(status["applying"].as_array().unwrap().len(), 0);
        let history = case_history_body(&enrich, "vc-elev-s2").await.unwrap();
        assert_eq!(history["status_reason"], "no GitHub token");
        assert_eq!(history["retry"]["retryable"], true);
        let (code, _) = retry_application_body(&enrich, "vc-elev-s2", "operator").await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(
            enrich.get("vc-elev-s2").await.unwrap().unwrap().status,
            "approved"
        );
        let (code, body) = retry_application_body(&enrich, "vc-elev-s2", "operator").await;
        assert_eq!(
            (code, body["code"].as_str()),
            (StatusCode::CONFLICT, Some("case_not_failed"))
        );
        // Not an elevation case; or a case re-proposed since: refused.
        let (code, _) = retry_application_body(&enrich, "kanban-1", "operator").await;
        assert_eq!(code, StatusCode::CONFLICT);
        assert!(enrich.claim_application("vc-elev-s2").await.unwrap());
        assert!(enrich
            .mark_application_failed("vc-elev-s2", "again")
            .await
            .unwrap());
        let mut later = stored_case(None);
        later.case_id = "vc-elev-s2--2".into();
        enrich.open_case(&later).await.unwrap();
        let (code, body) = retry_application_body(&enrich, "vc-elev-s2", "operator").await;
        assert_eq!(
            (code, body["code"].as_str()),
            (StatusCode::CONFLICT, Some("case_reproposed"))
        );
        // A pending case with no request is listed as one to re-propose.
        let status = lifecycle_status_body(&enrich).await.unwrap();
        assert_eq!(
            status["pending_without_request"][0]["case_id"],
            "vc-elev-s2--2"
        );
    }

    /// The lifecycle view lists every pending case
    /// whose request is unconfirmed, with the marker's reason, since and
    /// checks, and the case history shows the marker; a row whose body
    /// cannot be read is skipped by every read and listed, so one bad row no
    /// longer fails the view (or boot reconciliation).
    #[tokio::test]
    async fn r8_the_lifecycle_view_shows_unconfirmed_requests_and_unreadable_rows() {
        let dir = tempfile::tempdir().unwrap();
        let (_onto, enrich) = repos(dir.path()).await;
        let mut c = stored_case(None);
        c.case_id = "vc-elev-u1".into();
        enrich.open_case(&c).await.unwrap();
        assert!(enrich
            .stamp_unconfirmed_request("vc-elev-u1", &"1".repeat(64), "relay timed out")
            .await
            .unwrap());
        let status = lifecycle_status_body(&enrich).await.unwrap();
        let u = &status["pending_unconfirmed"][0];
        assert_eq!(u["case_id"], "vc-elev-u1", "{status}");
        assert_eq!(u["reason"], "relay timed out");
        assert_eq!(u["checks"], 0);
        assert!(u["since_ms"].as_i64().is_some_and(|t| t > 0), "{u}");
        let history = case_history_body(&enrich, "vc-elev-u1").await.unwrap();
        assert_eq!(
            history["request_unconfirmed"]["reason"], "relay timed out",
            "{history}"
        );
        assert_eq!(history["request_unconfirmed"]["checks"], 0);
        enrich
            .insert_raw_case("vc-elev-bad", "approved", "{not json")
            .await
            .unwrap();
        let status = lifecycle_status_body(&enrich)
            .await
            .expect("one unreadable row failed the view");
        assert_eq!(
            status["unreadable_cases"][0]["case_id"], "vc-elev-bad",
            "{status}"
        );
        assert!(status["unreadable_cases"][0]["error"].as_str().is_some());
        assert_eq!(status["pending_unconfirmed"][0]["case_id"], "vc-elev-u1");
    }

    /// Reasons stored before new ones left the addresses out: both routes show them without, and
    /// the store, the class of a failure and what a person signed stay as they are.
    #[tokio::test]
    async fn old_reasons_are_shown_without_the_forums_addresses() {
        use crate::adapters::sqlite_enrichment_repository::lifecycle::ParkedSupersession;
        const RELAY: &str = "wss://made-up-user:made-up-pass@relay.example/made-up-path";
        const API: &str = "https://forum.example/?key=made-up-key";
        const IRI: &str = "https://classes.example/tide#Table";
        let addresses = [RELAY.to_owned(), API.to_owned()];
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human) = (Keys::generate(), Keys::generate());

        // A failed case with a forward and a supersession that were refused.
        let failed = "vc-elev-old-failed";
        let auth = authority(&[&human], &[], &[&agent], AgentOnlyPolicy::refused());
        decide_signed(&enrich, &onto, failed, &agent, &human, auth)
            .await
            .unwrap();
        let decision = enrich.decisions_for(failed).await.unwrap()[0]
            .decision_event_id
            .clone()
            .unwrap();
        let forward = format!("refused: forum rejected: blocked: not at {RELAY}");
        enrich
            .record_forum_forward(&decision, &forward)
            .await
            .unwrap();
        assert!(enrich.claim_application(failed).await.unwrap());
        let reason = format!("forum_unconfirmed: [not-held] GET {API}&limit=200 answered 503");
        assert!(enrich
            .mark_application_failed(failed, &reason)
            .await
            .unwrap());
        let signed = format!(r#"{{"content":"signed about {API}"}}"#);
        let parked = ParkedSupersession {
            superseding_event_id: "5".repeat(64),
            case_id: failed.into(),
            superseded_event_id: "6".repeat(64),
            event_json: signed.clone(),
            signed_at_s: 1,
            received_at_ms: 1,
            state: "refused".into(),
            reason: None,
        };
        enrich
            .insert_raw_refusal(&parked, &format!("decision_malformed: from {RELAY}"))
            .await
            .unwrap();
        // One the relay may not have, and two whose publication was refused, one of them without
        // an address of the forum.
        let relayed = format!("no answer from {RELAY}");
        let plain = format!("forum rejected: blocked: no such class {IRI}");
        for (id, reason) in [
            ("vc-elev-old-waits", &relayed),
            ("vc-elev-old-refused", &relayed),
            ("vc-elev-old-plain", &plain),
        ] {
            let mut c = stored_case(None);
            c.case_id = id.into();
            enrich.open_case(&c).await.unwrap();
            let done = if id.ends_with("waits") {
                let request = "1".repeat(64);
                enrich
                    .stamp_unconfirmed_request(id, &request, reason)
                    .await
                    .unwrap()
            } else {
                enrich.mark_publish_failed(id, reason).await.unwrap()
            };
            assert!(done, "{id}");
        }
        let before = enrich.transitions_for(failed).await.unwrap();

        // An address with an `@` needs no configuration to be cut, so this shows that the routes
        // use the rule. The addresses of a process are read once: the test names its own.
        let mut status = lifecycle_status_body(&enrich).await.unwrap();
        let mut history = case_history_body(&enrich, failed).await.unwrap();
        let waits = case_history_body(&enrich, "vc-elev-old-waits")
            .await
            .unwrap();
        for body in [&status, &history, &waits] {
            assert!(!body.to_string().contains("made-up-pass"), "{body:#}");
        }
        assert_eq!(
            waits["request_unconfirmed"]["reason"],
            "no answer from wss://relay.example"
        );
        show_stored_reasons(&mut status, &addresses);
        show_stored_reasons(&mut history, &addresses);

        let shown = "forum_unconfirmed: [not-held] GET https://forum.example answered 503";
        assert_eq!(status["failed"][0]["reason"], shown);
        assert_eq!(
            status["failed"][0]["forum_unconfirmed"]["class"],
            "not-held"
        );
        assert_eq!(history["status_reason"], shown);
        let last = history["transitions"].as_array().unwrap().last().unwrap();
        assert_eq!(last["reason"], shown);
        let forward = "refused: forum rejected: blocked: not at wss://relay.example";
        assert_eq!(history["forum_forward"][&decision], forward);
        assert_eq!(
            status["forum_forward_not_published"][0]["forum_forward"],
            forward
        );
        let refusal = "decision_malformed: from wss://relay.example";
        assert_eq!(history["supersession_inbox"][0]["reason"], refusal);
        assert_eq!(status["supersessions_refused"][0]["reason"], refusal);
        assert_eq!(status["supersessions_refused"][0]["event_json"], signed);
        assert_eq!(
            status["pending_unconfirmed"][0]["reason"],
            "no answer from wss://relay.example"
        );
        let refused = status["publish_failed"].as_array().unwrap();
        let of = |id: &str| refused.iter().find(|c| c["case_id"] == id).unwrap();
        assert_eq!(
            of("vc-elev-old-refused")["reason"],
            "no answer from wss://relay.example"
        );
        assert_eq!(of("vc-elev-old-plain")["reason"], plain);
        assert_eq!(of("vc-elev-old-plain")["reason_class"], "refused");

        // Shown twice is shown the same, and nothing was written.
        let once = (status.clone(), history.clone());
        show_stored_reasons(&mut status, &addresses);
        show_stored_reasons(&mut history, &addresses);
        assert_eq!((status, history), once);
        assert_eq!(enrich.transitions_for(failed).await.unwrap(), before);
        assert_eq!(before.last().unwrap().reason, Some(reason));
    }

    #[tokio::test]
    async fn a_custodial_decision_is_recorded_and_shown_as_custodial_everywhere() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (human, backup, service) = (Keys::generate(), Keys::generate(), Keys::generate());
        // A custodial key may approve a proposal a human roster key signed:
        // a human signed it, so this is not agent-only sign-off.
        let auth = || {
            authority(
                &[&human],
                &[&backup],
                &[&service],
                AgentOnlyPolicy::refused(),
            )
        };

        let record = decide_signed(&enrich, &onto, "vc-elev-c1", &human, &backup, auth())
            .await
            .unwrap();
        // The audit record (the enrichment_decision broadcast is this, serialised).
        assert_eq!(record.approver_label.as_deref(), Some("custodial"));
        assert!(!record.no_human_signer);
        let audit = serde_json::to_value(&record).unwrap();
        assert_eq!(audit["approver_label"], "custodial");
        assert_eq!(
            audit["request_signer"],
            serde_json::json!(human.public_key().to_hex())
        );
        // The stored row and the case history.
        let rows = enrich.decisions_for("vc-elev-c1").await.unwrap();
        assert_eq!(rows[0].approver_label.as_deref(), Some("custodial"));
        let history = case_history_body(&enrich, "vc-elev-c1").await.unwrap();
        assert_eq!(history["decisions"][0]["approver_label"], "custodial");
        assert_eq!(history["decisions"][0]["no_human_signer"], false);
        // The write-back provenance.
        let summary = summary_text(&onto).await;
        assert!(summary.contains("approverLabel"), "{summary}");
        assert!(summary.contains("custodial"), "{summary}");
        assert!(!summary.contains("noHumanSigner"), "{summary}");
        // Not an agent-only sign-off.
        assert_eq!(agent_only_body(&enrich).await.unwrap()["total"], 0);

        // The human's own decision is labelled human, in the row and the graph.
        let record = decide_signed(&enrich, &onto, "vc-elev-h1", &service, &human, auth())
            .await
            .unwrap();
        assert_eq!(record.approver_label.as_deref(), Some("human"));
        let history = case_history_body(&enrich, "vc-elev-h1").await.unwrap();
        assert_eq!(history["decisions"][0]["approver_label"], "human");
    }

    #[tokio::test]
    async fn agent_only_signoff_is_refused_by_default_and_the_case_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (backup, service) = (Keys::generate(), Keys::generate());
        let refused = authority(&[], &[&backup], &[&service], AgentOnlyPolicy::refused());
        let before = summary_text(&onto).await;
        let err = decide_signed(&enrich, &onto, "vc-elev-a0", &service, &backup, refused)
            .await
            .unwrap_err();
        assert_eq!(
            (err.status, err.code),
            (StatusCode::FORBIDDEN, "decision_agent_only_signoff")
        );
        assert!(enrich.decisions_for("vc-elev-a0").await.unwrap().is_empty());
        assert_eq!(
            enrich.get("vc-elev-a0").await.unwrap().unwrap().status,
            "pending"
        );
        assert_eq!(summary_text(&onto).await, before);
    }

    #[tokio::test]
    async fn an_allowed_agent_only_signoff_is_marked_and_listed_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (backup, other_backup, service) =
            (Keys::generate(), Keys::generate(), Keys::generate());
        let dev = AgentOnlyPolicy::resolve(false, None, None).unwrap();
        let auth = || authority(&[], &[&backup, &other_backup], &[&service], dev);

        let first = decide_signed(&enrich, &onto, "vc-elev-a1", &service, &backup, auth())
            .await
            .unwrap();
        assert!(first.no_human_signer);
        assert_eq!(first.approver_label.as_deref(), Some("custodial"));
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let second = decide_signed(&enrich, &onto, "vc-elev-a2", &other_backup, &backup, auth())
            .await
            .unwrap();
        assert!(second.no_human_signer);

        // The stored row, the history and the audit record all say so.
        let rows = enrich.decisions_for("vc-elev-a1").await.unwrap();
        assert!(rows[0].no_human_signer);
        assert_eq!(
            rows[0].request_signer.as_deref(),
            Some(service.public_key().to_hex().as_str())
        );
        let history = case_history_body(&enrich, "vc-elev-a1").await.unwrap();
        assert_eq!(history["decisions"][0]["no_human_signer"], true);
        assert_eq!(
            serde_json::to_value(&first).unwrap()["no_human_signer"],
            true
        );
        // The write-back provenance says so.
        assert!(summary_text(&onto).await.contains("noHumanSigner"));

        // The review list: both, newest first, with what was written back.
        let list = agent_only_body(&enrich).await.unwrap();
        assert_eq!(list["total"], 2);
        let rows = list["decisions"].as_array().unwrap();
        assert_eq!(rows[0]["case_id"], "vc-elev-a2");
        assert_eq!(rows[1]["case_id"], "vc-elev-a1");
        assert_eq!(
            rows[1]["request_signer"],
            serde_json::json!(service.public_key().to_hex())
        );
        assert_eq!(
            rows[1]["approving_key"],
            serde_json::json!(backup.public_key().to_hex())
        );
        assert_eq!(rows[1]["writeback_committed"], true);
        let written: Vec<&str> = rows[1]["written_back"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["p"].as_str().unwrap())
            .collect();
        assert!(written.iter().any(|p| p.ends_with("#enrichmentDecision")));
        assert!(written.contains(&P_APPROVER_LABEL));
        assert!(written.contains(&P_NO_HUMAN_SIGNER));
    }

    /// Production policy: agent-only sign-off refused.
    fn production() -> AgentOnlyPolicy {
        AgentOnlyPolicy::resolve(true, None, None).unwrap()
    }

    /// Independent review, finding 1 (HIGH): the holder of a custodial key,
    /// with a power-user session or `X-Agent-Key`, (1) posts an unsigned
    /// decision for a new case id, which used to create a stub case with no
    /// `request_event_id`; (2) signs a 31402 for it with a fresh key; (3)
    /// approves it with the custodial key, supplying that 31402 in the body.
    /// It used to be attributed, written back and marked as having a human
    /// signer, in production. Every step runs through the same admission and
    /// decide core the routes use.
    #[tokio::test]
    async fn attack_custodial_key_approves_its_own_self_made_proposal_in_production() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (owner, backup, fresh) = (Keys::generate(), Keys::generate(), Keys::generate());
        let auth = || authority(&[&owner], &[&backup], &[], production());
        let case_id = "vc-elev-self-made";
        let before = summary_text(&onto).await;

        // 1. An unsigned decision on a case nobody proposed.
        let unsigned = BrokerDecisionRequest {
            outcome: "reject".into(),
            reasoning: Some("opening a case".into()),
            ..Default::default()
        };
        let stored = enrich.get(case_id).await.unwrap();
        if let Ok(admitted) = admit_decision(case_id, unsigned, stored.as_ref(), no_journal, auth())
        {
            let _ = decide_core(case_id, admitted, &enrich, &onto).await;
        }

        // 2. A proposal for it, signed with a fresh key.
        let self_made = request(&fresh, case_id);
        // 3. The custodial key approves it.
        let dec = decision(&backup, case_id, &self_made.id, "approve");
        let stored = enrich.get(case_id).await.unwrap();
        let attack = admit_decision(
            case_id,
            signed_body(&dec, Some(&self_made)),
            stored.as_ref(),
            no_journal,
            auth(),
        );
        if let Ok(admitted) = attack {
            let _ = decide_core(case_id, admitted, &enrich, &onto).await;
        }

        // Nothing attributed, nothing written back, no case opened.
        let rows = enrich.decisions_for(case_id).await.unwrap();
        assert!(
            rows.iter().all(|r| !r.attributed),
            "the self-made proposal was approved and attributed: {rows:?}"
        );
        assert_eq!(summary_text(&onto).await, before, "the attack wrote back");
        assert!(
            enrich.get(case_id).await.unwrap().is_none(),
            "an unsigned decision created a case"
        );
    }

    /// Neighbours of finding 1: what binds a signed decision to a case.
    #[tokio::test]
    async fn a_signed_decision_binds_only_to_the_request_the_intake_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human, fresh) = (Keys::generate(), Keys::generate(), Keys::generate());
        let roster = roster_of(&[&human]);
        let intake = request(&agent, CASE);
        let stored = stored_case(Some(&intake.id));

        // A body request that is not the stored one is refused, even when it
        // is well formed, names the case and the decision answers it.
        let other = request(&fresh, CASE);
        let dec = decision(&human, CASE, &other.id, "approve");
        let r = admit_decision(
            CASE,
            signed_body(&dec, Some(&other)),
            Some(&stored),
            no_journal,
            &roster,
        )
        .unwrap_err();
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_binding_mismatch")
        );

        // The stored request, supplied in the body or read from the journal
        // by the STORED id (not the decision's e tag), is accepted.
        let dec = decision(&human, CASE, &intake.id, "approve");
        assert!(admit_decision(
            CASE,
            signed_body(&dec, Some(&intake)),
            Some(&stored),
            no_journal,
            &roster
        )
        .is_ok());
        let looked_up = std::cell::RefCell::new(Vec::new());
        let journal = |id: &str| {
            looked_up.borrow_mut().push(id.to_string());
            (id == intake.id).then(|| intake.clone())
        };
        assert!(admit_decision(
            CASE,
            signed_body(&dec, None),
            Some(&stored),
            journal,
            &roster
        )
        .is_ok());
        assert_eq!(*looked_up.borrow(), vec![intake.id.clone()]);

        // An older row with no request id cannot be decided by signature,
        // even by a human approver with a real request: re-propose it.
        let older = stored_case(None);
        let r = admit_decision(
            CASE,
            signed_body(&dec, Some(&intake)),
            Some(&older),
            no_journal,
            &roster,
        )
        .unwrap_err();
        assert_eq!(
            (r.status, r.code),
            (StatusCode::CONFLICT, "decision_request_unbound")
        );
        // A malformed recorded id is no record.
        let mut junk = stored_case(None);
        junk.proposal_json["request_event_id"] = serde_json::json!("not-an-id");
        let r = admit_decision(
            CASE,
            signed_body(&dec, Some(&intake)),
            Some(&junk),
            no_journal,
            &roster,
        )
        .unwrap_err();
        assert_eq!(r.code, "decision_request_unbound");

        // An unsigned decision on an unknown case is refused and opens nothing.
        let before = summary_text(&onto).await;
        let unsigned = BrokerDecisionRequest {
            outcome: "approve".into(),
            ..Default::default()
        };
        let admitted =
            admit_decision("vc-elev-unknown", unsigned, None, no_journal, &roster).unwrap();
        let resp = decide_core("vc-elev-unknown", admitted, &enrich, &onto)
            .await
            .unwrap_err();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        assert!(enrich.get("vc-elev-unknown").await.unwrap().is_none());
        assert!(enrich
            .decisions_for("vc-elev-unknown")
            .await
            .unwrap()
            .is_empty());
        assert_eq!(summary_text(&onto).await, before);
        // On a stored case it is still recorded, as a recommendation.
        enrich.create_or_update(&stored).await.unwrap();
        let unsigned = BrokerDecisionRequest {
            outcome: "approve".into(),
            ..Default::default()
        };
        let admitted = admit_decision(CASE, unsigned, Some(&stored), no_journal, &roster).unwrap();
        let done = decide_core(CASE, admitted, &enrich, &onto).await.unwrap();
        assert!(!done.record.attributed && done.outcome.inserted && !done.is_new_case);
    }

    /// Neighbours of finding 1: the custodial guard through the decide core.
    #[tokio::test]
    async fn a_custodial_approval_of_a_non_human_proposal_is_agent_only_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (human, backup, third) = (Keys::generate(), Keys::generate(), Keys::generate());
        // Production: refused, nothing recorded, case stays open.
        let err = decide_signed(
            &enrich,
            &onto,
            "vc-elev-t1",
            &third,
            &backup,
            authority(&[&human], &[&backup], &[], production()),
        )
        .await
        .unwrap_err();
        assert_eq!(err.code, "decision_agent_only_signoff");
        assert!(enrich.decisions_for("vc-elev-t1").await.unwrap().is_empty());
        assert_eq!(
            enrich.get("vc-elev-t1").await.unwrap().unwrap().status,
            "pending"
        );
        // Development (agent-only allowed): admitted, marked, listed.
        let dev = AgentOnlyPolicy::resolve(false, None, None).unwrap();
        let record = decide_signed(
            &enrich,
            &onto,
            "vc-elev-t2",
            &third,
            &backup,
            authority(&[&human], &[&backup], &[], dev),
        )
        .await
        .unwrap();
        assert!(record.no_human_signer);
        assert_eq!(agent_only_body(&enrich).await.unwrap()["total"], 1);
    }

    /// Admit and decide one signed decision on the stored `CASE`.
    async fn decide_on_case(
        enrich: &SqliteEnrichmentRepository,
        onto: &OxigraphOntologyRepository,
        dec: &NostrEvent,
        req: &NostrEvent,
        roster: &ApproverRoster,
    ) -> Result<Decided, u16> {
        let stored = enrich.get(CASE).await.unwrap();
        let admitted = admit_decision(
            CASE,
            signed_body(dec, Some(req)),
            stored.as_ref(),
            no_journal,
            roster,
        )
        .map_err(|r| r.status.as_u16())?;
        decide_core(CASE, admitted, enrich, onto)
            .await
            .map_err(|resp| resp.status().as_u16())
    }

    /// A supersession is judged against the expiry held in the case's stored
    /// row: an approval in time followed by a second signer's approval after
    /// `stale_after` is refused, and so is any but a rejection when the row's
    /// expiry cannot be read.
    #[test]
    fn a_late_supersession_is_refused_by_the_expiry_in_the_stored_case() {
        use crate::services::signed_decision::DecisionChannel;
        let case_id = format!("{}{}", vault_core::apply::VAULT_CASE_PREFIX, "a".repeat(64));
        let (agent, human) = (Keys::generate(), Keys::generate());
        let roster = roster_of(&[&human]);
        let now = nostr_sdk::Timestamp::now().as_u64();
        let target = "b".repeat(64);
        let chain = [
            crate::adapters::sqlite_enrichment_repository::StoredSupersession {
                superseding_event_id: target.clone(),
                case_id: case_id.clone(),
                superseded_event_id: "c".repeat(64),
                superseded_outcome: "approve".into(),
                superseded_signer: None,
                signer: human.public_key().to_hex(),
                approver_label: None,
                action: "approve".into(),
                reasoning: None,
                signed_at_s: now as i64 - 100,
                recorded_at_ms: 0,
                authority: "original-signer".into(),
                effect: crate::adapters::sqlite_enrichment_repository::SupersessionEffect::Recorded,
                case_status: String::new(),
            },
        ];
        let sup = |action: &str| {
            let ev = nostr_sdk::EventBuilder::new(
                nostr_sdk::Kind::Custom(31403),
                serde_json::json!({ "action": action, "reasoning": "second review" }).to_string(),
            )
            .tags([
                nostr_sdk::Tag::parse(["d", &case_id]).unwrap(),
                nostr_sdk::Tag::parse(["e", &target, "", "supersedes"]).unwrap(),
            ])
            .sign_with_keys(&human)
            .unwrap();
            serde_json::from_value::<NostrEvent>(serde_json::to_value(ev).unwrap()).unwrap()
        };
        let authority = DecisionAuthority {
            roster: roster.clone(),
            agent_keys: [agent.public_key().to_hex()].into(),
            policy: signed_decision::AgentOnlyPolicy::refused(),
            now_s: now,
        };
        let admit = |mut proposal: serde_json::Value, action: &str| {
            proposal["iri"] = serde_json::json!("urn:ngm:class:golden");
            let mut stored = stored_case(None);
            stored.case_id = case_id.clone();
            stored.proposal_json = serde_json::json!({ "proposal": proposal });
            admit_supersession(
                &case_id,
                &sup(action),
                Some(&stored),
                &[],
                &chain,
                &authority,
                DecisionChannel::ForumRelay,
            )
            .map(|_| ())
            .map_err(|r| r.code)
        };
        let late = Err("decision_proposal_expired");
        assert_eq!(
            admit(serde_json::json!({ "stale_after": now - 10 }), "approve"),
            late
        );
        assert_eq!(
            admit(serde_json::json!({ "stale_after": now - 10 }), "reject"),
            Ok(())
        );
        assert_eq!(
            admit(serde_json::json!({ "stale_after": now + 600 }), "approve"),
            Ok(())
        );
        assert_eq!(
            admit(serde_json::json!({ "stale_after": "soon" }), "approve"),
            late
        );
        // A proposal that declares none never expires.
        assert_eq!(admit(serde_json::json!({}), "approve"), Ok(()));
    }

    /// Independent review, finding 3 (MEDIUM): a second, distinct signed
    /// decision on a case that is no longer pending used to be recorded, move
    /// the case back to `approved` and write back again; an `applying` case
    /// (its application already claimed, an ontology pull request being
    /// opened) became claimable a second time, so a second pull request was
    /// possible.
    #[tokio::test]
    async fn attack_a_second_signed_decision_reopens_a_claimed_case() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human, other_human) = (Keys::generate(), Keys::generate(), Keys::generate());
        let roster = roster_of(&[&human, &other_human]);
        let req = request(&agent, CASE);
        enrich
            .create_or_update(&stored_case(Some(&req.id)))
            .await
            .unwrap();

        let first = decision(&human, CASE, &req.id, "approve");
        let done = decide_on_case(&enrich, &onto, &first, &req, &roster)
            .await
            .unwrap();
        assert!(done.outcome.inserted && done.outcome.writeback_committed);
        // The application is claimed once (the pull request is being opened).
        assert!(enrich.claim_application(CASE).await.unwrap());
        let after_first = summary_text(&onto).await;

        // A second, distinct signed approval of the same request.
        let second = decision(&other_human, CASE, &req.id, "approve");
        let refused = decide_on_case(&enrich, &onto, &second, &req, &roster).await;
        assert_eq!(refused.err(), Some(409), "a second decision was applied");
        assert_eq!(enrich.decisions_for(CASE).await.unwrap().len(), 1);
        assert_eq!(enrich.get(CASE).await.unwrap().unwrap().status, "applying");
        assert_eq!(summary_text(&onto).await, after_first, "written back twice");
        assert!(
            !enrich.claim_application(CASE).await.unwrap(),
            "the application could be claimed a second time: a second pull request"
        );
    }

    /// ADR-2006: `amend` and `delegate` are accepted verbs whose meaning the
    /// owner has not decided. Until then neither may act as an approval: the
    /// case closes as `reviewed`, nothing is written back and no application
    /// can be claimed.
    #[tokio::test]
    async fn amend_and_delegate_close_the_case_and_apply_nothing() {
        for verb in ["amend", "delegate"] {
            let dir = tempfile::tempdir().unwrap();
            let (onto, enrich) = repos(dir.path()).await;
            let (agent, human) = (Keys::generate(), Keys::generate());
            let req = request(&agent, CASE);
            enrich
                .create_or_update(&stored_case(Some(&req.id)))
                .await
                .unwrap();
            let before = summary_text(&onto).await;
            let dec = decision(&human, CASE, &req.id, verb);
            let done = decide_on_case(&enrich, &onto, &dec, &req, &roster_of(&[&human]))
                .await
                .unwrap();
            assert!(done.outcome.inserted, "{verb} is recorded");
            assert!(!done.outcome.writeback_committed, "{verb} was written back");
            let after = summary_text(&onto).await;
            assert_eq!(after, before, "{verb} wrote to the graph");
            assert_eq!(enrich.get(CASE).await.unwrap().unwrap().status, "reviewed");
            assert!(
                !enrich.claim_application(CASE).await.unwrap(),
                "{verb} could be claimed for application"
            );
        }
    }

    /// Neighbours of finding 3: a rejected or expired case is not reopened, a
    /// decision dated before its request is stale, a replay stays a no-op, and
    /// an ingest write-back cannot move a closed case either.
    #[tokio::test]
    async fn closed_cases_stay_closed_and_stale_decisions_are_refused() {
        use nostr_sdk::prelude::{EventBuilder, Kind, Tag, Timestamp};
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let (agent, human, other) = (Keys::generate(), Keys::generate(), Keys::generate());
        let roster = roster_of(&[&human, &other]);
        let req = request(&agent, CASE);
        enrich
            .create_or_update(&stored_case(Some(&req.id)))
            .await
            .unwrap();

        // Rejected, then a different human approves: refused.
        let reject = decision(&human, CASE, &req.id, "reject");
        let done = decide_on_case(&enrich, &onto, &reject, &req, &roster)
            .await
            .unwrap();
        assert!(done.outcome.inserted);
        let before = summary_text(&onto).await;
        let approve = decision(&other, CASE, &req.id, "approve");
        assert_eq!(
            decide_on_case(&enrich, &onto, &approve, &req, &roster)
                .await
                .err(),
            Some(409)
        );
        assert_eq!(enrich.get(CASE).await.unwrap().unwrap().status, "rejected");
        assert_eq!(summary_text(&onto).await, before);
        // The same signed rejection again is still a replay, not a refusal.
        let again = decide_on_case(&enrich, &onto, &reject, &req, &roster)
            .await
            .unwrap();
        assert!(!again.outcome.inserted);

        // An expired case: refused.
        let mut expired = stored_case(Some(&req.id));
        expired.status = "expired".into();
        enrich.create_or_update(&expired).await.unwrap();
        let late = decision(&other, CASE, &req.id, "approve");
        assert_eq!(
            decide_on_case(&enrich, &onto, &late, &req, &roster)
                .await
                .err(),
            Some(409)
        );

        // A decision dated before the request it answers: stale.
        enrich
            .create_or_update(&stored_case(Some(&req.id)))
            .await
            .unwrap();
        let tags = vec![
            Tag::parse(["d", CASE]).unwrap(),
            Tag::parse(["e", req.id.as_str()]).unwrap(),
        ];
        let backdated = EventBuilder::new(
            Kind::Custom(31403),
            r#"{"action":"approve","reasoning":"Checked the cited sources; it holds."}"#,
        )
        .tags(tags)
        .custom_created_at(Timestamp::from(req.created_at - 60))
        .sign_with_keys(&other)
        .unwrap();
        let backdated: NostrEvent =
            serde_json::from_str(&nostr_sdk::prelude::JsonUtil::as_json(&backdated)).unwrap();
        let stored = enrich.get(CASE).await.unwrap();
        let r = admit_decision(
            CASE,
            signed_body(&backdated, Some(&req)),
            stored.as_ref(),
            no_journal,
            &roster,
        )
        .unwrap_err();
        assert_eq!((r.status, r.code), (StatusCode::CONFLICT, "decision_stale"));

        // An ingest write-back on a closed case is refused too.
        let mut approved = stored_case(Some(&req.id));
        approved.status = "applying".into();
        enrich.create_or_update(&approved).await.unwrap();
        let admin = AdmittedDecision::administrative(
            BrokerDecisionRequest {
                outcome: "approve".into(),
                ..Default::default()
            },
            Some("a".repeat(64)),
        );
        let resp = decide_core(CASE, admin, &enrich, &onto).await.unwrap_err();
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        assert_eq!(enrich.get(CASE).await.unwrap().unwrap().status, "applying");
    }

    /// A finished decision is logged whole at debug, without what the person wrote.
    #[test]
    fn a_printed_decision_does_not_have_its_reasoning() {
        let body = BrokerDecisionRequest {
            outcome: "approve".into(),
            reasoning: Some("Fits what Qzsecret says.".into()),
            ..Default::default()
        };
        let record = record_decision(CASE, &body).unwrap();
        assert_eq!(
            record.reasoning.as_deref(),
            Some("Fits what Qzsecret says.")
        );
        for shown in [format!("{record:?}"), format!("{record:#?}")] {
            assert!(!shown.contains("Qzsecret"), "{shown}");
            assert!(shown.contains("24 characters"), "{shown}");
            for kept in [CASE, "approve", record.activity_urn.as_str()] {
                assert!(shown.contains(kept), "{kept} not in {shown}");
            }
        }
    }

    #[tokio::test]
    async fn an_unsigned_approval_is_recorded_unattributed_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (onto, enrich) = repos(dir.path()).await;
        let stored = stored_case(None);
        enrich.create_or_update(&stored).await.unwrap();
        let body = BrokerDecisionRequest {
            outcome: "approve".into(),
            broker_pubkey: Some("a".repeat(64)),
            reasoning: Some("looks right".into()),
            ..Default::default()
        };
        let admitted = admit_decision(
            CASE,
            body,
            Some(&stored),
            no_journal,
            &ApproverRoster::default(),
        )
        .unwrap();
        let record = record_decision(CASE, &admitted.body).unwrap();
        let before = summary_text(&onto).await;
        let outcome = commit_decision(&enrich, &onto, &record, None)
            .await
            .unwrap();
        assert_eq!(
            outcome,
            CommitOutcome {
                inserted: true,
                writeback_committed: false
            }
        );
        let rows = enrich.decisions_for(CASE).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].attributed && !rows[0].writeback_committed);
        assert_eq!(rows[0].broker_pubkey, None);
        assert_eq!(rows[0].decision_event_id, None);
        assert_eq!(summary_text(&onto).await, before);
        // A recommendation, not a decision: the case stays open, so a human
        // can still decide it with a signature (the headset's path, which
        // holds no signer, depends on this).
        assert_eq!(enrich.get(CASE).await.unwrap().unwrap().status, "pending");
    }
}

#[cfg(test)]
mod agent_key_tests {
    use crate::utils::agent_key::check_agent_key;

    /// Comparison contract this call site relies on: equal keys authorise; a
    /// same-length key differing in any byte (first, middle or last) does not;
    /// a key of any other length does not, including a strict prefix or
    /// extension of the configured key and the empty string.
    #[test]
    fn comparison_equal_unequal_and_length_mismatch() {
        let key = "k3y-0123456789";
        assert!(check_agent_key(Some(key), Some(key)));
        for wrong in ["X3y-0123456789", "k3y-01234X6789", "k3y-012345678X"] {
            assert_eq!(wrong.len(), key.len());
            assert!(!check_agent_key(Some(key), Some(wrong)));
        }
        for wrong in [
            "",
            "k",
            "k3y-012345678",
            "k3y-01234567890",
            "k3y-0123456789k3y",
        ] {
            assert_ne!(wrong.len(), key.len());
            assert!(!check_agent_key(Some(key), Some(wrong)));
        }
    }

    #[test]
    fn unset_or_empty_key_fails_closed() {
        // ADR-2093: previously substituted "changeme-agent-key", so an
        // unconfigured deployment accepted a publicly-known literal on the
        // governed enrichment-decision route.
        assert!(!check_agent_key(None, Some("changeme-agent-key")));
        assert!(!check_agent_key(None, None));
        assert!(!check_agent_key(Some(""), Some("")));
    }

    #[test]
    fn only_exact_match_authorises() {
        assert!(check_agent_key(Some("real-key"), Some("real-key")));
        assert!(!check_agent_key(Some("real-key"), None));
        assert!(!check_agent_key(Some("real-key"), Some("real-ke")));
        assert!(!check_agent_key(Some("real-key"), Some("REAL-KEY")));
    }
}
