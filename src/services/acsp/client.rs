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

use super::events::{ActionResponse, UnsignedAcspEvent, KIND_ACTION_RESPONSE};
use crate::adapters::sqlite_enrichment_repository::{DecisionCursor, SqliteEnrichmentRepository};

/// A human decision delivered for a previously opened broker case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CaseDecision {
    /// The case id (the 31402 d-tag this response answers).
    pub case_id: String,
    /// `approve` / `reject` / `amend` / `delegate`.
    pub action: String,
    pub reasoning: String,
    /// Pubkey of the responding admin (relay enforces admin-only 31403).
    pub responder_pubkey: String,
    /// ADR-2006 — the id of the **signed** 31403 event this decision came from.
    ///
    /// Without it a decision could only be correlated by re-deriving an
    /// identifier from `(case_id, action, responder_pubkey)`, which is not
    /// unique: a replayed or re-sent response, or an admin who answers the same
    /// case twice the same way, collides with the first. The signed event id is
    /// the one identifier the relay guarantees is unique per decision, so it is
    /// what the provenance record correlates on and what duplicate suppression
    /// keys off.
    pub event_id: String,
    /// The 31403 event's `created_at`, in seconds since the Unix epoch.
    ///
    /// Retained separately from the local receipt time so subscription lag —
    /// the gap between when the human decided and when this process saw it —
    /// is measurable after the fact rather than only loggable at the moment.
    pub created_at: u64,
    /// The responder's label on the approver roster, `human` or `custodial`
    /// (an agent-held backup key); `None` when the roster does not list it
    /// (the forum relay's admin rule admitted it).
    pub approver_label: Option<String>,
    /// True when no human signed anywhere: a custodial responder answered a
    /// request this service's agent key signed, admitted because agent-only
    /// sign-off is allowed.
    pub no_human_signer: bool,
    /// The key that signed the request (kind 31402) the decision answers.
    pub request_signer: Option<String>,
}

impl CaseDecision {
    /// A stable, per-decision correlation key: the signed event id.
    ///
    /// This is what makes duplicate detection exact. Two deliveries of the same
    /// signed decision share it; two genuinely distinct decisions never do,
    /// even when case, action and responder all match.
    pub fn correlation_id(&self) -> &str {
        &self.event_id
    }

    /// Seconds between the decision being signed and `observed_at` (also
    /// epoch seconds). Saturates at zero for an event dated in the future,
    /// which a relay with a skewed clock can produce.
    pub fn lag_seconds(&self, observed_at: u64) -> u64 {
        observed_at.saturating_sub(self.created_at)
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
    /// acknowledgement from the pool.
    pub async fn publish(&self, ev: &UnsignedAcspEvent) -> Result<String, String> {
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
        Ok(output.id().to_hex())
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
        if EventId::from_hex(request_id).is_err() {
            return None;
        }
        let raw = fs::read_to_string(self.request_dir.join(format!("{request_id}.json"))).ok()?;
        serde_json::from_str(&raw).ok()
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
    /// by id. Without one it starts at "now" and says so.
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
        let since = subscription_since(stored.as_ref(), now);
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
pub const CURSOR_OVERLAP_SECS: u64 = 300;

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
}

/// Run a relay decision and the request it answers through the same check the
/// decide route uses ([`crate::services::signed_decision::verify_signed_decision`]):
/// strict signatures, both events naming the case, exactly one request
/// reference, no self-approval, a signer on the approver roster, and the
/// forum's rationale rule at the request's tier. Until 2026-12-20 the relay
/// path checked only the signatures and the binding, so any key answering one
/// of this service's requests could open an ontology pull request; the roster
/// applied only on the decide route (register VC-DECIDER-PUBKEY-ELEVATION-ONLY).
fn verify_relay_decision(
    case_id: &str,
    decision: &Event,
    request: &Event,
    roster: &crate::services::signed_decision::ApproverRoster,
) -> Result<crate::services::signed_decision::VerifiedDecision, String> {
    use crate::services::signed_decision::{parse_event, verify_signed_decision};
    let as_forum = |e: &Event, what: &str| {
        serde_json::from_str::<serde_json::Value>(&e.as_json())
            .map_err(|err| format!("{what}: {err}"))
            .and_then(|v| parse_event(&v, what).map_err(|r| r.to_string()))
    };
    let decision = as_forum(decision, "decision")?;
    let request = as_forum(request, "request")?;
    verify_signed_decision(case_id, &decision, &request, roster).map_err(|r| r.to_string())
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

    async fn accept(&self, event: &Event) -> Option<CaseDecision> {
        let (roster, policy) = (self.authority)();
        let decision = decision_from_event(event, &self.case_prefix)?;
        let request_id = request_reference(event)?;
        let request = fs::read_to_string(self.request_dir.join(format!("{request_id}.json")))
            .ok()
            .and_then(|raw| Event::from_json(raw).ok())?;
        if request.pubkey != self.panel_pubkey || !response_matches_request(event, &request) {
            warn!("[ACSP] refusing unbound decision {}", event.id);
            return None;
        }
        // The decide route's check, so the decider's key is verified against
        // the roster before the decision can reach elevation (and with an
        // approval, an ontology pull request). Refused, the case stays open.
        if let Err(why) = verify_relay_decision(&decision.case_id, event, &request, &roster) {
            warn!(
                "[ACSP] refusing decision {} on case {}: {why}; the case stays open",
                event.id, decision.case_id
            );
            return None;
        }
        // Owner rulings 2026-12-20: label the responder from the roster, and
        // refuse a custodial (agent-held) key answering this agent-signed
        // request unless agent-only sign-off is allowed.
        let Some(decision) = label_relay_decision(
            decision,
            &request.pubkey.to_hex(),
            &roster,
            &policy,
        ) else {
            warn!(
                "[ACSP] refusing decision {} on case {}: a custodial key may not approve \
                 this service's own proposal while agent-only sign-off is off; the case \
                 stays open for a human",
                event.id,
                event.tags.identifier().unwrap_or_default()
            );
            return None;
        };
        // Already recorded (a re-read inside the overlap, or a decision that
        // also arrived through the decide route): never re-applied.
        if let Some(repo) = &self.cursor {
            if repo
                .decision_event_recorded(&decision.event_id)
                .await
                .unwrap_or(false)
            {
                debug!(
                    "[ACSP] decision {} already recorded; skipped",
                    decision.event_id
                );
                self.advance(&decision).await;
                return None;
            }
        }
        // Claim once before dispatch. A crash after this point requires
        // reconciliation; an uncertain mutation must never be replayed.
        if persist_once(
            &self
                .request_dir
                .join(format!("{request_id}.dispatched.json")),
            event.as_json().as_bytes(),
        )
        .is_err()
        {
            warn!("[ACSP] decision already dispatched or journal unavailable: {request_id}");
            self.advance(&decision).await;
            return None;
        }
        self.advance(&decision).await;
        Some(decision)
    }

    async fn advance(&self, decision: &CaseDecision) {
        if let Some(repo) = &self.cursor {
            if let Err(e) = repo
                .advance_decision_cursor(&self.case_prefix, decision.created_at, &decision.event_id)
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

fn request_reference(event: &Event) -> Option<String> {
    let mut ids = std::collections::BTreeSet::new();
    for tag in event.tags.iter() {
        let parts = tag.as_slice();
        if parts.first().map(String::as_str) == Some("e")
            && (parts.len() < 4 || parts[3].is_empty() || parts[3] == "request")
        {
            let id = parts.get(1)?;
            EventId::from_hex(id).ok()?;
            ids.insert(id.clone());
        }
    }
    if ids.len() == 1 {
        ids.into_iter().next()
    } else {
        None
    }
}

fn response_matches_request(response: &Event, request: &Event) -> bool {
    response.verify().is_ok()
        && request.verify().is_ok()
        && request.kind == Kind::Custom(super::events::KIND_ACTION_REQUEST)
        && response.kind == Kind::Custom(KIND_ACTION_RESPONSE)
        && request_reference(response).as_deref() == Some(request.id.to_hex().as_str())
        && response.tags.identifier().is_some()
        && response.tags.identifier() == request.tags.identifier()
}

/// Convert a kind-31403 event into a [`CaseDecision`] when its d-tag falls in
/// our case namespace.
pub fn decision_from_event(event: &Event, case_prefix: &str) -> Option<CaseDecision> {
    if event.kind != Kind::Custom(KIND_ACTION_RESPONSE) || event.verify().is_err() {
        return None;
    }
    let case_id = event
        .tags
        .iter()
        .find(|t| t.kind() == TagKind::SingleLetter(SingleLetterTag::lowercase(Alphabet::D)))
        .and_then(|t| t.content())?
        .to_string();
    if !case_id.starts_with(case_prefix) {
        return None;
    }
    let content: ActionResponse = serde_json::from_str(&event.content).ok()?;
    Some(CaseDecision {
        case_id,
        action: content.action,
        reasoning: content.reasoning,
        responder_pubkey: event.pubkey.to_hex(),
        // ADR-2006: preserve the signed event's identity and timestamp so the
        // decision can be correlated back to the request that produced it.
        event_id: event.id.to_hex(),
        created_at: event.created_at.as_u64(),
        approver_label: None,
        no_human_signer: false,
        request_signer: None,
    })
}

/// Label a relay decision from the roster and apply the custodial guard: the
/// request was signed by this service's panel key (an agent key), so a
/// custodial responder is an agent approving an agent's proposal. `None` when
/// that is refused by policy; the case then stays open for a human.
pub fn label_relay_decision(
    mut decision: CaseDecision,
    request_signer: &str,
    roster: &crate::services::signed_decision::ApproverRoster,
    policy: &crate::services::signed_decision::AgentOnlyPolicy,
) -> Option<CaseDecision> {
    use crate::services::signed_decision::ApproverLabel;
    let label = roster.label_of(&decision.responder_pubkey);
    decision.approver_label = label.map(|l| l.as_str().to_string());
    decision.request_signer = Some(request_signer.to_ascii_lowercase());
    if label == Some(ApproverLabel::Custodial) {
        if !policy.allowed {
            return None;
        }
        decision.no_human_signer = true;
    }
    Some(decision)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_response(case_id: &str, action: &str) -> Event {
        let keys = Keys::generate();
        EventBuilder::new(
            Kind::Custom(KIND_ACTION_RESPONSE),
            serde_json::json!({"action": action, "reasoning": "Checked the axioms against the corpus; the draft holds."})
                .to_string(),
        )
        .tags([Tag::identifier(case_id)])
        .sign_with_keys(&keys)
        .unwrap()
    }

    #[test]
    fn exact_signed_request_binding_rejects_mismatch_ambiguity_and_tampering() {
        let keys = Keys::generate();
        let request = EventBuilder::new(
            Kind::Custom(31402),
            r#"{"fields":{"operation":{"draft":"exact bytes"}}}"#,
        )
        .tags([Tag::identifier("vc-elev-42")])
        .sign_with_keys(&keys)
        .unwrap();
        let response = |id: EventId, case: &str, extra: bool| {
            let mut tags = vec![Tag::identifier(case), Tag::event(id)];
            if extra {
                tags.push(Tag::event(EventId::all_zeros()));
            }
            EventBuilder::new(
                Kind::Custom(31403),
                r#"{"action":"approve","reasoning":"ok"}"#,
            )
            .tags(tags)
            .sign_with_keys(&keys)
            .unwrap()
        };
        assert!(response_matches_request(
            &response(request.id, "vc-elev-42", false),
            &request
        ));
        assert!(!response_matches_request(
            &response(EventId::all_zeros(), "vc-elev-42", false),
            &request
        ));
        assert!(!response_matches_request(
            &response(request.id, "vc-elev-other", false),
            &request
        ));
        assert!(!response_matches_request(
            &response(request.id, "vc-elev-42", true),
            &request
        ));
        assert!(!response_matches_request(
            &signed_response("vc-elev-42", "approve"),
            &request
        ));
        let mut tampered = request.clone();
        tampered.content = "changed operation".into();
        assert!(!response_matches_request(
            &response(request.id, "vc-elev-42", false),
            &tampered
        ));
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

    /// A request this server signed (journaled as `publish` does) and a
    /// human's decision on it dated `created_at`.
    fn journaled_pair(
        dir: &std::path::Path,
        panel: &Keys,
        case_id: &str,
        created_at: u64,
    ) -> Event {
        journaled_pair_by(dir, panel, &approver(), case_id, created_at)
    }

    /// The one human approver the intake tests' roster lists.
    fn approver() -> Keys {
        Keys::parse("7f3b6c1a2d4e5f60718293a4b5c6d7e8f90112233445566778899aabbccddeef").unwrap()
    }

    /// An authority source that always returns `roster` with agent-only
    /// sign-off refused.
    fn fixed_authority(roster: crate::services::signed_decision::ApproverRoster) -> AuthoritySource {
        Arc::new(move || {
            (
                roster.clone(),
                crate::services::signed_decision::AgentOnlyPolicy {
                    allowed: false,
                    production: false,
                    overridden: false,
                },
            )
        })
    }

    fn test_roster() -> crate::services::signed_decision::ApproverRoster {
        crate::services::signed_decision::ApproverRoster::parse(&approver().public_key().to_hex())
            .unwrap()
    }

    fn journaled_pair_by(
        dir: &std::path::Path,
        panel: &Keys,
        decider: &Keys,
        case_id: &str,
        created_at: u64,
    ) -> Event {
        let request = EventBuilder::new(
            Kind::Custom(31402),
            format!(
                r#"{{"fields":{{"term":"Golden example","case":"{case_id}"}},"reasoning":"three notes agree","context_url":null}}"#
            ),
        )
        .tags([Tag::identifier(case_id)])
        // The request is published no later than the decision answering it
        // (a decision dated before its request is refused as stale).
        .custom_created_at(Timestamp::from(created_at))
        .sign_with_keys(panel)
        .unwrap();
        persist_once(
            &dir.join(format!("{}.json", request.id)),
            request.as_json().as_bytes(),
        )
        .unwrap();
        EventBuilder::new(
            Kind::Custom(KIND_ACTION_RESPONSE),
            r#"{"action":"approve","reasoning":"Checked against the cited source."}"#,
        )
        .tags([Tag::identifier(case_id), Tag::event(request.id)])
        .custom_created_at(Timestamp::from(created_at))
        .sign_with_keys(decider)
        .unwrap()
    }

    /// VC-DECIDER-PUBKEY-ELEVATION-ONLY: a relay decision bound to one of
    /// this service's requests but signed by a key off the approver roster is
    /// not dispatched (it would have opened an ontology pull request); the
    /// same decision by a roster key is. Self-approval by the panel key is
    /// refused too.
    #[tokio::test]
    async fn a_relay_decision_needs_a_roster_signer_like_the_decide_route() {
        let dir = tempfile::tempdir().unwrap();
        let journal = dir.path().join("acsp-requests");
        fs::create_dir_all(&journal).unwrap();
        let panel = Keys::generate();
        let intake = DecisionIntake {
            request_dir: journal.clone(),
            panel_pubkey: panel.public_key(),
            case_prefix: "vc-elev-".into(),
            cursor: None,
            authority: fixed_authority(test_roster()),
        };
        let stranger = journaled_pair_by(&journal, &panel, &Keys::generate(), "vc-elev-s", 1_000);
        assert!(intake.accept(&stranger).await.is_none(), "an off-roster key decided");
        let own = journaled_pair_by(&journal, &panel, &panel, "vc-elev-p", 1_000);
        assert!(intake.accept(&own).await.is_none(), "the proposer approved itself");
        let human = journaled_pair_by(&journal, &panel, &approver(), "vc-elev-h", 1_000);
        let got = intake.accept(&human).await.expect("a roster human's decision");
        assert_eq!(got.responder_pubkey, approver().public_key().to_hex());
        assert_eq!(got.approver_label.as_deref(), Some("human"));

        // Each refusal is for the reason the test names, not another one.
        let request_of = |decision: &Event| -> Event {
            let id = request_reference(decision).unwrap();
            Event::from_json(fs::read_to_string(journal.join(format!("{id}.json"))).unwrap())
                .unwrap()
        };
        let why = verify_relay_decision("vc-elev-s", &stranger, &request_of(&stranger), &test_roster())
            .unwrap_err();
        assert!(why.starts_with("decision_signer_not_approver"), "{why}");
        // Self-approval is refused even when the panel key IS on the roster
        // (before 2026-12-21 the case above passed only because the panel key
        // was off the roster, so it did not test self-approval at all).
        let with_panel = crate::services::signed_decision::ApproverRoster::parse(&format!(
            "{},{}",
            approver().public_key().to_hex(),
            panel.public_key().to_hex()
        ))
        .unwrap();
        let why = verify_relay_decision("vc-elev-p", &own, &request_of(&own), &with_panel).unwrap_err();
        assert!(why.starts_with("decision_self_approval"), "{why}");
        let panel_on_roster = DecisionIntake {
            request_dir: journal.clone(),
            panel_pubkey: panel.public_key(),
            case_prefix: "vc-elev-".into(),
            cursor: None,
            authority: fixed_authority(with_panel),
        };
        let own_again = journaled_pair_by(&journal, &panel, &panel, "vc-elev-p2", 1_000);
        assert!(
            panel_on_roster.accept(&own_again).await.is_none(),
            "the proposer approved itself with its key on the roster"
        );
    }

    #[tokio::test]
    async fn a_decision_signed_while_down_is_processed_and_an_old_one_is_not_reapplied() {
        let dir = tempfile::tempdir().unwrap();
        let journal = dir.path().join("acsp-requests");
        fs::create_dir_all(&journal).unwrap();
        let repo = Arc::new(
            SqliteEnrichmentRepository::open(&dir.path().join("enrich.sqlite3"))
                .await
                .unwrap(),
        );
        let panel = Keys::generate();
        let intake = || DecisionIntake {
            request_dir: journal.clone(),
            panel_pubkey: panel.public_key(),
            case_prefix: "vc-elev-".into(),
            cursor: Some(repo.clone()),
            authority: fixed_authority(test_roster()),
        };

        // Before the downtime: one decision processed, which sets the cursor.
        let earlier = journaled_pair(&journal, &panel, "vc-elev-1", 1_000);
        assert!(intake().accept(&earlier).await.is_some());
        let cursor = repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(cursor.created_at_s, 1_000);
        assert_eq!(cursor.event_id, earlier.id.to_hex());

        // Restart at 5_000. The subscription asks for events from the cursor
        // (less the overlap), not from start-up.
        let startup = 5_000;
        let since = subscription_since(Some(&cursor), startup);
        assert_eq!(since, 1_000 - CURSOR_OVERLAP_SECS);

        // Signed during the downtime: dated before start-up, after the cursor.
        let during = journaled_pair(&journal, &panel, "vc-elev-2", 3_000);
        assert!(during.created_at.as_u64() >= since);
        let restarted = intake();
        let got = restarted.accept(&during).await.expect("processed");
        assert_eq!(got.event_id, during.id.to_hex());
        assert_eq!(
            repo.decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .created_at_s,
            3_000
        );

        // The relay re-sends the old one (inside the overlap): not re-applied,
        // and the cursor does not move back.
        assert!(restarted.accept(&earlier).await.is_none());
        assert_eq!(
            repo.decision_cursor("vc-elev-")
                .await
                .unwrap()
                .unwrap()
                .created_at_s,
            3_000
        );

        // A decision already recorded by id (it came in through the decide
        // route) is not dispatched again either.
        let via_route = journaled_pair(&journal, &panel, "vc-elev-3", 3_100);
        repo.create_or_update(
            &crate::adapters::sqlite_enrichment_repository::EnrichmentProposal {
                case_id: "vc-elev-3".into(),
                category: None,
                source_iri: None,
                proposal_json: serde_json::json!({}),
                status: "pending".into(),
                created_at: 0,
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        repo.record_decision(
            &crate::adapters::sqlite_enrichment_repository::StoredDecision {
                case_id: "vc-elev-3".into(),
                outcome: "approve".into(),
                attributed: true,
                broker_pubkey: Some(via_route.pubkey.to_hex()),
                reasoning: None,
                writeback_triggered: true,
                writeback_committed: false,
                activity_urn: "urn:visionclaw:execution:sha256-12-000000000000".into(),
                proposal_urn: None,
                owner_did: None,
                decided_at_ms: 0,
                decision_event_id: Some(via_route.id.to_hex()),
                decision_created_at_s: Some(3_100),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(restarted.accept(&via_route).await.is_none());
    }

    /// Finding 6: a lagged notification stream. The channel holds two
    /// notifications; five decisions arrive before the intake reads, so three
    /// are skipped by the channel. They used to be logged and lost (the cursor
    /// then moved past them); now the window from the processed cursor is
    /// re-read and every decision is delivered exactly once.
    #[tokio::test]
    async fn a_lagged_stream_re_reads_the_skipped_decisions() {
        let dir = tempfile::tempdir().unwrap();
        let journal = dir.path().join("acsp-requests");
        fs::create_dir_all(&journal).unwrap();
        let repo = Arc::new(
            SqliteEnrichmentRepository::open(&dir.path().join("enrich.sqlite3"))
                .await
                .unwrap(),
        );
        let panel = Keys::generate();
        let intake = DecisionIntake {
            request_dir: journal.clone(),
            panel_pubkey: panel.public_key(),
            case_prefix: "vc-elev-".into(),
            cursor: Some(repo.clone()),
            authority: fixed_authority(test_roster()),
        };
        // One decision processed before the burst sets the cursor.
        let before = journaled_pair(&journal, &panel, "vc-elev-l0", 9_000);
        assert!(intake.accept(&before).await.is_some());

        let burst: Vec<Event> = (1..=5)
            .map(|i| journaled_pair(&journal, &panel, &format!("vc-elev-l{i}"), 10_000 + i))
            .collect();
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
            got.push(d.case_id);
        }
        got.sort();
        assert_eq!(
            got,
            (1..=5).map(|i| format!("vc-elev-l{i}")).collect::<Vec<_>>(),
            "skipped decisions were lost or delivered twice"
        );
        // The re-read started from the processed cursor, less the overlap.
        assert_eq!(*asked.lock().unwrap(), vec![9_000 - CURSOR_OVERLAP_SECS]);
        // The cursor names the newest processed decision.
        let cursor = repo.decision_cursor("vc-elev-").await.unwrap().unwrap();
        assert_eq!(cursor.created_at_s, 10_005);
    }

    /// Finding 6: the roster is read for each decision. A key added to the
    /// roster mid-subscription may approve from the next decision on; a key
    /// removed may not.
    #[tokio::test]
    async fn a_roster_change_mid_subscription_applies_to_the_next_decision() {
        use crate::services::signed_decision::ApproverRoster;
        let dir = tempfile::tempdir().unwrap();
        let journal = dir.path().join("acsp-requests");
        fs::create_dir_all(&journal).unwrap();
        let panel = Keys::generate();
        let newcomer = Keys::generate();
        let live = Arc::new(std::sync::Mutex::new(test_roster()));
        let source = live.clone();
        let intake = DecisionIntake {
            request_dir: journal.clone(),
            panel_pubkey: panel.public_key(),
            case_prefix: "vc-elev-".into(),
            cursor: None,
            authority: Arc::new(move || {
                (
                    source.lock().unwrap().clone(),
                    crate::services::signed_decision::AgentOnlyPolicy::refused(),
                )
            }),
        };
        let first = journaled_pair_by(&journal, &panel, &newcomer, "vc-elev-r1", 1_000);
        assert!(intake.accept(&first).await.is_none(), "off the roster, refused");

        *live.lock().unwrap() = ApproverRoster::parse(&format!(
            "{},{}",
            approver().public_key().to_hex(),
            newcomer.public_key().to_hex()
        ))
        .unwrap();
        let second = journaled_pair_by(&journal, &panel, &newcomer, "vc-elev-r2", 1_001);
        assert!(intake.accept(&second).await.is_some(), "added, now accepted");

        *live.lock().unwrap() = test_roster();
        let third = journaled_pair_by(&journal, &panel, &newcomer, "vc-elev-r3", 1_002);
        assert!(intake.accept(&third).await.is_none(), "removed, refused again");
        let human = journaled_pair_by(&journal, &panel, &approver(), "vc-elev-r4", 1_003);
        assert!(intake.accept(&human).await.is_some());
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

    #[test]
    fn parses_matching_decision() {
        let ev = signed_response("vc-elev-42", "approve");
        let d = decision_from_event(&ev, "vc-elev-").unwrap();
        assert_eq!(d.case_id, "vc-elev-42");
        assert_eq!(d.action, "approve");
        assert_eq!(d.responder_pubkey, ev.pubkey.to_hex());
    }

    #[test]
    fn ignores_foreign_namespace_and_other_kinds() {
        assert!(decision_from_event(&signed_response("other-1", "approve"), "vc-elev-").is_none());
        let keys = Keys::generate();
        let wrong_kind = EventBuilder::new(Kind::Custom(31401), "{}")
            .tags([Tag::identifier("vc-elev-1")])
            .sign_with_keys(&keys)
            .unwrap();
        assert!(decision_from_event(&wrong_kind, "vc-elev-").is_none());
    }
}

#[cfg(test)]
mod relay_label_tests {
    use super::*;
    use crate::services::signed_decision::{AgentOnlyPolicy, ApproverRoster};

    fn relay_decision(responder: &str) -> CaseDecision {
        CaseDecision {
            case_id: "vc-elev-r".into(),
            action: "approve".into(),
            reasoning: "fits".into(),
            responder_pubkey: responder.into(),
            event_id: "e".repeat(64),
            created_at: 1_700_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn a_relay_decision_carries_its_roster_label_and_the_custodial_guard_applies() {
        let (human, backup, panel) = ("1".repeat(64), "2".repeat(64), "3".repeat(64));
        let roster = ApproverRoster::parse(&format!("{human},{backup}:custodial")).unwrap();
        let dev = AgentOnlyPolicy::resolve(false, None, None).unwrap();
        let prod = AgentOnlyPolicy::resolve(true, None, None).unwrap();

        let d = label_relay_decision(relay_decision(&human), &panel, &roster, &prod).unwrap();
        assert_eq!(d.approver_label.as_deref(), Some("human"));
        assert!(!d.no_human_signer);
        assert_eq!(d.request_signer.as_deref(), Some(panel.as_str()));

        // The panel key signed the request: a custodial responder is agent-only.
        assert!(label_relay_decision(relay_decision(&backup), &panel, &roster, &prod).is_none());
        let d = label_relay_decision(relay_decision(&backup), &panel, &roster, &dev).unwrap();
        assert_eq!(d.approver_label.as_deref(), Some("custodial"));
        assert!(d.no_human_signer);

        // A responder the roster does not list (the relay's admin rule
        // admitted it) carries no label.
        let other = "4".repeat(64);
        let d = label_relay_decision(relay_decision(&other), &panel, &roster, &prod).unwrap();
        assert_eq!(d.approver_label, None);
    }
}
