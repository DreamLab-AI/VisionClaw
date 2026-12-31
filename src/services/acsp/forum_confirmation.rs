//! Confirmation with the forum at the point of use (after independent
//! 2026-12-21).
//!
//! Before an approved elevation case is applied, VisionClaw asks the FORUM,
//! the system of record for governance, for that one case's decision chain
//! and checks it itself. Correctness no longer rests on the relay
//! subscription never missing an event: the subscription is a notification
//! that keeps the local view fresh, and whatever it missed (at boot, after a
//! reconnect, past a page limit, dropped by a lag, lost to a store error) is
//! met here, immediately before the pull request is requested.
//!
//! The primary source is the forum's decisions API, `GET
//! /api/governance/decisions?case_id=<case>` (nostr-rust-forum
//! `crates/nostr-bbs-auth-worker/src/governance_api.rs`
//! `handle_list_decisions` and `decision_records.rs`, read at
//! `fix/estate-audit-2026-12-20` c868e0f4): it is the forum's OWN record of
//! every decision row on the case, kept for the whole chain, with
//! `superseded_by` (the forum's statement of which decision is in force) and,
//! since forum commit 0731f75e, each row's full signed kind-31403 as
//! `signed_event`. A relay `REQ` by `#d` returns only the 31403s the relay
//! still stores, and a signer's newer 31403 on a case replaces their older
//! one there, so it cannot show a whole chain. The relay is asked as well,
//! best effort: for a row the API serves without a signed event (written
//! before 0731f75e) the same event is looked for there by its decision id,
//! and any verified 31403 it holds for the case that the API does not list
//! is a disagreement.
//!
//! Everything fetched is untrusted input. Every link is verified and
//! admitted through the existing admission (the first-order decision through
//! [`crate::handlers::enrichment_proposals_handler::admit_signed_decision`] in
//! the application path: signature, roster,
//! binding to the request the case records, action vocabulary, future-skew
//! bound, custodial guard; each supersession through
//! [`admit_supersession`]
//! against the links before it). The outcome in force is then computed by
//! VisionClaw with THE statement over those links
//! ([`outcome_in_force_of_chain`]); the forum's own `superseded_by` marks are
//! only compared with it.
//!
//! What applying relies on is stated in ADR-2233 (note of 2026-12-21,
//! point-of-use confirmation) and is open for the owner.
//!
//! ## Why a confirmation failed
//!
//! Every failure carries a [`FailureClass`], because each calls for a
//! different response:
//!
//! | class | what it is | what follows |
//! |---|---|---|
//! | `not-configured` | no or a refused `FORUM_API_URL`; the API refuses this server's NIP-98 token (401/403, typically clock skew beyond the forum's 60 s window) or has no decisions route (404) | applying is disabled process-wide ([`ForumHealth`]); nothing is claimed while it stands; never counts towards STUCK; released by itself when a probe succeeds |
//! | `unreachable` | transport failure, timeout, 5xx or 429, a relay that cannot supply a row's event | back-off, STUCK after 24 hours, STUCK cases probed and released when the forum answers |
//! | `disagreement` | the forum's VERIFIED chain says the approval is not in force, names another first decision, holds a link signed off VisionClaw's roster, or never stored the approval | `failed`, "a person must look", logged at ERROR, not retried by itself |
//! | `invalid-response` | a link that fails signature or binding checks, a malformed body, a stated chain that is not the verified one, a chain deeper than the store can evaluate | logged at ERROR, counted, shown as possible tampering, retried every 30 minutes |
//! | `not-yet-consistent` | the relay holds a decision the API does not list yet: the API is behind its relay, or leaves the decision out | held, retried every 30 minutes; needs a person once it has lasted 24 hours |
//!
//! When the relay's cross-read fails the case proceeds on the API's answer
//! alone, and the case records that it was "confirmed by API only": the API
//! is the forum's own record, so blocking on the relay would trade
//! availability for nothing it can guarantee.

use crate::utils::log_filter::{
    forum_addresses, origin, origins_only, own_words, without_forum, WORDS_LEFT_OUT,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use log::{info, warn};
use nostr_bbs_core::event::NostrEvent;
use serde::Deserialize;

use crate::adapters::sqlite_enrichment_repository::lifecycle::{
    outcome_in_force_of_chain, ChainLink, OutcomeInForce, CHAIN_DEPTH_BOUND,
};
use crate::adapters::sqlite_enrichment_repository::{
    status_for_outcome, StoredDecision, StoredSupersession, SupersessionEffect,
};
use crate::handlers::enrichment_proposals_handler::{admit_supersession, DecisionAuthority};
use crate::services::signed_decision::{supersedes_target, ApproverRoster, DecisionChannel};

/// The environment variable naming the forum's API origin (the auth worker
/// that serves `/api/governance/decisions`), e.g. `https://forum-api.example`.
/// Without it no case can be confirmed, so none is applied. Only `https://`
/// is accepted, and `http://` only for a loopback host (tests and local
/// development): [`forum_api_url`].
pub const FORUM_API_URL_ENV: &str = "FORUM_API_URL";

/// The largest answer body read from the forum (one page of 200 rows with
/// their signed events is well under 1 MiB); a longer body is an invalid
/// response, never read to the end.
pub const FORUM_MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// Validate `FORUM_API_URL` (`raw` is the variable's value, if set): an
/// `https://` origin, or `http://` on a loopback host only (`localhost`,
/// `127.0.0.0/8`, `::1`), for tests and local development. `Err` is the
/// reason applying is disabled, said once at start-up
/// (before, any scheme was taken, and the refusal came at first use).
pub fn forum_api_url(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
        format!("{FORUM_API_URL_ENV} is not set, so no approved case can be confirmed with the forum and none is applied")
    })?;
    // The reason is stored and shown, and an address can carry a password or a key.
    let shown = origin(raw);
    let url = reqwest::Url::parse(raw).map_err(|e| {
        format!("{FORUM_API_URL_ENV} '{shown}' is refused: not a URL ({e}); applying is disabled")
    })?;
    let loopback = match url.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    match url.scheme() {
        "https" if url.host().is_some() => Ok(raw.trim_end_matches('/').to_string()),
        "http" if loopback => Ok(raw.trim_end_matches('/').to_string()),
        "http" => Err(format!(
            "{FORUM_API_URL_ENV} '{shown}' is refused: plain http is accepted only for a loopback host (tests and local \
             development); anyone on the path could answer for the forum and withhold a rejection; use https://; \
             applying is disabled"
        )),
        // Without its `https://`, the scheme can be the user name.
        _ => Err(format!(
            "{FORUM_API_URL_ENV} '{shown}' is refused: its scheme is not https; applying is disabled"
        )),
    }
}

/// The HTTP client builder for the forum's API: its timeout, and no
/// redirects: an API needs none, and a
/// followed `30x` from the `https` origin to `http://` would reopen the
/// plaintext hop `forum_api_url` closes. Every client that reads the forum's
/// API is built from this.
pub fn forum_http_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(FORUM_REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
}

/// [`forum_http_client_builder`], built.
///
/// # Errors
/// When the TLS back end cannot be initialised.
pub fn forum_http_client() -> Result<reqwest::Client, String> {
    forum_http_client_builder()
        .build()
        .map_err(|e| format!("the forum's HTTP client: {e}"))
}

/// A `30x` from the forum's API: refused, not followed. A `location` without a host is on the
/// forum's own.
fn redirect_refused(method: &str, url: &str, status: u16, location: Option<&str>) -> ForumFailure {
    let to = location.map(|location| {
        let base = reqwest::Url::parse(url).ok();
        let to = base.and_then(|base| base.join(location).ok());
        origin(to.as_ref().map_or(location, |to| to.as_str()))
    });
    ForumFailure::not_configured(format!(
        "{method} {} answered {status}, a redirect to {}; redirects are not followed (an API needs none, and one to \
         plain http would expose the read): set {FORUM_API_URL_ENV} to the origin that answers",
        origin(url),
        to.as_deref().unwrap_or("(no location)")
    ))
}

/// Why the forum did not confirm a case, by what should follow (the table in
/// the module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailureClass {
    /// Not configured, or misconfigured: no case can be confirmed until the
    /// configuration changes.
    NotConfigured,
    /// The forum could not be read: an outage.
    Unreachable,
    /// The forum's verified record disagrees with applying the case.
    Disagreement,
    /// The forum answers, but holds no decision on a case whose approval
    /// VisionClaw holds (and whose forward it did not refuse): retried
    /// slowly, as an outage, never applied, and released by itself when the
    /// forum serves the decision. After a day it also asks
    /// for a person. Both the API and the relay must have been read and be
    /// empty; an omission by one of them is another class.
    NotHeld,
    /// What the forum served does not verify: possible tampering.
    InvalidResponse,
    /// The forum's relay holds a decision its API does not list. The API is
    /// projected from the relay, so this is what a moment's lag looks like;
    /// it is held and asked again, and needs a person when it lasts a day.
    NotYetConsistent,
}

impl FailureClass {
    /// The spelling in reasons and on the lifecycle view.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotConfigured => "not-configured",
            Self::Unreachable => "unreachable",
            Self::Disagreement => "disagreement",
            Self::NotHeld => "not-held",
            Self::InvalidResponse => "invalid-response",
            Self::NotYetConsistent => "not-yet-consistent",
        }
    }

    /// Read a class back from [`Self::as_str`].
    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::NotConfigured,
            Self::Unreachable,
            Self::Disagreement,
            Self::NotHeld,
            Self::InvalidResponse,
            Self::NotYetConsistent,
        ]
        .into_iter()
        .find(|c| c.as_str() == s)
    }
}

/// A confirmation that did not succeed: its class and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForumFailure {
    pub class: FailureClass,
    pub why: String,
}

impl ForumFailure {
    /// `why` is stored, shown and logged: it holds no more of the forum's or the relay's
    /// address than scheme, host and port ([`origin`], [`origins_only`]).
    pub fn new(class: FailureClass, why: impl Into<String>) -> Self {
        Self {
            class,
            why: without_forum(&why.into()),
        }
    }
    pub fn not_configured(why: impl Into<String>) -> Self {
        Self::new(FailureClass::NotConfigured, why)
    }
    pub fn unreachable(why: impl Into<String>) -> Self {
        Self::new(FailureClass::Unreachable, why)
    }
    pub fn disagreement(why: impl Into<String>) -> Self {
        Self::new(FailureClass::Disagreement, why)
    }
    pub fn invalid(why: impl Into<String>) -> Self {
        Self::new(FailureClass::InvalidResponse, why)
    }
}

impl std::fmt::Display for ForumFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.class.as_str(), self.why)
    }
}

/// The process's view of whether the forum can confirm anything at all:
/// a configuration fault, when the last read succeeded, and how
/// many answers failed verification. Shared by every [`LiveForum`] the
/// process makes ([`process_health`]); tests give each fake forum its own.
#[derive(Clone, Default)]
pub struct ForumHealth(Arc<Mutex<HealthState>>);

#[derive(Default)]
struct HealthState {
    fault: Option<ConfigFault>,
    last_ok_ms: Option<i64>,
    invalid_responses: u64,
    last_invalid: Option<(String, String, i64)>,
    probes: HashMap<String, i64>,
}

#[derive(Clone)]
struct ConfigFault {
    why: String,
    /// Set from the environment at start-up: only a restart with a corrected
    /// configuration clears it.
    permanent: bool,
    since_ms: i64,
}

pub(crate) fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

impl ForumHealth {
    fn state(&self) -> std::sync::MutexGuard<'_, HealthState> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Why applying is disabled, when it is.
    pub fn disabled(&self) -> Option<String> {
        self.state().fault.as_ref().map(|f| f.why.clone())
    }

    /// Whether the fault (if any) clears only with a restart.
    pub fn fault_is_permanent(&self) -> bool {
        self.state().fault.as_ref().is_some_and(|f| f.permanent)
    }

    /// A configuration fault read from the environment at start-up.
    pub fn set_permanent_fault(&self, why: &str) {
        self.state().fault = Some(ConfigFault {
            why: why.to_string(),
            permanent: true,
            since_ms: wall_ms(),
        });
    }

    /// A configuration fault the forum reported (it refused this server's
    /// token, or has no decisions route); cleared by the next good read.
    pub fn set_fault(&self, why: &str) {
        let mut s = self.state();
        if s.fault.as_ref().is_some_and(|f| f.permanent) {
            return;
        }
        let since_ms = s.fault.as_ref().map(|f| f.since_ms).unwrap_or_else(wall_ms);
        if s.fault.is_none() {
            log::error!("[ACSP] applying is disabled until the forum accepts this server's requests again: {why}");
        }
        s.fault = Some(ConfigFault {
            why: why.to_string(),
            permanent: false,
            since_ms,
        });
    }

    /// A page was read: a fault the forum reported is over.
    pub fn note_ok(&self) {
        let mut s = self.state();
        if s.fault.as_ref().is_some_and(|f| !f.permanent) {
            info!("[ACSP] the forum answers again; applying is enabled");
            s.fault = None;
        }
        s.last_ok_ms = Some(wall_ms());
    }

    /// An answer failed verification (possible tampering).
    pub fn note_invalid(&self, case_id: &str, why: &str) {
        let mut s = self.state();
        s.invalid_responses += 1;
        s.last_invalid = Some((case_id.to_string(), why.to_string(), wall_ms()));
    }

    /// Whether a probe keyed `key` is due at `now_ms` (at most one per
    /// `every_ms`); records it when it is.
    pub fn probe_due(&self, key: &str, now_ms: i64, every_ms: i64) -> bool {
        let mut s = self.state();
        match s.probes.get(key) {
            Some(at) if now_ms - at < every_ms => false,
            _ => {
                s.probes.insert(key.to_string(), now_ms);
                true
            }
        }
    }

    /// Tests only: forget when each probe last ran, as if time had passed.
    #[cfg(test)]
    pub(crate) fn probes_clear_for_test(&self) {
        self.state().probes.clear();
    }

    /// The lifecycle view's `forum_confirmation` block.
    pub fn snapshot(&self) -> serde_json::Value {
        let s = self.state();
        serde_json::json!({
            "applying_enabled": s.fault.is_none(),
            "disabled_because": s.fault.as_ref().map(|f| f.why.clone()),
            "disabled_since_ms": s.fault.as_ref().map(|f| f.since_ms),
            "needs_restart": s.fault.as_ref().map(|f| f.permanent),
            "last_successful_read_ms": s.last_ok_ms,
            "invalid_responses": s.invalid_responses,
            "last_invalid_response": s.last_invalid.as_ref().map(|(case_id, why, at_ms)| serde_json::json!({
                "case_id": case_id, "why": why, "at_ms": at_ms, "possible_tampering": true,
            })),
        })
    }
}

/// The one [`ForumHealth`] of this process (both actors' clients share it, and
/// the lifecycle view reads it).
pub fn process_health() -> ForumHealth {
    static HEALTH: OnceLock<ForumHealth> = OnceLock::new();
    HEALTH.get_or_init(ForumHealth::default).clone()
}

/// Rows asked for per page: the forum's own maximum (`DECISIONS_MAX_LIMIT`).
pub const DECISIONS_PAGE_LIMIT: u32 = 200;

/// The most pages one case's chain is read in before the read counts as
/// incomplete (10 000 decision rows on one case).
pub const DECISIONS_MAX_PAGES: u32 = 50;

/// How long one request to the forum (one API page, or the relay's answer to
/// one `REQ`) may take before it counts as failed.
pub const FORUM_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// One entry of `GET /api/governance/decisions` (forum
/// `decision_records::decision_json`). Untrusted until verified.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ForumDecisionRow {
    /// `dec-` and the first 16 hex characters of the signed event's id.
    pub decision_id: String,
    pub case_id: String,
    pub outcome: String,
    #[serde(default)]
    pub broker_pubkey: Option<String>,
    /// The decision this row supersedes (a supersession), else `None`.
    #[serde(default)]
    pub prior_decision_id: Option<String>,
    /// The decision that supersedes this row; `None` while it is in force.
    #[serde(default)]
    pub superseded_by: Option<String>,
    /// The full signed 31403, or `null` for a row written before forum
    /// commit 0731f75e.
    #[serde(default)]
    pub signed_event: Option<serde_json::Value>,
}

/// The body of `GET /api/governance/decisions`.
#[derive(Debug, Deserialize)]
pub struct DecisionsResponse {
    pub decisions: Vec<ForumDecisionRow>,
}

/// The forum's decision id of a signed event (forum `nip_handlers.rs`
/// `decision_id_for_event`).
pub fn decision_id_for_event(event_id: &str) -> String {
    let id = event_id.to_ascii_lowercase();
    format!("dec-{}", &id[..16.min(id.len())])
}

/// What VisionClaw reads from the forum about one case.
pub(crate) trait ForumReader {
    /// One page of the forum's decision rows on `case_id`, newest first.
    async fn decisions_page(
        &self,
        case_id: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ForumDecisionRow>, ForumFailure>;
    /// Every kind-31403 the relay still stores for `case_id` (`#d`).
    async fn case_events(&self, case_id: &str) -> Result<Vec<NostrEvent>, String>;
    /// The health this reader reports into, when it has one (the live forum).
    fn health(&self) -> Option<&ForumHealth> {
        None
    }
}

/// The forum's view of one case, as read (untrusted).
#[derive(Debug, Clone)]
pub(crate) struct ForumView {
    /// Every row the API served, once each.
    pub rows: Vec<ForumDecisionRow>,
    /// The relay's 31403s for the case, or why it could not be asked.
    pub relay: Result<Vec<NostrEvent>, String>,
}

/// Read the forum's view of `case_id`: every page of the decisions API (the
/// read must end on a short page; a failed page or more than
/// [`DECISIONS_MAX_PAGES`] is `Err`, never "no decisions"), then the relay's
/// `#d` answer, best effort.
pub(crate) async fn read_forum_view(
    forum: &impl ForumReader,
    case_id: &str,
) -> Result<ForumView, ForumFailure> {
    let mut rows: Vec<ForumDecisionRow> = Vec::new();
    let mut seen = HashSet::new();
    let mut offset = 0u32;
    let mut complete = false;
    for _ in 0..DECISIONS_MAX_PAGES {
        let page = forum
            .decisions_page(case_id, offset, DECISIONS_PAGE_LIMIT)
            .await
            .map_err(|f| {
                ForumFailure::new(
                    f.class,
                    format!(
                        "the forum's decisions API could not be read (offset {offset}): {}",
                        f.why
                    ),
                )
            })?;
        let n = page.len() as u32;
        for row in page {
            // Offset paging over a list that only grows at its head can
            // serve a row twice; never skips one (the closure checks below
            // catch a row the forum names but did not serve).
            if seen.insert(row.decision_id.to_ascii_lowercase()) {
                rows.push(row);
            }
        }
        if n < DECISIONS_PAGE_LIMIT {
            complete = true;
            break;
        }
        offset += n;
    }
    if !complete {
        return Err(ForumFailure::invalid(format!(
            "the forum's decisions API served more than {} pages of {DECISIONS_PAGE_LIMIT} rows for case {case_id}; not read \
             to the end (no genuine case holds that many decisions)",
            DECISIONS_MAX_PAGES
        )));
    }
    let relay = forum.case_events(case_id).await;
    Ok(ForumView { rows, relay })
}

/// The admitted first-order decision of the forum's chain, as the chain
/// computation and the supersession admission need it.
#[derive(Debug, Clone)]
pub(crate) struct AdmittedRoot {
    pub action: String,
    pub signer: String,
    pub created_at: u64,
    pub request_signer: String,
}

/// The forum's chain for one case, every link verified and admitted.
#[derive(Debug, Clone)]
pub(crate) struct VerifiedChain {
    /// The links, first-order decision first, in chain order.
    pub links: Vec<ChainLink>,
    /// The supersessions' signed events, in chain order (for recording here).
    pub supersessions: Vec<NostrEvent>,
    /// The outcome in force VisionClaw computed from the links.
    pub in_force: OutcomeInForce,
}

fn signed_action(event: &NostrEvent) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(&event.content).ok()?;
    Some(v.get("action")?.as_str()?.trim().to_string())
}

/// Verify the forum's view of `case_id` and compute the outcome in force
/// from it. `admit_root` admits the first-order decision (in the
/// application path,
/// [`crate::handlers::enrichment_proposals_handler::admit_signed_decision`] against the stored case and
/// the request journal). `Err` is the reason nothing may be applied:
/// unreadable or unverifiable rows, a row without a signed event that the
/// relay cannot supply, a link the admission refuses, a chain the forum
/// serves incompletely or with a fork, a forum statement that disagrees with
/// the verified links, or a verified 31403 on the relay the API omits.
pub(crate) fn verify_forum_view(
    case_id: &str,
    view: &ForumView,
    admit_root: &dyn Fn(&NostrEvent) -> Result<AdmittedRoot, String>,
    authority: &DecisionAuthority,
    stored: &crate::adapters::sqlite_enrichment_repository::EnrichmentProposal,
) -> Result<VerifiedChain, ForumFailure> {
    let relay_events: &[NostrEvent] = view.relay.as_deref().unwrap_or(&[]);
    // A chain the store's statement cannot evaluate to its end is unknown,
    // never evaluated truncated.
    if view.rows.len() as i64 > CHAIN_DEPTH_BOUND {
        return Err(ForumFailure::invalid(format!(
            "the forum serves {} decisions on case {case_id}, more than the {CHAIN_DEPTH_BOUND} links the outcome in \
             force can be evaluated over; the outcome is unknown, so nothing is applied",
            view.rows.len()
        )));
    }
    // 1. Every row, with its signed event, read and bound to the row.
    let mut events: Vec<NostrEvent> = Vec::new();
    let mut by_decision: HashMap<String, &ForumDecisionRow> = HashMap::new();
    for row in &view.rows {
        if row.case_id != case_id {
            return Err(ForumFailure::invalid(format!(
                "the forum served decision {} of case {} when asked for case {case_id}",
                row.decision_id, row.case_id
            )));
        }
        let event: NostrEvent = match &row.signed_event {
            Some(v) if !v.is_null() => serde_json::from_value(v.clone()).map_err(|e| {
                ForumFailure::invalid(format!(
                    "the forum's signed event of decision {} is unreadable: {}",
                    row.decision_id,
                    origins_only(&e.to_string())
                ))
            })?,
            _ => {
                let found = relay_events
                    .iter()
                    .find(|e| decision_id_for_event(&e.id).eq_ignore_ascii_case(&row.decision_id))
                    .cloned();
                match (found, &view.relay) {
                    (Some(e), _) => e,
                    (None, Ok(_)) => {
                        return Err(ForumFailure::unreachable(format!(
                            "the forum serves decision {} without its signed event (a row written before forum \
                             commit 0731f75e) and the relay no longer holds it, so it cannot be verified",
                            row.decision_id
                        )))
                    }
                    (None, Err(why)) => {
                        return Err(ForumFailure::unreachable(format!(
                            "the forum serves decision {} without its signed event (a row written before forum \
                             commit 0731f75e) and the relay could not be asked for it ({why}), so it cannot be verified",
                            row.decision_id
                        )))
                    }
                }
            }
        };
        if !decision_id_for_event(&event.id).eq_ignore_ascii_case(&row.decision_id) {
            return Err(ForumFailure::invalid(format!(
                "the forum's decision {} carries signed event {}, whose decision id is {}",
                row.decision_id,
                event.id,
                decision_id_for_event(&event.id)
            )));
        }
        nostr_bbs_core::event::verify_event_strict(&event).map_err(|e| {
            ForumFailure::invalid(format!(
                "the forum's decision {} carries a signed event that does not verify: {e}",
                row.decision_id
            ))
        })?;
        if let Some(pk) = &row.broker_pubkey {
            if !pk.eq_ignore_ascii_case(&event.pubkey) {
                return Err(ForumFailure::invalid(format!(
                    "the forum's decision {} names signer {pk}, but its signed event is signed by {}",
                    row.decision_id, event.pubkey
                )));
            }
        }
        let action = signed_action(&event).unwrap_or_default();
        if status_for_outcome(&row.outcome) != status_for_outcome(&action) {
            return Err(ForumFailure::invalid(format!(
                "the forum records decision {} as '{}', but its signed event says '{action}'",
                row.decision_id, row.outcome
            )));
        }
        by_decision.insert(row.decision_id.to_ascii_lowercase(), row);
        events.push(event);
    }
    // 2. Exactly one first-order decision; at most one successor of each.
    let roots: Vec<&NostrEvent> = events
        .iter()
        .filter(|e| supersedes_target(&e.tags).is_none())
        .collect();
    let root = match roots.as_slice() {
        // Not "no decision": the forum serves a part of the chain, or its
        // relay holds what the API leaves out.
        [] if !events.is_empty() => {
            return Err(ForumFailure::invalid(format!(
                "the forum serves {} superseding decision(s) on case {case_id} without the first-order decision they \
                 start from",
                events.len()
            )))
        }
        [] => {
            relay_omission(case_id, relay_events, &by_decision, &HashSet::new(), authority)?;
            return Err(ForumFailure::disagreement(format!("the forum holds no decision on case {case_id}")));
        }
        [one] => *one,
        many => {
            return Err(ForumFailure::disagreement(format!(
                "the forum holds {} first-order decisions on case {case_id} ({}); a case reopened on the forum \
                 is not applied here",
                many.len(),
                many.iter().map(|e| e.id.as_str()).collect::<Vec<_>>().join(", ")
            )))
        }
    };
    let mut successor: HashMap<String, &NostrEvent> = HashMap::new();
    for e in events
        .iter()
        .filter(|e| supersedes_target(&e.tags).is_some())
    {
        let target = supersedes_target(&e.tags)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if let Some(other) = successor.insert(target.clone(), e) {
            return Err(ForumFailure::invalid(format!(
                "the forum serves two successors of decision {target} on case {case_id} ({} and {})",
                other.id, e.id
            )));
        }
    }
    // 3. The first-order decision admitted; each supersession admitted
    // against the links before it, walking from the decision. A link signed
    // by a key VisionClaw's roster does not include is named as exactly that:
    // the forum took it under its own admins and delegations, and
    // VisionClaw cannot admit it, so the case stops for a person.
    if !authority.roster.contains(&root.pubkey) {
        return Err(off_roster(case_id, root, "first-order decision"));
    }
    let admitted = admit_root(root).map_err(ForumFailure::disagreement)?;
    let root_row = StoredDecision {
        case_id: case_id.to_string(),
        outcome: admitted.action.clone(),
        attributed: true,
        broker_pubkey: Some(admitted.signer.clone()),
        decision_event_id: Some(root.id.to_ascii_lowercase()),
        decision_created_at_s: Some(admitted.created_at.min(i64::MAX as u64) as i64),
        request_signer: Some(admitted.request_signer.clone()),
        ..Default::default()
    };
    let mut links = vec![ChainLink {
        event_id: root.id.to_ascii_lowercase(),
        target: None,
        action: admitted.action.clone(),
        signed_at_s: root_row.decision_created_at_s.unwrap_or_default(),
    }];
    let mut chain: Vec<StoredSupersession> = Vec::new();
    let mut supersessions: Vec<NostrEvent> = Vec::new();
    let mut current = root.id.to_ascii_lowercase();
    while let Some(next) = successor.get(&current) {
        if !authority.roster.contains(&next.pubkey) {
            return Err(off_roster(case_id, next, "supersession"));
        }
        let v = admit_supersession(
            case_id,
            next,
            Some(stored),
            std::slice::from_ref(&root_row),
            &chain,
            authority,
            DecisionChannel::ForumRelay,
        )
        .map_err(|r| {
            ForumFailure::disagreement(format!(
                "the forum's supersession {} is not admissible here: {} {}",
                next.id, r.code, r.error
            ))
        })?;
        chain.push(StoredSupersession {
            superseding_event_id: v.event_id.to_ascii_lowercase(),
            case_id: case_id.to_string(),
            superseded_event_id: v.superseded_event_id.to_ascii_lowercase(),
            superseded_outcome: String::new(),
            superseded_signer: None,
            signer: v.signer.clone(),
            approver_label: Some(v.approver_label.as_str().to_string()),
            action: v.action.clone(),
            reasoning: None,
            signed_at_s: v.created_at.min(i64::MAX as u64) as i64,
            recorded_at_ms: 0,
            authority: v.authority.as_str().to_string(),
            effect: SupersessionEffect::Recorded,
            case_status: String::new(),
        });
        links.push(ChainLink {
            event_id: v.event_id.to_ascii_lowercase(),
            target: Some(current.clone()),
            action: v.action.clone(),
            signed_at_s: v.created_at.min(i64::MAX as u64) as i64,
        });
        supersessions.push((*next).clone());
        current = v.event_id.to_ascii_lowercase();
        if links.len() > events.len() {
            break;
        }
    }
    if links.len() != events.len() {
        let on_chain: HashSet<&str> = links.iter().map(|l| l.event_id.as_str()).collect();
        let off: Vec<&str> = events
            .iter()
            .filter(|e| !on_chain.contains(e.id.to_ascii_lowercase().as_str()))
            .map(|e| e.id.as_str())
            .collect();
        return Err(ForumFailure::invalid(format!(
            "the forum serves decision(s) {} on case {case_id} that are not on the chain from {}: a link the \
             forum did not serve is missing",
            off.join(", "),
            root.id
        )));
    }
    // 4. The forum's own statement of the chain (`superseded_by`) must be
    // the verified chain.
    let mut stated = Vec::new();
    let mut at = decision_id_for_event(&root.id);
    loop {
        let Some(row) = by_decision.get(&at) else {
            return Err(ForumFailure::invalid(format!(
                "the forum names decision {at} on case {case_id} as a link of its chain but did not serve it"
            )));
        };
        stated.push(at.clone());
        match &row.superseded_by {
            Some(next) if stated.len() <= by_decision.len() => at = next.to_ascii_lowercase(),
            Some(_) => {
                return Err(ForumFailure::invalid(format!(
                    "the forum's superseded_by marks on case {case_id} form a loop"
                )))
            }
            None => break,
        }
    }
    let verified: Vec<String> = links
        .iter()
        .map(|l| decision_id_for_event(&l.event_id))
        .collect();
    if stated != verified {
        return Err(ForumFailure::invalid(format!(
            "the forum states the chain {} with {} in force; the verified links give {} with {} in force",
            stated.join(" -> "),
            stated.last().cloned().unwrap_or_default(),
            verified.join(" -> "),
            verified.last().cloned().unwrap_or_default()
        )));
    }
    // 5. Nothing on the relay for this case that the API leaves out. Only a
    // 31403 VisionClaw could admit counts: it verifies, and its
    // signer is on the roster or already signs a link of the API's own
    // chain. Anything else on the relay for this `d` is ignored, so nobody
    // can deny a case by publishing junk under its id.
    let chain_signers: HashSet<String> = events
        .iter()
        .map(|e| e.pubkey.to_ascii_lowercase())
        .collect();
    relay_omission(
        case_id,
        relay_events,
        &by_decision,
        &chain_signers,
        authority,
    )?;
    // 6. The outcome in force, by THE statement over the verified links.
    let in_force = outcome_in_force_of_chain(case_id, &stored.proposal_json, &links)
        .map_err(|e| {
            ForumFailure::unreachable(format!(
                "the forum's chain could not be evaluated here: {e}"
            ))
        })?
        .ok_or_else(|| {
            ForumFailure::disagreement(format!(
                "the forum's chain on case {case_id} has no first-order decision"
            ))
        })?;
    Ok(VerifiedChain {
        links,
        supersessions,
        in_force,
    })
}

/// `Err` when the relay holds a decision on `case_id` that VisionClaw could
/// admit (it verifies, and its signer is on the roster or among
/// `chain_signers`) and the API did not serve.
fn relay_omission(
    case_id: &str,
    relay_events: &[NostrEvent],
    by_decision: &HashMap<String, &ForumDecisionRow>,
    chain_signers: &HashSet<String>,
    authority: &DecisionAuthority,
) -> Result<(), ForumFailure> {
    for e in relay_events {
        let decision = decision_id_for_event(&e.id);
        if e.kind != crate::services::acsp::events::KIND_ACTION_RESPONSE as u64
            || nostr_bbs_core::governance::extract_d_tag(&e.tags) != Some(case_id)
            || by_decision.contains_key(&decision)
        {
            continue;
        }
        if nostr_bbs_core::event::verify_event_strict(e).is_err() {
            info!("[ACSP] case {case_id}: relay event {} does not verify; ignored for the cross-check", e.id);
            continue;
        }
        let signer = e.pubkey.to_ascii_lowercase();
        if !authority.roster.contains(&signer) && !chain_signers.contains(&signer) {
            info!(
                "[ACSP] case {case_id}: relay decision {} is signed by {signer}, neither on the roster nor a signer of \
                 the forum's chain; ignored for the cross-check",
                e.id
            );
            continue;
        }
        return Err(ForumFailure::new(
            FailureClass::NotYetConsistent,
            format!(
                "the forum is not yet consistent: its relay holds decision {} on case {case_id} (signed by {}) that its \
                 decisions API does not list",
                e.id, e.pubkey
            ),
        ));
    }
    Ok(())
}

/// The failure of a forum chain that holds a link signed by a key
/// VisionClaw's roster does not include.
fn off_roster(case_id: &str, link: &NostrEvent, what: &str) -> ForumFailure {
    ForumFailure::disagreement(format!(
        "the forum holds a link signed by {}, which VisionClaw's roster does not include (its {what} {} on case \
         {case_id}): the forum admitted it under its own admins and delegated reviewers; VisionClaw cannot admit it, \
         so the case is not applied; a person must look (put the key on {} or have a roster key decide)",
        link.pubkey,
        link.id,
        crate::services::signed_decision::DECISION_APPROVERS_ENV
    ))
}

/// Whether the verified forum chain lets VisionClaw apply its local
/// approval `local_root` now: the forum's first-order decision IS that
/// approval, and the outcome in force VisionClaw computed is an approval
/// with every link approval-class ([`OutcomeInForce::permits_application`]).
/// `forward` is what forwarding the local approval to the forum did, if
/// recorded, so an approval the forum never stored says why.
pub(crate) fn judge(
    chain: &VerifiedChain,
    local_root: &str,
    forward: Option<&str>,
) -> Result<(), ForumFailure> {
    let root = &chain.links[0].event_id;
    if !root.eq_ignore_ascii_case(local_root) {
        return Err(ForumFailure::disagreement(format!(
            "the forum's decision on this case is {root}, not the approval {local_root} recorded here{}",
            forward_note(forward)
        )));
    }
    let f = &chain.in_force;
    if f.permits_application() {
        return Ok(());
    }
    if f.depth >= CHAIN_DEPTH_BOUND {
        Err(ForumFailure::invalid(format!(
            "the forum's chain reaches {} supersessions, the most the outcome in force can be evaluated over; the \
             outcome is unknown, so nothing is applied",
            f.depth
        )))
    } else if f.is_approval() {
        Err(ForumFailure::disagreement(format!(
            "on the forum the approval was superseded and brought back into force ({} after {} supersession(s)); a \
             reinstated approval is never applied automatically: re-propose the subject",
            f.event_id, f.depth
        )))
    } else {
        Err(ForumFailure::disagreement(format!(
            "the forum's outcome in force is '{}' ({}, after {} supersession(s)), not an approval",
            f.outcome, f.event_id, f.depth
        )))
    }
}

/// How the reason of an approval the forum does not hold explains it.
pub(crate) fn forward_note(forward: Option<&str>) -> String {
    forward_note_without(forum_addresses(), forward)
}

/// [`forward_note`] without what repeats one of `addresses`: an answer stored earlier can.
fn forward_note_without(addresses: &[String], forward: Option<&str>) -> String {
    match forward {
        Some(f) if f.starts_with("published") => {
            " (it was forwarded to the forum and published there, but the forum's record does not hold it)".into()
        }
        Some(f) => format!(" (forwarding it to the forum did not succeed: {}; the forum never stored it)", own_words(addresses, f).unwrap_or_else(|| WORDS_LEFT_OUT.to_owned())),
        None => " (no forward of it to the forum is recorded here)".into(),
    }
}

/// The outcome of asking the forum about one case.
#[derive(Debug)]
pub(crate) struct ForumAnswer {
    /// `Ok` when the case may be applied (with, when the relay could not be
    /// consulted, why: the case is then confirmed by the API only); otherwise
    /// why not, with its class.
    pub verdict: Result<Option<String>, ForumFailure>,
    /// The verified chain, when the view verified (its links are recorded
    /// here whatever the verdict).
    pub chain: Option<VerifiedChain>,
}

/// The approval recorded here that the forum is asked to confirm.
#[derive(Debug, Clone)]
pub(crate) struct LocalRoot {
    pub event_id: String,
    /// Its signer (a roster key), when the stored event is readable.
    pub signer: Option<String>,
}

/// Ask the forum about `case_id` and judge its answer against the local
/// approval `local`. A failed or incomplete read, or a view that does not
/// verify, is never "no rejections": it is a reason not to apply.
pub(crate) async fn ask_forum(
    forum: &impl ForumReader,
    case_id: &str,
    stored: &crate::adapters::sqlite_enrichment_repository::EnrichmentProposal,
    admit_root: &dyn Fn(&NostrEvent) -> Result<AdmittedRoot, String>,
    authority: &DecisionAuthority,
    local: &LocalRoot,
    forward: Option<&str>,
) -> ForumAnswer {
    let view = match read_forum_view(forum, case_id).await {
        Ok(v) => v,
        Err(e) => {
            return ForumAnswer {
                verdict: Err(e),
                chain: None,
            }
        }
    };
    let api_only = view.relay.as_ref().err().map(|why| {
        warn!(
            "[ACSP] case {case_id}: the relay was not consulted beside the forum's decisions API ({why}); the case is \
             confirmed by the API only"
        );
        format!("confirmed by API only (the relay was not consulted: {why})")
    });
    match verify_forum_view(case_id, &view, admit_root, authority, stored) {
        Ok(chain) => {
            let verdict = judge(&chain, &local.event_id, forward).map(|()| api_only);
            ForumAnswer {
                verdict,
                chain: Some(chain),
            }
        }
        Err(e) if e.why.starts_with("the forum holds no decision") => {
            let refused_forward = forward.is_some_and(|f| !f.starts_with("published"));
            // "The forum does not hold it" takes both answers, API and relay.
            let class = match &view.relay {
                _ if refused_forward => FailureClass::Disagreement,
                Ok(_) => FailureClass::NotHeld,
                Err(why) => {
                    return ForumAnswer {
                        verdict: Err(ForumFailure::unreachable(format!(
                            "{}, and the relay could not be asked whether it does ({why})",
                            e.why
                        ))),
                        chain: None,
                    }
                }
            };
            let why = match (&local.signer, refused_forward) {
                (Some(signer), true) => format!(
                    "{}: the forum refused to store the approval {} of roster key {signer}{} (a roster key must be a \
                     forum admin, or a reviewer delegated for this case on the forum, for its approval to be applied)",
                    e.why,
                    local.event_id,
                    forward_note(forward)
                ),
                _ => format!(
                    "{}: the forum does not hold this decision: the approval {} recorded here is not on the forum{}; \
                     asked again every {} min and applied only once the forum serves it",
                    e.why,
                    local.event_id,
                    forward_note(forward),
                    crate::actors::case_application::FORUM_RETRY_MAX.as_secs() / 60
                ),
            };
            ForumAnswer {
                verdict: Err(ForumFailure::new(class, why)),
                chain: None,
            }
        }
        Err(e) => ForumAnswer {
            verdict: Err(e),
            chain: None,
        },
    }
}

// ---------------------------------------------------------------------------
// The live forum: the decisions API over HTTP (NIP-98) and the relay
// ---------------------------------------------------------------------------

/// The forum as this server reaches it: the decisions API at
/// [`FORUM_API_URL_ENV`], authenticated with NIP-98 under the panel key, and
/// the relay pool for the `#d` read.
#[derive(Clone)]
pub struct LiveForum {
    /// The validated API origin, or why there is none ([`forum_api_url`]).
    pub(crate) api: Result<String, String>,
    pub(crate) http: reqwest::Client,
    pub(crate) secret: [u8; 32],
    pub(crate) relay: nostr_sdk::Client,
    pub(crate) health: ForumHealth,
}

/// Forum-controlled text in a reason or a log line: at most `n` characters,
/// control characters replaced.
fn quoted(text: &str, n: usize) -> String {
    text.chars()
        .take(n)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// What the forum at `api` said, for a reason ([`own_words`]).
fn words_of_the_forum(api: &str, said: &str) -> String {
    own_words(&[api], said).unwrap_or_else(|| WORDS_LEFT_OUT.to_owned())
}

/// Read at most [`FORUM_MAX_BODY_BYTES`] of a response body; longer is `Err`.
pub(crate) async fn bounded_body(mut resp: reqwest::Response) -> Result<Vec<u8>, ForumFailure> {
    if resp
        .content_length()
        .is_some_and(|n| n as usize > FORUM_MAX_BODY_BYTES)
    {
        return Err(ForumFailure::invalid(format!(
            "the answer declares {} bytes, more than the {FORUM_MAX_BODY_BYTES} read",
            resp.content_length().unwrap_or_default()
        )));
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| {
        ForumFailure::unreachable(format!("the body could not be read: {}", e.without_url()))
    })? {
        if body.len() + chunk.len() > FORUM_MAX_BODY_BYTES {
            return Err(ForumFailure::invalid(format!(
                "the answer is longer than the {FORUM_MAX_BODY_BYTES} bytes read"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// How far the forum's clock (its `Date` header) is from this server's, in
/// seconds, when the answer carries one.
fn clock_skew_s(resp: &reqwest::Response) -> Option<i64> {
    let date = resp.headers().get(reqwest::header::DATE)?.to_str().ok()?;
    let theirs = chrono::DateTime::parse_from_rfc2822(date.trim())
        .ok()?
        .timestamp();
    Some(chrono::Utc::now().timestamp() - theirs)
}

impl LiveForum {
    /// The forum as reached at `api` (validated here with [`forum_api_url`])
    /// with the panel key `secret` and the relay pool `relay`, reporting into
    /// `health`.
    pub(crate) fn new(
        api: Option<&str>,
        http: reqwest::Client,
        secret: [u8; 32],
        relay: nostr_sdk::Client,
        health: ForumHealth,
    ) -> Self {
        Self {
            api: forum_api_url(api),
            http,
            secret,
            relay,
            health,
        }
    }

    /// The request URL of one page (the exact URL the NIP-98 token signs).
    fn page_url(
        api: &str,
        case_id: &str,
        offset: u32,
        limit: u32,
    ) -> Result<reqwest::Url, ForumFailure> {
        let api = forum_api_url(Some(api)).map_err(ForumFailure::not_configured)?;
        let base = format!("{api}/api/governance/decisions");
        reqwest::Url::parse_with_params(
            &base,
            &[
                ("case_id", case_id.to_string()),
                ("limit", limit.to_string()),
                ("offset", offset.to_string()),
            ],
        )
        .map_err(|e| {
            ForumFailure::not_configured(format!(
                "{FORUM_API_URL_ENV} '{}' is not a usable URL: {e}",
                origin(&api)
            ))
        })
    }

    /// One page, classified (the module documentation's table).
    async fn read_page(
        &self,
        case_id: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ForumDecisionRow>, ForumFailure> {
        let api = self
            .api
            .as_deref()
            .map_err(|why| ForumFailure::not_configured(why.clone()))?;
        let url = Self::page_url(api, case_id, offset, limit)?;
        let shown = origin(url.as_str());
        let auth =
            nostr_bbs_core::nip98::sign_request_header(&self.secret, url.as_str(), "GET", None)
                .map_err(|e| {
                    ForumFailure::not_configured(format!(
                        "the NIP-98 token could not be signed: {e}"
                    ))
                })?;
        let resp = self
            .http
            .get(url.clone())
            .header(reqwest::header::AUTHORIZATION, auth)
            .timeout(FORUM_REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|e| ForumFailure::unreachable(format!("GET {shown}: {}", e.without_url())))?;
        let status = resp.status();
        if status.is_redirection() {
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
                .map(str::to_string);
            return Err(redirect_refused(
                "GET",
                url.as_str(),
                status.as_u16(),
                location.as_deref(),
            ));
        }
        let skew = clock_skew_s(&resp);
        let body = bounded_body(resp)
            .await
            .map_err(|f| ForumFailure::new(f.class, format!("GET {shown}: {}", f.why)))?;
        // Only for an error: reading the whole of a long answer takes time.
        let snippet = || {
            quoted(
                &words_of_the_forum(api, &String::from_utf8_lossy(&body)),
                200,
            )
        };
        match status.as_u16() {
            s if (200..300).contains(&s) => serde_json::from_slice::<DecisionsResponse>(&body)
                .map(|r| r.decisions)
                .map_err(|e| ForumFailure::invalid(format!("GET {shown}: the answer is not the decisions API's shape: {}", words_of_the_forum(api, &e.to_string())))),
            401 | 403 => {
                let clock = match skew {
                    Some(s) if s.abs() > nostr_bbs_core::nip98::TIMESTAMP_TOLERANCE as i64 => format!(
                        "this server's clock is {s} s from the forum's (its Date header), beyond the forum's {} s \
                         NIP-98 window: correct the clock",
                        nostr_bbs_core::nip98::TIMESTAMP_TOLERANCE
                    ),
                    Some(s) => format!(
                        "the clocks agree within {} s, so check that {FORUM_API_URL_ENV} is the origin the forum \
                         sees (the token signs the exact URL) and that the panel key is accepted",
                        s.abs()
                    ),
                    None => format!(
                        "check this server's clock (the forum allows {} s) and that {FORUM_API_URL_ENV} is the origin \
                         the forum sees",
                        nostr_bbs_core::nip98::TIMESTAMP_TOLERANCE
                    ),
                };
                Err(ForumFailure::not_configured(format!(
                    "GET {shown} answered {status}: the forum refuses this server's NIP-98 token ({}); {clock}",
                    snippet()
                )))
            }
            404 => Err(ForumFailure::not_configured(format!(
                "GET {shown} answered 404: no decisions API at {FORUM_API_URL_ENV} (a forum without it, or the wrong \
                 origin) ({})",
                snippet()
            ))),
            _ => Err(ForumFailure::unreachable(format!("GET {shown} answered {status}: {}", snippet()))),
        }
    }
}

impl ForumReader for LiveForum {
    async fn decisions_page(
        &self,
        case_id: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ForumDecisionRow>, ForumFailure> {
        let page = self.read_page(case_id, offset, limit).await;
        match &page {
            Ok(_) => self.health.note_ok(),
            Err(f) if f.class == FailureClass::NotConfigured && self.api.is_ok() => {
                self.health.set_fault(&f.why)
            }
            Err(_) => {}
        }
        page
    }

    async fn case_events(&self, case_id: &str) -> Result<Vec<NostrEvent>, String> {
        crate::services::acsp::client::case_events(&self.relay, case_id, FORUM_REQUEST_TIMEOUT)
            .await
    }

    fn health(&self) -> Option<&ForumHealth> {
        Some(&self.health)
    }
}

// ---------------------------------------------------------------------------
// The roster against the forum's authority, at start-up
// ---------------------------------------------------------------------------

/// The relay worker's HTTP origin for its public routes, from the relay's
/// websocket URL: `wss://h` → `https://h`; `ws://` only on a loopback host.
pub(crate) fn relay_http_origin(relay_url: &str) -> Option<String> {
    let url = reqwest::Url::parse(relay_url).ok()?;
    let scheme = match url.scheme() {
        "wss" => "https",
        "ws" => "http",
        _ => return None,
    };
    let host = url.host_str()?;
    let origin = match url.port() {
        Some(p) => format!("{scheme}://{host}:{p}"),
        None => format!("{scheme}://{host}"),
    };
    forum_api_url(Some(&origin)).ok()
}

/// Which roster keys the forum's public routes do not show as able to
/// decide, as lines logged ONCE at INFO, "could not be checked";
/// empty when every key is covered. Never a warning: a key these routes do
/// not list may still be a static admin, or be delegated a case, so the
/// check cannot assess it (the warning named the
/// owner's own key, a static admin, on every start).
///
/// The forum takes a kind-31403 only from an admin, or from a `reviewer`
/// delegated for that case (forum `nip_handlers.rs`, `response_admission`).
/// Its NIP-11 document names no admin (`pubkey` is left empty), and no route
/// lists the admins: the relay's public `GET /api/check-whitelist?pubkey=`
/// reports `isAdmin` from its database only (not the static
/// `ADMIN_PUBKEYS`), and the auth worker's `GET /api/governance/roles` (any
/// NIP-98) lists reviewer roles. Per-case delegation cannot be read ahead of
/// a case. So a key named here MAY still decide (a static admin, or once an
/// admin delegates it a case); the warning says so.
pub(crate) async fn roster_coverage(
    http: &reqwest::Client,
    relay_http: Option<&str>,
    api: Option<&str>,
    secret: &[u8; 32],
    roster: &ApproverRoster,
) -> Vec<String> {
    let timeout = std::time::Duration::from_secs(5);
    let mut out = Vec::new();
    let keys: Vec<(String, String)> = roster
        .entries()
        .map(|(k, l)| (k.to_string(), l.as_str().to_string()))
        .collect();
    if keys.is_empty() {
        return out;
    }
    let mut reviewers: HashSet<String> = HashSet::new();
    let mut roles_read = false;
    if let Some(api) = api {
        let url = format!("{api}/api/governance/roles");
        if let Ok(auth) = nostr_bbs_core::nip98::sign_request_header(secret, &url, "GET", None) {
            if let Ok(resp) = http
                .get(&url)
                .header(reqwest::header::AUTHORIZATION, auth)
                .timeout(timeout)
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Ok(body) = bounded_body(resp).await {
                        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
                            roles_read = true;
                            for r in v["roles"].as_array().into_iter().flatten() {
                                if r["role"].as_str() == Some("reviewer") {
                                    if let Some(pk) = r["pubkey"].as_str() {
                                        reviewers.insert(pk.to_ascii_lowercase());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut unchecked = Vec::new();
    let mut unasked = Vec::new();
    for (key, label) in &keys {
        let admin = match relay_http {
            Some(origin) => {
                let url = format!("{origin}/api/check-whitelist?pubkey={key}");
                match http.get(&url).timeout(timeout).send().await {
                    Ok(resp) if resp.status().is_success() => match bounded_body(resp).await {
                        Ok(body) => serde_json::from_slice::<serde_json::Value>(&body)
                            .ok()
                            .and_then(|v| v["isAdmin"].as_bool()),
                        Err(_) => None,
                    },
                    _ => None,
                }
            }
            None => None,
        };
        match admin {
            Some(true) => {}
            _ if reviewers.contains(key) => {}
            // The public check reads the relay's database only: a static
            // `ADMIN_PUBKEYS` admin reads `false` there, and per-case
            // delegations cannot be read ahead of a case, so `false` cannot be
            // assessed.
            Some(false) => unchecked.push(format!("{key} ({label})")),
            None => unasked.push(format!("{key} ({label})")),
        }
        let _ = roles_read;
    }
    if !unchecked.is_empty() {
        out.push(format!(
            "roster key(s) {} could not be checked: the forum's public whitelist check does not list them as admins, \
             but it does not see the static ADMIN_PUBKEYS admins, and per-case reviewer delegations cannot be read \
             ahead of a case; a roster key the forum will not accept a decision from never has an approval applied \
             (its approval is recorded here, refused by the forum, and the case says so)",
            unchecked.join(", ")
        ));
    }
    if !unasked.is_empty() {
        out.push(format!(
            "roster key(s) {} could not be checked: no answer from the relay's /api/check-whitelist",
            unasked.join(", ")
        ));
    }
    out
}

impl LiveForum {
    /// The newest kind-31402 on the relay with `d` = `case_id` signed by
    /// `author` (hex), or `None` when the relay holds none (`vault apply`).
    pub(crate) async fn case_request(
        &self,
        case_id: &str,
        author: &str,
    ) -> Result<Option<NostrEvent>, String> {
        use nostr_sdk::prelude::{Filter, Kind, PublicKey};
        let author = PublicKey::from_hex(author).map_err(|e| format!("author key: {e}"))?;
        let filter = Filter::new()
            .kind(Kind::Custom(
                nostr_bbs_core::governance::KIND_ACTION_REQUEST as u16,
            ))
            .identifier(case_id)
            .author(author)
            .limit(10);
        let events =
            crate::services::acsp::client::fetch_filter(&self.relay, filter, FORUM_REQUEST_TIMEOUT)
                .await?;
        let newest = events.into_iter().max_by_key(|e| e.created_at);
        newest
            .map(|e| {
                serde_json::from_str::<NostrEvent>(&nostr_sdk::JsonUtil::as_json(&e))
                    .map_err(|err| format!("relay event {} is not a forum event: {err}", e.id))
            })
            .transpose()
    }

    /// The event `id` as the relay serves it, or `None` when it holds no
    /// such event (`vault verify` fetching the proposal a stamp cites).
    pub(crate) async fn event_by_id(&self, id: &str) -> Result<Option<NostrEvent>, String> {
        use nostr_sdk::prelude::{EventId, Filter};
        let id = EventId::from_hex(id).map_err(|e| format!("event id: {e}"))?;
        let events = crate::services::acsp::client::fetch_filter(
            &self.relay,
            Filter::new().id(id).limit(1),
            FORUM_REQUEST_TIMEOUT,
        )
        .await?;
        events
            .into_iter()
            .next()
            .map(|e| {
                serde_json::from_str::<NostrEvent>(&nostr_sdk::JsonUtil::as_json(&e))
                    .map_err(|err| format!("relay event {} is not a forum event: {err}", e.id))
            })
            .transpose()
    }

    /// Post one application stage of the receipt of decision
    /// `response_event_id` (`POST /api/governance/receipts/{id}/application`,
    /// NIP-98 over the body, under this forum's key, which must be the key
    /// that raised the case, registered as an agent).
    ///
    /// Read against the forum's endpoint (`governance_api.rs`
    /// `handle_receipt_application`, branch `fix/estate-audit-2026-12-20` at
    /// `d4702f65`): only a `200` whose body names
    /// this receipt and this stage is [`ReceiptAnswer::Accepted`]. A `409`
    /// "stage would regress or repeat" says the forum holds this stage or a
    /// later one, but not which, nor who recorded it (an admin's
    /// `not-applied` reads the same as this key's own earlier `applied`), so
    /// it is [`ReceiptAnswer::NotAdvanced`], never success. The other `409`s
    /// ("has not reached projection-committed", "requires consumer-received
    /// first") are not yet, and a lost compare-and-swap ("changed
    /// concurrently") is retried once: both `unreachable`. `403` (not a
    /// registered agent, not the case's owner) is `not-configured`.
    pub(crate) async fn post_receipt_stage(
        &self,
        response_event_id: &str,
        stage: &str,
        acknowledgement: &str,
    ) -> Result<ReceiptAnswer, ForumFailure> {
        let api = self
            .api
            .as_deref()
            .map_err(|why| ForumFailure::not_configured(why.clone()))?;
        let id = response_event_id.to_ascii_lowercase();
        let url = format!("{api}/api/governance/receipts/{id}/application");
        let shown = origin(&url);
        let body = serde_json::to_vec(
            &serde_json::json!({ "stage": stage, "acknowledgement": acknowledgement }),
        )
        .map_err(|e| ForumFailure::invalid(e.to_string()))?;
        for attempt in 0..2 {
            let auth =
                nostr_bbs_core::nip98::sign_request_header(&self.secret, &url, "POST", Some(&body))
                    .map_err(|e| {
                        ForumFailure::not_configured(format!(
                            "the NIP-98 token could not be signed: {e}"
                        ))
                    })?;
            let resp = self
                .http
                .post(&url)
                .header(reqwest::header::AUTHORIZATION, auth)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.clone())
                .timeout(FORUM_REQUEST_TIMEOUT)
                .send()
                .await
                .map_err(|e| {
                    ForumFailure::unreachable(format!("POST {shown}: {}", e.without_url()))
                })?;
            let status = resp.status().as_u16();
            if resp.status().is_redirection() {
                let location = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .map(str::to_string);
                return Err(redirect_refused("POST", &url, status, location.as_deref()));
            }
            let raw = bounded_body(resp).await?;
            let text = String::from_utf8_lossy(&raw);
            // What the code reads of the answer, and what a person is told of it.
            let said = quoted(&origins_only(&text), 300);
            let answer = quoted(&words_of_the_forum(api, &text), 300);
            match status {
                200..=299 => {
                    let v: serde_json::Value = serde_json::from_slice(&raw).unwrap_or_default();
                    let names_it = v.get("stage").and_then(|s| s.as_str()) == Some(stage)
                        && v.get("event_id").and_then(|s| s.as_str()).is_some_and(|e| e.eq_ignore_ascii_case(&id));
                    if !names_it {
                        return Err(ForumFailure::invalid(format!(
                            "POST {shown} answered {status} without naming receipt {id} at stage '{stage}': {answer}"
                        )));
                    }
                    self.health.note_ok();
                    return Ok(ReceiptAnswer::Accepted);
                }
                409 if said.contains("would regress or repeat") => return Ok(ReceiptAnswer::NotAdvanced(answer)),
                409 if said.contains("changed concurrently") && attempt == 0 => continue,
                401 | 403 => {
                    return Err(ForumFailure::not_configured(format!(
                        "POST {shown} answered {status}: {answer} (the receipt may be posted only by the key that raised \
                         the case, registered as an agent on the forum, or by an admin)"
                    )))
                }
                _ => return Err(ForumFailure::unreachable(format!("POST {shown} answered {status}: {answer}"))),
            }
        }
        Err(ForumFailure::unreachable(format!(
            "POST {shown}: the receipt kept changing concurrently"
        )))
    }
}

/// What the forum's receipt endpoint said to one stage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReceiptAnswer {
    /// It recorded this stage now (a `200` naming the receipt and the stage).
    Accepted,
    /// It refused the stage as a regression or repeat: it holds this stage
    /// or a later one, it does not say which or whose. The forum's text.
    NotAdvanced(String),
}

#[cfg(test)]
pub(crate) mod test_forum {
    //! A fake forum for tests here and in `services::vault_apply`: its
    //! decisions API, receipt endpoint, roles route and the relay's public
    //! whitelist check over real HTTP/1.1, NIP-98 checked with the forum
    //! kit's own verifier against the exact request URL, method and body, as
    //! the forum's auth worker checks it. The receipt endpoint follows the
    //! forum's rules (`governance_api.rs` `handle_receipt_application` and
    //! `plan_application_advance` at `fix/estate-audit-2026-12-20` d01eb549):
    //! only the agent that raised the case, or an admin, may post; the stage
    //! must advance by `nostr_bbs_core::governance::can_advance_stage`; the
    //! write is a compare-and-swap.
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex};

    use nostr_sdk::prelude::*;

    use super::decision_id_for_event;

    /// The forum's `broker_decisions` as the fake API serves them.
    #[derive(Debug, Clone)]
    pub(crate) struct Row {
        pub(crate) decision_id: String,
        pub(crate) case_id: String,
        pub(crate) outcome: String,
        pub(crate) broker_pubkey: String,
        pub(crate) prior: Option<String>,
        pub(crate) superseded_by: Option<String>,
        pub(crate) decided_at: u64,
        pub(crate) signed_event: Option<serde_json::Value>,
    }

    /// The forum's state: its decision rows and how its API behaves.
    #[derive(Default)]
    pub(crate) struct Forum {
        pub(crate) rows: Vec<Row>,
        /// The API answers 503 for every request.
        pub(crate) down: bool,
        /// The API answers 503 for these cases.
        pub(crate) failing: HashSet<String>,
        /// Every URL the API answered, after its NIP-98 check.
        pub(crate) asked: Vec<String>,
        /// The API refuses every token (401), as the forum does for a token
        /// outside its 60 s window.
        pub(crate) unauthorised: bool,
        /// The API's `Date` header is this many seconds behind this machine.
        pub(crate) skew_s: Option<i64>,
        /// Keys the relay's public whitelist check calls admins.
        pub(crate) admins: HashSet<String>,
        /// Keys the auth worker's roles route lists as reviewers.
        pub(crate) reviewers: Vec<String>,
        /// `broker_cases.created_by`: the key that raised each case.
        pub(crate) cases: HashMap<String, String>,
        /// `governance_receipts`: the stage of each decision's receipt and
        /// its case.
        pub(crate) receipts: HashMap<String, (String, String)>,
        /// Every receipt stage the endpoint accepted: (decision, stage,
        /// caller).
        pub(crate) accepted: Vec<(String, String, String)>,
        /// Active rows of the relay's `agent_registry`.
        pub(crate) agents: HashSet<String>,
        /// The next receipt write loses its compare-and-swap (another writer
        /// moved the row between the read and the write).
        pub(crate) lose_next_swap: bool,
    }

    impl Forum {
        /// A request (31402) the relay took: the case is raised by its signer.
        pub(crate) fn raise(&mut self, request: &Event) {
            self.cases.insert(
                request.tags.identifier().unwrap().to_string(),
                request.pubkey.to_hex(),
            );
        }

        /// Project a 31403 as the forum's relay does: a decision row (and
        /// its receipt at `projection-committed`); a supersession marks the
        /// row it names `superseded_by`.
        pub(crate) fn project(&mut self, e: &Event) {
            let content: serde_json::Value = serde_json::from_str(&e.content).unwrap();
            let target = e
                .tags
                .iter()
                .find(|t| {
                    t.as_slice().len() >= 4
                        && t.as_slice()[0] == "e"
                        && t.as_slice()[3] == "supersedes"
                })
                .map(|t| t.as_slice()[1].clone());
            let id = decision_id_for_event(&e.id.to_hex());
            if let Some(t) = &target {
                let prior = decision_id_for_event(t);
                if let Some(r) = self.rows.iter_mut().find(|r| r.decision_id == prior) {
                    r.superseded_by = Some(id.clone());
                }
            }
            let case_id = e.tags.identifier().unwrap().to_string();
            self.receipts.insert(
                e.id.to_hex(),
                ("projection-committed".into(), case_id.clone()),
            );
            self.rows.push(Row {
                decision_id: id,
                case_id,
                outcome: content["action"].as_str().unwrap().to_string(),
                broker_pubkey: e.pubkey.to_hex(),
                prior: target.map(|t| decision_id_for_event(&t)),
                superseded_by: None,
                decided_at: e.created_at.as_u64(),
                signed_event: Some(serde_json::from_str(&e.as_json()).unwrap()),
            });
        }

        pub(crate) fn row(&mut self, e: &Event) -> &mut Row {
            let id = decision_id_for_event(&e.id.to_hex());
            self.rows.iter_mut().find(|r| r.decision_id == id).unwrap()
        }

        /// How many `applied` stages the endpoint accepted for `decision`.
        pub(crate) fn applied_count(&self, decision: &str) -> usize {
            self.accepted
                .iter()
                .filter(|(d, s, _)| d == decision && s == "applied")
                .count()
        }

        fn answer(&mut self, url: &reqwest::Url) -> (u16, String) {
            let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
            let case = q.get("case_id").cloned().unwrap_or_default();
            if self.down || self.failing.contains(&case) {
                return (503, r#"{"error":"unavailable"}"#.into());
            }
            self.asked.push(url.to_string());
            let limit = q
                .get("limit")
                .and_then(|l| l.parse::<usize>().ok())
                .unwrap_or(100)
                .clamp(1, 200);
            let offset = q
                .get("offset")
                .and_then(|o| o.parse::<usize>().ok())
                .unwrap_or(0);
            let mut rows: Vec<&Row> = self.rows.iter().filter(|r| r.case_id == case).collect();
            rows.sort_by(|a, b| b.decided_at.cmp(&a.decided_at));
            let page: Vec<serde_json::Value> = rows
                .into_iter()
                .skip(offset)
                .take(limit)
                .map(|r| {
                    serde_json::json!({
                        "decision_id": r.decision_id, "case_id": r.case_id, "outcome": r.outcome,
                        "outcome_detail": null, "broker_pubkey": r.broker_pubkey, "reasoning": "",
                        "prior_decision_id": r.prior, "superseded_by": r.superseded_by,
                        "decided_at": r.decided_at as f64, "signed_event": r.signed_event,
                    })
                })
                .collect();
            (
                200,
                serde_json::json!({ "decisions": page, "limit": limit, "offset": offset })
                    .to_string(),
            )
        }

        /// `POST /api/governance/receipts/{id}/application` by `caller`.
        fn receipt(&mut self, decision: &str, caller: &str, body: &[u8]) -> (u16, String) {
            use nostr_bbs_core::governance::{can_advance_stage, ReceiptStage};
            let err = |s: u16, m: &str| (s, serde_json::json!({ "error": m }).to_string());
            let unknown =
                "stage must be one of consumer-received, applied, not-applied, applied-manually";
            let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
                return err(400, "bad body: not JSON");
            };
            let Some(requested) = v["stage"].as_str().and_then(ReceiptStage::parse) else {
                return err(400, unknown);
            };
            let Some((current, case_id)) = self.receipts.get(decision).cloned() else {
                return err(404, "receipt not found");
            };
            let current_stage = ReceiptStage::parse(&current).unwrap();
            if !requested.is_application_stage() {
                return err(400, unknown);
            }
            if !self.admins.contains(caller) {
                if !self.agents.contains(caller) {
                    return err(
                        403,
                        "only a registered agent or an admin may report an application stage",
                    );
                }
                if self.cases.get(&case_id).map(String::as_str) != Some(caller) {
                    return err(403, "only the agent that raised this case, or an admin, may report its application stage");
                }
            }
            if let Err(e) = can_advance_stage(current_stage, requested) {
                return err(409, &format!("receipt stage would not advance: {e}"));
            }
            if std::mem::take(&mut self.lose_next_swap) {
                return err(409, "receipt stage changed concurrently; re-read and retry");
            }
            self.receipts.insert(
                decision.to_string(),
                (requested.as_str().to_string(), case_id.clone()),
            );
            self.accepted.push((
                decision.to_string(),
                requested.as_str().to_string(),
                caller.to_string(),
            ));
            (
                200,
                serde_json::json!({
                    "ok": true, "event_id": decision, "case_id": case_id, "stage": requested.as_str(),
                    "previous_stage": current, "applied_at": 0, "applied_by": caller,
                })
                .to_string(),
            )
        }
    }

    /// Serve `forum` over real HTTP/1.1 (one request per connection);
    /// returns its origin.
    pub(crate) async fn serve_api(forum: Arc<Mutex<Forum>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let origin = base.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let forum = forum.clone();
                let origin = origin.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let head_end = loop {
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                        match stream.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let header = |name: &str| {
                        head.split("\r\n")
                            .filter_map(|l| l.split_once(':'))
                            .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
                            .map(|(_, v)| v.trim().to_string())
                    };
                    let length: usize = header("content-length")
                        .and_then(|l| l.parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + length {
                        match stream.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let body = buf[head_end..head_end + length].to_vec();
                    let request_line = head.split("\r\n").next().unwrap_or_default().to_string();
                    let method = request_line.split(' ').next().unwrap_or("GET").to_string();
                    let target = request_line.split(' ').nth(1).unwrap_or("/").to_string();
                    let url = reqwest::Url::parse(&format!("{origin}{target}")).unwrap();
                    let payload = (method == "POST").then_some(body.as_slice());
                    let token = header("authorization").and_then(|a| {
                        nostr_bbs_core::nip98::verify_token(&a, url.as_str(), &method, payload).ok()
                    });
                    let authed = token.is_some();
                    let caller = token
                        .map(|t| t.pubkey.to_ascii_lowercase())
                        .unwrap_or_default();
                    let path = url.path().to_string();
                    let receipt_of = path
                        .strip_prefix("/api/governance/receipts/")
                        .and_then(|r| r.strip_suffix("/application"))
                        .map(str::to_string);
                    let (status, body) = match (method.as_str(), path.as_str(), receipt_of) {
                        // The relay worker's public whitelist check.
                        ("GET", "/api/check-whitelist", _) => {
                            let pk = url
                                .query_pairs()
                                .find(|(k, _)| k == "pubkey")
                                .map(|(_, v)| v.to_string());
                            let admin =
                                pk.is_some_and(|pk| forum.lock().unwrap().admins.contains(&pk));
                            (
                                200,
                                serde_json::json!({ "isWhitelisted": admin, "isAdmin": admin })
                                    .to_string(),
                            )
                        }
                        (_, _, _) if !authed || forum.lock().unwrap().unauthorised => {
                            (401, r#"{"error":"Invalid NIP-98 token"}"#.to_string())
                        }
                        ("GET", "/api/governance/agents", _) => {
                            let agents: Vec<serde_json::Value> = forum
                                .lock()
                                .unwrap()
                                .agents
                                .iter()
                                .map(|pk| serde_json::json!({ "pubkey": pk, "active": 1.0 }))
                                .collect();
                            (200, serde_json::json!({ "agents": agents }).to_string())
                        }
                        ("GET", "/api/governance/roles", _) => {
                            let roles: Vec<serde_json::Value> = forum
                                .lock()
                                .unwrap()
                                .reviewers
                                .iter()
                                .map(|pk| serde_json::json!({ "pubkey": pk, "role": "reviewer" }))
                                .collect();
                            (200, serde_json::json!({ "roles": roles }).to_string())
                        }
                        ("GET", "/api/governance/decisions", _) => {
                            forum.lock().unwrap().answer(&url)
                        }
                        ("POST", _, Some(decision)) => {
                            forum.lock().unwrap().receipt(&decision, &caller, &body)
                        }
                        _ => (404, "{}".to_string()),
                    };
                    let date = forum.lock().unwrap().skew_s.map(|s| {
                        let at = chrono::Utc::now() - chrono::Duration::seconds(s);
                        format!("Date: {}\r\n", at.format("%a, %d %b %Y %H:%M:%S GMT"))
                    });
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        date.unwrap_or_default(),
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        base
    }
}

#[cfg(test)]
mod tests {
    //! The point-of-use confirmation against a fake forum that serves the
    //! decisions API over real HTTP (NIP-98 checked with the forum kit's own
    //! verifier) and the relay over a real websocket
    //! ([`crate::services::acsp::client::test_support::ws_relay_shared`]),
    //! read through the production [`LiveForum`]. Each scenario drives the
    //! function both elevation actors call from `apply_case`
    //! ([`confirm_at_point_of_use`]), after the real claim
    //! ([`claim_for_application`]). Where the old behaviour can be shown, the
    //! test first asserts that the store alone, which is all 122a64c33
    //! consulted before the pull request (`confirm_in_force` reads the same
    //! `permits_application`), would have let the case through.
    use super::*;
    use std::sync::{Arc, Mutex};

    use nostr_sdk::prelude::*;

    use super::test_forum::{serve_api, Forum};
    use crate::actors::case_application::{
        claim_for_application, confirm_at_point_of_use, prepare_drive, recheck_open_pull_request,
        release_unconfirmed_at, unconfirmed_plan, Claimed, PointOfUse, FORUM_RETRY_MAX,
        FORUM_UNCONFIRMED,
    };
    use crate::adapters::sqlite_enrichment_repository::{
        EnrichmentProposal, SqliteEnrichmentRepository,
    };
    use crate::services::acsp::client::test_support::{
        intake as make_intake, journal_request, ws_relay_shared, ForumRelay,
    };
    use crate::services::acsp::client::DecisionIntake;
    use crate::services::acsp::events::KIND_ACTION_RESPONSE;
    use crate::services::signed_decision::{AgentOnlyPolicy, ApproverRoster};

    const NOW: u64 = 2_000_000;

    fn approver() -> Keys {
        Keys::parse("7f3b6c1a2d4e5f60718293a4b5c6d7e8f90112233445566778899aabbccddeef").unwrap()
    }

    fn higher_role() -> Keys {
        Keys::parse("1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f809").unwrap()
    }

    fn roster() -> ApproverRoster {
        ApproverRoster::parse(&format!(
            "{},{}",
            approver().public_key().to_hex(),
            higher_role().public_key().to_hex()
        ))
        .unwrap()
    }

    /// A store, a journal, this server's panel key, and the fake forum
    /// (API and relay), read through a production [`LiveForum`].
    struct World {
        _dir: tempfile::TempDir,
        /// Keeps the port of an API that is not there: bound without listening,
        /// so nobody answers and no other test can take it.
        _silent: Option<tokio::net::TcpSocket>,
        journal: std::path::PathBuf,
        repo: Arc<SqliteEnrichmentRepository>,
        panel: Keys,
        forum: Arc<Mutex<Forum>>,
        relay: Arc<Mutex<ForumRelay>>,
        _relay_down: Arc<std::sync::atomic::AtomicBool>,
        relay_reqs: Arc<Mutex<Vec<serde_json::Value>>>,
        live: LiveForum,
        /// The fake API's origin.
        base: String,
    }

    impl World {
        async fn new() -> Self {
            Self::with(true, true).await
        }

        /// `api`: whether the decisions API is reachable at all (else its
        /// origin is a closed port); `relay_up`: whether the relay accepts
        /// connections.
        async fn with(api: bool, relay_up: bool) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let journal = dir.path().join("acsp-requests");
            std::fs::create_dir_all(&journal).unwrap();
            let repo = Arc::new(
                SqliteEnrichmentRepository::open(&dir.path().join("enrich.sqlite3"))
                    .await
                    .unwrap(),
            );
            let forum = Arc::new(Mutex::new(Forum::default()));
            let (base, silent) = if api {
                (serve_api(forum.clone()).await, None)
            } else {
                let silent = tokio::net::TcpSocket::new_v4().unwrap();
                silent.bind("127.0.0.1:0".parse().unwrap()).unwrap();
                let base = format!("http://{}", silent.local_addr().unwrap());
                (base, Some(silent))
            };
            let relay = Arc::new(Mutex::new(ForumRelay::default()));
            let (url, relay_reqs, relay_down) = ws_relay_shared(relay.clone(), None).await;
            relay_down.store(!relay_up, std::sync::atomic::Ordering::SeqCst);
            let panel = Keys::generate();
            let client = Client::new(Keys::generate());
            client.add_relay(url.as_str()).await.unwrap();
            client.connect().await;
            if relay_up {
                client
                    .wait_for_connection(std::time::Duration::from_secs(5))
                    .await;
            }
            let live = LiveForum::new(
                Some(&base),
                forum_http_client_builder().no_proxy().build().unwrap(),
                panel.secret_key().to_secret_bytes(),
                client,
                ForumHealth::default(),
            );
            Self {
                _dir: dir,
                _silent: silent,
                journal,
                repo,
                panel,
                forum,
                relay,
                _relay_down: relay_down,
                relay_reqs,
                live,
                base,
            }
        }

        /// The same forum reached with another `FORUM_API_URL` value (`None`:
        /// unset) and a fresh health, as a process configured that way.
        fn live_with(&self, api: Option<&str>) -> LiveForum {
            let health = ForumHealth::default();
            if let Err(why) = forum_api_url(api) {
                health.set_permanent_fault(&why);
            }
            LiveForum::new(
                api,
                self.live.http.clone(),
                self.live.secret,
                self.live.relay.clone(),
                health,
            )
        }

        fn intake(&self) -> DecisionIntake {
            make_intake(
                &self.journal,
                &self.panel,
                "vc-elev-",
                Some(self.repo.clone()),
                roster(),
                AgentOnlyPolicy::refused(),
                NOW,
            )
        }

        fn authority(&self) -> DecisionAuthority {
            DecisionAuthority {
                roster: roster(),
                agent_keys: [self.panel.public_key().to_hex()].into_iter().collect(),
                policy: AgentOnlyPolicy::refused(),
                now_s: NOW,
            }
        }

        fn journaled(&self, id: &str) -> Option<NostrEvent> {
            let raw = std::fs::read_to_string(
                self.journal
                    .join(format!("{}.json", id.to_ascii_lowercase())),
            )
            .ok()?;
            serde_json::from_str(&raw).ok()
        }

        /// Open `case_id` as the elevation actor does: a request committing
        /// to the draft, signed and journaled, the case stored and stamped.
        async fn open(&self, case_id: &str, at: u64) -> Event {
            let draft = format!("# draft of {case_id}");
            let content = serde_json::json!({
                "fields": {
                    "term": "Golden example",
                    crate::services::signed_decision::DRAFT_DIGEST_FIELD:
                        crate::services::signed_decision::draft_digest(&draft),
                },
                "reasoning": "three notes agree",
                "context_url": null,
            });
            let request = EventBuilder::new(Kind::Custom(31402), content.to_string())
                .tags([Tag::identifier(case_id)])
                .custom_created_at(Timestamp::from(at))
                .sign_with_keys(&self.panel)
                .unwrap();
            journal_request(&self.journal, &request);
            self.repo
                .open_case(&EnrichmentProposal {
                    case_id: case_id.into(),
                    category: Some("knowledge_enrichment".into()),
                    source_iri: None,
                    proposal_json: serde_json::json!({ "content": draft, "target_path": "pages/g.md" }),
                    status: "pending".into(),
                    created_at: 0,
                    updated_at: 0,
                })
                .await
                .unwrap();
            assert!(self
                .repo
                .stamp_request(case_id, &request.id.to_hex())
                .await
                .unwrap());
            request
        }

        /// The forum takes `e`: its decision row (the API) and its envelope
        /// (the relay, replacing the signer's older one on the case).
        fn publish(&self, e: &Event) {
            self.forum.lock().unwrap().project(e);
            self.relay.lock().unwrap().store(e.clone());
        }

        /// An approved case: the approval published on the forum and
        /// delivered by the subscription.
        async fn approved(&self, case_id: &str, at: u64) -> Event {
            let r = self.open(case_id, at).await;
            let d = decide(&approver(), &r, "approve", at + 10);
            self.publish(&d);
            assert!(self.intake().accept_for_test(&d).await.is_some());
            d
        }

        /// Claim `case_id` as the actors do; it must be claimable.
        async fn claim(&self, case_id: &str) -> EnrichmentProposal {
            match claim_for_application(
                &self.repo,
                case_id,
                &self.authority(),
                |id| self.journaled(id),
                content_of,
            )
            .await
            {
                Claimed::Ready { case, .. } => case,
                other => panic!("{case_id} was not claimable: {other:?}"),
            }
        }

        /// The point-of-use decision for a claimed case.
        async fn confirm(&self, case: &EnrichmentProposal) -> PointOfUse {
            confirm_at_point_of_use(
                &self.repo,
                &case.case_id,
                case,
                &self.live,
                &self.authority(),
                |id| self.journaled(id),
            )
            .await
        }

        /// What the store alone says (all 122a64c33 asked before the pull
        /// request): an approval from a signed decision in force throughout.
        async fn store_alone_permits(&self, case_id: &str) -> bool {
            self.repo
                .outcome_in_force(case_id)
                .await
                .unwrap()
                .is_some_and(|f| f.permits_application())
        }

        async fn status(&self, case_id: &str) -> String {
            self.repo.get(case_id).await.unwrap().unwrap().status
        }

        async fn last_reason(&self, case_id: &str) -> String {
            self.repo
                .transitions_for(case_id)
                .await
                .unwrap()
                .pop()
                .and_then(|t| t.reason)
                .unwrap_or_default()
        }
    }

    fn content_of(p: &EnrichmentProposal) -> Option<String> {
        p.proposal_json
            .get("content")
            .and_then(|v| v.as_str())
            .map(str::to_string)
    }

    fn decide(decider: &Keys, request: &Event, action: &str, at: u64) -> Event {
        EventBuilder::new(
            Kind::Custom(KIND_ACTION_RESPONSE),
            serde_json::json!({"action": action, "reasoning": "Checked against the cited source."})
                .to_string(),
        )
        .tags([
            Tag::identifier(request.tags.identifier().unwrap()),
            Tag::event(request.id),
        ])
        .custom_created_at(Timestamp::from(at))
        .sign_with_keys(decider)
        .unwrap()
    }

    fn supersede(signer: &Keys, case_id: &str, superseded: &Event, action: &str, at: u64) -> Event {
        EventBuilder::new(
            Kind::Custom(KIND_ACTION_RESPONSE),
            serde_json::json!({"action": action, "reasoning": "Withdrawn after a second review."})
                .to_string(),
        )
        .tags([
            Tag::identifier(case_id),
            Tag::parse(["e", &superseded.id.to_hex(), "", "supersedes"]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(at))
        .sign_with_keys(signer)
        .unwrap()
    }

    fn held(p: &PointOfUse) -> &str {
        &held_failure(p).why
    }

    fn held_failure(p: &PointOfUse) -> &ForumFailure {
        match p {
            PointOfUse::Held(f) => f,
            other => panic!("expected the case to be held, got {other:?}"),
        }
    }

    /// The common path, end to end: the forum's API (asked over HTTP with a
    /// NIP-98 token the forum kit's verifier accepts, filtered by case) and
    /// its relay (a `#d` REQ over a websocket) confirm the approval, so the
    /// case proceeds to its pull request.
    #[tokio::test]
    async fn a_confirmed_approval_proceeds_through_the_real_api_and_relay() {
        let w = World::new().await;
        w.approved("vc-elev-ok", 1_000).await;
        let case = w.claim("vc-elev-ok").await;
        assert_eq!(w.confirm(&case).await, PointOfUse::Proceed);
        assert_eq!(w.status("vc-elev-ok").await, "applying");
        let asked = w.forum.lock().unwrap().asked.clone();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(
            asked[0].contains("case_id=vc-elev-ok") && asked[0].contains("limit=200"),
            "{asked:?}"
        );
        let reqs = w.relay_reqs.lock().unwrap().clone();
        assert!(
            reqs.iter()
                .any(|f| f["#d"] == serde_json::json!(["vc-elev-ok"])),
            "{reqs:?}"
        );
    }

    /// A rejection the subscription never delivered (missed at boot, after a
    /// reconnect, beyond the relay's 500, dropped by a lag or lost to a store
    /// error: at the point of use these are one case, a store that lacks
    /// it) is found at confirmation: the store alone would have applied the
    /// case; now the forum's rejection is verified, recorded here, and the
    /// application stops (`superseded`). The relay no longer even holds the
    /// approval (the same signer's rejection replaced it there); the API
    /// keeps the whole chain.
    #[tokio::test]
    async fn a_rejection_the_subscription_never_delivered_stops_the_application() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-missed", 1_000).await;
        let rejection = supersede(&approver(), "vc-elev-missed", &approval, "reject", 1_100);
        w.publish(&rejection);
        assert_eq!(
            w.relay.lock().unwrap().events.len(),
            1,
            "the relay did not replace the approval"
        );
        let case = w.claim("vc-elev-missed").await;
        assert!(
            w.store_alone_permits("vc-elev-missed").await,
            "the store alone would not have applied it"
        );
        assert_eq!(w.confirm(&case).await, PointOfUse::Stopped);
        assert_eq!(w.status("vc-elev-missed").await, "superseded");
        let chain = w.repo.supersessions(Some("vc-elev-missed")).await.unwrap();
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].superseding_event_id, rejection.id.to_hex());

        // The same with a higher role's rejection, which the forum's relay
        // checked and VisionClaw admits only as relayed by the forum.
        let approval = w.approved("vc-elev-missed2", 2_000).await;
        w.publish(&supersede(
            &higher_role(),
            "vc-elev-missed2",
            &approval,
            "reject",
            2_100,
        ));
        let case = w.claim("vc-elev-missed2").await;
        assert!(w.store_alone_permits("vc-elev-missed2").await);
        assert_eq!(w.confirm(&case).await, PointOfUse::Stopped);
        assert_eq!(w.status("vc-elev-missed2").await, "superseded");
    }

    /// The forum cannot answer for one case: that case is held (`failed`
    /// with the reason and a back-off, shown on the lifecycle view), the
    /// other proceeds; nothing is gated. When the forum answers again and the
    /// back-off has run out, the case goes back to `approved` by itself and
    /// is applied.
    #[tokio::test]
    async fn an_unreachable_forum_holds_only_that_case_until_it_answers_again() {
        let w = World::new().await;
        w.approved("vc-elev-a", 1_000).await;
        w.approved("vc-elev-b", 1_000).await;
        w.forum.lock().unwrap().failing.insert("vc-elev-a".into());
        let a = w.claim("vc-elev-a").await;
        let b = w.claim("vc-elev-b").await;
        let why = held(&w.confirm(&a).await).to_string();
        assert!(
            why.contains("could not be read") && why.contains("503"),
            "{why}"
        );
        assert_eq!(w.confirm(&b).await, PointOfUse::Proceed);
        assert_eq!(w.status("vc-elev-a").await, "failed");
        let reason = w.last_reason("vc-elev-a").await;
        assert!(
            reason.starts_with(FORUM_UNCONFIRMED)
                && reason.contains("tried again automatically in 60 s"),
            "{reason}"
        );
        let log = w.repo.transitions_for("vc-elev-a").await.unwrap();
        let plan = unconfirmed_plan(&log, wall_ms()).unwrap();
        assert_eq!(plan.attempts, 1);
        let next = plan.next_at_ms.unwrap();
        // The lifecycle view shows it, with when it is tried again.
        let view = crate::handlers::enrichment_proposals_handler::lifecycle_status_body(&w.repo)
            .await
            .unwrap();
        let entry = view["failed"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["case_id"] == "vc-elev-a")
            .unwrap()
            .clone();
        assert_eq!(entry["forum_unconfirmed"]["attempts"], 1);
        assert_eq!(entry["forum_unconfirmed"]["stuck"], false);
        assert_eq!(entry["retryable"], true);
        // Not before the back-off.
        assert!(
            release_unconfirmed_at(&w.repo, "vc-elev-", next - 1, &w.live)
                .await
                .is_empty()
        );
        assert_eq!(w.status("vc-elev-a").await, "failed");
        // The forum answers again; after the back-off it is asked again and applied.
        w.forum.lock().unwrap().failing.clear();
        assert_eq!(
            release_unconfirmed_at(&w.repo, "vc-elev-", next, &w.live).await,
            vec!["vc-elev-a".to_string()]
        );
        assert_eq!(w.status("vc-elev-a").await, "approved");
        let a = w.claim("vc-elev-a").await;
        assert_eq!(w.confirm(&a).await, PointOfUse::Proceed);
    }

    /// The API's origin unreachable (connection refused) and the relay down
    /// too: the case waits, with the reason; never "no rejections".
    #[tokio::test]
    async fn an_api_that_cannot_be_reached_holds_the_case() {
        let w = World::with(false, false).await;
        w.approved("vc-elev-dark", 1_000).await;
        let case = w.claim("vc-elev-dark").await;
        assert!(w.store_alone_permits("vc-elev-dark").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains("could not be read"), "{why}");
        assert_eq!(w.status("vc-elev-dark").await, "failed");
    }

    /// The relay is down (at boot, or since): the API alone, whose rows all
    /// carry their signed events, confirms the case, and it proceeds, saying
    /// it is confirmed by the API only; that note is what the case records
    /// when its pull request is opened. A row without its signed
    /// event cannot then be checked, so that case waits.
    #[tokio::test]
    async fn with_the_relay_down_the_api_alone_confirms_and_a_row_without_its_event_waits() {
        let w = World::with(true, false).await;
        w.approved("vc-elev-norelay", 1_000).await;
        let case = w.claim("vc-elev-norelay").await;
        let p = w.confirm(&case).await;
        let note = p
            .note()
            .expect("the case was not marked as confirmed by the API only")
            .to_string();
        assert!(
            matches!(p, PointOfUse::ProceedApiOnly(_)) && note.starts_with("confirmed by API only"),
            "{p:?}"
        );
        assert!(w
            .repo
            .mark_elevating_noted(
                "vc-elev-norelay",
                "https://github.com/o/r/pull/3",
                Some(&note)
            )
            .await
            .unwrap());
        assert!(w
            .last_reason("vc-elev-norelay")
            .await
            .starts_with("confirmed by API only"));

        let approval = w.approved("vc-elev-null", 2_000).await;
        w.forum.lock().unwrap().row(&approval).signed_event = None;
        let case = w.claim("vc-elev-null").await;
        let why = held(&w.confirm(&case).await).to_string();
        assert!(
            why.contains("without its signed event") && why.contains("could not be asked"),
            "{why}"
        );
    }

    /// A row written before forum 0731f75e (`signed_event: null`): verified
    /// from the relay when the relay still holds that event; when it does
    /// not (the signer's newer 31403 replaced it), the case is not applied.
    #[tokio::test]
    async fn a_null_signed_event_is_taken_from_the_relay_or_the_case_waits() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-old", 1_000).await;
        w.forum.lock().unwrap().row(&approval).signed_event = None;
        let case = w.claim("vc-elev-old").await;
        assert_eq!(
            w.confirm(&case).await,
            PointOfUse::Proceed,
            "the relay still holds it"
        );

        let approval = w.approved("vc-elev-old2", 2_000).await;
        let link = supersede(&approver(), "vc-elev-old2", &approval, "approve", 2_100);
        w.publish(&link);
        assert!(w.intake().accept_for_test(&link).await.is_none());
        w.forum.lock().unwrap().row(&approval).signed_event = None;
        let case = w.claim("vc-elev-old2").await;
        assert!(w.store_alone_permits("vc-elev-old2").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(
            why.contains("without its signed event") && why.contains("no longer holds it"),
            "{why}"
        );
    }

    /// A forged link (its content changed after signing, so the signature
    /// fails) is not taken: the case is not applied and the forgery is
    /// named; nothing of it is recorded here.
    #[tokio::test]
    async fn a_forged_link_is_refused_and_the_case_waits() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-forged", 1_000).await;
        let link = supersede(&approver(), "vc-elev-forged", &approval, "approve", 1_100);
        w.publish(&link);
        {
            let mut f = w.forum.lock().unwrap();
            let row = f.row(&link);
            let mut ev = row.signed_event.clone().unwrap();
            ev["content"] = serde_json::json!(r#"{"action":"approve","reasoning":"altered"}"#);
            row.signed_event = Some(ev);
        }
        let case = w.claim("vc-elev-forged").await;
        assert!(w.store_alone_permits("vc-elev-forged").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains("does not verify"), "{why}");
        assert!(w
            .repo
            .supersessions(Some("vc-elev-forged"))
            .await
            .unwrap()
            .is_empty());
    }

    /// A link signed by a key that is not on VisionClaw's roster (the forum
    /// admitted it under its own admins and delegations) is not admitted, so
    /// the case is not applied, even though the link is an approval
    /// (a forum admin off the roster can stop a case and cannot cause one to
    /// be applied). The reason says exactly that, it is a verified
    /// disagreement, and the case waits for a person: it is not retried.
    #[tokio::test]
    async fn a_link_signed_off_the_roster_is_refused_and_the_case_waits() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-outsider", 1_000).await;
        let outsider = Keys::generate();
        w.publish(&supersede(
            &outsider,
            "vc-elev-outsider",
            &approval,
            "approve",
            1_100,
        ));
        let case = w.claim("vc-elev-outsider").await;
        assert!(w.store_alone_permits("vc-elev-outsider").await);
        let p = w.confirm(&case).await;
        let f = held_failure(&p);
        assert_eq!(f.class, FailureClass::Disagreement, "{f}");
        assert!(
            f.why.contains(&format!(
                "the forum holds a link signed by {}",
                outsider.public_key().to_hex()
            )) && f.why.contains("which VisionClaw's roster does not include"),
            "{f}"
        );
        let reason = w.last_reason("vc-elev-outsider").await;
        assert!(
            reason.contains("[disagreement]") && reason.contains("a person must look"),
            "{reason}"
        );
        let plan = unconfirmed_plan(
            &w.repo.transitions_for("vc-elev-outsider").await.unwrap(),
            wall_ms(),
        )
        .unwrap();
        assert!(plan.needs_person && plan.next_at_ms.is_none(), "{plan:?}");
        // Never released by the drive, however long it waits.
        assert!(
            release_unconfirmed_at(&w.repo, "vc-elev-", wall_ms() + 7 * 86_400_000, &w.live)
                .await
                .is_empty()
        );
        assert_eq!(w.status("vc-elev-outsider").await, "failed");
    }

    /// The forum's own statement of which decision is in force
    /// (`superseded_by`) disagrees with the chain its signed events make:
    /// not applied, and both views are in the reason.
    #[tokio::test]
    async fn a_stated_outcome_that_disagrees_with_the_verified_one_holds_the_case() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-stated", 1_000).await;
        let reapproval = supersede(&approver(), "vc-elev-stated", &approval, "approve", 1_100);
        w.publish(&reapproval);
        assert!(w.intake().accept_for_test(&reapproval).await.is_none());
        // The forum says the first approval is still in force.
        w.forum.lock().unwrap().row(&approval).superseded_by = None;
        let case = w.claim("vc-elev-stated").await;
        assert!(w.store_alone_permits("vc-elev-stated").await);
        let why = held(&w.confirm(&case).await).to_string();
        let first = decision_id_for_event(&approval.id.to_hex());
        let second = decision_id_for_event(&reapproval.id.to_hex());
        assert!(
            why.contains("the forum states the chain")
                && why.contains(&first)
                && why.contains(&second),
            "{why}"
        );
    }

    /// The relay holds a verified rejection on the case that the API leaves
    /// out: a disagreement, so the case is not applied.
    #[tokio::test]
    async fn a_decision_on_the_relay_that_the_api_omits_holds_the_case() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-omitted", 1_000).await;
        let rejection = supersede(
            &higher_role(),
            "vc-elev-omitted",
            &approval,
            "reject",
            1_100,
        );
        w.relay.lock().unwrap().store(rejection.clone());
        let case = w.claim("vc-elev-omitted").await;
        let why = held(&w.confirm(&case).await).to_string();
        assert!(
            why.contains("does not list") && why.contains(&rejection.id.to_hex()),
            "{why}"
        );
    }

    /// A divergence: an approval recorded through VisionClaw's own
    /// decide route that the forum refused to store. The store alone would
    /// apply it; the forum holds no decision, so it is not applied, and the
    /// reason says the forward failed.
    #[tokio::test]
    async fn a_local_approval_the_forum_never_stored_is_not_applied() {
        let w = World::new().await;
        let r = w.open("vc-elev-local", 1_000).await;
        let d = decide(&approver(), &r, "approve", 1_010);
        assert!(w.intake().accept_for_test(&d).await.is_some());
        w.repo
            .record_forum_forward(
                &d.id.to_hex(),
                "refused: forum rejected: blocked: admin only",
            )
            .await
            .unwrap();
        let case = w.claim("vc-elev-local").await;
        assert!(w.store_alone_permits("vc-elev-local").await);
        let p = w.confirm(&case).await;
        let why = held(&p).to_string();
        assert!(
            why.contains("holds no decision")
                && why.contains("forwarding it to the forum did not succeed"),
            "{why}"
        );
        assert!(why.contains("blocked: admin only"), "{why}");
        // The reason names the roster key whose approval the forum
        // refused, and it is a disagreement for a person, not an outage.
        assert!(
            why.contains(&format!(
                "the forum refused to store the approval {} of roster key {}",
                d.id.to_hex(),
                approver().public_key().to_hex()
            )),
            "{why}"
        );
        assert_eq!(held_failure(&p).class, FailureClass::Disagreement);
    }

    /// The forum's first-order decision is a different approval from the one
    /// recorded here (the local one came through the decide route and the
    /// forum refused it; the forum took another): every link verifies and
    /// the forum's outcome is an approval, but not of the approval recorded
    /// here, so the case is not applied. Only the verdict guards this one:
    /// nothing the forum serves can be recorded against the local chain.
    #[tokio::test]
    async fn a_forum_decision_other_than_the_local_approval_is_not_applied() {
        let w = World::new().await;
        let r = w.open("vc-elev-other", 1_000).await;
        let local = decide(&approver(), &r, "approve", 1_010);
        assert!(w.intake().accept_for_test(&local).await.is_some());
        w.repo
            .record_forum_forward(
                &local.id.to_hex(),
                "refused: forum rejected: blocked: admin only",
            )
            .await
            .unwrap();
        let theirs = decide(&higher_role(), &r, "approve", 1_020);
        w.publish(&theirs);
        let case = w.claim("vc-elev-other").await;
        assert!(w.store_alone_permits("vc-elev-other").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(
            why.contains(&theirs.id.to_hex()) && why.contains(&local.id.to_hex()),
            "{why}"
        );
        assert!(why.contains("did not succeed"), "{why}");
    }

    /// A reinstated approval on the forum (approve, reject, approve) is never
    /// applied automatically, as here.
    #[tokio::test]
    async fn a_reinstated_approval_on_the_forum_is_not_applied() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-back", 1_000).await;
        let reject = supersede(&approver(), "vc-elev-back", &approval, "reject", 1_100);
        let back = supersede(&higher_role(), "vc-elev-back", &reject, "approve", 1_200);
        w.publish(&reject);
        w.publish(&back);
        let case = w.claim("vc-elev-back").await;
        // Recorded here, the chain stops it in the store too.
        assert_eq!(w.confirm(&case).await, PointOfUse::Stopped);
        assert_eq!(w.status("vc-elev-back").await, "superseded");
    }

    /// The merge poll: the pull request is still open and the forum's
    /// verified outcome is no longer an approval. It is not left silent: the
    /// forum's rejection is recorded here with the existing pending-review
    /// mark, and a warning names the case.
    #[tokio::test]
    async fn an_open_pull_request_overturned_on_the_forum_is_marked_pending_review() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-open", 1_000).await;
        let case = w.claim("vc-elev-open").await;
        assert_eq!(w.confirm(&case).await, PointOfUse::Proceed);
        assert!(w
            .repo
            .mark_elevating("vc-elev-open", "https://github.com/o/r/pull/9")
            .await
            .unwrap());
        assert!(
            recheck_open_pull_request(&w.repo, "vc-elev-open", &w.live, &w.authority())
                .await
                .is_none()
        );
        w.publish(&supersede(
            &approver(),
            "vc-elev-open",
            &approval,
            "reject",
            1_100,
        ));
        let warning = recheck_open_pull_request(&w.repo, "vc-elev-open", &w.live, &w.authority())
            .await
            .expect("the overturned approval was left silent");
        assert!(
            warning.contains("still open") && warning.contains("pending-review"),
            "{warning}"
        );
        let chain = w.repo.supersessions(Some("vc-elev-open")).await.unwrap();
        assert!(chain.iter().any(|s| s.pending_review()), "{chain:?}");
        assert_eq!(w.status("vc-elev-open").await, "elevating");
        // Said once: the next poll does not repeat it.
        assert!(
            recheck_open_pull_request(&w.repo, "vc-elev-open", &w.live, &w.authority())
                .await
                .is_none()
        );
    }

    /// Several pages: the read follows the API's paging to the end (a short
    /// page) and finds a rejection that only the second page holds.
    #[tokio::test]
    async fn the_read_follows_the_apis_paging_to_the_end() {
        struct Paged(Vec<ForumDecisionRow>, Mutex<Vec<(u32, u32)>>);
        impl ForumReader for Paged {
            async fn decisions_page(
                &self,
                _: &str,
                offset: u32,
                limit: u32,
            ) -> Result<Vec<ForumDecisionRow>, ForumFailure> {
                self.1.lock().unwrap().push((offset, limit));
                Ok(self
                    .0
                    .iter()
                    .skip(offset as usize)
                    .take(limit as usize)
                    .cloned()
                    .collect())
            }
            async fn case_events(&self, _: &str) -> Result<Vec<NostrEvent>, String> {
                Err("not asked".into())
            }
        }
        let row = |i: usize| ForumDecisionRow {
            decision_id: format!("dec-{i:016x}"),
            case_id: "vc-elev-p".into(),
            outcome: "approve".into(),
            broker_pubkey: None,
            prior_decision_id: None,
            superseded_by: None,
            signed_event: None,
        };
        let forum = Paged((0..450).map(row).collect(), Mutex::new(Vec::new()));
        let view = read_forum_view(&forum, "vc-elev-p").await.unwrap();
        assert_eq!(view.rows.len(), 450);
        assert_eq!(
            *forum.1.lock().unwrap(),
            vec![(0, 200), (200, 200), (400, 200)]
        );
        // A page that fails is never "no more rows".
        struct Failing;
        impl ForumReader for Failing {
            async fn decisions_page(
                &self,
                _: &str,
                offset: u32,
                _: u32,
            ) -> Result<Vec<ForumDecisionRow>, ForumFailure> {
                if offset == 0 {
                    Ok((0..200)
                        .map(|i| ForumDecisionRow {
                            decision_id: format!("dec-{i:016x}"),
                            case_id: "vc-elev-p".into(),
                            outcome: "approve".into(),
                            broker_pubkey: None,
                            prior_decision_id: None,
                            superseded_by: None,
                            signed_event: None,
                        })
                        .collect())
                } else {
                    Err(ForumFailure::unreachable("timed out"))
                }
            }
            async fn case_events(&self, _: &str) -> Result<Vec<NostrEvent>, String> {
                Ok(Vec::new())
            }
        }
        let err = read_forum_view(&Failing, "vc-elev-p").await.unwrap_err();
        assert_eq!(err.class, FailureClass::Unreachable);
        assert!(
            err.why.contains("offset 200") && err.why.contains("timed out"),
            "{err}"
        );
    }

    /// A case that stays unconfirmable: tried again with a growing back-off
    /// (1, 2, 4 … 30 min); after 24 h of tries in a row it is stuck (no
    /// next try) until a person retries, which starts a new run.
    #[test]
    fn an_unconfirmable_case_backs_off_then_is_shown_stuck() {
        use crate::adapters::sqlite_enrichment_repository::CaseTransition;
        let t = |cause: &str, to: &str, reason: Option<&str>, at_ms: i64| CaseTransition {
            case_id: "vc-elev-s".into(),
            from_status: None,
            to_status: to.into(),
            cause: cause.into(),
            reason: reason.map(str::to_string),
            detail: None,
            at_ms,
        };
        let held = format!("{FORUM_UNCONFIRMED} unreachable");
        let auto = format!(
            "retry requested by {}",
            crate::actors::case_application::FORUM_RETRY_BY
        );
        let mut log = vec![t("decision", "approved", None, 0)];
        let mut at = 1_000;
        let mut waits = Vec::new();
        loop {
            log.push(t("claim", "applying", None, at));
            log.push(t("application_failed", "failed", Some(&held), at));
            let plan = unconfirmed_plan(&log, wall_ms()).unwrap();
            match plan.next_at_ms {
                Some(next) => {
                    waits.push((next - at) / 60_000);
                    at = next;
                    log.push(t("retry", "approved", Some(&auto), at));
                }
                None => break,
            }
        }
        assert_eq!(&waits[..6], &[1, 2, 4, 8, 16, 30]);
        assert!(waits[6..].iter().all(|w| *w == 30));
        let plan = unconfirmed_plan(&log, wall_ms()).unwrap();
        assert!(
            plan.last_at_ms - plan.first_at_ms >= 24 * 3_600_000,
            "{plan:?}"
        );
        // A person's retry starts a new run.
        log.push(t(
            "retry",
            "approved",
            Some("retry requested by npub-admin"),
            at + 1,
        ));
        log.push(t("claim", "applying", None, at + 2));
        log.push(t("application_failed", "failed", Some(&held), at + 3));
        let plan = unconfirmed_plan(&log, wall_ms()).unwrap();
        assert_eq!(plan.attempts, 1);
        assert_eq!(plan.next_at_ms, Some(at + 3 + 60_000));
        // Any other failure is not an unconfirmed one.
        log.push(t(
            "application_failed",
            "failed",
            Some("no GitHub token"),
            at + 4,
        ));
        assert!(unconfirmed_plan(&log, wall_ms()).is_none());
    }

    // -----------------------------------------------------------------------
    // The API's trust and the kinds of failure
    // -----------------------------------------------------------------------

    /// `FORUM_API_URL` is `https://`, or `http://` on a loopback host
    /// only; anything else is refused before any request (at 9d2253b59 a
    /// plain-http origin anywhere was asked, and the refusal came, if at all,
    /// at first use as an unreachable forum).
    #[tokio::test]
    async fn a_forum_api_url_must_be_https_or_loopback_http() {
        assert_eq!(
            forum_api_url(Some("https://forum-api.example/")).unwrap(),
            "https://forum-api.example"
        );
        assert!(forum_api_url(Some("http://127.0.0.1:8787")).is_ok());
        assert!(forum_api_url(Some("http://localhost:8787")).is_ok());
        assert!(forum_api_url(Some("http://[::1]:8787")).is_ok());
        for refused in [
            "http://forum-api.example",
            "http://10.0.0.5",
            "ftp://forum-api.example",
            "forum-api.example",
            "",
        ] {
            assert!(
                forum_api_url(Some(refused)).is_err(),
                "{refused} was accepted"
            );
        }
        assert!(forum_api_url(None).unwrap_err().contains("not set"));
        // A process configured with one is never asked, and the case is held
        // as a configuration fault, not as an outage.
        let w = World::new().await;
        w.approved("vc-elev-http", 1_000).await;
        let case = w.claim("vc-elev-http").await;
        let live = w.live_with(Some("http://forum-api.example"));
        let p = confirm_at_point_of_use(
            &w.repo,
            "vc-elev-http",
            &case,
            &live,
            &w.authority(),
            |id| w.journaled(id),
        )
        .await;
        let f = held_failure(&p);
        assert_eq!(f.class, FailureClass::NotConfigured, "{f}");
        assert!(
            f.why
                .contains("plain http is accepted only for a loopback host"),
            "{f}"
        );
        assert!(w.forum.lock().unwrap().asked.is_empty());
    }

    /// Without `FORUM_API_URL` nothing is claimed, so no case moves to
    /// `failed` in a loop or ages into STUCK; the lifecycle view says applying
    /// is disabled and why; once a process starts configured, the case is
    /// applied with no retry per case (at 9d2253b59 each approved case was
    /// claimed, failed "not set", retried about fifty times and STUCK after
    /// 24 hours, and stayed STUCK after the setting was corrected).
    #[tokio::test]
    async fn a_missing_forum_api_url_disables_applying_without_failing_cases() {
        let w = World::new().await;
        w.approved("vc-elev-unset", 1_000).await;
        let unset = w.live_with(None);
        for _ in 0..5 {
            assert!(
                !prepare_drive(&w.repo, "vc-elev-", &unset).await,
                "a drive claimed with no FORUM_API_URL"
            );
        }
        assert_eq!(w.status("vc-elev-unset").await, "approved");
        assert!(w
            .repo
            .transitions_for("vc-elev-unset")
            .await
            .unwrap()
            .iter()
            .all(|t| t.to_status != "failed"));
        let view = crate::handlers::enrichment_proposals_handler::lifecycle_status_body_with(
            &w.repo,
            unset.health().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(view["forum_confirmation"]["applying_enabled"], false);
        assert!(view["forum_confirmation"]["disabled_because"]
            .as_str()
            .unwrap()
            .contains("FORUM_API_URL is not set"));
        assert_eq!(view["forum_confirmation"]["needs_restart"], true);
        // Restarted with the setting: the same case is applied, no retry.
        let configured = w.live_with(Some(&w.base));
        assert!(prepare_drive(&w.repo, "vc-elev-", &configured).await);
        let case = w.claim("vc-elev-unset").await;
        assert_eq!(
            confirm_at_point_of_use(
                &w.repo,
                "vc-elev-unset",
                &case,
                &configured,
                &w.authority(),
                |id| w.journaled(id)
            )
            .await,
            PointOfUse::Proceed
        );
    }

    /// A forum that refuses this server's token (401: the clock is
    /// outside its 60 s window) is a configuration fault: the case that met it
    /// is held once, says the clock is off, never counts towards STUCK; the
    /// drive claims nothing else meanwhile; when the forum accepts the token
    /// again a probe clears the fault and the held case is released by itself.
    #[tokio::test]
    async fn a_forum_that_refuses_the_token_disables_applying_until_it_accepts_again() {
        let w = World::new().await;
        w.approved("vc-elev-skew", 1_000).await;
        w.approved("vc-elev-next", 1_000).await;
        {
            let mut f = w.forum.lock().unwrap();
            f.unauthorised = true;
            f.skew_s = Some(300);
        }
        let case = w.claim("vc-elev-skew").await;
        let p = w.confirm(&case).await;
        let f = held_failure(&p);
        assert_eq!(f.class, FailureClass::NotConfigured, "{f}");
        assert!(
            f.why.contains("401") && f.why.contains("s from the forum's"),
            "{f}"
        );
        let reason = w.last_reason("vc-elev-skew").await;
        assert!(
            reason.contains("[not-configured]") && reason.contains("does not count towards STUCK"),
            "{reason}"
        );
        assert!(w.live.health.disabled().is_some());
        // Nothing else is claimed while it stands, and the held case waits.
        assert!(!prepare_drive(&w.repo, "vc-elev-", &w.live).await);
        assert_eq!(w.status("vc-elev-next").await, "approved");
        assert_eq!(w.status("vc-elev-skew").await, "failed");
        // A day of the same fault never makes it STUCK.
        w.repo
            .backdate_transitions("vc-elev-skew", 25 * 3_600_000)
            .await
            .unwrap();
        let plan = unconfirmed_plan(
            &w.repo.transitions_for("vc-elev-skew").await.unwrap(),
            wall_ms(),
        )
        .unwrap();
        assert!(
            !plan.stuck && plan.class == FailureClass::NotConfigured,
            "{plan:?}"
        );
        // The forum accepts the token again: the next drive's probe clears it.
        {
            let mut f = w.forum.lock().unwrap();
            f.unauthorised = false;
            f.skew_s = None;
        }
        w.live.health.probes_clear_for_test();
        assert!(prepare_drive(&w.repo, "vc-elev-", &w.live).await);
        assert!(w.live.health.disabled().is_none());
        assert_eq!(
            w.status("vc-elev-skew").await,
            "approved",
            "the held case was not released by itself"
        );
    }

    /// A case STUCK after a day of outage is probed (a read only)
    /// every 30 minutes and released when the forum answers, with no retry
    /// per case (at 9d2253b59 a STUCK case stayed failed until a person
    /// retried it).
    #[tokio::test]
    async fn a_stuck_case_is_released_when_the_forum_answers_again() {
        let w = World::new().await;
        w.approved("vc-elev-stuck", 1_000).await;
        w.forum
            .lock()
            .unwrap()
            .failing
            .insert("vc-elev-stuck".into());
        let case = w.claim("vc-elev-stuck").await;
        assert_eq!(
            held_failure(&w.confirm(&case).await).class,
            FailureClass::Unreachable
        );
        // A day later, tried again and still unreachable: STUCK.
        w.repo
            .backdate_transitions("vc-elev-stuck", 25 * 3_600_000)
            .await
            .unwrap();
        assert_eq!(
            release_unconfirmed_at(&w.repo, "vc-elev-", wall_ms(), &w.live).await,
            vec!["vc-elev-stuck".to_string()]
        );
        let case = w.claim("vc-elev-stuck").await;
        w.confirm(&case).await;
        let plan = unconfirmed_plan(
            &w.repo.transitions_for("vc-elev-stuck").await.unwrap(),
            wall_ms(),
        )
        .unwrap();
        assert!(plan.stuck && plan.next_at_ms.is_none(), "{plan:?}");
        assert!(w.last_reason("vc-elev-stuck").await.contains("STUCK"));
        // Still down at the next probe: still stuck.
        let half_hour = FORUM_RETRY_MAX.as_millis() as i64;
        assert!(release_unconfirmed_at(
            &w.repo,
            "vc-elev-",
            wall_ms() + half_hour + 1_000,
            &w.live
        )
        .await
        .is_empty());
        // The forum answers: the next probe releases it.
        w.forum.lock().unwrap().failing.clear();
        assert_eq!(
            release_unconfirmed_at(
                &w.repo,
                "vc-elev-",
                wall_ms() + 2 * half_hour + 2_000,
                &w.live
            )
            .await,
            vec!["vc-elev-stuck".to_string()]
        );
        assert_eq!(w.status("vc-elev-stuck").await, "approved");
    }

    /// An answer that does not verify (a forged link) is possible
    /// tampering: counted, on the lifecycle view, logged at ERROR, retried
    /// every 30 minutes, not as an outage (at 9d2253b59 it was retried after
    /// one minute like an outage and appeared nowhere but a warning).
    #[tokio::test]
    async fn an_answer_that_does_not_verify_is_counted_and_retried_slowly() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-tamper", 1_000).await;
        let link = supersede(&approver(), "vc-elev-tamper", &approval, "approve", 1_100);
        w.publish(&link);
        {
            let mut f = w.forum.lock().unwrap();
            let row = f.row(&link);
            let mut ev = row.signed_event.clone().unwrap();
            ev["content"] = serde_json::json!(r#"{"action":"approve","reasoning":"altered"}"#);
            row.signed_event = Some(ev);
        }
        let case = w.claim("vc-elev-tamper").await;
        let p = w.confirm(&case).await;
        assert_eq!(held_failure(&p).class, FailureClass::InvalidResponse);
        let plan = unconfirmed_plan(
            &w.repo.transitions_for("vc-elev-tamper").await.unwrap(),
            wall_ms(),
        )
        .unwrap();
        assert!(plan.possible_tampering, "{plan:?}");
        assert_eq!(
            plan.next_at_ms,
            Some(plan.last_at_ms + FORUM_RETRY_MAX.as_millis() as i64)
        );
        let view = crate::handlers::enrichment_proposals_handler::lifecycle_status_body_with(
            &w.repo,
            &w.live.health,
        )
        .await
        .unwrap();
        assert_eq!(view["forum_confirmation"]["invalid_responses"], 1);
        assert_eq!(
            view["forum_confirmation"]["last_invalid_response"]["case_id"],
            "vc-elev-tamper"
        );
        let entry = view["failed"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["case_id"] == "vc-elev-tamper")
            .unwrap()
            .clone();
        assert_eq!(entry["forum_unconfirmed"]["class"], "invalid-response");
        assert_eq!(entry["forum_unconfirmed"]["possible_tampering"], true);
        let next = plan.next_at_ms.unwrap();
        assert!(
            release_unconfirmed_at(&w.repo, "vc-elev-", next - 1, &w.live)
                .await
                .is_empty()
        );
        assert_eq!(
            release_unconfirmed_at(&w.repo, "vc-elev-", next, &w.live).await,
            vec!["vc-elev-tamper".to_string()]
        );
    }

    /// A verified disagreement (the forum's first decision is another
    /// approval) is not retried as an outage: it waits for a person.
    #[tokio::test]
    async fn a_verified_disagreement_is_not_retried_and_says_a_person_must_look() {
        let w = World::new().await;
        let r = w.open("vc-elev-disagree", 1_000).await;
        let local = decide(&approver(), &r, "approve", 1_010);
        assert!(w.intake().accept_for_test(&local).await.is_some());
        w.publish(&decide(&higher_role(), &r, "approve", 1_020));
        let case = w.claim("vc-elev-disagree").await;
        let p = w.confirm(&case).await;
        assert_eq!(held_failure(&p).class, FailureClass::Disagreement);
        let plan = unconfirmed_plan(
            &w.repo.transitions_for("vc-elev-disagree").await.unwrap(),
            wall_ms(),
        )
        .unwrap();
        assert!(
            plan.needs_person && plan.next_at_ms.is_none() && !plan.stuck,
            "{plan:?}"
        );
        assert!(
            release_unconfirmed_at(&w.repo, "vc-elev-", wall_ms() + 86_400_000, &w.live)
                .await
                .is_empty()
        );
    }

    /// Anything on the relay for the case that VisionClaw could not
    /// admit (signed off the roster and by no signer of the forum's chain, or
    /// not verifying) is ignored, so nobody can deny a case by publishing
    /// junk under its id (at 9d2253b59 any verifying 31403 with that `d`
    /// blocked it for ever). A roster-signed one the API omits still holds it.
    #[tokio::test]
    async fn junk_on_the_relay_for_the_case_does_not_deny_it() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-junk", 1_000).await;
        let stranger = Keys::generate();
        w.relay.lock().unwrap().store(supersede(
            &stranger,
            "vc-elev-junk",
            &approval,
            "reject",
            1_100,
        ));
        let mut forged = serde_json::from_str::<serde_json::Value>(
            &supersede(
                &Keys::generate(),
                "vc-elev-junk",
                &approval,
                "reject",
                1_101,
            )
            .as_json(),
        )
        .unwrap();
        forged["content"] = serde_json::json!(r#"{"action":"reject","reasoning":"forged"}"#);
        w.relay
            .lock()
            .unwrap()
            .store(Event::from_json(forged.to_string()).unwrap());
        let case = w.claim("vc-elev-junk").await;
        assert_eq!(w.confirm(&case).await, PointOfUse::Proceed);
    }

    /// A chain the store's statement cannot evaluate to its end (more
    /// than 4,096 supersessions) is unknown and never permits (at 9d2253b59
    /// it was evaluated at link 4,096, so a rejection beyond it was ignored).
    #[test]
    fn a_chain_deeper_than_the_bound_is_unknown_and_not_applied() {
        use crate::adapters::sqlite_enrichment_repository::lifecycle::CHAIN_DEPTH_BOUND;
        let mut links = vec![ChainLink {
            event_id: format!("{:064x}", 0),
            target: None,
            action: "approve".into(),
            signed_at_s: 1,
        }];
        for i in 1..=CHAIN_DEPTH_BOUND as usize {
            links.push(ChainLink {
                event_id: format!("{i:064x}"),
                target: Some(format!("{:064x}", i - 1)),
                action: "approve".into(),
                signed_at_s: 1 + i as i64,
            });
        }
        let n = links.len();
        links.push(ChainLink {
            event_id: format!("{n:064x}"),
            target: Some(format!("{:064x}", n - 1)),
            action: "reject".into(),
            signed_at_s: 1 + n as i64,
        });
        let in_force = outcome_in_force_of_chain("vc-elev-deep", &serde_json::json!({}), &links)
            .unwrap()
            .unwrap();
        assert!(in_force.depth >= CHAIN_DEPTH_BOUND, "{}", in_force.depth);
        assert!(
            !in_force.permits_application(),
            "a truncated chain permitted the application"
        );
        let chain = VerifiedChain {
            links,
            supersessions: Vec::new(),
            in_force,
        };
        let f = judge(&chain, &format!("{:064x}", 0), None).unwrap_err();
        assert_eq!(f.class, FailureClass::InvalidResponse, "{f}");
    }

    /// At start-up, the roster keys the forum does not list as able to
    /// decide (not an admin by its public whitelist check, no reviewer role)
    /// are named, and only those, as keys that could not be checked.
    #[tokio::test]
    async fn the_start_up_check_names_roster_keys_the_forum_does_not_list() {
        let w = World::new().await;
        let outsider = Keys::generate();
        {
            let mut f = w.forum.lock().unwrap();
            f.admins.insert(approver().public_key().to_hex());
            f.reviewers.push(higher_role().public_key().to_hex());
        }
        let roster = ApproverRoster::parse(&format!(
            "{},{},{}",
            approver().public_key().to_hex(),
            higher_role().public_key().to_hex(),
            outsider.public_key().to_hex()
        ))
        .unwrap();
        let lines = roster_coverage(
            &w.live.http,
            Some(&w.base),
            Some(&w.base),
            &w.live.secret,
            &roster,
        )
        .await;
        assert_eq!(lines.len(), 1, "{lines:?}");
        // A: a key the public check does not list may
        // be a static admin, so it is "could not be checked", never "not a
        // forum admin" (at 23a0e07b2 it was a warning naming the key as not
        // an admin, on every start).
        assert!(
            lines[0].contains(&outsider.public_key().to_hex())
                && lines[0].contains("could not be checked"),
            "{lines:?}"
        );
        assert!(!lines[0].contains("is not a forum admin"), "{lines:?}");
        // No answer: said, not silently passed.
        let lines = roster_coverage(
            &w.live.http,
            Some("http://127.0.0.1:9"),
            None,
            &w.live.secret,
            &roster,
        )
        .await;
        assert!(
            lines.iter().any(|l| l.contains("no answer from the relay")),
            "{lines:?}"
        );
        assert_eq!(
            relay_http_origin("wss://relay.example/ws").as_deref(),
            Some("https://relay.example")
        );
        assert_eq!(relay_http_origin("ws://relay.example").as_deref(), None);
    }

    /// A-1: a forum that answers "no decisions" for a
    /// case whose approval VisionClaw holds (forward not refused) is its own
    /// class, `not-held`: shown as that, not "a person must look", retried
    /// slowly (a read, every 30 min) and released by itself once the forum
    /// serves the decision. At 23a0e07b2 it was a `disagreement`, parked for
    /// ever until a person retried it.
    #[tokio::test]
    async fn an_empty_answer_is_not_held_and_released_when_the_forum_serves_the_decision() {
        let w = World::new().await;
        let r = w.open("vc-elev-empty", 1_000).await;
        let d = decide(&approver(), &r, "approve", 1_010);
        assert!(w.intake().accept_for_test(&d).await.is_some());
        let case = w.claim("vc-elev-empty").await;
        let f = held_failure(&w.confirm(&case).await).clone();
        assert_eq!(f.class, FailureClass::NotHeld, "{f}");
        assert!(
            f.why.contains("the forum does not hold this decision"),
            "{f}"
        );
        let plan = unconfirmed_plan(
            &w.repo.transitions_for("vc-elev-empty").await.unwrap(),
            wall_ms(),
        )
        .unwrap();
        assert!(
            !plan.needs_person && !plan.stuck && !plan.possible_tampering,
            "{plan:?}"
        );
        let half_hour = FORUM_RETRY_MAX.as_millis() as i64;
        assert_eq!(plan.next_at_ms, Some(plan.last_at_ms + half_hour));
        // Still empty at the next probe: not released.
        assert!(release_unconfirmed_at(
            &w.repo,
            "vc-elev-",
            wall_ms() + half_hour + 1_000,
            &w.live
        )
        .await
        .is_empty());
        assert_eq!(w.status("vc-elev-empty").await, "failed");
        // The forum serves it: released at the next probe, then confirmed.
        w.publish(&d);
        assert_eq!(
            release_unconfirmed_at(
                &w.repo,
                "vc-elev-",
                wall_ms() + 2 * half_hour + 2_000,
                &w.live
            )
            .await,
            vec!["vc-elev-empty".to_string()]
        );
        let case = w.claim("vc-elev-empty").await;
        assert!(matches!(
            w.confirm(&case).await,
            PointOfUse::Proceed | PointOfUse::ProceedApiOnly(_)
        ));
    }

    /// A forum that has not held the decision for a day
    /// asks for a person, though nothing is added to the case's log while it
    /// is only read again; and it says when it is read next.
    #[tokio::test]
    async fn a_decision_not_held_for_a_day_needs_a_person() {
        let w = World::new().await;
        let r = w.open("vc-elev-day", 1_000).await;
        assert!(w
            .intake()
            .accept_for_test(&decide(&approver(), &r, "approve", 1_010))
            .await
            .is_some());
        let case = w.claim("vc-elev-day").await;
        assert_eq!(
            held_failure(&w.confirm(&case).await).class,
            FailureClass::NotHeld
        );
        let mut log = w.repo.transitions_for("vc-elev-day").await.unwrap();
        for (hours, needs_person) in [(23, false), (25, true)] {
            let now = wall_ms();
            log.last_mut().unwrap().at_ms = now - hours * 3_600_000 - 1_000;
            let plan = unconfirmed_plan(&log, now).unwrap();
            assert_eq!(plan.needs_person, needs_person, "{plan:?}");
            let next = plan.next_at_ms.expect("when it is read next");
            assert!(
                next > now && next <= now + FORUM_RETRY_MAX.as_millis() as i64,
                "{plan:?}"
            );
        }
    }

    /// "not held" is only said when the API and the
    /// relay are both empty. A superseding decision served without its first is
    /// an answer that does not verify; a decision the relay holds and the API
    /// does not list is an API behind its relay, held and not called tampering.
    #[tokio::test]
    async fn an_omission_is_not_taken_for_not_held() {
        // Only the superseding rejection.
        let w = World::new().await;
        let r = w.open("vc-elev-part", 1_000).await;
        let d = decide(&approver(), &r, "approve", 1_010);
        assert!(w.intake().accept_for_test(&d).await.is_some());
        let case = w.claim("vc-elev-part").await;
        let s = supersede(&approver(), "vc-elev-part", &d, "reject", 1_020);
        w.forum.lock().unwrap().project(&s);
        let f = held_failure(&w.confirm(&case).await).clone();
        assert_eq!(f.class, FailureClass::InvalidResponse, "{f}");

        // The relay holds the approval; the API serves nothing.
        let w = World::new().await;
        let r = w.open("vc-elev-omit", 1_000).await;
        let d = decide(&approver(), &r, "approve", 1_010);
        assert!(w.intake().accept_for_test(&d).await.is_some());
        let case = w.claim("vc-elev-omit").await;
        w.publish(&d);
        w.forum.lock().unwrap().rows.clear();
        let f = held_failure(&w.confirm(&case).await).clone();
        assert_eq!(f.class, FailureClass::NotYetConsistent, "{f}");
        assert!(f.why.contains("not yet consistent"), "{f}");
        let mut log = w.repo.transitions_for("vc-elev-omit").await.unwrap();
        for (hours, needs_person) in [(0, false), (23, false), (25, true)] {
            let now = wall_ms();
            log.last_mut().unwrap().at_ms = now - hours * 3_600_000 - 1_000;
            let plan = unconfirmed_plan(&log, now).unwrap();
            assert!(!plan.possible_tampering, "{plan:?}");
            assert_eq!(plan.needs_person, needs_person, "{plan:?}");
        }
        let half_hour = FORUM_RETRY_MAX.as_millis() as i64;
        assert!(
            release_unconfirmed_at(&w.repo, "vc-elev-", wall_ms(), &w.live)
                .await
                .is_empty()
        );
        assert_eq!(
            release_unconfirmed_at(&w.repo, "vc-elev-", wall_ms() + half_hour + 1_000, &w.live)
                .await,
            vec!["vc-elev-omit".to_string()]
        );
    }

    /// A: the forum's API clients follow no
    /// redirect. A `302` from the configured origin to plain `http` is
    /// refused as a configuration fault, and the target is never asked; the
    /// receipt endpoint likewise.
    #[tokio::test]
    async fn a_redirect_from_the_forum_api_is_not_followed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let target = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target_url = format!("http://{}/stolen", target.local_addr().unwrap());
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = target.accept().await {
                h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = s
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\n{\"decisions\":[]}")
                    .await;
            }
        });
        let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", origin.local_addr().unwrap());
        let location = target_url.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = origin.accept().await {
                let mut buf = [0u8; 8192];
                let _ = s.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\r\n"
                );
                let _ = s.write_all(reply.as_bytes()).await;
            }
        });
        let w = World::new().await;
        let live = LiveForum::new(
            Some(&base),
            forum_http_client_builder().no_proxy().build().unwrap(),
            w.live.secret,
            w.live.relay.clone(),
            ForumHealth::default(),
        );
        let f = live.decisions_page("vc-elev-x", 0, 1).await.unwrap_err();
        assert_eq!(f.class, FailureClass::NotConfigured, "{f}");
        assert!(f.why.contains("redirects are not followed"), "{f}");
        let f = live
            .post_receipt_stage(&"a".repeat(64), "consumer-received", "x")
            .await
            .unwrap_err();
        assert!(f.why.contains("redirects are not followed"), "{f}");
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "the redirect was followed"
        );
    }

    /// Fails if `text` holds a made-up part of an address. Every address here has the port of
    /// a stand-in on this machine.
    #[track_caller]
    fn without_address(text: &str) {
        if let Some(at) = text.find("made-up") {
            let start = text.floor_char_boundary(at.saturating_sub(200));
            panic!("a part of an address is there: {}", &text[start..at + 7]);
        }
    }

    /// Every file of the store, as it is on the disk.
    fn stored(w: &World) -> String {
        let mut all = Vec::new();
        for file in std::fs::read_dir(w._dir.path()).unwrap().flatten() {
            if file.file_type().unwrap().is_file() {
                all.extend(std::fs::read(file.path()).unwrap());
            }
        }
        String::from_utf8_lossy(&all).into_owned()
    }

    /// A forum that gives every caller one answer. Returns its port.
    async fn one_answer(status: &str, headers: &str, body: &str) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer = format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let answer = answer.clone();
                tokio::spawn(async move {
                    let (mut request, mut part) = (Vec::new(), [0u8; 8192]);
                    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                        match s.read(&mut part).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => request.extend_from_slice(&part[..n]),
                        }
                    }
                    let _ = s.write_all(answer.as_bytes()).await;
                    let _ = s.shutdown().await;
                    // Until the caller closes, or it could lose the answer.
                    while matches!(s.read(&mut part).await, Ok(n) if n > 0) {}
                });
            }
        });
        port
    }

    /// The reason of a case the forum did not confirm is stored, given out by both routes and
    /// kept in backups. It says what went wrong, with the scheme, the host and the port only.
    #[tokio::test]
    async fn no_reason_holds_more_of_the_forums_address_than_its_origin() {
        const REPEATED: &str =
            "http://made-up-user:made-up-pass@127.0.0.1:1/made-up/?key=made-up-key";
        // Bound without listening: nobody answers, and no other test can take the port.
        let silent = tokio::net::TcpSocket::new_v4().unwrap();
        silent.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let nobody = silent.local_addr().unwrap().port();
        let refusal = format!(r#"{{"error":"the token is not for {REPEATED}"}}"#);
        let elsewhere = "Location: https://else.example/made-up?key=made-up-key\r\n";
        let with_user = "Location: https://made-up-user:made-up-pass@else.example/\r\n";
        let answers = [
            (nobody, "GET {}: error sending request", "unreachable"),
            (
                one_answer("401 Unauthorized", "", &refusal).await,
                "GET {} answered 401",
                "not-configured",
            ),
            (
                one_answer("404 Not Found", "", &refusal).await,
                "no decisions API at FORUM_API_URL",
                "not-configured",
            ),
            (
                one_answer("503 Service Unavailable", "", &refusal).await,
                "GET {} answered 503",
                "unreachable",
            ),
            (
                one_answer("302 Found", elsewhere, "").await,
                "a redirect to https://else.example;",
                "not-configured",
            ),
            (
                one_answer("302 Found", with_user, "").await,
                "a redirect to https://else.example;",
                "not-configured",
            ),
            (
                one_answer("302 Found", "Location: /made-up?key=made-up-key\r\n", "").await,
                "a redirect to {};",
                "not-configured",
            ),
            (
                one_answer("200 OK", "", "<html>").await,
                "GET {}: the answer is not",
                "invalid-response",
            ),
            (
                one_answer("200 OK", "", &format!(r#"{{"decisions":"{REPEATED}"}}"#)).await,
                "GET {}: the answer is not",
                "invalid-response",
            ),
        ];
        let w = World::new().await;
        // Every place is looked at before the test fails, so that it names them all.
        let mut wrong = std::collections::BTreeMap::new();
        let mut look = |place: &'static str, text: &str, expected: &str| {
            if text.contains("made-up") || !text.contains(expected) {
                let start = text.find("made-up").unwrap_or(0).saturating_sub(120);
                let part = text.get(start..).unwrap_or(text);
                wrong
                    .entry(place)
                    .or_insert(part.chars().take(200).collect::<String>());
            }
        };
        for (n, (port, expected, class)) in answers.into_iter().enumerate() {
            let origin = format!("http://127.0.0.1:{port}");
            let expected = expected.replace("{}", &origin);
            for (m, (host, rest)) in [
                ("127.0.0.1", "/made-up-path?key=made-up-key"),
                ("127.1", "/made-up-path/"),
                ("127.1", "/"),
            ]
            .into_iter()
            .enumerate()
            {
                let given = format!("http://made-up-user:made-up-pass@{host}:{port}{rest}");
                let live = w.live_with(Some(&given));
                let id = format!("vc-elev-case-{n}-{m}");
                w.approved(&id, 1_000).await;
                let case = w.claim(&id).await;
                let p = confirm_at_point_of_use(&w.repo, &id, &case, &live, &w.authority(), |id| {
                    w.journaled(id)
                })
                .await;
                let f = held_failure(&p);
                assert_eq!(f.class.as_str(), class, "{f}");
                look("the failure", &f.why, &expected);
                look("the case's reason", &w.last_reason(&id).await, &expected);
                let lifecycle =
                    crate::handlers::enrichment_proposals_handler::lifecycle_status_body_with(
                        &w.repo,
                        &live.health,
                    )
                    .await
                    .unwrap();
                let state = &lifecycle["forum_confirmation"];
                let told = match class {
                    "not-configured" => state["disabled_because"].as_str(),
                    "invalid-response" => state["last_invalid_response"]["why"].as_str(),
                    _ => Some(expected.as_str()),
                };
                look("the state of the forum check", told.unwrap(), &expected);
                look("the lifecycle route", &lifecycle.to_string(), &expected);
                let history =
                    crate::handlers::enrichment_proposals_handler::case_history_body(&w.repo, &id)
                        .await
                        .unwrap()
                        .to_string();
                look("the history route", &history, &expected);
                let f = live
                    .post_receipt_stage(&"a".repeat(64), "applied", "x")
                    .await
                    .unwrap_err();
                look("a receipt", &f.why, "");
            }
        }
        look("the database", &stored(&w), "GET http://127.0.0.1:");
        drop(silent);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The forum's answer can repeat this server's address without its host, or escaped. Its
    /// words are left out of the reason then, and stay otherwise.
    #[tokio::test]
    async fn an_answer_that_repeats_a_part_of_the_forums_address_is_left_out() {
        const LEFT_OUT: &str = WORDS_LEFT_OUT;
        let path = "Cannot GET /made-up-path/api/governance/decisions";
        let escaped = r#"{"error":"not at https:\/\/made-up-user:made-up-pass@else.example\/"}"#;
        let encoded = "see /login?next=https%3A%2F%2Fmade-up-user%3Amade-up-pass%40else.example";
        let shape = r#"{"decisions":"no route /made-up-path/api"}"#;
        // The 200 characters shown end in the path.
        let at_200 = format!("{} /made-up-path/api", "x".repeat(190));
        // Byte 4096 is in the path, and the address before it takes few characters when shown.
        let long = format!("https://else.example/{} ", "x".repeat(4070 - 22));
        let at_4096 = format!("{long}no route for GET /made-up-path/api");
        assert!(
            at_4096[..4096].ends_with("/made-up-"),
            "{}",
            &at_4096[4060..4096]
        );
        let w = World::new().await;
        for (n, (status, body, expected)) in [
            ("404 Not Found", path, LEFT_OUT),
            ("503 Service Unavailable", escaped, LEFT_OUT),
            ("401 Unauthorized", encoded, LEFT_OUT),
            ("200 OK", shape, LEFT_OUT),
            ("503 Service Unavailable", &at_200, LEFT_OUT),
            ("503 Service Unavailable", &at_4096, LEFT_OUT),
            (
                "401 Unauthorized",
                r#"{"error":"token expired"}"#,
                r#"{"error":"token expired"}"#,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let port = one_answer(status, "", body).await;
            let given = format!("http://made-up-user:made-up-pass@127.0.0.1:{port}/made-up-path");
            let live = w.live_with(Some(&given));
            let id = format!("vc-elev-words-{n}");
            w.approved(&id, 1_000).await;
            let case = w.claim(&id).await;
            confirm_at_point_of_use(&w.repo, &id, &case, &live, &w.authority(), |id| {
                w.journaled(id)
            })
            .await;
            let reason = w.last_reason(&id).await;
            assert!(!reason.contains("made-up"), "{n}: {reason}");
            assert!(reason.contains(expected), "{n}: {reason}");
        }
    }

    /// The answer to a receipt too; what the code reads in it still counts.
    #[tokio::test]
    async fn an_answer_to_a_receipt_that_repeats_the_address_is_left_out() {
        let w = World::new().await;
        for (status, body, expected) in [
            (
                "404 Not Found",
                "Cannot POST /made-up-path/api",
                WORDS_LEFT_OUT,
            ),
            ("403 Forbidden", "not for /made-up-path", WORDS_LEFT_OUT),
            ("200 OK", "/made-up-path", WORDS_LEFT_OUT),
            ("409 Conflict", "in review", "in review"),
        ] {
            let port = one_answer(status, "", body).await;
            let live = w.live_with(Some(&format!("http://127.0.0.1:{port}/made-up-path")));
            let f = live
                .post_receipt_stage(&"a".repeat(64), "applied", "x")
                .await
                .unwrap_err();
            assert!(!f.why.contains("made-up"), "{f}");
            assert!(f.why.contains(expected), "{f}");
        }
        let body = r#"{"error":"stage would regress or repeat","at":"/made-up-path/api"}"#;
        let port = one_answer("409 Conflict", "", body).await;
        let live = w.live_with(Some(&format!("http://127.0.0.1:{port}/made-up-path")));
        let answer = live
            .post_receipt_stage(&"a".repeat(64), "applied", "x")
            .await;
        assert!(
            matches!(&answer, Ok(ReceiptAnswer::NotAdvanced(said)) if said == WORDS_LEFT_OUT),
            "{answer:?}"
        );
    }

    /// A relay that repeats its path without its host: in the stored reason of a case that it
    /// could not be asked about, and in the answer to a forward, which is stored as well.
    #[tokio::test]
    async fn the_relays_words_are_left_out_when_they_repeat_its_path() {
        use futures::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message as Ws;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                    while let Some(Ok(frame)) = ws.next().await {
                        let Ws::Text(text) = frame else { continue };
                        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
                        let why = "blocked: not at /made-up-path";
                        let answer = match v[0].as_str() {
                            Some("REQ") => serde_json::json!(["CLOSED", v[1], why]),
                            Some("EVENT") => serde_json::json!(["OK", v[1]["id"], false, why]),
                            _ => continue,
                        };
                        ws.send(Ws::Text(answer.to_string())).await.unwrap();
                    }
                });
            }
        });
        let given = format!("ws://127.0.0.1:{port}/made-up-path");
        let w = World::new().await;
        let client =
            crate::services::acsp::client::test_support::client(&w.panel, &given, &w.journal).await;
        let decision = w.approved("vc-elev-forward", 1_000).await;
        let event: NostrEvent = serde_json::from_str(&decision.as_json()).unwrap();
        let mut refused = String::new();
        for _ in 0..50 {
            refused = client.publish_signed(&event).await.unwrap_err();
            if refused.contains("blocked") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let left = format!("blocked: {WORDS_LEFT_OUT}");
        assert_eq!(refused, format!("forum rejected: {left}"));

        let relay = Client::new(Keys::generate());
        relay.add_relay(given.as_str()).await.unwrap();
        relay.connect().await;
        relay
            .wait_for_connection(std::time::Duration::from_secs(2))
            .await;
        let live = LiveForum::new(
            Some(&w.base),
            w.live.http.clone(),
            w.live.secret,
            relay,
            ForumHealth::default(),
        );
        let id = "vc-elev-relay-path";
        w.approved(id, 1_000).await;
        w.forum.lock().unwrap().rows.retain(|row| row.case_id != id);
        let case = w.claim(id).await;
        confirm_at_point_of_use(&w.repo, id, &case, &live, &w.authority(), |id| {
            w.journaled(id)
        })
        .await;
        let reason = w.last_reason(id).await;
        assert!(
            reason.contains(&format!("the relay closed the read: {left}")),
            "{reason}"
        );
        without_address(&stored(&w));
    }

    /// Refused at start-up, the setting is named and not repeated.
    #[tokio::test]
    async fn a_refused_forum_address_is_not_repeated() {
        let w = World::new().await;
        for (given, expected) in [
            (
                "http://made-up-user:made-up-pass@forum.example/made-up?key=made-up",
                "FORUM_API_URL 'http://forum.example' is refused: plain http",
            ),
            (
                "ftp://made-up-user:made-up-pass@forum.example/",
                "FORUM_API_URL 'ftp://forum.example' is refused: its scheme",
            ),
            (
                "made-up-user:made-up-pass@forum.example",
                "FORUM_API_URL '(an address that cannot be read)' is refused: its scheme",
            ),
            (
                "forum.example/made-up",
                "FORUM_API_URL '(an address that cannot be read)' is refused: not a URL",
            ),
            (
                "https://made-up-user:made-up-pass@",
                "FORUM_API_URL '(an address that cannot be read)' is refused: not a URL",
            ),
        ] {
            let live = w.live_with(Some(given));
            let view = crate::handlers::enrichment_proposals_handler::lifecycle_status_body_with(
                &w.repo,
                &live.health,
            )
            .await
            .unwrap();
            let told = view["forum_confirmation"]["disabled_because"]
                .as_str()
                .unwrap();
            assert!(told.starts_with(expected), "{told}");
            without_address(&view.to_string());
        }
    }

    /// The relay's part: one that is down, and one that repeats its address as it closes a read
    /// or refuses an event.
    #[tokio::test]
    async fn no_reason_holds_more_of_the_relays_address_than_its_origin() {
        use futures::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message as Ws;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let given =
            format!("ws://made-up-user:made-up-pass@127.0.0.1:{port}/made-up?key=made-up-key");
        let origin = format!("ws://127.0.0.1:{port}");
        let repeated = given.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let repeated = repeated.clone();
                tokio::spawn(async move {
                    let mut ws = tokio_tungstenite::accept_async(stream).await.unwrap();
                    while let Some(Ok(frame)) = ws.next().await {
                        let Ws::Text(text) = frame else { continue };
                        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
                        let why = format!("blocked: not at {repeated}");
                        let answer = match v[0].as_str() {
                            Some("REQ") => serde_json::json!(["CLOSED", v[1], why]),
                            Some("EVENT") => serde_json::json!(["OK", v[1]["id"], false, why]),
                            _ => continue,
                        };
                        ws.send(Ws::Text(answer.to_string())).await.unwrap();
                    }
                });
            }
        });
        let w = World::new().await;
        let client =
            crate::services::acsp::client::test_support::client(&w.panel, &given, &w.journal).await;
        let decision = w.approved("vc-elev-forward", 1_000).await;
        let event: NostrEvent = serde_json::from_str(&decision.as_json()).unwrap();
        let mut refused = String::new();
        for _ in 0..50 {
            refused = client.publish_signed(&event).await.unwrap_err();
            if refused.contains("blocked") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(refused, format!("forum rejected: blocked: not at {origin}"));

        // Bound without listening: nobody answers, and no other test can take the port.
        let silent = tokio::net::TcpSocket::new_v4().unwrap();
        silent.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let nobody = silent.local_addr().unwrap().port();
        let down = given.replace(&port.to_string(), &nobody.to_string());
        let unready = down.clone();
        for (n, (url, expected)) in [
            (
                given.as_str(),
                format!("the relay closed the read: blocked: not at {origin}"),
            ),
            // Never connected to: the library refuses the read.
            (
                unready.as_str(),
                format!("no relay took the read: ws://127.0.0.1:{nobody}: "),
            ),
            // Down: after so few attempts the library still takes the read and waits.
            (
                down.as_str(),
                "the relay sent no end of stored events within 10 s".to_owned(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let relay = Client::new(Keys::generate());
            relay.add_relay(url).await.unwrap();
            if n != 1 {
                relay.connect().await;
                relay
                    .wait_for_connection(std::time::Duration::from_secs(2))
                    .await;
            }
            let live = LiveForum::new(
                Some(&w.base),
                w.live.http.clone(),
                w.live.secret,
                relay,
                ForumHealth::default(),
            );
            let id = format!("vc-elev-relay-{n}");
            w.approved(&id, 1_000).await;
            let case = w.claim(&id).await;
            let p = confirm_at_point_of_use(&w.repo, &id, &case, &live, &w.authority(), |id| {
                w.journaled(id)
            })
            .await;
            let PointOfUse::ProceedApiOnly(note) = &p else {
                panic!("{p:?}");
            };
            assert!(note.contains(&expected), "{n}: {note}");
            without_address(note);
            // By the next read the library has counted enough attempts to refuse it.
            if n == 2 {
                continue;
            }
            // The forum holds no decision, and the relay cannot be asked: the case is held.
            let id = format!("vc-elev-relay-held-{n}");
            w.approved(&id, 1_000).await;
            w.forum.lock().unwrap().rows.retain(|row| row.case_id != id);
            let case = w.claim(&id).await;
            let p = confirm_at_point_of_use(&w.repo, &id, &case, &live, &w.authority(), |id| {
                w.journaled(id)
            })
            .await;
            assert!(held(&p).contains(&expected), "{}", held(&p));
            let reason = w.last_reason(&id).await;
            assert!(reason.contains(&expected), "{reason}");
        }
        drop(silent);
        without_address(&stored(&w));
    }

    /// What is read from a stored reason is its prefix and class, never its text. A case held
    /// before the address left the reasons keeps its place: nothing is written until it is due,
    /// and the next try counts on from the ones before.
    #[tokio::test]
    async fn a_case_held_with_the_old_text_does_not_look_new() {
        let w = World::new().await;
        let old = "http://made-up-user:made-up-pass@127.0.0.1:1/api/governance/decisions?limit=200";
        for class in [
            "unreachable",
            "not-configured",
            "disagreement",
            "not-held",
            "invalid-response",
            "not-yet-consistent",
        ] {
            let mut plans = Vec::new();
            for (n, address) in [old.to_owned(), origin(old)].iter().enumerate() {
                let id = format!("vc-elev-{class}-{n}");
                w.approved(&id, 1_000).await;
                w.claim(&id).await;
                let reason = format!("{FORUM_UNCONFIRMED} [{class}] GET {address} answered 503");
                crate::actors::case_application::fail(&w.repo, &id, &reason).await;
                let log = w.repo.transitions_for(&id).await.unwrap();
                let mut plan = unconfirmed_plan(&log, wall_ms()).unwrap();
                let last = plan.last_at_ms;
                plan.next_at_ms = plan.next_at_ms.map(|next| next - last);
                (plan.first_at_ms, plan.last_at_ms) = (plan.first_at_ms - last, 0);
                plans.push(plan);
            }
            assert_eq!(plans[0], plans[1], "{class}");
        }
        w.forum.lock().unwrap().down = true;
        let id = "vc-elev-unreachable-0";
        let before = w.repo.transitions_for(id).await.unwrap();
        let first = unconfirmed_plan(&before, wall_ms()).unwrap();
        let next = first.next_at_ms.unwrap();
        release_unconfirmed_at(&w.repo, id, next - 1, &w.live).await;
        let log = w.repo.transitions_for(id).await.unwrap();
        assert_eq!(
            log.len(),
            before.len(),
            "it was written again before it was due"
        );
        assert!(log.last().unwrap().reason.as_deref().unwrap().contains(old));
        assert_eq!(
            release_unconfirmed_at(&w.repo, id, next, &w.live).await,
            [id]
        );
        let case = w.claim(id).await;
        held(&w.confirm(&case).await);
        let log = w.repo.transitions_for(id).await.unwrap();
        let plan = unconfirmed_plan(&log, wall_ms()).unwrap();
        assert_eq!((plan.attempts, plan.first_at_ms), (2, first.first_at_ms));
        // The new entry is clean, and the old one is as it was.
        without_address(log.last().unwrap().reason.as_deref().unwrap());
        assert_eq!(log[before.len() - 1].reason, before.last().unwrap().reason);
    }

    /// What the forum answered to a decision was stored in full, and goes into a new reason.
    #[test]
    fn an_old_answer_to_a_forward_is_cut_when_it_is_quoted() {
        let old =
            "refused: forum rejected: blocked: not at wss://relay.example/made-up?key=made-up";
        let note = forward_note(Some(old));
        assert!(note.contains("not at wss://relay.example"), "{note}");
        without_address(&note);
        let old = "refused: forum rejected: blocked: not at /made-up-path";
        let relay = ["wss://relay.example/made-up-path".to_owned()];
        let note = forward_note_without(&relay, Some(old));
        assert!(note.contains(WORDS_LEFT_OUT), "{note}");
        without_address(&note);
    }
}
