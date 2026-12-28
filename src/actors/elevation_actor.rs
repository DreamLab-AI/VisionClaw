//! ElevationActor — the flagship ACSP agentic actor (ADR-110).
//!
//! Closes the knowledge-elevation loop: the formal ontology's *frontier* —
//! classes referenced by axioms but never authored as pages (`owl_class`
//! stubs) — is a ready-made work queue. The actor selects the most-referenced
//! frontier concepts, drafts a canonical Class page for each, and opens a
//! `knowledge_enrichment` broker case on the forum governance page with a
//! custom control surface carrying everything a human needs to judge:
//! proposed canonical name, slug, inferred domain, draft definition and the
//! referencing classes. An `approve` decision (kind 31403) commits the draft
//! to the corpus repo as a PR via [`GitHubPRService`]; `reject` skips the
//! candidate for the session.
//!
//! Boot is env-gated. Per ADR-130 Decision 2 (REC-2), the gate now defaults ON
//! in dev/staging and stays opt-in in production: `ELEVATION_ACTOR_ENABLED`
//! defaults to `true` unless `APP_ENV`/`NODE_ENV` is `production`, and an
//! explicit `ELEVATION_ACTOR_ENABLED=0`/`=1` always wins. The actor still
//! additionally requires `FORUM_RELAY_URL` + a panel secret to publish and sign
//! ACSP events, so a dev box without a relay configured stays dormant even with
//! the gate open. The ACSP panel identity must be registered in the relay's
//! `agent_registry` (the pubkey is logged at startup for the admin).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use actix::prelude::*;
use log::{error, info, warn};
use serde_json::json;

use crate::actors::case_application::{self, Claimed, PointOfUse};
use crate::actors::elevation_sight::{
    Everybody, Look, StoredGraph, Unseen, DEFAULT_DOMAIN, EVERYBODY, NOT_NOW, SEEN_BY,
};
use crate::actors::elevation_voice::{
    harvest_mentions, parse_elevation_intent, ConceptIndex, VoiceDemandLedger,
};
use crate::actors::pull_request_poll::PullRequestPoll;
use crate::adapters::sqlite_enrichment_repository::lifecycle::{
    self as case_lifecycle, generation_of,
};
use crate::adapters::sqlite_enrichment_repository::{
    CaseState, EnrichmentProposal as StoredProposal, EnrichmentStoreError,
    SqliteEnrichmentRepository, StoredDecision, UnsignedDecision,
};
use crate::adapters::WhelkInferenceEngine;
use crate::handlers::enrichment_proposals_handler::DecisionAuthority;
use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use crate::ports::ontology_repository::{AxiomType, OntologyRepository, OwlAxiom, OwlClass};
use crate::services::acsp::client::RequestPublication;
use crate::services::acsp::events::{
    ActionDef, ActionStyle, FieldDef, FieldType, LayoutHint, PanelDefinition, PanelSchema,
    ELEVATION_RISK_TIER,
};
use crate::services::acsp::forum_confirmation::ForumReader;
use crate::services::acsp::{
    build_action_request, build_case_status_update, build_panel_definition, build_panel_state,
    AcspClient, ActionPriority, ActionRequest, CaseCategory, CaseDecision, CaseSpec, SubjectKind,
};
use crate::services::github_pr_service::{GitHubPRService, PrError, PrOwner};
use crate::services::kpi_compute::SYSTEM_WHELK_GATE;
use crate::services::signed_decision::{draft_digest, DRAFT_DIGEST_FIELD};
use crate::services::speech_service::SpeechService;
use crate::services::voice_authority::{authorise, VoiceAction};
use crate::types::ontology_tools::AgentContext;
use crate::types::speech::{SpeechOptions, Transcript};

/// NIP-33 panel id (the `d` tag) for the elevation control surface.
const PANEL_ID: &str = "vc-elevation";
/// Case-id namespace; the decision subscription filters on this prefix.
const CASE_PREFIX: &str = "vc-elev-";
/// How many broker cases may be open at once.
const MAX_OPEN_CASES: usize = 5;
/// Candidate scan cadence.
const CYCLE_INTERVAL: Duration = Duration::from_secs(600);
/// GOV-2 merge-poll cadence: how often opened elevation PRs are checked for a
/// terminal git state (merged → `concept_elevated`, closed → abandoned).
const PR_POLL_INTERVAL: Duration = Duration::from_secs(120);
/// How this panel's pull requests are followed, and what a receipt says of them.
const PR_POLL: PullRequestPoll = PullRequestPoll {
    name: "Elevation",
    panel_id: PANEL_ID,
    case_prefix: CASE_PREFIX,
    merged: "concept_elevated",
    abandoned: "elevation_abandoned",
};
/// FR4.5 (EXP-AC-004): how long an opened case may sit awaiting a human before
/// boot reconciliation times it out with a receipt. 14 days, the same TTL
/// `decision_elevation_actor.rs` uses — one panel should not age a case out on a
/// different clock from its sibling.
const OPEN_CASE_TTL: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// Kind-31404 status published when reconciliation times a stale case out.
const EXPIRED_STATUS: &str = "elevation_expired";

#[derive(Message)]
#[rtype(result = "()")]
struct RunCycle;

#[derive(Message)]
#[rtype(result = "()")]
struct Decision(CaseDecision);

/// Poll tracked elevation PRs for a terminal git state (GOV-2).
#[derive(Message)]
#[rtype(result = "()")]
struct PollPrs;

/// Boot: time out stale pending cases, fail interrupted applications, list
/// unbound cases, prune the journal; then drive and refill.
#[derive(Message)]
#[rtype(result = "()")]
struct Reconcile;

/// Apply every `approved` case of this panel found in the store:
/// whichever way its decision arrived.
#[derive(Message)]
#[rtype(result = "()")]
struct Drive;

/// How often the actor looks for approved cases even when no approval was
/// announced in this process (a safety net; the approval bell is the fast
/// path).
const DRIVE_INTERVAL: Duration = Duration::from_secs(60);

/// One transcription line from the local Whisper STT stream.
#[derive(Message)]
#[rtype(result = "()")]
struct VoiceTranscript(Transcript);

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingCase {
    label: String,
    file_path: String,
    draft: String,
    /// The id of the signed kind-31402 that opened the case, stamped once
    /// after it was published (the row is inserted first, independent review
    /// 3, finding 5); an approval citing this request applies exactly this
    /// draft. `None` until stamped, and for a row written before requests
    /// were recorded: nothing can be applied.
    request_event_id: Option<String>,
}

/// The base case id of a frontier label: `vc-elev-<slug>`, the id its first
/// proposal uses.
pub fn base_case_id(label: &str) -> String {
    format!("{CASE_PREFIX}{}", slugify(&canonical_name(label)))
}

/// The case id of the `generation`-th proposal of `label`. The first keeps
/// the base id (`vc-elev-<slug>`, as every case before 2026-12-21 had); a
/// later, deliberate re-proposal gets `vc-elev-<slug>--<n>`. A slug never
/// contains `--` (slugify collapses separators), so the two never collide.
/// A closed case is never reopened in place: a new id is a new case on both
/// sides; the old one stays closed with its history.
pub fn case_id_for(label: &str, generation: u32) -> String {
    case_lifecycle::case_id_for_generation(&base_case_id(label), generation)
}

/// What a deliberate (voice-commanded) proposal of a label may do, given the
/// stored cases: the state machine's re-proposal rule
/// ([`case_lifecycle::next_generation`]). `Ok(generation)` to open,
/// `Err((case_id, status))` naming the case that blocks it.
fn next_generation(label: &str, stored: &[StoredProposal]) -> Result<u32, (String, String)> {
    case_lifecycle::next_generation(&base_case_id(label), stored)
}

/// The base case ids every stored case of this panel was opened under, in
/// any status. The cycle never proposes one of them again; only a
/// deliberate re-proposal does. A case that ended because its request may not
/// be sent again was answered by nobody, so it does not count, nor does one
/// whose text is not published ([`case_lifecycle::is_to_propose_anew`]).
fn proposed_bases(stored: &[StoredProposal]) -> HashSet<String> {
    stored
        .iter()
        .filter(|p| p.case_id.starts_with(CASE_PREFIX))
        .filter(|p| !ended_unsent(p) && !case_lifecycle::is_to_propose_anew(p))
        .map(|p| generation_of(&p.case_id).0.to_string())
        .collect()
}

/// What the cycle must not propose: [`proposed_bases`], and the subject of
/// every row whose body cannot be read. Such a row is left out of `stored`, yet
/// its id is taken, so proposing its subject would only spend a place in the
/// budget on a case the store refuses to open.
async fn bases_to_skip(
    repo: &SqliteEnrichmentRepository,
    stored: &[StoredProposal],
) -> HashSet<String> {
    let mut skip = proposed_bases(stored);
    match repo.unreadable_cases_with_prefix(CASE_PREFIX).await {
        Ok(rows) => skip.extend(
            rows.iter()
                .map(|(case_id, _)| generation_of(case_id).0.to_string()),
        ),
        Err(e) => warn!("[Elevation] the unreadable cases could not be listed: {e}"),
    }
    skip
}

/// Whether a case ended unconfirmed while its request was not to be sent again.
fn ended_unsent(p: &StoredProposal) -> bool {
    let last = &p.proposal_json[case_lifecycle::REQUEST_UNCONFIRMED]["reason"];
    p.status == CaseState::PublishFailed.as_str()
        && last
            .as_str()
            .is_some_and(|why| why.starts_with(NOT_SENT_AGAIN))
}

/// Why a request the relay may not have is only looked up there.
/// The lifecycle view and the case history show it, so it is the general phrase.
const NOT_SENT_AGAIN: &str = NOT_NOW;

/// The case that a new one for `label` takes the place of: the latest, if its
/// text is not published.
fn replaced<'a>(label: &str, stored: &'a [StoredProposal]) -> Option<&'a StoredProposal> {
    let base = base_case_id(label);
    let of = |p: &&StoredProposal| generation_of(&p.case_id).0 == base;
    let latest = stored
        .iter()
        .filter(of)
        .max_by_key(|p| generation_of(&p.case_id).1);
    latest.filter(|p| case_lifecycle::is_to_propose_anew(p))
}

/// Close the open cases from before the rule on what everybody may see, before
/// anybody signs them: what a person signs is the text that is published. The
/// cycle proposes their classes anew. The forum is told of those it has.
async fn close_older(
    repo: &SqliteEnrichmentRepository,
    acsp: &AcspClient,
    look: &dyn Look,
) -> Result<usize, String> {
    let rows = repo.cases_with_prefix(CASE_PREFIX).await;
    let rows = rows.map_err(|e| format!("cases of {CASE_PREFIX} unreadable: {e}"))?;
    let older = rows.iter().filter(|p| {
        case_lifecycle::counts_against_budget(p) && p.proposal_json[SEEN_BY] != EVERYBODY
    });
    let mut closed = 0;
    for case in older {
        let moved = repo.close_to_propose_anew(&case.case_id, NOT_NOW).await;
        if moved.map_err(|e| format!("{} not closed: {e}", case.case_id))? {
            closed += 1;
            let why = "a new case takes its place; a decision on this one is not carried out";
            send_receipt(acsp, Some(look), case, why).await;
        }
    }
    Ok(closed)
}

/// The store part of boot reconciliation. True when it succeeded: only then
/// does the relay intake start, and may anything be applied.
async fn reconcile_store(
    repo: &SqliteEnrichmentRepository,
    acsp: Option<&AcspClient>,
    look: &dyn Look,
    now_s: i64,
) -> bool {
    let rows = match repo.cases_with_prefix(CASE_PREFIX).await {
        Ok(rows) => rows,
        Err(e) => {
            warn!("[Elevation] boot reconciliation read failed: {e}");
            return false;
        }
    };
    let open = rows
        .iter()
        .filter(|p| p.status == CaseState::Pending.as_str())
        .count();
    // The same expiry rule every cycle runs.
    let expired = match acsp {
        Some(acsp) => match maintain_pending(repo, acsp, now_s, None).await {
            Ok((n, _)) => n,
            Err(e) => {
                warn!("[Elevation] boot expiry failed: {e}");
                0
            }
        },
        None => 0,
    };
    let boot = match case_application::reconcile_at_boot(repo, CASE_PREFIX).await {
        Ok(b) => b,
        Err(e) => {
            warn!("[Elevation] boot reconciliation failed: {e}");
            return false;
        }
    };
    let Some(acsp) = acsp else {
        warn!("[Elevation] boot: no relay client (the panel key could not be loaded), so no case can be confirmed or recorded");
        return false;
    };
    // Before the relay intake starts and anything is applied.
    match close_older(repo, acsp, look).await {
        Ok(0) => {}
        Ok(n) => info!("[Elevation] boot: {n} older open case(s) closed, to be proposed anew"),
        Err(e) => {
            warn!("[Elevation] boot: {e}");
            return false;
        }
    }
    acsp.prune_request_journal(repo).await;
    info!(
        "[Elevation] boot reconciliation: {open} case(s) pending, {expired} timed out, \
         {} legacy row(s) moved, {} interrupted application(s) failed, {} unbound",
        boot.legacy.len(),
        boot.interrupted,
        boot.unbound.len()
    );
    true
}

/// Open cases: pending and bound to a request, confirmed by the relay or
/// not. They count against [`MAX_OPEN_CASES`], so the budget bounds the
/// cases the forum can see (an earlier version had
/// left unconfirmed ones out, and a slow relay was sent about 30 cases an
/// hour); the re-check bound limits how long an unconfirmed one holds its
/// slot. An unbound legacy row does not count.
fn answerable_open(stored: &[StoredProposal]) -> usize {
    stored
        .iter()
        .filter(|p| p.case_id.starts_with(CASE_PREFIX))
        .filter(|p| case_lifecycle::counts_against_budget(p))
        .count()
}

/// When an elevation case was opened: its row's creation stamp.
fn opened_at(p: &StoredProposal) -> i64 {
    p.created_at
}

/// The cycle's upkeep of pending cases, also run at boot for expiry:
/// expire the stale ones by the one rule
/// ([`case_application::expire_stale_pending`]) and publish their receipts,
/// then ask the relay again about every unconfirmed request
/// ([`case_application::recheck_unconfirmed`]). `Err` when the store could
/// not be read.
///
/// Nothing is sent to the relay that it may not have yet and that not
/// everybody may see, by a look directly before (`look`): the receipt is left
/// out, and the request is only looked up. Where nothing can be judged the
/// relay is not asked again, and without `look` never.
async fn maintain_pending(
    repo: &SqliteEnrichmentRepository,
    acsp: &AcspClient,
    now_s: i64,
    look: Option<&dyn Look>,
) -> Result<(usize, case_application::RecheckReport), String> {
    let rows = repo.cases_with_prefix(CASE_PREFIX).await;
    let rows = rows.map_err(|e| format!("cases of {CASE_PREFIX} unreadable: {e}"))?;
    let ttl_s = OPEN_CASE_TTL.as_secs() as i64;
    let expired =
        case_application::expire_stale_pending(repo, CASE_PREFIX, now_s, ttl_s, opened_at).await?;
    let unanswered = format!("unanswered for more than {} days", ttl_s / (24 * 60 * 60));
    for case in rows.iter().filter(|p| expired.contains(&p.case_id)) {
        send_receipt(acsp, look, case, &unanswered).await;
    }
    let Some(look) = look else {
        return Ok((expired.len(), Default::default()));
    };
    let unconfirmed: Vec<&StoredProposal> = rows
        .iter()
        .filter(|p| !expired.contains(&p.case_id))
        .filter(|p| case_lifecycle::unconfirmed_marker_of(p).is_some())
        .collect();
    if unconfirmed.is_empty() {
        return Ok((expired.len(), Default::default()));
    }
    // Asking counts towards the bound that closes a case, and a request is
    // sent again only when it can be judged.
    if let Err(e) = look.look().await {
        warn!("[Elevation] unconfirmed requests not asked about: {e}");
        return Ok((expired.len(), Default::default()));
    }
    let unconfirmed = &unconfirmed;
    let report = case_application::recheck_unconfirmed(repo, CASE_PREFIX, |id| async move {
        let of =
            |p: &&&StoredProposal| case_lifecycle::recorded_request_id(p).as_ref() == Some(&id);
        let may_send = match (unconfirmed.iter().find(of), look.look().await) {
            (Some(case), Ok(sight)) => sight.may_send(case),
            _ => false,
        };
        if may_send {
            acsp.recheck_request(&id).await
        } else {
            acsp.look_up_request(&id, NOT_SENT_AGAIN.into()).await
        }
    })
    .await?;
    // A case closed at the unconfirmed bound may be on the forum (the relay
    // may hold the request): the same receipt an expired case gets, best
    // effort. When the relay cannot be reached
    // the forum shows the case open and VisionClaw refuses a decision on it.
    for case in rows.iter().filter(|p| report.at_bound.contains(&p.case_id)) {
        let why = "its request was never confirmed by the relay; VisionClaw closed the case and will not act on a decision";
        send_receipt(acsp, Some(look), case, why).await;
    }
    Ok((expired.len(), report))
}

/// Tell the forum that `case` is closed, if it has the case, or the case is for
/// everybody.
async fn send_receipt(
    acsp: &AcspClient,
    look: Option<&dyn Look>,
    case: &StoredProposal,
    why: &str,
) {
    let has_it = case_lifecycle::recorded_request_id(case).is_some()
        && case_lifecycle::unconfirmed_marker_of(case).is_none();
    if !has_it {
        let Some(look) = look else { return };
        let (Ok(sight), Some(body)) = (look.look().await, recovered_case_body(case)) else {
            return;
        };
        let judged = sight.judge(&body.label, case.source_iri.as_deref(), &body.draft);
        if judged.is_err() {
            return;
        }
    }
    let case_id = &case.case_id;
    let receipt = build_case_status_update(PANEL_ID, case_id, EXPIRED_STATUS, why);
    if let Err(e) = acsp.publish(&receipt).await {
        warn!("[Elevation] receipt for {case_id} not published: {e}");
    }
}

pub struct ElevationActor {
    kg_repo: Arc<dyn KnowledgeGraphRepository>,
    /// Durable projection of the actor's working set. Opened cases are persisted
    /// here as `state=pending` at case-open so `/api/broker/inbox` shows a
    /// pending proposal BEFORE any decision (previously the inbox was empty until
    /// the decide-time stub), and the Decision handler reconciles the row so the
    /// REST and actor views agree. The in-memory `pending` map stays the working
    /// set; this store is the durable projection (ADR-130 Decision 2 / gap-close).
    enrichment_repo: Arc<SqliteEnrichmentRepository>,
    /// GOV-7 (ADR-130): the base ontology source for the EL++ consistency gate.
    /// On `approve`, base-ontology ∪ draft is checked for consistency BEFORE the
    /// PR is opened. `None` means the gate is UNAVAILABLE for this profile — and
    /// canon (no advisory write path) requires the gate to then FAIL CLOSED:
    /// approvals are blocked, not waved through. The whelk reasoner itself is
    /// stateless ([`WhelkInferenceEngine::check_axiom_set`]); only this base
    /// source is threaded state.
    consistency_base: Option<Arc<dyn OntologyRepository>>,
    acsp: Option<Arc<AcspClient>>,
    /// Local PocketTts TTS / Whisper STT bridge: transcripts guide candidate
    /// selection; the actor speaks confirmations back into the session.
    speech: Option<Arc<SpeechService>>,
    panel_secret: String,
    forum_relay_url: String,
    /// Base case ids whose opening is in flight in this process: a second
    /// proposal of the same label waits.
    /// The store's insert-first open refuses a duplicate id on its own; this
    /// stops the second attempt before it reads anything.
    opening: HashSet<String>,
    /// Answerable open cases at the last store read (panel state only).
    open_cases: usize,
    /// Cases with an open pull request at the last store read (panel state).
    awaiting_merge: usize,
    /// A drive is running; another request runs once it finishes.
    driving: bool,
    drive_again: bool,
    /// Approved cases that wait ([`ApplyOutcome::Waits`]), and when they were
    /// last looked at.
    waiting: HashMap<String, std::time::Instant>,
    /// A merge poll is running; a poll that comes due meanwhile is skipped
    /// (overlapping polls re-read the same case
    /// in the same second, and the forum refuses the second identical NIP-98
    /// token as a replay).
    polling: bool,
    /// No drive until boot reconciliation has finished (independent review
    /// 4, M1).
    gate: case_application::DriveGate,
    /// Conversational demand (decaying) — the PRIMARY elevation signal.
    voice: VoiceDemandLedger,
    /// Concept lookup over the latest graph snapshot's elevatable labels.
    concept_index: Arc<ConceptIndex>,
    elevated_count: u32,
    rejected_count: u32,
    voice_case_count: u32,
    last_pr_url: Option<String>,
}

/// Is this a production deployment? The one determination
/// ([`crate::config::security_profile::determine_production`]): a production
/// artefact, a declared `VISIONCLAW_SECURITY_PROFILE`, or `APP_ENV`/`NODE_ENV`
/// set to `production`.
fn is_production_env() -> bool {
    crate::handlers::enrichment_proposals_handler::is_production_profile()
}

impl ElevationActor {
    pub fn new(
        kg_repo: Arc<dyn KnowledgeGraphRepository>,
        enrichment_repo: Arc<SqliteEnrichmentRepository>,
        speech: Option<Arc<SpeechService>>,
        consistency_base: Option<Arc<dyn OntologyRepository>>,
    ) -> Option<Self> {
        // REC-2 / ADR-130 Decision 2: the case queue only carries real cases if
        // this consumer runs, so default the gate ON in dev/staging while
        // keeping production opt-in. An explicit env value always wins.
        let enabled = match std::env::var("ELEVATION_ACTOR_ENABLED") {
            Ok(v) => v == "1" || v.eq_ignore_ascii_case("true"),
            Err(_) => !is_production_env(),
        };
        if !enabled {
            return None;
        }
        let forum_relay_url = std::env::var("FORUM_RELAY_URL").ok()?;
        let panel_secret = match crate::services::acsp::key_file::load_panel_secret() {
            Ok(Some(s)) => s.into_secret_hex(),
            Ok(None) => return None,
            Err(e) => {
                error!("[Elevation] panel signing key unusable, actor disabled: {e}");
                return None;
            }
        };
        Some(Self {
            kg_repo,
            enrichment_repo,
            consistency_base,
            acsp: None,
            speech,
            panel_secret,
            forum_relay_url,
            opening: HashSet::new(),
            open_cases: 0,
            awaiting_merge: 0,
            driving: false,
            drive_again: false,
            waiting: HashMap::new(),
            polling: false,
            gate: case_application::DriveGate::default(),
            voice: VoiceDemandLedger::new(),
            concept_index: Arc::new(ConceptIndex::build(std::iter::empty())),
            elevated_count: 0,
            rejected_count: 0,
            voice_case_count: 0,
            last_pr_url: None,
        })
    }

    /// Speak a short confirmation to the user who asked, `listener`, via local
    /// PocketTts TTS. Fire-and-forget: voice feedback must never block case
    /// handling.
    fn speak(&self, text: String, listener: &str) {
        if let Some(speech) = self.speech.clone() {
            let listener = listener.to_string();
            tokio::spawn(async move {
                if let Err(e) = speech
                    .text_to_speech(text, SpeechOptions::default(), &listener)
                    .await
                {
                    warn!("[Elevation] TTS confirmation failed: {e}");
                }
            });
        }
    }

    fn panel_definition() -> PanelDefinition {
        PanelDefinition {
            title: "Knowledge Elevation".into(),
            description: "Frontier ontology concepts proposed for formalisation. \
                          Approve to commit a draft Class page to the corpus as a PR."
                .into(),
            version: "1.0.0".into(),
            schema: PanelSchema::ActionInbox,
            fields: vec![
                FieldDef {
                    name: "name".into(),
                    field_type: FieldType::String,
                    label: "Proposed class".into(),
                },
                FieldDef {
                    name: "domain".into(),
                    field_type: FieldType::String,
                    label: "Domain".into(),
                },
                FieldDef {
                    name: "referenced_by".into(),
                    field_type: FieldType::Json,
                    label: "Referencing classes".into(),
                },
                FieldDef {
                    name: "definition".into(),
                    field_type: FieldType::String,
                    label: "Draft definition".into(),
                },
                FieldDef {
                    name: "file_path".into(),
                    field_type: FieldType::String,
                    label: "Corpus path".into(),
                },
            ],
            actions: vec![
                ActionDef {
                    id: "approve".into(),
                    label: "Elevate".into(),
                    style: ActionStyle::Primary,
                },
                ActionDef {
                    id: "reject".into(),
                    label: "Skip".into(),
                    style: ActionStyle::Secondary,
                },
            ],
            layout: LayoutHint::InboxTable,
            capabilities: vec![],
            refresh_secs: 60,
            task_properties: None,
            calibration_sample_rate: None,
            max_pending_hours: None,
            probe_agent: None,
        }
    }

    fn state_snapshot(&self, frontier_size: usize) -> serde_json::Value {
        json!({
            "frontier_size": frontier_size,
            "open_cases": self.open_cases,
            "elevated": self.elevated_count,
            "rejected": self.rejected_count,
            "voice_cases": self.voice_case_count,
            "voice_guided": self.speech.is_some(),
            "last_pr_url": self.last_pr_url,
            // GOV-2/GOV-7 visibility: PRs awaiting merge, and whether the EL++
            // consistency gate is armed (false ⇒ approvals fail closed).
            "awaiting_merge": self.awaiting_merge,
            "consistency_gate": self.consistency_base.is_some(),
        })
    }

    /// Open a broker case for a candidate (shared by the cycle path and the
    /// explicit voice-intent path), which takes the place of the case
    /// `replaces`. Returns the case spec to publish plus the pending record.
    /// `author` is the `did:nostr` of the key that signs the request: the
    /// draft names it as the one answerable.
    fn case_for(
        c: &FrontierCandidate,
        author: &str,
        voice: Option<&crate::actors::elevation_voice::VoiceDemand>,
        priority: ActionPriority,
        generation: u32,
        replaces: Option<&str>,
    ) -> (CaseSpec, PendingCase) {
        let (file_path, draft) = draft_class_page(c, author);
        let name = canonical_name(&c.label);
        let case_id = case_id_for(&c.label, generation);
        // The signed request commits to the exact draft an approval applies.
        let mut fields = json!({
            "name": name,
            "domain": c.domain,
            "referenced_by": c.referenced_by,
            "file_path": file_path.clone(),
            "degree": c.degree,
        });
        fields[DRAFT_DIGEST_FIELD] = json!(draft_digest(&draft));
        let mut reasoning = match voice {
            Some(v) => {
                fields["voice_mentions"] = json!(v.mentions);
                fields["voice_excerpts"] = json!(v.excerpts);
                if !v.speakers.is_empty() {
                    fields["voice_speakers"] = json!(v.speakers);
                }
                format!(
                    "Raised in conversation: {} mention(s) in recent voice sessions \
                     (latest: \"{}\"). Graph degree {}.",
                    v.mentions,
                    v.excerpts.last().cloned().unwrap_or_default(),
                    c.degree
                )
            }
            None => format!(
                "Frontier concept with {} axiom references — most-cited unauthored class in the current graph snapshot.",
                c.degree
            ),
        };
        if let Some(old) = replaces {
            fields["replaces"] = json!(old);
            reasoning.push_str(&format!(
                " This case takes the place of {old}, whose text is not published."
            ));
        }
        let spec = CaseSpec {
            case_id,
            title: format!("Elevate: {name}"),
            priority,
            category: CaseCategory::KnowledgeEnrichment,
            subject_kind: SubjectKind::AutomationProposal,
            subject_id: crate::uri::ngm::class_iri(&slugify(&name)),
            request: ActionRequest {
                fields,
                reasoning: Some(reasoning),
                context_url: None,
                risk_tier: Some(ELEVATION_RISK_TIER),
                confidence: None,
                task_properties: None,
                probe: None,
            },
        };
        let pending = PendingCase {
            label: c.label.clone(),
            file_path,
            draft,
            request_event_id: None,
        };
        (spec, pending)
    }

    /// Build the durable `state=pending` projection row for a freshly opened
    /// case. The `proposal_json` carries the fields the WS-12 broker-inbox
    /// projection reads (`target_path`, `content`, `enrichment_type`,
    /// `reasoning_summary`, `proposed_by`) so the pending proposal renders in the
    /// inbox before any decision. `created_at`/`updated_at` are `0` here — the
    /// store stamps `unixepoch()` on write.
    fn pending_proposal(spec: &CaseSpec, pending: &PendingCase) -> StoredProposal {
        StoredProposal {
            case_id: spec.case_id.clone(),
            category: Some(spec.category.as_tag_value().to_string()),
            source_iri: Some(spec.subject_id.clone()),
            proposal_json: json!({
                "target_path": pending.file_path,
                "content": pending.draft,
                "enrichment_type": "class_elevation",
                "reasoning_summary": spec.request.reasoning,
                "risk_tier": spec.request.risk_tier,
                "proposed_by": format!("elevation-{}", slugify(&pending.label)),
                "title": spec.title,
                "label": pending.label,
                "request_event_id": pending.request_event_id,
                SEEN_BY: EVERYBODY,
            }),
            status: "pending".to_string(),
            created_at: 0,
            updated_at: 0,
        }
    }
}

/// One frontier candidate: an `owl_class` stub referenced by axioms but never
/// authored, ranked by graph degree.
#[derive(Debug, Clone)]
pub struct FrontierCandidate {
    pub label: String,
    pub degree: usize,
    pub domain: String,
    pub referenced_by: Vec<String>,
}

impl FrontierCandidate {
    /// A class that somebody named and no page refers to.
    pub(crate) fn spoken(label: &str) -> Self {
        Self {
            label: label.to_string(),
            degree: 0,
            domain: DEFAULT_DOMAIN.into(),
            referenced_by: Vec::new(),
        }
    }
}

/// Pure candidate selection over what everybody may see of a graph snapshot
/// ([`Everybody::frontier`]) — unit-testable without actors or relays. Degree
/// ranks importance.
pub fn select_frontier_candidates(
    sight: &Everybody,
    skip: &HashSet<String>,
    limit: usize,
) -> Vec<FrontierCandidate> {
    let mut candidates: Vec<FrontierCandidate> = sight
        .frontier()
        .iter()
        // `skip` holds labels and base case ids (`vc-elev-<slug>`): a label
        // whose case exists in any status is not offered again.
        .filter(|c| !skip.contains(&c.label) && !skip.contains(&base_case_id(&c.label)))
        .cloned()
        .collect();

    candidates.sort_by(|a, b| b.degree.cmp(&a.degree).then(a.label.cmp(&b.label)));
    candidates.truncate(limit);
    candidates
}

/// The candidate a spoken command names. The refusal does not say why: that
/// would tell the speaker of a page they may not see.
fn spoken_candidate(sight: &Everybody, label: &str) -> Result<FrontierCandidate, String> {
    if !sight.may_name(label, None) {
        return Err(NOT_NOW.to_string());
    }
    Ok(FrontierCandidate::spoken(label))
}

/// Open a case for `candidate`, which `sight` has just shown, unless not
/// everybody may see what it would say. Then nothing is stored, and the class
/// can be proposed later.
async fn open_if_seen<F, Fut>(
    repo: &SqliteEnrichmentRepository,
    sight: &Everybody,
    candidate: &FrontierCandidate,
    voice: Option<&crate::actors::elevation_voice::VoiceDemand>,
    (priority, generation, replaces): (ActionPriority, u32, Option<&str>),
    (author, publish): (&str, F),
) -> Result<(String, PendingCase), String>
where
    F: FnOnce(crate::services::acsp::events::UnsignedAcspEvent) -> Fut,
    Fut: std::future::Future<Output = Result<RequestPublication, String>>,
{
    let (spec, pending) =
        ElevationActor::case_for(candidate, author, voice, priority, generation, replaces);
    if !sight.may_send(&ElevationActor::pending_proposal(&spec, &pending)) {
        return Err(NOT_NOW.to_string());
    }
    let pending = open_case_durably(repo, &spec, pending, publish).await?;
    Ok((spec.case_id, pending))
}

/// The view the cycle proposes from. That there is none is kept for the
/// lifecycle view: nothing is proposed then.
async fn look_to_propose(
    repo: &SqliteEnrichmentRepository,
    look: &dyn Look,
) -> Option<Arc<Everybody>> {
    let sight = look.look().await;
    repo.set_proposes_nothing(sight.is_err());
    sight
        .map_err(|e| warn!("[Elevation] nothing proposed: {e}"))
        .ok()
}

/// The labels of the closed cases that can be proposed anew now.
fn labels_anew(stored: &[StoredProposal], sight: &Everybody) -> Vec<String> {
    let mut labels = Vec::new();
    for case in stored {
        let Some(page) = recovered_case_body(case) else {
            continue;
        };
        let latest = replaced(&page.label, stored).is_some_and(|p| p.case_id == case.case_id);
        if latest && sight.anew(&page.label, &page.draft).is_some() {
            labels.push(page.label);
        }
    }
    labels
}

/// Open a case for each of `labels` that everybody may still see, looking
/// again directly before each, and at most `budget`. Returns the ids.
async fn propose<F, Fut>(
    repo: &SqliteEnrichmentRepository,
    look: &dyn Look,
    labels: Vec<String>,
    voice_demands: &HashMap<String, crate::actors::elevation_voice::VoiceDemand>,
    stored: &[StoredProposal],
    budget: usize,
    (author, publish): (&str, F),
) -> Vec<String>
where
    F: Fn(crate::services::acsp::events::UnsignedAcspEvent) -> Fut,
    Fut: std::future::Future<Output = Result<RequestPublication, String>>,
{
    let mut opened = Vec::new();
    for label in labels {
        if opened.len() == budget {
            break;
        }
        let Some(sight) = look_to_propose(repo, look).await else {
            break;
        };
        let old = replaced(&label, stored);
        let c = match old.and_then(elevation_draft) {
            Some(draft) => sight.anew(&label, &draft),
            None => sight.frontier().iter().find(|c| c.label == label).cloned(),
        };
        let Some(c) = c else {
            continue;
        };
        let voice = voice_demands.get(&label);
        let priority = if voice.is_some() {
            ActionPriority::High
        } else {
            ActionPriority::Medium
        };
        let Ok(generation) = next_generation(&label, stored) else {
            continue;
        };
        let how = (priority, generation, old.map(|p| p.case_id.as_str()));
        match open_if_seen(repo, &sight, &c, voice, how, (author, &publish)).await {
            Ok((case_id, _)) => {
                info!(
                    "[Elevation] opened case {case_id} for '{label}' (voice={})",
                    voice.is_some()
                );
                opened.push(case_id);
            }
            Err(e) => warn!("[Elevation] case not opened for '{label}': {e}"),
        }
    }
    opened
}

/// Canonical Title Case page name from a frontier label (the corpus
/// convention: descriptive Title Case filenames, e.g. "Fairness Auditing
/// Tools"). Slug derivation mirrors the server slugifier.
pub fn canonical_name(label: &str) -> String {
    label
        .split_whitespace()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn slugify(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_dash = true;
    for c in s.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Draft a canonical Class page for a frontier concept.
///
/// **Frontmatter only** (PRD-sovereign-corpus Q4). The page carries the OKF
/// typed properties `vault validate` requires of a `knowledge/` page —
/// `type: Class`, `resource` (the minted `urn:ngm:class:` IRI), `status: draft`
/// so the quality layers treat an un-reviewed elevation honestly, and the
/// `generated` trust stamp — plus `is-a` / `related-to` as wikilink lists using
/// the keys `ontology/vocabulary.yaml` declares. A ```json-ld fence is a
/// `rejected_construct`: the two fences per page are exactly what this
/// migration folds into properties.
///
/// `public` is deliberately absent rather than `false`: `type: Class` admits the
/// page to the ontology on its own (§V4 inclusion), and a frontier concept
/// nobody has reviewed is not something to publish.
pub fn draft_class_page(c: &FrontierCandidate, author: &str) -> (String, String) {
    let name = canonical_name(&c.label);
    let slug = slugify(&name);
    let definition = format!(
        "Draft elevation of the frontier concept '{}': referenced by {} graph relationships \
         (including {}) but not yet formally authored. Refine this definition during review.",
        name,
        c.degree,
        c.referenced_by
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    );

    // `domain` and `maturity` are declared scalars; `draft` maturity is the
    // honest reading of a page nobody has authored yet. `definition` and
    // `source-domain` are NOT declared in the live vocabulary, so the draft
    // definition goes into the body as prose (vocabulary.yaml migration rule C)
    // — which is where a reviewer rewrites it anyway.
    let mut extra = std::collections::BTreeMap::new();
    extra.insert("domain".to_string(), c.domain.clone());
    extra.insert("maturity".to_string(), "draft".to_string());

    let mut extra_lists = std::collections::BTreeMap::new();
    // The concept is a frontier *because* the graph already points at it; the
    // referencing pages are the evidence, authored as the declared associative
    // relation. `is-a` stays empty — inventing a parent is what review is for.
    let referenced: Vec<String> = c
        .referenced_by
        .iter()
        .map(|r| r.trim())
        .filter(|r| !r.is_empty())
        .map(|r| format!("[[{r}]]"))
        .collect();
    if !referenced.is_empty() {
        extra_lists.insert("related-to".to_string(), referenced);
    }

    let meta = visionclaw_domain::vault::PageMeta {
        page_type: Some("Class".to_string()),
        resource: Some(crate::uri::ngm::class_iri(&slug)),
        status: Some("draft".to_string()),
        title: Some(name.clone()),
        generated: Some(visionclaw_domain::vault::GeneratedStamp {
            by: author.to_string(),
            at: chrono::Utc::now().to_rfc3339(),
            rule: None,
            via: Some(crate::services::decision_elevation::drafting_process()),
        }),
        extra,
        extra_lists,
        ..Default::default()
    };

    let body = format!("# {name}\n\n**Definition:** {definition}\n");
    let content = visionclaw_domain::vault::render_page(&meta, &body);

    (
        format!(
            "{}/{name}.md",
            crate::services::decision_elevation::KNOWLEDGE_VAULT_DIR
        ),
        content,
    )
}

/// The canonical class IRI a class reference names, whatever form it is in:
/// wikilink text (a page title such as `Vehicle Part`, or a slug), a minted
/// `urn:ngm:class:<slug>`, or a published
/// `https://narrativegoldmine.com/class/<slug>`. Every form goes through the
/// mapping this actor mints draft IRIs with ([`slugify`] then
/// `crate::uri::ngm::class_iri`, as in [`draft_class_page`]); an IRI
/// contributes its local name through the shared normaliser
/// [`vault_core::consistency::class_key`].
///
/// This is a **comparison key**, not a resolver: a title's slug is not always
/// the slug the corpus stored (`VeChain` slugifies to `vechain`, the page is
/// `urn:ngm:class:ve-chain`). Draft text is resolved against the base first,
/// by [`BaseClassIndex::resolve`].
fn class_ref_iri(reference: &str) -> String {
    let r = reference.trim();
    let local = if r.contains("://") || r.starts_with("urn:") {
        vault_core::consistency::class_key(r)
    } else {
        r.to_string()
    };
    crate::uri::ngm::class_iri(&slugify(&local))
}

/// The base repository's classes, indexed by every name a draft wikilink can
/// use for one (ADR-2125): its page file stem (a wikilink's own target), its
/// `rdfs:label` and preferred term (the page title), all case-insensitively
/// as the ingest's `project_ontology` matches them, and its stored IRI's
/// local name ([`vault_core::consistency::class_key`]).
///
/// Minting a title with [`slugify`] does not reproduce the stored resource for
/// 430 of 9,380 real classes (`VeChain` → `vechain`, stored `ve-chain`;
/// `FigJam` → `figjam`, stored `fig-jam`), so a draft naming them would reason
/// about a fresh, parentless class instead of the real one, and the sibling
/// rule would see no parents. Resolving against the base fixes both.
#[derive(Debug, Default)]
struct BaseClassIndex {
    /// Lower-cased page file stem → stored IRI. Outranks a title: two pages
    /// may share a title (`Cryptographic Primitive.md` and
    /// `bc-cryptographic-primitive.md`), never a file.
    by_stem: HashMap<String, String>,
    /// Lower-cased label or preferred term → stored IRI.
    by_title: HashMap<String, String>,
    /// `class_key` of the stored IRI → stored IRI.
    by_key: HashMap<String, String>,
}

impl BaseClassIndex {
    /// Index `classes`. On a name two classes share within one tier, the
    /// first wins, as in the ingest.
    fn new(classes: &[OwlClass]) -> Self {
        fn claim(map: &mut HashMap<String, String>, name: &str, iri: &str) {
            let name = name.trim().to_lowercase();
            if !name.is_empty() {
                map.entry(name).or_insert_with(|| iri.to_string());
            }
        }
        let mut index = Self::default();
        for class in classes {
            let iri = class.iri.trim();
            if iri.is_empty() {
                continue;
            }
            index
                .by_key
                .entry(vault_core::consistency::class_key(iri))
                .or_insert_with(|| iri.to_string());
            if let Some(stem) = class
                .source_file
                .as_deref()
                .and_then(|f| std::path::Path::new(f).file_stem())
                .and_then(|s| s.to_str())
            {
                claim(&mut index.by_stem, stem, iri);
            }
            for title in [&class.label, &class.preferred_term].into_iter().flatten() {
                claim(&mut index.by_title, title, iri);
            }
        }
        index
    }

    /// The IRI a draft wikilink target names. An IRI is kept as written. Page
    /// text resolves to the stored class it names — by page file stem, then
    /// label or preferred term, then by its slug against the stored local
    /// names — and only a name the base does not hold is minted with
    /// [`class_ref_iri`].
    fn resolve(&self, target: &str) -> String {
        let t = target.trim();
        if t.contains("://") || t.starts_with("urn:") {
            return t.to_string();
        }
        let name = t.to_lowercase();
        self.by_stem
            .get(&name)
            .or_else(|| self.by_title.get(&name))
            .or_else(|| self.by_key.get(&slugify(t)))
            .cloned()
            .unwrap_or_else(|| class_ref_iri(t))
    }
}

/// A minimal `owl_class` declaration for the EL++ gate (IRI only — the reasoner
/// needs the term to exist; the rest of `OwlClass` is irrelevant to consistency).
fn declare_class(iri: &str) -> OwlClass {
    OwlClass {
        iri: iri.to_string(),
        ..Default::default()
    }
}

/// Parse a drafted Class page's **frontmatter** into the class + the OWL axioms
/// the EL++ engine checks (GOV-7).
///
/// The inverse of [`draft_class_page`] and the shape the corpus ingest reads
/// after PRD-sovereign-corpus Q4: `resource` is the class IRI, `is-a` is the
/// `rdfs:subClassOf` relation (`vault validate` rejects a json-ld fence, so
/// there is no longer a block to read), and `disjoint-with` — when a reviewer
/// has added one by hand — becomes a `DisjointWith` axiom. Relation targets are
/// wikilinks; the bracket text is the target IRI (kept as written) or a page
/// title or slug, minted to its class IRI ([`class_ref_iri`]). The gate parses
/// with [`parse_draft_axioms_against`] instead, which resolves page text to
/// the class the base repository stores first.
///
/// `disjoint-with` is held to the sibling-only rule `vault validate` applies
/// (ADR-2125, [`vault_core::consistency::check_disjoint_pair`]). Parsing cannot
/// apply it alone, because a target's parents live in the base ontology, so
/// [`run_consistency_gate`] applies it via [`check_draft_disjointness`] before
/// it reasons.
///
/// Axiom targets are also *declared* as classes so the reasoner can resolve
/// them. A page with no frontmatter, a non-`Class` `type`, or no `resource`
/// yields empty vecs — the caller treats "nothing drafted to check" honestly
/// (a draft with no relations is trivially consistent against the base).
pub fn parse_draft_axioms(draft: &str) -> (Vec<OwlClass>, Vec<OwlAxiom>) {
    parse_draft_axioms_against(draft, &BaseClassIndex::default())
}

/// [`parse_draft_axioms`], with every wikilink target resolved against the
/// base repository's classes ([`BaseClassIndex::resolve`]), so the axioms
/// name the stored IRI and the reasoner and the sibling rule see the real
/// class.
fn parse_draft_axioms_against(
    draft: &str,
    base: &BaseClassIndex,
) -> (Vec<OwlClass>, Vec<OwlAxiom>) {
    // An elevated draft is a knowledge page: `public:` alone decides, at every version.
    let meta = visionclaw_domain::vault::parse(draft, visionclaw_domain::vault::Rules::PublicFlag);
    if meta.page_type.as_deref() != Some("Class") {
        return (Vec::new(), Vec::new());
    }
    let Some(id) = meta.resource.clone() else {
        return (Vec::new(), Vec::new());
    };

    let class = OwlClass {
        iri: id.clone(),
        label: meta.title.clone(),
        maturity: meta.extra.get("maturity").cloned(),
        source_domain: vault_core::domains::written_domain([
            meta.extra.get("domain").map(String::as_str),
            meta.source_domain.as_deref(),
        ]),
        ..Default::default()
    };

    let mut classes = vec![class];
    let mut axioms = Vec::new();

    let mk = |axiom_type: AxiomType, object: &str| OwlAxiom {
        id: None,
        axiom_type,
        subject: id.clone(),
        object: object.to_string(),
        annotations: HashMap::new(),
    };

    let targets = |key: &str| -> Vec<String> {
        meta.extra_lists
            .get(key)
            .map(|items| {
                items
                    .iter()
                    .map(|s| {
                        s.trim()
                            .trim_start_matches("[[")
                            .trim_end_matches("]]")
                            .trim()
                            .to_string()
                    })
                    .filter(|s| !s.is_empty())
                    .map(|s| base.resolve(&s))
                    .collect()
            })
            .unwrap_or_default()
    };

    for parent in targets("is-a") {
        axioms.push(mk(AxiomType::SubClassOf, &parent));
        classes.push(declare_class(&parent));
    }
    for other in targets("disjoint-with") {
        axioms.push(mk(AxiomType::DisjointWith, &other));
        classes.push(declare_class(&other));
    }
    (classes, axioms)
}

/// ADR-2125 item 1 on the elevation path: every `DisjointWith` axiom the draft
/// declares must pair two **siblings** — classes sharing a direct
/// `SubClassOf` parent across the base and the draft — and neither member may
/// be a domain root or taxonomy category. The rule is
/// [`vault_core::consistency::check_disjoint_pair`], the one `vault validate`
/// runs as `DISJOINT_NOT_SIBLINGS`, so the two write paths cannot diverge.
/// Disjointness the base already holds is not re-judged here.
fn check_draft_disjointness(
    base_axioms: &[OwlAxiom],
    draft_axioms: &[OwlAxiom],
) -> Result<(), String> {
    // Subjects compare through one slug→IRI mapping (`class_ref_iri`): the
    // base may store a class as a published IRI while the draft names it by
    // wikilink title or slug. Parents keep their written form; the sibling
    // rule compares them by `class_key`.
    let mut parents_by_class: HashMap<String, Vec<String>> = HashMap::new();
    for a in base_axioms.iter().chain(draft_axioms) {
        if a.axiom_type == AxiomType::SubClassOf {
            parents_by_class
                .entry(class_ref_iri(&a.subject))
                .or_default()
                .push(a.object.clone());
        }
    }
    let parents_of = |class: &str| -> Vec<String> {
        parents_by_class
            .get(&class_ref_iri(class))
            .cloned()
            .unwrap_or_default()
    };
    let refusals: Vec<String> = draft_axioms
        .iter()
        .filter(|a| a.axiom_type == AxiomType::DisjointWith)
        .filter_map(|a| {
            vault_core::consistency::check_disjoint_pair(
                &a.subject,
                &parents_of(&a.subject),
                &a.object,
                &parents_of(&a.object),
            )
            .err()
            .map(|b| b.to_string())
        })
        .collect();
    if refusals.is_empty() {
        Ok(())
    } else {
        Err(refusals.join("; "))
    }
}

/// The GOV-7 EL++ consistency gate: `Ok(())` to proceed to the PR, `Err(reason)`
/// to BLOCK the approval. Canon (no advisory write path): a `None` base source
/// means the gate is UNAVAILABLE and fails CLOSED. Otherwise:
///
/// 0. the draft is parsed against the base's classes, so a wikilink title
///    names the stored IRI ([`BaseClassIndex`]);
/// 1. the draft's own `disjoint-with` is held to the sibling-only rule
///    ([`check_draft_disjointness`], `[DISJOINT_NOT_SIBLINGS]`);
/// 2. the base ontology (classes + axioms) is combined with the drafted class
///    + axioms and whelk checks the union;
/// 3. an inconsistency blocks **only on the classes the draft makes
///    unsatisfiable** (ADR-2125 item 5, delta-scoped like the conflict gate),
///    each reported as `[WHELK_INCONSISTENT] <class> is subsumed by
///    owl:Nothing` — the blocker `vault propose` reports
///    ([`vault_core::consistency::whelk_inconsistent`]). Classes already
///    unsatisfiable in the base are logged, not blamed on the draft.
async fn run_consistency_gate(
    base_src: Option<Arc<dyn OntologyRepository>>,
    draft: &str,
) -> Result<(), String> {
    let Some(repo) = base_src else {
        return Err(
            "consistency gate unavailable (no ontology source configured for this profile)"
                .to_string(),
        );
    };
    let base_classes = repo.get_classes().await.unwrap_or_else(|e| {
        warn!("[Elevation] consistency gate: base classes load failed ({e:?}); checking draft in isolation");
        Vec::new()
    });
    let base_axioms = repo.get_axioms().await.unwrap_or_else(|e| {
        warn!("[Elevation] consistency gate: base axioms load failed ({e:?}); checking draft in isolation");
        Vec::new()
    });

    // Draft wikilinks name the classes the base stores, not fresh slugs.
    let (draft_classes, draft_axioms) =
        parse_draft_axioms_against(draft, &BaseClassIndex::new(&base_classes));

    check_draft_disjointness(&base_axioms, &draft_axioms)?;

    let mut classes = base_classes.clone();
    classes.extend(draft_classes);
    let mut axioms = base_axioms.clone();
    axioms.extend(draft_axioms);

    let outcome = WhelkInferenceEngine::check_axiom_set(&classes, &axioms);
    if outcome.consistent {
        return Ok(());
    }
    let before = WhelkInferenceEngine::check_axiom_set(&base_classes, &base_axioms);
    let (introduced, preexisting): (Vec<&String>, Vec<&String>) = outcome
        .unsatisfiable_classes
        .iter()
        .partition(|c| !before.unsatisfiable_classes.contains(c));
    if !preexisting.is_empty() {
        // Their number only: the base has classes of pages that not everybody may see.
        warn!(
            "[Elevation] consistency gate: {} class(es) were already unsatisfiable in the base \
             and are not blamed on this draft",
            preexisting.len()
        );
    }
    if introduced.is_empty() {
        return Ok(());
    }
    Err(introduced
        .iter()
        .map(|c| vault_core::consistency::whelk_inconsistent(c).to_string())
        .collect::<Vec<_>>()
        .join("; "))
}

// ---------------------------------------------------------------------------
// FR4.5 — boot reconciliation (EXP-AC-004)
// ---------------------------------------------------------------------------
//
// The in-memory `pending` map is the working set, but it dies with the process.
// Before this, a kind-31403 arriving after a restart hit the `self.pending
// .remove(&d.case_id)` miss in the `Decision` handler and returned early — the
// human's signed decision was silently dropped, and the case sat `pending` for
// ever. Reconciliation rebuilds the map from the durable projection at boot, and
// closes out anything past `OPEN_CASE_TTL` with a receipt rather than leaving it
// to rot.

/// Rehydrate an open elevation case from its durable row, or `None` when the row
/// is not a recoverable case of THIS panel.
///
/// Returns `None` for a case id outside [`CASE_PREFIX`] (another panel's row), a
/// case that is not pending, or a body carrying no draft. The last is
/// deliberate: an `approve` commits the stored draft to the corpus, so a row
/// without one cannot be honoured — and fabricating a replacement draft would
/// commit text no agent authored and no human reviewed.
fn recovered_case(p: &StoredProposal) -> Option<PendingCase> {
    if !p.case_id.starts_with(CASE_PREFIX) || p.status != CaseState::Pending.as_str() {
        return None;
    }
    let j = &p.proposal_json;
    let s = |k: &str| {
        j.get(k)
            .and_then(|v| v.as_str())
            .filter(|v| !v.is_empty())
            .map(|v| v.to_string())
    };
    let draft = s("content")?;
    let file_path = s("target_path")?;
    // The label is recovered from the row that opened the case — never re-derived
    // from a fresh graph read, which may have moved on since.
    let label = s("label")
        .or_else(|| s("title").and_then(|t| t.strip_prefix("Elevate: ").map(str::to_string)))
        .unwrap_or_else(|| p.case_id.trim_start_matches(CASE_PREFIX).to_string());
    Some(PendingCase {
        label,
        file_path,
        draft,
        request_event_id: s("request_event_id").map(|r| r.to_ascii_lowercase()),
    })
}

/// The relay intake for this panel's decisions: the subscription records
/// each decision in the store (its cursor lives there too) and forwards it
/// to the actor as a wake-up. Started once, when boot reconciliation's store
/// part has succeeded and the gate has opened. Since the point-of-use
/// confirmation it is a notification: nothing
/// waits for it, and each case is confirmed with the forum before it is
/// applied.
fn spawn_decision_subscription(
    client: Arc<AcspClient>,
    cursor_repo: Arc<SqliteEnrichmentRepository>,
    addr: Addr<ElevationActor>,
) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<CaseDecision>();
    tokio::spawn(async move {
        client
            .run_decision_subscription(CASE_PREFIX.into(), tx, Some(cursor_repo))
            .await;
    });
    tokio::spawn(async move {
        while let Some(d) = rx.recv().await {
            addr.do_send(Decision(d));
        }
    });
}

impl Actor for ElevationActor {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("[Elevation] actor starting (panel '{PANEL_ID}', case prefix '{CASE_PREFIX}')");
        let secret = self.panel_secret.clone();
        let relay = self.forum_relay_url.clone();
        // The relay intake starts when boot reconciliation's store part has
        // succeeded and the gate has opened: the
        // `Reconcile` handler. Nothing waits for it: each case is confirmed
        // with the forum before it is applied.

        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                match AcspClient::connect(&secret, &relay).await {
                    Ok(client) => {
                        let client = Arc::new(client);
                        let def = build_panel_definition(PANEL_ID, &Self::panel_definition());
                        if let Err(e) = client.publish(&def).await {
                            warn!("[Elevation] panel definition publish failed: {e}");
                        }
                        Some(client)
                    }
                    Err(e) => {
                        error!("[Elevation] ACSP connect failed: {e}; actor idle");
                        None
                    }
                }
            })
            .map(|client, act, ctx| {
                act.acsp = client;
                if act.acsp.is_some() {
                    ctx.address().do_send(Reconcile);
                }
            }),
        );

        // Any approval recorded in this process (decide route, headset,
        // relay, retry) wakes the drive; the interval is the safety net.
        let mut approvals = case_lifecycle::approvals();
        let bell_addr = ctx.address();
        tokio::spawn(async move {
            while approvals.changed().await.is_ok() {
                if bell_addr.try_send(Drive).is_err() && !bell_addr.connected() {
                    break;
                }
            }
        });
        ctx.run_interval(DRIVE_INTERVAL, |_act, ctx| ctx.address().do_send(Drive));

        ctx.run_interval(CYCLE_INTERVAL, |_act, ctx| {
            ctx.address().do_send(RunCycle);
        });

        // GOV-2: poll opened elevation PRs for a terminal git state so a merge
        // fires `concept_elevated` (not "claimed at PR-creation"). Degraded-
        // visible: without a GitHub token no PR can open OR resolve, so say so
        // loudly at boot rather than silently never firing the terminal event.
        if GitHubPRService::has_github_token() {
            info!(
                "[Elevation] GOV-2 merge poll armed (every {}s) — merged PRs fire concept_elevated",
                PR_POLL_INTERVAL.as_secs()
            );
        } else {
            warn!("[Elevation] GOV-2 DEGRADED: no GitHub token (PRIVATE_REPO_GITHUB_PAT) — elevation PRs cannot be opened and merge polling cannot resolve; an approved case fails with that reason until a token is configured");
        }
        ctx.run_interval(PR_POLL_INTERVAL, |_act, ctx| {
            ctx.address().do_send(PollPrs);
        });

        // Voice guidance: forward every local-Whisper transcription line into
        // the actor. Conversation is the primary elevation signal; the stream
        // is fire-and-forget and lossy (broadcast lag is tolerated).
        if let Some(speech) = self.speech.clone() {
            let addr = ctx.address();
            tokio::spawn(async move {
                let mut rx = speech.subscribe_to_transcriptions();
                loop {
                    match rx.recv().await {
                        Ok(line) if line.spoken => addr.do_send(VoiceTranscript(line)),
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                            warn!("[Elevation] transcription stream lagged ({n} lines skipped)");
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
            info!("[Elevation] voice guidance active (local Whisper STT → demand ledger; PocketTts TTS confirmations)");
        }
    }
}

impl Handler<VoiceTranscript> for ElevationActor {
    type Result = ();

    fn handle(&mut self, VoiceTranscript(transcript): VoiceTranscript, ctx: &mut Self::Context) {
        let now = std::time::Instant::now();
        let line = transcript.text;
        let listener = transcript.speaker.pubkey.clone();

        // Explicit spoken command — jumps the queue entirely.
        if let Some(phrase) = parse_elevation_intent(&line) {
            if let Err(refusal) = authorise(&transcript.speaker, VoiceAction::OpenElevationCase) {
                self.speak(refusal.to_string(), &listener);
                return;
            }
            let label = self
                .concept_index
                .lookup(&phrase)
                .map(str::to_string)
                .unwrap_or(phrase);
            let base = base_case_id(&label);
            // In-flight guard, set before any await (finding 5).
            if !self.opening.insert(base.clone()) {
                self.speak(format!("{label} is already being proposed."), &listener);
                return;
            }
            self.voice.note(&label, &line, "", now);
            let Some(acsp) = self.acsp.clone() else {
                self.opening.remove(&base);
                return;
            };
            let kg = self.kg_repo.clone();
            let demand = self.voice.demand(&label).cloned();
            let repo = self.enrichment_repo.clone();
            ctx.spawn(
                actix::fut::wrap_future::<_, Self>(async move {
                    // A spoken command is the deliberate way to propose a
                    // label again: allowed after a refusal, expiry, abandoned
                    // review, supersession, failure or refused publication,
                    // and after a pending case that records no request (data
                    // from before requests were recorded), as a NEW case
                    // (next generation); refused while a case for it is open,
                    // being applied, or applied.
                    let stored = repo
                        .cases_with_prefix(CASE_PREFIX)
                        .await
                        .map_err(|e| format!("case store unreadable: {e}"))?;
                    let generation =
                        next_generation(&label, &stored).map_err(|(case_id, status)| {
                            format!("{label} already has case {case_id} ({status})")
                        })?;
                    let sight = StoredGraph(kg).look().await.map_err(|e| {
                        warn!("[Elevation] spoken command: {e}");
                        NOT_NOW.to_string()
                    })?;
                    let candidate = spoken_candidate(&sight, &label)?;
                    let old = replaced(&label, &stored).map(|p| p.case_id.as_str());
                    let how = (ActionPriority::High, generation, old);
                    let author = format!("did:nostr:{}", acsp.pubkey_hex());
                    let publish = |ev| {
                        let acsp = acsp.clone();
                        async move { acsp.publish_request(&ev).await }
                    };
                    let signer = (author.as_str(), publish);
                    open_if_seen(&repo, &sight, &candidate, demand.as_ref(), how, signer)
                    .await
                })
                .map(move |result, act, ctx| {
                    act.opening.remove(&base);
                    match result {
                        Ok((case_id, pending)) => {
                            info!("[Elevation] voice-commanded case {case_id} for '{}'", pending.label);
                            act.voice_case_count += 1;
                            act.open_cases += 1;
                            act.speak(
                                format!(
                                    "Opened an elevation case for {}. Review it on the governance page.",
                                    pending.label
                                ),
                                &listener,
                            );
                            act.publish_state(ctx, 0);
                        }
                        Err(e) => {
                            warn!("[Elevation] voice case not opened: {e}");
                            act.speak(format!("No new elevation case: {e}."), &listener);
                        }
                    }
                }),
            );
            return;
        }

        // Ambient mentions feed the demand ledger that ranks the next cycle, and
        // the words are quoted in the case it opens.
        if authorise(&transcript.speaker, VoiceAction::RankElevation).is_err() {
            return;
        }
        for label in harvest_mentions(&line, &self.concept_index) {
            self.voice.note(&label, &line, "", now);
        }
    }
}

impl Handler<RunCycle> for ElevationActor {
    type Result = ();

    fn handle(&mut self, _msg: RunCycle, ctx: &mut Self::Context) {
        // No cycle before boot reconciliation has succeeded.
        if !self.gate.may_drive() {
            return;
        }
        let Some(acsp) = self.acsp.clone() else {
            return;
        };
        let now = std::time::Instant::now();
        self.voice.prune(now);
        let kg = self.kg_repo.clone();
        let repo = self.enrichment_repo.clone();
        let in_flight: HashSet<String> = self.opening.iter().cloned().collect();
        // Claim every label the cycle might open before any await, so a
        // voice command for one of them waits (finding 5). Released in `map`.
        let cycle_token = format!("{CASE_PREFIX}#cycle");
        if !self.opening.insert(cycle_token.clone()) {
            return; // a cycle is already running
        }

        // Snapshot the conversational demand so the async block needs no
        // access to the ledger. Voice is the PRIMARY ranking signal; degree
        // breaks ties and carries the queue when nobody is talking.
        let voice_scores: HashMap<String, f32> = self
            .voice
            .labels()
            .map(|l| (l.to_string(), self.voice.score(l, now)))
            .collect();
        let voice_demands: HashMap<String, crate::actors::elevation_voice::VoiceDemand> = self
            .voice
            .labels()
            .filter_map(|l| self.voice.demand(l).map(|d| (l.to_string(), d.clone())))
            .collect();

        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                // Upkeep first: stale pending
                // cases expire in the running process by the boot rule, and
                // unconfirmed requests are asked about again, so neither
                // holds the budget below.
                let now_s = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64;
                let look = StoredGraph(kg);
                if let Err(e) = close_older(&repo, &acsp, &look).await {
                    warn!("[Elevation] older open cases: {e}");
                }
                match maintain_pending(&repo, &acsp, now_s, Some(&look)).await {
                    Ok((expired, r)) if expired + r.confirmed.len() + r.closed.len() + r.unconfirmed.len() > 0 => info!(
                        "[Elevation] cycle upkeep: {expired} expired; requests: {} confirmed, {} closed, {} still unconfirmed",
                        r.confirmed.len(),
                        r.closed.len(),
                        r.unconfirmed.len()
                    ),
                    Ok(_) => {}
                    Err(e) => warn!("[Elevation] cycle upkeep failed: {e}"),
                }
                // The open-case budget and the "already proposed" set come
                // from the store, every cycle: nothing here is rebuilt from
                // a working set that a restart empties.
                let stored = match repo.cases_with_prefix(CASE_PREFIX).await {
                    Ok(rows) => rows,
                    Err(e) => {
                        warn!("[Elevation] case store unreadable: {e}; no cycle");
                        return (Vec::new(), 0, Vec::new(), None);
                    }
                };
                let open = answerable_open(&stored);
                let budget = MAX_OPEN_CASES.saturating_sub(open);
                if budget == 0 {
                    return (Vec::new(), 0, Vec::new(), Some(open));
                }
                let skip: HashSet<String> = bases_to_skip(&repo, &stored)
                    .await
                    .into_iter()
                    .chain(in_flight)
                    .collect();
                let Some(sight) = look_to_propose(&repo, &look).await else {
                    return (Vec::new(), 0, Vec::new(), Some(open));
                };
                // Wide candidate pool, then voice-first ordering.
                let mut candidates = select_frontier_candidates(&sight, &skip, budget * 8);
                candidates.sort_by(|a, b| {
                    let va = voice_scores.get(&a.label).copied().unwrap_or(0.0);
                    let vb = voice_scores.get(&b.label).copied().unwrap_or(0.0);
                    vb.partial_cmp(&va)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(b.degree.cmp(&a.degree))
                        .then(a.label.cmp(&b.label))
                });
                candidates.truncate(budget);

                let frontier_size = sight.frontier().len();

                // Refresh the concept index from this snapshot: frontier stubs
                // plus working pages are the vocabulary voice mentions match.
                let index_labels: Vec<String> = sight.labels().map(str::to_string).collect();

                // Those whose text was not published come first.
                let mut labels = labels_anew(&stored, &sight);
                drop(sight);
                let again: HashSet<String> = labels.iter().map(|l| base_case_id(l)).collect();
                let new = candidates.into_iter().map(|c| c.label);
                labels.extend(new.filter(|l| !again.contains(&base_case_id(l))));
                let author = format!("did:nostr:{}", acsp.pubkey_hex());
                let publish = |ev| {
                    let acsp = acsp.clone();
                    async move { acsp.publish_request(&ev).await }
                };
                let signer = (author.as_str(), publish);
                let opened =
                    propose(&repo, &look, labels, &voice_demands, &stored, budget, signer).await;
                let open = open + opened.len();
                (opened, frontier_size, index_labels, Some(open))
            })
            .map(move |(_opened, frontier_size, index_labels, open), act, ctx| {
                act.opening.remove(&cycle_token);
                if !index_labels.is_empty() {
                    act.concept_index =
                        Arc::new(ConceptIndex::build(index_labels.iter().map(String::as_str)));
                }
                if let Some(open) = open {
                    act.open_cases = open;
                }
                act.publish_state(ctx, frontier_size);
            }),
        );
    }
}

impl Handler<Reconcile> for ElevationActor {
    type Result = ();

    /// FR4.5 (EXP-AC-004) at boot, from the store only: time out pending
    /// cases past [`OPEN_CASE_TTL`] with an `expired` receipt (only if still
    /// pending), move legacy rows, fail applications a previous process left
    /// `applying`, list pending cases that record no request, prune the
    /// request journal. When that succeeded the gate
    /// opens, the relay intake starts and the first drive and cycle run;
    /// when it failed the gate stays shut and the attempt runs again after
    /// the back-off, until it succeeds. Since the
    /// point-of-use confirmation the gate no
    /// longer waits for the intake's catch-up: a relay
    /// that cannot be read at boot holds nothing back.
    fn handle(&mut self, _msg: Reconcile, ctx: &mut Self::Context) {
        if self.gate.may_drive() {
            return;
        }
        let repo = self.enrichment_repo.clone();
        let acsp = self.acsp.clone();
        let kg = self.kg_repo.clone();
        let addr = ctx.address();
        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;

        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                reconcile_store(&repo, acsp.as_deref(), &StoredGraph(kg), now_s).await
            })
            .map(move |ok, act, ctx| match act.gate.reconciled(ok) {
                // Only now may a drive claim anything, and
                // only after a reconciliation that succeeded.
                // The relay intake starts now and nothing waits for it: each
                // case is confirmed with the forum before it is applied.
                None => {
                    if let Some(acsp) = act.acsp.clone() {
                        spawn_decision_subscription(acsp, act.enrichment_repo.clone(), addr.clone());
                    }
                    ctx.address().do_send(Drive);
                    ctx.address().do_send(RunCycle);
                }
                Some(wait) => {
                    warn!(
                        "[Elevation] boot reconciliation incomplete; nothing is claimed or applied, and no cycle \
                         runs, until it succeeds; trying again in {} s",
                        wait.as_secs()
                    );
                    ctx.run_later(wait, |_act, ctx| ctx.address().do_send(Reconcile));
                }
            }),
        );
    }
}

impl Handler<Decision> for ElevationActor {
    type Result = ();

    /// The relay intake recorded this decision in the store before sending
    /// it; it is a wake-up, not the working set. An approval is applied by
    /// [`Drive`] from the store, like one from any other path.
    fn handle(&mut self, Decision(d): Decision, ctx: &mut Self::Context) {
        let v = d.verified();
        case_application::log_decision("Elevation", v);
        if crate::adapters::sqlite_enrichment_repository::status_for_outcome(&v.action)
            == "approved"
        {
            ctx.address().do_send(Drive);
        } else {
            self.rejected_count += 1;
            self.publish_state(ctx, 0);
            ctx.address().do_send(RunCycle);
        }
    }
}

/// What applying one approved case came to.
enum ApplyOutcome {
    /// Gate passed, PR opened and recorded (`elevating`).
    Elevated(String),
    /// Not claimable now (claimed elsewhere, superseded, nothing signed).
    Skipped,
    /// It cannot be told now whether everybody may see what this case would
    /// publish: it stays `approved`, with the reason.
    Waits(String),
    /// The application failed (`failed`, with the reason); `true` when the
    /// EL++ gate blocked it. A case whose text is not published ends so too.
    Failed { gate: bool },
}

/// Apply every `approved` case of this panel found in the store, one at a
/// time, leaving those in `waiting` for a later drive. The store alone says
/// what is applied: a case is taken whichever path recorded its approval, and
/// one whose approval the store refused is not there to take.
async fn apply_approved<F: ForumReader>(
    applying: &Applying<'_, F>,
    waiting: &HashSet<String>,
) -> Vec<ApplyOutcome> {
    let approved =
        case_application::cases_in(applying.repo, CASE_PREFIX, CaseState::Approved).await;
    let mut outcomes = Vec::new();
    for case in approved.iter().filter(|c| !waiting.contains(&c.case_id)) {
        outcomes.push(applying.apply(case).await);
    }
    outcomes
}

impl Handler<Drive> for ElevationActor {
    type Result = ();

    /// Apply every `approved` case of this panel in the store
    /// (findings 3 and 4), one at a time.
    fn handle(&mut self, _msg: Drive, ctx: &mut Self::Context) {
        // Nothing is claimed before boot reconciliation has finished: its
        // end sends a drive.
        if !self.gate.may_drive() {
            return;
        }
        let Some(acsp) = self.acsp.clone() else {
            return;
        };
        if self.driving {
            self.drive_again = true;
            return;
        }
        self.driving = true;
        let repo = self.enrichment_repo.clone();
        let base_src = self.consistency_base.clone();
        let kg = self.kg_repo.clone();
        // A case that waits is looked at once a cycle: the drive runs every minute.
        let waiting = still_waiting(&mut self.waiting, std::time::Instant::now());
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                acsp.settle_parked_supersessions(&repo).await;
                // Cases the forum did not confirm that may be tried again are
                // released; while the forum cannot confirm anything for a
                // configuration reason nothing
                // is claimed.
                let may_claim =
                    case_application::prepare_drive(&repo, CASE_PREFIX, &acsp.forum()).await;
                let applying = Applying {
                    repo: &repo,
                    acsp: &acsp,
                    base: base_src,
                    look: &StoredGraph(kg),
                    forum: acsp.forum(),
                    authority: &|| acsp.decision_authority(),
                    pr: GitHubPRService::has_github_token().then(GitHubPRService::new),
                };
                let outcomes = if may_claim {
                    apply_approved(&applying, &waiting).await
                } else {
                    Vec::new()
                };
                let awaiting = case_application::cases_in(&repo, CASE_PREFIX, CaseState::Elevating)
                    .await
                    .len();
                (outcomes, awaiting)
            })
            .map(|(outcomes, awaiting), act, ctx| {
                act.driving = false;
                act.awaiting_merge = awaiting;
                let mut changed = false;
                for o in outcomes {
                    match o {
                        ApplyOutcome::Elevated(url) => {
                            act.elevated_count += 1;
                            act.last_pr_url = Some(url);
                            changed = true;
                        }
                        ApplyOutcome::Failed { gate } => {
                            if gate {
                                act.rejected_count += 1;
                            }
                            changed = true;
                        }
                        ApplyOutcome::Waits(case_id) => {
                            act.waiting.insert(case_id, std::time::Instant::now());
                        }
                        ApplyOutcome::Skipped => {}
                    }
                }
                if changed {
                    act.publish_state(ctx, 0);
                    ctx.address().do_send(RunCycle);
                }
                if std::mem::take(&mut act.drive_again) {
                    ctx.address().do_send(Drive);
                }
            }),
        );
    }
}

/// The cases of `waiting` that were looked at within the last cycle. The others
/// leave it: they are due.
fn still_waiting(
    waiting: &mut HashMap<String, std::time::Instant>,
    now: std::time::Instant,
) -> HashSet<String> {
    waiting.retain(|_, looked| now.duration_since(*looked) < CYCLE_INTERVAL);
    waiting.keys().cloned().collect()
}

/// The draft an elevation case holds (its body's `content`).
fn elevation_draft(p: &StoredProposal) -> Option<String> {
    p.proposal_json
        .get("content")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// What an application needs.
struct Applying<'a, F> {
    repo: &'a SqliteEnrichmentRepository,
    acsp: &'a AcspClient,
    base: Option<Arc<dyn OntologyRepository>>,
    look: &'a dyn Look,
    forum: F,
    authority: &'a dyn Fn() -> DecisionAuthority,
    /// `None` without a token.
    pr: Option<GitHubPRService>,
}

impl<F: ForumReader> Applying<'_, F> {
    /// Apply one approved case: claim and re-admit its signed approval
    /// ([`case_application::claim_for_application`]), run the GOV-7 EL++
    /// consistency gate over base ∪ draft, open the corpus pull request and
    /// record it (`elevating`). Every failure after the claim is `failed` with
    /// its reason; a gate block also records the gate's refusal (an unattributed
    /// row by `system:whelk-gate`, which moves nothing). Canon: no advisory
    /// write path — the gate fails closed.
    ///
    /// What goes out is the text that was signed, unchanged, or nothing: if not
    /// everybody may see it, by a look before and one directly before the pull
    /// request, the case fails for good and its class is proposed anew. Where
    /// nothing can be judged it waits.
    async fn apply(&self, case: &StoredProposal) -> ApplyOutcome {
        let (repo, acsp, case_id) = (self.repo, self.acsp, case.case_id.as_str());
        let judged = match self.judge(case).await {
            Ok(judged) => judged,
            Err(why) => return self.wait(case_id, &why).await,
        };
        let authority = (self.authority)();
        let (case, decision) = match case_application::claim_for_application(
            repo,
            case_id,
            &authority,
            |id| acsp.own_journaled_request(id),
            elevation_draft,
        )
        .await
        {
            Claimed::Ready { case, decision } => (case, decision),
            Claimed::NotClaimable => return ApplyOutcome::Skipped,
            Claimed::Failed => return ApplyOutcome::Failed { gate: false },
        };
        if judged.is_err() {
            return self.refuse(case_id).await;
        }
        let Some(PendingCase {
            label,
            file_path,
            draft,
            ..
        }) = recovered_case_body(&case)
        else {
            case_application::fail(repo, case_id, "the case body holds no draft or corpus path")
                .await;
            return ApplyOutcome::Failed { gate: false };
        };
        info!(
            "[Elevation] applying case {case_id} ('{label}'), approved by {} ({})",
            decision.signer,
            decision.approver_label.as_str()
        );
        if let Err(reason) = run_consistency_gate(self.base.clone(), &draft).await {
            let reason = format!("GOV-7 consistency gate blocked elevation: {reason}");
            // FR5.4 / DDD invariant 8: the gate is not the human; its refusal is
            // recorded under the reserved non-DID actor and moves nothing.
            if let Err(e) = repo
                .record_unsigned_decision(
                    &gate_reject_record(case_id, &reason),
                    UnsignedDecision::SystemRecord,
                )
                .await
            {
                warn!("[Elevation] gate-reject record failed for {case_id}: {e}");
            }
            case_application::fail(repo, case_id, &reason).await;
            return ApplyOutcome::Failed { gate: true };
        }
        let Some(pr) = &self.pr else {
            case_application::fail(
                repo,
                case_id,
                "no GitHub token (PRIVATE_REPO_GITHUB_PAT): the pull request cannot be opened; \
             configure the token, then retry",
            )
            .await;
            return ApplyOutcome::Failed { gate: false };
        };
        // I2, and the confirmation with the forum:
        // immediately before the pull request is requested, the forum is asked
        // about this case and the store once more; a supersession anywhere stops
        // it here, and a forum that cannot confirm it holds only this case.
        let note = match case_application::confirm_at_point_of_use(
            repo,
            case_id,
            &case,
            &self.forum,
            &authority,
            |id| acsp.own_journaled_request(id),
        )
        .await
        {
            PointOfUse::Stopped | PointOfUse::Held(_) => return ApplyOutcome::Skipped,
            PointOfUse::Failed => return ApplyOutcome::Failed { gate: false },
            proceed => proceed.note().map(str::to_string),
        };
        // The gate and the forum took their time.
        let sight = match self.look.look().await {
            Ok(sight) => sight,
            Err(why) => return self.wait(case_id, &why).await,
        };
        if sight.judge_case(&case).is_err() {
            return self.refuse(case_id).await;
        }
        // The class may have been written since it was proposed, under any
        // file name.
        let written = sight
            .has_class_page(&label, case.source_iri.as_deref())
            .then_some("a page for this class has been written since it was proposed");
        let agent_ctx = AgentContext {
            agent_id: format!("elevation-{}", slugify(&label)),
            agent_type: "elevation".into(),
            task_description: format!("ACSP-approved elevation of frontier concept '{label}'"),
            session_id: None,
            // FR2.4 (EXP-AC-002): no model produced a confidence for this
            // elevation, so it has none. Absence renders as absence.
            confidence: None,
            user_id: "acsp-governance".into(),
        };
        match pr
            .open_owned_pull_request(
                &PrOwner::Case(case_id.to_string()),
                &file_path,
                &draft,
                &format!("feat(ontology): elevate '{label}' (draft)"),
                &format!(
                    "Draft Class page for frontier concept **{label}**, approved \
                 via the forum governance panel (ACSP case `{case_id}`, signed decision \
                 `{}`) and cleared by the EL++ consistency gate. Definition is a draft — \
                 refine during PR review.\n\n🤖 Generated by Claude Code",
                    decision.event_id
                ),
                &agent_ctx,
                written,
            )
            .await
        {
            Ok(url) => {
                match repo
                    .mark_elevating_noted(case_id, &url, note.as_deref())
                    .await
                {
                    Ok(true) => info!("[Elevation] PR created: {url} (case {case_id} elevating)"),
                    Ok(false) => {
                        warn!(
                            "[Elevation] PR {url} opened but case {case_id} was no longer applying"
                        )
                    }
                    Err(e) => {
                        error!("[Elevation] PR {url} opened but not recorded on {case_id}: {e}")
                    }
                }
                ApplyOutcome::Elevated(url)
            }
            Err(PrError::BaseUnread(why)) => {
                warn!("[Elevation] case {case_id} not applied yet: {why}");
                case_application::wait(repo, case_id, case_application::BASE_UNREAD).await;
                ApplyOutcome::Waits(case_id.to_string())
            }
            Err(PrError::PageExists(why)) => {
                case_application::fail(repo, case_id, &why).await;
                ApplyOutcome::Failed { gate: false }
            }
            Err(PrError::Failed(e)) => {
                case_application::fail(
                    repo,
                    case_id,
                    &format!(
                        "pull request creation failed: {e}; the outcome upstream may be unknown, \
                     check the corpus repository before retrying"
                    ),
                )
                .await;
                ApplyOutcome::Failed { gate: false }
            }
        }
    }

    /// Whether everybody may see the text of `case` as it was signed; `Err` if
    /// that cannot be told now.
    async fn judge(&self, case: &StoredProposal) -> Result<Result<(), Unseen>, String> {
        let sight = self.look.look().await?;
        Ok(sight.judge_case(case))
    }

    async fn wait(&self, case_id: &str, why: &str) -> ApplyOutcome {
        warn!("[Elevation] approved cases wait: {why}");
        case_application::wait(self.repo, case_id, NOT_NOW).await;
        ApplyOutcome::Waits(case_id.to_string())
    }

    /// The text is not published. The approval stays on record, and the cycle
    /// proposes the class as a new case.
    async fn refuse(&self, case_id: &str) -> ApplyOutcome {
        match self.repo.close_to_propose_anew(case_id, NOT_NOW).await {
            Ok(_) => info!("[Elevation] an approved case is not published: {NOT_NOW}"),
            Err(e) => warn!("[Elevation] the end of an approved case is not recorded: {e}"),
        }
        ApplyOutcome::Failed { gate: false }
    }
}

impl Handler<PollPrs> for ElevationActor {
    type Result = ();

    /// GOV-2: poll the pull requests of every `elevating` case in the store
    /// (the URL is durable, so this survives a restart, finding 7).
    fn handle(&mut self, _msg: PollPrs, ctx: &mut Self::Context) {
        let Some(acsp) = self.acsp.clone() else {
            return;
        };
        if self.polling {
            return;
        }
        self.polling = true;
        let repo = self.enrichment_repo.clone();
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move { PR_POLL.run(&repo, &acsp).await }).map(
                |open, act, _ctx| {
                    act.polling = false;
                    act.awaiting_merge = open;
                },
            ),
        );
    }
}

impl ElevationActor {
    fn publish_state(&self, ctx: &mut Context<Self>, frontier_size: usize) {
        let Some(acsp) = self.acsp.clone() else {
            return;
        };
        let state = self.state_snapshot(frontier_size);
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                if let Err(e) = acsp.publish(&build_panel_state(PANEL_ID, &state)).await {
                    warn!("[Elevation] panel state publish failed: {e}");
                }
            })
            .map(|_, _, _| ()),
        );
    }
}

/// The record of a rejection the EL++ consistency gate produced: decided by
/// the reserved non-DID actor `system:whelk-gate`, unattributed, carrying no
/// signed event (FR5.4 / DDD invariant 8: the gate is not a human). Recorded
/// as a [`UnsignedDecision::SystemRecord`]: it moves nothing; the case moves
/// to `failed` with the gate's reason.
fn gate_reject_record(case_id: &str, reason: &str) -> StoredDecision {
    StoredDecision {
        case_id: case_id.to_string(),
        outcome: "reject".into(),
        attributed: false,
        broker_pubkey: Some(SYSTEM_WHELK_GATE.to_string()),
        reasoning: Some(reason.to_string()),
        writeback_triggered: false,
        writeback_committed: false,
        activity_urn: crate::uri::execution(&format!(
            "elevation-decide:{case_id}:reject:{SYSTEM_WHELK_GATE}:local:{}",
            now_ms()
        )),
        proposal_urn: None,
        owner_did: None,
        decided_at_ms: now_ms(),
        ..Default::default()
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// Open a case: INSERT the row first
/// (`pending`, no request id; a row already under the id, in any status, is
/// refused and nothing is published), THEN publish the signed request, THEN
/// stamp its id on the case (with the unconfirmed marker when the relay could
/// not confirm it holds the request). Two
/// concurrent proposals of one id cannot both
/// publish: the second insert fails. A publish that fails, including a forum
/// that answers `OK false` because it did not take the case, closes the row
/// as `publish_failed` with that reason and is surfaced; nothing is stamped.
async fn open_case_durably<F, Fut>(
    repo: &SqliteEnrichmentRepository,
    spec: &CaseSpec,
    mut pending: PendingCase,
    publish: F,
) -> Result<PendingCase, String>
where
    F: FnOnce(crate::services::acsp::events::UnsignedAcspEvent) -> Fut,
    Fut: std::future::Future<Output = Result<RequestPublication, String>>,
{
    pending.request_event_id = None;
    match repo
        .open_case(&ElevationActor::pending_proposal(spec, &pending))
        .await
    {
        Ok(()) => {}
        Err(EnrichmentStoreError::CaseExists { case_id, status }) => {
            return Err(format!(
                "case {case_id} already exists ('{status}'); a case is never reopened in place"
            ))
        }
        Err(e) => {
            return Err(format!(
                "case {} not stored: {e}; nothing published",
                spec.case_id
            ))
        }
    }
    let (request_id, unconfirmed) = match publish(build_action_request(spec)).await {
        Ok(p) => (p.event_id.to_ascii_lowercase(), p.unconfirmed),
        Err(e) => {
            let reason = format!("the signed request was not taken: {e}");
            if let Err(se) = repo.mark_publish_failed(&spec.case_id, &reason).await {
                warn!(
                    "[Elevation] publish failure of {} not recorded: {se}",
                    spec.case_id
                );
            }
            return Err(format!(
                "case {} closed as publish_failed: {reason}",
                spec.case_id
            ));
        }
    };
    // An unconfirmed request is stamped in the same
    // transaction as its marker: bound, counted against the budget,
    // re-checked until confirmed or the bound closes it.
    let stamped = match unconfirmed.as_deref() {
        None => repo.stamp_request(&spec.case_id, &request_id).await,
        Some(why) => {
            repo.stamp_unconfirmed_request(&spec.case_id, &request_id, why)
                .await
        }
    };
    match stamped {
        Ok(true) => {
            pending.request_event_id = Some(request_id);
            Ok(pending)
        }
        Ok(false) => Err(format!(
            "case {} moved before its request {request_id} was recorded; it cannot be decided",
            spec.case_id
        )),
        Err(e) => Err(format!(
            "request {request_id} published but not recorded on case {}: {e}; it cannot be decided",
            spec.case_id
        )),
    }
}

/// The working-set shape of a stored case body (draft, path, label),
/// whatever its status: what an application applies.
fn recovered_case_body(p: &StoredProposal) -> Option<PendingCase> {
    let mut pending_only = p.clone();
    pending_only.status = CaseState::Pending.as_str().into();
    recovered_case(&pending_only)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actors::elevation_sight::NO_RECORD;

    /// The key a draft is signed for in these tests.
    const DRAFT_AUTHOR: &str =
        "did:nostr:abababababababababababababababababababababababababababababababab";
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::graph::GraphData;
    use visionclaw_domain::models::node::Node;
    use visionclaw_domain::utils::withheld_names::{WithheldNames, WithheldPage};

    /// `graph` as everybody may see it, with no unpublished pages beside it.
    fn seen(graph: GraphData) -> Everybody {
        Everybody::of(&Arc::new(graph), Arc::new(WithheldNames::complete([]))).unwrap()
    }

    /// What each look finds, in turn; the last stays. `None`: there is no
    /// complete record of the unpublished pages.
    struct Views(std::sync::Mutex<(Vec<Option<Arc<Everybody>>>, usize)>);

    impl Views {
        fn of<V: Into<Option<Everybody>>>(views: impl IntoIterator<Item = V>) -> Self {
            let views = views.into_iter().map(|v| v.into().map(Arc::new));
            Self(std::sync::Mutex::new((views.collect(), 0)))
        }

        fn looks(&self) -> usize {
            self.0.lock().unwrap().1
        }
    }

    #[async_trait::async_trait]
    impl Look for Views {
        async fn look(&self) -> Result<Arc<Everybody>, String> {
            let mut views = self.0.lock().unwrap();
            views.1 += 1;
            let view = views.0[(views.1 - 1).min(views.0.len() - 1)].clone();
            view.ok_or_else(|| NO_RECORD.to_string())
        }
    }

    /// What leaves the server, from a stored case to the pull request and
    /// from the graph to the request, while pages are withdrawn and come back.
    mod what_goes_out {
        use super::*;
        use crate::services::acsp::client::test_support::{
            client, intake, journal_request, ws_relay_shared, ForumRelay,
        };
        use crate::services::acsp::forum_confirmation::test_forum::{serve_api, Forum};
        use crate::services::acsp::forum_confirmation::{ForumHealth, LiveForum};
        use crate::services::github_pr_service::tests::{fake, fake_base};
        use crate::services::signed_decision::{AgentOnlyPolicy, ApproverRoster};
        use nostr_sdk::prelude::*;
        use std::sync::Mutex;

        const NOW: u64 = 2_000_000;

        /// `Tide Table` and `Moon Phase`, which nobody has written, are
        /// pointed at by `Harbour`, `Quay` and a page nobody may see. `without`
        /// are not public either.
        fn view(without: &[&str]) -> Everybody {
            let mut nodes = vec![
                node(1, "Tide Table", "owl_class", false, None),
                node(2, "Moon Phase", "owl_class", false, None),
            ];
            let pages = [
                (3, "Harbour"),
                (4, "Quay"),
                (5, "Qzplan"),
                (6, "Moon Phase"),
            ];
            for (id, label) in pages {
                let open = !without.contains(&label);
                if label == "Moon Phase" && open {
                    continue;
                }
                let mut page = node(id, label, "page", true, Some("ports"));
                let public = open && label != "Qzplan";
                page.metadata.insert("public".into(), public.to_string());
                nodes.push(page);
            }
            seen(GraphData {
                nodes,
                edges: vec![edge(3, 1), edge(4, 1), edge(5, 1), edge(3, 2), edge(5, 2)],
                ..Default::default()
            })
        }

        /// What [`view`] shows of the class.
        fn tide_table() -> FrontierCandidate {
            FrontierCandidate {
                label: "Tide Table".into(),
                degree: 2,
                domain: "ports".into(),
                referenced_by: vec!["Harbour".into(), "Quay".into()],
            }
        }

        struct World {
            _dir: tempfile::TempDir,
            journal: std::path::PathBuf,
            repo: Arc<SqliteEnrichmentRepository>,
            acsp: AcspClient,
            panel: Keys,
            human: Keys,
            api: String,
            forum: Arc<Mutex<Forum>>,
            relay: Arc<Mutex<ForumRelay>>,
            relay_url: String,
        }

        impl World {
            async fn new() -> Self {
                let dir = tempfile::tempdir().unwrap();
                let journal = dir.path().join("acsp-requests");
                std::fs::create_dir_all(&journal).unwrap();
                let file = dir.path().join("cases.sqlite3");
                let (panel, human) = (Keys::generate(), Keys::generate());
                let relay = Arc::new(Mutex::new(ForumRelay::default()));
                let (relay_url, _, _) = ws_relay_shared(relay.clone(), None).await;
                let forum = Arc::new(Mutex::new(Forum::default()));
                Self {
                    repo: Arc::new(SqliteEnrichmentRepository::open(&file).await.unwrap()),
                    acsp: client(&panel, &relay_url, &journal).await,
                    api: serve_api(forum.clone()).await,
                    _dir: dir,
                    journal,
                    panel,
                    human,
                    forum,
                    relay,
                    relay_url,
                }
            }

            /// The case of `Tide Table`, approved by a person. An `old` one is
            /// from before the rule.
            async fn approved(&self, old: bool) -> StoredProposal {
                self.approved_of(old, tide_table()).await
            }

            async fn approved_of(&self, old: bool, class: FrontierCandidate) -> StoredProposal {
                let (case, request) = self.open(old, class).await;
                let (id, request_id) = (&case.case_id, request.id.to_hex());
                assert!(self.repo.stamp_request(id, &request_id).await.unwrap());
                assert!(self.sign(id, &request).await);
                self.case(id).await
            }

            /// A stored case with its signed request in the journal.
            async fn open(&self, old: bool, class: FrontierCandidate) -> (StoredProposal, Event) {
                self.open_with_parents(old, class, &[]).await
            }

            async fn open_with_parents(
                &self,
                old: bool,
                class: FrontierCandidate,
                parents: &[&str],
            ) -> (StoredProposal, Event) {
                let priority = ActionPriority::Medium;
                let (mut spec, mut pending) =
                    ElevationActor::case_for(&class, DRAFT_AUTHOR, None, priority, 1, None);
                if !parents.is_empty() {
                    let links = parents
                        .iter()
                        .map(|iri| format!("  - \"[[{iri}]]\"\n"))
                        .collect::<String>();
                    pending.draft =
                        pending
                            .draft
                            .replacen("---\n", &format!("---\nis-a:\n{links}"), 1);
                    spec.request.fields[DRAFT_DIGEST_FIELD] = json!(draft_digest(&pending.draft));
                }
                let mut case = ElevationActor::pending_proposal(&spec, &pending);
                if old {
                    case.proposal_json.as_object_mut().unwrap().remove(SEEN_BY);
                }
                self.repo.open_case(&case).await.unwrap();
                let request = build_action_request(&spec);
                let tags = request.tags.iter().map(|t| Tag::parse(t).unwrap());
                let request = EventBuilder::new(Kind::Custom(request.kind), &request.content)
                    .tags(tags)
                    .custom_created_at(Timestamp::from(NOW - 100))
                    .sign_with_keys(&self.panel)
                    .unwrap();
                journal_request(&self.journal, &request);
                (case, request)
            }

            /// A person approves `request`. Whether the approval was taken.
            async fn sign(&self, id: &str, request: &Event) -> bool {
                let reasoning = "Checked against the source.";
                self.decide(id, request, reasoning).await.is_some()
            }

            async fn decide(
                &self,
                id: &str,
                request: &Event,
                reasoning: &str,
            ) -> Option<CaseDecision> {
                let approval = json!({"action": "approve", "reasoning": reasoning});
                let approval = EventBuilder::new(Kind::Custom(31403), approval.to_string())
                    .tags([Tag::identifier(id), Tag::event(request.id)])
                    .custom_created_at(Timestamp::from(NOW - 50))
                    .sign_with_keys(&self.human)
                    .unwrap();
                self.forum.lock().unwrap().project(&approval);
                self.relay.lock().unwrap().store(approval.clone());
                let intake = intake(
                    &self.journal,
                    &self.panel,
                    CASE_PREFIX,
                    Some(self.repo.clone()),
                    self.roster(),
                    AgentOnlyPolicy::refused(),
                    NOW,
                );
                intake.accept_for_test(&approval).await
            }

            fn roster(&self) -> ApproverRoster {
                ApproverRoster::parse(&self.human.public_key().to_hex()).unwrap()
            }

            async fn case(&self, id: &str) -> StoredProposal {
                self.repo.get(id).await.unwrap().unwrap()
            }

            /// Apply `case` with what `look` finds: its status after it, the
            /// last reason, and what the corpus repository was sent.
            async fn apply(&self, case: &StoredProposal, look: &Views) -> (String, String, String) {
                let (pr, sent) = fake();
                self.apply_to((pr, &sent), case, look).await
            }

            async fn apply_to(
                &self,
                target: (GitHubPRService, &dyn Fn() -> Vec<serde_json::Value>),
                case: &StoredProposal,
                look: &Views,
            ) -> (String, String, String) {
                self.apply_with_base(target, case, look, Some(probe_base(false).await))
                    .await
            }

            /// One drive of the actor over the store: the number of requests
            /// the corpus repository was sent.
            async fn drive(&self) -> usize {
                let (pr, sent) = fake();
                let look = Views::of([view(&[])]);
                let base = Some(probe_base(false).await);
                self.run((pr, &sent), None, &look, base).await;
                sent().len()
            }

            async fn apply_with_base(
                &self,
                target: (GitHubPRService, &dyn Fn() -> Vec<serde_json::Value>),
                case: &StoredProposal,
                look: &Views,
                base: Option<Arc<dyn OntologyRepository>>,
            ) -> (String, String, String) {
                self.run(target, Some(case), look, base).await
            }

            async fn run(
                &self,
                (pr, sent): (GitHubPRService, &dyn Fn() -> Vec<serde_json::Value>),
                case: Option<&StoredProposal>,
                look: &Views,
                base: Option<Arc<dyn OntologyRepository>>,
            ) -> (String, String, String) {
                let relay = Client::new(Keys::generate());
                relay.add_relay(&self.relay_url).await.unwrap();
                relay.connect().await;
                let http = reqwest::Client::builder().no_proxy().build().unwrap();
                let secret = self.panel.secret_key().to_secret_bytes();
                let applying = Applying {
                    repo: &self.repo,
                    acsp: &self.acsp,
                    base,
                    look,
                    forum: LiveForum::new(
                        Some(&self.api),
                        http,
                        secret,
                        relay,
                        ForumHealth::default(),
                    ),
                    authority: &|| DecisionAuthority {
                        roster: self.roster(),
                        agent_keys: [self.panel.public_key().to_hex()].into_iter().collect(),
                        policy: AgentOnlyPolicy::refused(),
                        now_s: NOW,
                    },
                    pr: Some(pr),
                };
                match case {
                    Some(case) => drop(applying.apply(case).await),
                    // What the actor's drive does: take whatever is approved.
                    None => drop(apply_approved(&applying, &HashSet::new()).await),
                }
                let Some(case) = case else {
                    let sent = sent().iter().map(texts_of).collect::<Vec<_>>();
                    return (String::new(), String::new(), sent.join("\n"));
                };
                let log = self.repo.transitions_for(&case.case_id).await.unwrap();
                let reason = log.last().unwrap().reason.clone().unwrap_or_default();
                let texts: Vec<String> = sent().iter().map(texts_of).collect();
                (
                    self.case(&case.case_id).await.status,
                    reason,
                    texts.join("\n"),
                )
            }
        }

        /// Every text in `value`, as it was written.
        fn texts_of(value: &serde_json::Value) -> String {
            match value {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Array(a) => {
                    a.iter().map(texts_of).collect::<Vec<_>>().join("\n")
                }
                serde_json::Value::Object(o) => {
                    o.values().map(texts_of).collect::<Vec<_>>().join("\n")
                }
                _ => String::new(),
            }
        }

        #[actix_rt::test]
        async fn gate_failure_preserves_approval_and_retry_checks_the_gate_again() {
            let world = World::new().await;
            let (pending, request) = world
                .open_with_parents(false, tide_table(), &["urn:test:A", "urn:test:B"])
                .await;
            let id = pending.case_id;
            assert!(world
                .repo
                .stamp_request(&id, &request.id.to_hex())
                .await
                .unwrap());
            assert!(world.sign(&id, &request).await);
            let mut case = world.case(&id).await;
            for _ in 0..2 {
                let (pr, sent) = fake();
                let (status, reason, _) = world
                    .apply_with_base(
                        (pr, &sent),
                        &case,
                        &Views::of([view(&[])]),
                        Some(probe_base(true).await),
                    )
                    .await;
                assert_eq!(status, "failed", "{reason}");
                assert!(reason.contains("WHELK_INCONSISTENT"), "{reason}");
                assert!(sent().is_empty());
                let decisions = world.repo.decisions_for(&id).await.unwrap();
                assert_eq!(decisions.iter().filter(|d| d.attributed).count(), 1);
                assert!(decisions.iter().any(
                    |d| !d.attributed && d.broker_pubkey.as_deref() == Some(SYSTEM_WHELK_GATE)
                ));
                let (code, body) =
                    crate::handlers::enrichment_proposals_handler::retry_application_body(
                        &world.repo,
                        &id,
                        "tester",
                    )
                    .await;
                assert_eq!(code, actix_web::http::StatusCode::OK, "{body}");
                assert_eq!(body["status"], "approved");
                case = world.case(&id).await;
            }
            let (status, reason, _) = world.apply(&case, &Views::of([view(&[])])).await;
            assert_eq!(status, "elevating", "{reason}");
        }

        /// An approval the store refuses, here because the case was closed
        /// before it arrived, opens no pull request.
        #[actix_rt::test]
        async fn an_approval_the_store_refuses_opens_no_pull_request() {
            let world = World::new().await;
            let (pending, request) = world.open(false, tide_table()).await;
            let id = pending.case_id;
            let request_id = request.id.to_hex();
            assert!(world.repo.stamp_request(&id, &request_id).await.unwrap());
            assert!(world.repo.expire_if_pending(&id).await.unwrap());
            assert!(!world.sign(&id, &request).await, "the approval was taken");
            assert_eq!(world.drive().await, 0);
            assert_eq!(world.case(&id).await.status, "expired");
            assert!(world.repo.decisions_for(&id).await.unwrap().is_empty());
        }

        /// An approval recorded by the relay intake before the actor holds
        /// anything about the case is applied: a drive takes it from the store.
        #[actix_rt::test]
        async fn a_drive_applies_an_approval_the_intake_recorded() {
            let world = World::new().await;
            let id = world.approved(false).await.case_id;
            assert!(world.drive().await > 0);
            assert_eq!(world.case(&id).await.status, "elevating");
        }

        /// The same for a signed approval sent to the decide routes, which the
        /// relay intake then skips as already recorded.
        #[actix_rt::test]
        async fn a_drive_applies_an_approval_the_decide_route_recorded() {
            use crate::handlers::enrichment_proposals_handler::{
                admit_decision, decide_core, BrokerDecisionRequest,
            };
            let world = World::new().await;
            let (pending, request) = world.open(false, tide_table()).await;
            let id = pending.case_id;
            let request_id = request.id.to_hex();
            assert!(world.repo.stamp_request(&id, &request_id).await.unwrap());
            let approval = json!({"action": "approve", "reasoning": "Checked against the source."});
            let approval = EventBuilder::new(Kind::Custom(31403), approval.to_string())
                .tags([Tag::identifier(&id), Tag::event(request.id)])
                .custom_created_at(Timestamp::from(NOW - 50))
                .sign_with_keys(&world.human)
                .unwrap();
            world.forum.lock().unwrap().project(&approval);
            world.relay.lock().unwrap().store(approval.clone());
            let body: BrokerDecisionRequest = serde_json::from_value(json!({
                "signed_decision": approval,
                "signed_request": request,
            }))
            .unwrap();
            let stored = world.case(&id).await;
            let admitted = admit_decision(&id, body, Some(&stored), |_| None, &world.roster())
                .map_err(|r| r.status)
                .unwrap();
            let oxi = tempfile::tempdir().unwrap();
            let ontology =
                crate::adapters::oxigraph_ontology_repository::OxigraphOntologyRepository::open(
                    &oxi.path().join("oxi"),
                )
                .await
                .unwrap();
            assert!(decide_core(&id, admitted, &world.repo, &ontology)
                .await
                .is_ok());
            assert_eq!(world.case(&id).await.status, "approved");
            assert!(world.drive().await > 0);
            assert_eq!(world.case(&id).await.status, "elevating");
        }

        /// What is published is what was signed, byte for byte.
        #[actix_rt::test]
        async fn an_approved_text_is_applied_to_the_letter() {
            for old in [true, false] {
                let world = World::new().await;
                let case = world.approved(old).await;
                let (status, reason, sent) = world.apply(&case, &Views::of([view(&[])])).await;
                assert_eq!(status, "elevating", "{reason}");
                let draft = case.proposal_json["content"].as_str().unwrap();
                assert!(sent.contains(draft), "{sent}");
                let trailer = format!("Draft-SHA256: {}", draft_digest(draft));
                assert!(sent.contains(&trailer), "{sent}");
            }
        }

        fn withdrawn(page: &str) -> Everybody {
            let mut g = GraphData::default();
            g.nodes = vec![
                node(1, "Tide Table", "owl_class", false, None),
                node(3, "Harbour", "page", true, Some("ports")),
            ];
            g.edges = vec![edge(3, 1)].into();
            let withheld = WithheldPage {
                path: format!("working/{page}.md"),
                ..Default::default()
            };
            let record = Arc::new(WithheldNames::complete([&withheld]));
            Everybody::of(&Arc::new(g), record).unwrap()
        }

        /// A text that not everybody may see is never published, also not when
        /// it could be later. Its approval stays, and its class is proposed as
        /// a new case that names the old one.
        #[actix_rt::test]
        async fn a_text_not_for_everybody_ends_its_case_and_a_new_one_is_proposed() {
            let class = |degree: usize, domain: &str| FrontierCandidate {
                degree,
                domain: domain.into(),
                ..tide_table()
            };
            for (old, class, now) in [
                (true, tide_table(), withdrawn("Quay")),
                (false, tide_table(), withdrawn("Quay")),
                (false, tide_table(), withdrawn("Tide Table")),
                (true, class(2, "qzdomain"), view(&[])),
                (true, class(5, "ports"), view(&[])),
            ] {
                let world = World::new().await;
                let case = world.approved_of(old, class).await;
                let id = case.case_id.as_str();
                let (now, later) = (Views::of([now]), Views::of([view(&[])]));
                let (status, reason, sent) = world.apply(&case, &now).await;
                let ended = (status.as_str(), reason.as_str(), sent.as_str());
                assert_eq!(ended, ("failed", NOT_NOW, ""));
                let approval = world.repo.signed_approval_event(id).await.unwrap();
                assert!(matches!(approval, Some((_, Some(_)))), "{approval:?}");

                let log = world.repo.transitions_for(id).await.unwrap();
                let refusal = world.repo.retry_refusal(id).await.unwrap().unwrap();
                assert_eq!(refusal.0, "to_be_proposed_anew");
                assert!(!world.repo.retry_application(id, "ada").await.unwrap());
                let (status, _, sent) = world.apply(&case, &later).await;
                assert_eq!((status.as_str(), sent.as_str()), ("failed", ""));
                assert_eq!(world.repo.transitions_for(id).await.unwrap(), log);

                let requests = Mutex::new(Vec::new());
                let publish = |ev: crate::services::acsp::events::UnsignedAcspEvent| {
                    requests.lock().unwrap().push(ev.content.clone());
                    async move { Ok::<_, String>(taken(&ev)) }
                };
                let stored = world.repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
                let labels = labels_anew(&stored, &*later.look().await.unwrap());
                assert_eq!(labels, ["Tide Table"]);
                let none = HashMap::new();
                let opened = propose(
                    &world.repo,
                    &later,
                    labels,
                    &none,
                    &stored,
                    5,
                    (DRAFT_AUTHOR, publish),
                )
                .await;
                assert_eq!(opened, ["vc-elev-tide-table--2"]);
                let request = requests.lock().unwrap().concat();
                assert!(
                    request.contains(r#""replaces":"vc-elev-tide-table""#),
                    "{request}"
                );
                assert!(
                    request.contains("takes the place of vc-elev-tide-table,"),
                    "{request}"
                );
                let new = world.case(&opened[0]).await;
                let draft = new.proposal_json["content"].as_str().unwrap();
                assert!(
                    draft.contains("referenced by 2 graph relationships"),
                    "{draft}"
                );
                let stored = world.repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
                assert!(labels_anew(&stored, &*later.look().await.unwrap()).is_empty());
                assert!(proposed_bases(&stored).contains("vc-elev-tide-table"));
            }
        }

        /// While the name is that of a page not everybody may see, there is no
        /// new case either.
        #[actix_rt::test]
        async fn a_class_that_cannot_be_named_is_not_proposed_anew_yet() {
            let world = World::new().await;
            let case = world.approved(false).await;
            world
                .apply(&case, &Views::of([withdrawn("Tide Table")]))
                .await;
            let stored = world.repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
            assert!(labels_anew(&stored, &withdrawn("Tide Table")).is_empty());
            assert_eq!(labels_anew(&stored, &withdrawn("Quay")), ["Tide Table"]);
        }

        /// An open case from before the rule is closed before anybody signs it;
        /// one made by the rule stays open.
        #[actix_rt::test]
        async fn an_older_open_case_makes_room_before_it_is_signed() {
            for old in [true, false] {
                let world = World::new().await;
                let (case, request) = world.open(old, tide_table()).await;
                let id = case.case_id.as_str();
                let request_id = request.id.to_hex();
                assert!(world.repo.stamp_request(id, &request_id).await.unwrap());
                let look = Views::of([None::<Everybody>]);
                let now_s = now_ms() / 1000;
                assert!(reconcile_store(&world.repo, Some(&world.acsp), &look, now_s).await);
                let told = world.relay.lock().unwrap().events.len();
                assert_eq!(told, usize::from(old));
                assert_eq!(world.sign(id, &request).await, !old);
                let status = if old { "expired" } else { "approved" };
                assert_eq!(world.case(id).await.status, status);
                let stored = world.repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
                assert_eq!(labels_anew(&stored, &view(&[])).len(), usize::from(old));
                assert_eq!(proposed_bases(&stored).is_empty(), old);
                assert_eq!(close_older(&world.repo, &world.acsp, &look).await, Ok(0));
            }
        }

        /// A case approved after someone wrote the page writes nothing over it:
        /// the base branch holds it, or the graph has an authored class page of
        /// that name in another file. An unreadable base branch keeps the
        /// approval for a later try.
        #[actix_rt::test]
        async fn an_approval_of_a_class_written_meanwhile_opens_no_pull_request() {
            let body_path = |case: &StoredProposal| recovered_case_body(case).unwrap().file_path;
            let world = World::new().await;
            let case = world.approved(false).await;
            let path = body_path(&case);
            let look = Views::of([view(&[])]);

            let (pr, sent) = fake_base(&[], Some(503));
            let (status, reason, _) = world.apply_to((pr, &sent), &case, &look).await;
            assert_eq!(
                (status.as_str(), reason.as_str()),
                ("approved", case_application::BASE_UNREAD)
            );
            assert!(sent().is_empty());

            let (pr, sent) = fake_base(&[&path], None);
            let (status, reason, _) = world.apply_to((pr, &sent), &case, &look).await;
            assert_eq!(status, "failed", "{reason}");
            assert!(reason.contains("already at"), "{reason}");
            assert!(sent().is_empty());

            let world = World::new().await;
            let case = world.approved(false).await;
            let mut written = node(9, "Tide Table", "ontology_node", true, Some("ports"));
            written
                .metadata
                .insert("source_file".into(), "Tides.md".into());
            let mut quay = node(4, "Quay", "page", true, Some("ports"));
            quay.metadata.insert("public".into(), "true".into());
            let graph = seen(GraphData {
                nodes: vec![written, quay],
                ..Default::default()
            });
            let (pr, sent) = fake();
            let (status, reason, _) = world
                .apply_to((pr, &sent), &case, &Views::of([graph]))
                .await;
            assert_eq!(status, "failed", "{reason}");
            assert!(reason.contains("has been written since"), "{reason}");
            assert!(sent().is_empty());
        }

        /// The pull request of an attempt that a restart cut short is on its
        /// branch, and the next attempt finds it.
        #[actix_rt::test]
        async fn a_second_attempt_finds_the_branch_of_the_first() {
            for old in [true, false] {
                let world = World::new().await;
                let case = world.approved(old).await;
                let id = case.case_id.as_str();
                let body = recovered_case_body(&case).unwrap();
                let earlier = case_lifecycle::ProcessMarker::fresh(1);
                assert!(world.repo.claim_application_as(id, &earlier).await.unwrap());
                let (pr, sent) = fake();
                let agent = AgentContext {
                    agent_id: "a".into(),
                    agent_type: "elevation".into(),
                    task_description: "t".into(),
                    session_id: None,
                    confidence: None,
                    user_id: "u".into(),
                };
                let owner = PrOwner::Case(id.into());
                let (path, draft) = (&body.file_path, &body.draft);
                let first = pr.open_owned_pull_request(&owner, path, draft, "t", "b", &agent, None);
                let first = first.await.unwrap();
                let failed = case_application::fail_interrupted(&world.repo, CASE_PREFIX).await;
                assert_eq!(failed, Ok(1));
                assert!(world.repo.retry_application(id, "ada").await.unwrap());

                let look = Views::of([view(&[])]);
                let before = sent().len();
                let (status, reason, _) = world.apply_to((pr, &sent), &case, &look).await;
                assert_eq!(status, "elevating", "{reason}");
                let url = world.repo.pull_request_of(id).await.unwrap();
                assert_eq!(url, Some(first));
                assert_eq!(sent().len(), before, "nothing is written a second time");
            }
        }

        /// The view says the same of a case that waits and of none proposed,
        /// and a case that goes on waiting adds nothing to its log.
        #[actix_rt::test]
        async fn without_a_record_of_the_unpublished_pages_an_approved_case_waits_and_says_so() {
            use crate::handlers::enrichment_proposals_handler::lifecycle_status_body;
            for old in [true, false] {
                let world = World::new().await;
                let case = world.approved(old).await;
                let id = case.case_id.as_str();
                // None at the first look, or gone while it was being applied.
                for (n, (first, second)) in
                    [(true, true), (false, true), (false, true), (true, true)]
                        .into_iter()
                        .enumerate()
                {
                    let at = |none: bool| (!none).then(|| view(&[]));
                    let look = Views::of([at(first), at(second)]);
                    let (status, reason, sent) = world.apply(&case, &look).await;
                    let waits = (status.as_str(), reason.as_str(), sent.as_str());
                    assert_eq!(waits, ("approved", NOT_NOW, ""));
                    assert_eq!(look.looks(), if first { 1 } else { 2 });
                    let log = world.repo.transitions_for(id).await.unwrap();
                    let rows = log
                        .iter()
                        .filter(|t| t.cause == "waiting" || t.cause == "claim");
                    assert_eq!(rows.count(), 1, "{n}: {log:?}");
                }
                let shown = lifecycle_status_body(&world.repo).await.unwrap();
                assert_eq!(
                    shown["awaiting_application"][0]["reason"], NOT_NOW,
                    "{shown}"
                );
                assert_eq!(shown["nothing_proposed"], json!(null));
                let none = Views::of([None::<Everybody>]);
                assert!(look_to_propose(&world.repo, &none).await.is_none());
                let shown = lifecycle_status_body(&world.repo).await.unwrap();
                assert_eq!(shown["nothing_proposed"], NOT_NOW);
                let look = Views::of([view(&[])]);
                assert!(look_to_propose(&world.repo, &look).await.is_some());
                let shown = lifecycle_status_body(&world.repo).await.unwrap();
                assert_eq!(shown["nothing_proposed"], json!(null));
                let (status, reason, _) = world.apply(&case, &look).await;
                assert_eq!(status, "elevating", "{reason}");
            }
        }

        /// A page is withdrawn after the first look.
        #[actix_rt::test]
        async fn there_is_a_look_directly_before_the_pull_request() {
            for old in [true, false] {
                let world = World::new().await;
                let case = world.approved(old).await;
                let look = Views::of([view(&[]), view(&["Quay"])]);
                let (status, reason, sent) = world.apply(&case, &look).await;
                let ended = (status.as_str(), reason.as_str(), sent.as_str());
                assert_eq!(ended, ("failed", NOT_NOW, ""));
                assert_eq!(look.looks(), 2);
            }
        }

        /// Of two requests that the relay may not have, the second is judged
        /// after the first was sent, by what is there then.
        #[actix_rt::test]
        async fn there_is_a_look_directly_before_each_request_sent_again() {
            let world = World::new().await;
            let moon = FrontierCandidate {
                label: "Moon Phase".into(),
                degree: 1,
                domain: "ports".into(),
                referenced_by: vec!["Harbour".into()],
            };
            for class in [tide_table(), moon] {
                let (case, request) = world.open(false, class).await;
                let (id, request) = (&case.case_id, request.id.to_hex());
                let stamped = world
                    .repo
                    .stamp_unconfirmed_request(id, &request, "no answer");
                assert!(stamped.await.unwrap());
            }
            let look = Views::of([view(&[]), view(&[]), view(&["Harbour", "Quay"])]);
            let now_s = now_ms() / 1000;
            let upkeep = maintain_pending(&world.repo, &world.acsp, now_s, Some(&look)).await;
            let (_, report) = upkeep.unwrap();
            assert_eq!(world.relay.lock().unwrap().events.len(), 1, "{report:?}");
            assert_eq!((report.confirmed.len(), report.unconfirmed.len()), (1, 1));
        }

        /// The drive runs every minute; a case that waits is due once a cycle.
        #[test]
        fn a_case_that_waits_is_looked_at_once_a_cycle() {
            let start = std::time::Instant::now();
            let mut waiting = HashMap::from([("vc-elev-a".to_string(), start)]);
            let almost = start + CYCLE_INTERVAL - Duration::from_secs(1);
            assert_eq!(still_waiting(&mut waiting, almost).len(), 1);
            assert!(still_waiting(&mut waiting, start + CYCLE_INTERVAL).is_empty());
            assert!(waiting.is_empty());
        }

        fn taken(ev: &crate::services::acsp::events::UnsignedAcspEvent) -> RequestPublication {
            RequestPublication {
                event_id: draft_digest(&ev.content),
                unconfirmed: None,
            }
        }

        #[actix_rt::test]
        async fn there_is_a_look_directly_before_each_request() {
            let world = World::new().await;
            let sent = Mutex::new(Vec::new());
            let publish = |ev: crate::services::acsp::events::UnsignedAcspEvent| {
                sent.lock().unwrap().push(ev.content.clone());
                async move { Ok::<_, String>(taken(&ev)) }
            };
            let both = || vec!["Tide Table".to_string(), "Moon Phase".to_string()];
            let none = HashMap::new();
            // The second class gets the name of a page that is withdrawn.
            let look = Views::of([view(&[]), view(&["Moon Phase"])]);
            let opened = propose(
                &world.repo,
                &look,
                both(),
                &none,
                &[],
                5,
                (DRAFT_AUTHOR, publish),
            )
            .await;
            assert_eq!(opened, ["vc-elev-tide-table"]);
            assert_eq!((look.looks(), sent.lock().unwrap().len()), (2, 1));
            let stored = world.repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
            assert_eq!(stored.len(), 1, "nothing is stored of the second");
            // It can be proposed when the page is gone; the first is not again.
            let look = Views::of([view(&[])]);
            let opened = propose(
                &world.repo,
                &look,
                both(),
                &none,
                &stored,
                5,
                (DRAFT_AUTHOR, publish),
            )
            .await;
            assert_eq!(opened, ["vc-elev-moon-phase"]);
            let look = Views::of([None::<Everybody>]);
            let opened = propose(
                &world.repo,
                &look,
                both(),
                &none,
                &[],
                5,
                (DRAFT_AUTHOR, publish),
            )
            .await;
            assert!(opened.is_empty());
            assert_eq!(sent.lock().unwrap().len(), 2);
        }

        /// No more cases than there is room for, and those in turn.
        #[actix_rt::test]
        async fn no_more_are_proposed_than_there_is_room_for() {
            for room in 0..=2 {
                let world = World::new().await;
                let publish = |ev: crate::services::acsp::events::UnsignedAcspEvent| async move {
                    Ok::<_, String>(taken(&ev))
                };
                let both = vec!["Moon Phase".to_string(), "Tide Table".to_string()];
                let look = Views::of([view(&[])]);
                let none = HashMap::new();
                let opened = propose(
                    &world.repo,
                    &look,
                    both,
                    &none,
                    &[],
                    room,
                    (DRAFT_AUTHOR, publish),
                )
                .await;
                let all = ["vc-elev-moon-phase", "vc-elev-tide-table"];
                assert_eq!(opened, all[..room]);
            }
        }

        /// A new draft is judged as a stored one is, before anything is sent.
        #[actix_rt::test]
        async fn a_new_draft_is_judged_before_it_is_published() {
            let world = World::new().await;
            let sight = view(&["Quay"]);
            let class = FrontierCandidate {
                label: "Tide Table".into(),
                degree: 2,
                domain: "ports".into(),
                referenced_by: vec!["Harbour".into(), "Quay".into()],
            };
            let how = (ActionPriority::Medium, 1, None);
            let refused = open_if_seen(
                &world.repo,
                &sight,
                &class,
                None,
                how,
                (DRAFT_AUTHOR, |_| async {
                    panic!("published");
                }),
            );
            assert_eq!(refused.await.unwrap_err(), NOT_NOW);
            assert!(world
                .repo
                .cases_with_prefix(CASE_PREFIX)
                .await
                .unwrap()
                .is_empty());
        }

        /// Two cases the relay never confirmed reach the limit. The request of
        /// neither may be sent again. The forum is told of the one everybody may
        /// see. Both classes can be proposed again, as new cases.
        #[actix_rt::test]
        async fn a_case_closed_because_it_may_not_be_sent_can_be_proposed_again() {
            let world = World::new().await;
            for (n, slug, label) in [(1, "tide-table", "Tide Table"), (2, "qzplan", "Qzplan")] {
                let mut case =
                    stored_pending(&format!("vc-elev-{slug}"), now_ms() / 1000, "pending");
                case.source_iri = None;
                case.proposal_json["label"] = json!(label);
                case.proposal_json["request_event_id"] = json!(n.to_string().repeat(64));
                case.proposal_json[case_lifecycle::REQUEST_UNCONFIRMED] = json!({
                    "reason": "no answer", "since_ms": 0,
                    "checks": case_application::UNCONFIRMED_CHECK_LIMIT - 1,
                });
                world.repo.create_or_update(&case).await.unwrap();
            }
            let look = Views::of([view(&[])]);
            let now_s = now_ms() / 1000;
            // Without a record nothing is asked, so nothing counts.
            let none = Views::of([None::<Everybody>]);
            let (_, report) = maintain_pending(&world.repo, &world.acsp, now_s, Some(&none))
                .await
                .unwrap();
            assert_eq!(report, Default::default());
            let (_, report) = maintain_pending(&world.repo, &world.acsp, now_s, Some(&look))
                .await
                .unwrap();
            assert_eq!(report.at_bound.len(), 2, "{report:?}");
            let told: Vec<String> = {
                let relay = world.relay.lock().unwrap();
                relay.events.iter().map(|e| e.content.clone()).collect()
            };
            assert_eq!(told.len(), 1, "{told:?}");
            assert!(told[0].contains("vc-elev-tide-table"), "{told:?}");

            let stored = world.repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
            assert!(proposed_bases(&stored).is_empty());
            let publish = |ev: crate::services::acsp::events::UnsignedAcspEvent| async move {
                Ok::<_, String>(taken(&ev))
            };
            let labels = vec!["Tide Table".to_string()];
            let opened = propose(
                &world.repo,
                &look,
                labels,
                &HashMap::new(),
                &stored,
                5,
                (DRAFT_AUTHOR, publish),
            )
            .await;
            assert_eq!(opened, ["vc-elev-tide-table--2"]);
            let stored = world.repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
            assert!(proposed_bases(&stored).contains("vc-elev-tide-table"));
        }

        /// The id of a case names its class. So neither the lifecycle view nor the case history
        /// says beside it that this name is not for everybody, before the case closes or after.
        #[actix_rt::test]
        async fn the_view_does_not_say_that_a_name_is_not_for_everybody() {
            use crate::handlers::enrichment_proposals_handler::lifecycle_status_body;
            let world = World::new().await;
            let mut case = stored_pending("vc-elev-qzplan", now_ms() / 1000, "pending");
            case.source_iri = None;
            case.proposal_json["label"] = json!("Qzplan");
            case.proposal_json["request_event_id"] = json!("2".repeat(64));
            case.proposal_json[case_lifecycle::REQUEST_UNCONFIRMED] = json!({
                "reason": "no answer", "since_ms": 0,
                "checks": case_application::UNCONFIRMED_CHECK_LIMIT - 2,
            });
            world.repo.create_or_update(&case).await.unwrap();
            let look = Views::of([view(&[])]);
            for list in ["pending_unconfirmed", "publish_failed"] {
                let now_s = now_ms() / 1000;
                maintain_pending(&world.repo, &world.acsp, now_s, Some(&look))
                    .await
                    .unwrap();
                let view = lifecycle_status_body(&world.repo).await.unwrap();
                let shown = &view[list][0];
                assert_eq!(shown["case_id"], "vc-elev-qzplan", "{list}: {view}");
                let reason = shown["reason"].as_str().unwrap();
                assert!(reason.contains(NOT_NOW), "{list}: {reason}");
                let history = world.repo.transitions_for("vc-elev-qzplan").await.unwrap();
                let told = history.iter().filter_map(|t| t.reason.clone());
                for text in told.chain([reason.to_string()]) {
                    assert!(!text.contains("everybody"), "{list}: {text}");
                }
            }
        }

        /// What happens to a case whose class has the name of a page that not everybody may see is
        /// logged without that name. Without the filter the same lines have it, so they are the
        /// right ones to look at.
        #[actix_rt::test]
        async fn the_log_does_not_name_a_class_that_is_not_for_everybody() {
            use crate::services::acsp::client::RequestCheck;
            use crate::utils::log_filter::tests::{lines, Lines};
            for filtered in [false, true] {
                let log = Lines::default();
                let guard = lines(&log, filtered);
                let world = World::new().await;

                // A decision comes in, and the case cannot be judged.
                let class = FrontierCandidate {
                    label: "Qzplan".into(),
                    ..tide_table()
                };
                let (case, request) = world.open(false, class).await;
                let (id, request_id) = (case.case_id.as_str(), request.id.to_hex());
                assert_eq!(id, "vc-elev-qzplan");
                assert!(world.repo.stamp_request(id, &request_id).await.unwrap());
                let decided = world.decide(id, &request, "Fits what Qzsecret says.").await;
                let decided = decided.unwrap();
                for actor in ["Elevation", "DecisionElevation"] {
                    case_application::log_decision(actor, decided.verified());
                }
                let unknown = Views::of([None::<Everybody>]);
                let (status, _, _) = world.apply(&world.case(id).await, &unknown).await;
                assert_eq!(status, "approved");

                // Requests the relay does not confirm, in every way that ends.
                let limit = case_application::UNCONFIRMED_CHECK_LIMIT;
                for (n, checks, answer) in [
                    (2, 0, RequestCheck::NotResendable(NOT_NOW.into())),
                    (3, limit - 1, RequestCheck::NotResendable(NOT_NOW.into())),
                    (4, 0, RequestCheck::Refused("no".into())),
                    (5, 0, RequestCheck::Held),
                ] {
                    let id = format!("vc-elev-qzplan--{n}");
                    let mut case = stored_pending(&id, now_ms() / 1000, "pending");
                    case.proposal_json["request_event_id"] = json!(n.to_string().repeat(64));
                    case.proposal_json[case_lifecycle::REQUEST_UNCONFIRMED] =
                        json!({ "reason": "no answer", "since_ms": 0, "checks": checks });
                    world.repo.create_or_update(&case).await.unwrap();
                    let prefix = id.as_str();
                    case_application::recheck_unconfirmed(&world.repo, prefix, |_| {
                        let answer = answer.clone();
                        async move { answer }
                    })
                    .await
                    .unwrap();
                }
                case_application::fail(&world.repo, "vc-elev-qzplan--2", "a test").await;
                drop(guard);

                let log = log.text();
                for expected in [
                    "decided 'approve'",
                    " waits: ",
                    "still unconfirmed",
                    "closed as publish_failed: the signed request",
                    "closed as publish_failed: this server",
                    "it is an open case",
                    " FAILED: a test",
                ] {
                    assert!(log.contains(expected), "{expected} not in {log}");
                }
                assert!(!log.to_lowercase().contains("qzsecret"), "{log}");
                assert_eq!(log.to_lowercase().contains("qzplan"), !filtered, "{log}");
            }
        }

        /// Any other end of a case still answers for its class.
        #[test]
        fn a_case_that_ended_otherwise_is_not_proposed_again() {
            for reason in ["the relay timed out", ""] {
                let mut case = stored_pending("vc-elev-tide-table", 0, "publish_failed");
                case.proposal_json[case_lifecycle::REQUEST_UNCONFIRMED] =
                    json!({ "reason": reason });
                assert!(proposed_bases(&[case]).contains("vc-elev-tide-table"));
            }
            let mut case = stored_pending("vc-elev-tide-table", 0, "expired");
            case.proposal_json[case_lifecycle::REQUEST_UNCONFIRMED] =
                json!({ "reason": NOT_SENT_AGAIN });
            assert!(proposed_bases(&[case]).contains("vc-elev-tide-table"));
        }

        /// A wait between two tries the forum did not answer does not start
        /// their count anew.
        #[test]
        fn a_wait_does_not_break_the_run_of_unconfirmed_tries() {
            let entry =
                |cause: &str, to: &str, reason: String, at_ms| case_lifecycle::CaseTransition {
                    case_id: "vc-elev-tide-table".into(),
                    from_status: None,
                    to_status: to.into(),
                    cause: cause.into(),
                    reason: Some(reason),
                    detail: None,
                    at_ms,
                };
            let failure = || {
                format!(
                    "{} [unreachable] no answer",
                    case_application::FORUM_UNCONFIRMED
                )
            };
            let log = [
                entry("application_failed", "failed", failure(), 1),
                entry("waiting", "approved", NO_RECORD.into(), 2),
                entry("claim", "applying", String::new(), 3),
                entry("application_failed", "failed", failure(), 4),
            ];
            let plan = case_application::unconfirmed_plan(&log, 5).unwrap();
            assert_eq!((plan.attempts, plan.first_at_ms), (2, 1));
        }

        #[actix_rt::test]
        async fn upkeep_with_nothing_to_judge_does_not_look() {
            let world = World::new().await;
            world.approved(true).await;
            let look = Views::of([view(&[])]);
            let now_s = now_ms() / 1000;
            maintain_pending(&world.repo, &world.acsp, now_s, Some(&look))
                .await
                .unwrap();
            assert_eq!(look.looks(), 0);
        }
    }

    // -----------------------------------------------------------------
    // Finding 1 and informational item
    // -----------------------------------------------------------------

    mod restart_scenario {
        use super::*;
        use crate::services::acsp::client::test_support::{
            client, intake, journal_request, ws_relay_shared, ForumRelay,
        };
        use crate::services::signed_decision::{
            check_applied_draft, AgentOnlyPolicy, ApproverRoster,
        };
        use nostr_sdk::prelude::*;

        /// Sign `ev` with `panel` and journal it, as `AcspClient::publish`
        /// does, returning the signed request.
        fn publish_as(
            panel: &Keys,
            journal: &std::path::Path,
            ev: &crate::services::acsp::events::UnsignedAcspEvent,
            at: u64,
        ) -> Event {
            let tags: Vec<Tag> = ev
                .tags
                .iter()
                .map(|t| Tag::custom(TagKind::Custom(t[0].clone().into()), t[1..].to_vec()))
                .collect();
            let signed = EventBuilder::new(Kind::Custom(ev.kind), &ev.content)
                .tags(tags)
                .custom_created_at(Timestamp::from(at))
                .sign_with_keys(panel)
                .unwrap();
            journal_request(journal, &signed);
            signed
        }

        fn decide(decider: &Keys, case_id: &str, request: &str, action: &str, at: u64) -> Event {
            EventBuilder::new(
                Kind::Custom(31403),
                serde_json::json!({"action": action, "reasoning": "Checked against the cited source."}).to_string(),
            )
            .tags([Tag::identifier(case_id), Tag::parse(["e", request]).unwrap()])
            .custom_created_at(Timestamp::from(at))
            .sign_with_keys(decider)
            .unwrap()
        }

        fn candidate(label: &str, degree: usize) -> FrontierCandidate {
            FrontierCandidate {
                label: label.into(),
                degree,
                domain: "infrastructure".into(),
                referenced_by: vec![format!("Reference {degree}")],
            }
        }

        fn frontier(label: &str) -> Everybody {
            seen(GraphData {
                nodes: vec![
                    node(1, label, "owl_class", false, None),
                    node(2, "Some Page", "page", true, None),
                ],
                edges: vec![edge(2, 1)],
                ..Default::default()
            })
        }

        /// Two cases that not everybody may see run out unanswered. The relay
        /// has the request of the second, so the forum is told; of the first it
        /// may know nothing.
        #[actix_rt::test]
        async fn a_receipt_tells_the_relay_of_no_case_it_may_not_have() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("e.sqlite3");
            let repo = SqliteEnrichmentRepository::open(&file).await.unwrap();
            for (case_id, request) in [("vc-elev-unsure", "1"), ("vc-elev-held", "2")] {
                let case = stored_pending(case_id, 0, "pending");
                repo.create_or_update(&case).await.unwrap();
                let request = request.repeat(64);
                if case_id == "vc-elev-unsure" {
                    let why = "no answer";
                    repo.stamp_unconfirmed_request(case_id, &request, why).await
                } else {
                    repo.stamp_request(case_id, &request).await
                }
                .unwrap();
            }
            let relay = Arc::new(std::sync::Mutex::new(ForumRelay::default()));
            let (url, _, _) = ws_relay_shared(relay.clone(), None).await;
            let acsp = client(&Keys::generate(), &url, dir.path()).await;
            let hidden = WithheldPage {
                path: "working/Finality Mechanism.md".into(),
                ..Default::default()
            };
            let record = Arc::new(WithheldNames::complete([&hidden]));
            let look = Views::of([Everybody::of(&Arc::default(), record)]);
            let late = now_ms() / 1000 + 20 * DAY_S;
            let (expired, _) = maintain_pending(&repo, &acsp, late, Some(&look))
                .await
                .unwrap();
            assert_eq!(expired, 2);
            let told: Vec<String> = {
                let relay = relay.lock().unwrap();
                relay.events.iter().map(|e| e.content.clone()).collect()
            };
            assert_eq!(told.len(), 1, "{told:?}");
            assert!(told[0].contains("vc-elev-held"), "{told:?}");
        }

        /// The restart scenario of the independent review (2026-12-21,
        /// second, finding 1), step for step, through the actor's own opening,
        /// boot and decision functions and the real relay intake:
        ///
        /// 1. case X opened with request R1 and closed (expired unanswered);
        /// 2. restart: X must NOT be reopened with R2 and a new draft;
        /// 3. a roster key signs a 31403 with d=X, e=R1 (a stale client);
        /// 4. the relay intake must not verify it against R1 from the journal;
        /// 5. the store must not accept it;
        /// 6. no pull request may be opened for a draft the signer never saw.
        ///
        /// Before the fix each step went the wrong way (seen in a run
        /// without it). It then checks the deliberate
        /// re-proposal: a new case id and request, whose approval applies
        /// exactly its own draft.
        #[tokio::test]
        async fn restart_scenario_a_closed_case_is_never_reopened_and_a_stale_decision_applies_nothing(
        ) {
            let dir = tempfile::tempdir().unwrap();
            let journal = dir.path().join("acsp-requests");
            std::fs::create_dir_all(&journal).unwrap();
            let repo = Arc::new(
                SqliteEnrichmentRepository::open(&dir.path().join("enrich.sqlite3"))
                    .await
                    .unwrap(),
            );
            let panel = Keys::generate();
            let human = Keys::generate();
            let roster = ApproverRoster::parse(&human.public_key().to_hex()).unwrap();
            let now = 5_000_000u64;
            let relay = intake(
                &journal,
                &panel,
                CASE_PREFIX,
                Some(repo.clone()),
                roster.clone(),
                AgentOnlyPolicy::refused(),
                now,
            );
            let label = "golden example";
            let x = case_id_for(label, 1);

            // (1) X opened with R1, then closed: unanswered past the TTL.
            let (spec1, pending1) = ElevationActor::case_for(
                &candidate(label, 3),
                DRAFT_AUTHOR,
                None,
                ActionPriority::Medium,
                1,
                None,
            );
            assert_eq!(spec1.case_id, x);
            let mut r1_id = String::new();
            let opened = open_case_durably(&repo, &spec1, pending1, |ev| {
                let r = publish_as(&panel, &journal, &ev, now - 100);
                r1_id = r.id.to_hex();
                async move {
                    Ok::<_, String>(RequestPublication {
                        event_id: r.id.to_hex(),
                        unconfirmed: None,
                    })
                }
            })
            .await
            .unwrap();
            assert_eq!(opened.request_event_id.as_deref(), Some(r1_id.as_str()));
            let draft1 = opened.draft.clone();
            assert!(repo.expire_if_pending(&x).await.unwrap());

            // (2) Restart: boot reads every stored case of the panel; X's
            // label is already proposed, so the cycle does not select it, and
            // an attempt to open X again is refused without publishing.
            let rows = repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
            let proposed = proposed_bases(&rows);
            assert!(proposed.contains(&x));
            let all = select_frontier_candidates(&frontier(label), &HashSet::new(), 8);
            assert_eq!(all.len(), 1);
            assert!(
                select_frontier_candidates(&frontier(label), &proposed, 8).is_empty(),
                "after a restart the closed case's label was proposed again"
            );
            let (spec_again, pending_again) = ElevationActor::case_for(
                &candidate(label, 9),
                DRAFT_AUTHOR,
                None,
                ActionPriority::Medium,
                1,
                None,
            );
            let mut published_again = false;
            let refused = open_case_durably(&repo, &spec_again, pending_again, |_ev| {
                published_again = true;
                async move {
                    Ok::<_, String>(RequestPublication {
                        event_id: "0".repeat(64),
                        unconfirmed: None,
                    })
                }
            })
            .await
            .unwrap_err();
            assert!(refused.contains("never reopened"), "{refused}");
            assert!(
                !published_again,
                "a request was published for a closed case"
            );
            let row = repo.get(&x).await.unwrap().unwrap();
            assert_eq!(
                row.status, "expired",
                "the closed case was reopened in place"
            );
            assert_eq!(
                row.proposal_json["request_event_id"],
                serde_json::json!(r1_id)
            );
            assert_eq!(row.proposal_json["content"], serde_json::json!(draft1));
            // Boot prunes the journal: X is closed, so R1 is no longer answerable.
            let pruned = crate::services::acsp::client::prune_request_journal(
                &journal,
                &repo.request_bindings().await.unwrap(),
                std::time::SystemTime::now(),
            );
            assert_eq!(pruned, 1);

            // (3) A roster key signs d=X, e=R1.
            let stale = decide(&human, &x, &r1_id, "approve", now);
            // (4) The relay intake refuses it.
            assert!(
                relay.accept_for_test(&stale).await.is_none(),
                "the relay intake admitted a decision on a closed case"
            );
            assert!(repo.decision_cursor(CASE_PREFIX).await.unwrap().is_none());
            // (5) The store refuses any decision moving X.
            let forged_record = StoredDecision {
                case_id: x.clone(),
                outcome: "approve".into(),
                attributed: true,
                activity_urn: "urn:visionclaw:execution:sha256-12-aaaaaaaaaaaa".into(),
                decision_event_id: Some(stale.id.to_hex()),
                decision_created_at_s: Some(now as i64),
                ..Default::default()
            };
            assert!(matches!(
                repo.record_decision(&forged_record).await,
                Err(EnrichmentStoreError::CaseNotOpen { .. })
            ));
            // (6) Nothing can be claimed for application: no pull request.
            assert!(!repo.claim_application(&x).await.unwrap());

            // A deliberate re-proposal (a spoken "elevate golden example") is
            // a NEW case with a NEW request; the forum sees a new case id.
            let generation = next_generation(label, &rows).unwrap();
            assert_eq!(generation, 2);
            let (spec2, pending2) = ElevationActor::case_for(
                &candidate(label, 9),
                DRAFT_AUTHOR,
                None,
                ActionPriority::High,
                generation,
                None,
            );
            let x2 = spec2.case_id.clone();
            assert_eq!(x2, format!("{x}--2"));
            let mut r2_id = String::new();
            let opened2 = open_case_durably(&repo, &spec2, pending2, |ev| {
                let r = publish_as(&panel, &journal, &ev, now - 50);
                r2_id = r.id.to_hex();
                async move {
                    Ok::<_, String>(RequestPublication {
                        event_id: r.id.to_hex(),
                        unconfirmed: None,
                    })
                }
            })
            .await
            .unwrap();
            assert_ne!(opened2.draft, draft1);
            // While X--2 is open, another re-proposal is refused.
            let rows = repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
            assert_eq!(next_generation(label, &rows).unwrap_err().0, x2);
            // A decision citing R1 cannot reach X--2 (different case, different request).
            let crossed = decide(&human, &x2, &r1_id, "approve", now);
            assert!(relay.accept_for_test(&crossed).await.is_none());
            // The decision on X--2 citing R2 is admitted, and applies exactly
            // the draft R2 committed to; a different draft is refused.
            let good = relay
                .accept_for_test(&decide(&human, &x2, &r2_id, "approve", now))
                .await
                .expect("the bound decision on the new case");
            let v = good.verified();
            check_applied_draft(v, opened2.request_event_id.as_deref(), &opened2.draft).unwrap();
            assert!(check_applied_draft(v, opened2.request_event_id.as_deref(), &draft1).is_err());
            assert!(check_applied_draft(v, Some(&r1_id), &opened2.draft).is_err());
            assert!(check_applied_draft(v, None, &opened2.draft).is_err());
            // The intake recorded it (pending -> approved); the actor claims
            // it once before the PR.
            assert_eq!(repo.get(&x2).await.unwrap().unwrap().status, "approved");
            assert!(repo.claim_application(&x2).await.unwrap());
            assert!(!repo.claim_application(&x2).await.unwrap());
        }

        #[test]
        fn generations_and_reproposal_rules() {
            let row = |id: &str, status: &str| StoredProposal {
                case_id: id.into(),
                category: None,
                source_iri: None,
                proposal_json: serde_json::json!({}),
                status: status.into(),
                created_at: 0,
                updated_at: 0,
            };
            assert_eq!(case_id_for("Golden Example", 1), "vc-elev-golden-example");
            assert_eq!(
                case_id_for("golden example", 3),
                "vc-elev-golden-example--3"
            );
            assert_eq!(
                generation_of("vc-elev-golden-example--3"),
                ("vc-elev-golden-example", 3)
            );
            assert_eq!(generation_of("vc-elev-a-2"), ("vc-elev-a-2", 1));
            assert_eq!(next_generation("golden example", &[]), Ok(1));
            for closed in [
                "rejected",
                "reviewed",
                "expired",
                "abandoned",
                "superseded",
                "failed",
                "publish_failed",
            ] {
                let rows = [row("vc-elev-golden-example", closed)];
                assert_eq!(next_generation("golden example", &rows), Ok(2), "{closed}");
            }
            // A pending case is open only when bound to its request; one that
            // records none (local `main` data) may be re-proposed
            // (data on disk).
            let mut bound = row("vc-elev-golden-example", "pending");
            bound.proposal_json = serde_json::json!({ "request_event_id": "a".repeat(64) });
            assert!(next_generation("golden example", &[bound]).is_err());
            assert_eq!(
                next_generation(
                    "golden example",
                    &[row("vc-elev-golden-example", "pending")]
                ),
                Ok(2)
            );
            for open in ["approved", "applying", "elevating", "elevated"] {
                let rows = [row("vc-elev-golden-example", open)];
                assert!(next_generation("golden example", &rows).is_err(), "{open}");
            }
            let rows = [
                row("vc-elev-golden-example", "rejected"),
                row("vc-elev-golden-example--2", "expired"),
                row("vc-elev-other", "pending"),
            ];
            assert_eq!(next_generation("golden example", &rows), Ok(3));
            let bases = proposed_bases(&rows);
            assert!(bases.contains("vc-elev-golden-example") && bases.contains("vc-elev-other"));
            assert_eq!(bases.len(), 2);
        }

        /// Two concurrent proposals of one label (two
        /// voice commands, or a voice command racing the cycle) publish ONE
        /// signed request. The row is inserted before the request is
        /// published, so the second open is refused before it publishes.
        /// Before, both checked that no row existed, both published, and the
        /// forum and VisionClaw ended up bound to different requests.
        #[tokio::test]
        async fn r3_finding5_two_concurrent_proposals_publish_one_request() {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let dir = tempfile::tempdir().unwrap();
            let repo = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
                .await
                .unwrap();
            let published = Arc::new(AtomicUsize::new(0));
            let attempt = |degree: usize| {
                let (spec, pending) = ElevationActor::case_for(
                    &candidate("golden example", degree),
                    DRAFT_AUTHOR,
                    None,
                    ActionPriority::High,
                    1,
                    None,
                );
                let published = published.clone();
                let repo = &repo;
                async move {
                    open_case_durably(repo, &spec, pending, |_ev| async move {
                        published.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        Ok::<_, String>(RequestPublication {
                            event_id: format!("{degree:0>64}"),
                            unconfirmed: None,
                        })
                    })
                    .await
                }
            };
            let (a, b) = tokio::join!(attempt(1), attempt(2));
            assert_eq!(
                published.load(Ordering::SeqCst),
                1,
                "two requests were published for one case id"
            );
            assert!(a.is_ok() != b.is_ok(), "{a:?} / {b:?}");
            let row = repo
                .get(&case_id_for("golden example", 1))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(row.status, "pending");
            let won = a.or(b).unwrap();
            assert_eq!(
                row.proposal_json["request_event_id"],
                serde_json::json!(won.request_event_id)
            );
        }

        /// A request
        /// the forum did not take (`OK false`, a case id already held) is a failed
        /// publication: nothing is stamped, the case is `publish_failed` with
        /// the forum's reason, and the label may be proposed again.
        #[tokio::test]
        async fn r3_a_request_the_forum_did_not_take_closes_the_case_with_its_reason() {
            let dir = tempfile::tempdir().unwrap();
            let repo = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
                .await
                .unwrap();
            let (spec, pending) = ElevationActor::case_for(
                &candidate("held", 1),
                DRAFT_AUTHOR,
                None,
                ActionPriority::High,
                1,
                None,
            );
            let err = open_case_durably(&repo, &spec, pending, |_ev| async move {
                Err::<RequestPublication, _>(
                    "forum rejected: blocked: case is held by another request".to_string(),
                )
            })
            .await
            .unwrap_err();
            assert!(err.contains("publish_failed"), "{err}");
            let row = repo.get(&spec.case_id).await.unwrap().unwrap();
            assert_eq!(row.status, "publish_failed");
            assert!(row
                .proposal_json
                .get("request_event_id")
                .map_or(true, |v| v.is_null()));
            let t = repo
                .latest_transition_into(&spec.case_id, CaseState::PublishFailed)
                .await
                .unwrap()
                .unwrap();
            assert!(t.reason.unwrap().contains("held by another request"));
            let rows = repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
            assert_eq!(next_generation("held", &rows), Ok(2));
        }

        /// FR5.4 / DDD invariant 8: a gate rejection carries no signer and is
        /// never attributed. Attribution from the sealed `VerifiedDecision` is
        /// tested where decisions are recorded (the case state machine).
        #[test]
        fn a_gate_refusal_is_never_attributed() {
            let gate = gate_reject_record("vc-elev-g", "inconsistent");
            assert!(!gate.attributed);
            assert!(gate.owner_did.is_none() && gate.decision_event_id.is_none());
            assert_eq!(gate.broker_pubkey.as_deref(), Some(SYSTEM_WHELK_GATE));
        }
    }

    // -----------------------------------------------------------------
    // FR4.5 (EXP-AC-004): the actor recovers its open cases across a restart,
    // so a kind-31403 arriving after a restart is APPLIED rather than dropped
    // at the in-memory map miss, and an unanswered case expires with a receipt.
    // -----------------------------------------------------------------

    fn stored_pending(case_id: &str, created_at_s: i64, status: &str) -> StoredProposal {
        StoredProposal {
            case_id: case_id.to_string(),
            category: Some("knowledge_enrichment".into()),
            source_iri: Some("urn:ngm:class:finality-mechanism".into()),
            proposal_json: json!({
                "target_path": "pages/Finality Mechanism.md",
                "content": "# Finality Mechanism\n\ndraft body",
                "enrichment_type": "class_elevation",
                "proposed_by": "elevation-finality-mechanism",
                "title": "Elevate: Finality Mechanism",
            }),
            status: status.to_string(),
            created_at: created_at_s,
            updated_at: created_at_s,
        }
    }

    const DAY_S: i64 = 24 * 60 * 60;

    /// The concept-elevation 31402 stays inside the forum contract.
    #[test]
    fn elevation_case_spec_is_inside_the_forum_contract() {
        use crate::handlers::enrichment_proposals_handler::{check_rationale, declared_tier_of};
        use crate::services::acsp::events::extract_tag;
        use nostr_bbs_core::governance as forum;
        let c = FrontierCandidate {
            label: "Finality Mechanism".into(),
            degree: 3,
            domain: "bc".into(),
            referenced_by: vec!["A".into()],
        };
        let (spec, pending) =
            ElevationActor::case_for(&c, DRAFT_AUTHOR, None, ActionPriority::High, 1, None);
        let ev = build_action_request(&spec);
        // The signed request and the case row name the same tier, and it asks for a reason.
        assert_eq!(extract_tag(&ev.tags, "risk-tier"), Some("critical"));
        let row = ElevationActor::pending_proposal(&spec, &pending);
        let tier = declared_tier_of(&row.proposal_json);
        assert_eq!(tier.as_deref(), Some("critical"));
        assert!(check_rationale(tier.as_deref(), "approve", None).is_err());
        let category = extract_tag(&ev.tags, "category").unwrap();
        serde_json::from_value::<forum::broker::CaseCategory>(category.into())
            .expect("category is in the forum enum");
        let subject = extract_tag(&ev.tags, "subject-kind").unwrap();
        serde_json::from_value::<forum::broker::SubjectKind>(subject.into())
            .expect("subject-kind is in the forum enum");
        let parsed: forum::ActionRequest = serde_json::from_str(&ev.content).unwrap();
        assert_eq!(parsed.reasoning, spec.request.reasoning);
    }

    #[test]
    fn ttl_is_fourteen_days_matching_the_decision_elevation_actor() {
        assert_eq!(OPEN_CASE_TTL.as_secs() as i64, 14 * DAY_S);
    }

    #[test]
    fn a_pending_row_rehydrates_into_the_working_set() {
        let recovered = recovered_case(&stored_pending(
            "vc-elev-finality-mechanism",
            100,
            "pending",
        ))
        .expect("a pending elevation row rehydrates");
        assert_eq!(recovered.file_path, "pages/Finality Mechanism.md");
        assert!(recovered.draft.contains("draft body"));
        // The label is recovered from the durable row, never re-derived from a
        // fresh graph read (the graph may have moved on since the case opened).
        assert_eq!(recovered.label, "Finality Mechanism");
    }

    #[test]
    fn a_row_from_another_panel_is_not_ours_to_recover() {
        assert!(recovered_case(&stored_pending("vc-decelev-other", 100, "pending")).is_none());
    }

    #[test]
    fn a_row_with_no_draft_cannot_be_rehydrated() {
        let mut row = stored_pending("vc-elev-x", 100, "pending");
        row.proposal_json = json!({ "target_path": "pages/x.md" });
        assert!(
            recovered_case(&row).is_none(),
            "an approve would have no draft to commit; never fabricate one"
        );
    }

    /// A row whose body cannot be read still holds its id: its subject is not
    /// picked again, cycle after cycle.
    #[tokio::test]
    async fn the_subject_of_an_unreadable_case_is_not_picked_again() {
        let dir = tempfile::tempdir().unwrap();
        let repo = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        repo.insert_raw_case("vc-elev-tide-table--2", "pending", "{not json")
            .await
            .unwrap();
        let stored = repo.cases_with_prefix(CASE_PREFIX).await.unwrap();
        assert!(stored.is_empty());
        let skip = bases_to_skip(&repo, &stored).await;
        assert!(skip.contains(&base_case_id("Tide Table")), "{skip:?}");
    }

    /// The expiry rule boot and every cycle share: a pending
    /// case past the TTL expires, one exactly at it is still answerable, and
    /// a decided case is never touched.
    #[tokio::test]
    async fn expiry_takes_a_pending_case_past_the_ttl_exclusive_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let repo = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        for (id, status) in [
            ("vc-elev-ttl-pending", "pending"),
            ("vc-elev-ttl-done", "rejected"),
        ] {
            repo.create_or_update(&stored_pending(id, 0, status))
                .await
                .unwrap();
        }
        let at = repo
            .get("vc-elev-ttl-pending")
            .await
            .unwrap()
            .unwrap()
            .created_at;
        let ttl = OPEN_CASE_TTL.as_secs() as i64;
        let run = |now: i64| {
            case_application::expire_stale_pending(&repo, CASE_PREFIX, now, ttl, opened_at)
        };
        assert!(
            run(at + ttl).await.unwrap().is_empty(),
            "a case exactly at the TTL is still answerable"
        );
        assert_eq!(
            run(at + ttl + 1).await.unwrap(),
            vec!["vc-elev-ttl-pending".to_string()]
        );
        assert_eq!(
            repo.get("vc-elev-ttl-pending")
                .await
                .unwrap()
                .unwrap()
                .status,
            "expired"
        );
        assert_eq!(
            repo.get("vc-elev-ttl-done").await.unwrap().unwrap().status,
            "rejected"
        );
        assert!(run(at + 30 * DAY_S).await.unwrap().is_empty());
    }

    #[test]
    fn terminal_rows_are_never_recovered_as_open_cases() {
        for st in ["approved", "rejected", "elevated", "abandoned", "expired"] {
            assert!(
                recovered_case(&stored_pending("vc-elev-done", 0, st)).is_none(),
                "{st}"
            );
        }
    }

    /// A pending case
    /// whose request the relay has not confirmed COUNTS against the open-case
    /// budget, now that the re-check bound limits how long it can hold a
    /// slot; so a relay that takes writes but answers slowly cannot see more
    /// than the budget of cases. An unbound legacy row still does not count.
    #[test]
    fn r8_n1_an_unconfirmed_request_holds_the_open_case_budget() {
        let now = 100 * DAY_S;
        let mut rows = Vec::new();
        for i in 0..MAX_OPEN_CASES {
            let mut p = stored_pending(&format!("vc-elev-u{i}"), now, "pending");
            p.proposal_json["request_event_id"] = json!(format!("{i:0>64}"));
            p.proposal_json["request_unconfirmed"] =
                json!({ "reason": "relay unreachable", "since_ms": now * 1000, "checks": 0 });
            rows.push(p);
        }
        assert_eq!(
            answerable_open(&rows),
            MAX_OPEN_CASES,
            "unconfirmed requests are outside the budget"
        );
        rows.push(stored_pending("vc-elev-unbound", now, "pending"));
        assert_eq!(
            answerable_open(&rows),
            MAX_OPEN_CASES,
            "an unbound legacy row counts"
        );
    }

    /// The bound on an unconfirmed request is not a count of
    /// cycles. Extra cycles (one after every non-approval decision and every
    /// application) re-check it many times within minutes; it stays open,
    /// bound and counted, until the window has passed.
    #[tokio::test]
    async fn r8_n1_extra_cycles_never_close_an_unconfirmed_case_in_minutes() {
        use crate::services::acsp::client::RequestCheck;
        let dir = tempfile::tempdir().unwrap();
        let repo = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        repo.open_case(&stored_pending("vc-elev-burst", 0, "pending"))
            .await
            .unwrap();
        repo.stamp_unconfirmed_request("vc-elev-burst", &"1".repeat(64), "relay timed out")
            .await
            .unwrap();
        for _ in 0..(3 * case_application::UNCONFIRMED_CHECK_LIMIT) {
            case_application::recheck_unconfirmed(&repo, CASE_PREFIX, |_id| async move {
                RequestCheck::Unreachable("connection refused".into())
            })
            .await
            .unwrap();
        }
        let p = repo.get("vc-elev-burst").await.unwrap().unwrap();
        assert_eq!(
            p.status, "pending",
            "closed within minutes by a burst of cycles"
        );
    }

    /// The bound is elapsed time since the request went
    /// unconfirmed (the marker's `since_ms`) AND a minimum number of relay
    /// checks. Neither alone closes the case; together they do, saying it
    /// was unconfirmed at the bound, classed as a transport failure, and
    /// listed for a receipt. A clock that stepped back is measured from the
    /// step, so the bound is never out of reach.
    #[tokio::test]
    async fn r8_n1_the_bound_needs_the_window_and_the_minimum_checks() {
        use crate::services::acsp::client::{publish_refusal_class, RequestCheck};
        let dir = tempfile::tempdir().unwrap();
        let repo = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        let window = case_application::UNCONFIRMED_WINDOW.as_millis() as i64;
        let limit = case_application::UNCONFIRMED_CHECK_LIMIT;
        let open = |id: &'static str| {
            let repo = &repo;
            async move {
                repo.open_case(&stored_pending(id, 0, "pending"))
                    .await
                    .unwrap();
                repo.stamp_unconfirmed_request(
                    id,
                    &format!("{:0>64}", id.len()),
                    "relay timed out",
                )
                .await
                .unwrap();
                repo.get(id).await.unwrap().unwrap().proposal_json["request_unconfirmed"]
                    ["since_ms"]
                    .as_i64()
                    .unwrap()
            }
        };
        let unreachable =
            |_id: String| async move { RequestCheck::Unreachable("connection refused".into()) };
        let status = |id: &'static str| {
            let repo = &repo;
            async move { repo.get(id).await.unwrap().unwrap().status }
        };
        // Long past the window: still not closed before the minimum checks.
        let since = open("vc-elev-late").await;
        for n in 1..limit {
            let r = case_application::recheck_unconfirmed_at(
                &repo,
                CASE_PREFIX,
                since + 3 * window,
                unreachable,
            )
            .await
            .unwrap();
            assert!(
                r.closed.is_empty(),
                "closed after {n} check(s), before the minimum"
            );
        }
        let r = case_application::recheck_unconfirmed_at(
            &repo,
            CASE_PREFIX,
            since + 3 * window,
            unreachable,
        )
        .await
        .unwrap();
        assert_eq!(r.at_bound, vec!["vc-elev-late".to_string()]);
        let (_, reason) = &r.closed[0];
        assert!(
            reason.contains(case_application::CLOSED_AT_BOUND),
            "{reason}"
        );
        assert!(reason.contains("could not be reached"), "{reason}");
        assert!(!reason.contains("not taken"), "{reason}");
        assert_eq!(publish_refusal_class(reason), "transport");
        assert_eq!(status("vc-elev-late").await, "publish_failed");
        // Many checks, but inside the window: open until the window passes.
        let since = open("vc-elev-soon").await;
        for _ in 0..(2 * limit) {
            case_application::recheck_unconfirmed_at(
                &repo,
                CASE_PREFIX,
                since + window - 60_000,
                unreachable,
            )
            .await
            .unwrap();
        }
        assert_eq!(status("vc-elev-soon").await, "pending");
        let p = repo.get("vc-elev-soon").await.unwrap().unwrap();
        assert!(
            case_lifecycle::counts_against_budget(&p),
            "an unconfirmed case left the budget"
        );
        let r = case_application::recheck_unconfirmed_at(
            &repo,
            CASE_PREFIX,
            since + window,
            unreachable,
        )
        .await
        .unwrap();
        assert_eq!(r.at_bound, vec!["vc-elev-soon".to_string()]);
        // A clock that stepped back an hour: measured from the step.
        let since = open("vc-elev-back").await;
        let back = since - window;
        for _ in 0..limit {
            case_application::recheck_unconfirmed_at(&repo, CASE_PREFIX, back, unreachable)
                .await
                .unwrap();
        }
        assert_eq!(status("vc-elev-back").await, "pending");
        let marker = repo
            .get("vc-elev-back")
            .await
            .unwrap()
            .unwrap()
            .proposal_json["request_unconfirmed"]
            .clone();
        assert_eq!(marker["since_ms"].as_i64(), Some(back), "{marker}");
        let r = case_application::recheck_unconfirmed_at(
            &repo,
            CASE_PREFIX,
            back + window,
            unreachable,
        )
        .await
        .unwrap();
        assert_eq!(r.at_bound, vec!["vc-elev-back".to_string()]);
    }

    /// A re-check of a request this server can no longer send
    /// (not in the journal under its panel key) is not a refusal by the
    /// relay: it is asked about by id, held is held, and otherwise it is
    /// counted like an unreachable relay and closes only at the bound, with a
    /// reason that says this server could not send it again.
    #[tokio::test]
    async fn r8_n1_a_request_that_cannot_be_resent_is_not_closed_as_refused() {
        use crate::services::acsp::client::{
            publish_refusal_class, recheck_unsendable, RequestCheck,
        };
        assert_eq!(
            recheck_unsendable(Some(true), "missing".into()),
            RequestCheck::Held
        );
        assert!(matches!(
            recheck_unsendable(Some(false), "missing".into()),
            RequestCheck::NotResendable(_)
        ));
        assert!(matches!(
            recheck_unsendable(None, "missing".into()),
            RequestCheck::NotResendable(_)
        ));
        let dir = tempfile::tempdir().unwrap();
        let repo = SqliteEnrichmentRepository::open(&dir.path().join("e.sqlite3"))
            .await
            .unwrap();
        repo.open_case(&stored_pending("vc-elev-gone", 0, "pending"))
            .await
            .unwrap();
        repo.stamp_unconfirmed_request("vc-elev-gone", &"9".repeat(64), "relay timed out")
            .await
            .unwrap();
        let since = repo
            .get("vc-elev-gone")
            .await
            .unwrap()
            .unwrap()
            .proposal_json["request_unconfirmed"]["since_ms"]
            .as_i64()
            .unwrap();
        let gone = |_id: String| async move {
            recheck_unsendable(
                None,
                "the signed request is not in this server's request journal under its panel key"
                    .into(),
            )
        };
        let window = case_application::UNCONFIRMED_WINDOW.as_millis() as i64;
        let first =
            case_application::recheck_unconfirmed_at(&repo, CASE_PREFIX, since + 1_000, gone)
                .await
                .unwrap();
        assert!(
            first.closed.is_empty(),
            "closed at once, as if the relay had refused: {first:?}"
        );
        let p = repo.get("vc-elev-gone").await.unwrap().unwrap();
        assert_eq!(p.status, "pending");
        assert!(p.proposal_json["request_unconfirmed"]["reason"]
            .as_str()
            .unwrap()
            .contains("journal"));
        let mut last = first;
        for _ in 1..case_application::UNCONFIRMED_CHECK_LIMIT {
            last =
                case_application::recheck_unconfirmed_at(&repo, CASE_PREFIX, since + window, gone)
                    .await
                    .unwrap();
        }
        let (_, reason) = &last.closed[0];
        assert!(reason.contains("could not send request"), "{reason}");
        assert!(!reason.contains("not taken"), "{reason}");
        assert_eq!(publish_refusal_class(reason), "transport");
    }

    fn node(id: u32, label: &str, node_type: &str, authored: bool, domain: Option<&str>) -> Node {
        let mut n = Node {
            id,
            label: label.into(),
            metadata_id: slugify(label),
            node_type: Some(node_type.into()),
            ..Default::default()
        };
        if authored {
            n.metadata
                .insert("source_file".into(), format!("{label}.md"));
            n.metadata.insert("public".into(), "true".into());
        }
        if let Some(d) = domain {
            n.metadata.insert("source_domain".into(), d.into());
        }
        n
    }

    fn edge(source: u32, target: u32) -> Edge {
        Edge {
            id: format!("{source}_{target}"),
            source,
            target,
            weight: 1.0,
            edge_type: None,
            metadata: None,
            owl_property_iri: None,
            provenance: None,
        }
    }

    fn frontier_graph() -> GraphData {
        let mut g = GraphData::new();
        g.nodes = vec![
            node(1, "finality mechanism", "owl_class", false, None),
            node(2, "search space definition", "owl_class", false, None),
            node(3, "Authored Class", "owl_class", true, Some("blockchain")),
            node(
                4,
                "Consensus Layer",
                "ontology_node",
                true,
                Some("blockchain"),
            ),
            node(5, "Some Page", "page", true, Some("infrastructure")),
        ];
        // 'finality mechanism' degree 3 (hub), 'search space definition' degree 1.
        g.edges = vec![edge(4, 1), edge(3, 1), edge(5, 1), edge(4, 2)];
        g
    }

    #[test]
    fn frontier_selection_ranks_by_degree_and_skips_authored() {
        let g = seen(frontier_graph());
        let picked = select_frontier_candidates(&g, &HashSet::new(), 10);
        assert_eq!(picked.len(), 2, "only unauthored owl_class stubs qualify");
        assert_eq!(picked[0].label, "finality mechanism");
        assert_eq!(picked[0].degree, 3);
        assert_eq!(picked[0].domain, "blockchain");
        assert!(picked[0]
            .referenced_by
            .contains(&"Consensus Layer".to_string()));
    }

    #[test]
    fn frontier_selection_honours_skip_list_and_limit() {
        let g = seen(frontier_graph());
        let mut skip = HashSet::new();
        skip.insert("finality mechanism".to_string());
        let picked = select_frontier_candidates(&g, &skip, 10);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].label, "search space definition");

        let limited = select_frontier_candidates(&g, &HashSet::new(), 1);
        assert_eq!(limited.len(), 1);
    }

    /// A spoken name is judged like one from the graph, and the refusal does
    /// not repeat it.
    #[test]
    fn a_spoken_name_is_one_everybody_may_see() {
        let mut g = frontier_graph();
        g.nodes.push(node(6, "Qzplan", "page", false, None));
        let withheld = WithheldPage {
            path: "working/Qznote.md".into(),
            ..Default::default()
        };
        let withheld = Arc::new(WithheldNames::complete([&withheld]));
        let sight = Everybody::of(&Arc::new(g), withheld).unwrap();
        for hidden in ["Qzplan", "qzplan", "Qznote"] {
            assert_eq!(spoken_candidate(&sight, hidden).unwrap_err(), NOT_NOW);
        }
        for open in ["finality mechanism", "Some Page", "never heard of"] {
            assert_eq!(spoken_candidate(&sight, open).unwrap().label, open);
        }
    }

    #[test]
    fn canonical_name_title_cases() {
        assert_eq!(canonical_name("finality mechanism"), "Finality Mechanism");
        assert_eq!(
            canonical_name("ar content positioning"),
            "Ar Content Positioning"
        );
    }

    #[test]
    fn draft_page_has_canonical_identity_and_draft_maturity() {
        let c = FrontierCandidate {
            label: "finality mechanism".into(),
            degree: 7,
            domain: "blockchain".into(),
            referenced_by: vec![
                "Consensus Layer".into(),
                "Bitcoin Proof-of-Work Protocol".into(),
            ],
        };
        let (path, content) = draft_class_page(&c, DRAFT_AUTHOR);
        // PRD-sovereign-corpus Q1: the governed vault role, not the retired
        // `mainKnowledgeGraph/` layout.
        assert_eq!(path, "knowledge/Finality Mechanism.md");

        // Q4: frontmatter only — a fence is a `rejected_construct`, and
        // Invariant 1 forbids `key:: value` lines.
        assert!(content.starts_with("---\n"));
        assert!(!content.contains("```"), "no fence of any kind: {content}");
        assert!(!content.contains(":: "), "no Logseq property lines");

        let meta =
            visionclaw_domain::vault::parse(&content, visionclaw_domain::vault::Rules::PublicFlag);
        assert_eq!(meta.page_type.as_deref(), Some("Class"));
        assert_eq!(
            meta.resource.as_deref(),
            Some("urn:ngm:class:finality-mechanism")
        );
        assert_eq!(meta.status.as_deref(), Some("draft"));
        assert_eq!(meta.title.as_deref(), Some("Finality Mechanism"));
        assert_eq!(
            meta.extra.get("maturity").map(String::as_str),
            Some("draft")
        );
        assert_eq!(
            meta.extra.get("domain").map(String::as_str),
            Some("blockchain")
        );
        // The stamp names the key answerable for the draft; the process that wrote it down is how.
        let stamp = meta.generated.as_ref().expect("generated stamp");
        assert_eq!(stamp.by, DRAFT_AUTHOR);
        assert!(stamp
            .via
            .as_deref()
            .is_some_and(|v| v.starts_with("process:visionclaw/")));
        assert!(!stamp.at.is_empty());

        // Relations are wikilink LISTS under a vocabulary-declared key — two
        // referencing pages must stay two edges, not one comma-joined target.
        assert_eq!(
            meta.extra_lists.get("related-to"),
            Some(&vec![
                "[[Consensus Layer]]".to_string(),
                "[[Bitcoin Proof-of-Work Protocol]]".to_string(),
            ])
        );

        // An unreviewed frontier concept is admitted to the ontology by its
        // `type`, and is NOT published.
        assert!(!meta.is_publishable());
    }

    #[test]
    fn slugify_matches_corpus_convention() {
        assert_eq!(slugify("Finality Mechanism"), "finality-mechanism");
        assert_eq!(slugify("3D and 4D"), "3d-and-4d");
    }

    // ── GOV-7 consistency gate ──────────────────────────────────────────────

    fn draft_with(sub_class_of: &[&str], disjoint_with: &[&str]) -> String {
        let links = |v: &[&str]| -> Vec<String> { v.iter().map(|s| format!("[[{s}]]")).collect() };
        let mut extra = std::collections::BTreeMap::new();
        extra.insert("maturity".to_string(), "draft".to_string());
        let mut extra_lists = std::collections::BTreeMap::new();
        if !sub_class_of.is_empty() {
            extra_lists.insert("is-a".to_string(), links(sub_class_of));
        }
        if !disjoint_with.is_empty() {
            extra_lists.insert("disjoint-with".to_string(), links(disjoint_with));
        }
        let meta = visionclaw_domain::vault::PageMeta {
            page_type: Some("Class".to_string()),
            resource: Some("urn:ngm:class:test".to_string()),
            status: Some("draft".to_string()),
            title: Some("Test".to_string()),
            extra,
            extra_lists,
            ..Default::default()
        };
        visionclaw_domain::vault::render_page(&meta, "# Test\n")
    }

    #[test]
    fn parse_draft_axioms_reads_class_and_subclass() {
        // A real elevation draft (subClassOf: []) parses to its class, no axioms.
        let c = FrontierCandidate {
            label: "finality mechanism".into(),
            degree: 3,
            domain: "blockchain".into(),
            referenced_by: vec!["Consensus Layer".into()],
        };
        let (_, draft) = draft_class_page(&c, DRAFT_AUTHOR);
        let (classes, axioms) = parse_draft_axioms(&draft);
        assert_eq!(classes.len(), 1, "the drafted class is declared");
        assert_eq!(classes[0].iri, "urn:ngm:class:finality-mechanism");
        assert!(
            axioms.is_empty(),
            "template draft has no subclass/disjoint relations"
        );

        // A draft with a subClassOf yields a SubClassOf axiom.
        let (_, axioms) = parse_draft_axioms(&draft_with(&["urn:test:A"], &[]));
        assert_eq!(axioms.len(), 1);
        assert_eq!(axioms[0].axiom_type, AxiomType::SubClassOf);
        assert_eq!(axioms[0].subject, "urn:ngm:class:test");
        assert_eq!(axioms[0].object, "urn:test:A");
    }

    /// GOV-7: a drafted class that is a subclass of two base-ontology classes
    /// declared disjoint is INCONSISTENT — the gate must surface it (blocks).
    #[test]
    fn gate_blocks_draft_inconsistent_with_base() {
        // Base ontology: A and B are disjoint.
        let base_classes = vec![
            OwlClass {
                iri: "urn:test:A".into(),
                ..Default::default()
            },
            OwlClass {
                iri: "urn:test:B".into(),
                ..Default::default()
            },
        ];
        let base_axioms = vec![OwlAxiom {
            id: None,
            axiom_type: AxiomType::DisjointWith,
            subject: "urn:test:A".into(),
            object: "urn:test:B".into(),
            annotations: HashMap::new(),
        }];
        // Draft: test ⊑ A and test ⊑ B → test collapses to owl:Nothing.
        let (draft_classes, draft_axioms) =
            parse_draft_axioms(&draft_with(&["urn:test:A", "urn:test:B"], &[]));

        let mut classes = base_classes.clone();
        classes.extend(draft_classes.clone());
        let mut axioms = base_axioms.clone();
        axioms.extend(draft_axioms.clone());
        let outcome = WhelkInferenceEngine::check_axiom_set(&classes, &axioms);
        assert!(
            !outcome.consistent,
            "disjoint parents ⇒ inconsistent: {outcome:?}"
        );

        // The SAME draft against a base WITHOUT the disjointness is consistent.
        let mut classes2 = base_classes;
        classes2.extend(draft_classes);
        let outcome2 = WhelkInferenceEngine::check_axiom_set(&classes2, &draft_axioms);
        assert!(
            outcome2.consistent,
            "no disjointness ⇒ consistent: {outcome2:?}"
        );
    }

    /// GOV-7 fail-closed: no base source ⇒ the gate is UNAVAILABLE and blocks
    /// the approval (returns Err) rather than passing it through advisorily.
    #[tokio::test]
    async fn gate_unavailable_fails_closed() {
        let draft = &draft_with(&[], &[]);
        let res = run_consistency_gate(None, draft).await;
        assert!(res.is_err(), "None source must fail closed");
        assert!(res.unwrap_err().contains("unavailable"));
    }

    // ── ADR-2125 item 3: the probe through the real gate, not check_axiom_set ──

    /// A base repository holding siblings `A`, `B` under `Parent`, optionally
    /// declared disjoint — the fixture `run_consistency_gate` loads.
    async fn probe_base(disjoint: bool) -> Arc<dyn OntologyRepository> {
        let class = |iri: &str| OwlClass {
            iri: iri.into(),
            ..Default::default()
        };
        let axiom = |axiom_type: AxiomType, subject: &str, object: &str| OwlAxiom {
            id: None,
            axiom_type,
            subject: subject.into(),
            object: object.into(),
            annotations: HashMap::new(),
        };
        let mut axioms = vec![
            axiom(AxiomType::SubClassOf, "urn:test:A", "urn:test:Parent"),
            axiom(AxiomType::SubClassOf, "urn:test:B", "urn:test:Parent"),
        ];
        if disjoint {
            axioms.push(axiom(AxiomType::DisjointWith, "urn:test:A", "urn:test:B"));
        }
        let repo = crate::test_helpers::MockOntologyRepository::new();
        repo.save_ontology(
            &[
                class("urn:test:Parent"),
                class("urn:test:A"),
                class("urn:test:B"),
            ],
            &[],
            &axioms,
        )
        .await
        .expect("the mock repository accepts the base");
        Arc::new(repo)
    }

    /// `P ⊑ A`, `P ⊑ B`, `A disjoint-with B` through `run_consistency_gate`
    /// must block with the `WHELK_INCONSISTENT` code naming P — the same code
    /// `vault propose` reports (ADR-2125 item 2). A probe that passes cleanly
    /// fails CI.
    #[tokio::test]
    async fn probe_gate_reports_whelk_inconsistent_for_disjoint_parents() {
        let base = probe_base(true).await;
        let draft = &draft_with(&["urn:test:A", "urn:test:B"], &[]);
        let err = run_consistency_gate(Some(base), draft)
            .await
            .expect_err("P ⊑ A, P ⊑ B, A disjoint-with B must block");
        assert!(
            err.contains("WHELK_INCONSISTENT"),
            "the gate must carry the WHELK_INCONSISTENT code: {err}"
        );
        assert!(
            err.contains("urn:ngm:class:test"),
            "the blocker must name the unsatisfiable class: {err}"
        );
    }

    /// The control: the same draft against the same base without the
    /// disjointness passes the gate.
    #[tokio::test]
    async fn probe_control_gate_passes_without_disjointness() {
        let base = probe_base(false).await;
        let draft = &draft_with(&["urn:test:A", "urn:test:B"], &[]);
        let res = run_consistency_gate(Some(base), draft).await;
        assert!(res.is_ok(), "no disjointness ⇒ consistent: {res:?}");
    }

    /// ADR-2125 item 1 on this path: a draft declaring `disjoint-with` against
    /// a class it shares no direct parent with is refused before reasoning,
    /// with the code `vault validate` uses.
    #[tokio::test]
    async fn gate_refuses_a_non_sibling_disjointness_in_the_draft() {
        let base = probe_base(false).await;
        // test ⊑ A; B is under Parent, not A, so test and B are not siblings.
        let draft = &draft_with(&["urn:test:A"], &["urn:test:B"]);
        let err = run_consistency_gate(Some(base), draft)
            .await
            .expect_err("non-siblings must be refused");
        assert!(err.contains("DISJOINT_NOT_SIBLINGS"), "{err}");
    }

    /// A sibling disjointness in the draft (test and B both under Parent) is
    /// admitted, and consistent.
    #[tokio::test]
    async fn gate_admits_a_sibling_disjointness_in_the_draft() {
        let base = probe_base(false).await;
        let draft = &draft_with(&["urn:test:Parent"], &["urn:test:B"]);
        let res = run_consistency_gate(Some(base), draft).await;
        assert!(res.is_ok(), "siblings under Parent: {res:?}");
    }

    /// Domain roots and taxonomy categories are never disjointness members,
    /// even when they would be siblings.
    #[tokio::test]
    async fn gate_refuses_disjointness_with_a_domain_root() {
        let base = probe_base(false).await;
        let draft = &draft_with(&["urn:test:Parent"], &["urn:ngm:class:robotics"]);
        let err = run_consistency_gate(Some(base), draft)
            .await
            .expect_err("a domain root is never a disjointness member");
        assert!(err.contains("DISJOINT_NOT_SIBLINGS"), "{err}");
        assert!(err.contains("domain root or taxonomy category"), "{err}");
    }

    /// A base storing full class IRIs (published or `urn:ngm:class:` form)
    /// and a draft naming the same classes by wikilink title or slug: the
    /// sibling rule must see the target's parents through one slug→IRI
    /// mapping, not by exact string equality.
    fn iri_base(parent_of_b: &str) -> Vec<OwlAxiom> {
        let axiom = |axiom_type: AxiomType, subject: &str, object: &str| OwlAxiom {
            id: None,
            axiom_type,
            subject: subject.into(),
            object: object.into(),
            annotations: HashMap::new(),
        };
        vec![
            axiom(
                AxiomType::SubClassOf,
                "https://narrativegoldmine.com/class/wheel-hub",
                "https://narrativegoldmine.com/class/vehicle-part",
            ),
            axiom(
                AxiomType::SubClassOf,
                "urn:ngm:class:brake-disc",
                parent_of_b,
            ),
        ]
    }

    #[test]
    fn sibling_rule_resolves_wikilink_titles_against_a_base_storing_iris() {
        // Draft: is-a [[Vehicle Part]], disjoint-with [[Wheel Hub]] and
        // [[brake-disc]]; all three are siblings under vehicle-part.
        let base = iri_base("https://narrativegoldmine.com/class/vehicle-part");
        let (_, da) =
            parse_draft_axioms(&draft_with(&["Vehicle Part"], &["Wheel Hub", "brake-disc"]));
        assert_eq!(
            check_draft_disjointness(&base, &da),
            Ok(()),
            "siblings named by title must be recognised as siblings"
        );
    }

    #[test]
    fn sibling_rule_still_refuses_non_siblings_named_by_title() {
        // brake-disc sits under a different parent: not a sibling.
        let base = iri_base("urn:ngm:class:friction-component");
        let (_, da) = parse_draft_axioms(&draft_with(&["Vehicle Part"], &["Brake Disc"]));
        let err = check_draft_disjointness(&base, &da).expect_err("not siblings");
        assert!(err.contains("DISJOINT_NOT_SIBLINGS"), "{err}");
    }

    #[test]
    fn draft_wikilink_titles_become_class_iris() {
        let (classes, axioms) = parse_draft_axioms(&draft_with(&["Vehicle Part"], &["Wheel Hub"]));
        assert_eq!(axioms[0].object, "urn:ngm:class:vehicle-part");
        assert_eq!(axioms[1].object, "urn:ngm:class:wheel-hub");
        assert!(classes.iter().any(|c| c.iri == "urn:ngm:class:wheel-hub"));
        // An IRI target is kept as written.
        let (_, axioms) = parse_draft_axioms(&draft_with(
            &["https://narrativegoldmine.com/class/vehicle-part"],
            &[],
        ));
        assert_eq!(
            axioms[0].object,
            "https://narrativegoldmine.com/class/vehicle-part"
        );
    }

    // ── ADR-2125: draft titles resolve against the base's stored classes ────

    /// A base class as the ingest stores it: label and preferred term are
    /// the page title, `source_file` the page path, `iri` the `resource`.
    fn stored(iri: &str, title: &str) -> OwlClass {
        OwlClass {
            iri: iri.into(),
            label: Some(title.into()),
            preferred_term: Some(title.into()),
            source_file: Some(format!("knowledge/{title}.md")),
            ..Default::default()
        }
    }

    #[test]
    fn titles_whose_slug_differs_from_the_stored_resource_resolve_to_it() {
        // Two of the 430 real classes `slugify(title)` does not reproduce.
        assert_eq!(slugify("VeChain"), "vechain");
        let index = BaseClassIndex::new(&[
            stored("urn:ngm:class:ve-chain", "VeChain"),
            stored("urn:ngm:class:fig-jam", "FigJam"),
            OwlClass {
                iri: "urn:ngm:class:l2-rollup".into(),
                source_file: Some("knowledge/Layer2 Rollup.md".into()),
                ..Default::default()
            },
        ]);
        assert_eq!(index.resolve("VeChain"), "urn:ngm:class:ve-chain");
        assert_eq!(
            index.resolve("vechain"),
            "urn:ngm:class:ve-chain",
            "case-insensitive"
        );
        assert_eq!(index.resolve("FigJam"), "urn:ngm:class:fig-jam");
        assert_eq!(index.resolve("fig-jam"), "urn:ngm:class:fig-jam", "by slug");
        assert_eq!(
            index.resolve("Layer2 Rollup"),
            "urn:ngm:class:l2-rollup",
            "by file stem"
        );
        // A shared title: the page whose *file* is named so wins, whatever
        // the order; the other is reached by its own file stem.
        let shared = BaseClassIndex::new(&[
            OwlClass {
                source_file: Some("knowledge/bc-cryptographic-primitive.md".into()),
                ..stored(
                    "urn:ngm:class:bc-cryptographic-primitive",
                    "Cryptographic Primitive",
                )
            },
            stored(
                "urn:ngm:class:cryptographic-primitive",
                "Cryptographic Primitive",
            ),
        ]);
        assert_eq!(
            shared.resolve("Cryptographic Primitive"),
            "urn:ngm:class:cryptographic-primitive"
        );
        assert_eq!(
            shared.resolve("bc-cryptographic-primitive"),
            "urn:ngm:class:bc-cryptographic-primitive"
        );
        // A name the base does not hold is minted as before; an IRI is kept.
        assert_eq!(
            index.resolve("Brand New Thing"),
            "urn:ngm:class:brand-new-thing"
        );
        assert_eq!(
            index.resolve("urn:ngm:class:VeChain"),
            "urn:ngm:class:VeChain"
        );
        // The draft's axioms name the stored IRI.
        let (classes, axioms) =
            parse_draft_axioms_against(&draft_with(&["VeChain"], &["FigJam"]), &index);
        assert_eq!(axioms[0].object, "urn:ngm:class:ve-chain");
        assert_eq!(axioms[1].object, "urn:ngm:class:fig-jam");
        assert!(classes.iter().all(|c| c.iri != "urn:ngm:class:vechain"));
    }

    async fn vechain_base(extra: &[OwlAxiom]) -> Arc<dyn OntologyRepository> {
        let repo = crate::test_helpers::MockOntologyRepository::new();
        let axiom = |axiom_type: AxiomType, subject: &str, object: &str| OwlAxiom {
            id: None,
            axiom_type,
            subject: subject.into(),
            object: object.into(),
            annotations: HashMap::new(),
        };
        let mut axioms = vec![
            axiom(
                AxiomType::SubClassOf,
                "urn:ngm:class:ve-chain",
                "urn:ngm:class:ledger",
            ),
            axiom(
                AxiomType::SubClassOf,
                "urn:ngm:class:fig-jam",
                "urn:ngm:class:ledger",
            ),
        ];
        axioms.extend_from_slice(extra);
        repo.save_ontology(
            &[
                stored("urn:ngm:class:ve-chain", "VeChain"),
                stored("urn:ngm:class:fig-jam", "FigJam"),
                stored("urn:ngm:class:ledger", "Ledger"),
                stored("urn:ngm:class:whiteboard", "Whiteboard"),
            ],
            &[],
            &axioms,
        )
        .await
        .expect("the mock repository accepts the base");
        Arc::new(repo)
    }

    /// The sibling rule sees `VeChain`'s stored parents. Minted as
    /// `urn:ngm:class:vechain` it had none, and a true sibling pair was
    /// refused as `DISJOINT_NOT_SIBLINGS`.
    #[tokio::test]
    async fn sibling_rule_resolves_titles_whose_slug_differs_from_the_resource() {
        let draft = &draft_with(&["Ledger"], &["VeChain"]);
        let res = run_consistency_gate(Some(vechain_base(&[]).await), draft).await;
        assert!(
            res.is_ok(),
            "the draft and VeChain are siblings under Ledger: {res:?}"
        );
    }

    /// The Whelk axioms name the stored class too. `is-a [[VeChain]]` plus
    /// `is-a [[Whiteboard]]`, with `Ledger` disjoint from `Whiteboard`, is
    /// unsatisfiable — but only if `VeChain` is the stored `ve-chain ⊑ Ledger`,
    /// not a fresh parentless `vechain`.
    #[tokio::test]
    async fn whelk_gate_reasons_about_the_stored_class_a_title_names() {
        let disjoint = OwlAxiom {
            id: None,
            axiom_type: AxiomType::DisjointWith,
            subject: "urn:ngm:class:ledger".into(),
            object: "urn:ngm:class:whiteboard".into(),
            annotations: HashMap::new(),
        };
        let draft = &draft_with(&["VeChain", "Whiteboard"], &[]);
        let err = run_consistency_gate(Some(vechain_base(&[disjoint]).await), draft)
            .await
            .expect_err("draft ⊑ ve-chain ⊑ Ledger and ⊑ Whiteboard, disjoint");
        assert!(err.contains("WHELK_INCONSISTENT"), "{err}");
        assert!(err.contains("urn:ngm:class:test"), "{err}");
    }

    /// ADR-2125 item 5: delta-scoped. A base that is already inconsistent
    /// (X ⊑ A, X ⊑ B with A, B disjoint) does not block an unrelated draft.
    #[tokio::test]
    async fn gate_does_not_blame_a_draft_for_preexisting_unsatisfiability() {
        let repo = crate::test_helpers::MockOntologyRepository::new();
        let class = |iri: &str| OwlClass {
            iri: iri.into(),
            ..Default::default()
        };
        let axiom = |axiom_type: AxiomType, subject: &str, object: &str| OwlAxiom {
            id: None,
            axiom_type,
            subject: subject.into(),
            object: object.into(),
            annotations: HashMap::new(),
        };
        repo.save_ontology(
            &[
                class("urn:test:A"),
                class("urn:test:B"),
                class("urn:test:X"),
            ],
            &[],
            &[
                axiom(AxiomType::DisjointWith, "urn:test:A", "urn:test:B"),
                axiom(AxiomType::SubClassOf, "urn:test:X", "urn:test:A"),
                axiom(AxiomType::SubClassOf, "urn:test:X", "urn:test:B"),
            ],
        )
        .await
        .expect("the mock repository accepts the base");
        let base: Arc<dyn OntologyRepository> = Arc::new(repo);
        let draft = &draft_with(&["urn:test:A"], &[]);
        let log = crate::utils::log_filter::tests::Lines::default();
        let guard = crate::utils::log_filter::tests::lines(&log, true);
        let res = run_consistency_gate(Some(base), draft).await;
        drop(guard);
        assert!(res.is_ok(), "X was unsatisfiable before the draft: {res:?}");
        let log = log.text();
        assert!(log.contains("1 class(es) were already"), "{log}");
        assert!(!log.contains("urn:test:X"), "{log}");
    }
}
