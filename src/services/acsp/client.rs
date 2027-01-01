//! ACSP relay client: signs unsigned ACSP events with the panel keypair and
//! publishes them to the forum relay; subscribes to kind-31403 ActionResponse
//! events so agentic actors receive human decisions.
//!
//! Built on `nostr_sdk::Client` (relay pool with automatic reconnection, OK
//! acknowledgement handling, subscription streams) — no hand-rolled relay
//! websockets.
//!
//! The relay only accepts kinds 31400-31402 from pubkeys registered in its
//! `agent_registry` D1 table; [`AcspClient::pubkey_hex`] is logged at startup
//! so an admin can register it (`POST /api/governance/agents/register`,
//! NIP-98 admin-gated). Until registered, publishes fail with
//! `blocked: pubkey not in agent registry` — surfaced as an error here.

use log::{debug, info, warn};
use nostr_sdk::prelude::*;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::{fs, io::Write, path::PathBuf, sync::Arc};

use super::events::{UnsignedAcspEvent, KIND_ACTION_RESPONSE};
use crate::adapters::sqlite_enrichment_repository::{
    CaseState, DecisionCursor, DecisionProvenance, EnrichmentStoreError, ParkedSupersession,
    SqliteEnrichmentRepository, StoredSupersession, SupersessionEffect, SupersessionOutcome,
};
use crate::services::signed_decision::{DecisionChannel, VerifiedDecision};
use crate::utils::log_filter::{own_words, WORDS_LEFT_OUT};

/// A signed decision the relay delivered for a case this server opened, as
/// admitted by the one shared admission
/// ([`crate::handlers::enrichment_proposals_handler::admit_signed_decision`]).
///
/// It wraps the sealed [`VerifiedDecision`] and nothing else: no public
/// fields, no `Default`, no constructor outside this module. Who decided, with
/// which roster label, answering which request, is read from the verified
/// event, so a `CaseDecision` cannot carry an attribution claim of its own.
/// Until the independent review of 2026-12-21 (second, informational item) it
/// was a struct of public fields with `Default`, and the elevation actors
/// attributed a decision from its `responder_pubkey` string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseDecision(VerifiedDecision);

impl CaseDecision {
    /// The verified decision.
    pub fn verified(&self) -> &VerifiedDecision {
        &self.0
    }

    /// The case id (the 31402/31403 `d` tag).
    pub fn case_id(&self) -> &str {
        &self.0.case_id
    }

    /// The decision verb from the signed content.
    pub fn action(&self) -> &str {
        &self.0.action
    }

    /// A stable, per-decision correlation key: the signed event id.
    pub fn correlation_id(&self) -> &str {
        &self.0.event_id
    }

    /// Seconds between the decision being signed and `observed_at` (also
    /// epoch seconds). Saturates at zero for an event dated in the future.
    pub fn lag_seconds(&self, observed_at: u64) -> u64 {
        observed_at.saturating_sub(self.0.created_at)
    }
}

pub struct AcspClient {
    keys: Keys,
    client: Client,
    request_dir: PathBuf,
    /// The forum's API origin ([`super::forum_confirmation::FORUM_API_URL_ENV`]),
    /// asked before every application (point-of-use confirmation).
    forum_api: Option<String>,
    http: reqwest::Client,
}

impl AcspClient {
    /// Build from a 64-hex secret key and connect the relay pool to the forum
    /// relay.
    pub async fn connect(secret_hex: &str, forum_relay_url: &str) -> Result<Self, String> {
        let secret_key =
            SecretKey::from_hex(secret_hex).map_err(|e| format!("ACSP secret key: {e}"))?;
        let keys = Keys::new(secret_key);
        let client = Client::new(keys.clone());
        client.add_relay(forum_relay_url).await.map_err(|e| {
            format!(
                "ACSP add_relay: {}",
                words_of_the_relay(&[forum_relay_url], &e.to_string())
            )
        })?;
        // nostr-sdk connects in the background and keeps retrying; an
        // unreachable relay surfaces later as nostr_relay_pool errors.
        client.connect().await;
        info!(
            "[ACSP] panel identity {} connecting to {} in the background (register this pubkey in the relay agent_registry)",
            keys.public_key().to_hex(),
            crate::utils::log_filter::origin(forum_relay_url)
        );
        let request_dir =
            PathBuf::from(std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".into()))
                .join("acsp-requests");
        let mut directory = fs::DirBuilder::new();
        directory.recursive(true);
        #[cfg(unix)]
        directory.mode(0o700);
        directory
            .create(&request_dir)
            .map_err(|e| format!("ACSP request journal: {e}"))?;
        // Validated here, at start-up, not at first use:
        // a refused or missing URL disables applying for the
        // process, said once, and shown on the lifecycle view; decisions are
        // still recorded.
        let forum_api = std::env::var(super::forum_confirmation::FORUM_API_URL_ENV).ok();
        let validated = super::forum_confirmation::forum_api_url(forum_api.as_deref());
        static SAID: std::sync::Once = std::sync::Once::new();
        match &validated {
            Ok(api) => SAID.call_once(|| {
                info!("[ACSP] the forum's decisions API at {} confirms every case before it is applied", crate::utils::log_filter::origin(api))
            }),
            Err(why) => {
                super::forum_confirmation::process_health().set_permanent_fault(why);
                SAID.call_once(|| {
                    log::error!(
                        "[ACSP] APPLYING IS DISABLED: {why}. No approved case is claimed or applied until this is \
                         corrected and the server restarted (they stay approved, not failed; GET \
                         /api/broker/cases/lifecycle shows why); decisions are still recorded"
                    )
                });
            }
        }
        let http =
            super::forum_confirmation::forum_http_client().map_err(|e| format!("ACSP {e}"))?;
        // Once per process: which roster keys the forum does not list as able
        // to decide, said once at INFO as "could not be checked":
        // the check cannot see static admins or per-case delegations.
        static ROSTER_CHECKED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !ROSTER_CHECKED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let http = http.clone();
            let api = validated.clone().ok();
            let relay_http = super::forum_confirmation::relay_http_origin(forum_relay_url);
            let secret = keys.secret_key().to_secret_bytes();
            tokio::spawn(async move {
                let (roster, _) = live_authority()();
                for line in super::forum_confirmation::roster_coverage(
                    &http,
                    relay_http.as_deref(),
                    api.as_deref(),
                    &secret,
                    &roster,
                )
                .await
                {
                    info!("[ACSP] roster check against the forum: {line}");
                }
            });
        }
        Ok(Self {
            keys,
            client,
            request_dir,
            forum_api,
            http,
        })
    }

    /// The forum as this server asks it before applying a case: the
    /// decisions API (NIP-98 under the panel key) and the relay, reporting
    /// into the process's [`super::forum_confirmation::process_health`].
    pub(crate) fn forum(&self) -> super::forum_confirmation::LiveForum {
        super::forum_confirmation::LiveForum::new(
            self.forum_api.as_deref(),
            self.http.clone(),
            self.keys.secret_key().to_secret_bytes(),
            self.client.clone(),
            super::forum_confirmation::process_health(),
        )
    }

    /// x-only pubkey (hex) — must be registered in the relay's agent_registry.
    pub fn pubkey_hex(&self) -> String {
        self.keys.public_key().to_hex()
    }

    /// Sign an unsigned ACSP event and publish it, awaiting relay
    /// acknowledgement from the pool. A case-opening request goes through
    /// [`Self::publish_request`]; an unconfirmed one is only logged here, so
    /// an actor that opens cases calls that instead.
    pub async fn publish(&self, ev: &UnsignedAcspEvent) -> Result<String, String> {
        self.publish_request(ev).await.map(|p| p.event_id)
    }

    /// [`Self::publish`], saying whether a case-opening request is
    /// unconfirmed: the relay did not answer and could not confirm it holds
    /// the request. The case is then stamped
    /// unconfirmed and re-checked each cycle ([`Self::recheck_request`]).
    pub async fn publish_request(
        &self,
        ev: &UnsignedAcspEvent,
    ) -> Result<RequestPublication, String> {
        let tags: Vec<Tag> = ev
            .tags
            .iter()
            .filter(|t| !t.is_empty())
            .map(|t| Tag::custom(TagKind::Custom(t[0].clone().into()), t[1..].to_vec()))
            .collect();

        let event = EventBuilder::new(Kind::Custom(ev.kind), &ev.content)
            .tags(tags)
            .sign_with_keys(&self.keys)
            .map_err(|e| format!("ACSP sign failed: {e}"))?;

        // Retain the exact signed payload before publication. A failed publish
        // can leave an unacknowledged request, but never an unbound decision.
        if ev.kind == super::events::KIND_ACTION_REQUEST {
            persist_once(
                &self.request_dir.join(format!("{}.json", event.id)),
                event.as_json().as_bytes(),
            )
            .map_err(|e| format!("ACSP request journal: {e}"))?;
            // A case-opening request: a temporary refusal is retried, and a
            // transport failure never closes the case while the relay may
            // hold the request. The same signed
            // event (same id) is re-sent each time.
            let client = &self.client;
            let event = &event;
            let outcome = publish_with_retries(
                PUBLISH_ATTEMPTS,
                PUBLISH_BACKOFF,
                || async move { send_attempt(client, event).await },
                || async move { relay_holds(client, event).await },
            )
            .await?;
            let unconfirmed = match outcome {
                PublishOutcome::Stored => None,
                PublishOutcome::Unconfirmed(why) => {
                    warn!(
                        "[ACSP] request {} for case {} unconfirmed ({why}); the case stays bound to it, \
                         counting against the open-case budget, and the relay is asked again each cycle",
                        event.id,
                        event.tags.identifier().unwrap_or_default()
                    );
                    Some(why)
                }
            };
            debug!("[ACSP] published kind {} event {}", ev.kind, event.id);
            return Ok(RequestPublication {
                event_id: event.id.to_hex(),
                unconfirmed,
            });
        }
        let output = match self.client.send_event(&event).await {
            Ok(output) => output,
            Err(e) => {
                let why = words_of_relays(&self.client, &e.to_string()).await;
                return Err(format!("ACSP publish failed: {why}"));
            }
        };
        if output.success.is_empty() {
            return Err(format!("forum rejected: {}", refusal(&output.failed)));
        }
        debug!("[ACSP] published kind {} event {}", ev.kind, output.id());
        Ok(RequestPublication {
            event_id: output.id().to_hex(),
            unconfirmed: None,
        })
    }

    /// Ask the relay again about an unconfirmed case-opening request:
    /// the SAME signed event, read back from the
    /// request journal, is looked up by id and, when the relay does not hold
    /// it, re-sent (a relay that stored it meanwhile answers `duplicate:`).
    ///
    /// A request this server can no longer send (not in the journal, signed
    /// by another panel key, unreadable) is still looked up by id: held is
    /// held; otherwise it is [`RequestCheck::NotResendable`], never a refusal,
    /// because the relay was not the one that said no and may
    /// hold it.
    pub async fn recheck_request(&self, request_id: &str) -> RequestCheck {
        let journaled = match self.own_journaled_request(request_id) {
            None => Err(format!(
                "the signed request {request_id} is not in this server's request journal under its panel key"
            )),
            Some(j) => serde_json::to_string(&j)
                .map_err(|e| e.to_string())
                .and_then(|j| Event::from_json(j).map_err(|e| e.to_string()))
                .map_err(|e| format!("the journaled request {request_id} is unreadable: {e}")),
        };
        let client = &self.client;
        match journaled {
            Ok(event) => {
                let event = &event;
                recheck_with(
                    || async move { send_attempt(client, event).await },
                    || async move { relay_holds(client, event).await },
                )
                .await
            }
            Err(why) => self.look_up_request(request_id, why).await,
        }
    }

    /// Ask the relay whether it holds `request_id`, and send nothing: `why`
    /// says for what reason it is not sent again.
    pub async fn look_up_request(&self, request_id: &str, why: String) -> RequestCheck {
        let held = match EventId::from_hex(request_id) {
            Ok(id) => relay_holds_id(&self.client, id).await,
            Err(_) => None,
        };
        recheck_unsendable(held, why)
    }

    /// Forward an event someone else already signed (a human's kind-31403
    /// decision) to the forum relay unchanged. VisionClaw adds no signature of
    /// its own, so the forum records the decision under the human's key.
    pub async fn publish_signed(
        &self,
        ev: &nostr_bbs_core::event::NostrEvent,
    ) -> Result<String, String> {
        let json = serde_json::to_string(ev).map_err(|e| format!("ACSP forward: {e}"))?;
        let event = Event::from_json(json).map_err(|e| format!("ACSP forward: {e}"))?;
        let output = match self.client.send_event(&event).await {
            Ok(output) => output,
            Err(e) => {
                let why = words_of_relays(&self.client, &e.to_string()).await;
                return Err(format!("ACSP forward failed: {why}"));
            }
        };
        if output.success.is_empty() {
            return Err(format!("forum rejected: {}", refusal(&output.failed)));
        }
        Ok(output.id().to_hex())
    }

    /// Hand the relay an event that a person has signed, once. Without an answer the
    /// relay is asked whether it holds the event, and it is not sent again.
    pub(crate) async fn deliver(&self, ev: &nostr_bbs_core::event::NostrEvent) -> SendAttempt {
        let event = match serde_json::to_string(ev)
            .map_err(|e| e.to_string())
            .and_then(|json| Event::from_json(json).map_err(|e| e.to_string()))
        {
            Ok(event) => event,
            Err(e) => return SendAttempt::Refused(format!("invalid: {e}")),
        };
        match send_attempt(&self.client, &event).await {
            SendAttempt::Transport(_) if relay_holds(&self.client, &event).await == Some(true) => {
                SendAttempt::Stored
            }
            answer => answer,
        }
    }

    /// The stored events that match. A read that fails is not an empty one.
    pub(crate) async fn read(&self, filter: Filter) -> Result<Vec<Event>, String> {
        fetch_filter(&self.client, filter, RELAY_LOOKUP_TIMEOUT).await
    }

    /// The forum's answer to a GET, `signed` (NIP-98) with the panel key if it asks for that.
    pub(crate) async fn get_json(
        &self,
        url: &str,
        signed: bool,
    ) -> Result<serde_json::Value, String> {
        let mut request = self.http.get(url);
        if signed {
            let secret = self.keys.secret_key().to_secret_bytes();
            let auth = nostr_bbs_core::nip98::sign_request_header(&secret, url, "GET", None)
                .map_err(|e| e.to_string())?;
            request = request.header(reqwest::header::AUTHORIZATION, auth);
        }
        let answer = request
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if !answer.status().is_success() {
            return Err(format!(
                "{} answered {}",
                crate::utils::log_filter::origin(url),
                answer.status()
            ));
        }
        let body = super::forum_confirmation::bounded_body(answer)
            .await
            .map_err(|e| format!("{e:?}"))?;
        serde_json::from_slice(&body).map_err(|e| e.to_string())
    }

    /// The signed kind-31402 this client published with id `request_id`, read
    /// back from its request journal, or `None` when it never published one.
    pub fn journaled_request(&self, request_id: &str) -> Option<nostr_bbs_core::event::NostrEvent> {
        read_journal(&self.request_dir, request_id)
    }

    /// Prune the request journal against `repo` ([`prune_request_journal`]).
    pub async fn prune_request_journal(&self, repo: &SqliteEnrichmentRepository) {
        let now = std::time::SystemTime::now();
        match repo.request_bindings().await {
            Ok(bindings) => {
                let removed = prune_request_journal(&self.request_dir, &bindings, now);
                if removed > 0 {
                    info!("[ACSP] request journal: pruned {removed} request(s) of closed cases");
                }
            }
            Err(e) => warn!("[ACSP] request journal not pruned: case store unreadable: {e}"),
        }
    }

    /// The authority a decision is admitted under now: the roster and
    /// agent-only policy from the environment, this service's panel key as
    /// its agent key, and the clock.
    pub(crate) fn decision_authority(
        &self,
    ) -> crate::handlers::enrichment_proposals_handler::DecisionAuthority {
        let (roster, policy) = live_authority()();
        crate::handlers::enrichment_proposals_handler::DecisionAuthority {
            roster,
            agent_keys: [self.keys.public_key().to_hex()].into_iter().collect(),
            policy,
            now_s: crate::handlers::enrichment_proposals_handler::now_s(),
        }
    }

    /// The signed kind-31402 `request_id` from the journal, only when this
    /// service's panel key signed it.
    pub(crate) fn own_journaled_request(
        &self,
        request_id: &str,
    ) -> Option<nostr_bbs_core::event::NostrEvent> {
        let panel = self.keys.public_key().to_hex();
        read_journal(&self.request_dir, request_id)
            .filter(|r| r.pubkey.eq_ignore_ascii_case(&panel))
    }

    /// Settle every parked supersession whose target is now recorded
    /// ([`settle_parked_supersessions`]) under the live authority.
    pub async fn settle_parked_supersessions(&self, repo: &SqliteEnrichmentRepository) {
        settle_parked_supersessions(repo, &self.decision_authority()).await;
    }

    /// The relay intake for kind-31403 ActionResponse events whose d-tag
    /// starts with `case_prefix` (each agentic actor namespaces its case ids,
    /// e.g. `vc-elev-`). Since the point-of-use confirmation (added
    /// 2026-12-21) it is a NOTIFICATION: it records the decisions
    /// and supersessions it sees, so the local view is fresh and the common
    /// path is fast, and wakes the owning actor; nothing about whether a case
    /// may be applied depends on it seeing every event, because the forum is
    /// asked about each case immediately before it is applied
    /// ([`super::forum_confirmation`]). In order:
    ///
    /// 1. the live subscription is requested (from the stored cursor less
    ///    [`CURSOR_OVERLAP_SECS`], or from this process's start), so events
    ///    published from here on are held in the notification channel; a
    ///    failed request is tried again with a back-off;
    /// 2. a paged read from the same point refreshes the local view
    ///    ([`refresh`]); a failure is logged and the intake carries on live;
    /// 3. the held notifications, then every later one, run through the same
    ///    intake ([`pump_decisions`]); after a lag, and whenever the relay
    ///    connection comes back after a loss, the window from the cursor is
    ///    read again the same way, failing soft.
    ///
    /// It runs until the receiver side of `sink` drops. The SDK pool owns
    /// reconnection. Without a case store nothing can be recorded, so it
    /// returns at once, logged.
    pub async fn run_decision_subscription(
        &self,
        case_prefix: String,
        sink: tokio::sync::mpsc::UnboundedSender<CaseDecision>,
        cursor: Option<Arc<SqliteEnrichmentRepository>>,
    ) {
        let now = Timestamp::now().as_u64();
        let Some(repo) = cursor.clone() else {
            warn!("[ACSP] decision intake '{case_prefix}': no case store, so no decision can be recorded; not started");
            return;
        };
        let stored = match repo.decision_cursor(&case_prefix).await {
            Ok(c) => c,
            Err(e) => {
                warn!("[ACSP] decision intake '{case_prefix}': cursor unreadable ({e}); reading from this process's start");
                None
            }
        };
        let started = u64::try_from(
            crate::adapters::sqlite_enrichment_repository::lifecycle::ProcessMarker::current()
                .started_at_ms
                / 1000,
        )
        .unwrap_or(now);
        let since = subscription_since(stored.as_ref(), started.min(now));
        info!(
            "[ACSP] decision intake '{case_prefix}': live from {since} (cursor {:?}), with a refresh of the local view",
            stored
                .as_ref()
                .map(|c| (c.created_at_s, c.event_id.as_str()))
        );
        // Held from before the live REQ, so nothing published during the
        // refresh is missed by this intake (and nothing depends on it).
        let notifications = self.client.notifications();
        let filter = Filter::new()
            .kind(Kind::Custom(KIND_ACTION_RESPONSE))
            .since(Timestamp::from(since));
        let mut wait = SUBSCRIBE_RETRY_FIRST;
        loop {
            match self.client.subscribe(filter.clone(), None).await {
                Ok(_) => break,
                Err(e) => {
                    warn!(
                        "[ACSP] decision intake '{case_prefix}': subscribe failed ({e}); trying again in {} s \
                         (applications do not wait for it: each case is confirmed with the forum)",
                        wait.as_secs()
                    );
                    if sink.is_closed() {
                        return;
                    }
                    tokio::time::sleep(wait).await;
                    wait = (wait * 2).min(SUBSCRIBE_RETRY_MAX);
                }
            }
        }

        let intake = DecisionIntake {
            request_dir: self.request_dir.clone(),
            panel_pubkey: self.keys.public_key(),
            case_prefix,
            cursor,
            authority: live_authority(),
            clock: system_clock(),
            retained: std::sync::Mutex::new(Vec::new()),
        };
        let client = self.client.clone();
        let pages = |req: PageRequest| {
            let client = client.clone();
            async move { fetch_page(&client, req, LAG_REFETCH_TIMEOUT).await }
        };
        match refresh(&intake, &sink, since, pages).await {
            Ok(r) => info!(
                "[ACSP] decision intake '{}': local view refreshed ({} event(s) in {} page(s) since {since}{}); live from now",
                intake.case_prefix,
                r.events,
                r.pages,
                if r.store_failures > 0 { format!(", {} kept to retry after a store failure", r.store_failures) } else { String::new() }
            ),
            Err(e) => warn!(
                "[ACSP] decision intake '{}': refresh of the local view FAILED: {e}; carrying on live (no application \
                 depends on it: each case is confirmed with the forum before it is applied)",
                intake.case_prefix
            ),
        }
        let reconnected = watch_reconnects(&self.client).await;
        let client = self.client.clone();
        let refetch = move |since: u64| {
            let client = client.clone();
            async move {
                let pages = |req: PageRequest| {
                    let client = client.clone();
                    async move { fetch_page(&client, req, LAG_REFETCH_TIMEOUT).await }
                };
                read_back(since, pages).await.map(|back| back.events)
            }
        };
        pump_decisions(&intake, notifications, reconnected, &sink, since, refetch).await;
    }
}

/// The first wait before a failed live subscribe is tried again.
pub const SUBSCRIBE_RETRY_FIRST: std::time::Duration = std::time::Duration::from_secs(5);
/// The longest wait between subscribe attempts.
pub const SUBSCRIBE_RETRY_MAX: std::time::Duration = std::time::Duration::from_secs(300);

/// A receiver that yields once each time a relay of `client`'s pool comes
/// back to `Connected` after it was not (the pool re-sends the live REQ by
/// itself, unpaged; the intake then refreshes the window from the cursor,
/// paged). `None` when the pool has no relay to watch.
async fn watch_reconnects(client: &Client) -> Option<tokio::sync::mpsc::UnboundedReceiver<()>> {
    let relays = client.relays().await;
    if relays.is_empty() {
        return None;
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    for (url, relay) in relays {
        let tx = tx.clone();
        let mut notes = relay.notifications();
        tokio::spawn(async move {
            let mut lost = false;
            loop {
                match notes.recv().await {
                    Ok(RelayNotification::RelayStatus { status }) => {
                        if status == RelayStatus::Connected {
                            if lost {
                                info!("[ACSP] relay {} connected again; refreshing decisions from the cursor", crate::utils::log_filter::origin(url.as_str()));
                                if tx.send(()).is_err() {
                                    return;
                                }
                            }
                            lost = false;
                        } else if matches!(
                            status,
                            RelayStatus::Disconnected
                                | RelayStatus::Terminated
                                | RelayStatus::Sleeping
                        ) {
                            lost = true;
                        }
                    }
                    Ok(RelayNotification::Shutdown)
                    | Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                    // Status changes skipped in a lag: assume one was lost.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => lost = true,
                    Ok(_) => {}
                }
                if tx.is_closed() {
                    return;
                }
            }
        });
    }
    Some(rx)
}

/// How long one page of a refresh or re-read may take before it counts
/// as failed.
pub const LAG_REFETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

// ---------------------------------------------------------------------------
// Reading the relay back, page by page
// ---------------------------------------------------------------------------

/// The most events one page asks the relay for. The forum relay answers a
/// filter with at most its `limit` (500 when absent, clamped to 1000),
/// newest first by `created_at` (`nostr-bbs-relay-worker`
/// `relay_do/storage.rs` `query_events_checked`, `relay_do/filter.rs`
/// `build_filter_query`, at `fix/estate-audit-2026-12-20` 55d197c9), so a
/// read without paging silently lost everything older than the newest 500
/// kind-31403 events forum-wide. 500 also stays inside nostr-sdk's 512-event
/// stream buffer per relay.
pub const CATCH_UP_PAGE_LIMIT: usize = 500;

/// The most pages one read-back takes (100 000 events) before it gives up.
/// Since the point-of-use confirmation a read-back only refreshes the local
/// view, so giving up is logged and nothing else.
pub const CATCH_UP_MAX_PAGES: usize = 200;

/// One page of a read-back: kind-31403 events with `since <= created_at <=
/// until` (both inclusive, as NIP-01 and the forum relay apply them; no
/// `until` on the first page), at most `limit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PageRequest {
    pub since: u64,
    pub until: Option<u64>,
    pub limit: usize,
}

/// What a completed read-back found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReadBack {
    /// Every event in the window, once each, in signed order (`created_at`,
    /// then event id).
    pub events: Vec<Event>,
    /// Pages read.
    pub pages: usize,
}

/// What a completed refresh did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Events read back (every kind-31403 in the window, any case).
    pub events: usize,
    /// Pages read.
    pub pages: usize,
    /// Events whose recording failed in the store: kept by the intake and
    /// tried again before its next event.
    pub store_failures: usize,
}

/// Read back every kind-31403 event signed at or after `since`, page by
/// page, through `fetch`, newest first, until a page comes back empty.
///
/// The relay pages by `created_at` only (it has no cursor by event id), so
/// each next page asks `until` = the oldest second seen so far, inclusive,
/// and events already seen there are recognised by id (the tie-break). A
/// page that brings nothing new is entirely at that second: the next page
/// starts one second earlier. A page cut short (the relay drops NIP-40
/// expired rows after its LIMIT) never ends the read; only an empty page
/// does.
///
/// `Err` when the window cannot be read completely: a page failed (timeout,
/// the relay closed the read, the pool shut down), a full page of events
/// shares one second (no `until` can page past them, and a full page cannot
/// be told from more), or more than
/// [`CATCH_UP_MAX_PAGES`] pages were needed. Since the point-of-use
/// confirmation none of these stops anything: the caller logs it.
pub(crate) async fn read_back<F, Fut>(since: u64, mut fetch: F) -> Result<ReadBack, String>
where
    F: FnMut(PageRequest) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Event>, String>>,
{
    let mut seen: std::collections::HashSet<EventId> = std::collections::HashSet::new();
    let mut events: Vec<Event> = Vec::new();
    let mut until: Option<u64> = None;
    for page in 1..=CATCH_UP_MAX_PAGES {
        let req = PageRequest {
            since,
            until,
            limit: CATCH_UP_PAGE_LIMIT,
        };
        let got = fetch(req)
            .await
            .map_err(|e| format!("page {page} (since {since}, until {until:?}): {e}"))?;
        // A relay that answers outside the window is not trusted for it.
        let got: Vec<Event> = got
            .into_iter()
            .filter(|e| {
                e.created_at.as_u64() >= since && until.is_none_or(|u| e.created_at.as_u64() <= u)
            })
            .collect();
        if got.is_empty() {
            events.sort_by_key(|e| (e.created_at, e.id));
            return Ok(ReadBack {
                events,
                pages: page,
            });
        }
        let oldest = got
            .iter()
            .map(|e| e.created_at.as_u64())
            .min()
            .unwrap_or(since);
        let full = got.len() >= CATCH_UP_PAGE_LIMIT;
        let mut fresh = 0usize;
        for e in got {
            if seen.insert(e.id) {
                events.push(e);
                fresh += 1;
            }
        }
        until = if fresh == 0 {
            // Everything here is at the second `until` names, already seen.
            if full {
                return Err(format!(
                    "{CATCH_UP_PAGE_LIMIT} or more events are dated second {oldest}; the relay cannot be paged past them"
                ));
            }
            match oldest.checked_sub(1) {
                Some(u) if u >= since => Some(u),
                _ => {
                    events.sort_by_key(|e| (e.created_at, e.id));
                    return Ok(ReadBack {
                        events,
                        pages: page,
                    });
                }
            }
        } else {
            Some(oldest)
        };
    }
    Err(format!(
        "more than {CATCH_UP_MAX_PAGES} pages of {CATCH_UP_PAGE_LIMIT} events since {since}; not caught up"
    ))
}

/// Refresh the local view: read back every event since `since`
/// ([`read_back`]) and run each through `intake` in signed order. Best
/// effort since the point-of-use confirmation:
/// nothing waits for it and nothing about whether a case may be applied
/// depends on it. A read that fails delivers nothing (`Err`, logged by the
/// caller). An event whose recording fails in the store is kept by the
/// intake and tried again before its next event, and while one is kept the
/// cursor does not move; the rest of the window is still recorded.
/// Before the redesign this was the boot catch-up, which had also to REACH
/// the stored cursor and held every application until it completed;
/// those rules could lock
/// elevation for ever.
pub(crate) async fn refresh<F, Fut>(
    intake: &DecisionIntake,
    sink: &tokio::sync::mpsc::UnboundedSender<CaseDecision>,
    since: u64,
    fetch: F,
) -> Result<Refreshed, String>
where
    F: FnMut(PageRequest) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Event>, String>>,
{
    let back = read_back(since, fetch).await?;
    let before = intake.retained_count();
    for event in &back.events {
        if !intake.deliver(event, sink).await {
            return Err("the decision sink closed during the refresh".into());
        }
    }
    Ok(Refreshed {
        events: back.events.len(),
        pages: back.pages,
        store_failures: intake.retained_count().saturating_sub(before),
    })
}

/// The events one filter matches on `client`'s relays, read to the end of
/// stored events (EOSE). `Err` when the relay does not answer within
/// `timeout`, closes the read, or the pool's notifications were skipped
/// while reading, so a failed read is never taken for an empty one
/// (nostr-sdk's own `fetch_events` returns what it has on a timeout).
pub(crate) async fn fetch_filter(
    client: &Client,
    filter: Filter,
    timeout: std::time::Duration,
) -> Result<Vec<Event>, String> {
    let id = SubscriptionId::generate();
    let mut notifications = client.notifications();
    let opts = SubscribeAutoCloseOptions::default()
        .exit_policy(ReqExitPolicy::ExitOnEOSE)
        .timeout(Some(timeout));
    let sent = client.subscribe_with_id(id.clone(), filter, Some(opts));
    let output = match sent.await {
        Ok(output) => output,
        Err(e) => {
            let why = words_of_relays(client, &e.to_string()).await;
            return Err(format!("the read could not be sent: {why}"));
        }
    };
    if output.success.is_empty() {
        let failed = output.failed.iter().map(|(relay, why)| {
            let why = words_of_the_relay(&[relay.as_str()], why);
            format!(
                "{}: {why}",
                crate::utils::log_filter::origin(relay.as_str())
            )
        });
        return Err(format!(
            "no relay took the read: {}",
            failed.collect::<Vec<_>>().join(", ")
        ));
    }
    let deadline = tokio::time::Instant::now() + timeout;
    let mut events = Vec::new();
    loop {
        let next = match tokio::time::timeout_at(deadline, notifications.recv()).await {
            Ok(n) => n,
            Err(_) => {
                client.unsubscribe(&id).await;
                return Err(format!(
                    "the relay sent no end of stored events within {} s",
                    timeout.as_secs()
                ));
            }
        };
        match next {
            Ok(RelayPoolNotification::Message { relay_url, message }) => match message {
                RelayMessage::Event {
                    subscription_id,
                    event,
                } if *subscription_id == id => events.push(event.into_owned()),
                RelayMessage::EndOfStoredEvents(sid) if *sid == id => return Ok(events),
                RelayMessage::Closed {
                    subscription_id,
                    message,
                } if *subscription_id == id => {
                    return Err(format!(
                        "the relay closed the read: {}",
                        words_of_the_relay(&[relay_url.as_str()], &message)
                    ))
                }
                _ => {}
            },
            Ok(RelayPoolNotification::Shutdown) => return Err("the relay pool shut down".into()),
            Ok(_) => {}
            Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                client.unsubscribe(&id).await;
                return Err(format!(
                    "{n} relay notifications were skipped while reading"
                ));
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                return Err("the relay pool's notifications closed".into())
            }
        }
    }
}

/// One page of a read-back from the relay through `client` ([`fetch_filter`]).
async fn fetch_page(
    client: &Client,
    req: PageRequest,
    timeout: std::time::Duration,
) -> Result<Vec<Event>, String> {
    let mut filter = Filter::new()
        .kind(Kind::Custom(KIND_ACTION_RESPONSE))
        .since(Timestamp::from(req.since))
        .limit(req.limit);
    if let Some(u) = req.until {
        filter = filter.until(Timestamp::from(u));
    }
    fetch_filter(client, filter, timeout).await
}

/// Every kind-31403 the relay still stores for `case_id`: a `REQ` filtered by
/// `#d` (the forum serves an exact tag through its tag path, which orders
/// ties by id), as forum events. A full page cannot be told from more, so it
/// is `Err`. Used by the point-of-use confirmation beside the decisions API.
pub(crate) async fn case_events(
    client: &Client,
    case_id: &str,
    timeout: std::time::Duration,
) -> Result<Vec<nostr_bbs_core::event::NostrEvent>, String> {
    let filter = Filter::new()
        .kind(Kind::Custom(KIND_ACTION_RESPONSE))
        .identifier(case_id)
        .limit(CATCH_UP_PAGE_LIMIT);
    let events = fetch_filter(client, filter, timeout).await?;
    if events.len() >= CATCH_UP_PAGE_LIMIT {
        return Err(format!("the relay holds {CATCH_UP_PAGE_LIMIT} or more decisions on case {case_id}; not read to the end"));
    }
    events
        .iter()
        .map(|e| {
            serde_json::from_str::<nostr_bbs_core::event::NostrEvent>(&e.as_json())
                .map_err(|err| format!("relay event {} is not a forum event: {err}", e.id))
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Publishing a case-opening request
// ---------------------------------------------------------------------------

/// Attempts at publishing one case-opening request before giving up.
pub const PUBLISH_ATTEMPTS: u32 = 3;
/// Back-off between attempts, multiplied by the attempt number.
pub const PUBLISH_BACKOFF: std::time::Duration = std::time::Duration::from_secs(2);
/// How long asking the relay whether it holds a request may take.
pub const RELAY_LOOKUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// How one attempt to send a signed event ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SendAttempt {
    /// The relay stored it (`OK true`, or `OK false` with `duplicate:`).
    Stored,
    /// `OK false` with this reason: the relay did not store it.
    Refused(String),
    /// No relay answer (connection failure, timeout): the relay may have
    /// stored it.
    Transport(String),
}

/// What publishing an event came to: its id, and for a case-opening request
/// the reason the relay could not confirm it holds it, if it could not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestPublication {
    pub event_id: String,
    pub unconfirmed: Option<String>,
}

/// What asking the relay again about an unconfirmed request
/// came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestCheck {
    /// The relay holds it: it said so, or the re-sent event was stored or
    /// answered `duplicate:`.
    Held,
    /// The relay refused it for good (`blocked:`, `invalid:`, …), or it can
    /// no longer be sent: the case closes as `publish_failed`.
    Refused(String),
    /// The relay could not be reached, or refused for now: ask again next
    /// cycle, up to the bound.
    Unreachable(String),
    /// This server cannot send the request again (it is not in the request
    /// journal under the panel key, or unreadable) and the relay did not say
    /// it holds it. Not a refusal: the relay may
    /// hold it. Counted like `Unreachable`, closing at the bound with a
    /// reason that says so.
    NotResendable(String),
}

/// A re-check of a request this server cannot send again: `held` is the
/// relay's answer to a lookup by id (`None`: it could not be asked).
pub(crate) fn recheck_unsendable(held: Option<bool>, why: String) -> RequestCheck {
    match held {
        Some(true) => RequestCheck::Held,
        Some(false) => {
            RequestCheck::NotResendable(format!("{why}; the relay does not hold it yet"))
        }
        None => RequestCheck::NotResendable(format!(
            "{why}; the relay could not be asked whether it holds it"
        )),
    }
}

/// One re-check of an unconfirmed request: ask the relay for it by id
/// (`lookup`); held is held; not held re-sends the same signed event
/// (`send`); a lookup that cannot be answered is unreachable.
pub(crate) async fn recheck_with<S, SF, L, LF>(send: S, lookup: L) -> RequestCheck
where
    S: FnOnce() -> SF,
    SF: std::future::Future<Output = SendAttempt>,
    L: FnOnce() -> LF,
    LF: std::future::Future<Output = Option<bool>>,
{
    match lookup().await {
        Some(true) => RequestCheck::Held,
        None => RequestCheck::Unreachable(
            "the relay could not be asked whether it holds the request".into(),
        ),
        Some(false) => match send().await {
            SendAttempt::Stored => RequestCheck::Held,
            SendAttempt::Refused(r) if is_transient_refusal(&r) => {
                RequestCheck::Unreachable(format!("forum rejected: {r} (temporary refusal)"))
            }
            SendAttempt::Refused(r) => RequestCheck::Refused(format!("forum rejected: {r}")),
            SendAttempt::Transport(e) => RequestCheck::Unreachable(format!(
                "the relay does not hold the request and re-sending it failed: {e}"
            )),
        },
    }
}

/// What publishing a request came to when it did not fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PublishOutcome {
    /// The relay stored it (acknowledged, or found there after a transport
    /// failure).
    Stored,
    /// The relay did not answer and could not be asked: it may hold the
    /// request, so the case is not closed.
    Unconfirmed(String),
}

/// The NIP-01 machine-readable prefixes of an `OK false` message.
const NIP01_PREFIXES: [&str; 9] = [
    "duplicate:",
    "pow:",
    "blocked:",
    "rate-limited:",
    "invalid:",
    "restricted:",
    "error:",
    "auth-required:",
    "payment-required:",
];

/// The forum's refusal of a request for a case that another request holds, which
/// [`publish_refusal_class`] reads.
const HELD_BY_ANOTHER: &str = "case_held_by_another_request";

/// What the relay at one of `addresses` said, for a reason ([`own_words`]). Of words that are
/// left out, what this code acts on stays: the prefix and [`HELD_BY_ANOTHER`].
fn words_of_the_relay(addresses: &[impl AsRef<str>], said: &str) -> String {
    own_words(addresses, said).unwrap_or_else(|| {
        let said = said.trim();
        let lower = said.to_ascii_lowercase();
        let prefix = NIP01_PREFIXES.iter().find(|p| lower.starts_with(**p));
        let held = said.contains(HELD_BY_ANOTHER).then_some(HELD_BY_ANOTHER);
        let kept = prefix.copied().into_iter().chain(held);
        kept.chain([WORDS_LEFT_OUT]).collect::<Vec<_>>().join(" ")
    })
}

/// [`words_of_the_relay`] for an error that does not say which of `client`'s relays it is about.
async fn words_of_relays(client: &Client, said: &str) -> String {
    let relays = client.relays().await;
    let addresses: Vec<&str> = relays.keys().map(|relay| relay.as_str()).collect();
    words_of_the_relay(&addresses, said)
}

/// Why no relay took an event, from the pool's `failed`.
fn refusal(failed: &std::collections::HashMap<RelayUrl, String>) -> String {
    failed.iter().next().map_or_else(
        || "no relay accepted the event".to_owned(),
        |(relay, why)| words_of_the_relay(&[relay.as_str()], why),
    )
}

/// Classify a relay's answer for one relay. An `OK false` message carries a
/// NIP-01 prefix; anything else the pool reports (a timeout, "not
/// connected") is a transport failure.
pub(crate) fn classify_relay_message(message: &str) -> SendAttempt {
    let m = message.trim();
    let lower = m.to_ascii_lowercase();
    if lower.starts_with("duplicate:") {
        return SendAttempt::Stored;
    }
    if NIP01_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return SendAttempt::Refused(m.to_string());
    }
    SendAttempt::Transport(m.to_string())
}

/// A refusal the relay asks to be retried: `error:` (the forum's "relay
/// schema incomplete …; retry later", "could not look up the request's
/// case; retry", "could not record the request's case; retry") and
/// `rate-limited:`. Every other prefix (`blocked:`, `invalid:`, …) is final.
pub(crate) fn is_transient_refusal(reason: &str) -> bool {
    let lower = reason.trim().to_ascii_lowercase();
    lower.starts_with("error:") || lower.starts_with("rate-limited:")
}

/// Publish one signed request with a bounded retry:
///
/// * stored: done;
/// * a final refusal (`blocked: case_held_by_another_request`, `invalid:`,
///   …): `Err` at once: the forum guarantees it did not store it;
/// * a temporary refusal (`error:`, `rate-limited:`): retried, `Err` after
///   `attempts`;
/// * a transport failure: the relay is asked whether it holds the event
///   (`lookup`): held is stored; not held, or no answer, is retried; when
///   the LAST attempt ends in a transport failure the outcome is
///   [`PublishOutcome::Unconfirmed`], whatever the lookup said: a "not held"
///   answer is not final while the send may still be in flight at the
///   relay (the reviewer's residual). The case
///   stays bound, counting against the open-case budget, and
///   is re-checked each cycle.
///
/// `send` re-sends the same signed event each time, so a request the relay
/// already stored is answered `duplicate:`.
pub(crate) async fn publish_with_retries<S, SF, L, LF>(
    attempts: u32,
    backoff: std::time::Duration,
    mut send: S,
    mut lookup: L,
) -> Result<PublishOutcome, String>
where
    S: FnMut() -> SF,
    SF: std::future::Future<Output = SendAttempt>,
    L: FnMut() -> LF,
    LF: std::future::Future<Output = Option<bool>>,
{
    let attempts = attempts.max(1);
    let mut last = String::from("no attempt was made");
    for n in 1..=attempts {
        let mut unknown = None;
        match send().await {
            SendAttempt::Stored => return Ok(PublishOutcome::Stored),
            SendAttempt::Refused(r) if is_transient_refusal(&r) => {
                last = format!("forum rejected: {r} (temporary refusal; {n} attempt(s))");
            }
            SendAttempt::Refused(r) => return Err(format!("forum rejected: {r}")),
            SendAttempt::Transport(e) => match lookup().await {
                Some(true) => return Ok(PublishOutcome::Stored),
                Some(false) => {
                    unknown = Some(format!(
                        "ACSP publish failed: {e}; the relay does not hold the request yet ({n} attempt(s)); \
                         the send may still be in flight"
                    ));
                }
                None => {
                    unknown = Some(format!(
                        "ACSP publish failed: {e}; the relay could not be asked whether it holds the request"
                    ));
                }
            },
        }
        if n == attempts {
            if let Some(u) = unknown {
                return Ok(PublishOutcome::Unconfirmed(u));
            }
        } else {
            if let Some(u) = unknown {
                last = u;
            }
            tokio::time::sleep(backoff * n).await;
        }
    }
    Err(last)
}

/// One attempt at sending `event` through `client`'s relay pool.
async fn send_attempt(client: &Client, event: &Event) -> SendAttempt {
    match client.send_event(event).await {
        Err(e) => SendAttempt::Transport(words_of_relays(client, &e.to_string()).await),
        Ok(output) if !output.success.is_empty() => SendAttempt::Stored,
        Ok(output) => classify_relay_message(&refusal(&output.failed)),
    }
}

/// Whether the relay holds `event` (asked by id): `None` when it cannot be
/// asked.
async fn relay_holds(client: &Client, event: &Event) -> Option<bool> {
    relay_holds_id(client, event.id).await
}

/// Whether the relay holds the event `id`: `None` when it cannot be asked.
async fn relay_holds_id(client: &Client, id: EventId) -> Option<bool> {
    match client
        .fetch_events(Filter::new().id(id), RELAY_LOOKUP_TIMEOUT)
        .await
    {
        Ok(events) => Some(events.into_iter().any(|e| e.id == id)),
        Err(_) => None,
    }
}

/// The class of a `publish_failed` reason, for the lifecycle view:
/// `held_by_another_request` (the forum's case-holding rule: another author
/// opened this case id first), `transient` (a
/// temporary refusal outlasted the retries), `transport` (the relay could not
/// be reached and does not hold the request, or the request was never
/// confirmed and its case closed at the unconfirmed bound; independent
/// Before, a closure at the bound read as `unknown`), `refused`
/// (any other final refusal) or `unknown`. A closure at the bound is
/// classed first: its reason quotes the last relay answer, which may itself
/// name a temporary refusal.
pub fn publish_refusal_class(reason: &str) -> &'static str {
    if reason.contains(crate::actors::case_application::CLOSED_AT_BOUND)
        // The wording 459064b4a wrote for the same closure.
        || (reason.contains("the relay could not be reached to confirm request") && reason.contains("checks"))
    {
        "transport"
    } else if reason.contains(HELD_BY_ANOTHER) {
        "held_by_another_request"
    } else if reason.contains("temporary refusal") {
        "transient"
    } else if reason.contains("ACSP publish failed") {
        "transport"
    } else if reason.contains("forum rejected") {
        "refused"
    } else {
        "unknown"
    }
}

/// Feed relay notifications through `intake` into `sink` until the pool shuts
/// down or the sink closes.
///
/// When the notification channel lags (a burst larger than its buffer), or
/// `reconnected` says a relay connection came back after a loss (the pool
/// re-sends the live REQ by itself, unpaged, so the relay answers only its
/// newest events), the window from the cursor
/// of what was processed (less [`CURSOR_OVERLAP_SECS`]), or from `since` when
/// nothing was processed, is read again from the relay with `refetch`
/// (paged) and run through the same intake. A re-read that fails is logged
///  and the pump carries on: since the point-of-use confirmation no
/// application depends on it. De-duplication by event id and the dispatch
/// journal make every re-read harmless.
pub(crate) async fn pump_decisions<F, Fut>(
    intake: &DecisionIntake,
    mut notifications: tokio::sync::broadcast::Receiver<RelayPoolNotification>,
    mut reconnected: Option<tokio::sync::mpsc::UnboundedReceiver<()>>,
    sink: &tokio::sync::mpsc::UnboundedSender<CaseDecision>,
    since: u64,
    refetch: F,
) where
    F: Fn(u64) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Event>, String>>,
{
    loop {
        let reread = tokio::select! {
            n = notifications.recv() => match n {
                Ok(RelayPoolNotification::Event { event, .. }) => {
                    if !intake.deliver(&event, sink).await {
                        return;
                    }
                    None
                }
                Ok(RelayPoolNotification::Shutdown) => {
                    warn!("[ACSP] relay pool shut down; decision subscription ending");
                    return;
                }
                Ok(_) => None,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    Some(format!("the decision stream lagged and skipped {n} notifications"))
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            },
            r = async { match reconnected.as_mut() { Some(rx) => rx.recv().await, None => std::future::pending().await } } => match r {
                Some(()) => Some("the relay connection came back".to_string()),
                None => {
                    reconnected = None;
                    None
                }
            },
        };
        let Some(why) = reread else { continue };
        let from = intake.recovery_since(since).await;
        warn!("[ACSP] {why}; re-reading decisions since {from} to refresh the local view");
        match refetch(from).await {
            Ok(mut events) => {
                events.sort_by_key(|e| (e.created_at, e.id));
                for event in &events {
                    if !intake.deliver(event, sink).await {
                        return;
                    }
                }
            }
            Err(e) => warn!(
                "[ACSP] re-reading decisions since {from} FAILED: {e}; the local view may lag the forum until the next \
                 re-read (no application depends on it: each case is confirmed with the forum)"
            ),
        }
    }
}

/// The approver roster and agent-only policy, read from the environment each
/// time it is called: a roster change applies to the next decision, not only
/// to a new subscription.
type AuthoritySource = Arc<
    dyn Fn() -> (
            crate::services::signed_decision::ApproverRoster,
            crate::services::signed_decision::AgentOnlyPolicy,
        ) + Send
        + Sync,
>;

fn live_authority() -> AuthoritySource {
    Arc::new(|| {
        (
            crate::services::signed_decision::ApproverRoster::from_env(),
            crate::services::signed_decision::AgentOnlyPolicy::from_env(),
        )
    })
}

/// How far before the stored cursor a resumed subscription starts, in
/// seconds. Relays order by `created_at`, clocks are skewed and an event can
/// be stored late; the overlap re-reads a little, and de-duplication by event
/// id makes the re-read harmless.
///
/// It is at least the future-skew bound a decision is admitted under
/// ([`crate::services::signed_decision::FUTURE_SKEW_SECS`]): an admitted
/// decision may be dated that far ahead, and the cursor is clamped to the
/// local clock when it advances ([`DecisionIntake::advance`]), so a decision
/// signed before a fast-clocked one is never left behind the resumed `since`
/// (the overlap was 300 s against a 600 s
/// bound).
pub const CURSOR_OVERLAP_SECS: u64 = crate::services::signed_decision::FUTURE_SKEW_SECS;

const _: () = assert!(CURSOR_OVERLAP_SECS >= crate::services::signed_decision::FUTURE_SKEW_SECS);

/// The `since` of a decision subscription: the stored cursor less the overlap,
/// or `now` on a first start.
pub fn subscription_since(cursor: Option<&DecisionCursor>, now: u64) -> u64 {
    subscription_since_from(cursor, now)
}

/// The cursor less the overlap, or `fallback` when there is no cursor.
fn subscription_since_from(cursor: Option<&DecisionCursor>, fallback: u64) -> u64 {
    cursor
        .map(|c| c.created_at_s.saturating_sub(CURSOR_OVERLAP_SECS))
        .unwrap_or(fallback)
}

/// Turns relay events into decisions for one subscription: binds each to the
/// request this server signed, de-duplicates by event id and request, claims
/// it once, and advances the cursor.
pub(crate) struct DecisionIntake {
    request_dir: PathBuf,
    panel_pubkey: PublicKey,
    case_prefix: String,
    cursor: Option<Arc<SqliteEnrichmentRepository>>,
    /// The approver roster (`VISIONCLAW_DECISION_APPROVERS`) and whether
    /// agent-only sign-off is allowed, read for EACH decision, as the decide
    /// route reads them per request. Until 2026-12-21 they were read once per
    /// subscription, so a key removed from the roster could still approve
    /// through the relay until the next restart.
    authority: AuthoritySource,
    /// This server's clock in epoch seconds (the future-skew bound).
    clock: Clock,
    /// Events whose recording failed in the store:
    /// tried again before each next event; while any is kept the
    /// cursor does not move, so a restart reads it again.
    retained: std::sync::Mutex<Vec<Event>>,
}

/// A clock in epoch seconds, injectable for tests.
type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

fn system_clock() -> Clock {
    Arc::new(crate::handlers::enrichment_proposals_handler::now_s)
}

impl DecisionIntake {
    /// Run `event` through [`Self::accept`] and send an accepted decision to
    /// `sink`. False when the sink has closed (the subscription ends).
    ///
    /// Events kept after a store failure are tried again first. A store
    /// failure is never swallowed (before,
    /// the event was logged as "read again after a restart" and a later
    /// event moved the cursor past it): it is logged as an error, the event
    /// is kept and tried again before the next event, and the cursor holds
    /// still while any is kept.
    async fn deliver(
        &self,
        event: &Event,
        sink: &tokio::sync::mpsc::UnboundedSender<CaseDecision>,
    ) -> bool {
        let kept: Vec<Event> =
            std::mem::take(&mut *self.retained.lock().unwrap_or_else(|p| p.into_inner()));
        for old in kept {
            if !self.deliver_one(&old, sink).await {
                return false;
            }
        }
        self.deliver_one(event, sink).await
    }

    async fn deliver_one(
        &self,
        event: &Event,
        sink: &tokio::sync::mpsc::UnboundedSender<CaseDecision>,
    ) -> bool {
        match self.accept(event).await {
            Ok(Some(decision)) => {
                if sink.send(decision).is_err() {
                    info!("[ACSP] decision sink closed; subscription ending");
                    return false;
                }
            }
            Ok(None) => {}
            Err(e) => {
                log::error!(
                    "[ACSP] decision event {} NOT recorded (store): {e}; kept and tried again before the next event, \
                     and the cursor holds still until it is recorded",
                    event.id
                );
                let mut kept = self.retained.lock().unwrap_or_else(|p| p.into_inner());
                if !kept.iter().any(|k| k.id == event.id) {
                    kept.push(event.clone());
                }
            }
        }
        true
    }

    /// How many events are kept after a store failure.
    fn retained_count(&self) -> usize {
        self.retained.lock().map(|k| k.len()).unwrap_or_default()
    }

    /// Where to re-read from after a lag: the processed cursor less the
    /// overlap, or the subscription's own start when nothing was processed.
    async fn recovery_since(&self, subscription_since: u64) -> u64 {
        let stored = match &self.cursor {
            Some(repo) => repo.decision_cursor(&self.case_prefix).await.ok().flatten(),
            None => None,
        };
        subscription_since_from(stored.as_ref(), subscription_since)
    }

    /// The authority a decision is admitted under: the roster and policy read
    /// now, this service's panel key as its agent key, and the clock.
    fn authority_now(&self) -> crate::handlers::enrichment_proposals_handler::DecisionAuthority {
        let (roster, policy) = (self.authority)();
        crate::handlers::enrichment_proposals_handler::DecisionAuthority {
            roster,
            agent_keys: [self.panel_pubkey.to_hex()].into_iter().collect(),
            policy,
            now_s: (self.clock)(),
        }
    }

    /// Admit one relay event. A first-order decision goes through the one
    /// shared admission
    /// ([`crate::handlers::enrichment_proposals_handler::admit_signed_decision`]),
    /// exactly as on the decide routes: bound to the request the STORED case
    /// records, verified, roster, custodial guard, future-skew. A superseding
    /// decision is verified and recorded against its case
    /// ([`Self::record_supersession`]) and never dispatched. Refused events do
    /// not move the cursor. `Err` when the store failed, never for a
    /// refusal.
    async fn accept(&self, event: &Event) -> Result<Option<CaseDecision>, String> {
        use crate::handlers::enrichment_proposals_handler::admit_signed_decision;
        if event.kind != Kind::Custom(KIND_ACTION_RESPONSE) {
            return Ok(None);
        }
        let Some(case_id) = event.tags.identifier().map(str::to_string) else {
            return Ok(None);
        };
        if !case_id.starts_with(&self.case_prefix) {
            return Ok(None);
        }
        let Some(repo) = &self.cursor else {
            warn!(
                "[ACSP] refusing decision {} on case {case_id}: no case store, so it cannot be \
                 bound to the request the case was opened with",
                event.id
            );
            return Ok(None);
        };
        let forum: nostr_bbs_core::event::NostrEvent = match serde_json::from_str(&event.as_json())
        {
            Ok(e) => e,
            Err(e) => {
                warn!(
                    "[ACSP] refusing decision {}: not a forum event: {e}",
                    event.id
                );
                return Ok(None);
            }
        };
        let stored = repo
            .get(&case_id)
            .await
            .map_err(|e| format!("case {case_id} unreadable: {e}"))?;
        let authority = self.authority_now();
        if crate::services::signed_decision::supersedes_target(&forum.tags).is_some() {
            self.record_supersession(repo, &case_id, &forum, stored.as_ref(), &authority)
                .await?;
            return Ok(None);
        }

        let panel = self.panel_pubkey.to_hex();
        let journal = |id: &str| {
            read_journal(&self.request_dir, id).filter(|r| r.pubkey.eq_ignore_ascii_case(&panel))
        };
        let verified = match admit_signed_decision(
            &case_id,
            &forum,
            None,
            stored.as_ref(),
            journal,
            &authority,
        ) {
            Ok(v) => v,
            Err(refusal) => {
                warn!(
                    "[ACSP] refusing decision {} on case {case_id}: {} {}",
                    event.id, refusal.code, refusal.error
                );
                return Ok(None);
            }
        };
        // Recorded here, by the intake that holds the sealed decision, in one
        // transaction with the case's move out of `pending`.
        // The owning actor applies an approval from the store,
        // whichever way it arrived, so a decision delivered before the actor
        // has rebuilt anything is not lost (finding 4), and one that also
        // arrived through the decide routes is a replay here (finding 3).
        let provenance = relay_provenance(&self.case_prefix, &verified);
        match repo.record_signed_decision(&verified, provenance).await {
            Ok((_, true)) => {
                info!(
                    "[ACSP] case {case_id}: decision {} ('{}') by {} recorded",
                    verified.event_id, verified.action, verified.signer
                );
                self.advance(verified.created_at, &verified.event_id).await;
                // A supersession that arrived before this decision is applied
                // now, before any claim (finding 2).
                settle_parked_supersessions(repo, &authority).await;
                Ok(Some(CaseDecision(verified)))
            }
            Ok((_, false)) => {
                debug!(
                    "[ACSP] decision {} already recorded; skipped",
                    verified.event_id
                );
                self.advance(verified.created_at, &verified.event_id).await;
                Ok(None)
            }
            Err(
                e @ (EnrichmentStoreError::CaseNotOpen { .. }
                | EnrichmentStoreError::StaleDecision(_)),
            ) => {
                warn!(
                    "[ACSP] decision {} on case {case_id} not recorded: {e}",
                    verified.event_id
                );
                self.advance(verified.created_at, &verified.event_id).await;
                Ok(None)
            }
            Err(e) => Err(format!(
                "decision {} on case {case_id} not recorded: {e}",
                verified.event_id
            )),
        }
    }

    /// Verify a superseding decision the forum relayed and record it against
    /// its case. A supersession whose target decision is not recorded here
    /// yet is parked durably and settled when the target is recorded, before
    /// any claim; one that is refused is
    /// kept with its reason. Either way the cursor may pass it. `Err` when
    /// the store failed.
    async fn record_supersession(
        &self,
        repo: &SqliteEnrichmentRepository,
        case_id: &str,
        event: &nostr_bbs_core::event::NostrEvent,
        stored: Option<&crate::adapters::sqlite_enrichment_repository::EnrichmentProposal>,
        authority: &crate::handlers::enrichment_proposals_handler::DecisionAuthority,
    ) -> Result<(), String> {
        record_relayed_supersession(repo, case_id, event, stored, authority).await?;
        self.advance(event.created_at, &event.id).await;
        Ok(())
    }

    /// Move the cursor to the processed event, clamped to this server's
    /// clock: an event dated ahead (within the admitted skew) never carries
    /// the cursor past now. It does not
    /// move while an event is kept after a store failure.
    async fn advance(&self, created_at: u64, event_id: &str) {
        if self.retained_count() > 0 {
            return;
        }
        let at = created_at.min((self.clock)());
        if let Some(repo) = &self.cursor {
            if let Err(e) = repo
                .advance_decision_cursor(&self.case_prefix, at, event_id)
                .await
            {
                warn!(
                    "[ACSP] decision cursor not advanced for '{}': {e}",
                    self.case_prefix
                );
            }
        }
    }
}

/// The provenance of a decision the relay delivered, by panel: the activity
/// URN each elevation actor used to mint.
fn relay_provenance(case_prefix: &str, v: &VerifiedDecision) -> DecisionProvenance {
    let decided_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let owner_did = crate::uri::did_nostr(&v.signer).ok();
    if case_prefix == "vc-decelev-" {
        DecisionProvenance {
            activity_urn: crate::uri::execution(&format!(
                "decelev-decide:{}:{}",
                v.case_id, v.event_id
            )),
            proposal_urn: None,
            owner_did,
            decided_at_ms,
        }
    } else {
        DecisionProvenance {
            activity_urn: crate::uri::execution(&format!(
                "elevation-decide:{}:{}",
                v.case_id, v.event_id
            )),
            proposal_urn: crate::uri::kg(&v.signer, format!("enrichment-proposal:{}", v.case_id))
                .ok(),
            owner_did,
            decided_at_ms,
        }
    }
}

/// Why a supersession was not recorded.
enum SupersessionFate {
    /// The decision it names is not recorded here yet: park it.
    AwaitingTarget(String),
    /// Verified and refused: keep the reason.
    Refused(String),
    /// The store failed: read it again later.
    Store(String),
}

/// The parked form of a supersession event.
fn parked_from(case_id: &str, event: &nostr_bbs_core::event::NostrEvent) -> ParkedSupersession {
    ParkedSupersession {
        superseding_event_id: event.id.to_ascii_lowercase(),
        case_id: case_id.to_string(),
        superseded_event_id: crate::services::signed_decision::supersedes_target(&event.tags)
            .unwrap_or_default()
            .to_ascii_lowercase(),
        event_json: serde_json::to_string(event).unwrap_or_default(),
        signed_at_s: event.created_at.min(i64::MAX as u64) as i64,
        received_at_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64,
        state: crate::adapters::sqlite_enrichment_repository::lifecycle::AWAITING_TARGET.into(),
        reason: None,
    }
}

/// What recording a relayed supersession came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RelayedSupersession {
    /// Recorded (or already recorded).
    Recorded,
    /// Parked until the decision it names is recorded.
    Parked,
    /// Verified and refused; kept with the reason.
    Refused(String),
}

/// Record a superseding 31403 the forum served (through the relay, or in the
/// chain the point-of-use confirmation read): admitted and recorded, or
/// parked until the decision it names is recorded here (independent review
/// 3, finding 2), or refused and kept with its reason. A recorded one settles
/// any supersession of it that was parked first.
/// `Err` only when the store failed (before,
/// such a failure was logged and the event dropped).
pub(crate) async fn record_relayed_supersession(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    event: &nostr_bbs_core::event::NostrEvent,
    stored: Option<&crate::adapters::sqlite_enrichment_repository::EnrichmentProposal>,
    authority: &crate::handlers::enrichment_proposals_handler::DecisionAuthority,
) -> Result<RelayedSupersession, String> {
    let parked = parked_from(case_id, event);
    match admit_and_record_supersession(repo, case_id, event, stored, authority).await {
        Ok(()) => {
            // A supersession of this one that arrived first was parked
            // waiting for it: settle it now, so an application in progress
            // meets it at its next step rather than at the
            // next drive.
            settle_parked_supersessions(repo, authority).await;
            Ok(RelayedSupersession::Recorded)
        }
        Err(SupersessionFate::AwaitingTarget(why)) => {
            repo.park_supersession(&parked)
                .await
                .map_err(|e| format!("supersession {} not parked: {e}", event.id))?;
            info!(
                "[ACSP] supersession {} on case {case_id} parked until the decision it names is recorded: {why}",
                event.id
            );
            Ok(RelayedSupersession::Parked)
        }
        Err(SupersessionFate::Refused(why)) => {
            repo.refuse_supersession(&parked, &why)
                .await
                .map_err(|e| format!("supersession refusal {} not kept: {e}", event.id))?;
            warn!(
                "[ACSP] refusing supersession {} on case {case_id}: {why}",
                event.id
            );
            Ok(RelayedSupersession::Refused(why))
        }
        Err(SupersessionFate::Store(e)) => Err(format!(
            "supersession {} on case {case_id} not processed: {e}",
            event.id
        )),
    }
}

/// Admit a supersession relayed by the forum against the decisions AND the
/// supersessions recorded on its case (a chain may supersede a
/// supersession), and record it.
async fn admit_and_record_supersession(
    repo: &SqliteEnrichmentRepository,
    case_id: &str,
    event: &nostr_bbs_core::event::NostrEvent,
    stored: Option<&crate::adapters::sqlite_enrichment_repository::EnrichmentProposal>,
    authority: &crate::handlers::enrichment_proposals_handler::DecisionAuthority,
) -> Result<(), SupersessionFate> {
    use crate::handlers::enrichment_proposals_handler::admit_supersession;
    let decisions = repo
        .decisions_for(case_id)
        .await
        .map_err(|e| SupersessionFate::Store(e.to_string()))?;
    let chain = repo
        .supersessions(Some(case_id))
        .await
        .map_err(|e| SupersessionFate::Store(e.to_string()))?;
    let verified = match admit_supersession(
        case_id,
        event,
        stored,
        &decisions,
        &chain,
        authority,
        DecisionChannel::ForumRelay,
    ) {
        Ok(v) => v,
        Err(r) if r.code == "decision_supersession_target" => {
            return Err(SupersessionFate::AwaitingTarget(r.error))
        }
        Err(r) => {
            return Err(SupersessionFate::Refused(format!(
                "{}: {}",
                r.code, r.error
            )))
        }
    };
    let record = StoredSupersession {
        superseding_event_id: verified.event_id.clone(),
        case_id: case_id.to_string(),
        superseded_event_id: verified.superseded_event_id.clone(),
        superseded_outcome: String::new(),
        superseded_signer: None,
        signer: verified.signer.clone(),
        approver_label: Some(verified.approver_label.as_str().to_string()),
        action: verified.action.clone(),
        reasoning: Some(verified.reasoning.clone()).filter(|r| !r.trim().is_empty()),
        signed_at_s: verified.created_at.min(i64::MAX as u64) as i64,
        recorded_at_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64,
        authority: verified.authority.as_str().to_string(),
        effect: SupersessionEffect::Recorded,
        case_status: String::new(),
    };
    match repo.record_supersession(&record).await {
        Ok(SupersessionOutcome::Recorded(s)) => {
            match s.effect {
                SupersessionEffect::ApplicationStopped => warn!(
                    "[ACSP] case {case_id}: decision {} ({}) superseded by {} ('{}', {}); it had \
                     not been applied, so its application is stopped",
                    s.superseded_event_id, s.superseded_outcome, s.signer, s.action, s.authority
                ),
                SupersessionEffect::PendingReview => warn!(
                    "[ACSP] case {case_id} SUPERSEDED, PENDING REVIEW: decision {} ({}) was \
                     superseded by {} ('{}', {}) after VisionClaw acted on it; nothing has been \
                     undone (GET /api/broker/decisions/superseded)",
                    s.superseded_event_id, s.superseded_outcome, s.signer, s.action, s.authority
                ),
                SupersessionEffect::Recorded => info!(
                    "[ACSP] case {case_id}: decision {} superseded by {} ('{}'); the outcome in \
                     force is unchanged",
                    s.superseded_event_id, s.signer, s.action
                ),
            }
            Ok(())
        }
        Ok(SupersessionOutcome::Replay) => Ok(()),
        Err(EnrichmentStoreError::SupersessionTarget(why)) => {
            Err(SupersessionFate::AwaitingTarget(why))
        }
        // A second successor of one decision: kept as refused,
        // with the reason, on the lifecycle view; the first received stands.
        Err(EnrichmentStoreError::SecondSuccessor(why)) => Err(SupersessionFate::Refused(why)),
        Err(e) => Err(SupersessionFate::Store(e.to_string())),
    }
}

/// Settle every parked supersession whose target is now recorded: admit it
/// against the recorded chain and record it, or keep it refused with the
/// reason. Called after a decision is recorded (relay or decide route) and by
/// the owning actor before any claim; the claim itself is refused while one
/// is still waiting, so the order of these calls never matters.
pub(crate) async fn settle_parked_supersessions(
    repo: &SqliteEnrichmentRepository,
    authority: &crate::handlers::enrichment_proposals_handler::DecisionAuthority,
) {
    let parked = match repo.settleable_supersessions().await {
        Ok(p) => p,
        Err(e) => {
            warn!("[ACSP] parked supersessions unreadable: {e}");
            return;
        }
    };
    for p in parked {
        let event: nostr_bbs_core::event::NostrEvent = match serde_json::from_str(&p.event_json) {
            Ok(e) => e,
            Err(e) => {
                let _ = repo
                    .refuse_supersession(
                        &p,
                        &format!("decision_malformed: stored event unreadable: {e}"),
                    )
                    .await;
                continue;
            }
        };
        let stored = repo.get(&p.case_id).await.ok().flatten();
        match admit_and_record_supersession(repo, &p.case_id, &event, stored.as_ref(), authority)
            .await
        {
            Ok(()) => info!(
                "[ACSP] parked supersession {} on case {} settled",
                p.superseding_event_id, p.case_id
            ),
            Err(SupersessionFate::Refused(why)) => {
                warn!(
                    "[ACSP] parked supersession {} refused: {why}",
                    p.superseding_event_id
                );
                let _ = repo.refuse_supersession(&p, &why).await;
            }
            Err(SupersessionFate::AwaitingTarget(_)) => {}
            Err(SupersessionFate::Store(e)) => {
                warn!(
                    "[ACSP] parked supersession {} not settled: {e}",
                    p.superseding_event_id
                )
            }
        }
    }
}

/// The signed kind-31402 journaled under `request_id` in `dir`, or `None`.
pub(crate) fn read_journal(
    dir: &std::path::Path,
    request_id: &str,
) -> Option<nostr_bbs_core::event::NostrEvent> {
    if EventId::from_hex(request_id).is_err() {
        return None;
    }
    let raw =
        fs::read_to_string(dir.join(format!("{}.json", request_id.to_ascii_lowercase()))).ok()?;
    serde_json::from_str(&raw).ok()
}

/// How long a journaled request that no stored case references is kept. It
/// closes no case: a case that exists keeps its request while it can still be
/// decided.
pub const ORPHAN_REQUEST_TTL: std::time::Duration =
    std::time::Duration::from_secs(14 * 24 * 60 * 60);

/// Prune the request journal: a request (`<id>.json`) and its dispatch
/// claim (`<id>.dispatched.json`) are removed once the case the request opened
/// is no longer `pending` (decided, applied, superseded, expired: no decision
/// can be admitted on it any more), or, when no stored case references the
/// request (its case row was never written), once it is older than
/// [`ORPHAN_REQUEST_TTL`]. A request of a pending case is kept. Until then the journal
/// was never pruned. Returns how many requests were removed.
pub fn prune_request_journal(
    dir: &std::path::Path,
    bindings: &[crate::adapters::sqlite_enrichment_repository::RequestBinding],
    now: std::time::SystemTime,
) -> usize {
    let status_of: std::collections::HashMap<&str, &str> = bindings
        .iter()
        .filter_map(|b| Some((b.request_event_id.as_deref()?, b.status.as_str())))
        .collect();
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        if id.ends_with(".dispatched") || EventId::from_hex(id).is_err() {
            continue;
        }
        let closed = match status_of.get(id) {
            // Kept while a decision may still be admitted on the case or its
            // approval (re-)applied, which re-admits the decision against
            // this request; removed once the case is settled.
            Some(status) => CaseState::parse(status).is_some_and(|s| !s.keeps_request()),
            None => entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age > ORPHAN_REQUEST_TTL),
        };
        if closed {
            let _ = fs::remove_file(dir.join(format!("{id}.dispatched.json")));
            if fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Write an immutable, durable journal record. Interrupted partial writes are
/// left present and rejected on read/retry, requiring operator reconciliation.
pub(crate) fn persist_once(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::File::open(
        path.parent()
            .ok_or_else(|| std::io::Error::other("missing journal directory"))?,
    )?
    .sync_all()
}

#[cfg(test)]
pub(crate) mod test_support {
    //! A relay intake over a real store and journal, for tests elsewhere in
    //! the crate (the elevation actor's restart scenario).
    use super::*;
    use crate::services::signed_decision::{AgentOnlyPolicy, ApproverRoster};

    /// An intake for `case_prefix` reading `journal`, bound to `repo`, with a
    /// fixed roster and agent-only policy and a fixed clock.
    pub(crate) fn intake(
        journal: &std::path::Path,
        panel: &Keys,
        case_prefix: &str,
        repo: Option<Arc<SqliteEnrichmentRepository>>,
        roster: ApproverRoster,
        policy: AgentOnlyPolicy,
        now_s: u64,
    ) -> DecisionIntake {
        DecisionIntake {
            request_dir: journal.to_path_buf(),
            panel_pubkey: panel.public_key(),
            case_prefix: case_prefix.into(),
            cursor: repo,
            authority: Arc::new(move || (roster.clone(), policy)),
            clock: Arc::new(move || now_s),
            retained: std::sync::Mutex::new(Vec::new()),
        }
    }

    impl DecisionIntake {
        /// [`DecisionIntake::accept`], for tests (a store failure panics).
        pub(crate) async fn accept_for_test(&self, event: &Event) -> Option<CaseDecision> {
            self.accept(event).await.expect("the store failed")
        }
    }

    /// Journal `request` as [`AcspClient::publish`] does.
    pub(crate) fn journal_request(journal: &std::path::Path, request: &Event) {
        persist_once(
            &journal.join(format!("{}.json", request.id)),
            request.as_json().as_bytes(),
        )
        .unwrap();
    }

    /// A client of the relay at `url` with its journal in `journal`, which
    /// asks nothing of a forum.
    pub(crate) async fn client(panel: &Keys, url: &str, journal: &std::path::Path) -> AcspClient {
        let client = Client::new(panel.clone());
        client.add_relay(url).await.unwrap();
        client.connect().await;
        AcspClient {
            keys: panel.clone(),
            client,
            request_dir: journal.to_path_buf(),
            forum_api: None,
            http: reqwest::Client::new(),
        }
    }

    /// A relay with the forum relay's read semantics (nostr-rust-forum
    /// `fix/estate-audit-2026-12-20` 55d197c9, `relay_do/storage.rs`
    /// `query_events_checked` and `relay_do/filter.rs` `build_filter_query`):
    /// `since`/`until` inclusive, newest first by `created_at` with NO id
    /// tie-break (ties come back in storage order), at most `limit` (500 when
    /// absent, clamped to 1000); with a `#d` filter only that case's events,
    /// ties broken by id (the tag path, `filter.rs` 207-236). [`Self::store`]
    /// keeps one 31403 per signer and case, as the forum does (a signer's
    /// newer decision on a case replaces their older one).
    #[derive(Clone, Default)]
    pub(crate) struct ForumRelay {
        pub(crate) events: Vec<Event>,
    }

    impl ForumRelay {
        pub(crate) fn read(
            &self,
            since: u64,
            until: Option<u64>,
            limit: Option<usize>,
        ) -> Vec<Event> {
            self.read_d(since, until, limit, None)
        }

        pub(crate) fn read_d(
            &self,
            since: u64,
            until: Option<u64>,
            limit: Option<usize>,
            d: Option<&[String]>,
        ) -> Vec<Event> {
            self.read_filtered(since, until, limit, d, None, None)
        }

        /// The stored events with one of `ids`.
        pub(crate) fn by_id(&self, ids: &[serde_json::Value]) -> Vec<Event> {
            let wanted = |e: &&Event| ids.iter().any(|i| i.as_str() == Some(&e.id.to_hex()));
            self.events.iter().filter(wanted).cloned().collect()
        }

        /// [`Self::read_d`] for `kinds` (31403 when absent, as before) and
        /// `authors` (any when absent).
        pub(crate) fn read_filtered(
            &self,
            since: u64,
            until: Option<u64>,
            limit: Option<usize>,
            d: Option<&[String]>,
            kinds: Option<&[u16]>,
            authors: Option<&[String]>,
        ) -> Vec<Event> {
            let mut hit: Vec<Event> = self
                .events
                .iter()
                .filter(|e| match kinds {
                    Some(k) => k.iter().any(|k| e.kind == Kind::Custom(*k)),
                    None => e.kind == Kind::Custom(KIND_ACTION_RESPONSE),
                })
                .filter(|e| {
                    authors.is_none_or(|a| {
                        a.iter().any(|a| a.eq_ignore_ascii_case(&e.pubkey.to_hex()))
                    })
                })
                .filter(|e| {
                    e.created_at.as_u64() >= since
                        && until.is_none_or(|u| e.created_at.as_u64() <= u)
                })
                .filter(|e| {
                    d.is_none_or(|d| {
                        e.tags
                            .identifier()
                            .is_some_and(|id| d.iter().any(|x| x == id))
                    })
                })
                .cloned()
                .collect();
            if d.is_some() {
                hit.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
            } else {
                // Stable sort: ties keep storage order, as SQLite without an
                // id in the ORDER BY may.
                hit.sort_by(|a, b| b.created_at.cmp(&a.created_at));
            }
            hit.truncate(limit.unwrap_or(500).min(1000));
            hit
        }

        pub(crate) fn page(&self, req: PageRequest) -> Result<Vec<Event>, String> {
            Ok(self.read(req.since, req.until, Some(req.limit)))
        }

        /// Store `e` as the forum relay does: an addressable 31403 replaces
        /// the same signer's older one on the same case.
        pub(crate) fn store(&mut self, e: Event) {
            let d = e.tags.identifier().map(str::to_string);
            self.events.retain(|old| {
                !(old.kind == e.kind
                    && old.pubkey == e.pubkey
                    && old.tags.identifier().map(str::to_string) == d)
            });
            self.events.push(e);
        }
    }

    /// A NIP-01 relay over a real websocket with the forum relay's read
    /// semantics ([`ForumRelay`]): REQ is answered with the stored page and
    /// EOSE, EVENT is stored and answered with OK. `drop_after` closes a connection after that many REQs (a relay
    /// that goes away mid-read). Returns its URL and every filter asked.
    pub(crate) async fn ws_relay(
        relay: ForumRelay,
        drop_after: Option<usize>,
    ) -> (String, Arc<std::sync::Mutex<Vec<serde_json::Value>>>) {
        let (url, reqs, _) =
            ws_relay_shared(Arc::new(std::sync::Mutex::new(relay)), drop_after).await;
        (url, reqs)
    }

    /// [`ws_relay`] over a relay the test may change while it runs, and a
    /// switch that, when set, closes every connection and refuses new ones
    /// (a relay that is down).
    pub(crate) async fn ws_relay_shared(
        relay: Arc<std::sync::Mutex<ForumRelay>>,
        drop_after: Option<usize>,
    ) -> (
        String,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::atomic::AtomicBool>,
    ) {
        use futures::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message as Ws;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let reqs = Arc::new(std::sync::Mutex::new(Vec::new()));
        let down = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = reqs.clone();
        let off = down.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                if off.load(std::sync::atomic::Ordering::SeqCst) {
                    drop(stream);
                    continue;
                }
                let relay = relay.clone();
                let seen = seen.clone();
                let off = off.clone();
                tokio::spawn(async move {
                    let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                        return;
                    };
                    let mut served = 0usize;
                    while let Some(Ok(msg)) = ws.next().await {
                        if off.load(std::sync::atomic::Ordering::SeqCst) {
                            let _ = ws.close(None).await;
                            return;
                        }
                        let Ws::Text(text) = msg else { continue };
                        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
                            continue;
                        };
                        if let ("EVENT", Ok(event)) = (
                            v[0].as_str().unwrap_or_default(),
                            serde_json::from_value::<Event>(v[1].clone()),
                        ) {
                            let ok = format!(r#"["OK","{}",true,""]"#, event.id);
                            relay.lock().unwrap().store(event);
                            let _ = ws.send(Ws::Text(ok)).await;
                        }
                        if v[0] != "REQ" {
                            continue;
                        }
                        if drop_after.is_some_and(|d| served >= d) {
                            let _ = ws.close(None).await;
                            return;
                        }
                        served += 1;
                        let sub = v[1].as_str().unwrap_or_default().to_string();
                        let filter = v[2].clone();
                        seen.lock().unwrap().push(filter.clone());
                        let since = filter["since"].as_u64().unwrap_or(0);
                        let until = filter["until"].as_u64();
                        let limit = filter["limit"].as_u64().map(|l| l as usize);
                        let d: Option<Vec<String>> = filter["#d"].as_array().map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        });
                        let kinds: Option<Vec<u16>> = filter["kinds"].as_array().map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_u64().map(|k| k as u16))
                                .collect()
                        });
                        let authors: Option<Vec<String>> = filter["authors"].as_array().map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        });
                        // A lookup by id answers that event, whatever it is.
                        let page = match filter["ids"].as_array() {
                            Some(ids) => relay.lock().unwrap().by_id(ids),
                            None => relay.lock().unwrap().read_filtered(
                                since,
                                until,
                                limit,
                                d.as_deref(),
                                kinds.as_deref(),
                                authors.as_deref(),
                            ),
                        };
                        for e in page {
                            if ws
                                .send(Ws::Text(format!(r#"["EVENT","{sub}",{}]"#, e.as_json())))
                                .await
                                .is_err()
                            {
                                return;
                            }
                        }
                        let _ = ws.send(Ws::Text(format!(r#"["EOSE","{sub}"]"#))).await;
                    }
                });
            }
        });
        (url, reqs, down)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{intake as make_intake, journal_request, ws_relay, ForumRelay};
    use super::*;
    use crate::adapters::sqlite_enrichment_repository::{EnrichmentProposal, StoredDecision};
    use crate::services::signed_decision::{AgentOnlyPolicy, ApproverRoster};

    /// The fixed clock of these tests (epoch seconds).
    const NOW: u64 = 2_000_000;

    /// The one human approver the intake tests' roster lists.
    fn approver() -> Keys {
        Keys::parse("7f3b6c1a2d4e5f60718293a4b5c6d7e8f90112233445566778899aabbccddeef").unwrap()
    }

    fn test_roster() -> ApproverRoster {
        ApproverRoster::parse(&approver().public_key().to_hex()).unwrap()
    }

    /// A journal, a store and this server's panel key.
    struct Fixture {
        _dir: tempfile::TempDir,
        journal: PathBuf,
        repo: Arc<SqliteEnrichmentRepository>,
        panel: Keys,
    }

    impl Fixture {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let journal = dir.path().join("acsp-requests");
            fs::create_dir_all(&journal).unwrap();
            let repo = Arc::new(
                SqliteEnrichmentRepository::open(&dir.path().join("enrich.sqlite3"))
                    .await
                    .unwrap(),
            );
            Self {
                _dir: dir,
                journal,
                repo,
                panel: Keys::generate(),
            }
        }

        fn intake_with(&self, roster: ApproverRoster) -> DecisionIntake {
            make_intake(
                &self.journal,
                &self.panel,
                "vc-elev-",
                Some(self.repo.clone()),
                roster,
                AgentOnlyPolicy::refused(),
                NOW,
            )
        }

        fn intake(&self) -> DecisionIntake {
            self.intake_with(test_roster())
        }

        /// A request this server signed at `at` for `case_id`, journaled.
        fn sign_request(&self, case_id: &str, at: u64) -> Event {
            let request = EventBuilder::new(
                Kind::Custom(31402),
                format!(
                    r#"{{"fields":{{"term":"Golden example","case":"{case_id}","at":{at}}},"reasoning":"three notes agree","context_url":null}}"#
                ),
            )
            .tags([Tag::identifier(case_id)])
            .custom_created_at(Timestamp::from(at))
            .sign_with_keys(&self.panel)
            .unwrap();
            journal_request(&self.journal, &request);
            request
        }

        /// Open `case_id` as the intake does: sign and journal the request,
        /// then store the pending case bound to it.
        async fn open(&self, case_id: &str, at: u64) -> Event {
            let request = self.sign_request(case_id, at);
            self.repo
                .open_case(&EnrichmentProposal {
                    case_id: case_id.into(),
                    category: Some("knowledge_enrichment".into()),
                    source_iri: None,
                    proposal_json: serde_json::json!({ "request_event_id": request.id.to_hex() }),
                    status: "pending".into(),
                    created_at: 0,
                    updated_at: 0,
                })
                .await
                .unwrap();
            request
        }
    }

    /// `decider`'s decision on `request` (`d` = its case), dated `at`.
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

    /// `signer`'s superseding decision on `case_id`, naming `superseded`.
    fn supersede(signer: &Keys, case_id: &str, superseded: &str, action: &str, at: u64) -> Event {
        EventBuilder::new(
            Kind::Custom(KIND_ACTION_RESPONSE),
            serde_json::json!({"action": action, "reasoning": "Withdrawn after a second review."})
                .to_string(),
        )
        .tags([
            Tag::identifier(case_id),
            Tag::parse(["e", superseded, "", "supersedes"]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(at))
        .sign_with_keys(signer)
        .unwrap()
    }

    /// Record `d` as the elevation actor does on a decision delivery.
    async fn record(repo: &SqliteEnrichmentRepository, d: &CaseDecision) {
        let v = d.verified();
        repo.record_decision(&StoredDecision {
            case_id: v.case_id.clone(),
            outcome: v.action.clone(),
            attributed: true,
            broker_pubkey: Some(v.signer.clone()),
            writeback_triggered: v.action == "approve",
            activity_urn: format!("urn:visionclaw:execution:sha256-12-{}", &v.event_id[..12]),
            decision_event_id: Some(v.event_id.clone()),
            decision_created_at_s: Some(v.created_at as i64),
            approver_label: Some(v.approver_label.as_str().into()),
            request_signer: Some(v.request_signer.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    }

    #[test]
    fn dispatch_journal_survives_restart_and_refuses_duplicate_or_unavailable_storage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("request.dispatched.json");
        persist_once(&path, b"signed response").unwrap();
        assert!(persist_once(&path, b"replay").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"signed response");
        assert!(persist_once(&dir.path().join("missing/request.json"), b"x").is_err());
    }

    /// Finding 1: the relay path applies
    /// the same stored-request binding as the decide route. A case whose row
    /// records request R2 (an older store, where a re-proposal overwrote the
    /// row) is decided only by a decision citing R2; one citing R1, which is
    /// still in the journal and names the same case id, is refused.
    #[tokio::test]
    async fn the_relay_intake_binds_a_decision_to_the_stored_request_like_the_decide_route() {
        let f = Fixture::new().await;
        let r1 = f.open("vc-elev-x", 1_000).await;
        // The row as the old upsert left it: pending, bound to R2.
        let r2 = f.sign_request("vc-elev-x", 2_000);
        f.repo
            .create_or_update(&EnrichmentProposal {
                case_id: "vc-elev-x".into(),
                category: None,
                source_iri: None,
                proposal_json: serde_json::json!({ "request_event_id": r2.id.to_hex() }),
                status: "pending".into(),
                created_at: 0,
                updated_at: 0,
            })
            .await
            .unwrap();
        let intake = f.intake();
        let stale = decide(&approver(), &r1, "approve", 2_100);
        assert!(
            intake.accept_for_test(&stale).await.is_none(),
            "a decision citing R1 was admitted for a case bound to R2"
        );
        assert!(f.repo.decision_cursor("vc-elev-").await.unwrap().is_none());
        let current = decide(&approver(), &r2, "approve", 2_200);
        let got = intake
            .accept_for_test(&current)
            .await
            .expect("the bound decision");
        assert_eq!(got.verified().request_event_id, r2.id.to_hex());
        // Without a case store nothing can be bound, so nothing is admitted.
        let storeless = make_intake(
            &f.journal,
            &f.panel,
            "vc-elev-",
            None,
            test_roster(),
            AgentOnlyPolicy::refused(),
            NOW,
        );
        let r3 = f.open("vc-elev-y", 3_000).await;
        assert!(storeless
            .accept_for_test(&decide(&approver(), &r3, "approve", 3_100))
            .await
            .is_none());
        // An unknown case, and a request this server never journaled, are refused.
        let foreign = EventBuilder::new(Kind::Custom(31402), "{}")
            .tags([Tag::identifier("vc-elev-z")])
            .sign_with_keys(&f.panel)
            .unwrap();
        assert!(intake
            .accept_for_test(&decide(&approver(), &foreign, "approve", 3_200))
            .await
            .is_none());
    }

    /// VC-DECIDER-PUBKEY-ELEVATION-ONLY: a relay decision on one of this
    /// service's cases signed by a key off the roster is not dispatched; nor
    /// is the panel key approving its own request, even with that key on the
    /// roster. A roster human's decision is, labelled human.
    #[tokio::test]
    async fn a_relay_decision_needs_a_roster_signer_like_the_decide_route() {
        use crate::handlers::enrichment_proposals_handler::admit_signed_decision;
        let f = Fixture::new().await;
        let intake = f.intake();
        let rs = f.open("vc-elev-s", 1_000).await;
        assert!(intake
            .accept_for_test(&decide(&Keys::generate(), &rs, "approve", 1_000))
            .await
            .is_none());
        let rp = f.open("vc-elev-p", 1_000).await;
        assert!(intake
            .accept_for_test(&decide(&f.panel, &rp, "approve", 1_000))
            .await
            .is_none());
        let rh = f.open("vc-elev-h", 1_000).await;
        let got = intake
            .accept_for_test(&decide(&approver(), &rh, "approve", 1_000))
            .await
            .expect("a roster human's decision");
        assert_eq!(got.verified().signer, approver().public_key().to_hex());
        assert_eq!(got.verified().approver_label.as_str(), "human");

        // Each refusal is for the reason the test names, through the one
        // shared admission.
        let with_panel = ApproverRoster::parse(&format!(
            "{},{}",
            approver().public_key().to_hex(),
            f.panel.public_key().to_hex()
        ))
        .unwrap();
        let reason = |case: &str, decision: &Event, roster: ApproverRoster| {
            let stored = futures::executor::block_on(f.repo.get(case)).unwrap();
            let forum: nostr_bbs_core::event::NostrEvent =
                serde_json::from_str(&decision.as_json()).unwrap();
            let authority = crate::handlers::enrichment_proposals_handler::DecisionAuthority {
                roster,
                agent_keys: [f.panel.public_key().to_hex()].into_iter().collect(),
                policy: AgentOnlyPolicy::refused(),
                now_s: NOW,
            };
            admit_signed_decision(
                case,
                &forum,
                None,
                stored.as_ref(),
                |id| read_journal(&f.journal, id),
                &authority,
            )
            .unwrap_err()
            .code
        };
        let stranger = decide(&Keys::generate(), &rs, "approve", 1_000);
        assert_eq!(
            reason("vc-elev-s", &stranger, test_roster()),
            "decision_signer_not_approver"
        );
        let own = decide(&f.panel, &rp, "approve", 1_000);
        assert_eq!(
            reason("vc-elev-p", &own, with_panel.clone()),
            "decision_self_approval"
        );
        let panel_on_roster = f.intake_with(with_panel);
        assert!(panel_on_roster.accept_for_test(&own).await.is_none());
    }

    /// Finding 10: the forum relay accepts
    /// events dated up to seven days ahead, so a roster key's decision dated a
    /// day ahead reached this server, became the cursor, and after a restart
    /// or a lag every real decision signed before that date was skipped. It is
    /// now refused beyond the kit's future-skew bound and the cursor stays.
    #[tokio::test]
    async fn a_future_dated_decision_is_refused_and_does_not_move_the_cursor() {
        use crate::services::signed_decision::FUTURE_SKEW_SECS;
        let f = Fixture::new().await;
        let intake = f.intake();
        let early = f.open("vc-elev-e", NOW - 50).await;
        intake
            .accept_for_test(&decide(&approver(), &early, "approve", NOW - 10))
            .await
            .expect("a decision dated now");
        let ahead = f.open("vc-elev-f", NOW - 40).await;
        assert!(intake
            .accept_for_test(&decide(&approver(), &ahead, "approve", NOW + 86_400))
            .await
            .is_none());
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(
            cursor.created_at_s,
            NOW - 10,
            "the cursor moved to the future"
        );
        // At the bound it is still admitted (a skewed clock is tolerated).
        let edge = f.open("vc-elev-g", NOW - 30).await;
        assert!(intake
            .accept_for_test(&decide(
                &approver(),
                &edge,
                "approve",
                NOW + FUTURE_SKEW_SECS
            ))
            .await
            .is_some());
        let beyond = f.open("vc-elev-h", NOW - 20).await;
        assert!(intake
            .accept_for_test(&decide(
                &approver(),
                &beyond,
                "approve",
                NOW + FUTURE_SKEW_SECS + 1
            ))
            .await
            .is_none());
        // Refused, not lost: once the clock catches up, a re-read admits it.
        let later = make_intake(
            &f.journal,
            &f.panel,
            "vc-elev-",
            Some(f.repo.clone()),
            test_roster(),
            AgentOnlyPolicy::refused(),
            NOW + 86_400,
        );
        assert!(later
            .accept_for_test(&decide(&approver(), &ahead, "approve", NOW + 86_400))
            .await
            .is_some());
    }

    /// Finding 3: a superseding decision
    /// used to be skipped silently on the relay path. It is now verified and
    /// recorded against its case; an approval not yet applied is stopped (the
    /// claim that precedes any application fails); one already applied is
    /// left as it is and marked for review. Never dispatched to the actor.
    #[tokio::test]
    async fn a_relayed_supersession_is_recorded_and_stops_an_unapplied_approval() {
        use crate::adapters::sqlite_enrichment_repository::SupersessionEffect;
        let f = Fixture::new().await;
        let intake = f.intake();

        // Approved, nothing applied yet: the original signer withdraws it.
        let r = f.open("vc-elev-s1", 1_000).await;
        let approval = intake
            .accept_for_test(&decide(&approver(), &r, "approve", 1_010))
            .await
            .unwrap();
        record(&f.repo, &approval).await;
        let sup = supersede(
            &approver(),
            "vc-elev-s1",
            approval.correlation_id(),
            "reject",
            1_020,
        );
        assert!(
            intake.accept_for_test(&sup).await.is_none(),
            "a supersession is never dispatched"
        );
        let rows = f.repo.supersessions(Some("vc-elev-s1")).await.unwrap();
        assert_eq!(rows.len(), 1, "the supersession was not recorded");
        let s = &rows[0];
        assert_eq!(s.effect, SupersessionEffect::ApplicationStopped);
        assert_eq!(s.authority, "original-signer");
        assert_eq!(s.signer, approver().public_key().to_hex());
        assert_eq!(s.superseded_event_id, approval.correlation_id());
        assert_eq!(s.superseded_outcome, "approve");
        assert_eq!(s.case_status, "superseded");
        assert!(
            !f.repo.claim_application("vc-elev-s1").await.unwrap(),
            "the superseded approval could still be applied"
        );
        // A re-delivery changes nothing; the cursor names the supersession.
        assert!(intake.accept_for_test(&sup).await.is_none());
        assert_eq!(f.repo.supersessions(None).await.unwrap().len(), 1);
        assert_eq!(
            f.repo
                .decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .event_id,
            sup.id.to_hex()
        );

        // Already applied (claimed for a pull request): nothing is undone,
        // the case is marked for review.
        let r2 = f.open("vc-elev-s2", 2_000).await;
        let applied = intake
            .accept_for_test(&decide(&approver(), &r2, "approve", 2_010))
            .await
            .unwrap();
        record(&f.repo, &applied).await;
        assert!(f.repo.claim_application("vc-elev-s2").await.unwrap());
        let other_admin = Keys::generate();
        let roster_with_other = ApproverRoster::parse(&format!(
            "{},{}",
            approver().public_key().to_hex(),
            other_admin.public_key().to_hex()
        ))
        .unwrap();
        let sup2 = supersede(
            &other_admin,
            "vc-elev-s2",
            applied.correlation_id(),
            "reject",
            2_020,
        );
        assert!(f
            .intake_with(roster_with_other)
            .accept_for_test(&sup2)
            .await
            .is_none());
        let s2 = &f.repo.supersessions(Some("vc-elev-s2")).await.unwrap()[0];
        assert_eq!(s2.effect, SupersessionEffect::PendingReview);
        assert!(s2.pending_review());
        assert_eq!(s2.authority, "forum-higher-role");
        assert_eq!(
            s2.case_status, "applying",
            "an applied case is not reopened or reversed"
        );

        // Refused: a superseder off the roster; a decision not recorded on
        // the case; a superseder of a decision already superseded.
        let r3 = f.open("vc-elev-s3", 3_000).await;
        let d3 = intake
            .accept_for_test(&decide(&approver(), &r3, "approve", 3_010))
            .await
            .unwrap();
        record(&f.repo, &d3).await;
        let off = supersede(
            &Keys::generate(),
            "vc-elev-s3",
            d3.correlation_id(),
            "reject",
            3_020,
        );
        assert!(intake.accept_for_test(&off).await.is_none());
        let elsewhere = supersede(
            &approver(),
            "vc-elev-s3",
            approval.correlation_id(),
            "reject",
            3_030,
        );
        assert!(intake.accept_for_test(&elsewhere).await.is_none());
        // A second supersession of the same decision (a sibling of `sup`) is
        // refused and kept with its reason: one successor per decision, the
        // first received (before, it was recorded
        // and the earliest-signed sibling was followed).
        let twice = supersede(
            &approver(),
            "vc-elev-s1",
            approval.correlation_id(),
            "amend",
            1_030,
        );
        assert!(intake.accept_for_test(&twice).await.is_none());
        assert_eq!(f.repo.supersessions(None).await.unwrap().len(), 2);
        // The refused ones are kept with their reasons, not only logged; the
        // one naming a decision of another case waits for a target that is
        // not on this case.
        let inbox = f.repo.supersession_inbox(None).await.unwrap();
        assert_eq!(inbox.len(), 3, "{inbox:?}");
        let second = inbox
            .iter()
            .find(|p| p.superseding_event_id == twice.id.to_hex())
            .unwrap();
        assert_eq!(second.state, "refused");
        assert!(
            second
                .reason
                .as_deref()
                .unwrap()
                .starts_with("second_successor:"),
            "{second:?}"
        );
        let view = crate::handlers::enrichment_proposals_handler::lifecycle_status_body(&f.repo)
            .await
            .unwrap();
        assert!(
            view["supersessions_refused"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["superseding_event_id"] == twice.id.to_hex()),
            "the refusal is not on the lifecycle view: {view}"
        );
        assert!(f.repo.claim_application("vc-elev-s3").await.unwrap());
    }

    #[tokio::test]
    async fn a_decision_signed_while_down_is_processed_and_an_old_one_is_not_reapplied() {
        let f = Fixture::new().await;
        // Before the downtime: one decision processed, which sets the cursor.
        let r1 = f.open("vc-elev-1", 1_000).await;
        let earlier = decide(&approver(), &r1, "approve", 1_000);
        assert!(f.intake().accept_for_test(&earlier).await.is_some());
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(cursor.created_at_s, 1_000);
        assert_eq!(cursor.event_id, earlier.id.to_hex());

        // Restart at 5_000. The subscription asks for events from the cursor
        // (less the overlap), not from start-up.
        let since = subscription_since(Some(&cursor), 5_000);
        assert_eq!(since, 1_000 - CURSOR_OVERLAP_SECS);

        // Signed during the downtime: dated before start-up, after the cursor.
        let r2 = f.open("vc-elev-2", 3_000).await;
        let during = decide(&approver(), &r2, "approve", 3_000);
        let restarted = f.intake();
        let got = restarted.accept_for_test(&during).await.expect("processed");
        assert_eq!(got.correlation_id(), during.id.to_hex());
        assert_eq!(
            f.repo
                .decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .created_at_s,
            3_000
        );

        // The relay re-sends the old one (inside the overlap): not re-applied,
        // and the cursor does not move back.
        assert!(restarted.accept_for_test(&earlier).await.is_none());
        assert_eq!(
            f.repo
                .decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .created_at_s,
            3_000
        );

        // A decision already recorded by id (it came in through the decide
        // route) is not dispatched again either.
        let r3 = f.open("vc-elev-3", 3_100).await;
        let via_route = decide(&approver(), &r3, "approve", 3_100);
        f.repo
            .record_decision(&StoredDecision {
                case_id: "vc-elev-3".into(),
                outcome: "approve".into(),
                attributed: true,
                broker_pubkey: Some(via_route.pubkey.to_hex()),
                writeback_triggered: true,
                activity_urn: "urn:visionclaw:execution:sha256-12-000000000000".into(),
                decision_event_id: Some(via_route.id.to_hex()),
                decision_created_at_s: Some(3_100),
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(restarted.accept_for_test(&via_route).await.is_none());
    }

    /// A lagged notification stream. The channel
    /// holds two notifications; five decisions arrive before the intake reads,
    /// so three are skipped by the channel; the window from the processed
    /// cursor is re-read and every decision is delivered exactly once.
    #[tokio::test]
    async fn a_lagged_stream_re_reads_the_skipped_decisions() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let r0 = f.open("vc-elev-l0", 9_000).await;
        assert!(intake
            .accept_for_test(&decide(&approver(), &r0, "approve", 9_000))
            .await
            .is_some());

        let mut burst = Vec::new();
        for i in 1..=5u64 {
            let r = f.open(&format!("vc-elev-l{i}"), 10_000 + i).await;
            burst.push(decide(&approver(), &r, "approve", 10_000 + i));
        }
        let (tx, rx) = tokio::sync::broadcast::channel(2);
        let relay = RelayUrl::parse("wss://relay.example").unwrap();
        for ev in &burst {
            tx.send(RelayPoolNotification::Event {
                relay_url: relay.clone(),
                subscription_id: SubscriptionId::new("decisions"),
                event: Box::new(ev.clone()),
            })
            .unwrap();
        }
        drop(tx);

        let asked = std::sync::Mutex::new(Vec::new());
        let relay_store = burst.clone();
        let refetch = |since: u64| {
            asked.lock().unwrap().push(since);
            let found: Vec<Event> = relay_store
                .iter()
                .filter(|e| e.created_at.as_u64() >= since)
                .cloned()
                .collect();
            async move { Ok(found) }
        };
        let (sink, mut out) = tokio::sync::mpsc::unbounded_channel();
        pump_decisions(&intake, rx, None, &sink, 8_000, refetch).await;
        drop(sink);
        let mut got = Vec::new();
        while let Some(d) = out.recv().await {
            got.push(d.case_id().to_string());
        }
        got.sort();
        assert_eq!(
            got,
            (1..=5).map(|i| format!("vc-elev-l{i}")).collect::<Vec<_>>(),
            "skipped decisions were lost or delivered twice"
        );
        assert_eq!(*asked.lock().unwrap(), vec![9_000 - CURSOR_OVERLAP_SECS]);
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(cursor.created_at_s, 10_005);
    }

    /// The roster is read for each decision.
    #[tokio::test]
    async fn a_roster_change_mid_subscription_applies_to_the_next_decision() {
        let f = Fixture::new().await;
        let newcomer = Keys::generate();
        let live = Arc::new(std::sync::Mutex::new(test_roster()));
        let source = live.clone();
        let mut intake = f.intake();
        intake.authority =
            Arc::new(move || (source.lock().unwrap().clone(), AgentOnlyPolicy::refused()));
        let r1 = f.open("vc-elev-r1", 1_000).await;
        assert!(intake
            .accept_for_test(&decide(&newcomer, &r1, "approve", 1_000))
            .await
            .is_none());
        *live.lock().unwrap() = ApproverRoster::parse(&format!(
            "{},{}",
            approver().public_key().to_hex(),
            newcomer.public_key().to_hex()
        ))
        .unwrap();
        let r2 = f.open("vc-elev-r2", 1_001).await;
        assert!(intake
            .accept_for_test(&decide(&newcomer, &r2, "approve", 1_001))
            .await
            .is_some());
        *live.lock().unwrap() = test_roster();
        let r3 = f.open("vc-elev-r3", 1_002).await;
        assert!(intake
            .accept_for_test(&decide(&newcomer, &r3, "approve", 1_002))
            .await
            .is_none());
        let r4 = f.open("vc-elev-r4", 1_003).await;
        assert!(intake
            .accept_for_test(&decide(&approver(), &r4, "approve", 1_003))
            .await
            .is_some());
    }

    /// Owner rulings 2026-12-20 on the relay path: a custodial key answering
    /// this service's (agent-signed) proposal is agent-only sign-off: refused
    /// by policy, admitted and marked when allowed.
    #[tokio::test]
    async fn a_relay_custodial_approval_follows_the_agent_only_policy() {
        let f = Fixture::new().await;
        let backup = Keys::generate();
        let roster = ApproverRoster::parse(&format!(
            "{},{}:custodial",
            approver().public_key().to_hex(),
            backup.public_key().to_hex()
        ))
        .unwrap();
        let r = f.open("vc-elev-c", 1_000).await;
        let decision = decide(&backup, &r, "approve", 1_000);
        assert!(f
            .intake_with(roster.clone())
            .accept_for_test(&decision)
            .await
            .is_none());
        let allowed = make_intake(
            &f.journal,
            &f.panel,
            "vc-elev-",
            Some(f.repo.clone()),
            roster,
            AgentOnlyPolicy {
                allowed: true,
                production: false,
                overridden: false,
            },
            NOW,
        );
        let got = allowed
            .accept_for_test(&decision)
            .await
            .expect("allowed in development");
        assert_eq!(got.verified().approver_label.as_str(), "custodial");
        assert!(got.verified().no_human_signer);
        assert_eq!(got.verified().request_signer, f.panel.public_key().to_hex());
    }

    /// Finding 1: the request journal is pruned. A request of a pending case is kept; one of a closed case goes
    /// with its dispatch claim; one no case references is kept until
    /// [`ORPHAN_REQUEST_TTL`] has passed.
    #[tokio::test]
    async fn the_request_journal_is_pruned_when_its_case_closes() {
        let f = Fixture::new().await;
        let open = f.open("vc-elev-open", 1_000).await;
        let closed = f.open("vc-elev-closed", 1_000).await;
        let d = f
            .intake()
            .accept_for_test(&decide(&approver(), &closed, "reject", 1_010))
            .await
            .unwrap();
        record(&f.repo, &d).await;
        let orphan = f.sign_request("vc-elev-orphan", 1_000);
        let file = |e: &Event, suffix: &str| f.journal.join(format!("{}{suffix}.json", e.id));
        // A dispatch claim from an older version is pruned with its request.
        std::fs::write(file(&closed, ".dispatched"), b"{}").unwrap();

        let bindings = f.repo.request_bindings().await.unwrap();
        let now = std::time::SystemTime::now();
        assert_eq!(prune_request_journal(&f.journal, &bindings, now), 1);
        assert!(
            file(&open, "").exists(),
            "a pending case's request was pruned"
        );
        assert!(!file(&closed, "").exists() && !file(&closed, ".dispatched").exists());
        assert!(
            file(&orphan, "").exists(),
            "an orphan was pruned before the TTL"
        );
        let later = now + ORPHAN_REQUEST_TTL + std::time::Duration::from_secs(1);
        assert_eq!(prune_request_journal(&f.journal, &bindings, later), 1);
        assert!(!file(&orphan, "").exists());
        assert!(file(&open, "").exists());
        // A decision on the closed case is refused as closed, not as missing.
        let again = decide(&approver(), &closed, "approve", 1_020);
        assert!(f.intake().accept_for_test(&again).await.is_none());
    }

    #[test]
    fn a_first_start_subscribes_from_now() {
        assert_eq!(subscription_since(None, 42), 42);
        let young = DecisionCursor {
            created_at_s: 10,
            event_id: "aa".into(),
        };
        assert_eq!(subscription_since(Some(&young), 42), 0);
    }

    #[tokio::test]
    async fn ignores_foreign_namespace_and_other_kinds() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let r = f.sign_request("other-1", 1_000);
        assert!(intake
            .accept_for_test(&decide(&approver(), &r, "approve", 1_000))
            .await
            .is_none());
        let wrong_kind = EventBuilder::new(Kind::Custom(31401), "{}")
            .tags([Tag::identifier("vc-elev-1")])
            .sign_with_keys(&approver())
            .unwrap();
        assert!(intake.accept_for_test(&wrong_kind).await.is_none());
    }

    // -----------------------------------------------------------------
    // The intake records, the store drives
    // -----------------------------------------------------------------

    /// The draft an elevation case body holds, for the application path.
    fn content_of(p: &EnrichmentProposal) -> Option<String> {
        p.proposal_json
            .get("content")
            .and_then(|v| v.as_str())
            .map(str::to_string)
    }

    impl Fixture {
        /// Open `case_id` the way the elevation actor does now: a request
        /// committing to `draft` signed and journaled, the case inserted
        /// with the draft and stamped with the request.
        async fn open_with_draft(&self, case_id: &str, at: u64, draft: &str) -> Event {
            let content = serde_json::json!({
                "fields": {
                    "term": "Golden example",
                    crate::services::signed_decision::DRAFT_DIGEST_FIELD:
                        crate::services::signed_decision::draft_digest(draft),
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

        async fn claim(
            &self,
            intake: &DecisionIntake,
            case_id: &str,
        ) -> crate::actors::case_application::Claimed {
            crate::actors::case_application::claim_for_application(
                &self.repo,
                case_id,
                &intake.authority_now(),
                |id| read_journal(&self.journal, id),
                content_of,
            )
            .await
        }
    }

    /// A decision the relay delivers before any actor
    /// has rebuilt a working set (the boot window) is recorded by the intake
    /// itself, and the application found in the store applies it. Before,
    /// the actor's working-set miss returned silently after the intake had
    /// claimed it, and the case sat pending until it expired.
    #[tokio::test]
    async fn r3_finding4_a_decision_delivered_before_any_working_set_is_recorded_and_applied() {
        let f = Fixture::new().await;
        let r = f
            .open_with_draft("vc-elev-boot", 1_000, "# boot draft")
            .await;
        let intake = f.intake();
        let got = intake
            .accept_for_test(&decide(&approver(), &r, "approve", 1_010))
            .await;
        assert!(got.is_some(), "the decision was not admitted");
        assert_eq!(
            f.repo.get("vc-elev-boot").await.unwrap().unwrap().status,
            "approved"
        );
        match f.claim(&intake, "vc-elev-boot").await {
            crate::actors::case_application::Claimed::Ready { decision, .. } => {
                assert_eq!(decision.request_event_id, r.id.to_hex());
            }
            other => panic!("the approval is not applicable: {other:?}"),
        }
        assert_eq!(
            f.repo.get("vc-elev-boot").await.unwrap().unwrap().status,
            "applying"
        );
    }

    /// A signed approval through the decide routes (or
    /// the headset) is recorded there; the same event relayed back is a
    /// replay; and the owning actor still applies it from the store. The
    /// approval bell rings for it. Before, the relay copy was skipped, the
    /// actor never saw the case, and `approved` blocked re-proposal for
    /// ever.
    #[tokio::test]
    async fn r3_finding3_a_decide_route_approval_is_applied_by_the_owning_actor() {
        use crate::handlers::enrichment_proposals_handler::admit_signed_decision;
        let f = Fixture::new().await;
        let r = f
            .open_with_draft("vc-elev-route", 1_000, "# route draft")
            .await;
        let intake = f.intake();
        let mut bell = crate::adapters::sqlite_enrichment_repository::approvals();
        bell.borrow_and_update();
        let decision = decide(&approver(), &r, "approve", 1_010);
        let forum: nostr_bbs_core::event::NostrEvent =
            serde_json::from_str(&decision.as_json()).unwrap();
        let stored = f.repo.get("vc-elev-route").await.unwrap();
        // The decide route: the one admission, then the state machine.
        let v = admit_signed_decision(
            "vc-elev-route",
            &forum,
            None,
            stored.as_ref(),
            |id| read_journal(&f.journal, id),
            &intake.authority_now(),
        )
        .unwrap();
        f.repo
            .record_signed_decision(
                &v,
                DecisionProvenance {
                    activity_urn: "urn:visionclaw:execution:r".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            bell.has_changed().unwrap(),
            "no wake-up for the owning actor"
        );
        // The relay delivers the same event: a replay, nothing dispatched.
        assert!(intake.accept_for_test(&decision).await.is_none());
        assert!(matches!(
            f.claim(&intake, "vc-elev-route").await,
            crate::actors::case_application::Claimed::Ready { .. }
        ));
    }

    /// A superseding reject that reaches the intake
    /// before the decision it names (relays return stored events newest
    /// first) is parked, not dropped; the cursor may pass it; when the
    /// decision is recorded the supersession is applied before any claim,
    /// and the pull request never opens. Before, it was refused with a
    /// warning and lost once the cursor moved on.
    #[tokio::test]
    async fn r3_finding2_a_supersession_before_its_decision_stops_the_application() {
        let f = Fixture::new().await;
        let r = f.open_with_draft("vc-elev-early", 1_000, "# early").await;
        let intake = f.intake();
        let d = decide(&approver(), &r, "approve", 1_010);
        let s = supersede(
            &approver(),
            "vc-elev-early",
            &d.id.to_hex(),
            "reject",
            1_020,
        );
        assert!(intake.accept_for_test(&s).await.is_none());
        let inbox = f.repo.supersession_inbox(None).await.unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].state, "awaiting-target");
        assert_eq!(
            f.repo
                .decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .event_id,
            s.id.to_hex()
        );
        assert!(intake.accept_for_test(&d).await.is_some());
        assert_eq!(
            f.repo.get("vc-elev-early").await.unwrap().unwrap().status,
            "superseded"
        );
        assert!(f.repo.supersession_inbox(None).await.unwrap().is_empty());
        assert!(matches!(
            f.claim(&intake, "vc-elev-early").await,
            crate::actors::case_application::Claimed::NotClaimable
        ));

        // The same race through the decide route: the decision is recorded
        // directly while the supersession is parked; the claim waits for the
        // settlement and the settlement stops it.
        let r2 = f
            .open_with_draft("vc-elev-early2", 2_000, "# early 2")
            .await;
        let d2 = decide(&approver(), &r2, "approve", 2_010);
        let s2 = supersede(
            &approver(),
            "vc-elev-early2",
            &d2.id.to_hex(),
            "reject",
            2_020,
        );
        assert!(intake.accept_for_test(&s2).await.is_none());
        let forum: nostr_bbs_core::event::NostrEvent = serde_json::from_str(&d2.as_json()).unwrap();
        let stored = f.repo.get("vc-elev-early2").await.unwrap();
        let v = crate::handlers::enrichment_proposals_handler::admit_signed_decision(
            "vc-elev-early2",
            &forum,
            None,
            stored.as_ref(),
            |id| read_journal(&f.journal, id),
            &intake.authority_now(),
        )
        .unwrap();
        f.repo
            .record_signed_decision(
                &v,
                DecisionProvenance {
                    activity_urn: "urn:visionclaw:execution:e2".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            !f.repo.claim_application("vc-elev-early2").await.unwrap(),
            "claimed past the parked supersession"
        );
        settle_parked_supersessions(&f.repo, &intake.authority_now()).await;
        assert_eq!(
            f.repo.get("vc-elev-early2").await.unwrap().unwrap().status,
            "superseded"
        );
    }

    /// The overlap covers the future-skew bound, and an
    /// admitted decision dated ahead never carries the cursor past now.
    #[tokio::test]
    async fn r3_finding9_the_cursor_never_runs_ahead_of_the_clock() {
        assert!(CURSOR_OVERLAP_SECS >= crate::services::signed_decision::FUTURE_SKEW_SECS);
        let f = Fixture::new().await;
        let r = f.open("vc-elev-fast", NOW - 100).await;
        let intake = f.intake();
        // Signed by a roster key whose clock runs 500 s fast: admitted.
        assert!(intake
            .accept_for_test(&decide(&approver(), &r, "approve", NOW + 500))
            .await
            .is_some());
        let c = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(c.created_at_s, NOW, "the cursor ran ahead of the clock");
        // After a restart, a decision signed up to the skew before now is re-read.
        assert!(
            subscription_since(Some(&c), NOW + 10)
                <= NOW - crate::services::signed_decision::FUTURE_SKEW_SECS
        );
    }

    // -----------------------------------------------------------------
    // The reviewer's own sequences
    // -----------------------------------------------------------------

    /// Run the publish policy against scripted relay answers; returns the
    /// outcome and how many sends and lookups it made.
    async fn publish_script(
        sends: Vec<SendAttempt>,
        lookups: Vec<Option<bool>>,
    ) -> (Result<PublishOutcome, String>, usize, usize) {
        let sends = std::sync::Mutex::new(sends.into_iter());
        let lookups = std::sync::Mutex::new(lookups.into_iter());
        let (ns, nl) = (
            std::sync::atomic::AtomicUsize::new(0),
            std::sync::atomic::AtomicUsize::new(0),
        );
        let out = publish_with_retries(
            PUBLISH_ATTEMPTS,
            std::time::Duration::from_millis(1),
            || {
                ns.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let next = sends.lock().unwrap().next().expect("an unexpected send");
                async move { next }
            },
            || {
                nl.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let next = lookups
                    .lock()
                    .unwrap()
                    .next()
                    .expect("an unexpected lookup");
                async move { next }
            },
        )
        .await;
        (out, ns.into_inner(), nl.into_inner())
    }

    /// Words that repeat the relay's address are left out, and the code still acts as before.
    #[test]
    fn a_prefix_stays_readable_when_the_words_after_it_are_left_out() {
        let relay = ["wss://relay.example/made-up-path"];
        let said = |prefix: &str| {
            let words = words_of_the_relay(&relay, &format!("{prefix} not at /made-up-path"));
            assert!(!words.contains("made-up"), "{words}");
            words
        };
        assert_eq!(
            classify_relay_message(&said("duplicate:")),
            SendAttempt::Stored
        );
        for (prefix, transient) in [
            ("blocked:", false),
            ("Invalid:", false),
            ("error:", true),
            (" rate-limited:", true),
        ] {
            let SendAttempt::Refused(why) = classify_relay_message(&said(prefix)) else {
                panic!("{prefix}");
            };
            assert_eq!(is_transient_refusal(&why), transient, "{why}");
        }
        assert!(matches!(
            classify_relay_message(&said("no connection:")),
            SendAttempt::Transport(_)
        ));
        let held = said("blocked: case_held_by_another_request");
        assert_eq!(
            publish_refusal_class(&format!("forum rejected: {held}")),
            publish_refusal_class("forum rejected: blocked: case_held_by_another_request")
        );
        assert_ne!(
            publish_refusal_class(&format!("forum rejected: {held}")),
            publish_refusal_class("forum rejected: blocked: no")
        );
    }

    /// The relay's refusals are classified. A final refusal
    /// (the case held by another request) closes at once; a temporary one
    /// is retried a bounded number of times; a transport failure asks the
    /// relay for the request id before deciding, and never closes a case
    /// the forum may hold. Before, every `Err` closed the case.
    #[tokio::test]
    async fn r4_l1_a_relay_refusal_is_classified_retried_and_never_closes_a_case_the_forum_may_hold(
    ) {
        use SendAttempt::*;
        assert_eq!(
            classify_relay_message("blocked: case_held_by_another_request"),
            Refused("blocked: case_held_by_another_request".into())
        );
        assert_eq!(
            classify_relay_message("duplicate: already have this event"),
            Stored
        );
        assert_eq!(
            classify_relay_message("timeout"),
            Transport("timeout".into())
        );
        assert!(is_transient_refusal(
            "error: relay schema incomplete (broker_cases); retry later"
        ));
        assert!(!is_transient_refusal(
            "blocked: case_held_by_another_request"
        ));
        // Final: one send, no lookup.
        let (out, n, l) = publish_script(
            vec![Refused("blocked: case_held_by_another_request".into())],
            vec![],
        )
        .await;
        assert_eq!((n, l), (1, 0));
        let reason = out.unwrap_err();
        assert_eq!(
            publish_refusal_class(&format!("the signed request was not taken: {reason}")),
            "held_by_another_request"
        );
        // Temporary, then stored.
        let (out, n, _) = publish_script(
            vec![
                Refused("error: could not look up the request's case; retry".into()),
                Stored,
            ],
            vec![],
        )
        .await;
        assert_eq!((out, n), (Ok(PublishOutcome::Stored), 2));
        // Temporary every time: bounded, then classified transient.
        let e = || Refused("error: the relay could not record the request's case; retry".into());
        let (out, n, _) = publish_script(vec![e(), e(), e()], vec![]).await;
        assert_eq!(n, PUBLISH_ATTEMPTS as usize);
        assert_eq!(publish_refusal_class(&out.unwrap_err()), "transient");
        // A timeout whose request the relay did store: stored, no resend.
        let (out, n, l) = publish_script(vec![Transport("timeout".into())], vec![Some(true)]).await;
        assert_eq!((out, n, l), (Ok(PublishOutcome::Stored), 1, 1));
        // Timeouts the relay says it does not hold: unconfirmed, not closed
        // (the send may still be in flight; the next cycles
        // ask again).
        let t = || Transport("timeout".into());
        let (out, _, l) = publish_script(
            vec![t(), t(), t()],
            vec![Some(false), Some(false), Some(false)],
        )
        .await;
        assert_eq!(l, 3);
        assert!(matches!(out, Ok(PublishOutcome::Unconfirmed(_))), "{out:?}");
        // The last attempt can neither send nor ask: the case stays open.
        let (out, _, _) =
            publish_script(vec![t(), t(), t()], vec![Some(false), Some(false), None]).await;
        assert!(matches!(out, Ok(PublishOutcome::Unconfirmed(_))), "{out:?}");
    }

    /// After a transport failure, a "not held" answer is not
    /// final: the send may still be in flight at the relay. When the last
    /// attempt ends that way the request is unconfirmed (re-checked on the
    /// next cycles), not closed, so a late store at the relay is found by
    /// the re-check instead of leaving the forum with a case VisionClaw
    /// closed. A definite refusal still closes at once.
    /// A case closed at the unconfirmed bound reads as a
    /// transport failure on the lifecycle view, not `unknown`; the reason
    /// written by 459064b4a is read the same way.
    #[test]
    fn r8_closures_at_the_unconfirmed_bound_are_transport() {
        assert_eq!(
            publish_refusal_class(
                "the relay could not be reached to confirm request abc after 6 checks (connection refused); \
                 closed so the subject may be proposed again"
            ),
            "transport"
        );
    }

    #[tokio::test]
    async fn r6_f1_a_not_held_answer_after_a_transport_failure_leaves_the_request_unconfirmed() {
        use SendAttempt::*;
        let t = || Transport("timeout".into());
        let (out, n, l) = publish_script(
            vec![t(), t(), t()],
            vec![Some(false), Some(false), Some(false)],
        )
        .await;
        assert_eq!((n, l), (3, 3));
        assert!(matches!(out, Ok(PublishOutcome::Unconfirmed(_))), "{out:?}");
        // A transport failure, then a definite refusal: closed, as before.
        let (out, _, _) = publish_script(
            vec![t(), Refused("blocked: case_held_by_another_request".into())],
            vec![Some(false)],
        )
        .await;
        assert!(out.is_err(), "{out:?}");
    }

    /// One re-check of an unconfirmed request. Held is held
    /// (no send); not held re-sends the same event, whose `duplicate:` or
    /// acceptance is held; a final refusal closes; a temporary refusal, a
    /// failed re-send or a relay that cannot be asked is unreachable.
    #[tokio::test]
    async fn r6_f1_a_recheck_asks_by_id_then_resends_the_same_event() {
        use SendAttempt::*;
        async fn check(lookup: Option<bool>, send: Option<SendAttempt>) -> (RequestCheck, bool) {
            let sent = std::sync::atomic::AtomicBool::new(false);
            let out = recheck_with(
                || {
                    sent.store(true, std::sync::atomic::Ordering::SeqCst);
                    let a = send.clone().expect("an unexpected send");
                    async move { a }
                },
                || async move { lookup },
            )
            .await;
            (out, sent.into_inner())
        }
        assert_eq!(check(Some(true), None).await, (RequestCheck::Held, false));
        assert_eq!(
            check(Some(false), Some(Stored)).await,
            (RequestCheck::Held, true)
        );
        assert_eq!(
            check(
                Some(false),
                Some(classify_relay_message("duplicate: already have this event"))
            )
            .await,
            (RequestCheck::Held, true)
        );
        assert!(matches!(
            check(Some(false), Some(Refused("blocked: case_held_by_another_request".into()))).await,
            (RequestCheck::Refused(r), true) if r.contains("case_held_by_another_request")
        ));
        assert!(matches!(
            check(Some(false), Some(Refused("rate-limited: slow down".into()))).await,
            (RequestCheck::Unreachable(_), true)
        ));
        assert!(matches!(
            check(Some(false), Some(Transport("timeout".into()))).await,
            (RequestCheck::Unreachable(_), true)
        ));
        assert!(matches!(
            check(None, None).await,
            (RequestCheck::Unreachable(_), false)
        ));
    }

    /// A second roster key: a superseder holding a higher governance role,
    /// whose supersession reaches VisionClaw through the forum relay.
    fn higher_role() -> Keys {
        Keys::parse("1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f809").unwrap()
    }

    fn two_key_roster() -> ApproverRoster {
        ApproverRoster::parse(&format!(
            "{},{}",
            approver().public_key().to_hex(),
            higher_role().public_key().to_hex()
        ))
        .unwrap()
    }

    async fn status_of(f: &Fixture, case_id: &str) -> String {
        f.repo.get(case_id).await.unwrap().unwrap().status
    }

    /// Path 1, step by step as the reviewer replayed it: a
    /// signed approval is recorded and claimed; the application fails ("no
    /// GitHub token"); the forum relays a superseding reject from a higher
    /// role; an admin presses Retry. Before, the case stayed `failed`, the
    /// retry moved it back to `approved` because the original approval row
    /// still existed, and the claim opened a pull request for a decision the
    /// forum had overturned.
    #[tokio::test]
    async fn r4_h1_a_retry_after_a_failed_application_never_applies_an_overturned_approval() {
        use crate::actors::case_application::{claim_for_application, fail, Claimed};
        use crate::handlers::enrichment_proposals_handler::retry_application_body;
        let f = Fixture::new().await;
        let intake = f.intake_with(two_key_roster());
        let r = f.open_with_draft("vc-elev-h1", 1_000, "# h1 draft").await;
        let d = decide(&approver(), &r, "approve", 1_010);
        assert!(intake.accept_for_test(&d).await.is_some());
        // 1. claimed; 2. the application fails.
        let claim = |repo: Arc<SqliteEnrichmentRepository>| {
            let journal = f.journal.clone();
            let authority = intake.authority_now();
            async move {
                claim_for_application(
                    &repo,
                    "vc-elev-h1",
                    &authority,
                    |id| read_journal(&journal, id),
                    content_of,
                )
                .await
            }
        };
        assert!(matches!(claim(f.repo.clone()).await, Claimed::Ready { .. }));
        fail(
            &f.repo,
            "vc-elev-h1",
            "no GitHub token (PRIVATE_REPO_GITHUB_PAT)",
        )
        .await;
        assert_eq!(status_of(&f, "vc-elev-h1").await, "failed");
        // 3. the forum relays a superseding reject from a higher role.
        let s = supersede(
            &higher_role(),
            "vc-elev-h1",
            &d.id.to_hex(),
            "reject",
            1_020,
        );
        assert!(intake.accept_for_test(&s).await.is_none());
        assert_eq!(
            f.repo
                .supersessions(Some("vc-elev-h1"))
                .await
                .unwrap()
                .len(),
            1,
            "the supersession was not recorded"
        );
        // 5. an admin presses Retry: refused, and nothing is claimed.
        let (code, body) = retry_application_body(&f.repo, "vc-elev-h1", "admin").await;
        assert_eq!(
            code,
            actix_web::http::StatusCode::CONFLICT,
            "the retry was accepted: {body}"
        );
        assert!(
            matches!(claim(f.repo.clone()).await, Claimed::NotClaimable),
            "claimed after the retry"
        );
        assert_ne!(status_of(&f, "vc-elev-h1").await, "applying");
        // The supersession took the failed case out (`failed → superseded`),
        // so the route says the case is no longer a failed application; and
        // a failed case whose approval is no longer in force is refused as
        // `approval_superseded` (the store-level check, same statement).
        assert_eq!(status_of(&f, "vc-elev-h1").await, "superseded");
        assert_eq!(body["code"], "case_not_failed");
        let f_in = f
            .repo
            .outcome_in_force("vc-elev-h1")
            .await
            .unwrap()
            .unwrap();
        assert_eq!((f_in.outcome.as_str(), f_in.depth), ("reject", 1));
        let t = f
            .repo
            .transitions_for("vc-elev-h1")
            .await
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            (
                t.from_status.as_deref(),
                t.to_status.as_str(),
                t.cause.as_str()
            ),
            (Some("failed"), "superseded", "supersession")
        );
    }

    /// Path 2: a signed approval through the decide route is
    /// recorded and written back (`writeback_committed = 1`, exactly the two
    /// store calls `commit_decision` makes); a superseding reject from a
    /// higher role is relayed before the owning actor claims the case. Before,
    /// the write-back counted as "already applied", the effect was
    /// `pending-review`, the case stayed `approved`, and the next claim opened
    /// the pull request anyway.
    #[tokio::test]
    async fn r4_h1_a_decide_route_approval_superseded_before_its_claim_is_never_applied() {
        use crate::handlers::enrichment_proposals_handler::admit_signed_decision;
        let f = Fixture::new().await;
        let intake = f.intake_with(two_key_roster());
        let r = f.open_with_draft("vc-elev-h1b", 1_000, "# h1b draft").await;
        let d = decide(&approver(), &r, "approve", 1_010);
        let forum: nostr_bbs_core::event::NostrEvent = serde_json::from_str(&d.as_json()).unwrap();
        let stored = f.repo.get("vc-elev-h1b").await.unwrap();
        let v = admit_signed_decision(
            "vc-elev-h1b",
            &forum,
            None,
            stored.as_ref(),
            |id| read_journal(&f.journal, id),
            &intake.authority_now(),
        )
        .unwrap();
        let activity = "urn:visionclaw:execution:h1b";
        f.repo
            .record_signed_decision(
                &v,
                DecisionProvenance {
                    activity_urn: activity.into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        f.repo
            .mark_writeback_committed("vc-elev-h1b", activity, 1)
            .await
            .unwrap();
        assert_eq!(status_of(&f, "vc-elev-h1b").await, "approved");
        // The forum relays a superseding reject before any claim.
        let s = supersede(
            &higher_role(),
            "vc-elev-h1b",
            &d.id.to_hex(),
            "reject",
            1_020,
        );
        assert!(intake.accept_for_test(&s).await.is_none());
        assert!(
            matches!(
                f.claim(&intake, "vc-elev-h1b").await,
                crate::actors::case_application::Claimed::NotClaimable
            ),
            "an overturned approval was claimed for application"
        );
        assert_eq!(status_of(&f, "vc-elev-h1b").await, "superseded");
    }

    /// The catch-up scenario: a decision signed while
    /// VisionClaw was down is delivered at boot, recorded by the intake and
    /// claimed by a drive before boot reconciliation has run. Reconciliation
    /// must not fail that live application as "interrupted", and the pull
    /// request it opens must be recorded. Before, `fail_interrupted` failed
    /// every `applying` case of the prefix, `mark_elevating` then answered
    /// "no longer applying", and the open pull request was never recorded.
    #[tokio::test]
    async fn r4_m1_reconciliation_after_a_boot_claim_leaves_the_live_application_alone() {
        use crate::actors::case_application::{fail_interrupted, Claimed};
        let f = Fixture::new().await;
        let intake = f.intake();
        let r = f.open_with_draft("vc-elev-m1", 1_000, "# m1 draft").await;
        // Delivered at boot (catch-up), recorded and claimed by the first drive.
        assert!(intake
            .accept_for_test(&decide(&approver(), &r, "approve", 1_010))
            .await
            .is_some());
        assert!(matches!(
            f.claim(&intake, "vc-elev-m1").await,
            Claimed::Ready { .. }
        ));
        // Boot reconciliation runs next.
        assert_eq!(
            fail_interrupted(&f.repo, "vc-elev-").await.unwrap(),
            0,
            "a live application was failed as interrupted"
        );
        assert_eq!(status_of(&f, "vc-elev-m1").await, "applying");
        assert!(
            f.repo
                .mark_elevating("vc-elev-m1", "https://github.com/o/r/pull/7")
                .await
                .unwrap(),
            "the opened pull request was not recorded"
        );
    }

    // -----------------------------------------------------------------
    // Catch-up before the gate, and reading back
    // (paging to the cursor)
    // -----------------------------------------------------------------

    /// Kind-31403 traffic of other panels (kanban cards), dated `at(i)`.
    fn filler(n: usize, at: impl Fn(usize) -> u64) -> Vec<Event> {
        let k = Keys::generate();
        (0..n)
            .map(|i| {
                EventBuilder::new(
                    Kind::Custom(KIND_ACTION_RESPONSE),
                    r#"{"action":"approve"}"#,
                )
                .tags([Tag::identifier(format!("kanban-card-{i}"))])
                .custom_created_at(Timestamp::from(at(i)))
                .sign_with_keys(&k)
                .unwrap()
            })
            .collect()
    }

    /// An approved case `case_id` (the approval through the intake, which
    /// sets the cursor) and its approval event.
    async fn approved_case(f: &Fixture, intake: &DecisionIntake, case_id: &str, at: u64) -> Event {
        let r = f.open_with_draft(case_id, at, "# draft").await;
        let approval = decide(&approver(), &r, "approve", at + 10);
        assert!(intake.accept_for_test(&approval).await.is_some());
        approval
    }

    /// The forum relay holds more than one page of kind-31403 events
    /// since the cursor; the rejection of an approved case, signed first
    /// while the server was down, is on the LAST (oldest) page. An unpaged
    /// read (what the subscription sent until this change: kind and since,
    /// no limit) gets only the newest 500 and misses it; the paged catch-up
    /// records it, so the overturned approval is never claimed.
    #[tokio::test]
    async fn r10_2_a_rejection_on_the_last_page_is_caught_up() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let approval = approved_case(&f, &intake, "vc-elev-p1", 1_000).await;
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        let rejection = supersede(
            &approver(),
            "vc-elev-p1",
            &approval.id.to_hex(),
            "reject",
            1_020,
        );
        let mut relay = ForumRelay::default();
        relay.events.push(approval.clone());
        relay.events.push(rejection.clone());
        relay
            .events
            .extend(filler(1_200, |i| 1_100 + (i as u64 / 3)));
        let since = subscription_since(Some(&cursor), 5_000);

        let unpaged = relay.read(since, None, None);
        assert_eq!(unpaged.len(), 500);
        assert!(
            !unpaged.iter().any(|e| e.id == rejection.id),
            "the fake relay does not cap like the forum"
        );

        let asked = std::sync::Mutex::new(Vec::new());
        let (sink, _out) = tokio::sync::mpsc::unbounded_channel();
        let done = refresh(&intake, &sink, since, |req| {
            asked.lock().unwrap().push(req);
            let r = relay.page(req);
            async move { r }
        })
        .await
        .expect("refreshed");
        assert_eq!(done.events, 1_202);
        assert!(
            asked.lock().unwrap().len() >= 4,
            "{:?}",
            asked.lock().unwrap()
        );
        assert!(asked
            .lock()
            .unwrap()
            .iter()
            .all(|r| r.limit == CATCH_UP_PAGE_LIMIT && r.since == since));
        assert_eq!(
            status_of(&f, "vc-elev-p1").await,
            "superseded",
            "the rejection on the last page was missed"
        );
        assert!(!f.repo.claim_application("vc-elev-p1").await.unwrap());
    }

    /// More events dated one second than a page holds cannot be
    /// paged past by `until` (the relay has no id cursor): the catch-up
    /// fails rather than call itself complete (a full page at one second
    /// fails too: it cannot be told from more). Fewer than a page at one
    /// second is read completely, in signed order.
    #[tokio::test]
    async fn r10_2_more_events_in_one_second_than_a_page_fails_the_read() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let mut relay = ForumRelay::default();
        relay
            .events
            .extend(filler(CATCH_UP_PAGE_LIMIT + 1, |_| 2_000));
        let (sink, _out) = tokio::sync::mpsc::unbounded_channel();
        let err = refresh(&intake, &sink, 1_000, |req| {
            let r = relay.page(req);
            async move { r }
        })
        .await
        .unwrap_err();
        assert!(err.contains("cannot be paged past"), "{err}");
        let mut relay = ForumRelay::default();
        // A full page at one second is ambiguous (more may follow), so it
        // fails too; one fewer than a page is read completely.
        relay
            .events
            .extend(filler(CATCH_UP_PAGE_LIMIT - 1, |_| 2_000));
        relay.events.extend(filler(3, |_| 1_999));
        let back = read_back(1_000, |req| {
            let r = relay.page(req);
            async move { r }
        })
        .await
        .unwrap();
        assert_eq!(back.events.len(), CATCH_UP_PAGE_LIMIT + 2);
        let mut sorted = back.events.clone();
        sorted.sort_by_key(|e| (e.created_at, e.id));
        assert_eq!(back.events, sorted, "not in signed order");
    }

    /// Now a refresh of the local view: a page that fails (timeout,
    /// the relay closed the read) fails the whole read and nothing is
    /// delivered; the next read of the same window completes. Since the
    /// point-of-use confirmation nothing waits for it (no gate).
    #[tokio::test]
    async fn r10_2_a_page_that_fails_fails_the_refresh_and_delivers_nothing() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let approval = approved_case(&f, &intake, "vc-elev-p3", 1_000).await;
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        let mut relay = ForumRelay::default();
        relay.events.push(approval.clone());
        relay.events.push(supersede(
            &approver(),
            "vc-elev-p3",
            &approval.id.to_hex(),
            "reject",
            1_020,
        ));
        relay.events.extend(filler(700, |i| 1_100 + i as u64));
        let since = subscription_since(Some(&cursor), 5_000);
        let (sink, _out) = tokio::sync::mpsc::unbounded_channel();
        let mut n = 0;
        let err = refresh(&intake, &sink, since, |req| {
            n += 1;
            let r = if n == 2 {
                Err("the relay sent no end of stored events within 20 s".to_string())
            } else {
                relay.page(req)
            };
            async move { r }
        })
        .await
        .unwrap_err();
        assert!(err.contains("page 2"), "{err}");
        assert_eq!(
            status_of(&f, "vc-elev-p3").await,
            "approved",
            "a partial read delivered events"
        );
        refresh(&intake, &sink, since, |req| {
            let r = relay.page(req);
            async move { r }
        })
        .await
        .unwrap();
        assert_eq!(status_of(&f, "vc-elev-p3").await, "superseded");
    }

    /// The refresh no longer has to REACH the stored
    /// cursor. The relay holding nothing at or before the cursor (its event
    /// replaced by the signer's newer 31403, a reset, a purge, NIP-40 expiry)
    /// made the boot catch-up fail on every attempt for ever, and held every
    /// application; now the refresh records what the relay holds and the
    /// point-of-use confirmation decides each case.
    #[tokio::test]
    async fn r12_1_a_cursor_the_relay_no_longer_reaches_does_not_fail_the_refresh() {
        let f = Fixture::new().await;
        let intake = f.intake();
        approved_case(&f, &intake, "vc-elev-p4", 1_000).await;
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        let since = subscription_since(Some(&cursor), 5_000);
        let (sink, _out) = tokio::sync::mpsc::unbounded_channel();
        let mut relay = ForumRelay::default();
        relay.events.extend(filler(20, |i| 1_500 + i as u64));
        let done = refresh(&intake, &sink, since, |req| {
            let r = relay.page(req);
            async move { r }
        })
        .await
        .expect("a cursor the relay no longer reaches is not a failure any more");
        assert_eq!(done.events, 20);
    }

    /// Now a refresh: a live event that arrives while the refresh
    /// runs is held and processed after every refreshed event, so the order
    /// of one case's events is kept: the refresh records a re-approval (a
    /// link) and the live rejection of that link, published during the
    /// refresh, is recorded as its successor, not parked ahead of it.
    #[tokio::test]
    async fn r10_1_a_live_event_during_the_refresh_is_processed_after_it() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let approval = approved_case(&f, &intake, "vc-elev-c2", 1_000).await;
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        let link = supersede(
            &approver(),
            "vc-elev-c2",
            &approval.id.to_hex(),
            "approve",
            1_020,
        );
        let live = supersede(
            &approver(),
            "vc-elev-c2",
            &link.id.to_hex(),
            "reject",
            1_030,
        );
        let mut relay = ForumRelay::default();
        relay.events.push(approval.clone());
        relay.events.push(link.clone());
        let (tx, rx) = tokio::sync::broadcast::channel(16);
        let (sink, _out) = tokio::sync::mpsc::unbounded_channel();
        let since = subscription_since(Some(&cursor), 5_000);
        let url = RelayUrl::parse("wss://relay.example").unwrap();
        let mut pages = 0;
        refresh(&intake, &sink, since, |req| {
            pages += 1;
            if pages == 1 {
                tx.send(RelayPoolNotification::Event {
                    relay_url: url.clone(),
                    subscription_id: SubscriptionId::new("live"),
                    event: Box::new(live.clone()),
                })
                .unwrap();
            }
            let r = relay.page(req);
            async move { r }
        })
        .await
        .unwrap();
        assert!(f.repo.supersession_inbox(None).await.unwrap().is_empty());
        drop(tx);
        pump_decisions(&intake, rx, None, &sink, since, |_| async {
            Ok(Vec::new())
        })
        .await;
        let chain = f.repo.supersessions(Some("vc-elev-c2")).await.unwrap();
        assert_eq!(chain.len(), 2, "{chain:?}");
        assert!(chain
            .iter()
            .any(|s| s.superseding_event_id == live.id.to_hex()
                && s.superseded_event_id == link.id.to_hex()));
        assert!(
            f.repo.supersession_inbox(None).await.unwrap().is_empty(),
            "the live event was parked"
        );
        assert_eq!(status_of(&f, "vc-elev-c2").await, "superseded");
        assert_eq!(
            f.repo
                .decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .event_id,
            live.id.to_hex()
        );
    }

    /// The neighbour: a supersession that arrived before the link it
    /// names was parked; when the link is recorded it is settled at once
    /// (as after a recorded decision), so an application in progress meets
    /// it at its next step. Before, it waited for the next drive.
    #[tokio::test]
    async fn r10_1_a_supersession_parked_before_its_link_settles_when_the_link_is_recorded() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let r = f.open_with_draft("vc-elev-c3", 1_000, "# c3").await;
        let approval = decide(&approver(), &r, "approve", 1_010);
        assert!(intake.accept_for_test(&approval).await.is_some());
        assert!(f.repo.claim_application("vc-elev-c3").await.unwrap());
        let link = supersede(
            &approver(),
            "vc-elev-c3",
            &approval.id.to_hex(),
            "approve",
            1_020,
        );
        let early = supersede(
            &approver(),
            "vc-elev-c3",
            &link.id.to_hex(),
            "reject",
            1_030,
        );
        assert!(intake.accept_for_test(&early).await.is_none());
        assert_eq!(
            f.repo
                .supersession_inbox(Some("awaiting-target"))
                .await
                .unwrap()
                .len(),
            1
        );
        assert!(intake.accept_for_test(&link).await.is_none());
        assert!(
            f.repo
                .supersession_inbox(Some("awaiting-target"))
                .await
                .unwrap()
                .is_empty(),
            "the parked supersession still waits after its link was recorded"
        );
        assert!(
            !f.repo.confirm_in_force("vc-elev-c3").await.unwrap(),
            "the application went on past a recorded rejection"
        );
        assert_eq!(status_of(&f, "vc-elev-c3").await, "superseded");
    }

    // -----------------------------------------------------------------
    // Refused siblings and the reconnect
    // -----------------------------------------------------------------

    /// A store failure while recording a relayed event is not
    /// swallowed and the cursor does not pass the event. Before, `accept`
    /// logged "read again after a restart" and returned nothing, and the next
    /// event moved the cursor past the unrecorded one. Now the event is kept
    /// and recorded before the next one, and the cursor holds still until
    /// it is.
    #[tokio::test]
    async fn r12_3_a_store_failure_is_kept_and_the_cursor_does_not_pass_the_event() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let r1 = f.open("vc-elev-sf1", 1_000).await;
        let r2 = f.open("vc-elev-sf2", 1_000).await;
        let d1 = decide(&approver(), &r1, "approve", 1_010);
        let d2 = decide(&approver(), &r2, "approve", 1_020);
        let (sink, mut out) = tokio::sync::mpsc::unbounded_channel();
        let raw = rusqlite::Connection::open(f._dir.path().join("enrich.sqlite3")).unwrap();
        raw.execute_batch("ALTER TABLE enrichment_proposals RENAME TO enrichment_proposals_away")
            .unwrap();
        assert!(
            intake.accept(&d1).await.is_err(),
            "a store failure was swallowed"
        );
        assert!(intake.deliver(&d1, &sink).await);
        raw.execute_batch("ALTER TABLE enrichment_proposals_away RENAME TO enrichment_proposals")
            .unwrap();
        assert_eq!(intake.retained_count(), 1);
        assert!(
            f.repo.decision_cursor("vc-elev-").await.unwrap().is_none(),
            "the cursor moved past an unrecorded event"
        );
        assert_eq!(status_of(&f, "vc-elev-sf1").await, "pending");
        // The next event: the kept one is recorded first.
        assert!(intake.deliver(&d2, &sink).await);
        assert_eq!(intake.retained_count(), 0);
        assert_eq!(status_of(&f, "vc-elev-sf1").await, "approved");
        assert_eq!(status_of(&f, "vc-elev-sf2").await, "approved");
        assert_eq!(
            f.repo
                .decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .created_at_s,
            1_020
        );
        drop(sink);
        let mut got = Vec::new();
        while let Some(d) = out.recv().await {
            got.push(d.case_id().to_string());
        }
        assert_eq!(
            got,
            vec!["vc-elev-sf1".to_string(), "vc-elev-sf2".to_string()]
        );
    }

    /// A refused sibling (store side): A approves; VisionClaw
    /// records R2 (approve) as A's successor; the relay delivers X (approve,
    /// a higher role) naming A, refused here as a second successor; then R1
    /// (reject) naming X, which waits for ever because X is never recorded.
    /// On the forum X may be the first successor and R1 in force. Before,
    /// R1 neither blocked nor moved anything and the claim was granted; now
    /// the case is stopped (`superseded`, saying why) in both orders of
    /// arrival. Uses only API that existed at 122a64c33.
    #[tokio::test]
    async fn r12_7_a_rejection_of_a_refused_sibling_blocks_the_application() {
        for x_first in [true, false] {
            let f = Fixture::new().await;
            let intake = f.intake_with(two_key_roster());
            let case = if x_first {
                "vc-elev-r127a"
            } else {
                "vc-elev-r127b"
            };
            let r = f.open_with_draft(case, 1_000, "# r127").await;
            let a = decide(&approver(), &r, "approve", 1_010);
            assert!(intake.accept_for_test(&a).await.is_some());
            let r2 = supersede(&approver(), case, &a.id.to_hex(), "approve", 1_020);
            assert!(intake.accept_for_test(&r2).await.is_none());
            let x = supersede(&higher_role(), case, &a.id.to_hex(), "approve", 1_030);
            let r1 = supersede(&approver(), case, &x.id.to_hex(), "reject", 1_040);
            if x_first {
                assert!(intake.accept_for_test(&x).await.is_none());
                assert!(intake.accept_for_test(&r1).await.is_none());
            } else {
                assert!(intake.accept_for_test(&r1).await.is_none());
                assert!(intake.accept_for_test(&x).await.is_none());
            }
            let inbox = f.repo.supersession_inbox(None).await.unwrap();
            assert!(
                inbox
                    .iter()
                    .any(|p| p.superseding_event_id == x.id.to_hex() && p.state == "refused"),
                "{inbox:?}"
            );
            assert!(
                inbox
                    .iter()
                    .any(|p| p.superseding_event_id == r1.id.to_hex()),
                "{inbox:?}"
            );
            assert!(
                matches!(
                    f.claim(&intake, case).await,
                    crate::actors::case_application::Claimed::NotClaimable
                ),
                "claimed past a rejection of a refused sibling ({})",
                if x_first {
                    "sibling first"
                } else {
                    "rejection first"
                }
            );
            assert_eq!(status_of(&f, case).await, "superseded");
        }
    }

    /// The pump refreshes the local view from the cursor when the relay
    /// connection comes back (the pool re-sends the live
    /// REQ unpaged, so the relay answers only its newest events); a re-read
    /// that fails is logged and the pump carries on.
    #[tokio::test]
    async fn a_reconnect_refreshes_from_the_cursor_and_a_failed_refresh_is_soft() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let r0 = f.open("vc-elev-rc0", 9_000).await;
        assert!(intake
            .accept_for_test(&decide(&approver(), &r0, "approve", 9_000))
            .await
            .is_some());
        let r1 = f.open("vc-elev-rc1", 9_500).await;
        let missed = decide(&approver(), &r1, "approve", 9_500);
        let (tx, rx) = tokio::sync::broadcast::channel(16);
        let (rtx, rrx) = tokio::sync::mpsc::unbounded_channel();
        let asked = std::sync::Mutex::new(Vec::new());
        let held = vec![missed.clone()];
        let refetch = |since: u64| {
            let n = {
                let mut a = asked.lock().unwrap();
                a.push(since);
                a.len()
            };
            let found = held.clone();
            async move {
                if n == 1 {
                    Err("the relay sent no end of stored events within 20 s".to_string())
                } else {
                    Ok(found)
                }
            }
        };
        let (sink, _out) = tokio::sync::mpsc::unbounded_channel();
        let drive = async {
            rtx.send(()).unwrap();
            while asked.lock().unwrap().len() < 1 {
                tokio::task::yield_now().await;
            }
            rtx.send(()).unwrap();
            while asked.lock().unwrap().len() < 2 {
                tokio::task::yield_now().await;
            }
            tx.send(RelayPoolNotification::Shutdown).unwrap();
        };
        tokio::join!(
            pump_decisions(&intake, rx, Some(rrx), &sink, 8_000, refetch),
            drive
        );
        assert_eq!(*asked.lock().unwrap(), vec![9_000 - CURSOR_OVERLAP_SECS; 2]);
        assert_eq!(
            status_of(&f, "vc-elev-rc1").await,
            "approved",
            "the reconnect did not refresh the local view"
        );
    }

    /// Paging through the real nostr-sdk client and a websocket relay with
    /// the forum's cap: 1 300 events are read back in pages of 500 to EOSE,
    /// every one once; a relay that drops the connection mid-read fails the
    /// read instead of returning what it had.
    #[tokio::test]
    async fn r10_2_the_real_client_pages_a_websocket_relay_with_the_forums_limit() {
        let mut relay = ForumRelay::default();
        relay
            .events
            .extend(filler(1_300, |i| 10_000 + (i as u64 / 2)));
        let (url, reqs) = ws_relay(relay.clone(), None).await;
        let client = Client::new(Keys::generate());
        client.add_relay(url.as_str()).await.unwrap();
        client.connect().await;
        client
            .wait_for_connection(std::time::Duration::from_secs(5))
            .await;
        let back = read_back(9_000, |req| {
            let client = client.clone();
            async move { fetch_page(&client, req, std::time::Duration::from_secs(5)).await }
        })
        .await
        .expect("read back");
        assert_eq!(back.events.len(), 1_300);
        let ids: std::collections::HashSet<_> = back.events.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), 1_300);
        let asked = reqs.lock().unwrap().clone();
        assert!(asked.len() >= 3, "{asked:?}");
        assert!(asked
            .iter()
            .all(|f| f["limit"] == CATCH_UP_PAGE_LIMIT as u64
                && f["kinds"] == serde_json::json!([31403])));

        let (url, _) = ws_relay(relay, Some(1)).await;
        let client = Client::new(Keys::generate());
        client.add_relay(url.as_str()).await.unwrap();
        client.connect().await;
        client
            .wait_for_connection(std::time::Duration::from_secs(5))
            .await;
        let err = read_back(9_000, |req| {
            let client = client.clone();
            async move { fetch_page(&client, req, std::time::Duration::from_secs(3)).await }
        })
        .await
        .unwrap_err();
        assert!(err.contains("page 2"), "{err}");
    }
}
