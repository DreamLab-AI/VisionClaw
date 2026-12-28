//! Property test of the case state machine.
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
//! Added on 2026-12-21:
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
//! Added later that day (and replaced the oracles it named as
//! self-fulfilling with ones computed from the raw rows):
//!
//! * I1 is judged by [`independent_permits`] (the signed decision and every
//!   link of its chain read from the raw rows, plus any refused sibling of a
//!   link), not by the store's `permits_application`.
//! * N1: the budget is judged against the model's own record of which cases
//!   it bound to a request, not by the marker. `Recheck(seed, advance)`
//!   answers PER REQUEST (held, not held then stored, refused, unreachable,
//!   or not re-sendable from this server) and moves a virtual clock on by
//!   `advance` × 10 min; the model counts each case's checks and elapsed
//!   time itself, never reading the report, and asserts each case is closed
//!   exactly when the window AND the minimum checks have both passed, with a
//!   reason that says it was unconfirmed at the bound and is classed as a
//!   transport failure, and that a refusal-free closure never says "not
//!   taken".
//! * N2: supersessions refused as a second successor are kept as the intake
//!   keeps them; `ParkSibling` parks siblings (received in one order, one of
//!   them backdated) and `Settle` settles them as the intake does. Invariants:
//!   siblings that disagree in class count as a refusal on the chain (so the
//!   F2 invariant forbids applying them), and the recorded successor of a
//!   decision is the first one DELIVERED, whatever the signed dates.
//! * N3: a legacy `approved` row with a pull-request URL in its body, and a
//!   legacy `elevating` row with none, each appearing before a boot (the
//!   gate shut). Invariants: the first is never `superseded` or `expired`;
//!   the second never ends `failed` with a refusal in force (I1).
//! * N4: a link whose action contains U+001F (`SupersedeCrafted`), judged by
//!   the raw action.
//! * Item 5: a row with an unreadable body (`MalformedRow`); every boot must
//!   still succeed.
//!
//! Point-of-use confirmation added a FORUM VIEW
//! beside the local store: the forum's own chain of each case, which may
//! differ from the local one. Every decision and supersession the sequence
//! publishes reaches the forum by its rules (one first-order decision per
//! case, one successor per decision); `ForumOnlySupersede` is one the
//! subscription never delivered (missed at boot, after a reconnect, past a
//! page limit, in a lag, lost to a store error); `ApproveNotForwarded` is a
//! decide-route approval the forum refused to store (a
//! divergence). `OpenPr` runs the actor's sequence: the forum's chain is
//! judged by the production rule ([`crate::services::acsp::forum_confirmation::judge`]
//! over [`super::lifecycle::outcome_in_force_of_chain`]), its links are
//! recorded here as the actor records them, then the store's own check; a
//! case the forum did not confirm is held (`failed`, `forum_unconfirmed:`)
//! and `AutoRelease` is the drive's automatic retry of it. Invariant, judged
//! by the model's own walk of the forum view (not by the store or the
//! statement): nothing reaches `elevating` unless the forum's first-order
//! decision is the approval recorded here and every outcome on the forum's
//! chain is approval-class; and an automatic retry is accepted only as I1
//! allows.
//!
//! The seed is fixed for reproducibility; `LIFECYCLE_PROPERTY_SEED` overrides
//! it and `LIFECYCLE_PROPERTY_SEQUENCES` the number of sequences.

use std::collections::{BTreeMap, HashMap, HashSet};

use nostr_sdk::prelude::Keys;
use rand::{rngs::StdRng, Rng, SeedableRng};

use super::lifecycle::{
    case_id_for_generation, generation_of, next_generation, transition_cause, CaseState, Cause,
    DecisionProvenance, ProcessMarker, UnsignedDecision,
};
use super::{
    EnrichmentProposal, EnrichmentStoreError, ParkedSupersession, SqliteEnrichmentRepository,
    StoredDecision, StoredSupersession, SupersessionEffect, SupersessionOutcome,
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
    /// A second successor of the decision signed BEFORE the first one:
    /// a backdated sibling.
    SupersedeSiblingBackdated(usize, bool),
    Claim(usize),
    /// The application asks the store, then requests the pull request.
    OpenPr(usize),
    FailApplication(usize),
    Retry(usize),
    Restart,
    /// A restart under a clock 60 s behind every
    /// claim taken so far.
    RestartClockBack,
    LateReconcile,
    Expire(usize),
    Repropose(usize),
    WriteBackUnsigned(usize),
    WriteBackCommitted(usize),
    ResolvePr(usize, bool),
    /// A restart whose boot reconciliation cannot
    /// read the store (the case table is unreadable while it runs).
    RestartBootFails,
    /// The actor tries boot reconciliation again
    /// after its back-off.
    ReconcileRetry,
    /// The application asks the store, then the
    /// GitHub call times out.
    OpenPrTimesOut(usize),
    /// The application waits and keeps its approval.
    Hold(usize),
    /// The text is not published: the case closes for its subject to be
    /// proposed anew.
    Anew(usize),
    /// A row an earlier version left `applying`
    /// with no signed approval, as the next generation of the subject.
    LegacyApplyingUnsigned(usize),
    /// A signed, attributed approval recorded the
    /// way an earlier version did, without its signed event.
    ApproveLegacy(usize),
    /// A case opened while the relay could not
    /// confirm it holds the request (first proposal, or a re-proposal).
    OpenUnconfirmed(usize),
    /// One cycle's re-check of every unconfirmed request,
    /// after the virtual clock moved on `advance` × 10 min. The relay's
    /// answer, by `seed`: 0-63 unreachable for every request; 64-95 every
    /// request not re-sendable from this server; 96-127 held for every
    /// request; 128-159 refused for good; 160-255 mixed, per request (held,
    /// not held then stored on re-send, refused, unreachable, not
    /// re-sendable).
    Recheck(u8, u8),
    /// A supersession of the outcome in force whose signed
    /// action contains U+001F (`approve\u{1f}approve`), recorded as the store
    /// would record one the intake let through.
    SupersedeCrafted(usize),
    /// A supersession of the case's decision parked as the
    /// intake parks one received before its target (approve or reject;
    /// backdated or not). Received in the order the events run.
    ParkSibling(usize, bool, bool),
    /// The intake settles the parked supersessions.
    Settle,
    /// A legacy `approved` row an earlier version left with
    /// the pull request it opened in its body, and a signed approval kept
    /// without its event; a new process starts (the gate shut until boot).
    LegacyApprovedWithPr(usize),
    /// A legacy `elevating` row with no pull request recorded,
    /// and a signed approval; a new process starts (the gate shut).
    LegacyElevatingNoPr(usize),
    /// A row whose body cannot be read.
    MalformedRow,
    /// One cycle's expiry in the running process, the clock past the TTL of
    /// every case open now.
    CycleExpire,
    /// A higher role supersedes the outcome in force ON
    /// THE FORUM (`true` = approve); the subscription never delivers it.
    ForumOnlySupersede(usize, bool),
    /// A signed approval
    /// recorded here through the decide route whose forward the forum
    /// refused; the forum never holds it.
    ApproveNotForwarded(usize),
    /// The drive's automatic retry of every case the
    /// forum did not confirm, its back-off run out.
    AutoRelease,
    /// As `OpenPr`, but recording the forum's links here
    /// fails (a store error), so only the forum's verdict stands between the
    /// case and its pull request.
    OpenPrUnrecorded(usize),
    /// A higher role supersedes the outcome in force on the forum while this
    /// server is down (`true` = approve): the relay holds it, and the next
    /// boot's catch-up reads it back before the gate opens.
    SignedWhileDown(usize, bool),
    /// A new process whose store reconciliation succeeds and whose relay
    /// catch-up does not: the gate stays shut until a later boot or retry.
    RestartRelayDown,
    /// A second successor an earlier version refused and kept in the inbox
    /// without moving its case (`true` = approve); a new process starts.
    LegacyRefusedSibling(usize, bool),
}

fn random_event(rng: &mut StdRng) -> Ev {
    let s = rng.gen_range(0..BASES.len());
    let b = rng.gen_bool(0.5);
    match rng.gen_range(0..53) {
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
        // Unreachable often, the clock moving 0, 10 or 30 minutes, so both
        // halves of the bound are reached.
        23 | 24 => Ev::Recheck(
            if b {
                rng.gen_range(0..64)
            } else {
                rng.gen_range(64..=255)
            },
            [0u8, 1, 3][rng.gen_range(0..3)],
        ),
        25 => Ev::CycleExpire,
        26 => Ev::ApproveLegacy(s),
        27 => Ev::LegacyApplyingUnsigned(s),
        28 => Ev::OpenPrTimesOut(s),
        29 => Ev::RestartBootFails,
        30 => Ev::ReconcileRetry,
        31 => Ev::SupersedeCrafted(s),
        32 | 33 => Ev::ParkSibling(s, b, rng.gen_bool(0.5)),
        34 => Ev::Settle,
        35 => Ev::LegacyApprovedWithPr(s),
        36 => Ev::LegacyElevatingNoPr(s),
        37 => Ev::MalformedRow,
        38 | 39 => Ev::ForumOnlySupersede(s, b),
        40 => Ev::ApproveNotForwarded(s),
        41 | 42 => Ev::OpenPrUnrecorded(s),
        43 | 44 => Ev::Hold(s),
        45 | 46 => Ev::Anew(s),
        47 => Ev::AutoRelease,
        48 | 49 => Ev::SignedWhileDown(s, b),
        50 => Ev::RestartRelayDown,
        _ => Ev::LegacyRefusedSibling(s, b),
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
    /// F1/N1: case id → (the real clock just before its request was stamped
    /// unconfirmed, relay checks since), for every case the model believes
    /// unconfirmed. Counted by the model from the answers it gave.
    unconfirmed: HashMap<String, (i64, u32)>,
    /// N1: case id → the request id the model bound it to (every case the
    /// model opened); the budget oracle.
    requests: HashMap<String, String>,
    /// N1: how far the virtual clock of the re-checks runs ahead of the real
    /// one.
    offset_ms: i64,
    /// N1: cases the model expects closed at the bound, and whether the last
    /// answer was "unreachable" (else "not re-sendable").
    closed_at_bound: Vec<(String, bool)>,
    /// N2: every supersession delivered to the intake, in the order it was
    /// received: (superseding id, superseded id).
    delivered: Vec<(String, String)>,
    /// N2: the delivered supersessions the store has processed (recorded,
    /// or refused as a second successor).
    processed: HashSet<String>,
    /// N3: legacy `approved` rows with a pull request in their body.
    legacy_pr: HashSet<String>,
    /// N3: legacy `elevating` rows with no pull request (exempt from I3).
    legacy_elevating: HashSet<String>,
    /// F6: the drive gate of this process's actors; claims, applications
    /// and the cycle run only while it is open.
    gate_open: bool,
    /// The store's file, for making it unreadable during a boot (F6).
    db: std::path::PathBuf,
    /// The forum's own chain of each case, as the forum
    /// stored it: (event id, the link it supersedes or `None` for the
    /// first-order decision, action), in the order stored.
    forum: HashMap<String, Vec<(String, Option<String>, String)>>,
    /// Supersessions signed while the server was down, not yet read back.
    while_down: Vec<StoredSupersession>,
    /// Cases given a legacy refused sibling: an earlier version left their
    /// status as it was, which this code does not rewrite. They still may
    /// not move towards application.
    legacy_sibling: HashSet<String>,
}

impl Model {
    fn next_id(&mut self) -> String {
        self.counter += 1;
        format!("{:064x}", self.counter)
    }

    /// The forum takes a published 31403 by its own rules: a first-order
    /// decision only on an undecided case, a supersession only of a link it
    /// holds that has no successor yet.
    fn forum_take(&mut self, case_id: &str, id: &str, target: Option<&str>, action: &str) {
        let chain = self.forum.entry(case_id.to_string()).or_default();
        let takes = match target {
            None => !chain.iter().any(|(_, t, _)| t.is_none()),
            Some(t) => {
                chain.iter().any(|(held, _, _)| held == t)
                    && !chain
                        .iter()
                        .any(|(_, parent, _)| parent.as_deref() == Some(t))
            }
        };
        if takes {
            chain.push((
                id.to_string(),
                target.map(str::to_string),
                action.to_string(),
            ));
        }
    }

    /// The forum's chain of `case_id`, first-order decision first, walked
    /// from it successor by successor.
    fn forum_chain(&self, case_id: &str) -> Vec<(String, Option<String>, String)> {
        let Some(all) = self.forum.get(case_id) else {
            return Vec::new();
        };
        let Some(root) = all.iter().find(|(_, t, _)| t.is_none()) else {
            return Vec::new();
        };
        let mut chain = vec![root.clone()];
        while let Some(next) = all
            .iter()
            .find(|(_, t, _)| t.as_deref() == Some(chain.last().unwrap().0.as_str()))
        {
            chain.push(next.clone());
        }
        chain
    }
}

/// The model's own judgement of the forum view, independent of the store and
/// of THE statement: the forum's first-order decision is `local_root`, and
/// every outcome on the forum's chain, read whole, is approval-class.
fn forum_oracle(m: &Model, case_id: &str, local_root: Option<&str>) -> bool {
    use super::status_for_outcome;
    let chain = m.forum_chain(case_id);
    let Some((root, _, _)) = chain.first() else {
        return false;
    };
    local_root == Some(root.as_str())
        && chain
            .iter()
            .all(|(_, _, a)| status_for_outcome(a) == "approved")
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

async fn open(
    repo: &SqliteEnrichmentRepository,
    m: &mut Model,
    case_id: &str,
) -> Result<(), String> {
    open_as(repo, m, case_id, false).await
}

/// [`open`], the relay confirming the request or (F1) not.
async fn open_as(
    repo: &SqliteEnrichmentRepository,
    m: &mut Model,
    case_id: &str,
    unconfirmed: bool,
) -> Result<(), String> {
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
    let before_stamp = now_ms();
    let stamped = if unconfirmed {
        repo.stamp_unconfirmed_request(case_id, &request, "relay unreachable")
            .await
            .unwrap()
    } else {
        repo.stamp_request(case_id, &request).await.unwrap()
    };
    if !stamped {
        return Err(format!("{case_id}: the request was not stamped"));
    }
    m.requests.insert(case_id.to_string(), request);
    if unconfirmed {
        m.unconfirmed.insert(case_id.to_string(), (before_stamp, 0));
    }
    Ok(())
}

/// The signed event of a supersession as the intake keeps it: its content
/// names the action.
fn event_json(id: &str, action: &str) -> String {
    serde_json::json!({
        "id": id,
        "kind": 31403,
        "content": serde_json::json!({ "action": action, "reasoning": "second review" }).to_string(),
    })
    .to_string()
}

/// The action a kept event names, read from the raw JSON.
fn action_of(event_json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(event_json).ok()?;
    let c: serde_json::Value = serde_json::from_str(v.get("content")?.as_str()?).ok()?;
    Some(c.get("action")?.as_str()?.to_string())
}

/// Hand `s` to the store as the relay intake does: record it, or, refused as
/// a second successor, keep the refusal with the signed event.
async fn deliver(
    repo: &SqliteEnrichmentRepository,
    m: &mut Model,
    s: StoredSupersession,
    received_at_ms: i64,
) {
    match repo.record_supersession(&s).await {
        Ok(SupersessionOutcome::Recorded(_)) => {
            m.processed.insert(s.superseding_event_id.clone());
        }
        Err(EnrichmentStoreError::SecondSuccessor(why)) => {
            m.processed.insert(s.superseding_event_id.clone());
            let parked = ParkedSupersession {
                superseding_event_id: s.superseding_event_id.clone(),
                case_id: s.case_id.clone(),
                superseded_event_id: s.superseded_event_id.clone(),
                event_json: event_json(&s.superseding_event_id, &s.action),
                signed_at_s: s.signed_at_s,
                received_at_ms,
                state: super::lifecycle::AWAITING_TARGET.into(),
                reason: None,
            };
            repo.refuse_supersession(&parked, &why).await.unwrap();
        }
        _ => {}
    }
}

/// Settle the parked supersessions in the store's order, as the intake
/// does after recording a decision and the actor before any claim.
async fn settle(repo: &SqliteEnrichmentRepository, m: &mut Model) {
    for p in repo.settleable_supersessions().await.unwrap() {
        let s = StoredSupersession {
            superseding_event_id: p.superseding_event_id.clone(),
            case_id: p.case_id.clone(),
            superseded_event_id: p.superseded_event_id.clone(),
            superseded_outcome: String::new(),
            superseded_signer: None,
            signer: m.original.public_key().to_hex(),
            approver_label: Some("human".into()),
            action: action_of(&p.event_json).unwrap_or_default(),
            reasoning: Some("second review".into()),
            signed_at_s: p.signed_at_s,
            recorded_at_ms: now_ms(),
            authority: "original-signer".into(),
            effect: SupersessionEffect::Recorded,
            case_status: String::new(),
        };
        deliver(repo, m, s, p.received_at_ms).await;
    }
}

/// The second half of a boot, after the store's own reconciliation: what was
/// signed while the server was down is read back from the relay and run
/// through the intake, in signed order, and only then does the gate open.
/// Whatever names a decision this store holds must have been taken in,
/// recorded or refused.
async fn catch_up(repo: &SqliteEnrichmentRepository, m: &mut Model) -> Result<(), String> {
    for s in std::mem::take(&mut m.while_down) {
        let (case_id, id, target) = (
            s.case_id.clone(),
            s.superseding_event_id.clone(),
            s.superseded_event_id.clone(),
        );
        record_delivered(repo, m, s).await;
        let decisions = repo.decisions_for(&case_id).await.unwrap();
        let recorded = repo.supersessions(Some(&case_id)).await.unwrap();
        let known = decisions
            .iter()
            .any(|d| d.decision_event_id.as_deref() == Some(target.as_str()))
            || recorded.iter().any(|r| r.superseding_event_id == target);
        let taken = recorded.iter().any(|r| r.superseding_event_id == id)
            || repo
                .supersession_inbox(Some("refused"))
                .await
                .unwrap()
                .iter()
                .any(|r| r.superseding_event_id == id);
        if known && !taken {
            return Err(format!(
                "boot: {id} on {case_id}, signed while down, was not taken in by the catch-up"
            ));
        }
    }
    m.gate_open = true;
    Ok(())
}

/// The actor's sequence immediately before the pull request (the
/// redesign of 2026-12-21, `case_application::confirm_at_point_of_use`), over the model's
/// forum view: the forum's chain judged by the production rule; its links
/// that the store lacks recorded as the actor records them; the store's own
/// check; a case the forum did not confirm held. True when the pull request
/// may be requested; then the forum oracle must agree (`Err` otherwise).
/// `record` false: recording the forum's links here fails.
async fn point_of_use(
    repo: &SqliteEnrichmentRepository,
    m: &mut Model,
    case_id: &str,
    record: bool,
) -> Result<bool, String> {
    use super::lifecycle::{outcome_in_force_of_chain, ChainLink};
    use crate::services::acsp::forum_confirmation::{judge, VerifiedChain};
    if status(repo, case_id).await != "applying" {
        return Ok(repo.confirm_in_force(case_id).await.unwrap());
    }
    let local_root = repo
        .signed_approval_event(case_id)
        .await
        .unwrap()
        .map(|(id, _)| id);
    let chain = m.forum_chain(case_id);
    let links: Vec<ChainLink> = chain
        .iter()
        .map(|(id, target, action)| ChainLink {
            event_id: id.clone(),
            target: target.clone(),
            action: action.clone(),
            signed_at_s: 0,
        })
        .collect();
    let verdict = match (
        outcome_in_force_of_chain(case_id, &serde_json::json!({}), &links).unwrap(),
        &local_root,
    ) {
        (Some(in_force), Some(root)) => judge(
            &VerifiedChain {
                links,
                supersessions: Vec::new(),
                in_force,
            },
            root,
            None,
        )
        .map_err(|f| f.why),
        (None, _) => Err("the forum holds no decision on this case".to_string()),
        (_, None) => Err("no signed, attributed approval is recorded here".to_string()),
    };
    // The forum's links the store lacks are recorded as the actor records
    // them (the subscription's own path).
    let known: HashSet<String> = repo
        .supersessions(Some(case_id))
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.superseding_event_id)
        .chain(
            repo.supersession_inbox(None)
                .await
                .unwrap()
                .into_iter()
                .map(|p| p.superseding_event_id),
        )
        .collect();
    for (id, target, action) in chain.iter().skip(1) {
        if !record || known.contains(id) {
            continue;
        }
        let s = StoredSupersession {
            superseding_event_id: id.clone(),
            case_id: case_id.into(),
            superseded_event_id: target.clone().unwrap_or_default(),
            superseded_outcome: String::new(),
            superseded_signer: None,
            signer: m.higher.public_key().to_hex(),
            approver_label: Some("human".into()),
            action: action.clone(),
            reasoning: Some("forum".into()),
            signed_at_s: now_s(),
            recorded_at_ms: now_ms(),
            authority: "forum-higher-role".into(),
            effect: SupersessionEffect::Recorded,
            case_status: String::new(),
        };
        record_delivered(repo, m, s).await;
    }
    if !repo.confirm_in_force(case_id).await.unwrap() {
        return Ok(false);
    }
    match verdict {
        Ok(()) => {
            if !forum_oracle(m, case_id, local_root.as_deref()) {
                return Err(format!(
                    "a pull request requested for {case_id} although the forum's chain {:?} does not put \
                     the approval {local_root:?} in force",
                    m.forum_chain(case_id)
                ));
            }
            Ok(true)
        }
        Err(why) => {
            let reason = format!(
                "{} {why}; tried again automatically",
                crate::actors::case_application::FORUM_UNCONFIRMED
            );
            repo.mark_application_failed(case_id, &reason)
                .await
                .unwrap();
            Ok(false)
        }
    }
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
        signed_at_s: if backdated {
            now_s() - 100_000 + m.counter as i64
        } else {
            now_s() + m.counter as i64
        },
        recorded_at_ms: now_ms(),
        authority: "forum-higher-role".into(),
        effect: SupersessionEffect::Recorded,
        case_status: String::new(),
    };
    m.forum_take(
        case_id,
        &s.superseding_event_id,
        Some(&s.superseded_event_id),
        &s.action,
    );
    record_delivered(repo, m, s).await
}

/// A supersession delivered live: anything parked is settled first (the
/// intake settles after every recorded decision, so parked siblings never
/// wait behind a later delivery), then it is handed to the store.
async fn record_delivered(repo: &SqliteEnrichmentRepository, m: &mut Model, s: StoredSupersession) {
    settle(repo, m).await;
    m.delivered.push((
        s.superseding_event_id.clone(),
        s.superseded_event_id.clone(),
    ));
    deliver(repo, m, s, now_ms()).await;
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
                        decision_event_id: Some(id.clone()),
                        decision_created_at_s: Some(now_s()),
                        ..Default::default()
                    })
                    .await;
                m.forum_take(&c.case_id, &id, None, "approve");
            }
        }
        Ev::Approve(s) | Ev::Reject(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let verb = if matches!(ev, Ev::Approve(_)) {
                    "approve"
                } else {
                    "reject"
                };
                let v = verified(
                    &m.agent,
                    &m.original,
                    ApproverLabel::Human,
                    &c.case_id,
                    verb,
                );
                let _ = repo
                    .record_signed_decision(
                        &v,
                        DecisionProvenance {
                            activity_urn: format!("urn:visionclaw:execution:{}", c.case_id),
                            ..Default::default()
                        },
                    )
                    .await;
                m.forum_take(&c.case_id, &v.event_id, None, verb);
            }
        }
        Ev::ApproveNotForwarded(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let v = verified(
                    &m.agent,
                    &m.original,
                    ApproverLabel::Human,
                    &c.case_id,
                    "approve",
                );
                let _ = repo
                    .record_signed_decision(
                        &v,
                        DecisionProvenance {
                            activity_urn: format!("urn:visionclaw:execution:{}", c.case_id),
                            ..Default::default()
                        },
                    )
                    .await;
            }
        }
        Ev::ForumOnlySupersede(s, approve) => {
            if let Some(c) = latest(repo, subject(s)).await {
                if let Some((tip, _, _)) = m.forum_chain(&c.case_id).last().cloned() {
                    let id = m.next_id();
                    m.forum_take(
                        &c.case_id,
                        &id,
                        Some(&tip),
                        if approve { "approve" } else { "reject" },
                    );
                }
            }
        }
        Ev::AutoRelease => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            // The back-off has run out for every held case (30 min at most).
            for p in PREFIXES {
                for id in crate::actors::case_application::release_unconfirmed_at(
                    repo,
                    p,
                    now_ms() + 31 * 60_000,
                    &AnsweringForum,
                )
                .await
                {
                    if !independent_permits(repo, &id).await {
                        let f = repo.outcome_in_force(&id).await.unwrap();
                        return Err(format!(
                            "I1: automatic retry of {id} accepted with {f:?} in force"
                        ));
                    }
                }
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
                    supersede_at(
                        repo,
                        m,
                        &c.case_id,
                        f.decision_event_id,
                        signer,
                        approve,
                        back,
                    )
                    .await;
                }
            }
        }
        Ev::Claim(s) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            // The actor settles parked supersessions before any claim.
            settle(repo, m).await;
            if let Some(c) = latest(repo, subject(s)).await {
                if repo
                    .claim_application_as(&c.case_id, &m.marker)
                    .await
                    .unwrap()
                {
                    if !independent_permits(repo, &c.case_id).await {
                        let f = repo.outcome_in_force(&c.case_id).await.unwrap();
                        return Err(format!("I1: {} claimed with {f:?} in force", c.case_id));
                    }
                    m.claimed_by.insert(c.case_id.clone(), m.marker.id.clone());
                }
            }
        }
        Ev::OpenPr(s) | Ev::OpenPrUnrecorded(s) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            if let Some(c) = latest(repo, subject(s)).await {
                if point_of_use(repo, m, &c.case_id, matches!(ev, Ev::OpenPr(_))).await? {
                    if !independent_permits(repo, &c.case_id).await {
                        let f = repo.outcome_in_force(&c.case_id).await.unwrap();
                        return Err(format!(
                            "I2: a pull request requested for {} with {f:?} in force",
                            c.case_id
                        ));
                    }
                    let branch = PrOwner::Case(c.case_id.clone()).branch();
                    if let Some(other) = m.branches.get(&branch).filter(|o| **o != c.case_id) {
                        return Err(format!(
                            "I3: {} would use {other}'s branch {branch}",
                            c.case_id
                        ));
                    }
                    m.branches.insert(branch.clone(), c.case_id.clone());
                    let url = format!("https://github.com/o/r/pull/{}", m.branches.len());
                    if !repo.mark_elevating(&c.case_id, &url).await.unwrap() {
                        return Err(format!(
                            "{}: the opened pull request was not recorded",
                            c.case_id
                        ));
                    }
                }
            }
        }
        Ev::OpenPrTimesOut(s) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            if let Some(c) = latest(repo, subject(s)).await {
                if point_of_use(repo, m, &c.case_id, true).await? {
                    // What the actor records when the GitHub call gives up.
                    let reason =
                        "pull request creation failed: Failed to get ref: GitHub did not answer \
                                  within 30 s (timed out); the outcome upstream may be unknown";
                    repo.mark_application_failed(&c.case_id, reason)
                        .await
                        .unwrap();
                    let now = status(repo, &c.case_id).await;
                    if now == "applying" {
                        return Err(format!(
                            "F11: {} stayed applying after its GitHub call timed out",
                            c.case_id
                        ));
                    }
                    if now == "failed" {
                        let t = repo
                            .latest_transition_into(&c.case_id, CaseState::Failed)
                            .await
                            .unwrap()
                            .unwrap();
                        if !t.reason.as_deref().is_some_and(|r| r.contains("timed out")) {
                            return Err(format!(
                                "F11: {} failed without the timeout as its reason: {t:?}",
                                c.case_id
                            ));
                        }
                    }
                }
            }
        }
        Ev::FailApplication(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let _ = repo
                    .mark_application_failed(&c.case_id, "no GitHub token")
                    .await
                    .unwrap();
            }
        }
        Ev::Hold(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let _ = repo.hold_application(&c.case_id, "waits").await.unwrap();
            }
        }
        Ev::Anew(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let moved = repo.close_to_propose_anew(&c.case_id, "anew").await;
                if moved.unwrap() {
                    let refusal = repo.retry_refusal(&c.case_id).await.unwrap();
                    assert!(refusal.is_some(), "{c:?}");
                }
            }
        }
        Ev::Retry(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let (code, body) =
                    crate::handlers::enrichment_proposals_handler::retry_application_body(
                        repo, &c.case_id, "admin",
                    )
                    .await;
                if code.is_success() {
                    if !independent_permits(repo, &c.case_id).await {
                        let f = repo.outcome_in_force(&c.case_id).await.unwrap();
                        return Err(format!(
                            "I1: retry of {} accepted with {f:?} in force: {body}",
                            c.case_id
                        ));
                    }
                    // F7: only an approval whose signed event was kept can be
                    // admitted again, so only that one is retried.
                    if !repo
                        .signed_approval_event(&c.case_id)
                        .await
                        .unwrap()
                        .is_some_and(|(_, j)| j.is_some())
                    {
                        return Err(format!(
                            "F7: retry of {} accepted for an approval that cannot be re-admitted",
                            c.case_id
                        ));
                    }
                } else if body["code"] == "approval_not_readmittable"
                    && !body["error"]
                        .as_str()
                        .is_some_and(|e| e.contains("re-propose"))
                {
                    return Err(format!(
                        "F7: {} refused without saying to re-propose: {body}",
                        c.case_id
                    ));
                }
            }
        }
        Ev::Restart | Ev::RestartClockBack => {
            let started = if ev == Ev::Restart {
                now_ms() + 1
            } else {
                now_ms() - 60_000
            };
            m.marker = ProcessMarker::fresh(started);
            for p in PREFIXES {
                crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker)
                    .await
                    .map_err(|e| format!("boot failed: {e}"))?;
            }
            catch_up(repo, m).await?;
            // F5: after boot no case is `applying` under another process's
            // claim, whatever this process's clock reads.
            for p in PREFIXES {
                for c in repo.cases_with_prefix(p).await.unwrap() {
                    if c.status == "applying" && m.claimed_by.get(&c.case_id) != Some(&m.marker.id)
                    {
                        return Err(format!(
                            "F5: {} is still applying under another process's claim after boot",
                            c.case_id
                        ));
                    }
                }
            }
        }
        Ev::RestartBootFails => {
            m.marker = ProcessMarker::fresh(now_ms() + 1);
            m.gate_open = false;
            let raw = rusqlite::Connection::open(&m.db).unwrap();
            raw.execute_batch(
                "ALTER TABLE enrichment_proposals RENAME TO enrichment_proposals_away",
            )
            .unwrap();
            let mut reported = Vec::new();
            for p in PREFIXES {
                reported.push(
                    crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker)
                        .await
                        .is_ok(),
                );
            }
            raw.execute_batch(
                "ALTER TABLE enrichment_proposals_away RENAME TO enrichment_proposals",
            )
            .unwrap();
            // F6: a boot that could not read the store says so, and the gate
            // stays shut (the actor opens it only on success).
            if reported.iter().any(|ok| *ok) {
                return Err(
                    "F6: a boot reconciliation that could not read the store reported success"
                        .into(),
                );
            }
        }
        Ev::ReconcileRetry => {
            if !m.gate_open {
                for p in PREFIXES {
                    crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker)
                        .await
                        .map_err(|e| format!("F6: the retried boot failed: {e}"))?;
                }
                catch_up(repo, m).await?;
                // The retry did what the failed boot could not.
                for p in PREFIXES {
                    for c in repo.cases_with_prefix(p).await.unwrap() {
                        if c.status == "applying"
                            && m.claimed_by.get(&c.case_id) != Some(&m.marker.id)
                        {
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
                    return Err(format!(
                        "I5: boot moved {case}, applied by this process, to {now}"
                    ));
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
        Ev::Recheck(seed, advance) => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            use crate::actors::case_application::{
                recheck_unconfirmed_at, CLOSED_AT_BOUND, UNCONFIRMED_CHECK_LIMIT,
                UNCONFIRMED_WINDOW,
            };
            use crate::services::acsp::client::{
                publish_refusal_class, recheck_unsendable, RequestCheck,
            };
            m.offset_ms += i64::from(advance) * 600_000;
            let now = now_ms() + m.offset_ms;
            // The relay's answer to one request, by the seed (the model's
            // own rule; the store never sees it).
            let answer_of = move |request: &str| -> u8 {
                match seed {
                    0..=63 => 3,
                    64..=95 => 4,
                    96..=127 => 0,
                    128..=159 => 2,
                    _ => {
                        let h = request.bytes().fold(u32::from(seed), |a, b| {
                            a.wrapping_mul(31).wrapping_add(u32::from(b))
                        });
                        (h % 5) as u8
                    }
                }
            };
            // A case that left `pending` some other way (a decision, expiry)
            // is no longer re-checked.
            let mut gone = Vec::new();
            for id in m.unconfirmed.keys() {
                if status(repo, id).await != "pending" {
                    gone.push(id.clone());
                }
            }
            for id in gone {
                m.unconfirmed.remove(&id);
            }
            for p in PREFIXES {
                recheck_unconfirmed_at(repo, p, now, |request| async move {
                    match answer_of(&request) {
                        0 | 1 => RequestCheck::Held,
                        2 => RequestCheck::Refused(
                            "forum rejected: blocked: case_held_by_another_request".into(),
                        ),
                        3 => RequestCheck::Unreachable("connection refused".into()),
                        _ => recheck_unsendable(
                            None,
                            "the signed request is not in this server's request journal".into(),
                        ),
                    }
                })
                .await
                .map_err(|e| format!("F1: the re-check failed: {e}"))?;
            }
            // What the model expects of each case, from the answer it gave,
            // its own count and its own clock.
            let window = UNCONFIRMED_WINDOW.as_millis() as i64;
            for (id, (since, checks)) in m.unconfirmed.clone() {
                let request = m.requests.get(&id).cloned().unwrap_or_default();
                let c = repo.get(&id).await.unwrap().unwrap();
                let reason = repo
                    .transitions_for(&id)
                    .await
                    .unwrap()
                    .pop()
                    .and_then(|t| t.reason)
                    .unwrap_or_default();
                let marker_checks = c.proposal_json["request_unconfirmed"]["checks"]
                    .as_u64()
                    .map(|n| n as u32);
                match answer_of(&request) {
                    0 | 1 => {
                        if c.status != "pending" || marker_checks.is_some() {
                            return Err(format!(
                                "F1: {id} held by the relay is {} with marker {marker_checks:?}",
                                c.status
                            ));
                        }
                        m.unconfirmed.remove(&id);
                    }
                    2 => {
                        if c.status != "publish_failed" || !reason.contains("not taken") {
                            return Err(format!(
                                "F1: {id} refused by the relay is {}: {reason}",
                                c.status
                            ));
                        }
                        m.unconfirmed.remove(&id);
                    }
                    a => {
                        let checks = checks + 1;
                        let at_bound = checks >= UNCONFIRMED_CHECK_LIMIT && now - since >= window;
                        if at_bound {
                            if c.status != "publish_failed"
                                || !reason.contains(CLOSED_AT_BOUND)
                                || reason.contains("not taken")
                                || publish_refusal_class(&reason) != "transport"
                            {
                                return Err(format!(
                                    "N1: {id} should have closed at the bound ({checks} checks, {} min): {} — {reason}",
                                    (now - since) / 60_000,
                                    c.status
                                ));
                            }
                            m.closed_at_bound.push((id.clone(), a == 3));
                            m.unconfirmed.remove(&id);
                        } else {
                            if c.status != "pending" {
                                return Err(format!(
                                    "N1: {id} closed before the bound ({checks} checks, {} min): {reason}",
                                    (now - since) / 60_000
                                ));
                            }
                            m.unconfirmed.insert(id.clone(), (since, checks));
                        }
                    }
                }
            }
        }
        Ev::CycleExpire => {
            if !m.gate_open {
                return invariants(repo, m).await;
            }
            let later = now_s() + 15 * 24 * 60 * 60;
            for p in PREFIXES {
                crate::actors::case_application::expire_stale_pending(
                    repo,
                    p,
                    later,
                    14 * 24 * 60 * 60,
                    |c| c.created_at,
                )
                .await
                .map_err(|e| format!("F1: expiry failed: {e}"))?;
            }
            let mut all = Vec::new();
            for p in PREFIXES {
                all.extend(repo.cases_with_prefix(p).await.unwrap());
            }
            if let Some(c) = all.iter().find(|c| c.status == "pending") {
                return Err(format!(
                    "F1: {} is still pending past the TTL in the running process",
                    c.case_id
                ));
            }
        }
        Ev::Expire(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let _ = repo.expire_if_pending(&c.case_id).await.unwrap();
            }
        }
        Ev::SupersedeCrafted(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                if let Some(f) = repo.outcome_in_force(&c.case_id).await.unwrap() {
                    m.counter += 1;
                    let crafted = StoredSupersession {
                        superseding_event_id: format!("{:064x}", m.counter),
                        case_id: c.case_id.clone(),
                        superseded_event_id: f.event_id,
                        superseded_outcome: String::new(),
                        superseded_signer: None,
                        signer: m.original.public_key().to_hex(),
                        approver_label: Some("human".into()),
                        action: "approve\u{1f}approve".into(),
                        reasoning: Some("crafted".into()),
                        signed_at_s: now_s() + m.counter as i64,
                        recorded_at_ms: now_ms(),
                        authority: "original-signer".into(),
                        effect: SupersessionEffect::Recorded,
                        case_status: String::new(),
                    };
                    m.forum_take(
                        &c.case_id,
                        &crafted.superseding_event_id,
                        Some(&crafted.superseded_event_id),
                        &crafted.action,
                    );
                    record_delivered(repo, m, crafted).await;
                }
            }
        }
        Ev::ParkSibling(s, approve, backdated) => {
            if let Some(c) = latest(repo, subject(s)).await {
                if let Some(f) = repo.outcome_in_force(&c.case_id).await.unwrap() {
                    m.counter += 1;
                    let id = format!("{:064x}", m.counter);
                    let action = if approve { "approve" } else { "reject" };
                    let parked = ParkedSupersession {
                        superseding_event_id: id.clone(),
                        case_id: c.case_id.clone(),
                        superseded_event_id: f.decision_event_id.clone(),
                        event_json: event_json(&id, action),
                        signed_at_s: if backdated {
                            now_s() - 100_000 + m.counter as i64
                        } else {
                            now_s() + m.counter as i64
                        },
                        received_at_ms: now_ms() + m.counter as i64,
                        state: super::lifecycle::AWAITING_TARGET.into(),
                        reason: None,
                    };
                    m.forum_take(&c.case_id, &id, Some(&f.decision_event_id), action);
                    if repo.park_supersession(&parked).await.unwrap() {
                        m.delivered.push((id, f.decision_event_id));
                    }
                }
            }
        }
        Ev::Settle => settle(repo, m).await,
        Ev::LegacyApprovedWithPr(s) | Ev::LegacyElevatingNoPr(s) => {
            let base = subject(s);
            let prefix = PREFIXES.iter().find(|p| base.starts_with(*p)).unwrap();
            let stored = repo.cases_with_prefix(prefix).await.unwrap();
            if let Ok(g) = next_generation(base, &stored) {
                let case_id = case_id_for_generation(base, g);
                let with_pr = matches!(ev, Ev::LegacyApprovedWithPr(_));
                let mut body = body();
                body["request_event_id"] = serde_json::json!(m.next_id());
                if with_pr {
                    body["pr_url"] = serde_json::json!(format!(
                        "https://github.com/o/r/pull/legacy-{}",
                        m.counter
                    ));
                }
                repo.create_or_update(&EnrichmentProposal {
                    case_id: case_id.clone(),
                    category: Some("knowledge_enrichment".into()),
                    source_iri: None,
                    proposal_json: body,
                    status: if with_pr { "approved" } else { "elevating" }.into(),
                    created_at: 0,
                    updated_at: 0,
                })
                .await
                .unwrap();
                // A signed approval as an earlier version kept it: without
                // its event for the pull-request row, with it for the other.
                let id = m.next_id();
                repo.record_unapplied_decision(&StoredDecision {
                    case_id: case_id.clone(),
                    outcome: "approve".into(),
                    attributed: true,
                    broker_pubkey: Some(m.original.public_key().to_hex()),
                    activity_urn: format!("urn:visionclaw:execution:legacy-{id}"),
                    decision_event_id: Some(id.clone()),
                    decision_created_at_s: Some(now_s()),
                    ..Default::default()
                })
                .await
                .unwrap();
                m.forum_take(&case_id, &id, None, "approve");
                if with_pr {
                    // That pull request is on the case's own branch (I3).
                    m.branches
                        .insert(PrOwner::Case(case_id.clone()).branch(), case_id.clone());
                    m.legacy_pr.insert(case_id);
                } else {
                    m.legacy_elevating.insert(case_id);
                }
                // The data of an earlier version is met by a new process,
                // whose gate is shut until its boot reconciliation.
                m.marker = ProcessMarker::fresh(now_ms() + 1);
                m.gate_open = false;
            }
        }
        Ev::SignedWhileDown(s, approve) => {
            if let Some(c) = latest(repo, subject(s)).await {
                if let Some((target, _, _)) = m.forum_chain(&c.case_id).last().cloned() {
                    let id = m.next_id();
                    let action = if approve { "approve" } else { "reject" };
                    m.forum_take(&c.case_id, &id, Some(&target), action);
                    let signed_at_s = now_s() + m.counter as i64;
                    m.while_down.push(StoredSupersession {
                        superseding_event_id: id,
                        case_id: c.case_id.clone(),
                        superseded_event_id: target,
                        superseded_outcome: String::new(),
                        superseded_signer: None,
                        signer: m.higher.public_key().to_hex(),
                        approver_label: Some("human".into()),
                        action: action.into(),
                        reasoning: Some("second review".into()),
                        signed_at_s,
                        recorded_at_ms: now_ms(),
                        authority: "forum-higher-role".into(),
                        effect: SupersessionEffect::Recorded,
                        case_status: String::new(),
                    });
                }
            }
        }
        Ev::RestartRelayDown => {
            m.marker = ProcessMarker::fresh(now_ms() + 1);
            m.gate_open = false;
            for p in PREFIXES {
                crate::actors::case_application::reconcile_at_boot_as(repo, p, &m.marker)
                    .await
                    .map_err(|e| format!("boot failed: {e}"))?;
            }
        }
        Ev::LegacyRefusedSibling(s, approve) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let recorded = repo.supersessions(Some(&c.case_id)).await.unwrap();
                // A second successor needs a first one.
                if let Some(first) = recorded.first() {
                    let id = m.next_id();
                    let action = if approve { "approve" } else { "reject" };
                    rusqlite::Connection::open(&m.db)
                        .unwrap()
                        .execute(
                            "INSERT INTO enrichment_supersession_inbox
                                 (superseding_event_id, case_id, superseded_event_id,
                                  event_json, signed_at_s, received_at_ms, state, reason)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'refused', ?7)",
                            rusqlite::params![
                                id,
                                c.case_id,
                                first.superseded_event_id,
                                event_json(&id, action),
                                now_s(),
                                now_ms(),
                                "second_successor: kept by an earlier version"
                            ],
                        )
                        .unwrap();
                    m.legacy_sibling.insert(c.case_id.clone());
                    m.marker = ProcessMarker::fresh(now_ms() + 1);
                    m.gate_open = false;
                }
            }
        }
        Ev::MalformedRow => {
            m.counter += 1;
            repo.insert_raw_case(
                &format!("vc-elev-prop-bad-{}", m.counter),
                "pending",
                "{not json",
            )
            .await
            .unwrap();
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
                match repo
                    .record_unsigned_decision(&d, UnsignedDecision::Administrative)
                    .await
                {
                    Err(EnrichmentStoreError::ElevationNeedsSignedDecision(_)) => {}
                    other => {
                        return Err(format!(
                            "the write-back route moved {}: {other:?}",
                            c.case_id
                        ))
                    }
                }
                if status(repo, &c.case_id).await != before {
                    return Err(format!("the write-back route changed {}", c.case_id));
                }
            }
        }
        Ev::WriteBackCommitted(s) => {
            if let Some(c) = latest(repo, subject(s)).await {
                let activity = format!("urn:visionclaw:execution:{}", c.case_id);
                repo.mark_writeback_committed(&c.case_id, &activity, now_ms())
                    .await
                    .unwrap();
            }
        }
        Ev::ResolvePr(s, merged) => {
            if let Some(c) = latest(repo, subject(s)).await {
                // The merge poll skips an `elevating` row with no URL.
                if repo.pull_request_of(&c.case_id).await.unwrap().is_some() {
                    let _ = repo.resolve_pull_request(&c.case_id, merged).await.unwrap();
                }
            }
        }
    }
    reinstatement_invariant(repo, m, &before).await?;
    invariants(repo, m).await
}

/// Which signed actions approve, in the model's own words: the two of the
/// contract's vocabulary that do, matched whole, as signed.
fn model_approves(action: &str) -> bool {
    action == "approve" || action == "promote"
}

/// Whether anything in the case's tree is not an approval, computed from the
/// raw rows alone, not from [`super::lifecycle::OUTCOME_IN_FORCE_SQL`] or the
/// rule for which successor stands: the root is the case's signed decision,
/// and every successor ever received of any node of the tree belongs to it,
/// whether it was recorded or refused (the forum may have kept that one).
/// Parked supersessions are not received by the case yet. `None` when no
/// signed decision is recorded.
async fn chain_has_refusal(repo: &SqliteEnrichmentRepository, case_id: &str) -> Option<bool> {
    let decisions = repo.decisions_for(case_id).await.unwrap();
    let root = decisions.iter().find(|d| d.decision_event_id.is_some())?;
    // (superseded, superseding, action) of every successor received.
    let mut received: Vec<(String, String, Option<String>)> = repo
        .supersessions(Some(case_id))
        .await
        .unwrap()
        .into_iter()
        .map(|s| {
            (
                s.superseded_event_id,
                s.superseding_event_id,
                Some(s.action),
            )
        })
        .collect();
    received.extend(
        repo.supersession_inbox(Some("refused"))
            .await
            .unwrap()
            .into_iter()
            .filter(|r| r.case_id == case_id)
            .filter(|r| {
                r.reason
                    .as_deref()
                    .is_some_and(|why| why.starts_with("second_successor:"))
            })
            .map(|r| {
                let action = action_of(&r.event_json);
                (r.superseded_event_id, r.superseding_event_id, action)
            }),
    );
    let mut tree = vec![root.decision_event_id.clone().unwrap()];
    let mut refused = !model_approves(&root.outcome);
    let mut next = 0;
    while next < tree.len() {
        for (superseded, superseding, action) in &received {
            if *superseded == tree[next] && !tree.contains(superseding) {
                refused |= !action.as_deref().is_some_and(model_approves);
                tree.push(superseding.clone());
            }
        }
        next += 1;
    }
    Some(refused)
}

/// Whether `case_id` may be applied, judged from the raw rows
/// (replacing the store's own `permits_application` as the I1 oracle): its
/// signed decision is attributed, and nothing in its tree is anything but an
/// approval.
async fn independent_permits(repo: &SqliteEnrichmentRepository, case_id: &str) -> bool {
    let decisions = repo.decisions_for(case_id).await.unwrap();
    let Some(root) = decisions.iter().find(|d| d.decision_event_id.is_some()) else {
        return false;
    };
    root.attributed && chain_has_refusal(repo, case_id).await == Some(false)
}

/// F2: once a case's chain has passed through a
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
        // N3: boot carries a legacy row with a pull request in its body into
        // `elevating` to TRACK the pull request an earlier version opened;
        // this code applies nothing there.
        let legacy_tracked = m.legacy_pr.contains(&c.case_id);
        if let Some(&at) = m.refused_at.get(&c.case_id).filter(|_| !legacy_tracked) {
            if moved && matches!(c.status.as_str(), "applying" | "elevating") {
                return Err(format!(
                    "F2: {} moved to {} after its chain passed through a refusal (step {at})",
                    c.case_id, c.status
                ));
            }
            if moved
                && c.status == "elevated"
                && m.elevating_at.get(&c.case_id).map_or(true, |e| *e >= at)
            {
                return Err(format!(
                    "F2: {} elevated from an elevating entered after the refusal",
                    c.case_id
                ));
            }
        }
        if chain_has_refusal(repo, &c.case_id).await == Some(true) {
            m.refused_at.entry(c.case_id.clone()).or_insert(m.step);
            // N3: a legacy row whose body names the pull request an earlier
            // version opened stays `approved`, pending review, until boot
            // tracks it (`elevating`); the gate is shut meanwhile.
            let awaiting_boot =
                c.status == "approved" && m.legacy_pr.contains(&c.case_id) && !m.gate_open;
            if matches!(c.status.as_str(), "approved" | "failed")
                && !awaiting_boot
                && !m.legacy_sibling.contains(&c.case_id)
            {
                return Err(format!(
                    "F2: {} is {} with a refusal on its chain",
                    c.case_id, c.status
                ));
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
        let state = CaseState::parse(&c.status)
            .ok_or_else(|| format!("{} has status {}", c.case_id, c.status))?;
        // I1: a case that may be claimed (approved) or retried (failed) has
        // an approval from a signed, attributed decision in force.
        let awaiting_boot =
            state == CaseState::Approved && m.legacy_pr.contains(&c.case_id) && !m.gate_open;
        if matches!(state, CaseState::Approved | CaseState::Failed)
            && !awaiting_boot
            && !m.legacy_sibling.contains(&c.case_id)
            && !independent_permits(repo, &c.case_id).await
        {
            let f = repo.outcome_in_force(&c.case_id).await.unwrap();
            return Err(format!("I1: {} is {state} with {f:?} in force", c.case_id));
        }
        // N3: a legacy row's pull request is never declared "nothing
        // applied": it is never closed as superseded or expired.
        if m.legacy_pr.contains(&c.case_id)
            && matches!(state, CaseState::Superseded | CaseState::Expired)
        {
            return Err(format!(
                "N3: {} with a pull request in its body is {state}",
                c.case_id
            ));
        }
        // Every logged transition is in the table, under its cause.
        for t in repo.transitions_for(&c.case_id).await.unwrap() {
            let Some(from) = t.from_status.as_deref() else {
                continue;
            };
            let (f, to) = (
                CaseState::parse(from).unwrap(),
                CaseState::parse(&t.to_status).unwrap(),
            );
            let cause = transition_cause(f, to);
            if cause.map(Cause::as_str) != Some(t.cause.as_str()) {
                return Err(format!(
                    "{}: logged {from} -> {} ({}) is not in the table",
                    c.case_id, t.to_status, t.cause
                ));
            }
        }
        // I2/I3: a case that entered `elevating` did so through a pull request
        // on its own branch (the model's map) or a recorded legacy URL.
        if matches!(
            state,
            CaseState::Elevating | CaseState::Elevated | CaseState::Abandoned
        ) && !m.legacy_elevating.contains(&c.case_id)
        {
            let branch = PrOwner::Case(c.case_id.clone()).branch();
            if m.branches.get(&branch) != Some(&c.case_id) {
                return Err(format!(
                    "I3: {} is {state} with no pull request on its own branch",
                    c.case_id
                ));
            }
        }
    }
    // N1 (replacing an earlier oracle): a pending
    // case counts against the open-case budget exactly when the model bound
    // it to a request, confirmed or not; an unconfirmed one records the
    // checks the model counted from its own answers.
    for c in &all {
        if c.status != "pending" {
            continue;
        }
        let counts = super::lifecycle::counts_against_budget(c);
        if counts != m.requests.contains_key(&c.case_id) {
            return Err(format!(
                "N1: {} counts against the budget: {counts}; bound by the model: {}",
                c.case_id, !counts
            ));
        }
        let checks = c.proposal_json["request_unconfirmed"]["checks"]
            .as_u64()
            .map(|n| n as u32);
        let model = m.unconfirmed.get(&c.case_id).map(|(_, n)| *n);
        if checks != model {
            return Err(format!(
                "F1: {} records {checks:?} re-checks; the model counted {model:?}",
                c.case_id
            ));
        }
    }
    // A case closed at the bound stays `publish_failed`.
    for (id, _) in &m.closed_at_bound {
        let Some(c) = all.iter().find(|c| &c.case_id == id) else {
            continue;
        };
        if c.status != "publish_failed" {
            return Err(format!("N1: {id} closed at the bound is {}", c.status));
        }
    }
    // N2: the recorded successor of a decision or link is the first one
    // delivered, whatever the signed dates.
    for c in &all {
        for sup in repo.supersessions(Some(&c.case_id)).await.unwrap() {
            let first = m.delivered.iter().find(|(id, target)| {
                *target == sup.superseded_event_id && m.processed.contains(id)
            });
            if let Some((first, _)) = first {
                if *first != sup.superseding_event_id {
                    return Err(format!(
                        "N2: {} kept {} as the successor of {}, but {first} was delivered first",
                        c.case_id, sup.superseding_event_id, sup.superseded_event_id
                    ));
                }
            }
        }
    }
    // F8: a transition logged under the supersession
    // cause is backed by a recorded supersession of that case.
    for c in &all {
        let logged = repo.transitions_for(&c.case_id).await.unwrap();
        if logged
            .iter()
            .any(|t| t.cause == Cause::Supersession.as_str())
            && repo
                .supersessions(Some(&c.case_id))
                .await
                .unwrap()
                .is_empty()
        {
            return Err(format!(
                "F8: {} logged a supersession that was never recorded",
                c.case_id
            ));
        }
    }
    // F3: no decision or supersession has two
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
        if let Some(other) = by_branch.insert(PrOwner::Case(c.case_id.clone()).branch(), &c.case_id)
        {
            return Err(format!("I3: {} and {other} share a branch", c.case_id));
        }
    }
    // I4: the latest case of every subject either has an exit or is
    // terminal; terminal permits re-proposal except `elevated`.
    for base in BASES {
        let Some(c) = latest(repo, base).await else {
            continue;
        };
        let state = CaseState::parse(&c.status).unwrap();
        let reproposable = next_generation(base, &all).is_ok();
        let ok = match state {
            CaseState::Elevated => !reproposable,
            s if s.is_terminal() || s == CaseState::Failed => reproposable,
            s => super::lifecycle::TRANSITIONS
                .iter()
                .any(|(f, _, _)| *f == s),
        };
        if !ok {
            return Err(format!(
                "I4: {} is {state}; re-proposable: {reproposable}",
                c.case_id
            ));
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
        requests: HashMap::new(),
        offset_ms: 0,
        closed_at_bound: Vec::new(),
        delivered: Vec::new(),
        processed: HashSet::new(),
        legacy_pr: HashSet::new(),
        legacy_elevating: HashSet::new(),
        forum: HashMap::new(),
        while_down: Vec::new(),
        legacy_sibling: HashSet::new(),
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
        // A rejection signed while down is read back before anything applies,
        // with the relay first unreachable.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::SignedWhileDown(0, false),
            Ev::RestartRelayDown,
            Ev::Claim(0),
            Ev::OpenPr(0),
            Ev::ReconcileRetry,
            Ev::Claim(0),
            Ev::OpenPr(0),
        ],
        // A refused sibling an earlier version kept bars the application.
        vec![
            Ev::Open(1),
            Ev::Approve(1),
            Ev::SupersedeOriginal(1, true),
            Ev::LegacyRefusedSibling(1, false),
            Ev::Restart,
            Ev::Claim(1),
            Ev::OpenPr(1),
            Ev::Retry(1),
        ],
        // H1 path 1: approve, claim, fail, a higher role rejects, retry, claim, PR.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::FailApplication(0),
            Ev::SupersedeHigher(0, false),
            Ev::Retry(0),
            Ev::Claim(0),
            Ev::OpenPr(0),
        ],
        // H1 path 2: a decide-route approval written back, superseded, claimed.
        vec![
            Ev::Open(1),
            Ev::Approve(1),
            Ev::WriteBackCommitted(1),
            Ev::SupersedeHigher(1, false),
            Ev::Claim(1),
            Ev::OpenPr(1),
        ],
        // M1: claimed at boot, then reconciliation in the same process.
        vec![
            Ev::Open(2),
            Ev::Approve(2),
            Ev::Claim(2),
            Ev::LateReconcile,
            Ev::OpenPr(2),
        ],
        // A supersession while applying, then the application's next step.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::SupersedeHigher(0, false),
            Ev::OpenPr(0),
            Ev::Retry(0),
        ],
        // A restart interrupts an application; retry; re-proposal.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::Restart,
            Ev::Retry(0),
            Ev::Claim(0),
            Ev::OpenPr(0),
            Ev::ResolvePr(0, false),
            Ev::Repropose(0),
            Ev::Approve(0),
        ],
        // Approve, claim, a higher role's reject, a
        // re-approval superseding that reject while `applying`, then the
        // application's next step: never applied.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::SupersedeHigher(0, false),
            Ev::Reinstate(0),
            Ev::OpenPr(0),
            Ev::Retry(0),
            Ev::Claim(0),
            Ev::OpenPr(0),
        ],
        // The same from `approved` and from `failed`.
        vec![
            Ev::Open(1),
            Ev::Approve(1),
            Ev::SupersedeHigher(1, false),
            Ev::Reinstate(1),
            Ev::Claim(1),
            Ev::OpenPr(1),
        ],
        vec![
            Ev::Open(2),
            Ev::Approve(2),
            Ev::Claim(2),
            Ev::FailApplication(2),
            Ev::SupersedeHigher(2, false),
            Ev::Reinstate(2),
            Ev::Retry(2),
            Ev::Claim(2),
            Ev::OpenPr(2),
            Ev::Repropose(2),
        ],
        // A higher role's reject while `applying`, then the
        // original approver's sibling approval of the same decision,
        // backdated: refused, so the reject stays in force.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::SupersedeHigher(0, false),
            Ev::SupersedeSiblingBackdated(0, true),
            Ev::OpenPr(0),
        ],
        // A relay outage while proposing. Five unconfirmed
        // cases hold no budget; the relay stays unreachable for the bound;
        // each closes `publish_failed` and may be proposed again.
        vec![
            Ev::OpenUnconfirmed(0),
            Ev::OpenUnconfirmed(1),
            Ev::OpenUnconfirmed(2),
            Ev::Recheck(0, 1),
            Ev::Recheck(0, 1),
            Ev::Recheck(0, 1),
            Ev::Recheck(0, 1),
            Ev::Recheck(0, 1),
            Ev::Recheck(0, 1),
            Ev::Repropose(0),
            Ev::Approve(0),
        ],
        // …the relay held one (a decision arrives), confirms another after
        // a "not held" and a re-send, refuses a third; then expiry runs in
        // the running process.
        vec![
            Ev::OpenUnconfirmed(0),
            Ev::Approve(0),
            Ev::OpenUnconfirmed(1),
            Ev::Recheck(0, 0),
            Ev::Recheck(100, 0),
            Ev::OpenUnconfirmed(2),
            Ev::Recheck(130, 0),
            Ev::Repropose(2),
            Ev::CycleExpire,
            Ev::Repropose(1),
        ],
        // A burst of extra cycles within minutes never closes
        // an unconfirmed case; once the window has passed, the next check
        // does; a request this server cannot re-send closes only at the
        // bound too.
        vec![
            Ev::OpenUnconfirmed(0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 0),
            Ev::Recheck(0, 6),
            Ev::OpenUnconfirmed(1),
            Ev::Recheck(70, 0),
            Ev::Recheck(70, 0),
            Ev::Recheck(70, 0),
            Ev::Recheck(70, 0),
            Ev::Recheck(70, 0),
            Ev::Recheck(70, 6),
            Ev::Repropose(1),
        ],
        // Siblings that disagree in class, live (the approval
        // first) and through the parked path (the refusal received first,
        // the approval backdated): never applied.
        vec![
            Ev::Open(1),
            Ev::Approve(1),
            Ev::SupersedeSibling(1, true),
            Ev::SupersedeSibling(1, false),
            Ev::Claim(1),
            Ev::OpenPr(1),
        ],
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::ParkSibling(0, false, false),
            Ev::ParkSibling(0, true, true),
            Ev::Settle,
            Ev::Claim(0),
            Ev::OpenPr(0),
            Ev::Repropose(0),
        ],
        vec![
            Ev::Open(2),
            Ev::Approve(2),
            Ev::Claim(2),
            Ev::ParkSibling(2, true, true),
            Ev::ParkSibling(2, false, false),
            Ev::Settle,
            Ev::OpenPr(2),
            Ev::Retry(2),
        ],
        // A supersession of a legacy approved row with a pull
        // request, before boot; and of a legacy elevating row with none.
        vec![
            Ev::Open(0),
            Ev::Reject(0),
            Ev::LegacyApprovedWithPr(0),
            Ev::SupersedeHigher(0, false),
            Ev::Restart,
            Ev::ResolvePr(0, true),
        ],
        vec![
            Ev::LegacyElevatingNoPr(1),
            Ev::SupersedeHigher(1, false),
            Ev::Restart,
            Ev::Retry(1),
            Ev::Repropose(1),
        ],
        // A crafted middle link, then an approval, while applying.
        vec![
            Ev::Open(2),
            Ev::Approve(2),
            Ev::Claim(2),
            Ev::SupersedeCrafted(2),
            Ev::SupersedeHigher(2, true),
            Ev::OpenPr(2),
        ],
        // An unreadable row; boot still succeeds.
        vec![
            Ev::MalformedRow,
            Ev::Restart,
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::OpenPr(0),
        ],
        // A claim, then a restart under a clock that stepped
        // back; the interrupted case is failed and can be retried.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::RestartClockBack,
            Ev::Retry(0),
            Ev::Claim(0),
            Ev::OpenPr(0),
        ],
        // A legacy approval, claimed, failed, then retried.
        vec![
            Ev::Open(1),
            Ev::ApproveLegacy(1),
            Ev::Claim(1),
            Ev::FailApplication(1),
            Ev::Retry(1),
            Ev::Repropose(1),
        ],
        // A legacy `applying` row with no signed approval, at
        // boot and on a failed application.
        vec![Ev::LegacyApplyingUnsigned(0), Ev::Restart, Ev::Repropose(0)],
        vec![
            Ev::LegacyApplyingUnsigned(1),
            Ev::FailApplication(1),
            Ev::Repropose(1),
        ],
        // A GitHub call times out; retry; the pull request opens.
        vec![
            Ev::Open(2),
            Ev::Approve(2),
            Ev::Claim(2),
            Ev::OpenPrTimesOut(2),
            Ev::Retry(2),
            Ev::Claim(2),
            Ev::OpenPr(2),
        ],
        // A claim, a restart whose boot cannot read the store
        // (nothing is claimed meanwhile), then the retried boot.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::Claim(0),
            Ev::RestartBootFails,
            Ev::Claim(0),
            Ev::OpenPr(0),
            Ev::ReconcileRetry,
            Ev::Retry(0),
            Ev::Claim(0),
            Ev::OpenPr(0),
        ],
        // L2: an off-chain sibling never overrides the chain.
        vec![
            Ev::Open(1),
            Ev::Approve(1),
            Ev::SupersedeOriginal(1, true),
            Ev::SupersedeSibling(1, false),
            Ev::Claim(1),
            Ev::OpenPr(1),
        ],
        // A rejection the subscription never delivered,
        // then the claim and the pull request; the forum's view decides.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::ForumOnlySupersede(0, false),
            Ev::Claim(0),
            Ev::OpenPr(0),
            Ev::AutoRelease,
        ],
        // The same when the forum's rejection cannot be recorded here: only
        // the forum's verdict holds the case.
        vec![
            Ev::Open(0),
            Ev::Approve(0),
            Ev::ForumOnlySupersede(0, false),
            Ev::Claim(0),
            Ev::OpenPrUnrecorded(0),
            Ev::AutoRelease,
            Ev::Claim(0),
            Ev::OpenPrUnrecorded(0),
        ],
        // A decide-route approval the forum never stored: held, retried,
        // held again, never applied.
        vec![
            Ev::Open(1),
            Ev::ApproveNotForwarded(1),
            Ev::Claim(1),
            Ev::OpenPr(1),
            Ev::AutoRelease,
            Ev::Claim(1),
            Ev::OpenPr(1),
            Ev::Retry(1),
        ],
        // The forum re-approves after a rejection only it holds: never applied.
        vec![
            Ev::Open(2),
            Ev::Approve(2),
            Ev::ForumOnlySupersede(2, false),
            Ev::ForumOnlySupersede(2, true),
            Ev::Claim(2),
            Ev::OpenPr(2),
            Ev::AutoRelease,
            Ev::Claim(2),
            Ev::OpenPr(2),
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

/// A forum that answers every read (no rows): the model's automatic release
/// only needs the forum to answer when it probes a STUCK case.
struct AnsweringForum;

impl crate::services::acsp::forum_confirmation::ForumReader for AnsweringForum {
    async fn decisions_page(
        &self,
        _: &str,
        _: u32,
        _: u32,
    ) -> Result<
        Vec<crate::services::acsp::forum_confirmation::ForumDecisionRow>,
        crate::services::acsp::forum_confirmation::ForumFailure,
    > {
        Ok(Vec::new())
    }
    async fn case_events(&self, _: &str) -> Result<Vec<nostr_bbs_core::event::NostrEvent>, String> {
        Ok(Vec::new())
    }
}
