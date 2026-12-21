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
}

impl AcspClient {
    /// Build from a 64-hex secret key and connect the relay pool to the forum
    /// relay.
    pub async fn connect(secret_hex: &str, forum_relay_url: &str) -> Result<Self, String> {
        let secret_key =
            SecretKey::from_hex(secret_hex).map_err(|e| format!("ACSP secret key: {e}"))?;
        let keys = Keys::new(secret_key);
        let client = Client::new(keys.clone());
        client
            .add_relay(forum_relay_url)
            .await
            .map_err(|e| format!("ACSP add_relay: {e}"))?;
        // nostr-sdk connects in the background and keeps retrying; an
        // unreachable relay surfaces later as nostr_relay_pool errors.
        client.connect().await;
        info!(
            "[ACSP] panel identity {} connecting to {} in the background (register this pubkey in the relay agent_registry)",
            keys.public_key().to_hex(),
            forum_relay_url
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
        Ok(Self {
            keys,
            client,
            request_dir,
        })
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
    /// the request (independent review 6, F1). The case is then stamped
    /// unconfirmed and re-checked each cycle ([`Self::recheck_request`]).
    pub async fn publish_request(&self, ev: &UnsignedAcspEvent) -> Result<RequestPublication, String> {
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
            // hold the request (independent review 4, L1). The same signed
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
            return Ok(RequestPublication { event_id: event.id.to_hex(), unconfirmed });
        }
        let output = self
            .client
            .send_event(&event)
            .await
            .map_err(|e| format!("ACSP publish failed: {e}"))?;
        if output.success.is_empty() {
            let reason = output
                .failed
                .values()
                .next()
                .cloned()
                .unwrap_or_else(|| "no relay accepted the event".into());
            return Err(format!("forum rejected: {reason}"));
        }
        debug!("[ACSP] published kind {} event {}", ev.kind, output.id());
        Ok(RequestPublication { event_id: output.id().to_hex(), unconfirmed: None })
    }

    /// Ask the relay again about an unconfirmed case-opening request
    /// (independent review 6, F1): the SAME signed event, read back from the
    /// request journal, is looked up by id and, when the relay does not hold
    /// it, re-sent (a relay that stored it meanwhile answers `duplicate:`).
    ///
    /// A request this server can no longer send (not in the journal, signed
    /// by another panel key, unreadable) is still looked up by id: held is
    /// held; otherwise it is [`RequestCheck::NotResendable`], never a refusal,
    /// because the relay was not the one that said no and may hold it
    /// (independent review 8, N1).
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
            Err(why) => {
                let held = match EventId::from_hex(request_id) {
                    Ok(id) => relay_holds_id(client, id).await,
                    Err(_) => None,
                };
                recheck_unsendable(held, why)
            }
        }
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
        let output = self
            .client
            .send_event(&event)
            .await
            .map_err(|e| format!("ACSP forward failed: {e}"))?;
        if output.success.is_empty() {
            let reason = output
                .failed
                .values()
                .next()
                .cloned()
                .unwrap_or_else(|| "no relay accepted the event".into());
            return Err(format!("forum rejected: {reason}"));
        }
        Ok(output.id().to_hex())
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
        read_journal(&self.request_dir, request_id).filter(|r| r.pubkey.eq_ignore_ascii_case(&panel))
    }

    /// Settle every parked supersession whose target is now recorded
    /// ([`settle_parked_supersessions`]) under the live authority.
    pub async fn settle_parked_supersessions(&self, repo: &SqliteEnrichmentRepository) {
        settle_parked_supersessions(repo, &self.decision_authority()).await;
    }

    /// Long-lived subscription for kind-31403 ActionResponse events whose
    /// d-tag starts with `case_prefix` (each agentic actor namespaces its case
    /// ids, e.g. `vc-elev-`). Decisions are delivered through `sink`. The SDK
    /// pool owns reconnection; this future runs until the receiver side of
    /// `sink` drops.
    ///
    /// With a `cursor` store the subscription resumes from the newest decision
    /// it processed before (less [`CURSOR_OVERLAP_SECS`]), so a decision signed
    /// while this server was down is still delivered; events are de-duplicated
    /// by id. A store with no cursor yet starts from when this process started
    /// (independent review 8, N3: the actors start the subscription only
    /// after boot reconciliation has succeeded, and a case opened in between
    /// must not miss its decision). Without a store it starts at "now" and
    /// says so.
    pub async fn run_decision_subscription(
        &self,
        case_prefix: String,
        sink: tokio::sync::mpsc::UnboundedSender<CaseDecision>,
        cursor: Option<Arc<SqliteEnrichmentRepository>>,
    ) {
        let now = Timestamp::now().as_u64();
        let stored = match &cursor {
            Some(repo) => match repo.decision_cursor(&case_prefix).await {
                Ok(c) => c,
                Err(e) => {
                    warn!("[ACSP] decision cursor unreadable for '{case_prefix}': {e}; starting at now");
                    None
                }
            },
            None => {
                warn!("[ACSP] no decision cursor store for '{case_prefix}': decisions signed while this server is down will be missed");
                None
            }
        };
        let since = match &cursor {
            Some(_) => {
                let started = u64::try_from(crate::adapters::sqlite_enrichment_repository::lifecycle::ProcessMarker::current().started_at_ms / 1000).unwrap_or(now);
                subscription_since(stored.as_ref(), started.min(now))
            }
            None => now,
        };
        info!(
            "[ACSP] decision subscription '{case_prefix}' from {since} (cursor {:?})",
            stored
                .as_ref()
                .map(|c| (c.created_at_s, c.event_id.as_str()))
        );
        let filter = Filter::new()
            .kind(Kind::Custom(KIND_ACTION_RESPONSE))
            .since(Timestamp::from(since));
        if let Err(e) = self.client.subscribe(filter, None).await {
            warn!("[ACSP] decision subscribe failed: {e}");
            return;
        }

        let intake = DecisionIntake {
            request_dir: self.request_dir.clone(),
            panel_pubkey: self.keys.public_key(),
            case_prefix,
            cursor,
            authority: live_authority(),
            clock: system_clock(),
        };
        let client = self.client.clone();
        let refetch = move |since: u64| {
            let client = client.clone();
            async move {
                let filter = Filter::new()
                    .kind(Kind::Custom(KIND_ACTION_RESPONSE))
                    .since(Timestamp::from(since));
                match client.fetch_events(filter, LAG_REFETCH_TIMEOUT).await {
                    Ok(events) => events.into_iter().collect::<Vec<Event>>(),
                    Err(e) => {
                        warn!("[ACSP] re-reading decisions since {since} after a lag failed: {e}");
                        Vec::new()
                    }
                }
            }
        };
        pump_decisions(&intake, self.client.notifications(), &sink, since, refetch).await;
    }
}

/// How long a lag recovery waits for the relay to return the re-read window.
pub const LAG_REFETCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

// ---------------------------------------------------------------------------
// Publishing a case-opening request (independent review 4, L1)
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

/// What asking the relay again about an unconfirmed request came to
/// (independent review 6, F1).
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
    /// it holds it (independent review 8, N1). Not a refusal: the relay may
    /// hold it. Counted like `Unreachable`, closing at the bound with a
    /// reason that says so.
    NotResendable(String),
}

/// A re-check of a request this server cannot send again: `held` is the
/// relay's answer to a lookup by id (`None`: it could not be asked).
pub(crate) fn recheck_unsendable(held: Option<bool>, why: String) -> RequestCheck {
    match held {
        Some(true) => RequestCheck::Held,
        Some(false) => RequestCheck::NotResendable(format!("{why}; the relay does not hold it yet")),
        None => RequestCheck::NotResendable(format!("{why}; the relay could not be asked whether it holds it")),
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
    "duplicate:", "pow:", "blocked:", "rate-limited:", "invalid:", "restricted:", "error:",
    "auth-required:", "payment-required:",
];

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

/// Publish one signed request with a bounded retry (review 4, L1):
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
///   relay (independent review 6, F1, the reviewer's residual). The case
///   stays bound, counting against the open-case budget (review 8, N1), and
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
        Err(e) => SendAttempt::Transport(e.to_string()),
        Ok(output) if !output.success.is_empty() => SendAttempt::Stored,
        Ok(output) => classify_relay_message(
            output
                .failed
                .values()
                .next()
                .map(String::as_str)
                .unwrap_or("no relay accepted the event"),
        ),
    }
}

/// Whether the relay holds `event` (asked by id): `None` when it cannot be
/// asked.
async fn relay_holds(client: &Client, event: &Event) -> Option<bool> {
    relay_holds_id(client, event.id).await
}

/// Whether the relay holds the event `id`: `None` when it cannot be asked.
async fn relay_holds_id(client: &Client, id: EventId) -> Option<bool> {
    match client.fetch_events(Filter::new().id(id), RELAY_LOOKUP_TIMEOUT).await {
        Ok(events) => Some(events.into_iter().any(|e| e.id == id)),
        Err(_) => None,
    }
}

/// The class of a `publish_failed` reason, for the lifecycle view:
/// `held_by_another_request` (the forum's case-holding rule: another author
/// opened this case id first; independent review 4, M3), `transient` (a
/// temporary refusal outlasted the retries), `transport` (the relay could not
/// be reached and does not hold the request, or the request was never
/// confirmed and its case closed at the unconfirmed bound; independent
/// review 8: before, a closure at the bound read as `unknown`), `refused`
/// (any other final refusal) or `unknown`. A closure at the bound is
/// classed first: its reason quotes the last relay answer, which may itself
/// name a temporary refusal.
pub fn publish_refusal_class(reason: &str) -> &'static str {
    if reason.contains(crate::actors::case_application::CLOSED_AT_BOUND)
        // The wording 459064b4a wrote for the same closure.
        || (reason.contains("the relay could not be reached to confirm request") && reason.contains("checks"))
    {
        "transport"
    } else if reason.contains("case_held_by_another_request") {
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
/// When the notification channel lags (a burst larger than its buffer), the
/// skipped notifications are gone from the channel. Since 2026-12-21 they are
/// not lost: the window from the cursor of what was processed before the lag
/// (less [`CURSOR_OVERLAP_SECS`]), or from `since` when nothing was processed,
/// is re-read from the relay with `refetch` and run through the same intake.
/// The cursor only ever names a decision that was processed, so after a
/// restart the subscription resumes before anything skipped; de-duplication by
/// event id and the dispatch journal make every re-read harmless.
pub(crate) async fn pump_decisions<F, Fut>(
    intake: &DecisionIntake,
    mut notifications: tokio::sync::broadcast::Receiver<RelayPoolNotification>,
    sink: &tokio::sync::mpsc::UnboundedSender<CaseDecision>,
    since: u64,
    refetch: F,
) where
    F: Fn(u64) -> Fut,
    Fut: std::future::Future<Output = Vec<Event>>,
{
    loop {
        match notifications.recv().await {
            Ok(RelayPoolNotification::Event { event, .. }) => {
                if !intake.deliver(&event, sink).await {
                    return;
                }
            }
            Ok(RelayPoolNotification::Shutdown) => {
                warn!("[ACSP] relay pool shut down; decision subscription ending");
                return;
            }
            Ok(_) => {}
            Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                let from = intake.recovery_since(since).await;
                warn!(
                    "[ACSP] decision stream lagged, skipped {n} notifications; re-reading \
                     decisions since {from}"
                );
                let mut events = refetch(from).await;
                events.sort_by_key(|e| (e.created_at, e.id));
                for event in &events {
                    if !intake.deliver(event, sink).await {
                        return;
                    }
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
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
/// (independent review 3, finding 9: the overlap was 300 s against a 600 s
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
}

/// A clock in epoch seconds, injectable for tests.
type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

fn system_clock() -> Clock {
    Arc::new(crate::handlers::enrichment_proposals_handler::now_s)
}

impl DecisionIntake {
    /// Run `event` through [`Self::accept`] and send an accepted decision to
    /// `sink`. False when the sink has closed (the subscription ends).
    async fn deliver(
        &self,
        event: &Event,
        sink: &tokio::sync::mpsc::UnboundedSender<CaseDecision>,
    ) -> bool {
        if let Some(decision) = self.accept(event).await {
            if sink.send(decision).is_err() {
                info!("[ACSP] decision sink closed; subscription ending");
                return false;
            }
        }
        true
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
    /// not move the cursor.
    async fn accept(&self, event: &Event) -> Option<CaseDecision> {
        use crate::handlers::enrichment_proposals_handler::admit_signed_decision;
        if event.kind != Kind::Custom(KIND_ACTION_RESPONSE) {
            return None;
        }
        let case_id = event.tags.identifier()?.to_string();
        if !case_id.starts_with(&self.case_prefix) {
            return None;
        }
        let Some(repo) = &self.cursor else {
            warn!(
                "[ACSP] refusing decision {} on case {case_id}: no case store, so it cannot be \
                 bound to the request the case was opened with",
                event.id
            );
            return None;
        };
        let forum: nostr_bbs_core::event::NostrEvent = match serde_json::from_str(&event.as_json())
        {
            Ok(e) => e,
            Err(e) => {
                warn!("[ACSP] refusing decision {}: not a forum event: {e}", event.id);
                return None;
            }
        };
        let stored = match repo.get(&case_id).await {
            Ok(s) => s,
            Err(e) => {
                warn!(
                    "[ACSP] decision {} on case {case_id} not processed: case store: {e}",
                    event.id
                );
                return None;
            }
        };
        let authority = self.authority_now();
        if crate::services::signed_decision::supersedes_target(&forum.tags).is_some() {
            self.record_supersession(repo, &case_id, &forum, stored.as_ref(), &authority)
                .await;
            return None;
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
                return None;
            }
        };
        // Recorded here, by the intake that holds the sealed decision, in one
        // transaction with the case's move out of `pending` (independent
        // review 3). The owning actor applies an approval from the store,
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
                Some(CaseDecision(verified))
            }
            Ok((_, false)) => {
                debug!("[ACSP] decision {} already recorded; skipped", verified.event_id);
                self.advance(verified.created_at, &verified.event_id).await;
                None
            }
            Err(e @ (EnrichmentStoreError::CaseNotOpen { .. }
            | EnrichmentStoreError::StaleDecision(_))) => {
                warn!(
                    "[ACSP] decision {} on case {case_id} not recorded: {e}",
                    verified.event_id
                );
                self.advance(verified.created_at, &verified.event_id).await;
                None
            }
            Err(e) => {
                warn!(
                    "[ACSP] decision {} on case {case_id} not recorded (store): {e}; it is read \
                     again after a restart",
                    verified.event_id
                );
                None
            }
        }
    }

    /// Verify a superseding decision the forum relayed and record it against
    /// its case. A supersession whose target decision is not recorded here
    /// yet is parked durably and settled when the target is recorded, before
    /// any claim (independent review 3, finding 2); one that is refused is
    /// kept with its reason. Either way the cursor may pass it.
    async fn record_supersession(
        &self,
        repo: &SqliteEnrichmentRepository,
        case_id: &str,
        event: &nostr_bbs_core::event::NostrEvent,
        stored: Option<&crate::adapters::sqlite_enrichment_repository::EnrichmentProposal>,
        authority: &crate::handlers::enrichment_proposals_handler::DecisionAuthority,
    ) {
        let parked = parked_from(case_id, event);
        match admit_and_record_supersession(repo, case_id, event, stored, authority).await {
            Ok(()) => self.advance(event.created_at, &event.id).await,
            Err(SupersessionFate::AwaitingTarget(why)) => match repo.park_supersession(&parked).await {
                Ok(_) => {
                    info!(
                        "[ACSP] supersession {} on case {case_id} parked until the decision it \
                         names is recorded: {why}",
                        event.id
                    );
                    self.advance(event.created_at, &event.id).await;
                }
                Err(e) => warn!("[ACSP] supersession {} not parked: {e}", event.id),
            },
            Err(SupersessionFate::Refused(why)) => match repo.refuse_supersession(&parked, &why).await {
                Ok(()) => {
                    warn!("[ACSP] refusing supersession {} on case {case_id}: {why}", event.id);
                    self.advance(event.created_at, &event.id).await;
                }
                Err(e) => warn!("[ACSP] supersession refusal {} not kept: {e}", event.id),
            },
            Err(SupersessionFate::Store(e)) => warn!(
                "[ACSP] supersession {} on case {case_id} not processed (store): {e}; it is read \
                 again after a restart",
                event.id
            ),
        }
    }

    /// Move the cursor to the processed event, clamped to this server's
    /// clock: an event dated ahead (within the admitted skew) never carries
    /// the cursor past now (independent review 3, finding 9).
    async fn advance(&self, created_at: u64, event_id: &str) {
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
            activity_urn: crate::uri::execution(&format!("decelev-decide:{}:{}", v.case_id, v.event_id)),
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
            proposal_urn: crate::uri::kg(&v.signer, format!("enrichment-proposal:{}", v.case_id)).ok(),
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
        Err(r) => return Err(SupersessionFate::Refused(format!("{}: {}", r.code, r.error))),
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
        Err(EnrichmentStoreError::SupersessionTarget(why)) => Err(SupersessionFate::AwaitingTarget(why)),
        // A second successor of one decision (review 6, F3): kept as refused,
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
                    .refuse_supersession(&p, &format!("decision_malformed: stored event unreadable: {e}"))
                    .await;
                continue;
            }
        };
        let stored = repo.get(&p.case_id).await.ok().flatten();
        match admit_and_record_supersession(repo, &p.case_id, &event, stored.as_ref(), authority).await {
            Ok(()) => info!(
                "[ACSP] parked supersession {} on case {} settled",
                p.superseding_event_id, p.case_id
            ),
            Err(SupersessionFate::Refused(why)) => {
                warn!("[ACSP] parked supersession {} refused: {why}", p.superseding_event_id);
                let _ = repo.refuse_supersession(&p, &why).await;
            }
            Err(SupersessionFate::AwaitingTarget(_)) => {}
            Err(SupersessionFate::Store(e)) => {
                warn!("[ACSP] parked supersession {} not settled: {e}", p.superseding_event_id)
            }
        }
    }
}

/// The signed kind-31402 journaled under `request_id` in `dir`, or `None`.
fn read_journal(
    dir: &std::path::Path,
    request_id: &str,
) -> Option<nostr_bbs_core::event::NostrEvent> {
    if EventId::from_hex(request_id).is_err() {
        return None;
    }
    let raw = fs::read_to_string(dir.join(format!("{}.json", request_id.to_ascii_lowercase())))
        .ok()?;
    serde_json::from_str(&raw).ok()
}

/// How long a journaled request that no stored case references is kept: the
/// open-case TTL after which an unanswered case is closed.
pub const ORPHAN_REQUEST_TTL: std::time::Duration =
    std::time::Duration::from_secs(14 * 24 * 60 * 60);

/// Prune the request journal by the rule that closes cases (independent
/// review 2, 2026-12-21, finding 1): a request (`<id>.json`) and its dispatch
/// claim (`<id>.dispatched.json`) are removed once the case the request opened
/// is no longer `pending` (decided, applied, superseded, expired: no decision
/// can be admitted on it any more), or, when no stored case references the
/// request (its case row was never written), once it is older than the
/// open-case TTL. A request of a pending case is kept. Until then the journal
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
fn persist_once(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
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
        }
    }

    impl DecisionIntake {
        /// [`DecisionIntake::accept`], for tests.
        pub(crate) async fn accept_for_test(&self, event: &Event) -> Option<CaseDecision> {
            self.accept(event).await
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
}

#[cfg(test)]
mod tests {
    use super::test_support::{intake as make_intake, journal_request};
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

    /// Independent review 2 (2026-12-21), finding 1: the relay path applies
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
            intake.accept(&stale).await.is_none(),
            "a decision citing R1 was admitted for a case bound to R2"
        );
        assert!(f.repo.decision_cursor("vc-elev-").await.unwrap().is_none());
        let current = decide(&approver(), &r2, "approve", 2_200);
        let got = intake.accept(&current).await.expect("the bound decision");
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
            .accept(&decide(&approver(), &r3, "approve", 3_100))
            .await
            .is_none());
        // An unknown case, and a request this server never journaled, are refused.
        let foreign = EventBuilder::new(Kind::Custom(31402), "{}")
            .tags([Tag::identifier("vc-elev-z")])
            .sign_with_keys(&f.panel)
            .unwrap();
        assert!(intake
            .accept(&decide(&approver(), &foreign, "approve", 3_200))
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
            .accept(&decide(&Keys::generate(), &rs, "approve", 1_000))
            .await
            .is_none());
        let rp = f.open("vc-elev-p", 1_000).await;
        assert!(intake
            .accept(&decide(&f.panel, &rp, "approve", 1_000))
            .await
            .is_none());
        let rh = f.open("vc-elev-h", 1_000).await;
        let got = intake
            .accept(&decide(&approver(), &rh, "approve", 1_000))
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
        assert_eq!(reason("vc-elev-s", &stranger, test_roster()), "decision_signer_not_approver");
        let own = decide(&f.panel, &rp, "approve", 1_000);
        assert_eq!(reason("vc-elev-p", &own, with_panel.clone()), "decision_self_approval");
        let panel_on_roster = f.intake_with(with_panel);
        assert!(panel_on_roster.accept(&own).await.is_none());
    }

    /// Independent review 2 (2026-12-21), finding 10: the forum relay accepts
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
            .accept(&decide(&approver(), &early, "approve", NOW - 10))
            .await
            .expect("a decision dated now");
        let ahead = f.open("vc-elev-f", NOW - 40).await;
        assert!(intake
            .accept(&decide(&approver(), &ahead, "approve", NOW + 86_400))
            .await
            .is_none());
        let cursor = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(cursor.created_at_s, NOW - 10, "the cursor moved to the future");
        // At the bound it is still admitted (a skewed clock is tolerated).
        let edge = f.open("vc-elev-g", NOW - 30).await;
        assert!(intake
            .accept(&decide(&approver(), &edge, "approve", NOW + FUTURE_SKEW_SECS))
            .await
            .is_some());
        let beyond = f.open("vc-elev-h", NOW - 20).await;
        assert!(intake
            .accept(&decide(&approver(), &beyond, "approve", NOW + FUTURE_SKEW_SECS + 1))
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
            .accept(&decide(&approver(), &ahead, "approve", NOW + 86_400))
            .await
            .is_some());
    }

    /// Independent review 2 (2026-12-21), finding 3: a superseding decision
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
            .accept(&decide(&approver(), &r, "approve", 1_010))
            .await
            .unwrap();
        record(&f.repo, &approval).await;
        let sup = supersede(&approver(), "vc-elev-s1", approval.correlation_id(), "reject", 1_020);
        assert!(intake.accept(&sup).await.is_none(), "a supersession is never dispatched");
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
        assert!(intake.accept(&sup).await.is_none());
        assert_eq!(f.repo.supersessions(None).await.unwrap().len(), 1);
        assert_eq!(
            f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap().event_id,
            sup.id.to_hex()
        );

        // Already applied (claimed for a pull request): nothing is undone,
        // the case is marked for review.
        let r2 = f.open("vc-elev-s2", 2_000).await;
        let applied = intake
            .accept(&decide(&approver(), &r2, "approve", 2_010))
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
        let sup2 = supersede(&other_admin, "vc-elev-s2", applied.correlation_id(), "reject", 2_020);
        assert!(f.intake_with(roster_with_other).accept(&sup2).await.is_none());
        let s2 = &f.repo.supersessions(Some("vc-elev-s2")).await.unwrap()[0];
        assert_eq!(s2.effect, SupersessionEffect::PendingReview);
        assert!(s2.pending_review());
        assert_eq!(s2.authority, "forum-higher-role");
        assert_eq!(s2.case_status, "applying", "an applied case is not reopened or reversed");

        // Refused: a superseder off the roster; a decision not recorded on
        // the case; a superseder of a decision already superseded.
        let r3 = f.open("vc-elev-s3", 3_000).await;
        let d3 = intake
            .accept(&decide(&approver(), &r3, "approve", 3_010))
            .await
            .unwrap();
        record(&f.repo, &d3).await;
        let off = supersede(&Keys::generate(), "vc-elev-s3", d3.correlation_id(), "reject", 3_020);
        assert!(intake.accept(&off).await.is_none());
        let elsewhere = supersede(&approver(), "vc-elev-s3", approval.correlation_id(), "reject", 3_030);
        assert!(intake.accept(&elsewhere).await.is_none());
        // A second supersession of the same decision (a sibling of `sup`) is
        // refused and kept with its reason: one successor per decision, the
        // first received (independent review 6, F3; before, it was recorded
        // and the earliest-signed sibling was followed).
        let twice = supersede(&approver(), "vc-elev-s1", approval.correlation_id(), "amend", 1_030);
        assert!(intake.accept(&twice).await.is_none());
        assert_eq!(f.repo.supersessions(None).await.unwrap().len(), 2);
        // The refused ones are kept with their reasons, not only logged; the
        // one naming a decision of another case waits for a target that is
        // not on this case.
        let inbox = f.repo.supersession_inbox(None).await.unwrap();
        assert_eq!(inbox.len(), 3, "{inbox:?}");
        let second = inbox.iter().find(|p| p.superseding_event_id == twice.id.to_hex()).unwrap();
        assert_eq!(second.state, "refused");
        assert!(second.reason.as_deref().unwrap().starts_with("second_successor:"), "{second:?}");
        let view = crate::handlers::enrichment_proposals_handler::lifecycle_status_body(&f.repo).await.unwrap();
        assert!(
            view["supersessions_refused"].as_array().unwrap().iter().any(|r| r["superseding_event_id"] == twice.id.to_hex()),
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
        assert!(f.intake().accept(&earlier).await.is_some());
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
        let got = restarted.accept(&during).await.expect("processed");
        assert_eq!(got.correlation_id(), during.id.to_hex());
        assert_eq!(
            f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap().created_at_s,
            3_000
        );

        // The relay re-sends the old one (inside the overlap): not re-applied,
        // and the cursor does not move back.
        assert!(restarted.accept(&earlier).await.is_none());
        assert_eq!(
            f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap().created_at_s,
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
        assert!(restarted.accept(&via_route).await.is_none());
    }

    /// Finding 6 (first review): a lagged notification stream. The channel
    /// holds two notifications; five decisions arrive before the intake reads,
    /// so three are skipped by the channel; the window from the processed
    /// cursor is re-read and every decision is delivered exactly once.
    #[tokio::test]
    async fn a_lagged_stream_re_reads_the_skipped_decisions() {
        let f = Fixture::new().await;
        let intake = f.intake();
        let r0 = f.open("vc-elev-l0", 9_000).await;
        assert!(intake
            .accept(&decide(&approver(), &r0, "approve", 9_000))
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
            async move { found }
        };
        let (sink, mut out) = tokio::sync::mpsc::unbounded_channel();
        pump_decisions(&intake, rx, &sink, 8_000, refetch).await;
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

    /// Finding 6 (first review): the roster is read for each decision.
    #[tokio::test]
    async fn a_roster_change_mid_subscription_applies_to_the_next_decision() {
        let f = Fixture::new().await;
        let newcomer = Keys::generate();
        let live = Arc::new(std::sync::Mutex::new(test_roster()));
        let source = live.clone();
        let mut intake = f.intake();
        intake.authority = Arc::new(move || {
            (source.lock().unwrap().clone(), AgentOnlyPolicy::refused())
        });
        let r1 = f.open("vc-elev-r1", 1_000).await;
        assert!(intake
            .accept(&decide(&newcomer, &r1, "approve", 1_000))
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
            .accept(&decide(&newcomer, &r2, "approve", 1_001))
            .await
            .is_some());
        *live.lock().unwrap() = test_roster();
        let r3 = f.open("vc-elev-r3", 1_002).await;
        assert!(intake
            .accept(&decide(&newcomer, &r3, "approve", 1_002))
            .await
            .is_none());
        let r4 = f.open("vc-elev-r4", 1_003).await;
        assert!(intake
            .accept(&decide(&approver(), &r4, "approve", 1_003))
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
        assert!(f.intake_with(roster.clone()).accept(&decision).await.is_none());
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
        let got = allowed.accept(&decision).await.expect("allowed in development");
        assert_eq!(got.verified().approver_label.as_str(), "custodial");
        assert!(got.verified().no_human_signer);
        assert_eq!(got.verified().request_signer, f.panel.public_key().to_hex());
    }

    /// Finding 1: the request journal is pruned by the rule that closes
    /// cases. A request of a pending case is kept; one of a closed case goes
    /// with its dispatch claim; one no case references is kept until the
    /// open-case TTL has passed.
    #[tokio::test]
    async fn the_request_journal_is_pruned_when_its_case_closes() {
        let f = Fixture::new().await;
        let open = f.open("vc-elev-open", 1_000).await;
        let closed = f.open("vc-elev-closed", 1_000).await;
        let d = f
            .intake()
            .accept(&decide(&approver(), &closed, "reject", 1_010))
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
        assert!(file(&open, "").exists(), "a pending case's request was pruned");
        assert!(!file(&closed, "").exists() && !file(&closed, ".dispatched").exists());
        assert!(file(&orphan, "").exists(), "an orphan was pruned before the TTL");
        let later = now + ORPHAN_REQUEST_TTL + std::time::Duration::from_secs(1);
        assert_eq!(prune_request_journal(&f.journal, &bindings, later), 1);
        assert!(!file(&orphan, "").exists());
        assert!(file(&open, "").exists());
        // A decision on the closed case is refused as closed, not as missing.
        let again = decide(&approver(), &closed, "approve", 1_020);
        assert!(f.intake().accept(&again).await.is_none());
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
            .accept(&decide(&approver(), &r, "approve", 1_000))
            .await
            .is_none());
        let wrong_kind = EventBuilder::new(Kind::Custom(31401), "{}")
            .tags([Tag::identifier("vc-elev-1")])
            .sign_with_keys(&approver())
            .unwrap();
        assert!(intake.accept(&wrong_kind).await.is_none());
    }

    // -----------------------------------------------------------------
    // Independent review 3 (2026-12-21): the intake records, the store drives
    // -----------------------------------------------------------------

    /// The draft an elevation case body holds, for the application path.
    fn content_of(p: &EnrichmentProposal) -> Option<String> {
        p.proposal_json.get("content").and_then(|v| v.as_str()).map(str::to_string)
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
            assert!(self.repo.stamp_request(case_id, &request.id.to_hex()).await.unwrap());
            request
        }

        async fn claim(&self, intake: &DecisionIntake, case_id: &str) -> crate::actors::case_application::Claimed {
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

    /// Review 3, finding 4: a decision the relay delivers before any actor
    /// has rebuilt a working set (the boot window) is recorded by the intake
    /// itself, and the application found in the store applies it. Before,
    /// the actor's working-set miss returned silently after the intake had
    /// claimed it, and the case sat pending until it expired.
    #[tokio::test]
    async fn r3_finding4_a_decision_delivered_before_any_working_set_is_recorded_and_applied() {
        let f = Fixture::new().await;
        let r = f.open_with_draft("vc-elev-boot", 1_000, "# boot draft").await;
        let intake = f.intake();
        let got = intake.accept(&decide(&approver(), &r, "approve", 1_010)).await;
        assert!(got.is_some(), "the decision was not admitted");
        assert_eq!(f.repo.get("vc-elev-boot").await.unwrap().unwrap().status, "approved");
        match f.claim(&intake, "vc-elev-boot").await {
            crate::actors::case_application::Claimed::Ready { decision, .. } => {
                assert_eq!(decision.request_event_id, r.id.to_hex());
            }
            other => panic!("the approval is not applicable: {other:?}"),
        }
        assert_eq!(f.repo.get("vc-elev-boot").await.unwrap().unwrap().status, "applying");
    }

    /// Review 3, finding 3: a signed approval through the decide routes (or
    /// the headset) is recorded there; the same event relayed back is a
    /// replay; and the owning actor still applies it from the store. The
    /// approval bell rings for it. Before, the relay copy was skipped, the
    /// actor never saw the case, and `approved` blocked re-proposal for
    /// ever.
    #[tokio::test]
    async fn r3_finding3_a_decide_route_approval_is_applied_by_the_owning_actor() {
        use crate::handlers::enrichment_proposals_handler::admit_signed_decision;
        let f = Fixture::new().await;
        let r = f.open_with_draft("vc-elev-route", 1_000, "# route draft").await;
        let intake = f.intake();
        let mut bell = crate::adapters::sqlite_enrichment_repository::approvals();
        bell.borrow_and_update();
        let decision = decide(&approver(), &r, "approve", 1_010);
        let forum: nostr_bbs_core::event::NostrEvent = serde_json::from_str(&decision.as_json()).unwrap();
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
            .record_signed_decision(&v, DecisionProvenance { activity_urn: "urn:visionclaw:execution:r".into(), ..Default::default() })
            .await
            .unwrap();
        assert!(bell.has_changed().unwrap(), "no wake-up for the owning actor");
        // The relay delivers the same event: a replay, nothing dispatched.
        assert!(intake.accept(&decision).await.is_none());
        assert!(matches!(
            f.claim(&intake, "vc-elev-route").await,
            crate::actors::case_application::Claimed::Ready { .. }
        ));
    }

    /// Review 3, finding 2: a superseding reject that reaches the intake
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
        let s = supersede(&approver(), "vc-elev-early", &d.id.to_hex(), "reject", 1_020);
        assert!(intake.accept(&s).await.is_none());
        let inbox = f.repo.supersession_inbox(None).await.unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].state, "awaiting-target");
        assert_eq!(f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap().event_id, s.id.to_hex());
        assert!(intake.accept(&d).await.is_some());
        assert_eq!(f.repo.get("vc-elev-early").await.unwrap().unwrap().status, "superseded");
        assert!(f.repo.supersession_inbox(None).await.unwrap().is_empty());
        assert!(matches!(
            f.claim(&intake, "vc-elev-early").await,
            crate::actors::case_application::Claimed::NotClaimable
        ));

        // The same race through the decide route: the decision is recorded
        // directly while the supersession is parked; the claim waits for the
        // settlement and the settlement stops it.
        let r2 = f.open_with_draft("vc-elev-early2", 2_000, "# early 2").await;
        let d2 = decide(&approver(), &r2, "approve", 2_010);
        let s2 = supersede(&approver(), "vc-elev-early2", &d2.id.to_hex(), "reject", 2_020);
        assert!(intake.accept(&s2).await.is_none());
        let forum: nostr_bbs_core::event::NostrEvent = serde_json::from_str(&d2.as_json()).unwrap();
        let stored = f.repo.get("vc-elev-early2").await.unwrap();
        let v = crate::handlers::enrichment_proposals_handler::admit_signed_decision(
            "vc-elev-early2", &forum, None, stored.as_ref(), |id| read_journal(&f.journal, id), &intake.authority_now(),
        )
        .unwrap();
        f.repo.record_signed_decision(&v, DecisionProvenance { activity_urn: "urn:visionclaw:execution:e2".into(), ..Default::default() }).await.unwrap();
        assert!(!f.repo.claim_application("vc-elev-early2").await.unwrap(), "claimed past the parked supersession");
        settle_parked_supersessions(&f.repo, &intake.authority_now()).await;
        assert_eq!(f.repo.get("vc-elev-early2").await.unwrap().unwrap().status, "superseded");
    }

    /// Review 3, finding 9: the overlap covers the future-skew bound, and an
    /// admitted decision dated ahead never carries the cursor past now.
    #[tokio::test]
    async fn r3_finding9_the_cursor_never_runs_ahead_of_the_clock() {
        assert!(CURSOR_OVERLAP_SECS >= crate::services::signed_decision::FUTURE_SKEW_SECS);
        let f = Fixture::new().await;
        let r = f.open("vc-elev-fast", NOW - 100).await;
        let intake = f.intake();
        // Signed by a roster key whose clock runs 500 s fast: admitted.
        assert!(intake.accept(&decide(&approver(), &r, "approve", NOW + 500)).await.is_some());
        let c = f.repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(c.created_at_s, NOW, "the cursor ran ahead of the clock");
        // After a restart, a decision signed up to the skew before now is re-read.
        assert!(subscription_since(Some(&c), NOW + 10) <= NOW - crate::services::signed_decision::FUTURE_SKEW_SECS);
    }

    // -----------------------------------------------------------------
    // Independent review 4 (2026-12-21): the reviewer's own sequences
    // -----------------------------------------------------------------

    /// Run the publish policy against scripted relay answers; returns the
    /// outcome and how many sends and lookups it made.
    async fn publish_script(
        sends: Vec<SendAttempt>,
        lookups: Vec<Option<bool>>,
    ) -> (Result<PublishOutcome, String>, usize, usize) {
        let sends = std::sync::Mutex::new(sends.into_iter());
        let lookups = std::sync::Mutex::new(lookups.into_iter());
        let (ns, nl) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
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
                let next = lookups.lock().unwrap().next().expect("an unexpected lookup");
                async move { next }
            },
        )
        .await;
        (out, ns.into_inner(), nl.into_inner())
    }

    /// Review 4, L1: the relay's refusals are classified. A final refusal
    /// (the case held by another request) closes at once; a temporary one
    /// is retried a bounded number of times; a transport failure asks the
    /// relay for the request id before deciding, and never closes a case
    /// the forum may hold. Before, every `Err` closed the case.
    #[tokio::test]
    async fn r4_l1_a_relay_refusal_is_classified_retried_and_never_closes_a_case_the_forum_may_hold() {
        use SendAttempt::*;
        assert_eq!(classify_relay_message("blocked: case_held_by_another_request"), Refused("blocked: case_held_by_another_request".into()));
        assert_eq!(classify_relay_message("duplicate: already have this event"), Stored);
        assert_eq!(classify_relay_message("timeout"), Transport("timeout".into()));
        assert!(is_transient_refusal("error: relay schema incomplete (broker_cases); retry later"));
        assert!(!is_transient_refusal("blocked: case_held_by_another_request"));
        // Final: one send, no lookup.
        let (out, n, l) = publish_script(vec![Refused("blocked: case_held_by_another_request".into())], vec![]).await;
        assert_eq!((n, l), (1, 0));
        let reason = out.unwrap_err();
        assert_eq!(publish_refusal_class(&format!("the signed request was not taken: {reason}")), "held_by_another_request");
        // Temporary, then stored.
        let (out, n, _) = publish_script(vec![Refused("error: could not look up the request's case; retry".into()), Stored], vec![]).await;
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
        // (review 6, F1: the send may still be in flight; the next cycles
        // ask again).
        let t = || Transport("timeout".into());
        let (out, _, l) = publish_script(vec![t(), t(), t()], vec![Some(false), Some(false), Some(false)]).await;
        assert_eq!(l, 3);
        assert!(matches!(out, Ok(PublishOutcome::Unconfirmed(_))), "{out:?}");
        // The last attempt can neither send nor ask: the case stays open.
        let (out, _, _) = publish_script(vec![t(), t(), t()], vec![Some(false), Some(false), None]).await;
        assert!(matches!(out, Ok(PublishOutcome::Unconfirmed(_))), "{out:?}");
    }

    /// Review 6, F1: after a transport failure, a "not held" answer is not
    /// final: the send may still be in flight at the relay. When the last
    /// attempt ends that way the request is unconfirmed (re-checked on the
    /// next cycles), not closed, so a late store at the relay is found by
    /// the re-check instead of leaving the forum with a case VisionClaw
    /// closed. A definite refusal still closes at once.
    /// Review 8, item 5: a case closed at the unconfirmed bound reads as a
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
        let (out, n, l) = publish_script(vec![t(), t(), t()], vec![Some(false), Some(false), Some(false)]).await;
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

    /// Review 6, F1: one re-check of an unconfirmed request. Held is held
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
        assert_eq!(check(Some(false), Some(Stored)).await, (RequestCheck::Held, true));
        assert_eq!(
            check(Some(false), Some(classify_relay_message("duplicate: already have this event"))).await,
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
        assert!(matches!(check(Some(false), Some(Transport("timeout".into()))).await, (RequestCheck::Unreachable(_), true)));
        assert!(matches!(check(None, None).await, (RequestCheck::Unreachable(_), false)));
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

    /// Review 4, H1, path 1, step by step as the reviewer replayed it: a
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
        assert!(intake.accept(&d).await.is_some());
        // 1. claimed; 2. the application fails.
        let claim = |repo: Arc<SqliteEnrichmentRepository>| {
            let journal = f.journal.clone();
            let authority = intake.authority_now();
            async move {
                claim_for_application(&repo, "vc-elev-h1", &authority, |id| read_journal(&journal, id), content_of).await
            }
        };
        assert!(matches!(claim(f.repo.clone()).await, Claimed::Ready { .. }));
        fail(&f.repo, "vc-elev-h1", "no GitHub token (PRIVATE_REPO_GITHUB_PAT)").await;
        assert_eq!(status_of(&f, "vc-elev-h1").await, "failed");
        // 3. the forum relays a superseding reject from a higher role.
        let s = supersede(&higher_role(), "vc-elev-h1", &d.id.to_hex(), "reject", 1_020);
        assert!(intake.accept(&s).await.is_none());
        assert_eq!(f.repo.supersessions(Some("vc-elev-h1")).await.unwrap().len(), 1, "the supersession was not recorded");
        // 5. an admin presses Retry: refused, and nothing is claimed.
        let (code, body) = retry_application_body(&f.repo, "vc-elev-h1", "admin").await;
        assert_eq!(code, actix_web::http::StatusCode::CONFLICT, "the retry was accepted: {body}");
        assert!(matches!(claim(f.repo.clone()).await, Claimed::NotClaimable), "claimed after the retry");
        assert_ne!(status_of(&f, "vc-elev-h1").await, "applying");
        // The supersession took the failed case out (`failed → superseded`),
        // so the route says the case is no longer a failed application; and
        // a failed case whose approval is no longer in force is refused as
        // `approval_superseded` (the store-level check, same statement).
        assert_eq!(status_of(&f, "vc-elev-h1").await, "superseded");
        assert_eq!(body["code"], "case_not_failed");
        let f_in = f.repo.outcome_in_force("vc-elev-h1").await.unwrap().unwrap();
        assert_eq!((f_in.outcome.as_str(), f_in.depth), ("reject", 1));
        let t = f.repo.transitions_for("vc-elev-h1").await.unwrap().pop().unwrap();
        assert_eq!((t.from_status.as_deref(), t.to_status.as_str(), t.cause.as_str()), (Some("failed"), "superseded", "supersession"));
    }

    /// Review 4, H1, path 2: a signed approval through the decide route is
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
        let v = admit_signed_decision("vc-elev-h1b", &forum, None, stored.as_ref(), |id| read_journal(&f.journal, id), &intake.authority_now())
            .unwrap();
        let activity = "urn:visionclaw:execution:h1b";
        f.repo
            .record_signed_decision(&v, DecisionProvenance { activity_urn: activity.into(), ..Default::default() })
            .await
            .unwrap();
        f.repo.mark_writeback_committed("vc-elev-h1b", activity, 1).await.unwrap();
        assert_eq!(status_of(&f, "vc-elev-h1b").await, "approved");
        // The forum relays a superseding reject before any claim.
        let s = supersede(&higher_role(), "vc-elev-h1b", &d.id.to_hex(), "reject", 1_020);
        assert!(intake.accept(&s).await.is_none());
        assert!(
            matches!(f.claim(&intake, "vc-elev-h1b").await, crate::actors::case_application::Claimed::NotClaimable),
            "an overturned approval was claimed for application"
        );
        assert_eq!(status_of(&f, "vc-elev-h1b").await, "superseded");
    }

    /// Review 4, M1, the catch-up scenario: a decision signed while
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
        assert!(intake.accept(&decide(&approver(), &r, "approve", 1_010)).await.is_some());
        assert!(matches!(f.claim(&intake, "vc-elev-m1").await, Claimed::Ready { .. }));
        // Boot reconciliation runs next.
        assert_eq!(fail_interrupted(&f.repo, "vc-elev-").await.unwrap(), 0, "a live application was failed as interrupted");
        assert_eq!(status_of(&f, "vc-elev-m1").await, "applying");
        assert!(f.repo.mark_elevating("vc-elev-m1", "https://github.com/o/r/pull/7").await.unwrap(), "the opened pull request was not recorded");
    }
}

