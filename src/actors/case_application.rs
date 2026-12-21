//! Applying an approved elevation case from the durable state.
//!
//! Shared by [`crate::actors::elevation_actor::ElevationActor`] and
//! [`crate::actors::decision_elevation_actor::DecisionElevationActor`]
//! (independent review 3, 2026-12-21). An `approved` case of the actor's
//! prefix is applied however its decision arrived: the decide routes, the
//! headset, the forum relay, a retry, or found at boot. Nothing here reads an
//! in-memory working set.
//!
//! The application of one case, in order:
//!
//! 1. parked supersessions whose target is now recorded are settled (a claim
//!    is refused by the store while one is waiting, so this only saves a
//!    round);
//! 2. the claim, `approved → applying`, which the store grants only for a
//!    case recording a signed, attributed approval;
//! 3. the stored signed 31403 is admitted again through the one admission
//!    ([`admit_signed_decision`]): bound to the request the case records,
//!    verified, on the roster now, the custodial guard;
//! 4. [`check_applied_draft`]: the draft held for the case is the draft that
//!    request committed to.
//!
//! Any failure after the claim moves the case to `failed` with the reason,
//! from which a deliberate retry or a re-proposal follows.

use log::{info, warn};

use crate::adapters::sqlite_enrichment_repository::lifecycle::{
    is_unbound_pending, recorded_request_id,
};
use crate::adapters::sqlite_enrichment_repository::{
    CaseState, EnrichmentProposal, SqliteEnrichmentRepository,
};
use crate::handlers::enrichment_proposals_handler::{admit_signed_decision, DecisionAuthority};
use crate::services::signed_decision::{check_applied_draft, VerifiedDecision};

/// What claiming one approved case came to.
#[derive(Debug)]
pub(crate) enum Claimed {
    /// Not claimable now: no longer `approved`, claimed elsewhere, no signed
    /// approval, or a supersession is waiting to be settled.
    NotClaimable,
    /// Claimed (`applying`) and re-admitted: apply exactly this.
    Ready {
        case: EnrichmentProposal,
        decision: VerifiedDecision,
    },
    /// Claimed, then refused; the case is now `failed` with its reason
    /// (logged and recorded by [`fail`]).
    Failed,
}

/// The draft and corpus path held for a stored case, read by the actor that
/// owns its body shape.
pub(crate) type DraftOf = fn(&EnrichmentProposal) -> Option<String>;

/// Claim `case_id` and re-admit its signed approval (steps 2 to 4 above).
/// `journal` reads this service's own journaled request by id; `draft_of`
/// reads the case's draft from its body.
pub(crate) async fn claim_for_application(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    authority: &DecisionAuthority,
    journal: impl Fn(&str) -> Option<nostr_bbs_core::event::NostrEvent>,
    draft_of: DraftOf,
) -> Claimed {
    match repo.claim_application(case_id).await {
        Ok(true) => {}
        Ok(false) => return Claimed::NotClaimable,
        Err(e) => {
            warn!("[Application] claim of {case_id} failed (store): {e}");
            return Claimed::NotClaimable;
        }
    }
    match readmit(repo, case_id, authority, journal, draft_of).await {
        Ok((case, decision)) => Claimed::Ready { case, decision },
        Err(reason) => {
            fail(repo, case_id, &reason).await;
            Claimed::Failed
        }
    }
}

async fn readmit(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    authority: &DecisionAuthority,
    journal: impl Fn(&str) -> Option<nostr_bbs_core::event::NostrEvent>,
    draft_of: DraftOf,
) -> Result<(EnrichmentProposal, VerifiedDecision), String> {
    let case = repo
        .get(case_id)
        .await
        .map_err(|e| format!("case store unreadable: {e}"))?
        .ok_or_else(|| format!("case {case_id} vanished"))?;
    let (event_id, json) = repo
        .signed_approval_event(case_id)
        .await
        .map_err(|e| format!("case store unreadable: {e}"))?
        .ok_or_else(|| "no signed, attributed approval is recorded".to_string())?;
    let json = json.ok_or_else(|| {
        format!(
            "the approval {event_id} was recorded before signed events were kept with their \
             decisions, so it cannot be admitted again; re-propose the case"
        )
    })?;
    let event: nostr_bbs_core::event::NostrEvent = serde_json::from_str(&json)
        .map_err(|e| format!("the stored approval {event_id} is unreadable: {e}"))?;
    let decision = admit_signed_decision(case_id, &event, None, Some(&case), journal, authority)
        .map_err(|r| format!("the approval {event_id} is no longer admissible: {} {}", r.code, r.error))?;
    if !decision.event_id.eq_ignore_ascii_case(&event_id)
        || crate::adapters::sqlite_enrichment_repository::status_for_outcome(&decision.action)
            != "approved"
    {
        return Err(format!("the stored approval {event_id} does not approve case {case_id}"));
    }
    let draft = draft_of(&case).ok_or_else(|| "the case holds no draft".to_string())?;
    check_applied_draft(&decision, recorded_request_id(&case).as_deref(), &draft)?;
    Ok((case, decision))
}

/// `applying → failed` with the reason, logged.
pub(crate) async fn fail(repo: &SqliteEnrichmentRepository, case_id: &str, reason: &str) {
    warn!("[Application] case {case_id} FAILED: {reason}; retry (POST /api/broker/cases/{case_id}/retry) or re-propose");
    match repo.mark_application_failed(case_id, reason).await {
        Ok(true) => {}
        Ok(false) => warn!("[Application] case {case_id} was not applying; failure not recorded"),
        Err(e) => warn!("[Application] failure of {case_id} not recorded: {e}"),
    }
}

/// The ids of every case under `prefix` in `state`.
pub(crate) async fn cases_in(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    state: CaseState,
) -> Vec<EnrichmentProposal> {
    match repo.cases_with_prefix(prefix).await {
        Ok(rows) => rows
            .into_iter()
            .filter(|p| CaseState::parse(&p.status) == Some(state))
            .collect(),
        Err(e) => {
            warn!("[Application] cases of {prefix} unreadable: {e}");
            Vec::new()
        }
    }
}

/// Boot: an `applying` case had its application interrupted (the process
/// stopped between the claim and the pull request being recorded). Its
/// external outcome is unknown, so it is never retried blindly: it moves to
/// `failed` with that reason, where a person checks the corpus repository and
/// retries or re-proposes. Returns how many.
pub(crate) async fn fail_interrupted(repo: &SqliteEnrichmentRepository, prefix: &str) -> usize {
    let mut n = 0;
    for case in cases_in(repo, prefix, CaseState::Applying).await {
        fail(
            repo,
            &case.case_id,
            "the application was interrupted before a pull request was recorded; check the \
             corpus repository for one before retrying",
        )
        .await;
        n += 1;
    }
    n
}

/// Boot: list, once, the pending cases under `prefix` that record no request
/// (data from before requests were recorded): no signed decision can bind to
/// them; a deliberate re-proposal opens the next generation. Returns them.
pub(crate) async fn log_unbound(repo: &SqliteEnrichmentRepository, prefix: &str) -> Vec<String> {
    let ids: Vec<String> = match repo.cases_with_prefix(prefix).await {
        Ok(rows) => rows
            .iter()
            .filter(|p| is_unbound_pending(p))
            .map(|p| p.case_id.clone())
            .collect(),
        Err(_) => Vec::new(),
    };
    if !ids.is_empty() {
        warn!(
            "[Application] {} pending case(s) under {prefix} record no request, so no signed \
             decision can be bound to them; they expire with the TTL, and a deliberate \
             re-proposal opens the next generation (GET /api/broker/cases/lifecycle): {}",
            ids.len(),
            ids.join(", ")
        );
    } else {
        info!("[Application] no unbound pending cases under {prefix}");
    }
    ids
}
