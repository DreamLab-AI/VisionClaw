//! Property test of the case state machine (independent review 4).
//!
//! Random sequences of events are driven against the real store, through the
//! same calls the actors, the relay intake, the retry route and boot
//! reconciliation make: open, signed approve, signed reject, supersede by the
//! original signer and by a higher role (approve and reject both ways, on the
//! chain and as an off-chain sibling), claim, the pull request requested,
//! application failure, retry (the route's body), restart (a new process
//! marker and boot reconciliation), a late boot reconciliation in this same
//! process, expiry, re-proposal, the unsigned write-back route and a
//! decide-route write-back. After every step the invariants of
//! [`super::lifecycle`] are asserted (I1 to I5, plus: every logged transition
//! is in the table under its cause). A failing sequence is shrunk by removing
//! events while it still fails, and the shortest is printed.
//!
//! Independent review 6 added:
//!
//! * F2: a re-approval superseding the refusal in force (`Reinstate`), in any
//!   state, including the reviewer's sequence while `applying`. Invariant,
//!   judged from the raw rows rather than the store's own rule: once a
//!   case's chain has passed through a refusal it never moves into
//!   `applying` or `elevating`, reaches `elevated` only from an `elevating`
//!   entered before the refusal, and is never `approved` or `failed`.
//! * F3: a second successor of the decision signed BEFORE the first one
//!   (`SupersedeSiblingBackdated`), beside the later-signed sibling.
//!   Invariant: no decision or supersession has two recorded successors.
//! * F1: a case opened while the relay could not confirm the request
//!   (`OpenUnconfirmed`), each cycle's re-check with the relay answering
//!   held, not held then stored on re-send, refused, or unreachable
//!   (`Recheck`), and expiry in the running process (`CycleExpire`).
//!   Invariants: a pending case counts against the budget exactly when its
//!   request is bound and confirmed; an unconfirmed case records as many
//!   re-checks as the relay was unreachable and never reaches the bound
//!   while pending; a case closed at the bound is `publish_failed` saying the
//!   relay could not be reached, and may be re-proposed (I4); after a cycle's
//!   expiry no pending case past the TTL remains.
//! * F5: a restart under a clock 60 s behind every claim
//!   (`RestartClockBack`). Invariant: after any boot, no case is `applying`
//!   under a claim another process took.
//! * F7: a signed approval recorded without its signed event, as an earlier
//!   version did (`ApproveLegacy`). Invariant: a retry is accepted only for
//!   an approval whose signed event was kept; a refusal for that reason says
//!   to re-propose.
//! * F8: a row an earlier version left `applying` with no signed approval
//!   (`LegacyApplyingUnsigned`). Invariant: no transition is logged under the
//!   supersession cause on a case with no recorded supersession.
//! * F6: a restart whose boot reconciliation cannot read the store
//!   (`RestartBootFails`), then the actor's retry (`ReconcileRetry`); the
//!   claim, application and cycle events stand for the gated actor and do
//!   nothing while its gate is shut. Invariants: a boot that could not read
//!   the store reports failure (so the gate stays shut); the retried boot
//!   leaves no case `applying` under another process's claim.
//! * F11: the GitHub call of an application times out (`OpenPrTimesOut`),
//!   recorded as the actor records it. Invariant: the case is not left
//!   `applying`, and a `failed` case carries the timeout as its reason. The
//!   timeout itself is the HTTP client's (`github_pr_service`), tested there
//!   against a server that never answers; this test cannot see it.
//!
//! The seed is fixed for reproducibility; `LIFECYCLE_PROPERTY_SEED` overrides
//! it and `LIFECYCLE_PROPERTY_SEQUENCES` the number of sequences.

use std::collections::{BTreeMap, HashMap};

use nostr_sdk::prelude::Keys;
use rand::{rngs::StdRng, Rng, SeedableRng};

use super::lifecycle::{
    case_id_for_generation, generation_of, next_generation, transition_cause, CaseState, Cause,
    DecisionProvenance, ProcessMarker, UnsignedDecision,
};
use super::{
    EnrichmentProposal, EnrichmentStoreError, SqliteEnrichmentRepository, StoredDecision,
    StoredSupersession, SupersessionEffect,
};
use crate::services::github_pr_service::PrOwner;
use crate::services::signed_decision::test_support::verified;
use crate::services::signed_decision::ApproverLabel;

/// The subjects (base case ids) a sequence works on: two class elevations
/// and one decision elevation.
const BASES: [&str; 3] = ["vc-elev-prop-a", "vc-elev-prop-b", "vc-decelev-prop-c"];
const PREFIXES: [&str; 2] = ["vc-elev-", "vc-decelev-"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ev {
    Open(usize),
    Approve(usize),
    Reject(usize),
    /// The original signer supersedes the outcome in force (`true` = approve).
    SupersedeOriginal(usize, bool),
    /// A higher role, through the forum, supersedes the outcome in force.
    SupersedeHigher(usize, bool),
    /// A second successor of the decision itself (off the chain).
    SupersedeSibling(usize, bool),
    /// A re-approval superseding the refusal in force (independent review
    /// 6, F2): an approval brought back into force by a supersession.
    Reinstate(usize),
    /// A second successor of the decision signed BEFORE the first one
    /// (independent review 6, F3): a backdated sibling.
    SupersedeSiblingBackdated(usize, bool),
    Claim(usize),
    /// The application asks the store, then requests the pull request.
    OpenPr(usize),
    FailApplication(usize),
    Retry(usize),
    Restart,
    /// Independent review 6, F5: a restart under a clock 60 s behind every
    /// claim taken so far.
    RestartClockBack,
    LateReconcile,
    Expire(usize),
    Repropose(usize),
    WriteBackUnsigned(usize),
    WriteBackCommitted(usize),
    ResolvePr(usize, bool),
    /// Independent review 6, F6: a restart whose boot reconciliation cannot
    /// read the store (the case table is unreadable while it runs).
    RestartBootFails,
    /// Independent review 6, F6: the actor tries boot reconciliation again
    /// after its back-off.
    ReconcileRetry,
    /// Independent review 6, F11: the application asks the store, then the
    /// GitHub call times out.
    OpenPrTimesOut(usize),
    /// Independent review 6, F8: a row an earlier version left `applying`
    /// with no signed approval, as the next generation of the subject.
    LegacyApplyingUnsigned(usize),
    /// Independent review 6, F7: a signed, attributed approval recorded the
    /// way an earlier version did, without its signed event.
    ApproveLegacy(usize),
    /// Independent review 6, F1: a case opened while the relay could not
    /// confirm it holds the request (first proposal, or a re-proposal).
    OpenUnconfirmed(usize),
    /// One cycle's re-check of every unconfirmed request, the relay
    /// answering: 0 held, 1 not held then the re-send stored, 2 refused for
    /// good, 3 unreachable.
    Recheck(u8),
    /// One cycle's expiry in the running process, the clock past the TTL of
    /// every case open now.
    CycleExpire,
}

fn random_event(rng: &mut StdRng) -> Ev {
    let s = rng.gen_range(0..BASES.len());
    let b = rng.gen_bool(0.5);
    match rng.gen_range(0..31) {
        0 | 1 => Ev::Open(s),
        2 | 3 => Ev::Approve(s),
        4 => Ev::Reject(s),
        5 => Ev::SupersedeOriginal(s, b),
        6 | 7 => Ev::SupersedeHigher(s, b),
        8 => Ev::SupersedeSibling(s, b),
        9 | 10 => Ev::Claim(s),
        11 => Ev::OpenPr(s),
        12 => Ev::FailApplication(s),
        13 => Ev::Retry(s),
        14 => {
            if b {
                Ev::Restart
            } else {
                Ev::RestartClockBack
            }
        }
        15 => Ev::LateReconcile,
        16 => Ev::Expire(s),
        17 => Ev::Repropose(s),
        18 => {
            if b {
                Ev::WriteBackUnsigned(s)
            } else {
                Ev::WriteBackCommitted(s)
            }
        }
        19 => Ev::ResolvePr(s, b),
        20 => Ev::Reinstate(s),
        21 => Ev::SupersedeSiblingBackdated(s, b),
        22 => Ev::OpenUnconfirmed(s),
        // Unreachable twice as often, so the bound is reached.
        23 | 24 => Ev::Recheck(if b { 3 } else { rng.gen_range(0..3) }),
        25 => Ev::CycleExpire,
        26 => Ev::ApproveLegacy(s),
        27 => Ev::LegacyApplyingUnsigned(s),
        28 => Ev::OpenPrTimesOut(s),
        29 => Ev::RestartBootFails,
        _ => Ev::ReconcileRetry,
    }
}

/// What the test knows beside the store.
struct Model {
    marker: ProcessMarker,
    /// case id → id of the process that claimed it last.
    claimed_by: HashMap<String, String>,
    /// branch → the case whose pull request is on it.
    branches: HashMap<String, String>,
    counter: u64,
    agent: Keys,
    original: Keys,
    higher: Keys,
    /// The step being run.
    step: usize,
    /// case id → the step at which its chain first contained a refusal
    /// (judged by [`chain_has_refusal`], not by the store's own rule).
    refused_at: HashMap<String, usize>,
    /// case id → the step at which it entered `elevating`.
    elevating_at: HashMap<String, usize>,
    /// F1: case id → unreachable answers since its request was published
    /// unconfirmed, for every case the model believes unconfirmed.
    unconfirmed: HashMap<String, u32>,
    /// F1: cases closed because the relay could not be reached.
    closed_unreachable: Vec<String>,
    /// F6: the drive gate of this process's actors; claims, applications
    /// and the cycle run only while it is open.
    gate_open: bool,
    /// The store's file, for making it unreadable during a boot (F6).
    db: std::path::PathBuf,
}

impl Model {
    fn next_id(&mut self) -> String {
        self.counter += 1;
        format!("{:064x}", self.counter)
    }
}

fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn body() -> serde_json::Value {
    serde_json::json!({ "content": "# d", "draft": "# d", "target_path": "pages/p.md", "file_path": "d/p.md" })
}

async fn latest(repo: &SqliteEnrichmentRepository, base: &str) -> Option<EnrichmentProposal> {
    let prefix = PREFIXES.iter().find(|p| base.starts_with(*p)).unwrap();
    repo.cases_with_prefix(prefix)
        .await
        .unwrap()
        .into_iter()
        .filter(|p| generation_of(&p.case_id).0 == base)
        .max_by_key(|p| generation_of(&p.case_id).1)
}

async fn open(repo: &SqliteEnrichmentRepository, m: &mut Model, case_id: &str) -> Result<(), String> {
    open_as(repo, m, case_id, false).await
}

/// [`open`], the relay confirming the request or (F1) not.
async fn open_as(repo: &SqliteEnrichmentRepository, m: &mut Model, case_id: &str, unconfirmed: bool) -> Result<(), String> {
    repo.open_case(&EnrichmentProposal {
        case_id: case_id.into(),
        category: Some("knowledge_enrichment".into()),
        source_iri: None,
        proposal_json: body(),
        status: "pending".into(),
        created_at: 0,
        updated_at: 0,
    })
    .await
    .map_err(|e| format!("open {case_id}: {e}"))?;
    let request = m.next_id();
    let stamped = if unconfirmed {
        repo.stamp_unconfirmed_request(case_id, &request, "relay unreachable").await.unwrap()
    } else {
        repo.stamp_request(case_id, &request).await.unwrap()
    };
    if !stamped {
        return Err(format!("{case_id}: the request was not stamped"));
    }
    if unconfirmed {
        m.unconfirmed.insert(case_id.to_string(), 0);
    }
    Ok(())
}

async fn status(repo: &SqliteEnrichmentRepository, case_id: &str) -> String {
    repo.get(case_id).await.unwrap().unwrap().status
}

async fn supersede(
    repo: &SqliteEnrichmentRepository,
    m: &mut Model,
    case_id: &str,
    target: String,
    signer: String,
    approve: bool,
) {
    supersede_at(repo, m, case_id, target, signer, approve, false).await
}

/// [`supersede`], signed `backdated` well before every other supersession
/// of the sequence (still after the decision it names).
async fn supersede_at(
    repo: &SqliteEnrichmentRepository,
    m: &mut Model,
    case_id: &str,
    target: String,
    signer: String,
    approve: bool,
    backdated: bool,
) {
    m.counter += 1;
    let s = StoredSupersession {
        superseding_event_id: format!("{:064x}", m.counter),
        case_id: case_id.into(),
        superseded_event_id: target,
        superseded_outcome: String::new(),
        superseded_signer: None,
        signer,
        approver_label: Some("human".into()),
        action: if approve { "approve" } else { "reject" }.into(),
        reasoning: Some("second review".into()),
        signed_at_s: if backdated { now_s() - 100_000 + m.counter as i64 } else { now_s() + m.counter as i64 },
        recorded_at_ms: now_ms(),
        authority: "forum-higher-role".into(),
        effect: SupersessionEffect::Recorded,
        case_status: String::new(),
    };
    let _ = repo.record_supersession(&s).await;
}

/// Apply one event. `Err` is an invariant broken at this step.
async fn step(repo: &SqliteEnrichmentRepository, m: &mut Model, ev: Ev) -> Result<(), String> {
    let subject = |s: usize| BASES[s];
    let before = statuses(repo).await;
    match ev {
        Ev::Open(s) => {
            if latest(repo, subject(s)).await.is_none() {
                open(repo, m, subject(s)).await?;
            }
        }
        Ev::Repropose(s) => {
            let base = subject(s);
            let prefix = PREFIXES.iter().find(|p| base.starts_with(*p)).unwrap();
            let stored = repo.cases_with_prefix(prefix).await.unwrap();
            if let Ok(g) = next_generation(base, &stored) {
                open(repo, m, &case_id_for_generation(base, g)).await?;
            }
        }
        Ev::LegacyApplyingUnsigned(s) => {
            let base = subject(s);
            let prefix = PREFIXES.iter().find(|p| base.starts_with(*p)).unwrap();
            let stored = repo.cases_with_prefix(prefix).await.unwrap();
            if let Ok(g) = next_generation(base, &stored) {
                let mut body = body();
                body["request_event_id"] = serde_json::json!(m.next_id());
                repo.create_or_update(&EnrichmentProposal {
                    case_id: case_id_for_generation(base, g),
                    category: Some("knowledge_enrichment".into()),
                    source_iri: None,
                    proposal_json: body,
                    status: "applying".into(),
                    created_at: 0,
                    updated_at: 0,
                })
                .await
                .unwrap();
            }
        }
        Ev::ApproveLegacy(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let id = m.next_id();
                let _ = repo
                    .record_decision(&StoredDecision {
                        case_id: c.case_id.clone(),
                        outcome: "approve".into(),
                        attributed: true,
                        broker_pubkey: Some(m.original.public_key().to_hex()),
                        activity_urn: format!("urn:visionclaw:execution:legacy-{id}"),
                        decision_event_id: Some(id),
                        decision_created_at_s: Some(now_s()),
                        ..Default::default()
                    })
                    .await;
            }
        }
        Ev::Approve(s) | Ev::Reject(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let verb = if matches!(ev, Ev::Approve(_)) { "approve" } else { "reject" };
                let v = verified(&m.agent, &m.original, ApproverLabel::Human, &c.case_id, verb);
                let _ = repo
                    .record_signed_decision(&v, DecisionProvenance {
                        activity_urn: format!("urn:visionclaw:execution:{}", c.case_id),
                        ..Default::default()
                    })
                    .await;
            }
        }
        Ev::SupersedeOriginal(s, approve) | Ev::SupersedeHigher(s, approve) => {
            if let Some(c) = latest(repo, subject(s)).await {
                if let Some(f) = repo.outcome_in_force(&c.case_id).await.unwrap() {
                    let signer = if matches!(ev, Ev::SupersedeOriginal(..)) {
                        m.original.public_key().to_hex()
                    } else {
                        m.higher.public_key().to_hex()
                    };
                    supersede(repo, m, &c.case_id, f.event_id, signer, approve).await;
                }
            }
        }
        Ev::Reinstate(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                if let Some(f) = repo.outcome_in_force(&c.case_id).await.unwrap() {
                    if !f.is_approval() {
                        let signer = m.higher.public_key().to_hex();
                        supersede(repo, m, &c.case_id, f.event_id, signer, true).await;
                    }
                }
            }
        }
        Ev::SupersedeSibling(s, approve) | Ev::SupersedeSiblingBackdated(s, approve) => {
            if let Some(c) = latest(repo, subject(s)).await {
                if let Some(f) = repo.outcome_in_force(&c.case_id).await.unwrap() {
                    let signer = m.original.public_key().to_hex();
                    let back = matches!(ev, Ev::SupersedeSiblingBackdated(..));
                    supersede_at(repo, m, &c.case_id, f.decision_event_id, signer, approve, back).await;
                }
            }
        }
        Ev::Claim(s) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            if let Some(c) = latest(repo, subject(s)).await {
                if repo.claim_application_as(&c.case_id, &m.marker).await.unwrap() {
                    let f = repo.outcome_in_force(&c.case_id).await.unwrap();
                    if !f.as_ref().is_some_and(|f| f.permits_application()) {
                        return Err(format!("I1: {} claimed with {f:?} in force", c.case_id));
                    }
                    m.claimed_by.insert(c.case_id.clone(), m.marker.id.clone());
                }
            }
        }
        Ev::OpenPr(s) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            if let Some(c) = latest(repo, subject(s)).await {
                if repo.confirm_in_force(&c.case_id).await.unwrap() {
                    let f = repo.outcome_in_force(&c.case_id).await.unwrap();
                    if !f.as_ref().is_some_and(|f| f.permits_application()) {
                        return Err(format!("I2: a pull request requested for {} with {f:?} in force", c.case_id));
                    }
                    let branch = PrOwner::Case(c.case_id.clone()).branch();
                    if let Some(other) = m.branches.get(&branch).filter(|o| **o != c.case_id) {
                        return Err(format!("I3: {} would use {other}'s branch {branch}", c.case_id));
                    }
                    m.branches.insert(branch.clone(), c.case_id.clone());
                    let url = format!("https://github.com/o/r/pull/{}", m.branches.len());
                    if !repo.mark_elevating(&c.case_id, &url).await.unwrap() {
                        return Err(format!("{}: the opened pull request was not recorded", c.case_id));
                    }
                }
            }
        }
        Ev::OpenPrTimesOut(s) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            if let Some(c) = latest(repo, subject(s)).await {
                if repo.confirm_in_force(&c.case_id).await.unwrap() {
                    // What the actor records when the GitHub call gives up.
                    let reason = "pull request creation failed: Failed to get ref: GitHub did not answer \
                                  within 30 s (timed out); the outcome upstream may be unknown";
                    repo.mark_application_failed(&c.case_id, reason).await.unwrap();
                    let now = status(repo, &c.case_id).await;
                    if now == "applying" {
                        return Err(format!("F11: {} stayed applying after its GitHub call timed out", c.case_id));
                    }
                    if now == "failed" {
                        let t = repo.latest_transition_into(&c.case_id, CaseState::Failed).await.unwrap().unwrap();
                        if !t.reason.as_deref().is_some_and(|r| r.contains("timed out")) {
                            return Err(format!("F11: {} failed without the timeout as its reason: {t:?}", c.case_id));
                        }
                    }
                }
            }
        }
        Ev::FailApplication(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let _ = repo.mark_application_failed(&c.case_id, "no GitHub token").await.unwrap();
            }
        }
        Ev::Retry(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let (code, body) = crate::handlers::enrichment_proposals_handler::retry_application_body(
                    repo,
                    &c.case_id,
                    "admin",
                )
                .await;
                if code.is_success() {
                    let f = repo.outcome_in_force(&c.case_id).await.unwrap();
                    if !f.as_ref().is_some_and(|f| f.permits_application()) {
                        return Err(format!("I1: retry of {} accepted with {f:?} in force: {body}", c.case_id));
                    }
                    // F7: only an approval whose signed event was kept can be
                    // admitted again, so only that one is retried.
                    if !repo.signed_approval_event(&c.case_id).await.unwrap().is_some_and(|(_, j)| j.is_some()) {
                        return Err(format!("F7: retry of {} accepted for an approval that cannot be re-admitted", c.case_id));
                    }
                } else if body["code"] == "approval_not_readmittable"
                    && !body["error"].as_str().is_some_and(|e| e.contains("re-propose"))
                {
                    return Err(format!("F7: {} refused without saying to re-propose: {body}", c.case_id));
                }
            }
        }
        Ev::Restart | Ev::RestartClockBack => {
            let started = if ev == Ev::Restart { now_ms() + 1 } else { now_ms() - 60_000 };
            m.marker = ProcessMarker::fresh(started);
            for p in PREFIXES {
                crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker)
                    .await
                    .map_err(|e| format!("boot failed: {e}"))?;
            }
            m.gate_open = true;
            // F5: after boot no case is `applying` under another process's
            // claim, whatever this process's clock reads.
            for p in PREFIXES {
                for c in repo.cases_with_prefix(p).await.unwrap() {
                    if c.status == "applying" && m.claimed_by.get(&c.case_id) != Some(&m.marker.id) {
                        return Err(format!("F5: {} is still applying under another process's claim after boot", c.case_id));
                    }
                }
            }
        }
        Ev::RestartBootFails => {
            m.marker = ProcessMarker::fresh(now_ms() + 1);
            m.gate_open = false;
            let raw = rusqlite::Connection::open(&m.db).unwrap();
            raw.execute_batch("ALTER TABLE enrichment_proposals RENAME TO enrichment_proposals_away").unwrap();
            let mut reported = Vec::new();
            for p in PREFIXES {
                reported.push(crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker).await.is_ok());
            }
            raw.execute_batch("ALTER TABLE enrichment_proposals_away RENAME TO enrichment_proposals").unwrap();
            // F6: a boot that could not read the store says so, and the gate
            // stays shut (the actor opens it only on success).
            if reported.iter().any(|ok| *ok) {
                return Err("F6: a boot reconciliation that could not read the store reported success".into());
            }
        }
        Ev::ReconcileRetry => {
            if !m.gate_open {
                for p in PREFIXES {
                    crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker)
                        .await
                        .map_err(|e| format!("F6: the retried boot failed: {e}"))?;
                }
                m.gate_open = true;
                // The retry did what the failed boot could not.
                for p in PREFIXES {
                    for c in repo.cases_with_prefix(p).await.unwrap() {
                        if c.status == "applying" && m.claimed_by.get(&c.case_id) != Some(&m.marker.id) {
                            return Err(format!("F6: {} is still applying under another process's claim after the retried boot", c.case_id));
                        }
                    }
                }
            }
        }
        Ev::LateReconcile => {
            // Boot reconciliation running after this process already claimed
            // (the M1 race): nothing this process claimed may move.
            let mut mine = Vec::new();
            for (case, by) in &m.claimed_by {
                if *by == m.marker.id && status(repo, case).await == "applying" {
                    mine.push(case.clone());
                }
            }
            for p in PREFIXES {
                crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker)
                    .await
                    .map_err(|e| format!("boot failed: {e}"))?;
            }
            for case in mine {
                let now = status(repo, &case).await;
                if now != "applying" {
                    return Err(format!("I5: boot moved {case}, applied by this process, to {now}"));
                }
            }
        }
        Ev::OpenUnconfirmed(s) => {
            let base = subject(s);
            let prefix = PREFIXES.iter().find(|p| base.starts_with(*p)).unwrap();
            let stored = repo.cases_with_prefix(prefix).await.unwrap();
            if let Ok(g) = next_generation(base, &stored) {
                open_as(repo, m, &case_id_for_generation(base, g), true).await?;
            }
        }
        Ev::Recheck(answer) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            use crate::services::acsp::client::RequestCheck;
            for p in PREFIXES {
                let report = crate::actors::case_application::recheck_unconfirmed(repo, p, |_id| async move {
                    match answer {
                        0 | 1 => RequestCheck::Held,
                        2 => RequestCheck::Refused("forum rejected: blocked: case_held_by_another_request".into()),
                        _ => RequestCheck::Unreachable("connection refused".into()),
                    }
                })
                .await
                .map_err(|e| format!("F1: the re-check failed: {e}"))?;
                for id in report.confirmed.iter().chain(report.closed.iter().map(|(id, _)| id)) {
                    m.unconfirmed.remove(id);
                }
                for id in &report.unconfirmed {
                    *m.unconfirmed.get_mut(id).ok_or_else(|| format!("F1: {id} re-checked but never unconfirmed"))? += 1;
                }
                for (id, why) in &report.closed {
                    if answer == 3 {
                        if !why.contains("could not be reached") {
                            return Err(format!("F1: {id} closed at the bound without saying why: {why}"));
                        }
                        m.closed_unreachable.push(id.clone());
                    }
                }
            }
            // A case the model counted unconfirmed that left `pending` some
            // other way (a decision, expiry) is no longer re-checked.
            let mut gone = Vec::new();
            for id in m.unconfirmed.keys() {
                if status(repo, id).await != "pending" {
                    gone.push(id.clone());
                }
            }
            for id in gone {
                m.unconfirmed.remove(&id);
            }
        }
        Ev::CycleExpire => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            let later = now_s() + 15 * 24 * 60 * 60;
            for p in PREFIXES {
                crate::actors::case_application::expire_stale_pending(repo, p, later, 14 * 24 * 60 * 60, |c| c.created_at)
                    .await
                    .map_err(|e| format!("F1: expiry failed: {e}"))?;
            }
            let mut all = Vec::new();
            for p in PREFIXES {
                all.extend(repo.cases_with_prefix(p).await.unwrap());
            }
            if let Some(c) = all.iter().find(|c| c.status == "pending") {
                return Err(format!("F1: {} is still pending past the TTL in the running process", c.case_id));
            }
        }
        Ev::Expire(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let _ = repo.expire_if_pending(&c.case_id).await.unwrap();
            }
        }
        Ev::WriteBackUnsigned(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let before = status(repo, &c.case_id).await;
                let d = StoredDecision {
                    case_id: c.case_id.clone(),
                    outcome: "approve".into(),
                    activity_urn: format!("urn:visionclaw:execution:wb-{}", m.next_id()),
                    approver_label: Some("unsigned-administrative".into()),
                    writeback_triggered: true,
                    ..Default::default()
                };
                match repo.record_unsigned_decision(&d, UnsignedDecision::Administrative).await {
                    Err(EnrichmentStoreError::ElevationNeedsSignedDecision(_)) => {}
                    other => return Err(format!("the write-back route moved {}: {other:?}", c.case_id)),
                }
                if status(repo, &c.case_id).await != before {
                    return Err(format!("the write-back route changed {}", c.case_id));
                }
            }
        }
        Ev::WriteBackCommitted(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let activity = format!("urn:visionclaw:execution:{}", c.case_id);
                repo.mark_writeback_committed(&c.case_id, &activity, now_ms()).await.unwrap();
            }
        }
        Ev::ResolvePr(s, merged) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let _ = repo.resolve_pull_request(&c.case_id, merged).await.unwrap();
            }
        }
    }
    reinstatement_invariant(repo, m, &before).await?;
    invariants(repo, m).await
}

/// Whether the decision that decided `case_id` or any supersession on the
/// walk from it is not approval-class, judged here from the raw rows and
/// independently of [`super::lifecycle::OUTCOME_IN_FORCE_SQL`]: the root is
/// the case's signed decision; each step follows the successor of the
/// current link (there is one: see [`invariants`], F3). `None` when no
/// signed decision is recorded.
async fn chain_has_refusal(repo: &SqliteEnrichmentRepository, case_id: &str) -> Option<bool> {
    use super::status_for_outcome;
    let decisions = repo.decisions_for(case_id).await.unwrap();
    let root = decisions.iter().find(|d| d.decision_event_id.is_some())?;
    let sups = repo.supersessions(Some(case_id)).await.unwrap();
    let mut refused = status_for_outcome(&root.outcome) != "approved";
    let mut current = root.decision_event_id.clone().unwrap();
    for _ in 0..=sups.len() {
        let Some(next) = sups
            .iter()
            .filter(|s| s.superseded_event_id == current)
            .min_by(|a, b| {
                (a.recorded_at_ms, &a.superseding_event_id).cmp(&(b.recorded_at_ms, &b.superseding_event_id))
            })
        else {
            break;
        };
        refused |= status_for_outcome(&next.action) != "approved";
        current = next.superseding_event_id.clone();
    }
    Some(refused)
}

/// F2 (independent review 6): once a case's chain has passed through a
/// refusal it never moves into `applying` or `elevating`, and it reaches
/// `elevated` only from an `elevating` it entered before the refusal was
/// recorded; nor is it ever `approved` or `failed` (claimable or
/// retryable). `before` is every case's status before this step.
async fn reinstatement_invariant(
    repo: &SqliteEnrichmentRepository,
    m: &mut Model,
    before: &HashMap<String, String>,
) -> Result<(), String> {
    let mut all = Vec::new();
    for p in PREFIXES {
        all.extend(repo.cases_with_prefix(p).await.unwrap());
    }
    for c in &all {
        let moved = before.get(&c.case_id) != Some(&c.status);
        if moved && c.status == "elevating" {
            m.elevating_at.insert(c.case_id.clone(), m.step);
        }
        if let Some(&at) = m.refused_at.get(&c.case_id) {
            if moved && matches!(c.status.as_str(), "applying" | "elevating") {
                return Err(format!(
                    "F2: {} moved to {} after its chain passed through a refusal (step {at})",
                    c.case_id, c.status
                ));
            }
            if moved && c.status == "elevated" && m.elevating_at.get(&c.case_id).map_or(true, |e| *e >= at) {
                return Err(format!("F2: {} elevated from an elevating entered after the refusal", c.case_id));
            }
        }
        if chain_has_refusal(repo, &c.case_id).await == Some(true) {
            m.refused_at.entry(c.case_id.clone()).or_insert(m.step);
            if matches!(c.status.as_str(), "approved" | "failed") {
                return Err(format!("F2: {} is {} with a refusal on its chain", c.case_id, c.status));
            }
        }
    }
    Ok(())
}

/// Every case's status now.
async fn statuses(repo: &SqliteEnrichmentRepository) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for p in PREFIXES {
        for c in repo.cases_with_prefix(p).await.unwrap() {
            out.insert(c.case_id, c.status);
        }
    }
    out
}

/// The invariants, over the whole store.
async fn invariants(repo: &SqliteEnrichmentRepository, m: &Model) -> Result<(), String> {
    let mut all = Vec::new();
    for p in PREFIXES {
        all.extend(repo.cases_with_prefix(p).await.unwrap());
    }
    for c in &all {
        let state = CaseState::parse(&c.status).ok_or_else(|| format!("{} has status {}", c.case_id, c.status))?;
        // I1: a case that may be claimed (approved) or retried (failed) has
        // an approval from a signed, attributed decision in force.
        if matches!(state, CaseState::Approved | CaseState::Failed) {
            let f = repo.outcome_in_force(&c.case_id).await.unwrap();
            if !f.as_ref().is_some_and(|f| f.permits_application()) {
                return Err(format!("I1: {} is {state} with {f:?} in force", c.case_id));
            }
        }
        // Every logged transition is in the table, under its cause.
        for t in repo.transitions_for(&c.case_id).await.unwrap() {
            let Some(from) = t.from_status.as_deref() else { continue };
            let (f, to) = (CaseState::parse(from).unwrap(), CaseState::parse(&t.to_status).unwrap());
            let cause = transition_cause(f, to);
            if cause.map(Cause::as_str) != Some(t.cause.as_str()) {
                return Err(format!("{}: logged {from} -> {} ({}) is not in the table", c.case_id, t.to_status, t.cause));
            }
        }
        // I2/I3: a case that entered `elevating` did so through a pull request
        // on its own branch (the model's map) or a recorded legacy URL.
        if matches!(state, CaseState::Elevating | CaseState::Elevated | CaseState::Abandoned) {
            let branch = PrOwner::Case(c.case_id.clone()).branch();
            if m.branches.get(&branch) != Some(&c.case_id) {
                return Err(format!("I3: {} is {state} with no pull request on its own branch", c.case_id));
            }
        }
    }
    // F1 (independent review 6): a pending case counts against the open-case
    // budget exactly when it is bound and the relay confirmed its request;
    // an unconfirmed one has been re-checked fewer times than the bound and
    // no more often than the relay was unreachable.
    for c in &all {
        if c.status != "pending" {
            continue;
        }
        let model = m.unconfirmed.get(&c.case_id);
        let counts = super::lifecycle::counts_against_budget(c);
        if counts == model.is_some() {
            return Err(format!("F1: {} counts against the budget: {counts}; unconfirmed: {model:?}", c.case_id));
        }
        let checks = super::lifecycle::unconfirmed_checks(c);
        if checks != model.copied() {
            return Err(format!("F1: {} records {checks:?} re-checks; the relay was unreachable {model:?} times", c.case_id));
        }
        if checks.is_some_and(|n| n >= crate::actors::case_application::UNCONFIRMED_CHECK_LIMIT) {
            return Err(format!("F1: {} is still pending after {checks:?} re-checks", c.case_id));
        }
    }
    // A case closed at the bound is `publish_failed`, saying so, and its
    // subject may be proposed again.
    for id in &m.closed_unreachable {
        let Some(c) = all.iter().find(|c| &c.case_id == id) else { continue };
        if c.status != "publish_failed" {
            return Err(format!("F1: {id} closed at the bound is {}", c.status));
        }
    }
    // F8 (independent review 6): a transition logged under the supersession
    // cause is backed by a recorded supersession of that case.
    for c in &all {
        let logged = repo.transitions_for(&c.case_id).await.unwrap();
        if logged.iter().any(|t| t.cause == Cause::Supersession.as_str())
            && repo.supersessions(Some(&c.case_id)).await.unwrap().is_empty()
        {
            return Err(format!("F8: {} logged a supersession that was never recorded", c.case_id));
        }
    }
    // F3 (independent review 6): no decision or supersession has two
    // recorded successors, whatever the signed dates.
    for c in &all {
        let sups = repo.supersessions(Some(&c.case_id)).await.unwrap();
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
        for s in &sups {
            if let Some(first) = seen.insert(&s.superseded_event_id, &s.superseding_event_id) {
                return Err(format!(
                    "F3: {} has two successors of {} recorded: {first} and {}",
                    c.case_id, s.superseded_event_id, s.superseding_event_id
                ));
            }
        }
    }
    // I3: branches are one per case.
    let mut by_branch: BTreeMap<String, &str> = BTreeMap::new();
    for c in &all {
        if let Some(other) = by_branch.insert(PrOwner::Case(c.case_id.clone()).branch(), &c.case_id) {
            return Err(format!("I3: {} and {other} share a branch", c.case_id));
        }
    }
    // I4: the latest case of every subject either has an exit or is
    // terminal; terminal permits re-proposal except `elevated`.
    for base in BASES {
        let Some(c) = latest(repo, base).await else { continue };
        let state = CaseState::parse(&c.status).unwrap();
        let reproposable = next_generation(base, &all).is_ok();
        let ok = match state {
            CaseState::Elevated => !reproposable,
            s if s.is_terminal() || s == CaseState::Failed => reproposable,
            s => super::lifecycle::TRANSITIONS.iter().any(|(f, _, _)| *f == s),
        };
        if !ok {
            return Err(format!("I4: {} is {state}; re-proposable: {reproposable}", c.case_id));
        }
    }
    Ok(())
}

/// Run one sequence on a fresh store. `Err((step index, message))`.
async fn run(events: &[Ev]) -> Result<(), (usize, String)> {
    let dir = tempfile::tempdir().unwrap();
    let repo = SqliteEnrichmentRepository::open(&dir.path().join("enrichment.sqlite3"))
        .await
        .unwrap();
    let mut m = Model {
        marker: ProcessMarker::fresh(now_ms()),
        gate_open: true,
        db: dir.path().join("enrichment.sqlite3"),
        claimed_by: HashMap::new(),
        branches: HashMap::new(),
        counter: 0,
        agent: Keys::generate(),
        original: Keys::generate(),
        higher: Keys::generate(),
        step: 0,
        refused_at: HashMap::new(),
        elevating_at: HashMap::new(),
        unconfirmed: HashMap::new(),
        closed_unreachable: Vec::new(),
    };
    for (i, ev) in events.iter().enumerate() {
        m.step = i;
        step(&repo, &mut m, *ev).await.map_err(|e| (i, e))?;
    }
    Ok(())
}

/// Shrink a failing sequence: drop events one at a time while it still
/// fails, until no single removal keeps it failing.
async fn shrink(mut events: Vec<Ev>) -> (Vec<Ev>, String) {
    let mut message = run(&events).await.unwrap_err().1;
    let mut i = 0;
    while i < events.len() {
        let mut shorter = events.clone();
        shorter.remove(i);
        match run(&shorter).await {
            Err((_, msg)) => {
                events = shorter;
                message = msg;
            }
            Ok(()) => i += 1,
        }
    }
    (events, message)
}

/// The sequences the reviewer replayed, always run first.
fn reviewer_sequences() -> Vec<Vec<Ev>> {
    vec![
        // H1 path 1: approve, claim, fail, a higher role rejects, retry, claim, PR.
        vec![
            Ev::Open(0), Ev::Approve(0), Ev::Claim(0), Ev::FailApplication(0),
            Ev::SupersedeHigher(0, false), Ev::Retry(0), Ev::Claim(0), Ev::OpenPr(0),
        ],
        // H1 path 2: a decide-route approval written back, superseded, claimed.
        vec![
            Ev::Open(1), Ev::Approve(1), Ev::WriteBackCommitted(1),
            Ev::SupersedeHigher(1, false), Ev::Claim(1), Ev::OpenPr(1),
        ],
        // M1: claimed at boot, then reconciliation in the same process.
        vec![Ev::Open(2), Ev::Approve(2), Ev::Claim(2), Ev::LateReconcile, Ev::OpenPr(2)],
        // A supersession while applying, then the application's next step.
        vec![Ev::Open(0), Ev::Approve(0), Ev::Claim(0), Ev::SupersedeHigher(0, false), Ev::OpenPr(0), Ev::Retry(0)],
        // A restart interrupts an application; retry; re-proposal.
        vec![
            Ev::Open(0), Ev::Approve(0), Ev::Claim(0), Ev::Restart, Ev::Retry(0), Ev::Claim(0),
            Ev::OpenPr(0), Ev::ResolvePr(0, false), Ev::Repropose(0), Ev::Approve(0),
        ],
        // Review 6, F2: approve, claim, a higher role's reject, a
        // re-approval superseding that reject while `applying`, then the
        // application's next step: never applied.
        vec![
            Ev::Open(0), Ev::Approve(0), Ev::Claim(0), Ev::SupersedeHigher(0, false), Ev::Reinstate(0),
            Ev::OpenPr(0), Ev::Retry(0), Ev::Claim(0), Ev::OpenPr(0),
        ],
        // The same from `approved` and from `failed`.
        vec![Ev::Open(1), Ev::Approve(1), Ev::SupersedeHigher(1, false), Ev::Reinstate(1), Ev::Claim(1), Ev::OpenPr(1)],
        vec![
            Ev::Open(2), Ev::Approve(2), Ev::Claim(2), Ev::FailApplication(2), Ev::SupersedeHigher(2, false),
            Ev::Reinstate(2), Ev::Retry(2), Ev::Claim(2), Ev::OpenPr(2), Ev::Repropose(2),
        ],
        // Review 6, F3: a higher role's reject while `applying`, then the
        // original approver's sibling approval of the same decision,
        // backdated: refused, so the reject stays in force.
        vec![
            Ev::Open(0), Ev::Approve(0), Ev::Claim(0), Ev::SupersedeHigher(0, false),
            Ev::SupersedeSiblingBackdated(0, true), Ev::OpenPr(0),
        ],
        // Review 6, F1: a relay outage while proposing. Five unconfirmed
        // cases hold no budget; the relay stays unreachable for the bound;
        // each closes `publish_failed` and may be proposed again.
        vec![
            Ev::OpenUnconfirmed(0), Ev::OpenUnconfirmed(1), Ev::OpenUnconfirmed(2), Ev::Recheck(3), Ev::Recheck(3),
            Ev::Recheck(3), Ev::Recheck(3), Ev::Recheck(3), Ev::Recheck(3), Ev::Repropose(0), Ev::Approve(0),
        ],
        // …the relay held one (a decision arrives), confirms another after
        // a "not held" and a re-send, refuses a third; then expiry runs in
        // the running process.
        vec![
            Ev::OpenUnconfirmed(0), Ev::Approve(0), Ev::OpenUnconfirmed(1), Ev::Recheck(3), Ev::Recheck(1),
            Ev::OpenUnconfirmed(2), Ev::Recheck(2), Ev::Repropose(2), Ev::CycleExpire, Ev::Repropose(1),
        ],
        // Review 6, F5: a claim, then a restart under a clock that stepped
        // back; the interrupted case is failed and can be retried.
        vec![Ev::Open(0), Ev::Approve(0), Ev::Claim(0), Ev::RestartClockBack, Ev::Retry(0), Ev::Claim(0), Ev::OpenPr(0)],
        // Review 6, F7: a legacy approval, claimed, failed, then retried.
        vec![Ev::Open(1), Ev::ApproveLegacy(1), Ev::Claim(1), Ev::FailApplication(1), Ev::Retry(1), Ev::Repropose(1)],
        // Review 6, F8: a legacy `applying` row with no signed approval, at
        // boot and on a failed application.
        vec![Ev::LegacyApplyingUnsigned(0), Ev::Restart, Ev::Repropose(0)],
        vec![Ev::LegacyApplyingUnsigned(1), Ev::FailApplication(1), Ev::Repropose(1)],
        // Review 6, F11: a GitHub call times out; retry; the pull request opens.
        vec![Ev::Open(2), Ev::Approve(2), Ev::Claim(2), Ev::OpenPrTimesOut(2), Ev::Retry(2), Ev::Claim(2), Ev::OpenPr(2)],
        // Review 6, F6: a claim, a restart whose boot cannot read the store
        // (nothing is claimed meanwhile), then the retried boot.
        vec![
            Ev::Open(0), Ev::Approve(0), Ev::Claim(0), Ev::RestartBootFails, Ev::Claim(0), Ev::OpenPr(0),
            Ev::ReconcileRetry, Ev::Retry(0), Ev::Claim(0), Ev::OpenPr(0),
        ],
        // L2: an off-chain sibling never overrides the chain.
        vec![
            Ev::Open(1), Ev::Approve(1), Ev::SupersedeOriginal(1, true), Ev::SupersedeSibling(1, false),
            Ev::Claim(1), Ev::OpenPr(1),
        ],
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn random_event_sequences_keep_every_lifecycle_invariant() {
    let seed: u64 = std::env::var("LIFECYCLE_PROPERTY_SEED")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0x5eed_2026_1221);
    let sequences: usize = std::env::var("LIFECYCLE_PROPERTY_SEQUENCES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    let mut rng = StdRng::seed_from_u64(seed);
    let mut all = reviewer_sequences();
    for _ in 0..sequences {
        let len = rng.gen_range(5..40);
        all.push((0..len).map(|_| random_event(&mut rng)).collect());
    }
    let total = all.len();
    let mut steps = 0usize;
    for (n, events) in all.into_iter().enumerate() {
        steps += events.len();
        if let Err((at, msg)) = run(&events).await {
            let (minimal, why) = shrink(events.clone()).await;
            panic!(
                "sequence {n} (seed {seed:#x}) broke an invariant at step {at}: {msg}\n\
                 shrunk to {} event(s): {minimal:?}\n  -> {why}",
                minimal.len()
            );
        }
    }
    eprintln!("lifecycle property: {total} sequences, {steps} events, seed {seed:#x}: all invariants held");
}
