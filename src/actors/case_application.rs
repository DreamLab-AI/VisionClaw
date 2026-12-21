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
//! 2. the claim, `approved → applying`, which the store grants only while
//!    an approval from a signed, attributed decision is in force (I1);
//! 3. the stored signed 31403 is admitted again through the one admission
//!    ([`admit_signed_decision`]): bound to the request the case records,
//!    verified, on the roster now, the custodial guard;
//! 4. [`check_applied_draft`]: the draft held for the case is the draft that
//!    request committed to.
//!
//! Any failure after the claim moves the case to `failed` with the reason,
//! from which a deliberate retry or a re-proposal follows. Immediately before
//! the pull request is requested the actor asks the store once more
//! ([`SqliteEnrichmentRepository::confirm_in_force`], I2).

use log::{info, warn};

use crate::adapters::sqlite_enrichment_repository::lifecycle::{
    is_unbound_pending, recorded_request_id, unconfirmed_marker_of, ProcessMarker,
};
use crate::services::acsp::client::RequestCheck;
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

/// Boot: an `applying` case whose claim another process took before this one
/// started had its application interrupted (that process stopped between the
/// claim and the pull request being recorded). Its external outcome is
/// unknown, so it is never retried blindly: it moves to `failed` with that
/// reason (or `superseded`, when its approval has left force meanwhile),
/// where a person checks the corpus repository and retries or re-proposes.
/// A case this process claimed, or any claim taken after it started, is a
/// live application and is left alone (independent review 4, M1, I5).
/// Returns how many moved; `Err` when the store could not be read or
/// written, so the caller knows the step did not complete (independent
/// review 6, F6).
pub(crate) async fn fail_interrupted(repo: &SqliteEnrichmentRepository, prefix: &str) -> Result<usize, String> {
    fail_interrupted_as(repo, prefix, ProcessMarker::current()).await
}

/// [`fail_interrupted`] as the process `marker` (tests stand another
/// process in with it).
pub(crate) async fn fail_interrupted_as(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    marker: &ProcessMarker,
) -> Result<usize, String> {
    let mut n = 0;
    let applying: Vec<EnrichmentProposal> = repo
        .cases_with_prefix(prefix)
        .await
        .map_err(|e| format!("cases of {prefix} unreadable: {e}"))?
        .into_iter()
        .filter(|p| CaseState::parse(&p.status) == Some(CaseState::Applying))
        .collect();
    for case in applying {
        match repo
            .fail_if_interrupted(
                &case.case_id,
                marker,
                "the application was interrupted before a pull request was recorded; check the \
                 corpus repository for one before retrying",
            )
            .await
        {
            Ok(true) => {
                warn!("[Application] case {} was interrupted by a restart; failed", case.case_id);
                n += 1;
            }
            Ok(false) => info!("[Application] case {} is being applied by a live process; left alone", case.case_id),
            Err(e) => return Err(format!("interruption of {} not recorded: {e}", case.case_id)),
        }
    }
    Ok(n)
}

/// What boot reconciliation did for one prefix.
#[derive(Debug, Default)]
pub(crate) struct BootReport {
    /// Rows an earlier version left with no way out, moved
    /// ([`SqliteEnrichmentRepository::reconcile_legacy_cases`]).
    pub legacy: Vec<crate::adapters::sqlite_enrichment_repository::CaseTransition>,
    /// Applications another process left interrupted, failed.
    pub interrupted: usize,
    /// Pending cases that record no request.
    pub unbound: Vec<String>,
}

/// The store part of boot reconciliation for `prefix`, shared by both actors
/// and run before they first drive: legacy rows first (so none is ever
/// claimed), then interrupted applications, then the unbound list. Expiry
/// stays with each actor (it publishes receipts). `Err` when the store could
/// not be read or written: the actor then keeps its drive gate shut and
/// tries again (independent review 6, F6: before, a failed read was logged
/// and the gate opened anyway, so neither step ran for the life of the
/// process).
pub(crate) async fn reconcile_at_boot(repo: &SqliteEnrichmentRepository, prefix: &str) -> Result<BootReport, String> {
    reconcile_at_boot_as(repo, prefix, ProcessMarker::current()).await
}

/// [`reconcile_at_boot`] as the process `marker`.
pub(crate) async fn reconcile_at_boot_as(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    marker: &ProcessMarker,
) -> Result<BootReport, String> {
    let legacy = repo
        .reconcile_legacy_cases(prefix)
        .await
        .map_err(|e| format!("legacy reconciliation of {prefix} failed: {e}"))?;
    for t in &legacy {
        warn!(
            "[Application] legacy case {} moved {} -> {} at boot: {}{}",
            t.case_id,
            t.from_status.as_deref().unwrap_or("?"),
            t.to_status,
            t.reason.as_deref().unwrap_or(""),
            t.detail.as_deref().map(|d| format!(" ({d})")).unwrap_or_default()
        );
    }
    let interrupted = fail_interrupted_as(repo, prefix, marker).await?;
    let unbound = log_unbound(repo, prefix).await;
    // Rows whose body cannot be read are skipped by every read (independent
    // review 8): say so once, here.
    match repo.unreadable_cases_with_prefix(prefix).await {
        Ok(rows) => {
            for (case_id, e) in rows {
                warn!(
                    "[Application] case {case_id} has an unreadable body ({e}); every read skips it, so it is \
                     never claimed, applied, expired or re-checked: repair or remove the row \
                     (GET /api/broker/cases/lifecycle lists it)"
                );
            }
        }
        Err(e) => warn!("[Application] unreadable rows under {prefix} not listed: {e}"),
    }
    Ok(BootReport { legacy, interrupted, unbound })
}

/// Boot, after the store part: wait for the relay intake's catch-up of every
/// decision and supersession signed since the cursor (independent review 10,
/// R10-1). True only when it completed; a failure, or an intake that ended
/// without answering, is logged with `who` and is false, so the caller's
/// gate stays shut and its back-off runs the boot attempt again.
pub(crate) async fn await_catch_up(
    who: &str,
    answer: tokio::sync::oneshot::Receiver<Result<crate::services::acsp::client::CatchUp, String>>,
) -> bool {
    match answer.await {
        Ok(Ok(c)) => {
            info!("{who} missed decisions caught up: {} event(s) read in {} page(s); the gate opens", c.events, c.pages);
            true
        }
        Ok(Err(e)) => {
            warn!(
                "{who} catch-up of missed decisions FAILED: {e}; no approved case is applied until a catch-up \
                 completes, because a decision signed while the server was down may overturn it"
            );
            false
        }
        Err(_) => {
            warn!("{who} the relay intake ended before its catch-up answered; no approved case is applied");
            false
        }
    }
}

/// Whether an actor may drive (claim and apply) and run its cycle yet: only
/// once its boot reconciliation has SUCCEEDED (independent review 4, M1,
/// safeguard one; the claim check in [`fail_interrupted`] is safeguard two;
/// review 6, F6: a reconciliation that could not read the store no longer
/// opens it) AND the relay intake's catch-up of the decisions signed while
/// the server was down has completed (independent review 10, R10-1: both
/// are one boot attempt, reported here as one outcome).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DriveGate {
    reconciled: bool,
    /// Failed reconciliations in a row, for the back-off.
    failures: u32,
}

/// The first wait before boot reconciliation is tried again.
pub(crate) const RECONCILE_BACKOFF_FIRST: std::time::Duration = std::time::Duration::from_secs(2);
/// The longest wait between tries.
pub(crate) const RECONCILE_BACKOFF_MAX: std::time::Duration = std::time::Duration::from_secs(300);

impl DriveGate {
    /// True once a boot reconciliation has succeeded.
    pub(crate) fn may_drive(self) -> bool {
        self.reconciled
    }

    /// A boot attempt (reconciliation, then the catch-up) ended. On success
    /// the gate opens (`None`). On failure it stays shut and the answer is
    /// how long to wait before trying again: 2 s, doubling, at most 5 min.
    /// Meanwhile the actor claims nothing, applies nothing and runs no cycle
    /// (so no new case from the cycle, no re-check, no expiry beyond each
    /// attempt's own). The relay intake is NOT running: it is started by
    /// each attempt and stops when that attempt's catch-up fails, and the
    /// next attempt reads from the cursor again (before review 10 this said
    /// it kept recording; that stopped being true with review 8's N3).
    /// Decisions and supersessions through the decide routes and the headset
    /// are still recorded in the store; the merge poll keeps resolving pull
    /// requests already open; a spoken command can still open a case.
    pub(crate) fn reconciled(&mut self, ok: bool) -> Option<std::time::Duration> {
        if ok {
            self.reconciled = true;
            self.failures = 0;
            return None;
        }
        let wait = RECONCILE_BACKOFF_FIRST
            .saturating_mul(1u32 << self.failures.min(16))
            .min(RECONCILE_BACKOFF_MAX);
        self.failures = self.failures.saturating_add(1);
        Some(wait)
    }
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

// ---------------------------------------------------------------------------
// The cycle: unconfirmed requests and expiry (independent review 6, F1)
// ---------------------------------------------------------------------------

/// The least number of relay checks an unconfirmed request gets before its
/// case may close at the bound (one per cycle; counted in the case body, so
/// a restart does not reset it). With [`UNCONFIRMED_WINDOW`] it makes the
/// bound: a case closes only when BOTH have passed, so a process that was
/// down for the window still asks the relay this many times, and a burst of
/// extra cycles (one runs after every non-approval decision and every
/// application) cannot close it in minutes (independent review 8, N1).
pub(crate) const UNCONFIRMED_CHECK_LIMIT: u32 = 6;

/// How long after a request went unconfirmed (the marker's `since_ms`) its
/// case may close at the bound: the six 600 s cycles the bound always meant.
pub(crate) const UNCONFIRMED_WINDOW: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// What one cycle's re-check of unconfirmed requests did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RecheckReport {
    /// The relay holds the request: an ordinary open case now.
    pub confirmed: Vec<String>,
    /// Closed as `publish_failed`, with the reason.
    pub closed: Vec<(String, String)>,
    /// Of `closed`, the cases closed at the bound (the relay never confirmed
    /// the request, and may still hold it): the actor publishes a receipt
    /// for each, as for an expired case (review 8, N1).
    pub at_bound: Vec<String>,
    /// Still unconfirmed: asked again next cycle.
    pub unconfirmed: Vec<String>,
}

/// The phrase every closure at the bound carries; the lifecycle view reads
/// it as a transport failure (`publish_refusal_class`).
pub(crate) const CLOSED_AT_BOUND: &str = "unconfirmed at the bound";

/// Each cycle: ask the relay again about every `pending` case under
/// `prefix` whose request it has not confirmed (`check` is
/// [`crate::services::acsp::AcspClient::recheck_request`] in production):
///
/// * held: the marker goes; the case is an ordinary open case;
/// * refused for good by the relay: `pending → publish_failed` with the
///   forum's reason;
/// * unreachable, or (review 8, N1) the request cannot be re-sent from this
///   server: counted, keeping the reason. The case closes `publish_failed`
///   at the bound, once [`UNCONFIRMED_WINDOW`] has passed since the request
///   went unconfirmed AND it has had [`UNCONFIRMED_CHECK_LIMIT`] relay
///   checks, with a reason that says which (never "not taken": the relay
///   did not refuse it, and may hold it), so the subject may be proposed
///   again.
///
/// The case counts against the open-case budget throughout (review 8, N1).
/// Every move is the store's own conditional transition: a decision that
/// arrived meanwhile (so the relay did hold the request) has already moved
/// the case out of `pending`, and nothing here touches it.
pub(crate) async fn recheck_unconfirmed<C, F>(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    check: C,
) -> Result<RecheckReport, String>
where
    C: Fn(String) -> F,
    F: std::future::Future<Output = RequestCheck>,
{
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    recheck_unconfirmed_at(repo, prefix, now_ms, check).await
}

/// [`recheck_unconfirmed`] at `now_ms` (tests drive the clock).
pub(crate) async fn recheck_unconfirmed_at<C, F>(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    now_ms: i64,
    check: C,
) -> Result<RecheckReport, String>
where
    C: Fn(String) -> F,
    F: std::future::Future<Output = RequestCheck>,
{
    let window_ms = UNCONFIRMED_WINDOW.as_millis() as i64;
    let mut report = RecheckReport::default();
    let rows = repo
        .cases_with_prefix(prefix)
        .await
        .map_err(|e| format!("cases of {prefix} unreadable: {e}"))?;
    for p in rows {
        let Some((_, since_ms, _)) = unconfirmed_marker_of(&p) else { continue };
        let Some(request) = recorded_request_id(&p) else { continue };
        let id = p.case_id.clone();
        let store = |e: crate::adapters::sqlite_enrichment_repository::EnrichmentStoreError| {
            format!("case {id}: {e}")
        };
        let answer = check(request.clone()).await;
        match answer {
            RequestCheck::Held => {
                if repo.confirm_request(&id).await.map_err(store)? {
                    info!("[Application] case {id}: the relay holds request {request}; it is an open case");
                    report.confirmed.push(id);
                }
            }
            RequestCheck::Refused(why) => {
                let reason = format!("the signed request was not taken: {why}");
                if repo.mark_publish_failed(&id, &reason).await.map_err(store)? {
                    warn!("[Application] case {id} closed as publish_failed: {reason}");
                    report.closed.push((id, reason));
                }
            }
            RequestCheck::Unreachable(ref why) | RequestCheck::NotResendable(ref why) => {
                let resendable = matches!(answer, RequestCheck::Unreachable(_));
                let Some(n) = repo.note_unconfirmed_check_at(&id, why, now_ms).await.map_err(store)? else {
                    continue;
                };
                // A clock that stepped back is measured from now (the store
                // brought `since_ms` back to it).
                let elapsed = now_ms - since_ms.min(now_ms);
                if n >= UNCONFIRMED_CHECK_LIMIT && elapsed >= window_ms {
                    let what = if resendable {
                        format!("the relay could not be reached to confirm request {request}")
                    } else {
                        format!("this server could not send request {request} again and the relay never confirmed it")
                    };
                    let reason = format!(
                        "{what}: {CLOSED_AT_BOUND} ({} min, {n} checks; last: {why}); the relay may still hold it \
                         and show the case; closed so the subject may be proposed again",
                        elapsed / 60_000
                    );
                    if repo.mark_publish_failed(&id, &reason).await.map_err(store)? {
                        warn!("[Application] case {id} closed as publish_failed: {reason}");
                        report.at_bound.push(id.clone());
                        report.closed.push((id, reason));
                    }
                } else {
                    info!(
                        "[Application] case {id}: request {request} still unconfirmed ({why}; check {n}, {} of {} min)",
                        elapsed / 60_000,
                        window_ms / 60_000
                    );
                    report.unconfirmed.push(id);
                }
            }
        }
    }
    Ok(report)
}

/// When a case was opened, by the owning actor's reading of its row.
pub(crate) type OpenedAt = fn(&EnrichmentProposal) -> i64;

/// The expiry rule, shared by boot reconciliation and every cycle of the
/// running process (independent review 6, F1; review 4, S-c: before, a stale
/// pending case expired only at boot): every `pending` case under `prefix`
/// opened more than `ttl_s` before `now_s` (exclusive: one exactly at the
/// TTL is still answerable) moves `pending → expired`, if still pending.
/// Returns the ids that moved; the actor publishes their receipts.
pub(crate) async fn expire_stale_pending(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    now_s: i64,
    ttl_s: i64,
    opened_at: OpenedAt,
) -> Result<Vec<String>, String> {
    let rows = repo
        .cases_with_prefix(prefix)
        .await
        .map_err(|e| format!("cases of {prefix} unreadable: {e}"))?;
    let mut expired = Vec::new();
    for p in rows {
        if p.status != CaseState::Pending.as_str() || now_s.saturating_sub(opened_at(&p)) <= ttl_s {
            continue;
        }
        match repo.expire_if_pending(&p.case_id).await {
            Ok(true) => expired.push(p.case_id),
            Ok(false) => info!("[Application] case {} was decided before it could expire; left as it is", p.case_id),
            Err(e) => warn!("[Application] expiry of {} not recorded: {e}", p.case_id),
        }
    }
    Ok(expired)
}
