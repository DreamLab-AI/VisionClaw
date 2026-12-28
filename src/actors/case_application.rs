//! Applying an approved elevation case from the durable state.
//!
//! Shared by [`crate::actors::elevation_actor::ElevationActor`] and
//! [`crate::actors::decision_elevation_actor::DecisionElevationActor`].
//! An `approved` case of the actor's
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
//! the pull request is requested the actor asks the FORUM about the case and
//! the store once more ([`confirm_at_point_of_use`]; I2, and since the
//! redesign of 2026-12-21 the confirmation with the forum).

use log::{info, warn};

use crate::adapters::sqlite_enrichment_repository::lifecycle::{
    is_unbound_pending, recorded_request_id, unconfirmed_marker_of, ProcessMarker,
};
use crate::adapters::sqlite_enrichment_repository::{
    CaseState, EnrichmentProposal, SqliteEnrichmentRepository,
};
use crate::handlers::enrichment_proposals_handler::{admit_signed_decision, DecisionAuthority};
use crate::services::acsp::client::RequestCheck;
use crate::services::acsp::forum_confirmation;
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
        .map_err(|r| {
            format!(
                "the approval {event_id} is no longer admissible: {} {}",
                r.code, r.error
            )
        })?;
    if !decision.event_id.eq_ignore_ascii_case(&event_id)
        || !crate::adapters::sqlite_enrichment_repository::ApprovalRule::of(
            case_id,
            &case.proposal_json,
        )
        .approves(&decision.action)
    {
        return Err(format!(
            "the stored approval {event_id} does not approve case {case_id}"
        ));
    }
    let draft = draft_of(&case).ok_or_else(|| "the case holds no draft".to_string())?;
    check_applied_draft(&decision, recorded_request_id(&case).as_deref(), &draft)?;
    Ok((case, decision))
}

/// Log a decision for `actor`, without its reasoning: that can name pages that not everybody may
/// see, and nobody has judged it. The log's writer takes the name out of the case id
/// ([`crate::utils::log_filter::without_case_names`]).
pub(crate) fn log_decision(actor: &str, v: &crate::services::signed_decision::VerifiedDecision) {
    info!(
        "[{actor}] case {} decided '{}' by {} ({})",
        v.case_id,
        v.action,
        v.signer,
        v.approver_label.as_str()
    );
}

/// Why an application waits when the base branch of the corpus repository
/// could not be read ([`PrError::BaseUnread`]).
///
/// [`PrError::BaseUnread`]: crate::services::github_pr_service::PrError::BaseUnread
pub(crate) const BASE_UNREAD: &str =
    "the corpus repository could not be read, so whether the page is already there is not known";

/// `applying → failed` with the reason, logged.
pub(crate) async fn fail(repo: &SqliteEnrichmentRepository, case_id: &str, reason: &str) {
    warn!("[Application] case {case_id} FAILED: {reason}; retry (POST /api/broker/cases/{case_id}/retry) or re-propose");
    match repo.mark_application_failed(case_id, reason).await {
        Ok(true) => {}
        Ok(false) => warn!("[Application] case {case_id} was not applying; failure not recorded"),
        Err(e) => warn!("[Application] failure of {case_id} not recorded: {e}"),
    }
}

/// The application waits and keeps its approval
/// ([`SqliteEnrichmentRepository::hold_application`]), logged once per reason.
pub(crate) async fn wait(repo: &SqliteEnrichmentRepository, case_id: &str, reason: &str) {
    match repo.hold_application(case_id, reason).await {
        Ok(true) => info!("[Application] case {case_id} waits: {reason}"),
        Ok(false) => {}
        Err(e) => warn!("[Application] wait of {case_id} not recorded: {e}"),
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
/// live application and is left alone.
/// Returns how many moved; `Err` when the store could not be read or
/// written, so the caller knows the step did
/// not complete.
pub(crate) async fn fail_interrupted(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
) -> Result<usize, String> {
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
                warn!(
                    "[Application] case {} was interrupted by a restart; failed",
                    case.case_id
                );
                n += 1;
            }
            Ok(false) => info!(
                "[Application] case {} is being applied by a live process; left alone",
                case.case_id
            ),
            Err(e) => {
                return Err(format!(
                    "interruption of {} not recorded: {e}",
                    case.case_id
                ))
            }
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
/// tries again (before, a failed read was logged
/// and the gate opened anyway, so neither step ran for the life of the
/// process).
pub(crate) async fn reconcile_at_boot(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
) -> Result<BootReport, String> {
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
            t.detail
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        );
    }
    let interrupted = fail_interrupted_as(repo, prefix, marker).await?;
    let unbound = log_unbound(repo, prefix).await;
    // Rows whose body cannot be read are skipped by every read:
    // say so once, here.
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
    Ok(BootReport {
        legacy,
        interrupted,
        unbound,
    })
}

/// Whether an actor may drive (claim and apply) and run its cycle yet: only
/// once the STORE part of its boot reconciliation has SUCCEEDED
/// (safeguard one; the claim check in [`fail_interrupted`] is
/// safeguard two: a reconciliation that could not read the
/// store no longer opens it). Since the point-of-use confirmation (added
/// 2026-12-21) the gate no longer waits for the relay intake's
/// catch-up: each case is confirmed with the forum
/// immediately before it is applied, so a relay that cannot be read at boot
/// no longer holds every application back, and there is no catch-up
/// condition that can keep the gate shut for ever.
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

    /// A boot reconciliation (its store part) ended. On success the gate
    /// opens (`None`). On failure it stays shut and the answer is how long
    /// to wait before trying again: 2 s, doubling, at most 5 min. Meanwhile
    /// the actor claims nothing, applies nothing and runs no cycle (so no
    /// new case from the cycle, no re-check, no expiry beyond each attempt's
    /// own). Decisions and supersessions through the decide routes and the
    /// headset are still recorded in the store; the merge poll keeps
    /// resolving pull requests already open; a spoken command can still open
    /// a case. The relay intake is started once the gate opens, and runs
    /// independently of it.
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
// The cycle: unconfirmed requests and expiry
// ---------------------------------------------------------------------------

/// The least number of relay checks an unconfirmed request gets before its
/// case may close at the bound (one per cycle; counted in the case body, so
/// a restart does not reset it). With [`UNCONFIRMED_WINDOW`] it makes the
/// bound: a case closes only when BOTH have passed, so a process that was
/// down for the window still asks the relay this many times, and a burst of
/// extra cycles (one runs after every non-approval decision and every
/// application) cannot close it in minutes.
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
    /// for each, as for an expired case.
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
/// * unreachable, or the request cannot be re-sent from this
///   server: counted, keeping the reason. The case closes `publish_failed`
///   at the bound, once [`UNCONFIRMED_WINDOW`] has passed since the request
///   went unconfirmed AND it has had [`UNCONFIRMED_CHECK_LIMIT`] relay
///   checks, with a reason that says which (never "not taken": the relay
///   did not refuse it, and may hold it), so the subject may be proposed
///   again.
///
/// The case counts against the open-case budget throughout.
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
        let Some((_, since_ms, _)) = unconfirmed_marker_of(&p) else {
            continue;
        };
        let Some(request) = recorded_request_id(&p) else {
            continue;
        };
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
                if repo
                    .mark_publish_failed(&id, &reason)
                    .await
                    .map_err(store)?
                {
                    warn!("[Application] case {id} closed as publish_failed: {reason}");
                    report.closed.push((id, reason));
                }
            }
            RequestCheck::Unreachable(ref why) | RequestCheck::NotResendable(ref why) => {
                let resendable = matches!(answer, RequestCheck::Unreachable(_));
                let Some(n) = repo
                    .note_unconfirmed_check_at(&id, why, now_ms)
                    .await
                    .map_err(store)?
                else {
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
                    if repo
                        .mark_publish_failed(&id, &reason)
                        .await
                        .map_err(store)?
                    {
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
/// running process (before, a stale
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
            Ok(false) => info!(
                "[Application] case {} was decided before it could expire; left as it is",
                p.case_id
            ),
            Err(e) => warn!("[Application] expiry of {} not recorded: {e}", p.case_id),
        }
    }
    Ok(expired)
}

// ---------------------------------------------------------------------------
// Confirmation with the forum at the point of use (added
// 2026-12-21, with failures classified by kind)
// ---------------------------------------------------------------------------

/// The reason prefix of an application the forum did not confirm. The case
/// is `failed` with it (no new state), followed by the failure's class in
/// brackets (`[unreachable]`, `[not-configured]`, `[disagreement]`,
/// `[invalid-response]`); what happens next depends on the class
/// ([`unconfirmed_plan`]). A reason written before the classes existed reads
/// as `unreachable`.
pub(crate) const FORUM_UNCONFIRMED: &str = "forum_unconfirmed:";

/// Who an automatic retry of an unconfirmed case is recorded as (the retry
/// transition's reason is `retry requested by` this).
pub(crate) const FORUM_RETRY_BY: &str = "system:forum-confirmation";

/// The first wait before a case the forum could not be reached for is tried
/// again.
pub(crate) const FORUM_RETRY_FIRST: std::time::Duration = std::time::Duration::from_secs(60);
/// The longest wait between automatic tries; also the wait before a case
/// whose answer did not verify is tried again, and between probes of a STUCK
/// case.
pub(crate) const FORUM_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// How long a case may stay unreachable before automatic tries stop and it is
/// shown as STUCK, for a person; it is then probed (a read only) every
/// [`FORUM_RETRY_MAX`] and released when the forum answers.
pub(crate) const FORUM_RETRY_GIVE_UP: std::time::Duration =
    std::time::Duration::from_secs(24 * 60 * 60);
/// How often, while the forum refuses this server's requests (a
/// configuration fault it reported), one read is tried to see whether it has
/// cleared.
pub(crate) const FORUM_CONFIG_PROBE: std::time::Duration = std::time::Duration::from_secs(60);

use crate::services::acsp::forum_confirmation::{FailureClass, ForumFailure, ForumHealth};

fn wall_ms() -> i64 {
    forum_confirmation::wall_ms()
}

/// The wait after the `attempts`-th unreachable try in a row: 1 min,
/// doubling, at most 30 min.
pub(crate) fn forum_retry_backoff(attempts: u32) -> std::time::Duration {
    FORUM_RETRY_FIRST
        .saturating_mul(1u32 << attempts.saturating_sub(1).min(16))
        .min(FORUM_RETRY_MAX)
}

/// The class of an unconfirmed failure's reason (one written before the
/// classes existed is `unreachable`).
pub(crate) fn unconfirmed_class(reason: &str) -> Option<FailureClass> {
    let rest = reason.strip_prefix(FORUM_UNCONFIRMED)?.trim_start();
    Some(
        rest.strip_prefix('[')
            .and_then(|r| r.split_once(']'))
            .and_then(|(class, _)| FailureClass::parse(class))
            .unwrap_or(FailureClass::Unreachable),
    )
}

/// The unbroken run of unconfirmed tries at the end of a case's transition log.
#[derive(Debug, Default)]
struct Streak {
    /// How many tries.
    all: u32,
    /// How many of them were unreachable.
    unreachable: u32,
    /// When the first unreachable one failed (the STUCK clock counts only
    /// those: a configuration fault never ages a case).
    first_unreachable: Option<i64>,
    /// When the forum first did not hold the decision, or was first behind its
    /// own relay.
    first_waiting: Option<i64>,
}

/// The [`Streak`] of `log`. A claim, a wait, or an automatic
/// retry, between them does not break the run; anything else (a decision, a
/// deliberate retry by a person, any other failure) does.
fn unconfirmed_streak(
    log: &[crate::adapters::sqlite_enrichment_repository::CaseTransition],
) -> Streak {
    use crate::adapters::sqlite_enrichment_repository::lifecycle::Cause;
    let automatic = format!("retry requested by {FORUM_RETRY_BY}");
    let mut streak = Streak::default();
    for t in log.iter().rev() {
        let class = (t.cause == Cause::ApplicationFailed.as_str())
            .then(|| t.reason.as_deref().and_then(unconfirmed_class))
            .flatten();
        if let Some(class) = class {
            streak.all += 1;
            match class {
                FailureClass::Unreachable => {
                    streak.unreachable += 1;
                    streak.first_unreachable = Some(t.at_ms);
                }
                FailureClass::NotHeld | FailureClass::NotYetConsistent => {
                    streak.first_waiting = Some(t.at_ms)
                }
                _ => {}
            }
        } else if t.cause == Cause::Claim.as_str()
            || t.cause == Cause::Waiting.as_str()
            || (t.cause == Cause::Retry.as_str() && t.reason.as_deref() == Some(automatic.as_str()))
        {
            continue;
        } else {
            break;
        }
    }
    streak
}

/// Where a case the forum did not confirm stands.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub(crate) struct UnconfirmedPlan {
    /// The class of the last failure.
    pub class: FailureClass,
    /// Unconfirmed tries in a row.
    pub attempts: u32,
    /// When the first of them failed (the first unreachable one, for the
    /// STUCK clock; the first `not-held` or `not-yet-consistent` one, for
    /// theirs; else the last failure).
    pub first_at_ms: i64,
    /// When the last of them failed.
    pub last_at_ms: i64,
    /// When the owning actor tries again by itself on a timer; `None` when
    /// no timer applies: a STUCK case (probed every 30 min and released when
    /// the forum answers), a configuration fault (released when the forum
    /// accepts this server's requests again), a disagreement (a person must
    /// look).
    pub next_at_ms: Option<i64>,
    /// Unreachable for [`FORUM_RETRY_GIVE_UP`]: shown for a person.
    pub stuck: bool,
    /// A verified disagreement, which is not retried by itself; or a forum
    /// that has not held the decision, or has been behind its own relay, for
    /// [`FORUM_RETRY_GIVE_UP`], which is still
    /// asked again.
    pub needs_person: bool,
    /// An answer that did not verify.
    pub possible_tampering: bool,
}

/// The plan of a `failed` case whose last failure is an unconfirmed try,
/// from its transition log; `None` for any other case. `now_ms` is the clock:
/// a `not-held` case is only read again, so its log does not show how long it
/// has waited.
pub(crate) fn unconfirmed_plan(
    log: &[crate::adapters::sqlite_enrichment_repository::CaseTransition],
    now_ms: i64,
) -> Option<UnconfirmedPlan> {
    let last = log.last()?;
    if last.to_status != CaseState::Failed.as_str() {
        return None;
    }
    let class = last.reason.as_deref().and_then(unconfirmed_class)?;
    let streak = unconfirmed_streak(log);
    let waiting = matches!(
        class,
        FailureClass::NotHeld | FailureClass::NotYetConsistent
    );
    let first = if waiting {
        streak.first_waiting
    } else {
        streak.first_unreachable
    };
    let first_at_ms = first.unwrap_or(last.at_ms);
    let give_up = FORUM_RETRY_GIVE_UP.as_millis() as i64;
    let every = FORUM_RETRY_MAX.as_millis() as i64;
    let stuck =
        class == FailureClass::Unreachable && last.at_ms.saturating_sub(first_at_ms) >= give_up;
    let next_at_ms = match class {
        FailureClass::Unreachable if !stuck => {
            Some(last.at_ms + forum_retry_backoff(streak.unreachable).as_millis() as i64)
        }
        FailureClass::InvalidResponse | FailureClass::NotYetConsistent => Some(last.at_ms + every),
        // The next read after now.
        FailureClass::NotHeld => {
            Some(last.at_ms + every * (now_ms.saturating_sub(last.at_ms).max(0) / every + 1))
        }
        _ => None,
    };
    Some(UnconfirmedPlan {
        class,
        attempts: streak.all,
        first_at_ms,
        last_at_ms: last.at_ms,
        next_at_ms,
        stuck,
        needs_person: class == FailureClass::Disagreement
            || (waiting && now_ms.saturating_sub(first_at_ms) >= give_up),
        possible_tampering: class == FailureClass::InvalidResponse,
    })
}

/// What the confirmation immediately before the pull request came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PointOfUse {
    /// The forum confirmed the approval and the store says it is still in
    /// force: request the pull request now.
    Proceed,
    /// As [`Self::Proceed`], but the relay could not be consulted beside the
    /// API: the case is confirmed by the API only, and the note says so on
    /// the case.
    ProceedApiOnly(String),
    /// The store stopped the application (`superseded`, or no longer
    /// `applying`): nothing more to do.
    Stopped,
    /// The forum did not confirm it: the case is `failed` with
    /// [`FORUM_UNCONFIRMED`], the class and the reason.
    Held(ForumFailure),
    /// The store could not be read or written: `failed` with that reason.
    Failed,
}

impl PointOfUse {
    /// The note the case records when it proceeds (`ProceedApiOnly`).
    pub(crate) fn note(&self) -> Option<&str> {
        match self {
            Self::ProceedApiOnly(n) => Some(n),
            _ => None,
        }
    }
}

/// THE decision "may this claimed case be applied now", made immediately
/// before its pull request is requested (where `confirm_in_force` alone ran
/// before the redesign of 2026-12-21). Both elevation actors call it
/// from their `apply_case`, after the claim, the re-admission, the draft
/// check, their gate and the token check, and `vault apply` calls it before
/// it writes a page:
///
/// 1. the forum is asked for this one case's chain
///    ([`forum_confirmation::ask_forum`]): every page of the decisions API,
///    the relay's `#d` answer best effort; every link verified and admitted
///    (the first-order decision through
///    [`crate::handlers::enrichment_proposals_handler::admit_signed_decision`]
///    against `case` and `journal`, as the claim re-admitted it); the
///    outcome in force computed here by the one statement;
/// 2. the verified supersessions are recorded here through the same path as
///    the relay intake's, so the local view catches up with whatever the
///    subscription missed;
/// 3. the store's own check ([`SqliteEnrichmentRepository::confirm_in_force`])
///    runs, and may stop the application (`superseded`);
/// 4. only when the forum confirmed (its first-order decision is the
///    approval recorded here, and its outcome in force is an approval with
///    every link approval-class, agreeing with the forum's own statement)
///    AND the store confirmed is the answer [`PointOfUse::Proceed`] (or
///    [`PointOfUse::ProceedApiOnly`] when the relay could not be consulted).
///
/// A failed, incomplete or unverifiable read is never "no rejections": the
/// case is held (`failed` with [`FORUM_UNCONFIRMED`] and the class), and only
/// this case: nothing else waits for it.
pub(crate) async fn confirm_at_point_of_use(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    case: &EnrichmentProposal,
    forum: &impl forum_confirmation::ForumReader,
    authority: &DecisionAuthority,
    journal: impl Fn(&str) -> Option<nostr_bbs_core::event::NostrEvent>,
) -> PointOfUse {
    let local_root = match repo.signed_approval_event(case_id).await {
        Ok(r) => r.map(|(id, json)| forum_confirmation::LocalRoot {
            signer: json
                .as_deref()
                .and_then(|j| serde_json::from_str::<nostr_bbs_core::event::NostrEvent>(j).ok())
                .map(|e| e.pubkey.to_ascii_lowercase()),
            event_id: id,
        }),
        Err(e) => {
            fail(
                repo,
                case_id,
                &format!("case store unreadable before the pull request: {e}"),
            )
            .await;
            return PointOfUse::Failed;
        }
    };
    let answer = match &local_root {
        Some(root) => {
            let forward = repo.forum_forwards_for(case_id).await.ok().and_then(|f| {
                f.into_iter()
                    .find(|(id, _)| id.eq_ignore_ascii_case(&root.event_id))
                    .map(|(_, f)| f)
            });
            let admit_root = |ev: &nostr_bbs_core::event::NostrEvent| {
                admit_signed_decision(case_id, ev, None, Some(case), &journal, authority)
                    .map(|v| forum_confirmation::AdmittedRoot {
                        action: v.action,
                        signer: v.signer,
                        created_at: v.created_at,
                        request_signer: v.request_signer,
                    })
                    .map_err(|r| {
                        format!(
                            "the forum's decision {} is not admissible here: {} {}",
                            ev.id, r.code, r.error
                        )
                    })
            };
            forum_confirmation::ask_forum(
                forum,
                case_id,
                case,
                &admit_root,
                authority,
                root,
                forward.as_deref(),
            )
            .await
        }
        None => forum_confirmation::ForumAnswer {
            verdict: Err(ForumFailure::disagreement(
                "no signed, attributed approval is recorded here to confirm",
            )),
            chain: None,
        },
    };
    if let Some(chain) = &answer.chain {
        record_forum_links(repo, case_id, case, chain, authority).await;
    }
    match repo.confirm_in_force(case_id).await {
        Ok(true) => {}
        Ok(false) => {
            warn!("[Application] case {case_id}: the approval left force before the pull request was requested; stopped");
            return PointOfUse::Stopped;
        }
        Err(e) => {
            fail(
                repo,
                case_id,
                &format!("case store unreadable before the pull request: {e}"),
            )
            .await;
            return PointOfUse::Failed;
        }
    }
    match answer.verdict {
        Ok(None) => {
            info!(
                "[Application] case {case_id}: the forum confirms the approval in force; applying"
            );
            PointOfUse::Proceed
        }
        Ok(Some(note)) => {
            warn!("[Application] case {case_id}: {note}; applying");
            PointOfUse::ProceedApiOnly(note)
        }
        Err(failure) => {
            hold(repo, case_id, &failure, forum.health()).await;
            PointOfUse::Held(failure)
        }
    }
}

/// Record the verified supersessions of the forum's chain here, through the
/// relay intake's own path ([`crate::services::acsp::client::record_relayed_supersession`]);
/// already-recorded ones are replays. Failures are logged: the decision to
/// apply does not rest on them.
async fn record_forum_links(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    case: &EnrichmentProposal,
    chain: &forum_confirmation::VerifiedChain,
    authority: &DecisionAuthority,
) {
    for ev in &chain.supersessions {
        if let Err(e) = crate::services::acsp::client::record_relayed_supersession(
            repo,
            case_id,
            ev,
            Some(case),
            authority,
        )
        .await
        {
            warn!("[Application] case {case_id}: the forum's supersession {} was not recorded here: {e}", ev.id);
        }
    }
}

/// `applying → failed` with [`FORUM_UNCONFIRMED`], the class, the reason and
/// what happens next, logged at the level the class calls for (a
/// disagreement or an answer that does not verify at ERROR).
async fn hold(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    failure: &ForumFailure,
    health: Option<&ForumHealth>,
) {
    let log = repo.transitions_for(case_id).await.unwrap_or_default();
    let now = wall_ms();
    let streak = unconfirmed_streak(&log);
    let attempts = streak.all + 1;
    let plan = match failure.class {
        FailureClass::Unreachable => {
            let unreachable = streak.unreachable + 1;
            let first = streak.first_unreachable.unwrap_or(now);
            if now.saturating_sub(first) >= FORUM_RETRY_GIVE_UP.as_millis() as i64 {
                format!(
                    "STUCK: unreachable for {} h ({unreachable} tries); automatic tries stopped: the forum is probed \
                     every {} min and the case is released when it answers; check the forum (and {}), or retry (POST \
                     /api/broker/cases/{case_id}/retry) or re-propose",
                    (now - first) / 3_600_000,
                    FORUM_RETRY_MAX.as_secs() / 60,
                    forum_confirmation::FORUM_API_URL_ENV
                )
            } else {
                format!(
                    "tried again automatically in {} s (try {attempts})",
                    forum_retry_backoff(unreachable).as_secs()
                )
            }
        }
        FailureClass::NotConfigured => format!(
            "applying is disabled until this is corrected; the case does not count towards STUCK and is released by \
             itself when the forum accepts this server's requests (no retry needed; {})",
            forum_confirmation::FORUM_API_URL_ENV
        ),
        FailureClass::Disagreement => format!(
            "a person must look: the forum's verified record disagrees, so the case is not retried automatically; \
             retry (POST /api/broker/cases/{case_id}/retry) once the forum's record changes, or re-propose"
        ),
        FailureClass::NotHeld => format!(
            "the forum does not hold this decision; it is asked again every {} min and the case is released by itself \
             when the forum serves the decision (never applied before); after {} h it is shown as needing a person: \
             check {} points at the right forum, or re-propose",
            FORUM_RETRY_MAX.as_secs() / 60,
            FORUM_RETRY_GIVE_UP.as_secs() / 3600,
            forum_confirmation::FORUM_API_URL_ENV
        ),
        FailureClass::NotYetConsistent => format!(
            "the API is read again every {} min and the case is applied once it agrees with the relay (never before); \
             after {} h it is shown as needing a person: check that the forum projects its relay's decisions",
            FORUM_RETRY_MAX.as_secs() / 60,
            FORUM_RETRY_GIVE_UP.as_secs() / 3600
        ),
        FailureClass::InvalidResponse => {
            if let Some(h) = health {
                h.note_invalid(case_id, &failure.why);
            }
            format!(
                "possible tampering: what the forum served does not verify; tried again in {} min; check the forum and \
                 what answers at {}",
                FORUM_RETRY_MAX.as_secs() / 60,
                forum_confirmation::FORUM_API_URL_ENV
            )
        }
    };
    let reason = format!(
        "{FORUM_UNCONFIRMED} [{}] the forum did not confirm this case's approval, so it was not applied: {}; {plan}",
        failure.class.as_str(),
        failure.why
    );
    match failure.class {
        FailureClass::Disagreement | FailureClass::InvalidResponse => {
            log::error!("[Application] case {case_id} HELD: {reason}")
        }
        _ => warn!("[Application] case {case_id} HELD: {reason}"),
    }
    match repo.mark_application_failed(case_id, &reason).await {
        Ok(true) => {}
        Ok(false) => {
            warn!("[Application] case {case_id} was not applying; the hold was not recorded")
        }
        Err(e) => warn!("[Application] hold of {case_id} not recorded: {e}"),
    }
}

/// Each drive, before claiming: whether anything may be claimed now, having
/// released what may be tried again ([`release_unconfirmed_at`]).
///
/// While the forum cannot confirm anything because of the configuration,
/// nothing is claimed, so no case is moved to `failed` in a loop: a
/// fault from the environment (no or a refused `FORUM_API_URL`) stands until
/// a restart with a corrected setting; a fault the forum reported (its
/// refusal of this server's token, or no decisions route) is probed with one
/// read at most every [`FORUM_CONFIG_PROBE`], and clears when a read
/// succeeds. Cases held for it are then released without a retry per case.
pub(crate) async fn prepare_drive(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    forum: &impl forum_confirmation::ForumReader,
) -> bool {
    let now = wall_ms();
    if let Some(h) = forum.health() {
        if h.disabled().is_some() {
            if h.fault_is_permanent() {
                return false;
            }
            if h.probe_due(
                &format!("configuration:{prefix}"),
                now,
                FORUM_CONFIG_PROBE.as_millis() as i64,
            ) {
                if let Some(id) = probe_case(repo, prefix).await {
                    let _ = forum.decisions_page(&id, 0, 1).await;
                }
            }
            if h.disabled().is_some() {
                return false;
            }
        }
    }
    release_unconfirmed_at(repo, prefix, now, forum).await;
    true
}

/// A case of `prefix` to probe the forum with: one held for a configuration
/// fault, else one waiting to be applied.
async fn probe_case(repo: &SqliteEnrichmentRepository, prefix: &str) -> Option<String> {
    for case in cases_in(repo, prefix, CaseState::Failed).await {
        if let Ok(log) = repo.transitions_for(&case.case_id).await {
            if unconfirmed_plan(&log, wall_ms())
                .is_some_and(|p| p.class == FailureClass::NotConfigured)
            {
                return Some(case.case_id);
            }
        }
    }
    cases_in(repo, prefix, CaseState::Approved)
        .await
        .into_iter()
        .next()
        .map(|c| c.case_id)
}

/// Each drive, before claiming: every `failed` case under `prefix` that the
/// forum did not confirm and may be tried again goes back to `approved`
/// through the retry transition (as [`FORUM_RETRY_BY`]), when the store
/// would accept a retry ([`SqliteEnrichmentRepository::retry_refusal`]: an
/// approval still in force, its signed event kept, not re-proposed). Which
/// may be tried again, by class: `unreachable` once its back-off has run out,
/// and a STUCK one when a probe (a read only, every [`FORUM_RETRY_MAX`])
/// finds the forum answering; `invalid-response` and `not-yet-consistent`
/// every [`FORUM_RETRY_MAX`];
/// `not-configured` as soon as applying is enabled again; `disagreement`
/// never (a person). Returns the ids moved. `now_ms` is the clock (tests
/// drive it); [`prepare_drive`] runs it at the wall clock.
pub(crate) async fn release_unconfirmed_at(
    repo: &SqliteEnrichmentRepository,
    prefix: &str,
    now_ms: i64,
    forum: &impl forum_confirmation::ForumReader,
) -> Vec<String> {
    let health = forum.health();
    let enabled = health.is_none_or(|h| h.disabled().is_none());
    let probe_every = FORUM_RETRY_MAX.as_millis() as i64;
    let mut released = Vec::new();
    for case in cases_in(repo, prefix, CaseState::Failed).await {
        let id = case.case_id;
        let Ok(log) = repo.transitions_for(&id).await else {
            continue;
        };
        let Some(plan) = unconfirmed_plan(&log, now_ms) else {
            continue;
        };
        let due = match plan.class {
            FailureClass::NotConfigured => enabled,
            FailureClass::Disagreement => false,
            // Released only when a read (every 30 min) finds the forum holds
            // a decision on the case.
            FailureClass::NotHeld => {
                enabled
                    && now_ms - plan.last_at_ms >= probe_every
                    && health
                        .is_none_or(|h| h.probe_due(&format!("not-held:{id}"), now_ms, probe_every))
                    && match forum_confirmation::read_forum_view(forum, &id).await {
                        Ok(view) if !view.rows.is_empty() => {
                            info!("[Application] case {id}: the forum now holds a decision on it; released");
                            true
                        }
                        Ok(_) => false,
                        Err(f) => {
                            info!("[Application] case {id}: the forum could not be read: {f}");
                            false
                        }
                    }
            }
            FailureClass::InvalidResponse | FailureClass::NotYetConsistent => {
                enabled && plan.next_at_ms.is_some_and(|n| now_ms >= n)
            }
            FailureClass::Unreachable => match plan.next_at_ms {
                Some(n) => enabled && now_ms >= n,
                None => {
                    enabled
                        && now_ms - plan.last_at_ms >= probe_every
                        && health.is_none_or(|h| {
                            h.probe_due(&format!("stuck:{id}"), now_ms, probe_every)
                        })
                        && match forum_confirmation::read_forum_view(forum, &id).await {
                            Ok(_) => {
                                info!("[Application] case {id} was STUCK; the forum answers again, so it is released");
                                true
                            }
                            Err(f) => {
                                info!("[Application] case {id} is still STUCK: {f}");
                                false
                            }
                        }
                }
            },
        };
        if !due {
            continue;
        }
        match repo.retry_refusal(&id).await {
            Ok(None) => {}
            Ok(Some((code, why))) => {
                info!("[Application] case {id} is not tried again: {code}: {why}");
                continue;
            }
            Err(e) => {
                warn!("[Application] case {id}: retry check failed: {e}");
                continue;
            }
        }
        match repo.retry_application(&id, FORUM_RETRY_BY).await {
            Ok(true) => {
                info!(
                    "[Application] case {id}: asking the forum again (try {})",
                    plan.attempts + 1
                );
                released.push(id);
            }
            Ok(false) => {}
            Err(e) => warn!("[Application] case {id}: automatic retry not recorded: {e}"),
        }
    }
    released
}

/// The merge poll, for a case whose pull request is still open: ask the
/// forum, and when its VERIFIED outcome in force is no longer an approval,
/// record its links here, which marks the supersession `pending-review`
/// (the existing mark for "superseded after VisionClaw acted": nothing is
/// undone). Returns what a person must hear, once: when the case is newly
/// marked (a case already marked is not repeated every poll). A forum
/// that cannot be read changes nothing here; a chain that does not verify is
/// logged at WARN and counted (possible tampering).
pub(crate) async fn recheck_open_pull_request(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    forum: &impl forum_confirmation::ForumReader,
    authority: &DecisionAuthority,
) -> Option<String> {
    let case = repo.get(case_id).await.ok().flatten()?;
    let in_force = repo.outcome_in_force(case_id).await.ok().flatten()?;
    let root = repo
        .decisions_for(case_id)
        .await
        .ok()?
        .into_iter()
        .find(|d| {
            d.decision_event_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(&in_force.decision_event_id))
        })?;
    // The first-order decision was admitted when it was recorded; the
    // forum's must be that same signed event (its request is no longer
    // journaled once the case is elevating).
    let admit_root = |ev: &nostr_bbs_core::event::NostrEvent| {
        if !ev.id.eq_ignore_ascii_case(&in_force.decision_event_id) {
            return Err(format!(
                "the forum's decision on this case is {}, not {} recorded here",
                ev.id, in_force.decision_event_id
            ));
        }
        Ok(forum_confirmation::AdmittedRoot {
            action: root.outcome.clone(),
            signer: root.broker_pubkey.clone().unwrap_or_default(),
            created_at: root.decision_created_at_s.unwrap_or_default().max(0) as u64,
            request_signer: root.request_signer.clone().unwrap_or_default(),
        })
    };
    let view = match forum_confirmation::read_forum_view(forum, case_id).await {
        Ok(v) => v,
        Err(e) => {
            log::debug!("[Application] case {case_id}: open pull request not re-checked with the forum: {e}");
            return None;
        }
    };
    let chain = match forum_confirmation::verify_forum_view(
        case_id,
        &view,
        &admit_root,
        authority,
        &case,
    ) {
        Ok(c) => c,
        Err(e) => {
            if e.class == FailureClass::InvalidResponse {
                if let Some(h) = forum.health() {
                    h.note_invalid(case_id, &e.why);
                }
            }
            warn!("[Application] case {case_id}: the forum's chain did not verify for the merge poll (its pull request is still open): {e}");
            return None;
        }
    };
    if chain.in_force.permits_application() {
        return None;
    }
    let marked = |s: Vec<crate::adapters::sqlite_enrichment_repository::StoredSupersession>| {
        s.iter().any(|s| s.pending_review())
    };
    let before = repo
        .supersessions(Some(case_id))
        .await
        .ok()
        .is_some_and(marked);
    record_forum_links(repo, case_id, &case, &chain, authority).await;
    let after = repo
        .supersessions(Some(case_id))
        .await
        .ok()
        .is_some_and(marked);
    if before {
        log::debug!("[Application] case {case_id}: already marked pending-review; not repeated");
        return None;
    }
    Some(format!(
        "case {case_id}: its pull request is still open, but on the forum the outcome in force is now '{}' ({}, after \
         {} supersession(s)){}; nothing is undone: close or review the pull request \
         (GET /api/broker/decisions/superseded)",
        chain.in_force.outcome,
        chain.in_force.event_id,
        chain.in_force.depth,
        if after { ", marked pending-review" } else { ", and it could not be recorded here as pending-review" }
    ))
}
