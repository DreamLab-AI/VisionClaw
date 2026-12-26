//! DecisionElevationActor — the write-half actor of ADR-050 (decision elevation).
//!
//! The mirror image of [`crate::actors::elevation_actor::ElevationActor`] for
//! `dl:DecisionRecord` instances. It receives a just-recorded SIGNIFICANT
//! decision from the governed write door (via the [`DecisionElevationSink`] seam,
//! implemented here by [`ActorElevationSink`]), drafts the decision as a corpus
//! page, opens a `DecisionElevation` broker case (ACSP `ActionRequest`, kind
//! 31402) on the forum governance panel, and — on a human `approve` (kind 31403)
//! — PRs the page into the corpus via [`GitHubPRService`] and tracks the PR to a
//! terminal git state (the GOV-2 merge poll). No auto-PR: the broker human gate
//! is mandatory — a decision page is only PR'd after a signed `approve`.
//!
//! Deliberately leaner than `ElevationActor`: decisions are ABox `prov:Activity`
//! individuals that add no TBox axioms, so there is NO EL++ consistency gate
//! (an approved decision page cannot make the classified graph inconsistent).
//! Boot is env-gated exactly like `ElevationActor` (dev/staging default ON,
//! production opt-in; needs `FORUM_RELAY_URL` + a panel secret to publish).
//!
//! ## Durable case state (ADR-2101)
//!
//! The actor holds no working set of cases. Every status change goes through
//! the one case state machine
//! ([`crate::adapters::sqlite_enrichment_repository::lifecycle`]), shared with
//! the class-elevation actor; the relay intake records decisions itself; and
//! the actor applies every `approved` case of its prefix that it finds in the
//! store ([`crate::actors::case_application`]), however the decision arrived.
//! At boot it times out stale pending cases, fails applications a previous
//! process left `applying`, and lists pending cases that record no request.
//! Until 2026-12-21 a boot "resumed" every `approved` case
//! by opening a pull request with no signed decision and no draft check
//! (finding 1); that path no longer exists.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use actix::prelude::*;
use log::{error, info, warn};
use serde_json::json;

use crate::actors::case_application::{self, Claimed};
use crate::adapters::decision_elevation_store::{DecisionCase, DecisionElevationStore, CATEGORY};
use crate::adapters::sqlite_enrichment_repository::lifecycle::{
    self as case_lifecycle, case_id_for_generation,
};
use crate::adapters::sqlite_enrichment_repository::{
    CaseState, EnrichmentProposal, SqliteEnrichmentRepository,
};
use crate::services::acsp::events::ELEVATION_RISK_TIER;
use crate::services::acsp::events::{
    ActionDef, ActionStyle, FieldDef, FieldType, LayoutHint, PanelDefinition, PanelSchema,
};
use crate::services::acsp::{
    build_action_request, build_case_status_update, build_panel_definition, build_panel_state,
    AcspClient, ActionPriority, ActionRequest, CaseCategory, CaseDecision, CaseSpec, SubjectKind,
};
use crate::services::decision_elevation::{
    decision_slug, draft_decision_page, DecisionElevationSink, ElevatedDecision,
};
use crate::services::github_pr_service::{GitHubPRService, PrOwner, PrState};
use crate::services::signed_decision::{draft_digest, DRAFT_DIGEST_FIELD};
use crate::types::ontology_tools::AgentContext;

/// NIP-33 panel id (the `d` tag) for the decision-elevation control surface.
const PANEL_ID: &str = "vc-decision-elevation";
/// Case-id namespace; the decision subscription filters on this prefix.
const CASE_PREFIX: &str = "vc-decelev-";
/// How many decision-elevation cases may be open at once (bounds broker volume).
const MAX_OPEN_CASES: usize = 16;
/// The upkeep cadence: stale pending cases expire and unconfirmed requests
/// are asked about again, the same 600 s cycle
/// the class-elevation actor runs.
const CYCLE_INTERVAL: Duration = Duration::from_secs(600);
/// GOV-2 merge-poll cadence: how often opened elevation PRs are checked for a
/// terminal git state (merged → `decision_elevated`, closed → abandoned).
const PR_POLL_INTERVAL: Duration = Duration::from_secs(120);
/// How long a case may sit awaiting a human decision before boot reconciliation
/// times it out with a receipt.
const OPEN_CASE_TTL: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// Kind-31404 status published when reconciliation times a stale case out.
const EXPIRED_STATUS: &str = "decision_elevation_expired";
/// How long reconciliation waits between attempts while the ACSP client is
/// still connecting (timeout receipts need a live publisher).
const RECONCILE_RETRY: Duration = Duration::from_secs(2);
/// Cap on those retries (~30s) — after it, reconciliation runs anyway and the
/// status writes land even though the receipts cannot publish.
const RECONCILE_MAX_ATTEMPTS: u8 = 15;
/// The safety-net cadence of the application drive (the approval bell is the
/// fast path).
const DRIVE_INTERVAL: Duration = Duration::from_secs(60);

/// Unix seconds now. Used for case-open stamps and the TTL comparison.
fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// The elevation trigger: a significant decision to route into the corpus.
#[derive(Message)]
#[rtype(result = "()")]
struct ElevateDecision(ElevatedDecision);

/// A decision the relay intake recorded: a wake-up.
#[derive(Message)]
#[rtype(result = "()")]
struct Decision(CaseDecision);

/// Poll the pull requests of `elevating` cases for a terminal git state (GOV-2).
#[derive(Message)]
#[rtype(result = "()")]
struct PollPrs;

/// Boot reconciliation.
#[derive(Message)]
#[rtype(result = "()")]
struct Reconcile;

/// Apply every `approved` case of this panel found in the store.
#[derive(Message)]
#[rtype(result = "()")]
struct Drive;

/// The cycle's upkeep of pending cases.
#[derive(Message)]
#[rtype(result = "()")]
struct Maintain;

pub struct DecisionElevationActor {
    acsp: Option<Arc<AcspClient>>,
    panel_secret: String,
    forum_relay_url: String,
    /// Base case ids whose opening is in flight in this process;
    /// the store's insert-first open refuses a
    /// duplicate id on its own.
    opening: HashSet<String>,
    /// Answerable open cases at the last store read (panel state only).
    open_cases: usize,
    /// Cases with an open pull request at the last store read.
    awaiting_merge: usize,
    driving: bool,
    drive_again: bool,
    /// A merge poll is running; one that comes due meanwhile is skipped
    /// (overlapping polls re-read a case in
    /// the same second, and the forum refuses the second identical NIP-98
    /// token as a replay).
    polling: bool,
    elevated_count: u32,
    rejected_count: u32,
    last_pr_url: Option<String>,
    /// ADR-2101 durable case-state authority. `None` only while it is being
    /// opened at boot or when it could not be opened: no case is then opened
    /// or applied.
    store: Option<Arc<DecisionElevationStore>>,
    /// A reconciliation is running or has succeeded (it runs again only
    /// after one that failed).
    reconciled: bool,
    reconcile_attempts: u8,
    /// No drive until boot reconciliation has finished (independent review
    /// 4, M1).
    gate: case_application::DriveGate,
}

/// Is this a production deployment? The one determination
/// ([`crate::config::security_profile::determine_production`]).
fn is_production_env() -> bool {
    crate::handlers::enrichment_proposals_handler::is_production_profile()
}

/// The draft a decision-elevation case holds (its body's `draft`).
fn decision_draft(
    p: &crate::adapters::sqlite_enrichment_repository::EnrichmentProposal,
) -> Option<String> {
    p.proposal_json
        .get("draft")
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// Open cases: pending and bound to a request, confirmed by the relay or not
/// (an unconfirmed request holds its slot until
/// the re-check bound closes it, so the budget bounds what the forum sees).
/// An unbound legacy row does not count.
fn answerable_open(cases: &[EnrichmentProposal]) -> usize {
    cases
        .iter()
        .filter(|p| p.category.as_deref() == Some(CATEGORY))
        .filter(|p| case_lifecycle::counts_against_budget(p))
        .count()
}

/// When a decision-elevation case was opened: its body's `opened_at_s`, or
/// the row's creation stamp for a body written before that field existed.
fn opened_at(p: &EnrichmentProposal) -> i64 {
    p.proposal_json
        .get("opened_at_s")
        .and_then(|v| v.as_i64())
        .filter(|t| *t > 0)
        .unwrap_or(p.created_at)
}

/// The upkeep of pending cases, at boot (expiry only) and every cycle:
/// expire stale ones by the one rule
/// ([`case_application::expire_stale_pending`]) with their receipts, then
/// ask the relay again about every unconfirmed request.
async fn maintain_pending(
    repo: &SqliteEnrichmentRepository,
    acsp: Option<&AcspClient>,
    now_s: i64,
    recheck: bool,
) -> Result<(usize, case_application::RecheckReport), String> {
    let ttl_s = OPEN_CASE_TTL.as_secs() as i64;
    let expired =
        case_application::expire_stale_pending(repo, CASE_PREFIX, now_s, ttl_s, opened_at).await?;
    if let Some(acsp) = acsp {
        for case_id in &expired {
            if let Err(e) = acsp
                .publish(&build_case_status_update(
                    PANEL_ID,
                    case_id,
                    EXPIRED_STATUS,
                    "",
                ))
                .await
            {
                warn!("[DecisionElevation] expiry receipt publish failed for {case_id}: {e}");
            }
        }
    }
    let report = match acsp.filter(|_| recheck) {
        Some(acsp) => {
            let report =
                case_application::recheck_unconfirmed(repo, CASE_PREFIX, |id| async move {
                    acsp.recheck_request(&id).await
                })
                .await?;
            // The same receipt an expired case gets, for a case closed at
            // the unconfirmed bound, best effort.
            for case_id in &report.at_bound {
                if let Err(e) = acsp
                    .publish(&build_case_status_update(
                        PANEL_ID,
                        case_id,
                        EXPIRED_STATUS,
                        "",
                    ))
                    .await
                {
                    warn!("[DecisionElevation] receipt for {case_id} (closed at the unconfirmed bound) not published: {e}");
                }
            }
            report
        }
        None => case_application::RecheckReport::default(),
    };
    Ok((expired.len(), report))
}

impl DecisionElevationActor {
    /// Construct if enabled + configured. `DECISION_ELEVATION_ENABLED` defaults
    /// ON in dev/staging and opt-in in production (an explicit value wins), and
    /// publishing additionally requires `FORUM_RELAY_URL` + a panel secret —
    /// `None` means the write-half is dormant for this profile/config (the
    /// governed decision write door then simply never sees a live sink).
    pub fn new() -> Option<Self> {
        let enabled = match std::env::var("DECISION_ELEVATION_ENABLED") {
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
                error!("[DecisionElevation] panel signing key unusable, actor disabled: {e}");
                return None;
            }
        };
        Some(Self {
            acsp: None,
            panel_secret,
            forum_relay_url,
            opening: HashSet::new(),
            open_cases: 0,
            awaiting_merge: 0,
            driving: false,
            drive_again: false,
            polling: false,
            elevated_count: 0,
            rejected_count: 0,
            last_pr_url: None,
            store: None,
            reconciled: false,
            reconcile_attempts: 0,
            gate: case_application::DriveGate::default(),
        })
    }

    /// Inject an already-open durable store (wiring seam for `AppState` and the
    /// tests). Without it the actor opens its own connection to the same file at
    /// boot — the actor starts before `AppState` publishes any handle.
    pub fn with_store(mut self, store: Arc<DecisionElevationStore>) -> Self {
        self.store = Some(store);
        self
    }

    fn panel_definition() -> PanelDefinition {
        PanelDefinition {
            title: "Decision Elevation".into(),
            description: "Significant decision records proposed for the public corpus. \
                          Approve to commit the decision page as a PR so the next sync \
                          re-derives it into the asserted graph (ADR-050)."
                .into(),
            version: "1.0.0".into(),
            schema: PanelSchema::ActionInbox,
            fields: vec![
                FieldDef {
                    name: "summary".into(),
                    field_type: FieldType::String,
                    label: "Decision".into(),
                },
                FieldDef {
                    name: "decision_urn".into(),
                    field_type: FieldType::String,
                    label: "Decision URN".into(),
                },
                FieldDef {
                    name: "causal_edges".into(),
                    field_type: FieldType::Json,
                    label: "Causal edges".into(),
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
                    label: "Publish".into(),
                    style: ActionStyle::Primary,
                },
                ActionDef {
                    id: "reject".into(),
                    label: "Keep runtime-only".into(),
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

    fn state_snapshot(&self) -> serde_json::Value {
        json!({
            "open_cases": self.open_cases,
            "elevated": self.elevated_count,
            "rejected": self.rejected_count,
            "awaiting_merge": self.awaiting_merge,
            "last_pr_url": self.last_pr_url,
            "durable": self.store.is_some(),
        })
    }

    fn publish_state(&self, ctx: &mut Context<Self>) {
        let Some(acsp) = self.acsp.clone() else {
            return;
        };
        let state = self.state_snapshot();
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                if let Err(e) = acsp.publish(&build_panel_state(PANEL_ID, &state)).await {
                    warn!("[DecisionElevation] panel state publish failed: {e}");
                }
            })
            .map(|_, _, _| ()),
        );
    }
}

/// The relay intake for this panel's decisions: the subscription records
/// each decision in the store (the cursor lives there too) and forwards it
/// to the actor as a wake-up. Started once, when boot reconciliation's store
/// part has succeeded and the gate has opened. Since the point-of-use
/// confirmation it is a notification: nothing
/// waits for it, and each case is confirmed with the forum before it is
/// applied.
fn spawn_decision_subscription(client: Arc<AcspClient>, addr: Addr<DecisionElevationActor>) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<CaseDecision>();
    tokio::spawn(async move {
        // The decision cursor and the decisions the intake records live in
        // the enrichment store. Its own connection is safe: every write is
        // one BEGIN IMMEDIATE transaction with a busy timeout.
        // Without it the intake does not start (logged).
        let db_path = DecisionElevationStore::default_db_path();
        let cursor = match SqliteEnrichmentRepository::open(&db_path).await {
            Ok(repo) => Some(Arc::new(repo)),
            Err(e) => {
                warn!(
                    "[DecisionElevation] decision cursor store unavailable at {}: {e}",
                    db_path.display()
                );
                None
            }
        };
        client
            .run_decision_subscription(CASE_PREFIX.into(), tx, cursor)
            .await;
    });
    tokio::spawn(async move {
        while let Some(d) = rx.recv().await {
            addr.do_send(Decision(d));
        }
    });
}

impl Actor for DecisionElevationActor {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!(
            "[DecisionElevation] actor starting (panel '{PANEL_ID}', case prefix '{CASE_PREFIX}')"
        );
        let secret = self.panel_secret.clone();
        let relay = self.forum_relay_url.clone();

        // The relay intake starts when boot reconciliation's store part has
        // succeeded and the gate has opened. Nothing waits for it: each case
        // is confirmed with the forum before it is applied (since
        // 2026-12-21). Reconciliation needs the client (it
        // publishes expiry receipts and prunes the request journal), so an
        // attempt made before it connects fails and is tried again after the
        // back-off.
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                match AcspClient::connect(&secret, &relay).await {
                    Ok(client) => {
                        let client = Arc::new(client);
                        let def = build_panel_definition(PANEL_ID, &Self::panel_definition());
                        if let Err(e) = client.publish(&def).await {
                            warn!("[DecisionElevation] panel definition publish failed: {e}");
                        }
                        Some(client)
                    }
                    Err(e) => {
                        error!("[DecisionElevation] ACSP connect failed: {e}; actor idle");
                        None
                    }
                }
            })
            .map(|client, act, ctx| {
                act.acsp = client;
                ctx.address().do_send(Drive);
            }),
        );

        if self.store.is_some() {
            ctx.address().do_send(Reconcile);
        } else {
            let db_path = DecisionElevationStore::default_db_path();
            ctx.spawn(
                actix::fut::wrap_future::<_, Self>(async move {
                    match DecisionElevationStore::open(&db_path).await {
                        Ok(store) => Some(Arc::new(store)),
                        Err(e) => {
                            error!("[DecisionElevation] durable case store unavailable at {}: {e}; no case is opened or applied", db_path.display());
                            None
                        }
                    }
                })
                .map(|store, act, ctx| {
                    if store.is_some() {
                        act.store = store;
                        info!("[DecisionElevation] durable case store attached (ADR-2101); reconciling");
                        ctx.address().do_send(Reconcile);
                    }
                }),
            );
        }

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
        ctx.run_interval(CYCLE_INTERVAL, |_act, ctx| ctx.address().do_send(Maintain));

        if GitHubPRService::has_github_token() {
            info!("[DecisionElevation] GOV-2 merge poll armed (every {}s) — merged PRs fire decision_elevated", PR_POLL_INTERVAL.as_secs());
        } else {
            warn!("[DecisionElevation] GOV-2 DEGRADED: no GitHub token (PRIVATE_REPO_GITHUB_PAT) — an approved case fails with that reason until a token is configured");
        }
        ctx.run_interval(PR_POLL_INTERVAL, |_act, ctx| {
            ctx.address().do_send(PollPrs);
        });
    }
}

impl Handler<ElevateDecision> for DecisionElevationActor {
    type Result = ();

    /// Open a case for a significant decision. The case id is
    /// `vc-decelev-<slug>` for its first proposal and `vc-decelev-<slug>--<n>`
    /// for a deliberate re-proposal (the same decision recorded again through
    /// the governed write door) after the previous case closed without being
    /// applied, or after a pending case that records no request (data from
    /// before requests were recorded). Until then a
    /// decision id from local `main` could never be proposed again.
    fn handle(&mut self, ElevateDecision(dec): ElevateDecision, ctx: &mut Self::Context) {
        let Some(acsp) = self.acsp.clone() else {
            warn!(
                "[DecisionElevation] not connected; decision {} stays runtime-only",
                dec.decision_urn
            );
            return;
        };
        let Some(store) = self.store.clone() else {
            warn!(
                "[DecisionElevation] no durable store; decision {} stays runtime-only",
                dec.decision_urn
            );
            return;
        };
        let (file_path, draft) = draft_decision_page(&dec);
        let slug = decision_slug(&dec.decision_urn, &dec.input.summary);
        let base = format!("{CASE_PREFIX}{slug}");
        // In-flight guard, set before any await (finding 5).
        if !self.opening.insert(base.clone()) {
            info!(
                "[DecisionElevation] decision {} is already being proposed",
                dec.decision_urn
            );
            return;
        }
        let summary = if dec.input.summary.trim().is_empty() {
            dec.decision_urn.clone()
        } else {
            dec.input.summary.clone()
        };
        let base_for_map = base.clone();
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                let cases = store
                    .repository()
                    .cases_with_prefix(CASE_PREFIX)
                    .await
                    .map_err(|e| format!("case store unreadable: {e}"))?;
                let generation = case_lifecycle::next_generation(&base, &cases)
                    .map_err(|(id, status)| format!("decision already has case {id} ({status})"))?;
                let open = answerable_open(&cases);
                if open >= MAX_OPEN_CASES {
                    return Err(format!(
                        "open-case budget ({MAX_OPEN_CASES}) reached; the decision stays runtime-only until a case frees"
                    ));
                }
                let case_id = case_id_for_generation(&base, generation);
                let spec = case_spec_for(&dec, &case_id, &summary, &file_path, &draft);
                let record = DecisionCase::opening(
                    case_id.clone(),
                    dec.decision_urn.clone(),
                    file_path.clone(),
                    draft.clone(),
                    summary.clone(),
                    now_s(),
                );
                // Insert first: the row exists before the forum sees the
                // request, and a second proposal of the same id is refused
                // here, before it can publish (finding 5).
                store
                    .open_case(&record)
                    .await
                    .map_err(|e| format!("case {case_id} not opened: {e}; nothing published"))?;
                match acsp.publish_request(&build_action_request(&spec)).await {
                    // An unconfirmed request is stamped with
                    // its marker in one transaction: bound, counted against
                    // the budget, re-checked each cycle.
                    Ok(published) => match match published.unconfirmed.as_deref() {
                        None => store.stamp_request(&case_id, &published.event_id).await,
                        Some(why) => store
                            .repository()
                            .stamp_unconfirmed_request(&case_id, &published.event_id, why)
                            .await,
                    } {
                        Ok(true) => Ok((case_id, open + 1)),
                        Ok(false) => Err(format!(
                            "case {case_id} moved before its request {} was recorded; it cannot be decided",
                            published.event_id
                        )),
                        Err(e) => Err(format!(
                            "request {} published but not recorded on case {case_id}: {e}; it cannot be decided",
                            published.event_id
                        )),
                    },
                    Err(e) => {
                        // Including a forum that answers OK false because it
                        // did not take the case: nobody can answer it.
                        let reason = format!("the signed request was not taken: {e}");
                        if let Err(se) = store.mark_publish_failed(&case_id, &reason).await {
                            warn!("[DecisionElevation] publish failure of {case_id} not recorded: {se}");
                        }
                        Err(format!("case {case_id} closed as publish_failed: {reason}"))
                    }
                }
            })
            .map(move |result, act, ctx| {
                act.opening.remove(&base_for_map);
                match result {
                    Ok((case_id, open)) => {
                        info!("[DecisionElevation] opened case {case_id}");
                        act.open_cases = open;
                        act.publish_state(ctx);
                    }
                    Err(e) => warn!("[DecisionElevation] no case opened: {e}"),
                }
            }),
        );
    }
}

impl Handler<Decision> for DecisionElevationActor {
    type Result = ();

    /// The relay intake recorded this decision in the store before sending
    /// it: a wake-up. An approval is applied by [`Drive`] from the store.
    fn handle(&mut self, Decision(d): Decision, ctx: &mut Self::Context) {
        let v = d.verified();
        info!(
            "[DecisionElevation] case {} decided '{}' by {} ({}) — {}",
            v.case_id,
            v.action,
            v.signer,
            v.approver_label.as_str(),
            v.reasoning
        );
        if crate::adapters::sqlite_enrichment_repository::status_for_outcome(&v.action)
            == "approved"
        {
            ctx.address().do_send(Drive);
        } else {
            self.rejected_count += 1;
            self.publish_state(ctx);
        }
    }
}

impl Handler<Reconcile> for DecisionElevationActor {
    type Result = ();

    /// Boot, from the store: time out pending cases past the TTL (only if
    /// still pending, with a receipt), move legacy rows, fail applications a
    /// previous process left `applying`, list pending cases that record no
    /// request, prune the request journal. When that succeeded the gate
    /// opens, the relay intake starts and the first drive runs; otherwise
    /// the attempt runs again after the back-off. Since the point-of-use
    /// confirmation the gate no longer waits
    /// for the intake's catch-up.
    fn handle(&mut self, _msg: Reconcile, ctx: &mut Self::Context) {
        if self.reconciled {
            return;
        }
        let Some(store) = self.store.clone() else {
            return;
        };
        // Timeout receipts need a live publisher; wait briefly for the ACSP
        // connect. Bounded — after the cap the status writes still land.
        if self.acsp.is_none() && self.reconcile_attempts < RECONCILE_MAX_ATTEMPTS {
            self.reconcile_attempts += 1;
            ctx.run_later(RECONCILE_RETRY, |_act, ctx| {
                ctx.address().do_send(Reconcile);
            });
            return;
        }
        self.reconciled = true;
        let acsp = self.acsp.clone();
        let addr = ctx.address();
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                let repo = store.repository();
                let cases = match store.cases(CASE_PREFIX).await {
                    Ok(c) => c,
                    Err(e) => {
                        error!("[DecisionElevation] reconciliation read FAILED: {e}");
                        return false;
                    }
                };
                // The same expiry rule every cycle runs.
                let expired = match maintain_pending(repo, acsp.as_deref(), now_s(), false).await {
                    Ok((n, _)) => n,
                    Err(e) => {
                        warn!("[DecisionElevation] boot expiry failed: {e}");
                        0
                    }
                };
                let boot = match case_application::reconcile_at_boot(repo, CASE_PREFIX).await {
                    Ok(b) => b,
                    Err(e) => {
                        error!("[DecisionElevation] reconciliation FAILED: {e}");
                        return false;
                    }
                };
                info!(
                    "[DecisionElevation] reconciliation: {} case(s) on record, {} timed out, {} legacy row(s) moved, {} interrupted application(s) failed, {} unbound",
                    cases.len(),
                    expired,
                    boot.legacy.len(),
                    boot.interrupted,
                    boot.unbound.len()
                );
                let Some(acsp) = acsp else {
                    warn!("[DecisionElevation] boot: the relay client is not connected (the panel key could not be loaded), so no case can be confirmed or recorded");
                    return false;
                };
                acsp.prune_request_journal(repo).await;
                true
            })
            .map(move |ok, act, ctx| match act.gate.reconciled(ok) {
                // Only now may a drive claim anything, and
                // only after a reconciliation that succeeded.
                // The relay intake starts now and nothing waits for it.
                None => {
                    if let Some(acsp) = act.acsp.clone() {
                        spawn_decision_subscription(acsp, addr.clone());
                    }
                    ctx.address().do_send(Drive);
                    ctx.address().do_send(Maintain);
                }
                Some(wait) => {
                    warn!(
                        "[DecisionElevation] reconciliation incomplete; nothing is claimed or applied, and no cycle \
                         runs, until it succeeds; trying again in {} s",
                        wait.as_secs()
                    );
                    act.reconciled = false;
                    ctx.run_later(wait, |_act, ctx| ctx.address().do_send(Reconcile));
                }
            }),
        );
    }
}

impl Handler<Maintain> for DecisionElevationActor {
    type Result = ();

    /// Every cycle: stale pending cases expire in
    /// the running process by the boot rule, and unconfirmed requests are
    /// asked about again. Not before boot reconciliation has finished.
    fn handle(&mut self, _msg: Maintain, ctx: &mut Self::Context) {
        if !self.gate.may_drive() {
            return;
        }
        let (Some(acsp), Some(store)) = (self.acsp.clone(), self.store.clone()) else {
            return;
        };
        // One upkeep at a time, through the in-flight set (no new field).
        let token = format!("{CASE_PREFIX}#maintain");
        if !self.opening.insert(token.clone()) {
            return;
        }
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                match maintain_pending(store.repository(), Some(&acsp), now_s(), true).await {
                    Ok((expired, r)) if expired + r.confirmed.len() + r.closed.len() + r.unconfirmed.len() > 0 => info!(
                        "[DecisionElevation] cycle upkeep: {expired} expired; requests: {} confirmed, {} closed, {} still unconfirmed",
                        r.confirmed.len(),
                        r.closed.len(),
                        r.unconfirmed.len()
                    ),
                    Ok(_) => {}
                    Err(e) => warn!("[DecisionElevation] cycle upkeep failed: {e}"),
                }
            })
            .map(move |_, act, _ctx| {
                act.opening.remove(&token);
            }),
        );
    }
}

impl Handler<Drive> for DecisionElevationActor {
    type Result = ();

    /// Apply every `approved` case of this panel in the store
    /// (findings 1, 3 and 4): claim, re-admit the signed approval,
    /// check the draft, open the pull request and record it.
    fn handle(&mut self, _msg: Drive, ctx: &mut Self::Context) {
        // Nothing is claimed before boot reconciliation has finished: its
        // end sends a drive.
        if !self.gate.may_drive() {
            return;
        }
        let (Some(acsp), Some(store)) = (self.acsp.clone(), self.store.clone()) else {
            return;
        };
        if self.driving {
            self.drive_again = true;
            return;
        }
        self.driving = true;
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                let repo = store.repository_arc();
                acsp.settle_parked_supersessions(&repo).await;
                // Cases the forum did not confirm that may be tried again are
                // released; while the forum cannot confirm anything for a
                // configuration reason nothing
                // is claimed.
                let may_claim =
                    case_application::prepare_drive(&repo, CASE_PREFIX, &acsp.forum()).await;
                let mut opened = Vec::new();
                let mut failed = 0u32;
                let approved = if may_claim {
                    case_application::cases_in(&repo, CASE_PREFIX, CaseState::Approved).await
                } else {
                    Vec::new()
                };
                for case in approved {
                    if case.category.as_deref() != Some(CATEGORY) {
                        continue;
                    }
                    match apply_case(&repo, &acsp, &case.case_id).await {
                        Ok(Some(url)) => opened.push(url),
                        Ok(None) => {}
                        Err(()) => failed += 1,
                    }
                }
                let awaiting = case_application::cases_in(&repo, CASE_PREFIX, CaseState::Elevating)
                    .await
                    .len();
                (opened, failed, awaiting)
            })
            .map(|(opened, failed, awaiting), act, ctx| {
                act.driving = false;
                act.awaiting_merge = awaiting;
                if !opened.is_empty() || failed > 0 {
                    act.elevated_count += opened.len() as u32;
                    if let Some(url) = opened.last() {
                        act.last_pr_url = Some(url.clone());
                    }
                    act.publish_state(ctx);
                }
                if std::mem::take(&mut act.drive_again) {
                    ctx.address().do_send(Drive);
                }
            }),
        );
    }
}

/// Apply one approved decision-elevation case. `Ok(Some(url))` when the pull
/// request opened and was recorded, `Ok(None)` when the case was not
/// claimable now, `Err(())` when it failed (recorded with its reason).
async fn apply_case(
    repo: &SqliteEnrichmentRepository,
    acsp: &AcspClient,
    case_id: &str,
) -> Result<Option<String>, ()> {
    let authority = acsp.decision_authority();
    let (case, decision) = match case_application::claim_for_application(
        repo,
        case_id,
        &authority,
        |id| acsp.own_journaled_request(id),
        decision_draft,
    )
    .await
    {
        Claimed::Ready { case, decision } => (case, decision),
        Claimed::NotClaimable => return Ok(None),
        Claimed::Failed => return Err(()),
    };
    let body = &case.proposal_json;
    let text = |k: &str| {
        body.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let (decision_urn, file_path, summary) =
        (text("decision_urn"), text("file_path"), text("summary"));
    let draft = decision_draft(&case).unwrap_or_default();
    if file_path.is_empty() {
        case_application::fail(repo, case_id, "the case body holds no corpus path").await;
        return Err(());
    }
    if !GitHubPRService::has_github_token() {
        case_application::fail(
            repo,
            case_id,
            "no GitHub token (PRIVATE_REPO_GITHUB_PAT): the pull request cannot be opened; \
             configure the token, then retry",
        )
        .await;
        return Err(());
    }
    // I2, and the confirmation with the forum:
    // immediately before the pull request is requested, the forum is asked
    // about this case and the store once more; a supersession anywhere stops
    // it here, and a forum that cannot confirm it holds only this case.
    let note = match case_application::confirm_at_point_of_use(
        repo,
        case_id,
        &case,
        &acsp.forum(),
        &authority,
        |id| acsp.own_journaled_request(id),
    )
    .await
    {
        case_application::PointOfUse::Stopped | case_application::PointOfUse::Held(_) => {
            return Ok(None)
        }
        case_application::PointOfUse::Failed => return Err(()),
        proceed => proceed.note().map(str::to_string),
    };
    let agent_ctx = AgentContext {
        agent_id: format!("decision-{}", decision_slug(&decision_urn, &summary)),
        agent_type: "decision-elevation".into(),
        task_description: format!("ADR-050 broker-approved elevation of decision {decision_urn}"),
        session_id: None,
        // FR2.4 (EXP-AC-002): no model produced a confidence for this
        // elevation; absence renders as absence.
        confidence: None,
        user_id: "acsp-governance".into(),
    };
    let title = format!("feat(decision): elevate decision '{summary}' to corpus");
    let pr_body = format!(
        "Corpus page for decision record **{summary}**\n\n\
         URN: `{decision_urn}`\n\n\
         Approved via the forum governance panel (ADR-050 decision elevation, case \
         `{case_id}`, signed decision `{}`). The next `force_full` sync re-derives this \
         decision into `urn:ngm:graph:ontology:assert`; signed attribution stays in the \
         provenance graph.\n\n🤖 Generated by Claude Code",
        decision.event_id
    );
    match GitHubPRService::new()
        .open_owned_pull_request(
            &PrOwner::Case(case_id.to_string()),
            &file_path,
            &draft,
            &title,
            &pr_body,
            &agent_ctx,
        )
        .await
    {
        Ok(url) => {
            match repo
                .mark_elevating_noted(case_id, &url, note.as_deref())
                .await
            {
                Ok(true) => {
                    info!("[DecisionElevation] PR created: {url} (case {case_id} elevating)")
                }
                Ok(false) => warn!(
                    "[DecisionElevation] PR {url} opened but case {case_id} was no longer applying"
                ),
                Err(e) => {
                    error!("[DecisionElevation] PR {url} opened but not recorded on {case_id}: {e}")
                }
            }
            Ok(Some(url))
        }
        Err(e) => {
            case_application::fail(
                repo,
                case_id,
                &format!(
                    "pull request creation failed: {e}; the outcome upstream may be unknown, \
                     check the corpus repository before retrying"
                ),
            )
            .await;
            Err(())
        }
    }
}

impl Handler<PollPrs> for DecisionElevationActor {
    type Result = ();

    /// GOV-2: poll the pull request of every `elevating` case in the store;
    /// the URL is durable, so tracking survives a restart (finding 7).
    fn handle(&mut self, _msg: PollPrs, ctx: &mut Self::Context) {
        let (Some(acsp), Some(store)) = (self.acsp.clone(), self.store.clone()) else {
            return;
        };
        if self.polling {
            return;
        }
        self.polling = true;
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                let repo = store.repository_arc();
                let cases = case_application::cases_in(&repo, CASE_PREFIX, CaseState::Elevating).await;
                if cases.is_empty() {
                    return 0;
                }
                if !GitHubPRService::has_github_token() {
                    warn!(
                        "[DecisionElevation] GOV-2 merge poll DEGRADED: {} PR(s) tracked but no GitHub token",
                        cases.len()
                    );
                    return cases.len();
                }
                let pr = GitHubPRService::new();
                let mut still_open = 0;
                for case in cases {
                    let case_id = case.case_id;
                    let Ok(Some(url)) = repo.pull_request_of(&case_id).await else {
                        warn!("[DecisionElevation] case {case_id} is elevating with no pull request recorded");
                        continue;
                    };
                    match pr.pr_state(&url).await {
                        Ok(state) => {
                            let Some(status) = terminal_for_pr_state(state) else {
                                still_open += 1;
                                // Still open: when the forum's verified outcome
                                // is no longer an approval, it is marked for a
                                // person (pending-review), never left silent.
                                if let Some(warning) = case_application::recheck_open_pull_request(
                                    &repo,
                                    &case_id,
                                    &acsp.forum(),
                                    &acsp.decision_authority(),
                                )
                                .await
                                {
                                    warn!("[DecisionElevation] {warning}");
                                }
                                continue;
                            };
                            if let Err(e) = acsp
                                .publish(&build_case_status_update(PANEL_ID, &case_id, status, &url))
                                .await
                            {
                                warn!("[DecisionElevation] GOV-2 31404 publish failed for {case_id}: {e}");
                            }
                            if let Err(e) = repo.resolve_pull_request(&case_id, state == PrState::Merged).await {
                                warn!("[DecisionElevation] GOV-2 terminal status persist failed for {case_id}: {e}; retrying next poll");
                                still_open += 1;
                                continue;
                            }
                            info!("[DecisionElevation] case {case_id} terminal: {status} ({url})");
                        }
                        Err(e) => {
                            warn!("[DecisionElevation] GOV-2 PR state poll failed for {case_id}: {e}");
                            still_open += 1;
                        }
                    }
                }
                still_open
            })
            .map(|open, act, _ctx| {
                act.polling = false;
                act.awaiting_merge = open;
            }),
        );
    }
}

/// GOV-2: map a terminal PR git state to `(31404 status)`. `Open` ⇒ keep polling.
fn terminal_for_pr_state(state: PrState) -> Option<&'static str> {
    match state {
        PrState::Merged => Some("decision_elevated"),
        PrState::ClosedUnmerged => Some("decision_abandoned"),
        PrState::Open => None,
    }
}

/// Adapter making a live [`DecisionElevationActor`] address satisfy the
/// [`DecisionElevationSink`] the governed write door calls. `elevate` is
/// fire-and-forget: `do_send` never blocks, and a dead mailbox is reported as
/// `Err` (the caller logs and ignores — ADR-050 fail-open).
pub struct ActorElevationSink {
    addr: Addr<DecisionElevationActor>,
}

impl ActorElevationSink {
    pub fn new(addr: Addr<DecisionElevationActor>) -> Self {
        Self { addr }
    }
}

impl DecisionElevationSink for ActorElevationSink {
    fn elevate(&self, decision: ElevatedDecision) -> Result<(), String> {
        self.addr
            .try_send(ElevateDecision(decision))
            .map_err(|e| format!("decision-elevation mailbox send failed: {e}"))
    }
}

/// The kind-31402 case spec for an elevated decision. Pure, so the contract
/// vocabulary it emits is unit-testable without an actor or a relay.
fn case_spec_for(
    dec: &ElevatedDecision,
    case_id: &str,
    summary: &str,
    file_path: &str,
    draft: &str,
) -> CaseSpec {
    let causal: Vec<String> = dec
        .input
        .caused
        .iter()
        .chain(dec.input.precedent_for.iter())
        .chain(dec.input.influenced.iter())
        .cloned()
        .collect();
    let priority = if dec.acsp_approved {
        ActionPriority::High
    } else {
        ActionPriority::Medium
    };
    let reasoning = format!(
        "Significant decision (caused {} / precedent {} / influenced {}{}) proposed for the \
         public corpus so the force_full assert-graph rebuild re-derives it (ADR-050).",
        dec.input.caused.len(),
        dec.input.precedent_for.len(),
        dec.input.influenced.len(),
        if dec.input.proposal_urn.is_some() {
            "; governed a graph mutation"
        } else {
            ""
        },
    );
    // The signed request commits to the exact draft an approval applies.
    let mut fields = json!({
        "summary": summary,
        "decision_urn": dec.decision_urn,
        "causal_edges": causal,
        "file_path": file_path,
        "operation": { "kind": "corpus-pr", "file_path": file_path, "draft": draft },
        "acsp_approved": dec.acsp_approved,
    });
    fields[DRAFT_DIGEST_FIELD] = json!(draft_digest(draft));
    CaseSpec {
        case_id: case_id.to_string(),
        title: format!("Elevate decision: {summary}"),
        priority,
        // The contract has no decision-elevation category; the `vc-decelev-`
        // case id carries the distinction.
        category: CaseCategory::KnowledgeEnrichment,
        subject_kind: SubjectKind::AutomationProposal,
        subject_id: dec.decision_urn.clone(),
        request: ActionRequest {
            fields,
            reasoning: Some(reasoning),
            context_url: None,
            risk_tier: Some(ELEVATION_RISK_TIER),
            confidence: None,
            task_properties: None,
            probe: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The decision-elevation 31402 stays inside the forum contract: category
    /// and subject kind parse strictly, and content round-trips the forum type.
    #[test]
    fn decision_case_spec_is_inside_the_forum_contract() {
        use nostr_bbs_core::governance as forum;
        let dec = ElevatedDecision {
            decision_urn: "urn:agentbox:decision:ab:sha256-12-abc".into(),
            input: crate::services::decision_service::DecisionInput {
                summary: "Adopt finality gadget".into(),
                rationale: "r".into(),
                proposal_urn: None,
                caused: vec!["urn:a".into()],
                precedent_for: vec![],
                influenced: vec![],
                considered_inputs: vec![],
                governed_by: vec![],
            },
            agent_did: "did:nostr:ab".into(),
            generated_at: "2026-11-16T00:00:00Z".into(),
            acsp_approved: true,
        };
        let spec = case_spec_for(&dec, "vc-decelev-x", "Adopt finality gadget", "p.md", "d");
        let ev = build_action_request(&spec);
        let tier = crate::services::acsp::events::extract_tag(&ev.tags, "risk-tier");
        assert_eq!(tier, Some("critical"));
        let category = crate::services::acsp::events::extract_tag(&ev.tags, "category").unwrap();
        assert_eq!(category, "knowledge_enrichment");
        serde_json::from_value::<forum::broker::CaseCategory>(category.into())
            .expect("category is in the forum enum");
        let subject = crate::services::acsp::events::extract_tag(&ev.tags, "subject-kind").unwrap();
        serde_json::from_value::<forum::broker::SubjectKind>(subject.into())
            .expect("subject-kind is in the forum enum");
        let parsed: forum::ActionRequest = serde_json::from_str(&ev.content).unwrap();
        assert_eq!(parsed.fields["decision_urn"], dec.decision_urn);
        assert_eq!(parsed.fields["operation"]["file_path"], "p.md");
    }

    #[test]
    fn terminal_pr_state_maps_merge_and_abandon() {
        assert_eq!(
            terminal_for_pr_state(PrState::Merged),
            Some("decision_elevated")
        );
        assert_eq!(
            terminal_for_pr_state(PrState::ClosedUnmerged),
            Some("decision_abandoned")
        );
        assert_eq!(terminal_for_pr_state(PrState::Open), None);
    }

    const NOW: i64 = 1_800_000_000;

    fn row(id: &str, status: &str, opened_at_s: i64, request: Option<&str>) -> EnrichmentProposal {
        let mut body = json!({
            "decision_urn": format!("urn:ngm:kg:decision:{id}"),
            "file_path": format!("decisions/{id}.md"),
            "draft": "# decision page",
            "summary": "a significant decision",
            "opened_at_s": opened_at_s,
        });
        if let Some(r) = request {
            body["request_event_id"] = json!(r);
        }
        EnrichmentProposal {
            case_id: format!("{CASE_PREFIX}{id}"),
            category: Some(CATEGORY.into()),
            source_iri: None,
            proposal_json: body,
            status: status.into(),
            created_at: 7,
            updated_at: 7,
        }
    }

    /// The age clock: the body's `opened_at_s`, else the row's own stamp.
    #[test]
    fn a_case_is_aged_from_when_it_was_opened() {
        assert_eq!(opened_at(&row("a", "pending", NOW, Some("r"))), NOW);
        assert_eq!(opened_at(&row("b", "pending", 0, Some("r"))), 7);
    }

    /// The open-case budget counts every bound pending case: an unbound
    /// legacy row (no request) does not hold a slot, and
    /// a case whose request the relay has not confirmed DOES (an earlier version
    /// had left it out, so the budget no longer bounded what the forum saw).
    #[test]
    fn the_budget_counts_bound_pending_cases_confirmed_or_not() {
        let mut unconfirmed = row("d", "pending", NOW, Some("r"));
        unconfirmed.proposal_json[case_lifecycle::REQUEST_UNCONFIRMED] =
            json!({ "reason": "relay unreachable", "since_ms": 1, "checks": 2 });
        let cases = vec![
            row("a", "pending", NOW, Some("r")),
            row("b", "pending", NOW, None),
            row("c", "approved", NOW, Some("r")),
            unconfirmed,
        ];
        assert_eq!(answerable_open(&cases), 2);
    }
}
