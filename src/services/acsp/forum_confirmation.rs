//! Confirmation with the forum at the point of use (after independent
//! review 12, 2026-12-21).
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
//! What this cannot protect against is stated in ADR-2233 (note of
//! 2026-12-21, point-of-use confirmation): a forum that withholds a rejection
//! it holds cannot be detected by any reader of that forum.

use std::collections::{HashMap, HashSet};

use log::warn;
use nostr_bbs_core::event::NostrEvent;
use serde::Deserialize;

use crate::adapters::sqlite_enrichment_repository::lifecycle::{outcome_in_force_of_chain, ChainLink, OutcomeInForce};
use crate::adapters::sqlite_enrichment_repository::{status_for_outcome, StoredDecision, StoredSupersession, SupersessionEffect};
use crate::handlers::enrichment_proposals_handler::{admit_supersession, DecisionAuthority};
use crate::services::signed_decision::{supersedes_target, DecisionChannel};

/// The environment variable naming the forum's API origin (the auth worker
/// that serves `/api/governance/decisions`), e.g. `https://forum-api.example`.
/// Without it no case can be confirmed, so none is applied.
pub const FORUM_API_URL_ENV: &str = "FORUM_API_URL";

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
    async fn decisions_page(&self, case_id: &str, offset: u32, limit: u32) -> Result<Vec<ForumDecisionRow>, String>;
    /// Every kind-31403 the relay still stores for `case_id` (`#d`).
    async fn case_events(&self, case_id: &str) -> Result<Vec<NostrEvent>, String>;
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
pub(crate) async fn read_forum_view(forum: &impl ForumReader, case_id: &str) -> Result<ForumView, String> {
    let mut rows: Vec<ForumDecisionRow> = Vec::new();
    let mut seen = HashSet::new();
    let mut offset = 0u32;
    let mut complete = false;
    for _ in 0..DECISIONS_MAX_PAGES {
        let page = forum
            .decisions_page(case_id, offset, DECISIONS_PAGE_LIMIT)
            .await
            .map_err(|e| format!("the forum's decisions API could not be read (offset {offset}): {e}"))?;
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
        return Err(format!(
            "the forum's decisions API served more than {} pages of {DECISIONS_PAGE_LIMIT} rows for case {case_id}; not read to the end",
            DECISIONS_MAX_PAGES
        ));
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
) -> Result<VerifiedChain, String> {
    let relay_events: &[NostrEvent] = view.relay.as_deref().unwrap_or(&[]);
    // 1. Every row, with its signed event, read and bound to the row.
    let mut events: Vec<NostrEvent> = Vec::new();
    let mut by_decision: HashMap<String, &ForumDecisionRow> = HashMap::new();
    for row in &view.rows {
        if row.case_id != case_id {
            return Err(format!(
                "the forum served decision {} of case {} when asked for case {case_id}",
                row.decision_id, row.case_id
            ));
        }
        let event: NostrEvent = match &row.signed_event {
            Some(v) if !v.is_null() => serde_json::from_value(v.clone())
                .map_err(|e| format!("the forum's signed event of decision {} is unreadable: {e}", row.decision_id))?,
            _ => {
                let found = relay_events
                    .iter()
                    .find(|e| decision_id_for_event(&e.id).eq_ignore_ascii_case(&row.decision_id))
                    .cloned();
                match (found, &view.relay) {
                    (Some(e), _) => e,
                    (None, Ok(_)) => {
                        return Err(format!(
                            "the forum serves decision {} without its signed event (a row written before forum \
                             commit 0731f75e) and the relay no longer holds it, so it cannot be verified",
                            row.decision_id
                        ))
                    }
                    (None, Err(why)) => {
                        return Err(format!(
                            "the forum serves decision {} without its signed event (a row written before forum \
                             commit 0731f75e) and the relay could not be asked for it ({why}), so it cannot be verified",
                            row.decision_id
                        ))
                    }
                }
            }
        };
        if !decision_id_for_event(&event.id).eq_ignore_ascii_case(&row.decision_id) {
            return Err(format!(
                "the forum's decision {} carries signed event {}, whose decision id is {}",
                row.decision_id,
                event.id,
                decision_id_for_event(&event.id)
            ));
        }
        nostr_bbs_core::event::verify_event_strict(&event)
            .map_err(|e| format!("the forum's decision {} carries a signed event that does not verify: {e}", row.decision_id))?;
        if let Some(pk) = &row.broker_pubkey {
            if !pk.eq_ignore_ascii_case(&event.pubkey) {
                return Err(format!(
                    "the forum's decision {} names signer {pk}, but its signed event is signed by {}",
                    row.decision_id, event.pubkey
                ));
            }
        }
        let action = signed_action(&event).unwrap_or_default();
        if status_for_outcome(&row.outcome) != status_for_outcome(&action) {
            return Err(format!(
                "the forum records decision {} as '{}', but its signed event says '{action}'",
                row.decision_id, row.outcome
            ));
        }
        by_decision.insert(row.decision_id.to_ascii_lowercase(), row);
        events.push(event);
    }
    // 2. Exactly one first-order decision; at most one successor of each.
    let roots: Vec<&NostrEvent> = events.iter().filter(|e| supersedes_target(&e.tags).is_none()).collect();
    let root = match roots.as_slice() {
        [] => return Err(format!("the forum holds no decision on case {case_id}")),
        [one] => *one,
        many => {
            return Err(format!(
                "the forum holds {} first-order decisions on case {case_id} ({}); a case reopened on the forum \
                 is not applied here",
                many.len(),
                many.iter().map(|e| e.id.as_str()).collect::<Vec<_>>().join(", ")
            ))
        }
    };
    let mut successor: HashMap<String, &NostrEvent> = HashMap::new();
    for e in events.iter().filter(|e| supersedes_target(&e.tags).is_some()) {
        let target = supersedes_target(&e.tags).unwrap_or_default().to_ascii_lowercase();
        if let Some(other) = successor.insert(target.clone(), e) {
            return Err(format!(
                "the forum serves two successors of decision {target} on case {case_id} ({} and {})",
                other.id, e.id
            ));
        }
    }
    // 3. The first-order decision admitted; each supersession admitted
    // against the links before it, walking from the decision.
    let admitted = admit_root(root)?;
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
        let v = admit_supersession(
            case_id,
            next,
            Some(stored),
            std::slice::from_ref(&root_row),
            &chain,
            authority,
            DecisionChannel::ForumRelay,
        )
        .map_err(|r| format!("the forum's supersession {} is not admissible here: {} {}", next.id, r.code, r.error))?;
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
        return Err(format!(
            "the forum serves decision(s) {} on case {case_id} that are not on the chain from {}: a link the \
             forum did not serve is missing",
            off.join(", "),
            root.id
        ));
    }
    // 4. The forum's own statement of the chain (`superseded_by`) must be
    // the verified chain.
    let mut stated = Vec::new();
    let mut at = decision_id_for_event(&root.id);
    loop {
        let Some(row) = by_decision.get(&at) else {
            return Err(format!(
                "the forum names decision {at} on case {case_id} as a link of its chain but did not serve it"
            ));
        };
        stated.push(at.clone());
        match &row.superseded_by {
            Some(next) if stated.len() <= by_decision.len() => at = next.to_ascii_lowercase(),
            Some(_) => return Err(format!("the forum's superseded_by marks on case {case_id} form a loop")),
            None => break,
        }
    }
    let verified: Vec<String> = links.iter().map(|l| decision_id_for_event(&l.event_id)).collect();
    if stated != verified {
        return Err(format!(
            "the forum states the chain {} with {} in force; the verified links give {} with {} in force",
            stated.join(" -> "),
            stated.last().cloned().unwrap_or_default(),
            verified.join(" -> "),
            verified.last().cloned().unwrap_or_default()
        ));
    }
    // 5. Nothing on the relay for this case that the API leaves out.
    for e in relay_events {
        let decision = decision_id_for_event(&e.id);
        if e.kind == crate::services::acsp::events::KIND_ACTION_RESPONSE as u64
            && nostr_bbs_core::governance::extract_d_tag(&e.tags) == Some(case_id)
            && !by_decision.contains_key(&decision)
            && nostr_bbs_core::event::verify_event_strict(e).is_ok()
        {
            return Err(format!(
                "the relay holds decision {} on case {case_id} (signed by {}) that the forum's decisions API does not list",
                e.id, e.pubkey
            ));
        }
    }
    // 6. The outcome in force, by THE statement over the verified links.
    let in_force = outcome_in_force_of_chain(case_id, &links)
        .map_err(|e| format!("the forum's chain could not be evaluated: {e}"))?
        .ok_or_else(|| format!("the forum's chain on case {case_id} has no first-order decision"))?;
    Ok(VerifiedChain { links, supersessions, in_force })
}

/// Whether the verified forum chain lets VisionClaw apply its local
/// approval `local_root` now: the forum's first-order decision IS that
/// approval, and the outcome in force VisionClaw computed is an approval
/// with every link approval-class ([`OutcomeInForce::permits_application`]).
/// `forward` is what forwarding the local approval to the forum did, if
/// recorded, so an approval the forum never stored says why.
pub(crate) fn judge(chain: &VerifiedChain, local_root: &str, forward: Option<&str>) -> Result<(), String> {
    let root = &chain.links[0].event_id;
    if !root.eq_ignore_ascii_case(local_root) {
        return Err(format!(
            "the forum's decision on this case is {root}, not the approval {local_root} recorded here{}",
            forward_note(forward)
        ));
    }
    let f = &chain.in_force;
    if f.permits_application() {
        return Ok(());
    }
    if f.is_approval() {
        Err(format!(
            "on the forum the approval was superseded and brought back into force ({} after {} supersession(s)); a \
             reinstated approval is never applied automatically: re-propose the subject",
            f.event_id, f.depth
        ))
    } else {
        Err(format!(
            "the forum's outcome in force is '{}' ({}, after {} supersession(s)), not an approval",
            f.outcome, f.event_id, f.depth
        ))
    }
}

/// How the reason of an approval the forum does not hold explains it.
pub(crate) fn forward_note(forward: Option<&str>) -> String {
    match forward {
        Some(f) if f.starts_with("published") => {
            " (it was forwarded to the forum and published there, but the forum's record does not hold it)".into()
        }
        Some(f) => format!(" (forwarding it to the forum did not succeed: {f}; the forum never stored it)"),
        None => " (no forward of it to the forum is recorded here)".into(),
    }
}

/// The outcome of asking the forum about one case.
#[derive(Debug)]
pub(crate) struct ForumAnswer {
    /// `Ok` when the case may be applied; otherwise why not.
    pub verdict: Result<(), String>,
    /// The verified chain, when the view verified (its links are recorded
    /// here whatever the verdict).
    pub chain: Option<VerifiedChain>,
}

/// Ask the forum about `case_id` and judge its answer against the local
/// approval `local_root`. A failed or incomplete read, or a view that does
/// not verify, is never "no rejections": it is a reason not to apply.
pub(crate) async fn ask_forum(
    forum: &impl ForumReader,
    case_id: &str,
    stored: &crate::adapters::sqlite_enrichment_repository::EnrichmentProposal,
    admit_root: &dyn Fn(&NostrEvent) -> Result<AdmittedRoot, String>,
    authority: &DecisionAuthority,
    local_root: &str,
    forward: Option<&str>,
) -> ForumAnswer {
    let view = match read_forum_view(forum, case_id).await {
        Ok(v) => v,
        Err(e) => return ForumAnswer { verdict: Err(e), chain: None },
    };
    if let Err(why) = &view.relay {
        warn!("[ACSP] case {case_id}: the relay was not consulted beside the forum's decisions API ({why})");
    }
    match verify_forum_view(case_id, &view, admit_root, authority, stored) {
        Ok(chain) => {
            let verdict = judge(&chain, local_root, forward);
            ForumAnswer { verdict, chain: Some(chain) }
        }
        Err(e) => {
            let e = if e.starts_with("the forum holds no decision") {
                format!(
                    "{e}: the approval {local_root} recorded here is not on the forum{}",
                    forward_note(forward)
                )
            } else {
                e
            };
            ForumAnswer { verdict: Err(e), chain: None }
        }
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
    pub(crate) api: Option<String>,
    pub(crate) http: reqwest::Client,
    pub(crate) secret: [u8; 32],
    pub(crate) relay: nostr_sdk::Client,
}

impl LiveForum {
    /// The request URL of one page (the exact URL the NIP-98 token signs).
    fn page_url(api: &str, case_id: &str, offset: u32, limit: u32) -> Result<reqwest::Url, String> {
        let base = format!("{}/api/governance/decisions", api.trim_end_matches('/'));
        reqwest::Url::parse_with_params(
            &base,
            &[("case_id", case_id.to_string()), ("limit", limit.to_string()), ("offset", offset.to_string())],
        )
        .map_err(|e| format!("{FORUM_API_URL_ENV} '{api}' is not a usable URL: {e}"))
    }
}

impl ForumReader for LiveForum {
    async fn decisions_page(&self, case_id: &str, offset: u32, limit: u32) -> Result<Vec<ForumDecisionRow>, String> {
        let Some(api) = self.api.as_deref() else {
            return Err(format!(
                "{FORUM_API_URL_ENV} is not set, so the forum's decisions API cannot be asked; set it to the forum's \
                 API origin"
            ));
        };
        let url = Self::page_url(api, case_id, offset, limit)?;
        let auth = nostr_bbs_core::nip98::sign_request_header(&self.secret, url.as_str(), "GET", None)
            .map_err(|e| format!("the NIP-98 token could not be signed: {e}"))?;
        let resp = self
            .http
            .get(url.clone())
            .header(reqwest::header::AUTHORIZATION, auth)
            .timeout(FORUM_REQUEST_TIMEOUT)
            .send()
            .await
            .map_err(|e| format!("GET {url}: {e}"))?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| format!("GET {url}: the body could not be read: {e}"))?;
        if !status.is_success() {
            let snippet: String = body.chars().take(200).collect();
            return Err(format!("GET {url} answered {status}: {snippet}"));
        }
        serde_json::from_str::<DecisionsResponse>(&body)
            .map(|r| r.decisions)
            .map_err(|e| format!("GET {url}: the answer is not the decisions API's shape: {e}"))
    }

    async fn case_events(&self, case_id: &str) -> Result<Vec<NostrEvent>, String> {
        crate::services::acsp::client::case_events(&self.relay, case_id, FORUM_REQUEST_TIMEOUT).await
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

    use crate::actors::case_application::{
        claim_for_application, confirm_at_point_of_use, recheck_open_pull_request, release_unconfirmed_at,
        unconfirmed_plan, Claimed, PointOfUse, FORUM_UNCONFIRMED,
    };
    use crate::adapters::sqlite_enrichment_repository::{EnrichmentProposal, SqliteEnrichmentRepository};
    use crate::services::acsp::client::test_support::{intake as make_intake, journal_request, ws_relay_shared, ForumRelay};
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
        ApproverRoster::parse(&format!("{},{}", approver().public_key().to_hex(), higher_role().public_key().to_hex()))
            .unwrap()
    }

    /// The forum's `broker_decisions` as the fake API serves them.
    #[derive(Debug, Clone)]
    struct Row {
        decision_id: String,
        case_id: String,
        outcome: String,
        broker_pubkey: String,
        prior: Option<String>,
        superseded_by: Option<String>,
        decided_at: u64,
        signed_event: Option<serde_json::Value>,
    }

    /// The forum's state: its decision rows and how its API behaves.
    #[derive(Default)]
    struct Forum {
        rows: Vec<Row>,
        /// The API answers 503 for every request.
        down: bool,
        /// The API answers 503 for these cases.
        failing: std::collections::HashSet<String>,
        /// Every URL the API answered, after its NIP-98 check.
        asked: Vec<String>,
    }

    impl Forum {
        /// Project a 31403 as the forum's relay does: a decision row; a
        /// supersession marks the row it names `superseded_by`.
        fn project(&mut self, e: &Event) {
            let content: serde_json::Value = serde_json::from_str(&e.content).unwrap();
            let target = e
                .tags
                .iter()
                .find(|t| t.as_slice().len() >= 4 && t.as_slice()[0] == "e" && t.as_slice()[3] == "supersedes")
                .map(|t| t.as_slice()[1].clone());
            let id = decision_id_for_event(&e.id.to_hex());
            if let Some(t) = &target {
                let prior = decision_id_for_event(t);
                if let Some(r) = self.rows.iter_mut().find(|r| r.decision_id == prior) {
                    r.superseded_by = Some(id.clone());
                }
            }
            self.rows.push(Row {
                decision_id: id,
                case_id: e.tags.identifier().unwrap().to_string(),
                outcome: content["action"].as_str().unwrap().to_string(),
                broker_pubkey: e.pubkey.to_hex(),
                prior: target.map(|t| decision_id_for_event(&t)),
                superseded_by: None,
                decided_at: e.created_at.as_u64(),
                signed_event: Some(serde_json::from_str(&e.as_json()).unwrap()),
            });
        }

        fn row(&mut self, e: &Event) -> &mut Row {
            let id = decision_id_for_event(&e.id.to_hex());
            self.rows.iter_mut().find(|r| r.decision_id == id).unwrap()
        }

        fn answer(&mut self, url: &reqwest::Url) -> (u16, String) {
            let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
            let case = q.get("case_id").cloned().unwrap_or_default();
            if self.down || self.failing.contains(&case) {
                return (503, r#"{"error":"unavailable"}"#.into());
            }
            self.asked.push(url.to_string());
            let limit = q.get("limit").and_then(|l| l.parse::<usize>().ok()).unwrap_or(100).clamp(1, 200);
            let offset = q.get("offset").and_then(|o| o.parse::<usize>().ok()).unwrap_or(0);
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
            (200, serde_json::json!({ "decisions": page, "limit": limit, "offset": offset }).to_string())
        }
    }

    /// The decisions API over real HTTP/1.1: one request per connection, the
    /// `Authorization` header checked as the forum's auth worker checks it
    /// (`nostr_bbs_core::nip98`, the exact request URL and method).
    async fn serve_api(forum: Arc<Mutex<Forum>>) -> String {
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
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buf).to_string();
                    let mut lines = head.split("\r\n");
                    let request_line = lines.next().unwrap_or_default().to_string();
                    let target = request_line.split(' ').nth(1).unwrap_or("/").to_string();
                    let auth = lines
                        .filter_map(|l| l.split_once(':'))
                        .find(|(k, _)| k.trim().eq_ignore_ascii_case("authorization"))
                        .map(|(_, v)| v.trim().to_string());
                    let url = reqwest::Url::parse(&format!("{origin}{target}")).unwrap();
                    let (status, body) = if url.path() != "/api/governance/decisions" {
                        (404, "{}".to_string())
                    } else if auth
                        .as_deref()
                        .map(|a| nostr_bbs_core::nip98::verify_token(a, url.as_str(), "GET", None).is_ok())
                        != Some(true)
                    {
                        (401, r#"{"error":"Invalid NIP-98 token"}"#.to_string())
                    } else {
                        forum.lock().unwrap().answer(&url)
                    };
                    let reply = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(reply.as_bytes()).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        base
    }

    /// A store, a journal, this server's panel key, and the fake forum
    /// (API and relay), read through a production [`LiveForum`].
    struct World {
        _dir: tempfile::TempDir,
        journal: std::path::PathBuf,
        repo: Arc<SqliteEnrichmentRepository>,
        panel: Keys,
        forum: Arc<Mutex<Forum>>,
        relay: Arc<Mutex<ForumRelay>>,
        _relay_down: Arc<std::sync::atomic::AtomicBool>,
        relay_reqs: Arc<Mutex<Vec<serde_json::Value>>>,
        live: LiveForum,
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
            let repo = Arc::new(SqliteEnrichmentRepository::open(&dir.path().join("enrich.sqlite3")).await.unwrap());
            let forum = Arc::new(Mutex::new(Forum::default()));
            let base = if api {
                serve_api(forum.clone()).await
            } else {
                let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                let base = format!("http://{}", closed.local_addr().unwrap());
                drop(closed);
                base
            };
            let relay = Arc::new(Mutex::new(ForumRelay::default()));
            let (url, relay_reqs, relay_down) = ws_relay_shared(relay.clone(), None).await;
            relay_down.store(!relay_up, std::sync::atomic::Ordering::SeqCst);
            let panel = Keys::generate();
            let client = Client::new(Keys::generate());
            client.add_relay(url.as_str()).await.unwrap();
            client.connect().await;
            if relay_up {
                client.wait_for_connection(std::time::Duration::from_secs(5)).await;
            }
            let live = LiveForum {
                api: Some(base),
                http: reqwest::Client::builder().no_proxy().build().unwrap(),
                secret: panel.secret_key().to_secret_bytes(),
                relay: client,
            };
            Self { _dir: dir, journal, repo, panel, forum, relay, _relay_down: relay_down, relay_reqs, live }
        }

        fn intake(&self) -> DecisionIntake {
            make_intake(&self.journal, &self.panel, "vc-elev-", Some(self.repo.clone()), roster(), AgentOnlyPolicy::refused(), NOW)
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
            let raw = std::fs::read_to_string(self.journal.join(format!("{}.json", id.to_ascii_lowercase()))).ok()?;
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
            assert!(self.repo.stamp_request(case_id, &request.id.to_hex()).await.unwrap());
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
            match claim_for_application(&self.repo, case_id, &self.authority(), |id| self.journaled(id), content_of).await {
                Claimed::Ready { case, .. } => case,
                other => panic!("{case_id} was not claimable: {other:?}"),
            }
        }

        /// The point-of-use decision for a claimed case.
        async fn confirm(&self, case: &EnrichmentProposal) -> PointOfUse {
            confirm_at_point_of_use(&self.repo, &case.case_id, case, &self.live, &self.authority(), |id| self.journaled(id))
                .await
        }

        /// What the store alone says (all 122a64c33 asked before the pull
        /// request): an approval from a signed decision in force throughout.
        async fn store_alone_permits(&self, case_id: &str) -> bool {
            self.repo.outcome_in_force(case_id).await.unwrap().is_some_and(|f| f.permits_application())
        }

        async fn status(&self, case_id: &str) -> String {
            self.repo.get(case_id).await.unwrap().unwrap().status
        }

        async fn last_reason(&self, case_id: &str) -> String {
            self.repo.transitions_for(case_id).await.unwrap().pop().and_then(|t| t.reason).unwrap_or_default()
        }
    }

    fn content_of(p: &EnrichmentProposal) -> Option<String> {
        p.proposal_json.get("content").and_then(|v| v.as_str()).map(str::to_string)
    }

    fn decide(decider: &Keys, request: &Event, action: &str, at: u64) -> Event {
        EventBuilder::new(
            Kind::Custom(KIND_ACTION_RESPONSE),
            serde_json::json!({"action": action, "reasoning": "Checked against the cited source."}).to_string(),
        )
        .tags([Tag::identifier(request.tags.identifier().unwrap()), Tag::event(request.id)])
        .custom_created_at(Timestamp::from(at))
        .sign_with_keys(decider)
        .unwrap()
    }

    fn supersede(signer: &Keys, case_id: &str, superseded: &Event, action: &str, at: u64) -> Event {
        EventBuilder::new(
            Kind::Custom(KIND_ACTION_RESPONSE),
            serde_json::json!({"action": action, "reasoning": "Withdrawn after a second review."}).to_string(),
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
        match p {
            PointOfUse::Held(why) => why,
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
        assert!(asked[0].contains("case_id=vc-elev-ok") && asked[0].contains("limit=200"), "{asked:?}");
        let reqs = w.relay_reqs.lock().unwrap().clone();
        assert!(reqs.iter().any(|f| f["#d"] == serde_json::json!(["vc-elev-ok"])), "{reqs:?}");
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
        assert_eq!(w.relay.lock().unwrap().events.len(), 1, "the relay did not replace the approval");
        let case = w.claim("vc-elev-missed").await;
        assert!(w.store_alone_permits("vc-elev-missed").await, "the store alone would not have applied it");
        assert_eq!(w.confirm(&case).await, PointOfUse::Stopped);
        assert_eq!(w.status("vc-elev-missed").await, "superseded");
        let chain = w.repo.supersessions(Some("vc-elev-missed")).await.unwrap();
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].superseding_event_id, rejection.id.to_hex());

        // The same with a higher role's rejection, which the forum's relay
        // checked and VisionClaw admits only as relayed by the forum.
        let approval = w.approved("vc-elev-missed2", 2_000).await;
        w.publish(&supersede(&higher_role(), "vc-elev-missed2", &approval, "reject", 2_100));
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
        assert!(why.contains("could not be read") && why.contains("503"), "{why}");
        assert_eq!(w.confirm(&b).await, PointOfUse::Proceed);
        assert_eq!(w.status("vc-elev-a").await, "failed");
        let reason = w.last_reason("vc-elev-a").await;
        assert!(reason.starts_with(FORUM_UNCONFIRMED) && reason.contains("tried again automatically in 60 s"), "{reason}");
        let log = w.repo.transitions_for("vc-elev-a").await.unwrap();
        let plan = unconfirmed_plan(&log).unwrap();
        assert_eq!(plan.attempts, 1);
        let next = plan.next_at_ms.unwrap();
        // The lifecycle view shows it, with when it is tried again.
        let view = crate::handlers::enrichment_proposals_handler::lifecycle_status_body(&w.repo).await.unwrap();
        let entry = view["failed"].as_array().unwrap().iter().find(|f| f["case_id"] == "vc-elev-a").unwrap().clone();
        assert_eq!(entry["forum_unconfirmed"]["attempts"], 1);
        assert_eq!(entry["forum_unconfirmed"]["stuck"], false);
        assert_eq!(entry["retryable"], true);
        // Not before the back-off.
        assert!(release_unconfirmed_at(&w.repo, "vc-elev-", next - 1).await.is_empty());
        assert_eq!(w.status("vc-elev-a").await, "failed");
        // The forum answers again; after the back-off it is asked again and applied.
        w.forum.lock().unwrap().failing.clear();
        assert_eq!(release_unconfirmed_at(&w.repo, "vc-elev-", next).await, vec!["vc-elev-a".to_string()]);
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
    /// carry their signed events, confirms the case, and it proceeds. A row
    /// without its signed event cannot then be checked, so that case waits.
    #[tokio::test]
    async fn with_the_relay_down_the_api_alone_confirms_and_a_row_without_its_event_waits() {
        let w = World::with(true, false).await;
        w.approved("vc-elev-norelay", 1_000).await;
        let case = w.claim("vc-elev-norelay").await;
        assert_eq!(w.confirm(&case).await, PointOfUse::Proceed);

        let approval = w.approved("vc-elev-null", 2_000).await;
        w.forum.lock().unwrap().row(&approval).signed_event = None;
        let case = w.claim("vc-elev-null").await;
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains("without its signed event") && why.contains("could not be asked"), "{why}");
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
        assert_eq!(w.confirm(&case).await, PointOfUse::Proceed, "the relay still holds it");

        let approval = w.approved("vc-elev-old2", 2_000).await;
        let link = supersede(&approver(), "vc-elev-old2", &approval, "approve", 2_100);
        w.publish(&link);
        assert!(w.intake().accept_for_test(&link).await.is_none());
        w.forum.lock().unwrap().row(&approval).signed_event = None;
        let case = w.claim("vc-elev-old2").await;
        assert!(w.store_alone_permits("vc-elev-old2").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains("without its signed event") && why.contains("no longer holds it"), "{why}");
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
        assert!(w.repo.supersessions(Some("vc-elev-forged")).await.unwrap().is_empty());
    }

    /// A link signed by a key that is not on VisionClaw's roster (the forum
    /// admitted it under its own roles) is refused by the admission, so the
    /// case is not applied, even though the link is an approval.
    #[tokio::test]
    async fn a_link_signed_off_the_roster_is_refused_and_the_case_waits() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-outsider", 1_000).await;
        w.publish(&supersede(&Keys::generate(), "vc-elev-outsider", &approval, "approve", 1_100));
        let case = w.claim("vc-elev-outsider").await;
        assert!(w.store_alone_permits("vc-elev-outsider").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains("not admissible here") && why.contains("roster"), "{why}");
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
        assert!(why.contains("the forum states the chain") && why.contains(&first) && why.contains(&second), "{why}");
    }

    /// The relay holds a verified rejection on the case that the API leaves
    /// out: a disagreement, so the case is not applied.
    #[tokio::test]
    async fn a_decision_on_the_relay_that_the_api_omits_holds_the_case() {
        let w = World::new().await;
        let approval = w.approved("vc-elev-omitted", 1_000).await;
        let rejection = supersede(&higher_role(), "vc-elev-omitted", &approval, "reject", 1_100);
        w.relay.lock().unwrap().store(rejection.clone());
        let case = w.claim("vc-elev-omitted").await;
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains("does not list") && why.contains(&rejection.id.to_hex()), "{why}");
    }

    /// Review 10's divergence: an approval recorded through VisionClaw's own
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
            .record_forum_forward(&d.id.to_hex(), "refused: forum rejected: blocked: admin only")
            .await
            .unwrap();
        let case = w.claim("vc-elev-local").await;
        assert!(w.store_alone_permits("vc-elev-local").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains("holds no decision") && why.contains("forwarding it to the forum did not succeed"), "{why}");
        assert!(why.contains("blocked: admin only"), "{why}");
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
        w.repo.record_forum_forward(&local.id.to_hex(), "refused: forum rejected: blocked: admin only").await.unwrap();
        let theirs = decide(&higher_role(), &r, "approve", 1_020);
        w.publish(&theirs);
        let case = w.claim("vc-elev-other").await;
        assert!(w.store_alone_permits("vc-elev-other").await);
        let why = held(&w.confirm(&case).await).to_string();
        assert!(why.contains(&theirs.id.to_hex()) && why.contains(&local.id.to_hex()), "{why}");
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
        assert!(w.repo.mark_elevating("vc-elev-open", "https://github.com/o/r/pull/9").await.unwrap());
        assert!(recheck_open_pull_request(&w.repo, "vc-elev-open", &w.live, &w.authority()).await.is_none());
        w.publish(&supersede(&approver(), "vc-elev-open", &approval, "reject", 1_100));
        let warning = recheck_open_pull_request(&w.repo, "vc-elev-open", &w.live, &w.authority())
            .await
            .expect("the overturned approval was left silent");
        assert!(warning.contains("still open") && warning.contains("pending-review"), "{warning}");
        let chain = w.repo.supersessions(Some("vc-elev-open")).await.unwrap();
        assert!(chain.iter().any(|s| s.pending_review()), "{chain:?}");
        assert_eq!(w.status("vc-elev-open").await, "elevating");
    }

    /// Several pages: the read follows the API's paging to the end (a short
    /// page) and finds a rejection that only the second page holds.
    #[tokio::test]
    async fn the_read_follows_the_apis_paging_to_the_end() {
        struct Paged(Vec<ForumDecisionRow>, Mutex<Vec<(u32, u32)>>);
        impl ForumReader for Paged {
            async fn decisions_page(&self, _: &str, offset: u32, limit: u32) -> Result<Vec<ForumDecisionRow>, String> {
                self.1.lock().unwrap().push((offset, limit));
                Ok(self.0.iter().skip(offset as usize).take(limit as usize).cloned().collect())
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
        assert_eq!(*forum.1.lock().unwrap(), vec![(0, 200), (200, 200), (400, 200)]);
        // A page that fails is never "no more rows".
        struct Failing;
        impl ForumReader for Failing {
            async fn decisions_page(&self, _: &str, offset: u32, _: u32) -> Result<Vec<ForumDecisionRow>, String> {
                if offset == 0 {
                    Ok((0..200).map(|i| ForumDecisionRow {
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
                    Err("timed out".into())
                }
            }
            async fn case_events(&self, _: &str) -> Result<Vec<NostrEvent>, String> {
                Ok(Vec::new())
            }
        }
        let err = read_forum_view(&Failing, "vc-elev-p").await.unwrap_err();
        assert!(err.contains("offset 200") && err.contains("timed out"), "{err}");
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
        let auto = format!("retry requested by {}", crate::actors::case_application::FORUM_RETRY_BY);
        let mut log = vec![t("decision", "approved", None, 0)];
        let mut at = 1_000;
        let mut waits = Vec::new();
        loop {
            log.push(t("claim", "applying", None, at));
            log.push(t("application_failed", "failed", Some(&held), at));
            let plan = unconfirmed_plan(&log).unwrap();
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
        let plan = unconfirmed_plan(&log).unwrap();
        assert!(plan.last_at_ms - plan.first_at_ms >= 24 * 3_600_000, "{plan:?}");
        // A person's retry starts a new run.
        log.push(t("retry", "approved", Some("retry requested by npub-admin"), at + 1));
        log.push(t("claim", "applying", None, at + 2));
        log.push(t("application_failed", "failed", Some(&held), at + 3));
        let plan = unconfirmed_plan(&log).unwrap();
        assert_eq!(plan.attempts, 1);
        assert_eq!(plan.next_at_ms, Some(at + 3 + 60_000));
        // Any other failure is not an unconfirmed one.
        log.push(t("application_failed", "failed", Some("no GitHub token"), at + 4));
        assert!(unconfirmed_plan(&log).is_none());
    }
}
