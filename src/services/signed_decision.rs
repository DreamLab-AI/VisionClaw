//! Signed decision ingest: the only way a governance decision is attributed.
//!
//! The estate's rule (the "golden thread") is that a shared fact changes only
//! when an applied change cites a **human-signed** decision (Nostr kind 31403)
//! bound to the **agent-signed** proposal (kind 31402) it answers. The event
//! shapes are defined by the forum crate `nostr-bbs-core`, and this module
//! verifies them with that crate's own NIP-01 id recomputation and BIP-340
//! Schnorr check ([`nostr_bbs_core::event::verify_event_strict`], built on
//! `k256`); no cryptography is written here.
//!
//! A decision is accepted as attributed only when all of these hold:
//!
//! 1. both events are well-formed governance events of the right kinds
//!    (31403 and 31402), each with a non-empty `d` tag;
//! 2. both signatures verify over their recomputed NIP-01 ids;
//! 3. the binding is exact: the 31403's `d` equals the 31402's `d`, both equal
//!    the case the route names, and the 31403 references exactly one request
//!    event (`e` tag, unmarked or marked `request`) whose id is the 31402's id;
//! 4. the signer of the 31403 is not the signer of the 31402 (no agent approves
//!    its own proposal);
//! 5. the signer of the 31403 is on the configured approver roster
//!    ([`DECISION_APPROVERS_ENV`]); the roster is empty by default, so nobody
//!    can approve by signature until an operator names the approvers;
//! 6. a custodial (agent-held) roster key does not approve a proposal unless
//!    a human roster key signed that proposal, or agent-only sign-off is
//!    allowed ([`custodial_guard`], [`AgentOnlyPolicy`]).
//!
//! Every roster entry carries a label, `human` or `custodial`, which travels
//! with the decision into the store, the API, the audit broadcast and the
//! write-back provenance, so a custodial decision is never shown as a human's.
//!
//! The caller then binds the verified decision to the stored case, records it
//! with its `decision_event_id` (unique, so a replay is idempotent) and only
//! then writes back. A decision that arrives without a signed 31403 is recorded
//! unattributed and writes nothing back.

use std::collections::{BTreeMap, BTreeSet};

use nostr_bbs_core::event::{verify_event_strict, NostrEvent};
use nostr_bbs_core::governance::expired_proposal_refusal;
use nostr_bbs_core::governance::{
    check_rationale, effective_tier, extract_d_tag, extract_tag, validate_governance_event,
    RiskTier, TaskProperties, KIND_ACTION_REQUEST, KIND_ACTION_RESPONSE,
};
use nostr_bbs_core::ontology_governance::{stale_after_from_content, ProposalLevel};
use serde::Deserialize;

/// Environment variable naming the keys whose signed kind-31403 decisions
/// VisionClaw accepts as attributed: a comma- or whitespace-separated list of
/// entries, each a public key optionally followed by a label.
///
/// * `<key>` — a **human** approver (the owner's own key).
/// * `<key>:custodial` — a **custodial backup**: a key an agent holds on the
///   owner's behalf (owner ruling, 2026-12-20: "my key approves with stratum
///   agent backup"). Its decisions are accepted under the same verification
///   and are recorded and shown as custodial wherever a decision appears.
///
/// `<key>` is a 64-character hex x-only public key (a `did:nostr:` prefix is
/// accepted) or a NIP-19 `npub`. Any other label is refused.
///
/// Unset or empty means **nobody**: every decision is recorded unattributed and
/// nothing is written back until the operator names the approvers. A malformed
/// entry refuses start-up ([`startup_check`]); at request time it fails closed
/// to nobody (a typo must never widen who can approve).
pub const DECISION_APPROVERS_ENV: &str = "VISIONCLAW_DECISION_APPROVERS";

/// The label a roster entry carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ApproverLabel {
    /// A human's own key (an entry with no label).
    Human,
    /// A custodial backup: a key held by an agent on the owner's behalf.
    Custodial,
}

impl ApproverLabel {
    /// The label as recorded in the store, the API and the write-back.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Custodial => "custodial",
        }
    }

    /// Read a stored label back. Unknown values are `None`.
    pub fn from_stored(s: &str) -> Option<Self> {
        match s {
            "human" => Some(Self::Human),
            "custodial" => Some(Self::Custodial),
            _ => None,
        }
    }
}

/// The keys entitled to approve by signature, each with its label.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApproverRoster {
    keys: BTreeMap<String, ApproverLabel>,
}

/// Parse one roster key: 64-hex (optionally `did:nostr:`-prefixed) or `npub`,
/// returned as lowercase hex. Decoding is the `nostr` crate's NIP-19.
fn parse_roster_key(key: &str) -> Option<String> {
    if key.starts_with("npub1") {
        use nostr_sdk::prelude::{FromBech32, PublicKey};
        return PublicKey::from_bech32(key).ok().map(|pk| pk.to_hex());
    }
    let hex = key.strip_prefix("did:nostr:").unwrap_or(key);
    let hex = hex.to_ascii_lowercase();
    crate::uri::is_pubkey_hex(&hex).then_some(hex)
}

impl ApproverRoster {
    /// Parse a roster value. Entries are separated by commas or whitespace;
    /// each is `<key>` (human) or `<key>:custodial`. Keys are stored as
    /// lowercase hex. Any malformed key or unknown label rejects the whole
    /// value, with a message naming the entry.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut keys = BTreeMap::new();
        for entry in raw
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|e| !e.is_empty())
        {
            // `did:nostr:<hex>` contains colons itself: the label, when
            // present, is whatever follows the last colon after the prefix.
            let (prefix, rest) = match entry.strip_prefix("did:nostr:") {
                Some(rest) => ("did:nostr:", rest),
                None => ("", entry),
            };
            let (key_part, label) = match rest.rsplit_once(':') {
                Some((k, l)) => (k, Some(l)),
                None => (rest, None),
            };
            let label = match label {
                None => ApproverLabel::Human,
                Some(l) if l.eq_ignore_ascii_case("custodial") => ApproverLabel::Custodial,
                Some(l) => {
                    return Err(format!(
                        "{DECISION_APPROVERS_ENV}: entry '{entry}' has the unknown label \
                         '{l}'; the only label is 'custodial' (an entry with no label is a \
                         human approver)"
                    ))
                }
            };
            let key = parse_roster_key(&format!("{prefix}{key_part}")).ok_or_else(|| {
                format!(
                    "{DECISION_APPROVERS_ENV}: '{entry}' is not a 64-character hex public key \
                     or an npub"
                )
            })?;
            if let Some(previous) = keys.insert(key, label) {
                if previous != label {
                    return Err(format!(
                        "{DECISION_APPROVERS_ENV}: the key in '{entry}' is listed both as \
                         {} and as {}",
                        previous.as_str(),
                        label.as_str()
                    ));
                }
            }
        }
        Ok(Self { keys })
    }

    /// Read [`DECISION_APPROVERS_ENV`] from the process environment. Unset,
    /// empty or invalid all yield the empty roster; an invalid value is logged.
    /// (An invalid value also refuses start-up: see [`startup_check`].)
    pub fn from_env() -> Self {
        match std::env::var(DECISION_APPROVERS_ENV) {
            Ok(raw) => Self::parse(&raw).unwrap_or_else(|e| {
                log::error!("{e}; no signed decision will be accepted as attributed");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    /// Is `pubkey` (hex, any case) an approver?
    pub fn contains(&self, pubkey: &str) -> bool {
        self.keys.contains_key(&pubkey.to_ascii_lowercase())
    }

    /// The label of `pubkey` (hex, any case), or `None` off the roster.
    pub fn label_of(&self, pubkey: &str) -> Option<ApproverLabel> {
        self.keys.get(&pubkey.to_ascii_lowercase()).copied()
    }

    /// Is `pubkey` a custodial entry?
    pub fn is_custodial(&self, pubkey: &str) -> bool {
        self.label_of(pubkey) == Some(ApproverLabel::Custodial)
    }

    /// Number of approvers configured.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Number of custodial entries.
    pub fn custodial_len(&self) -> usize {
        self.keys
            .values()
            .filter(|l| **l == ApproverLabel::Custodial)
            .count()
    }

    /// True when nobody may approve by signature.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Every approver (lowercase hex) with its label, in key order (the
    /// start-up check against the forum's authority reads them).
    pub fn entries(&self) -> impl Iterator<Item = (&str, ApproverLabel)> {
        self.keys.iter().map(|(k, l)| (k.as_str(), *l))
    }
}

// ---------------------------------------------------------------------------
// Agent-only sign-off (owner rulings, 2026-12-20)
// ---------------------------------------------------------------------------

/// Overrides whether a custodial approver may approve a proposal signed by a
/// custodial roster key or by this service's own agent key (an agent approving
/// an agent's proposal, no human anywhere). `1`/`true`/`yes`/`on` allows it,
/// `0`/`false`/`no`/`off` refuses it; unset follows the profile.
pub const ALLOW_AGENT_ONLY_SIGNOFF_ENV: &str = "VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF";

/// The second, explicitly named setting a production profile needs before
/// [`ALLOW_AGENT_ONLY_SIGNOFF_ENV`] may turn agent-only sign-off on there.
/// Without it a production start is refused.
pub const AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV: &str =
    "VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION";

/// Parse a boolean setting. `Ok(None)` when unset or blank.
fn parse_switch(name: &str, raw: Option<&str>) -> Result<Option<bool>, String> {
    let Some(v) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    match v.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(Some(true)),
        "0" | "false" | "no" | "off" => Ok(Some(false)),
        _ => Err(format!(
            "{name}: '{v}' is not a switch value (use 1/true/yes/on or 0/false/no/off)"
        )),
    }
}

/// Whether agent-only sign-off is allowed, and why.
///
/// Owner ruling, 2026-12-20: "fine to have full agent signoff while in dev".
/// The default follows the profile — allowed in development, refused in
/// production ([`crate::handlers::enrichment_proposals_handler::is_production_profile`],
/// the same notion the decide route's forum gate uses) — and
/// [`ALLOW_AGENT_ONLY_SIGNOFF_ENV`] overrides it either way. Turning it on in
/// production also needs [`AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentOnlyPolicy {
    /// Agent-only sign-off is allowed.
    pub allowed: bool,
    /// The profile is production.
    pub production: bool,
    /// The value came from [`ALLOW_AGENT_ONLY_SIGNOFF_ENV`], not the profile.
    pub overridden: bool,
}

impl AgentOnlyPolicy {
    /// Agent-only sign-off refused (the production default).
    pub const fn refused() -> Self {
        Self {
            allowed: false,
            production: true,
            overridden: false,
        }
    }

    /// Resolve the policy from the profile and the two settings' raw values.
    /// `Err` for a malformed switch, or for production with the override on
    /// and no acknowledgement: start-up is refused for either.
    pub fn resolve(
        production: bool,
        override_raw: Option<&str>,
        ack_raw: Option<&str>,
    ) -> Result<Self, String> {
        let over = parse_switch(ALLOW_AGENT_ONLY_SIGNOFF_ENV, override_raw)?;
        let ack = parse_switch(AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV, ack_raw)?.unwrap_or(false);
        let allowed = over.unwrap_or(!production);
        if production && allowed && !ack {
            return Err(format!(
                "{ALLOW_AGENT_ONLY_SIGNOFF_ENV} turns agent-only sign-off on in a production \
                 profile, so a custodial (agent-held) key could approve an agent's proposal \
                 with no human signer. Refusing to start: set \
                 {AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV}=1 as well if that is intended, or \
                 unset {ALLOW_AGENT_ONLY_SIGNOFF_ENV}."
            ));
        }
        Ok(Self {
            allowed,
            production,
            overridden: over.is_some(),
        })
    }

    /// The policy for this process, read per request. A value that would be
    /// refused at start-up fails closed here to refused.
    pub fn from_env() -> Self {
        let production = crate::handlers::enrichment_proposals_handler::is_production_profile();
        Self::resolve(
            production,
            std::env::var(ALLOW_AGENT_ONLY_SIGNOFF_ENV).ok().as_deref(),
            std::env::var(AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV)
                .ok()
                .as_deref(),
        )
        .unwrap_or_else(|e| {
            log::error!("{e}; agent-only sign-off is refused");
            Self {
                allowed: false,
                production,
                overridden: true,
            }
        })
    }

    /// The one start-up log line for this policy, when there is one: always
    /// when agent-only sign-off is enabled (it must stay noticed), never when
    /// it is refused.
    pub fn startup_notice(&self) -> Option<String> {
        if !self.allowed {
            return None;
        }
        Some(if self.production {
            format!(
                "agent-only sign-off is ENABLED in a production profile \
                 ({ALLOW_AGENT_ONLY_SIGNOFF_ENV}, acknowledged by \
                 {AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV}): a custodial key may approve an \
                 agent's proposal with no human signer; each such approval is listed at \
                 GET /api/broker/decisions/agent-only"
            )
        } else {
            format!(
                "agent-only sign-off is ENABLED (development profile{}): a custodial key may \
                 approve an agent's proposal with no human signer; each such approval is \
                 listed at GET /api/broker/decisions/agent-only. Turn it off \
                 ({ALLOW_AGENT_ONLY_SIGNOFF_ENV}=0) and review that list before leaving \
                 development.",
                if self.overridden {
                    ", by setting"
                } else {
                    " default"
                }
            )
        })
    }
}

/// What start-up learned about the decision settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupCheck {
    /// The parsed roster.
    pub roster: ApproverRoster,
    /// The resolved agent-only sign-off policy.
    pub policy: AgentOnlyPolicy,
}

/// Validate the decision settings at start-up. `Err` carries the message the
/// server exits with: a malformed or unknown-label roster entry, a malformed
/// switch, or agent-only sign-off turned on in production without the
/// acknowledgement.
pub fn startup_check(
    production: bool,
    get: impl Fn(&str) -> Option<String>,
) -> Result<StartupCheck, String> {
    let roster = ApproverRoster::parse(&get(DECISION_APPROVERS_ENV).unwrap_or_default())?;
    let policy = AgentOnlyPolicy::resolve(
        production,
        get(ALLOW_AGENT_ONLY_SIGNOFF_ENV).as_deref(),
        get(AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV).as_deref(),
    )?;
    Ok(StartupCheck { roster, policy })
}

/// The start-up line naming the determined profile, its input and the
/// effective agent-only sign-off state.
pub fn profile_line(
    determination: &crate::config::security_profile::ProductionDetermination,
    policy: &AgentOnlyPolicy,
) -> String {
    format!(
        "decision profile: {} (from {}); agent-only sign-off {}{}",
        if determination.production {
            "production"
        } else {
            "development"
        },
        determination.from,
        if policy.allowed { "ON" } else { "OFF" },
        if policy.overridden {
            format!(" (set by {ALLOW_AGENT_ONLY_SIGNOFF_ENV})")
        } else {
            " (profile default)".to_string()
        }
    )
}

/// The effective agent-only sign-off state as the status route reports it.
pub fn agent_only_status() -> serde_json::Value {
    let determination = crate::config::security_profile::production_determination();
    let policy = AgentOnlyPolicy::from_env();
    serde_json::json!({
        "allowed": policy.allowed,
        "production": policy.production,
        "overridden": policy.overridden,
        "determined_from": determination.from,
    })
}

/// [`startup_check`] against the process environment: logs the roster size
/// and the agent-only notice, or prints the refusal and exits with status 2.
pub fn startup_check_or_exit() -> StartupCheck {
    let determination = crate::config::security_profile::production_determination();
    let production = determination.production;
    match startup_check(production, |name| std::env::var(name).ok()) {
        Ok(check) => {
            // One line, always: which profile the decision rules run under,
            // from which input, and what that means for
            // agent-only sign-off.
            log::info!("{}", profile_line(&determination, &check.policy));
            log::info!(
                "{DECISION_APPROVERS_ENV}: {} approver(s), {} of them custodial",
                check.roster.len(),
                check.roster.custodial_len()
            );
            if let Some(line) = check.policy.startup_notice() {
                log::warn!("{line}");
            }
            check
        }
        Err(e) => {
            eprintln!("FATAL: {e}");
            log::error!("{e}");
            std::process::exit(2);
        }
    }
}

/// A kind-31403 decision that verified, bound to its kind-31402 request and
/// signed by a roster approver.
#[derive(Debug, Clone)]
pub struct VerifiedDecision {
    /// The case both events name (`d` tag).
    pub case_id: String,
    /// The decision verb from the signed content (`approve`, `reject`, …).
    pub action: String,
    /// The human's rationale from the signed content (empty when absent).
    pub reasoning: String,
    /// Hex public key of the human who signed the 31403.
    pub signer: String,
    /// The 31403's event id: the decision's unique, replay-safe identity.
    pub event_id: String,
    /// The 31403's `created_at`, seconds since the Unix epoch.
    pub created_at: u64,
    /// The 31402's event id, which the decision references.
    pub request_event_id: String,
    /// Hex public key of the agent that signed the 31402.
    pub request_signer: String,
    /// The 31402's `created_at`, seconds since the Unix epoch. The decision
    /// is never dated before it.
    pub request_created_at: u64,
    /// The roster label of the signer: a human's own key or a custodial
    /// (agent-held) backup.
    pub approver_label: ApproverLabel,
    /// True when no human signed anywhere: a custodial approver answered a
    /// proposal signed by a custodial roster key or this service's agent key,
    /// admitted only because agent-only sign-off is allowed
    /// ([`AgentOnlyPolicy`]). Set by [`custodial_guard`].
    pub no_human_signer: bool,
    /// The signed 31403 exactly as received, for forwarding to the forum.
    pub event: NostrEvent,
    /// The signed 31402 the decision answers, exactly as verified. What an
    /// approval applies is read from, or checked against, this request's
    /// content: never the
    /// case's current draft on trust.
    pub request: NostrEvent,
    /// Only [`verify_signed_decision`] can build a `VerifiedDecision`: this
    /// private field makes a struct literal elsewhere impossible, so holding
    /// one is proof that the checks above ran. The decide core attributes a
    /// decision only through one.
    sealed: Sealed,
}

/// The private seal on [`VerifiedDecision`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sealed;

/// Two verified decisions are equal when they are the same signed event
/// answering the same request (the event id commits to every signed byte).
impl PartialEq for VerifiedDecision {
    fn eq(&self, other: &Self) -> bool {
        self.event_id == other.event_id
            && self.event.sig == other.event.sig
            && self.request_event_id == other.request_event_id
            && self.case_id == other.case_id
    }
}

impl Eq for VerifiedDecision {}

/// Why a signed decision was refused. Each variant has a stable machine code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecisionRefusal {
    /// Not a parseable governance event of the expected kind and shape.
    Malformed(String),
    /// The id does not match the content, or the signature does not verify.
    BadSignature(String),
    /// The 31403's `d`/`e` tags do not bind it to the 31402 and the case.
    BindingMismatch(String),
    /// The 31403 was signed by the key that signed the 31402.
    SelfApproval,
    /// The signer is not on the approver roster.
    NotOnRoster,
    /// The request's effective tier needs the human's own rationale
    /// (`nostr_bbs_core::governance::check_rationale`) and the decision lacks
    /// one long enough.
    RationaleRequired(String),
    /// A custodial approver answered a proposal not signed by a human roster
    /// key, and agent-only sign-off is not allowed: the case stays open for a
    /// human.
    AgentOnlySignoff,
    /// The decision is dated before the request it answers.
    Stale(String),
    /// The decision is dated more than [`FUTURE_SKEW_SECS`] after now.
    FutureDated(String),
    /// A superseding decision whose authority cannot be established here.
    SupersessionUnauthorised(String),
    /// The decision was signed after the proposal it answers had expired
    /// (the forum's rule, ADR-2013).
    Expired(String),
}

/// How far ahead of this server's clock a signed decision may be dated, in
/// seconds: the forum kit's own bound for events whose date decides an order
/// (`nostr_bbs_core::FUTURE_SKEW_SECS`, used by its kanban approval gate so
/// a future-dated version cannot win the fold).
///
/// The forum relay accepts any event within `MAX_CREATED_AT_DRIFT_SECS`
/// (seven days) either side of its clock, so a decision dated up to a week
/// ahead reaches this server. Its date would become the subscription cursor
/// and, after a restart or a lag, every real decision signed before that date
/// would be skipped.
pub const FUTURE_SKEW_SECS: u64 = nostr_bbs_core::FUTURE_SKEW_SECS;

/// The code of a refusal for [`DecisionRefusal::Expired`].
pub const EXPIRED_CODE: &str = "decision_proposal_expired";

/// What a written page's check says of a decision refused for that: not a
/// forged one, and not one withdrawn.
pub const DECIDED_AFTER_EXPIRY: &str = "decided after the proposal expired";

/// The expiry the proposal under a case declared, as the case's stored row
/// gives it (a supersession is admitted without the request). This check, and
/// [`check_proposal_expiry`], are only for proposals already sent with a
/// `stale_after`: since the owner dropped expiries (2026-12-28) no new one
/// carries it, and a request without it never expires. The date is inside a
/// signed request and the forum judges by it, so VisionClaw goes on giving the
/// forum's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalExpiry {
    /// The proposal declares none.
    Never,
    /// Its `stale_after`, in unix seconds.
    At(i64),
    /// It should declare one and it cannot be read: only a rejection is taken.
    Unreadable,
}

/// Refuse a superseding decision signed after its proposal expired, by the
/// forum contract's rule ([`expired_proposal_refusal`]): taking a decision
/// back stays possible, adopting, amending or delegating an expired proposal
/// does not.
fn check_supersession_expiry(
    event: &NostrEvent,
    expiry: ProposalExpiry,
) -> Result<(), DecisionRefusal> {
    let (stale_after, what) = match expiry {
        ProposalExpiry::Never => return Ok(()),
        ProposalExpiry::At(at) => (at, "after the proposal expired"),
        ProposalExpiry::Unreadable => (i64::MIN, "and the stored proposal's expiry cannot be read"),
    };
    match expired_proposal_refusal(event, Some(stale_after)) {
        None => Ok(()),
        Some(why) => Err(DecisionRefusal::Expired(format!(
            "{why}: the supersession is dated {}, {what}",
            event.created_at
        ))),
    }
}

/// Refuse a decision signed after the proposal it answers had expired. The
/// forum relay refuses such a decision (ADR-2013) but keeps the ones it took
/// before it had the rule, so whoever applies decisions makes the same
/// comparison, with the same function: the `stale_after` of a request that
/// carries a `level` tag against the decision's own signed `created_at`. A
/// request with no `level` tag or no `stale_after` never expires.
fn check_proposal_expiry(
    decision: &NostrEvent,
    request: &NostrEvent,
) -> Result<(), DecisionRefusal> {
    let stale_after = ProposalLevel::from_tags(&request.tags)
        .and_then(|_| stale_after_from_content(&request.content));
    match expired_proposal_refusal(decision, stale_after) {
        None => Ok(()),
        Some(why) => Err(DecisionRefusal::Expired(format!(
            "{why}: the decision is dated {}, after the proposal expired",
            decision.created_at
        ))),
    }
}

/// Refuse a signed event dated more than [`FUTURE_SKEW_SECS`] after `now_s`.
pub fn check_not_future_dated(created_at: u64, now_s: u64) -> Result<(), DecisionRefusal> {
    if created_at > now_s.saturating_add(FUTURE_SKEW_SECS) {
        return Err(DecisionRefusal::FutureDated(format!(
            "the decision is dated {created_at}, more than {FUTURE_SKEW_SECS} s after this \
             server's clock ({now_s}); it is refused so its date cannot move the decision \
             cursor past real decisions"
        )));
    }
    Ok(())
}

impl DecisionRefusal {
    /// Stable machine-readable code for the refusal body.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Malformed(_) => "decision_malformed",
            Self::BadSignature(_) => "decision_signature_invalid",
            Self::BindingMismatch(_) => "decision_binding_mismatch",
            Self::SelfApproval => "decision_self_approval",
            Self::NotOnRoster => "decision_signer_not_approver",
            Self::RationaleRequired(_) => "rationale_required",
            Self::AgentOnlySignoff => "decision_agent_only_signoff",
            Self::Stale(_) => "decision_stale",
            Self::FutureDated(_) => "decision_future_dated",
            Self::SupersessionUnauthorised(_) => "decision_supersession_unauthorised",
            Self::Expired(_) => EXPIRED_CODE,
        }
    }

    /// Human-readable explanation.
    pub fn message(&self) -> String {
        match self {
            Self::Malformed(m)
            | Self::BadSignature(m)
            | Self::BindingMismatch(m)
            | Self::RationaleRequired(m)
            | Self::Stale(m)
            | Self::FutureDated(m)
            | Self::SupersessionUnauthorised(m)
            | Self::Expired(m) => m.clone(),
            Self::SelfApproval => {
                "the decision is signed by the key that signed the proposal it answers".into()
            }
            Self::NotOnRoster => format!(
                "the decision's signer is not on the approver roster ({DECISION_APPROVERS_ENV})"
            ),
            Self::AgentOnlySignoff => format!(
                "a custodial (agent-held) approver may not approve a proposal that no \
                 human roster key signed: no human would have signed. The case stays \
                 open for a human ({ALLOW_AGENT_ONLY_SIGNOFF_ENV} allows it)"
            ),
        }
    }
}

impl std::fmt::Display for DecisionRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

/// Parse a signed event from its NIP-01 JSON object.
pub fn parse_event(value: &serde_json::Value, what: &str) -> Result<NostrEvent, DecisionRefusal> {
    serde_json::from_value(value.clone())
        .map_err(|e| DecisionRefusal::Malformed(format!("{what} is not a signed Nostr event: {e}")))
}

/// The single request reference of a 31403: every `e` tag that is unmarked or
/// marked `request` must name the same id, and there must be exactly one.
pub fn request_reference(tags: &[Vec<String>]) -> Option<&str> {
    let mut ids = BTreeSet::new();
    for tag in tags {
        if tag.first().map(String::as_str) != Some("e") {
            continue;
        }
        let marker = tag.get(3).map(String::as_str).unwrap_or("");
        if marker.is_empty() || marker == "request" {
            ids.insert(tag.get(1)?.as_str());
        }
    }
    if ids.len() == 1 {
        ids.into_iter().next()
    } else {
        None
    }
}

/// Decision content: the forum's `ActionResponse` body, read leniently so the
/// optional contract fields (`case_id`, `iri`, `diff`, …) do not refuse it.
#[derive(Deserialize)]
struct DecisionContent {
    action: String,
    #[serde(default)]
    reasoning: Option<String>,
}

/// The forum's rationale rule (`nostr_bbs_core::governance::check_rationale`)
/// at `request`'s effective tier: a resolving decision on a high or critical
/// request needs the deciding human's own words.
pub fn check_request_rationale(
    request: &NostrEvent,
    action: &str,
    reasoning: Option<&str>,
) -> Result<(), DecisionRefusal> {
    let tier = effective_tier(
        None,
        TaskProperties::from_tags(&request.tags).as_ref(),
        extract_tag(&request.tags, "risk-tier").map(RiskTier::parse),
        RiskTier::default(),
    );
    check_rationale(tier, action, reasoning).map_err(|e| {
        DecisionRefusal::RationaleRequired(format!(
            "a {}-tier request needs the deciding human's own rationale: {e}",
            tier.as_str()
        ))
    })
}

/// Verify a signed 31403 against the signed 31402 it answers, for `case_id`.
pub fn verify_signed_decision(
    case_id: &str,
    decision: &NostrEvent,
    request: &NostrEvent,
    roster: &ApproverRoster,
) -> Result<VerifiedDecision, DecisionRefusal> {
    if decision.kind != KIND_ACTION_RESPONSE {
        return Err(DecisionRefusal::Malformed(format!(
            "the decision is kind {}, not {KIND_ACTION_RESPONSE}",
            decision.kind
        )));
    }
    if request.kind != KIND_ACTION_REQUEST {
        return Err(DecisionRefusal::Malformed(format!(
            "the request is kind {}, not {KIND_ACTION_REQUEST}",
            request.kind
        )));
    }
    for (what, ev) in [("decision", decision), ("request", request)] {
        validate_governance_event(ev)
            .map_err(|e| DecisionRefusal::Malformed(format!("{what}: {e}")))?;
        verify_event_strict(ev)
            .map_err(|e| DecisionRefusal::BadSignature(format!("{what}: {e}")))?;
    }

    let decision_d = extract_d_tag(&decision.tags).unwrap_or_default();
    let request_d = extract_d_tag(&request.tags).unwrap_or_default();
    if decision_d != case_id || request_d != case_id {
        return Err(DecisionRefusal::BindingMismatch(format!(
            "the decision (d={decision_d}) and request (d={request_d}) must both name case {case_id}"
        )));
    }
    match request_reference(&decision.tags) {
        Some(id) if id == request.id => {}
        Some(id) => {
            return Err(DecisionRefusal::BindingMismatch(format!(
                "the decision answers request {id}, not {}",
                request.id
            )))
        }
        None => {
            return Err(DecisionRefusal::BindingMismatch(
                "the decision must reference exactly one request event (e tag)".into(),
            ))
        }
    }

    if decision.created_at < request.created_at {
        return Err(DecisionRefusal::Stale(format!(
            "the decision is dated {}, before the request it answers ({})",
            decision.created_at, request.created_at
        )));
    }
    if decision.pubkey.eq_ignore_ascii_case(&request.pubkey) {
        return Err(DecisionRefusal::SelfApproval);
    }
    if !roster.contains(&decision.pubkey) {
        return Err(DecisionRefusal::NotOnRoster);
    }

    let content: DecisionContent = serde_json::from_str(&decision.content).map_err(|e| {
        DecisionRefusal::Malformed(format!("decision content is not an ActionResponse: {e}"))
    })?;
    let action = content.action.trim().to_string();
    if action.is_empty() {
        return Err(DecisionRefusal::Malformed(
            "the decision names no action".into(),
        ));
    }
    check_contract_action(&action)?;
    check_proposal_expiry(decision, request)?;

    // The forum's own rationale rule at the request's effective tier: the
    // relay refuses such a decision, so it must not be applied here either.
    check_request_rationale(request, &action, content.reasoning.as_deref())?;

    Ok(VerifiedDecision {
        case_id: case_id.to_string(),
        action,
        reasoning: content.reasoning.unwrap_or_default(),
        signer: decision.pubkey.to_ascii_lowercase(),
        event_id: decision.id.clone(),
        created_at: decision.created_at,
        request_event_id: request.id.clone(),
        request_signer: request.pubkey.to_ascii_lowercase(),
        request_created_at: request.created_at,
        approver_label: roster
            .label_of(&decision.pubkey)
            .unwrap_or(ApproverLabel::Human),
        no_human_signer: false,
        event: decision.clone(),
        request: request.clone(),
        sealed: Sealed,
    })
}

/// The request field that commits a kind-31402 to the exact text an approval
/// will apply: the lowercase hex SHA-256 of the draft.
pub const DRAFT_DIGEST_FIELD: &str = "draft_sha256";

/// Lowercase hex SHA-256 of `draft` (RustCrypto `sha2`).
pub fn draft_digest(draft: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(draft.as_bytes()))
}

/// What an approval may apply:
/// the case's `draft`, only when the verified decision cites the request the
/// case was opened with (`case_request_id`) and, when that signed request
/// commits to a draft digest ([`DRAFT_DIGEST_FIELD`] in its `fields`), the
/// draft has that digest. Until then an approval committed the case's CURRENT
/// draft, whatever request the decision cited. `Err` says why nothing may be
/// applied; the caller refuses the application.
pub fn check_applied_draft(
    verified: &VerifiedDecision,
    case_request_id: Option<&str>,
    draft: &str,
) -> Result<(), String> {
    let Some(case_request_id) = case_request_id else {
        return Err(format!(
            "case {} records no request, so no approval can be bound to its draft",
            verified.case_id
        ));
    };
    if !verified
        .request_event_id
        .eq_ignore_ascii_case(case_request_id)
    {
        return Err(format!(
            "the approval answers request {}, but case {} holds the draft of request {}",
            verified.request_event_id, verified.case_id, case_request_id
        ));
    }
    let committed = serde_json::from_str::<serde_json::Value>(&verified.request.content)
        .ok()
        .and_then(|v| {
            v.get("fields")
                .and_then(|f| f.get(DRAFT_DIGEST_FIELD))
                .and_then(|d| d.as_str())
                .map(str::to_ascii_lowercase)
        });
    match committed {
        Some(digest) if digest != draft_digest(draft) => Err(format!(
            "the draft held for case {} is not the draft request {} committed to",
            verified.case_id, verified.request_event_id
        )),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Supersession
// ---------------------------------------------------------------------------

/// How the authority of a superseding decision was established, per the
/// forum contract (`nostr_bbs_core::governance::broker::supersede_authority`,
/// DDD §7a.1): the original signer may supersede their own decision; anyone
/// else needs a governance role strictly above the original signer's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupersessionAuthority {
    /// The superseder signed the decision it supersedes. Checked here.
    OriginalSigner,
    /// A different roster key, admitted by the forum relay, whose ingest gate
    /// (`supersession_authorised`) refuses any superseder without a strictly
    /// higher role before storing the event. Governance roles live in the
    /// forum's tables, which VisionClaw cannot read, so this is accepted only
    /// for an event that arrived from the forum relay.
    ForumHigherRole,
}

impl SupersessionAuthority {
    /// The stored and wire form.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OriginalSigner => "original-signer",
            Self::ForumHigherRole => "forum-higher-role",
        }
    }
}

/// Where a signed event came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionChannel {
    /// Delivered by the forum relay subscription: the relay's own ingest
    /// gates (binding, rationale, supersession authority) ran before storage.
    ForumRelay,
    /// Submitted to this server directly (decide routes, headset).
    Direct,
}

/// The recorded decision a supersession names, as the store holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupersededDecision {
    pub case_id: String,
    pub event_id: String,
    /// The key that signed it (`broker_pubkey`).
    pub signer: Option<String>,
    pub created_at: Option<u64>,
    /// The key that signed the request it answered.
    pub request_signer: Option<String>,
}

/// A superseding kind-31403 that verified: well-formed, signature valid,
/// naming the case, superseding a decision recorded on that case, dated after
/// it and not in the future, signed by a roster approver whose authority was
/// established ([`SupersessionAuthority`]) and who passes the custodial guard.
/// Sealed like [`VerifiedDecision`].
#[derive(Debug, Clone)]
pub struct VerifiedSupersession {
    pub case_id: String,
    pub action: String,
    pub reasoning: String,
    pub signer: String,
    pub event_id: String,
    pub created_at: u64,
    pub superseded_event_id: String,
    pub authority: SupersessionAuthority,
    pub approver_label: ApproverLabel,
    sealed: Sealed,
}

/// The `supersedes` target of a 31403, or `None` for a first-order decision.
pub fn supersedes_target(tags: &[Vec<String>]) -> Option<&str> {
    nostr_bbs_core::governance::extract_supersedes_target(tags)
}

/// Verify a superseding kind-31403 for `case_id` against the recorded decision
/// it names. The rationale rule is the forum's at `tier` (the case's declared
/// tier, or the default).
#[allow(clippy::too_many_arguments)]
pub fn verify_signed_supersession(
    case_id: &str,
    event: &NostrEvent,
    superseded: &SupersededDecision,
    roster: &ApproverRoster,
    agent_keys: &BTreeSet<String>,
    policy: &AgentOnlyPolicy,
    channel: DecisionChannel,
    tier: Option<&str>,
    expiry: ProposalExpiry,
    now_s: u64,
) -> Result<VerifiedSupersession, DecisionRefusal> {
    if event.kind != KIND_ACTION_RESPONSE {
        return Err(DecisionRefusal::Malformed(format!(
            "the supersession is kind {}, not {KIND_ACTION_RESPONSE}",
            event.kind
        )));
    }
    validate_governance_event(event)
        .map_err(|e| DecisionRefusal::Malformed(format!("supersession: {e}")))?;
    verify_event_strict(event)
        .map_err(|e| DecisionRefusal::BadSignature(format!("supersession: {e}")))?;
    let d = extract_d_tag(&event.tags).unwrap_or_default();
    if d != case_id || superseded.case_id != case_id {
        return Err(DecisionRefusal::BindingMismatch(format!(
            "the supersession (d={d}) and the decision it supersedes (case {}) must both name \
             case {case_id}",
            superseded.case_id
        )));
    }
    match supersedes_target(&event.tags) {
        Some(t) if t.eq_ignore_ascii_case(&superseded.event_id) => {}
        _ => {
            return Err(DecisionRefusal::BindingMismatch(format!(
                "the supersession must name decision {} in its `supersedes` e tag",
                superseded.event_id
            )))
        }
    }
    check_not_future_dated(event.created_at, now_s)?;
    if let Some(at) = superseded.created_at {
        if event.created_at < at {
            return Err(DecisionRefusal::Stale(format!(
                "the supersession is dated {}, before the decision it supersedes ({at})",
                event.created_at
            )));
        }
    }
    if !roster.contains(&event.pubkey) {
        return Err(DecisionRefusal::NotOnRoster);
    }
    let signer = event.pubkey.to_ascii_lowercase();
    let original = superseded.signer.as_deref().map(str::to_ascii_lowercase);
    let authority = if original.as_deref() == Some(signer.as_str()) {
        SupersessionAuthority::OriginalSigner
    } else if channel == DecisionChannel::ForumRelay {
        SupersessionAuthority::ForumHigherRole
    } else {
        return Err(DecisionRefusal::SupersessionUnauthorised(
            "only the original signer may supersede a decision through this server; a \
             superseder holding a higher governance role must publish to the forum, whose \
             relay checks the role, and VisionClaw records it when the forum relays it"
                .into(),
        ));
    };
    let approver_label = roster.label_of(&signer).unwrap_or(ApproverLabel::Human);
    if approver_label == ApproverLabel::Custodial {
        let proposer = superseded
            .request_signer
            .as_deref()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let human_proposal = !agent_keys.contains(&proposer)
            && roster.label_of(&proposer) == Some(ApproverLabel::Human);
        if !human_proposal && !policy.allowed {
            return Err(DecisionRefusal::AgentOnlySignoff);
        }
    }
    let content: DecisionContent = serde_json::from_str(&event.content).map_err(|e| {
        DecisionRefusal::Malformed(format!(
            "supersession content is not an ActionResponse: {e}"
        ))
    })?;
    let action = content.action.trim().to_string();
    if action.is_empty() {
        return Err(DecisionRefusal::Malformed(
            "the supersession names no action".into(),
        ));
    }
    check_contract_action(&action)?;
    check_supersession_expiry(event, expiry)?;
    let tier = tier
        .map(|t| RiskTier::parse(&t.trim().to_ascii_lowercase()))
        .unwrap_or_default();
    check_rationale(tier, &action, content.reasoning.as_deref()).map_err(|e| {
        DecisionRefusal::RationaleRequired(format!(
            "a {}-tier case needs the superseding human's own rationale: {e}",
            tier.as_str()
        ))
    })?;
    Ok(VerifiedSupersession {
        case_id: case_id.to_string(),
        action,
        reasoning: content.reasoning.unwrap_or_default(),
        signer,
        event_id: event.id.to_ascii_lowercase(),
        created_at: event.created_at,
        superseded_event_id: superseded.event_id.to_ascii_lowercase(),
        authority,
        approver_label,
        sealed: Sealed,
    })
}

/// The `approver_label` recorded for a write through `POST /api/ingest/writeback`:
/// an unsigned administrative write by the authenticated key that made it. It
/// is not a roster label and never reads as a decision anybody signed.
pub const UNSIGNED_ADMINISTRATIVE_LABEL: &str = "unsigned-administrative";

/// Kind of the human's decision (the contract's `action-response`).
pub const KIND_DECISION: u16 = 31403;

/// The decision verbs the governance contract allows (`manifest.json`
/// `decision_actions`), as the control centre's builder lists them.
pub const DECISION_ACTIONS: [&str; 7] = [
    "approve",
    "reject",
    "amend",
    "delegate",
    "promote",
    "demote",
    "precedent",
];

/// Refuse an action outside the contract's vocabulary ([`DECISION_ACTIONS`],
/// the forum's `DecisionOutcome::action_str` in `nostr-bbs-core`
/// `governance.rs`), at decision and at supersession intake
/// (an action is signed text, and before only its emptiness was
/// checked, so a roster signer's `approve\u{1f}approve` could pass as three
/// approvals in the chain rule's path). The refusal is malformed, naming the
/// action.
pub fn check_contract_action(action: &str) -> Result<(), DecisionRefusal> {
    if DECISION_ACTIONS.contains(&action) {
        Ok(())
    } else {
        Err(DecisionRefusal::Malformed(format!(
            "'{}' is not a decision the contract allows ({})",
            action.escape_default(),
            DECISION_ACTIONS.join(", ")
        )))
    }
}

/// The tags and content of an unsigned kind-31403, built exactly as the
/// control centre builds it (`client/src/features/control-center/governance/signedDecision.ts`
/// `buildDecisionTemplate`): tags `["d", case]`, `["e", request id]`; content
/// the canonical JSON (the forum crate's [`canonical_json_string`], sorted
/// keys, compact) of `action`, `case_id`, `iri` when there is one, and the
/// human's `reasoning` verbatim. Refuses what that builder refuses, except the
/// rationale rule, which the ingest applies at the request's effective tier.
pub fn decision_template(
    case_id: &str,
    request_event_id: &str,
    action: &str,
    reasoning: &str,
    iri: Option<&str>,
) -> Result<(Vec<Vec<String>>, String), DecisionRefusal> {
    let case_id = case_id.trim();
    if case_id.is_empty() {
        return Err(DecisionRefusal::Malformed(
            "the decision names no case".into(),
        ));
    }
    if !crate::uri::is_pubkey_hex(request_event_id) {
        return Err(DecisionRefusal::BindingMismatch(
            "this case has no signed request to answer, so a decision on it cannot be signed"
                .into(),
        ));
    }
    check_contract_action(action)?;
    let mut content = serde_json::json!({
        "action": action,
        "case_id": case_id,
        "reasoning": reasoning,
    });
    if let Some(iri) = iri {
        content["iri"] = serde_json::json!(iri);
    }
    Ok((
        vec![
            vec!["d".to_string(), case_id.to_string()],
            vec!["e".to_string(), request_event_id.to_string()],
        ],
        nostr_bbs_core::governance::canonical_json_string(&content),
    ))
}

/// The custodial guard (owner rulings, 2026-12-20). A decision whose signer is
/// a custodial (agent-held) roster entry may not answer a proposal unless that
/// proposal was signed by a key the roster lists as a HUMAN's own: any other
/// proposer (a custodial roster key, one of `agent_keys` such as this
/// service's own agent key, or any key the roster does not list) is treated as
/// an agent, so the approval would have no human signer anywhere. It is
/// refused unless `policy` allows agent-only sign-off; when it is allowed the
/// decision is admitted and marked `no_human_signer`, so it is recorded, shown
/// and listed as such. A human approver, or a custodial one answering a
/// human's own proposal, is unaffected.
///
/// Until the independent review of 2026-12-21 only a custodial roster key or
/// an agent key counted as an agent here, so a custodial key holder could sign
/// a proposal with a fresh key and approve it as if a human had proposed it.
pub fn custodial_guard(
    mut verified: VerifiedDecision,
    roster: &ApproverRoster,
    agent_keys: &BTreeSet<String>,
    policy: &AgentOnlyPolicy,
) -> Result<VerifiedDecision, DecisionRefusal> {
    if verified.approver_label != ApproverLabel::Custodial {
        return Ok(verified);
    }
    let proposer = verified.request_signer.to_ascii_lowercase();
    let human_proposal =
        !agent_keys.contains(&proposer) && roster.label_of(&proposer) == Some(ApproverLabel::Human);
    if human_proposal {
        return Ok(verified);
    }
    if !policy.allowed {
        return Err(DecisionRefusal::AgentOnlySignoff);
    }
    verified.no_human_signer = true;
    Ok(verified)
}

#[cfg(test)]
pub(crate) mod test_support {
    //! Signing helpers for tests: real keys, real signatures, via the
    //! `nostr` crate already in the tree.
    use nostr_bbs_core::event::NostrEvent;
    use nostr_sdk::prelude::*;

    /// Sign an event with `keys` and return it in the forum crate's shape.
    pub fn sign(keys: &Keys, kind: u16, tags: Vec<Vec<String>>, content: &str) -> NostrEvent {
        let tags: Vec<Tag> = tags
            .into_iter()
            .map(|t| Tag::parse(t).expect("valid tag"))
            .collect();
        let event = EventBuilder::new(Kind::Custom(kind), content)
            .tags(tags)
            .sign_with_keys(keys)
            .expect("sign");
        serde_json::from_str(&event.as_json()).expect("forum event shape")
    }

    /// A signed 31402 for `case_id`. Each call carries a fresh serial in its
    /// fields, so two requests signed in the same second are distinct events.
    pub fn request(agent: &Keys, case_id: &str) -> NostrEvent {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        sign(
            agent,
            31402,
            vec![vec!["d".into(), case_id.into()]],
            &format!(
                r#"{{"fields":{{"serial":{serial},"term":"Golden example"}},"reasoning":"three notes agree","context_url":null}}"#
            ),
        )
    }

    /// A real [`super::VerifiedDecision`] on `case_id`: `agent` signs the
    /// request, `decider` (on the roster with `label`) the decision; the
    /// custodial guard runs with agent-only sign-off allowed.
    pub fn verified(
        agent: &Keys,
        decider: &Keys,
        label: super::ApproverLabel,
        case_id: &str,
        action: &str,
    ) -> super::VerifiedDecision {
        let req = request(agent, case_id);
        let dec = decision(decider, case_id, &req.id, action);
        let entry = match label {
            super::ApproverLabel::Human => decider.public_key().to_hex(),
            super::ApproverLabel::Custodial => {
                format!("{}:custodial", decider.public_key().to_hex())
            }
        };
        let roster = super::ApproverRoster::parse(&entry).unwrap();
        let v = super::verify_signed_decision(case_id, &dec, &req, &roster).unwrap();
        super::custodial_guard(
            v,
            &roster,
            &[agent.public_key().to_hex()].into_iter().collect(),
            &super::AgentOnlyPolicy {
                allowed: true,
                production: false,
                overridden: false,
            },
        )
        .unwrap()
    }

    /// A signed 31403 answering `request`.
    pub fn decision(human: &Keys, case_id: &str, request_id: &str, action: &str) -> NostrEvent {
        sign(
            human,
            31403,
            vec![
                vec!["d".into(), case_id.into()],
                vec!["e".into(), request_id.into()],
            ],
            &serde_json::json!({
                "action": action,
                "reasoning": "Checked the cited sources; the definition holds as written.",
            })
            .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use nostr_sdk::prelude::Keys;

    const CASE: &str = "vc-elev-golden";

    #[test]
    fn a_high_tier_request_needs_the_humans_own_rationale() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let roster = ApproverRoster::parse(&human.public_key().to_hex()).unwrap();
        let req = sign(
            &agent,
            31402,
            vec![
                vec!["d".into(), CASE.into()],
                vec!["risk-tier".into(), "high".into()],
            ],
            r#"{"fields":{}}"#,
        );
        let decide = |reasoning: &str| {
            sign(
                &human,
                31403,
                vec![
                    vec!["d".into(), CASE.into()],
                    vec!["e".into(), req.id.clone()],
                ],
                &serde_json::json!({ "action": "approve", "reasoning": reasoning }).to_string(),
            )
        };
        let short = verify_signed_decision(CASE, &decide("looks fine"), &req, &roster);
        assert_eq!(short.unwrap_err().code(), "rationale_required");
        let ok = verify_signed_decision(
            CASE,
            &decide("Checked the cited sources; the definition holds."),
            &req,
            &roster,
        );
        assert!(ok.is_ok());
        // An untiered request (one raised by voice, or opened before
        // elevations declared a tier) takes the default tier: no rationale is
        // demanded of it.
        let plain = request(&agent, CASE);
        let dec = sign(
            &human,
            31403,
            vec![
                vec!["d".into(), CASE.into()],
                vec!["e".into(), plain.id.clone()],
            ],
            r#"{"action":"approve"}"#,
        );
        assert!(verify_signed_decision(CASE, &dec, &plain, &roster).is_ok());
    }

    fn roster_of(keys: &[&Keys]) -> ApproverRoster {
        let raw: Vec<String> = keys.iter().map(|k| k.public_key().to_hex()).collect();
        ApproverRoster::parse(&raw.join(",")).unwrap()
    }

    #[test]
    fn roster_is_empty_by_default_and_fails_closed_on_a_typo() {
        assert!(ApproverRoster::parse("").unwrap().is_empty());
        assert!(ApproverRoster::parse("  , ").unwrap().is_empty());
        let a = "a".repeat(64);
        let b = format!("did:nostr:{}", "B".repeat(64));
        let roster = ApproverRoster::parse(&format!("{a}, {b}\n")).unwrap();
        assert_eq!(roster.len(), 2);
        assert!(roster.contains(&"A".repeat(64)));
        assert!(roster.contains(&"b".repeat(64)));
        assert!(ApproverRoster::parse(&format!("{a},not-a-key")).is_err());
    }

    // --- Roster labels and the custodial guard (owner rulings, 2026-12-20) --

    fn npub(keys: &Keys) -> String {
        use nostr_sdk::prelude::ToBech32;
        keys.public_key().to_bech32().unwrap()
    }

    #[test]
    fn hex_npub_and_did_entries_parse_with_their_labels() {
        let (a, b, c, d) = (
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
        );
        let raw = format!(
            "{} {}, did:nostr:{}:custodial\n{}:CUSTODIAL",
            a.public_key().to_hex().to_ascii_uppercase(),
            npub(&b),
            c.public_key().to_hex(),
            npub(&d),
        );
        let roster = ApproverRoster::parse(&raw).unwrap();
        assert_eq!(roster.len(), 4);
        assert_eq!(roster.custodial_len(), 2);
        assert_eq!(
            roster.label_of(&a.public_key().to_hex()),
            Some(ApproverLabel::Human)
        );
        assert_eq!(
            roster.label_of(&b.public_key().to_hex()),
            Some(ApproverLabel::Human)
        );
        assert!(roster.is_custodial(&c.public_key().to_hex()));
        assert!(roster.is_custodial(&d.public_key().to_hex()));
        // The npub and hex forms of one key are the same entry.
        let same =
            ApproverRoster::parse(&format!("{} {}", npub(&a), a.public_key().to_hex())).unwrap();
        assert_eq!(same.len(), 1);
    }

    #[test]
    fn an_unknown_label_or_a_contradiction_is_refused_with_a_clear_message() {
        let k = Keys::generate().public_key().to_hex();
        let err = ApproverRoster::parse(&format!("{k}:backup")).unwrap_err();
        assert!(err.contains("unknown label 'backup'"), "{err}");
        assert!(err.contains("custodial"), "{err}");
        let err = ApproverRoster::parse(&format!("{k} {k}:custodial")).unwrap_err();
        assert!(err.contains("both as human and as custodial"), "{err}");
        assert!(ApproverRoster::parse("npub1notakey:custodial").is_err());
        assert!(ApproverRoster::parse(&format!("{k}:")).is_err());
    }

    fn labelled(human: &[&Keys], custodial: &[&Keys]) -> ApproverRoster {
        let mut raw: Vec<String> = human.iter().map(|k| k.public_key().to_hex()).collect();
        raw.extend(
            custodial
                .iter()
                .map(|k| format!("{}:custodial", k.public_key().to_hex())),
        );
        ApproverRoster::parse(&raw.join(",")).unwrap()
    }

    fn allowed() -> AgentOnlyPolicy {
        AgentOnlyPolicy::resolve(false, None, None).unwrap()
    }

    fn guarded(
        dec: &NostrEvent,
        req: &NostrEvent,
        roster: &ApproverRoster,
        agent_keys: &BTreeSet<String>,
        policy: &AgentOnlyPolicy,
    ) -> Result<VerifiedDecision, DecisionRefusal> {
        let v = verify_signed_decision(CASE, dec, req, roster)?;
        custodial_guard(v, roster, agent_keys, policy)
    }

    #[test]
    fn a_human_entry_approves_and_is_labelled_human() {
        let (agent, human, backup) = (Keys::generate(), Keys::generate(), Keys::generate());
        let roster = labelled(&[&human], &[&backup]);
        let req = request(&agent, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        let agents = BTreeSet::from([agent.public_key().to_hex()]);
        let v = guarded(&dec, &req, &roster, &agents, &AgentOnlyPolicy::refused()).unwrap();
        assert_eq!(v.approver_label, ApproverLabel::Human);
        assert!(!v.no_human_signer);
    }

    #[test]
    fn a_custodial_entry_approves_a_human_roster_keys_proposal_and_says_custodial() {
        let (human, backup) = (Keys::generate(), Keys::generate());
        let roster = labelled(&[&human], &[&backup]);
        let agents = BTreeSet::from([Keys::generate().public_key().to_hex()]);
        let req = request(&human, CASE);
        let dec = decision(&backup, CASE, &req.id, "approve");
        let v = guarded(&dec, &req, &roster, &agents, &AgentOnlyPolicy::refused()).unwrap();
        assert_eq!(v.approver_label, ApproverLabel::Custodial);
        assert!(!v.no_human_signer, "a human roster key signed the proposal");
    }

    /// Independent review, finding 1: a proposer the roster does not list as
    /// a human is an agent, whoever it is. A custodial key approving a
    /// proposal signed by a fresh key (one it may have made itself), by a
    /// third party, or by a key listed only as custodial has no human signer.
    #[test]
    fn a_custodial_entry_on_a_proposal_no_human_roster_key_signed_is_agent_only() {
        let (human, backup, fresh) = (Keys::generate(), Keys::generate(), Keys::generate());
        let roster = labelled(&[&human], &[&backup]);
        let agents = BTreeSet::new();
        let req = request(&fresh, CASE);
        let dec = decision(&backup, CASE, &req.id, "approve");
        assert_eq!(
            guarded(&dec, &req, &roster, &agents, &AgentOnlyPolicy::refused()),
            Err(DecisionRefusal::AgentOnlySignoff)
        );
        let v = guarded(&dec, &req, &roster, &agents, &allowed()).unwrap();
        assert!(v.no_human_signer, "no human signed anywhere");
        // A human roster key that is also this service's agent key is an agent.
        let agents = BTreeSet::from([human.public_key().to_hex()]);
        let req = request(&human, CASE);
        let dec = decision(&backup, CASE, &req.id, "approve");
        assert_eq!(
            guarded(&dec, &req, &roster, &agents, &AgentOnlyPolicy::refused()),
            Err(DecisionRefusal::AgentOnlySignoff)
        );
        // The human approving the fresh key's proposal is unaffected.
        let req = request(&fresh, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        let v = guarded(
            &dec,
            &req,
            &roster,
            &BTreeSet::new(),
            &AgentOnlyPolicy::refused(),
        )
        .unwrap();
        assert_eq!(v.approver_label, ApproverLabel::Human);
        assert!(!v.no_human_signer);
    }

    #[test]
    fn a_custodial_entry_on_an_agents_proposal_is_refused_by_policy_and_marked_when_allowed() {
        let (human, backup, other_backup, service) = (
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
        );
        let roster = labelled(&[&human], &[&backup, &other_backup]);
        let agents = BTreeSet::from([service.public_key().to_hex()]);
        // Proposals signed by another custodial key and by the service's own
        // agent key: no human anywhere.
        for proposer in [&other_backup, &service] {
            let req = request(proposer, CASE);
            let dec = decision(&backup, CASE, &req.id, "approve");
            assert_eq!(
                guarded(&dec, &req, &roster, &agents, &AgentOnlyPolicy::refused()),
                Err(DecisionRefusal::AgentOnlySignoff)
            );
            let v = guarded(&dec, &req, &roster, &agents, &allowed()).unwrap();
            assert_eq!(v.approver_label, ApproverLabel::Custodial);
            assert!(v.no_human_signer);
        }
        // The human approving the same agent proposal is never affected.
        let req = request(&service, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        let v = guarded(&dec, &req, &roster, &agents, &AgentOnlyPolicy::refused()).unwrap();
        assert!(!v.no_human_signer);
        // And the existing rule stands: a custodial key may not approve its
        // own proposal, whatever the policy.
        let req = request(&backup, CASE);
        let dec = decision(&backup, CASE, &req.id, "approve");
        assert_eq!(
            guarded(&dec, &req, &roster, &agents, &allowed()),
            Err(DecisionRefusal::SelfApproval)
        );
    }

    #[test]
    fn agent_only_signoff_follows_the_profile_and_the_override() {
        // Development: allowed by default, refusable by setting.
        let dev = AgentOnlyPolicy::resolve(false, None, None).unwrap();
        assert!(dev.allowed && !dev.production && !dev.overridden);
        assert!(
            !AgentOnlyPolicy::resolve(false, Some("0"), None)
                .unwrap()
                .allowed
        );
        assert!(
            !AgentOnlyPolicy::resolve(false, Some("off"), None)
                .unwrap()
                .allowed
        );
        // Production: refused by default.
        let prod = AgentOnlyPolicy::resolve(true, None, None).unwrap();
        assert!(!prod.allowed && prod.production);
        assert!(
            !AgentOnlyPolicy::resolve(true, Some("false"), None)
                .unwrap()
                .allowed
        );
        // Production with the override on needs the named acknowledgement.
        let err = AgentOnlyPolicy::resolve(true, Some("1"), None).unwrap_err();
        assert!(err.contains(AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV), "{err}");
        assert!(AgentOnlyPolicy::resolve(true, Some("1"), Some("0")).is_err());
        let acked = AgentOnlyPolicy::resolve(true, Some("true"), Some("1")).unwrap();
        assert!(acked.allowed && acked.production && acked.overridden);
        // A value that is not a switch is refused.
        assert!(AgentOnlyPolicy::resolve(false, Some("maybe"), None).is_err());
    }

    fn env_of<'a>(pairs: &'a [(&'a str, String)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn startup_states_agent_only_signoff_in_development_and_refuses_it_unacknowledged_in_production(
    ) {
        let backup = Keys::generate().public_key().to_hex();
        let roster = (DECISION_APPROVERS_ENV, format!("{backup}:custodial"));

        // Development: starts, and says once that agent-only sign-off is on.
        let check = startup_check(false, env_of(&[roster.clone()])).unwrap();
        assert_eq!(check.roster.custodial_len(), 1);
        let line = check.policy.startup_notice().expect("a development notice");
        assert!(
            line.contains("ENABLED (development profile default)"),
            "{line}"
        );
        assert!(line.contains("/api/broker/decisions/agent-only"), "{line}");
        // Turned off in development: nothing to say.
        let off = (ALLOW_AGENT_ONLY_SIGNOFF_ENV, "0".to_string());
        let check = startup_check(false, env_of(&[roster.clone(), off])).unwrap();
        assert_eq!(check.policy.startup_notice(), None);

        // Production default: starts, refused, nothing to say.
        let check = startup_check(true, env_of(&[roster.clone()])).unwrap();
        assert!(!check.policy.allowed);
        assert_eq!(check.policy.startup_notice(), None);
        // Production with the override and no acknowledgement: refused.
        let on = (ALLOW_AGENT_ONLY_SIGNOFF_ENV, "1".to_string());
        let err = startup_check(true, env_of(&[roster.clone(), on.clone()])).unwrap_err();
        assert!(err.contains("Refusing to start"), "{err}");
        // With it: starts, and the notice says production.
        let ack = (AGENT_ONLY_SIGNOFF_PRODUCTION_ACK_ENV, "1".to_string());
        let check = startup_check(true, env_of(&[roster.clone(), on, ack])).unwrap();
        assert!(check
            .policy
            .startup_notice()
            .unwrap()
            .contains("production profile"));

        // An unknown roster label refuses start-up in either profile.
        let bad = (DECISION_APPROVERS_ENV, format!("{backup}:deputy"));
        for production in [false, true] {
            let err = startup_check(production, env_of(&[bad.clone()])).unwrap_err();
            assert!(err.contains("unknown label 'deputy'"), "{err}");
        }
    }

    /// Reproduce the control centre's golden decision (its own fixture,
    /// written by `signedDecision.ts`) and the forum contract's golden 31403:
    /// same tags, same content bytes, same NIP-01 id.
    #[test]
    fn the_template_matches_the_control_centre_and_the_contract_byte_for_byte() {
        use nostr_sdk::prelude::{EventBuilder, Kind, PublicKey, Tag, Timestamp};
        let check = |golden: &serde_json::Value, iri: Option<&str>| {
            let content: serde_json::Value =
                serde_json::from_str(golden["content"].as_str().unwrap()).unwrap();
            let (tags, body) = decision_template(
                golden["tags"][0][1].as_str().unwrap(),
                golden["tags"][1][1].as_str().unwrap(),
                content["action"].as_str().unwrap(),
                content["reasoning"].as_str().unwrap(),
                iri,
            )
            .unwrap();
            assert_eq!(body, golden["content"].as_str().unwrap());
            assert_eq!(serde_json::json!(tags), golden["tags"]);
            let mut unsigned = EventBuilder::new(Kind::Custom(31403), body)
                .tags(tags.into_iter().map(|t| Tag::parse(t).unwrap()))
                .custom_created_at(Timestamp::from(golden["created_at"].as_u64().unwrap()))
                .build(PublicKey::from_hex(golden["pubkey"].as_str().unwrap()).unwrap());
            assert_eq!(unsigned.id().to_hex(), golden["id"].as_str().unwrap());
        };
        let client: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/client/src/features/control-center/governance/__fixtures__/client-signed-decision.json"
        )))
        .unwrap();
        check(&client["body"]["signed_decision"], None);
        let contract: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/governance-contract-v1/31403-action-response.json"
        )))
        .unwrap();
        check(&contract, Some("urn:ngm:class:golden-example"));

        assert!(decision_template("c", "nope", "approve", "", None).is_err());
        assert!(decision_template("c", &"a".repeat(64), "rubber-stamp", "", None).is_err());
        assert!(decision_template(" ", &"a".repeat(64), "approve", "", None).is_err());
    }

    /// The forum's two supersession vectors: after expiry a superseding
    /// decision is taken only if it rejects. An expiry that cannot be read is
    /// treated as passed.
    #[test]
    fn a_supersession_signed_after_the_proposal_expired_may_only_reject() {
        let file: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/governance-contract-v1/expired-proposal-vectors.json"
        )))
        .unwrap();
        let event =
            |v: &serde_json::Value| -> NostrEvent { serde_json::from_value(v.clone()).unwrap() };
        let request = event(&file["request"]);
        let case_id = extract_d_tag(&request.tags).unwrap();
        let mut seen = 0;
        for vector in file["vectors"].as_array().unwrap() {
            let sup = event(&vector["event"]);
            let Some(target) = supersedes_target(&sup.tags) else {
                continue;
            };
            if sup.kind != KIND_ACTION_RESPONSE {
                continue;
            }
            seen += 1;
            let roster = ApproverRoster::parse(&sup.pubkey).unwrap();
            let superseded = SupersededDecision {
                case_id: case_id.to_string(),
                event_id: target.to_string(),
                signer: Some(sup.pubkey.clone()),
                created_at: Some(request.created_at),
                request_signer: Some(request.pubkey.clone()),
            };
            let check = |expiry| {
                verify_signed_supersession(
                    case_id,
                    &sup,
                    &superseded,
                    &roster,
                    &BTreeSet::new(),
                    &AgentOnlyPolicy::refused(),
                    DecisionChannel::ForumRelay,
                    None,
                    expiry,
                    sup.created_at,
                )
                .map(|_| ())
                .map_err(|refusal| refusal.code())
            };
            let want = if vector["admitted"].as_bool().unwrap() {
                Ok(())
            } else {
                Err("decision_proposal_expired")
            };
            let at = vector["stale_after"].as_i64().unwrap();
            assert_eq!(check(ProposalExpiry::At(at)), want, "{}", vector["name"]);
            assert_eq!(
                check(ProposalExpiry::Unreadable),
                want,
                "{}",
                vector["name"]
            );
            assert_eq!(check(ProposalExpiry::Never), Ok(()), "{}", vector["name"]);
        }
        assert_eq!(seen, 2);
    }

    /// The forum's own vectors for a proposal's expiry: every first-order
    /// decision it refuses as late is refused here, and every one it takes is
    /// verified.
    #[test]
    fn a_decision_signed_after_the_proposal_expired_is_refused_as_the_forum_refuses_it() {
        let file: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/governance-contract-v1/expired-proposal-vectors.json"
        )))
        .unwrap();
        let event =
            |v: &serde_json::Value| -> NostrEvent { serde_json::from_value(v.clone()).unwrap() };
        let request = event(&file["request"]);
        let case_id = extract_d_tag(&request.tags).unwrap();
        let mut seen = (0, 0);
        for vector in file["vectors"].as_array().unwrap() {
            let decision = event(&vector["event"]);
            // Appeals are not VisionClaw's to admit, supersessions have their
            // own admission, and a case with no expiry has another request.
            if decision.kind != KIND_ACTION_RESPONSE
                || supersedes_target(&decision.tags).is_some()
                || vector["stale_after"].is_null()
            {
                continue;
            }
            let roster = ApproverRoster::parse(&decision.pubkey).unwrap();
            let got = verify_signed_decision(case_id, &decision, &request, &roster);
            if vector["admitted"].as_bool().unwrap() {
                got.unwrap_or_else(|e| panic!("{}: {}", vector["name"], e.message()));
                seen.0 += 1;
            } else {
                let refused = got.expect_err("a late decision was admitted");
                assert_eq!(refused.code(), "decision_proposal_expired");
                seen.1 += 1;
            }
        }
        assert_eq!(seen, (2, 2), "the vectors this reads have changed");
    }

    /// An action outside the contract's vocabulary
    /// ([`DECISION_ACTIONS`], the forum's `DecisionOutcome::action_str`) is
    /// refused at decision intake and at supersession intake, as malformed,
    /// with the action named; every action in the vocabulary is admitted.
    #[test]
    fn r8_n4_actions_outside_the_contract_vocabulary_are_refused_at_both_intakes() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let roster = roster_of(&[&human]);
        let req = request(&agent, CASE);
        let target = SupersededDecision {
            case_id: CASE.into(),
            event_id: "a".repeat(64),
            signer: Some(human.public_key().to_hex()),
            created_at: Some(1_000),
            request_signer: Some(agent.public_key().to_hex()),
        };
        let agents: BTreeSet<String> = [agent.public_key().to_hex()].into_iter().collect();
        let sup = |action: &str| {
            sign(
                &human,
                31403,
                vec![
                    vec!["d".into(), CASE.into()],
                    vec![
                        "e".into(),
                        target.event_id.clone(),
                        "".into(),
                        "supersedes".into(),
                    ],
                ],
                &serde_json::json!({ "action": action, "reasoning": "second look" }).to_string(),
            )
        };
        let supersede = |action: &str| {
            let ev = sup(action);
            let now = ev.created_at;
            verify_signed_supersession(
                CASE,
                &ev,
                &target,
                &roster,
                &agents,
                &AgentOnlyPolicy::refused(),
                DecisionChannel::ForumRelay,
                None,
                ProposalExpiry::Never,
                now,
            )
        };
        for bad in [
            "approve\u{1f}approve",
            "accept",
            "approved",
            "Approve",
            "rubber-stamp",
        ] {
            let e =
                verify_signed_decision(CASE, &decision(&human, CASE, &req.id, bad), &req, &roster)
                    .expect_err(bad);
            assert_eq!(e.code(), "decision_malformed", "{bad}");
            assert!(
                e.message().contains("not a decision the contract allows"),
                "{bad}: {}",
                e.message()
            );
            let e = supersede(bad).expect_err(bad);
            assert_eq!(e.code(), "decision_malformed", "{bad}");
        }
        for ok in DECISION_ACTIONS {
            assert!(
                verify_signed_decision(CASE, &decision(&human, CASE, &req.id, ok), &req, &roster)
                    .is_ok(),
                "{ok}"
            );
            assert!(supersede(ok).is_ok(), "{ok}");
        }
    }

    /// Finding 3: supersession authority as the forum contract states it.
    #[test]
    fn supersession_authority_follows_the_forum_contract() {
        let (agent, original, admin, backup) = (
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
            Keys::generate(),
        );
        let roster = ApproverRoster::parse(&format!(
            "{},{},{}:custodial",
            original.public_key().to_hex(),
            admin.public_key().to_hex(),
            backup.public_key().to_hex()
        ))
        .unwrap();
        let target = SupersededDecision {
            case_id: CASE.into(),
            event_id: "a".repeat(64),
            signer: Some(original.public_key().to_hex()),
            created_at: Some(1_000),
            request_signer: Some(agent.public_key().to_hex()),
        };
        let agents: BTreeSet<String> = [agent.public_key().to_hex()].into_iter().collect();
        let refused = AgentOnlyPolicy::refused();
        let sup = |k: &Keys, target_id: &str| {
            sign(
                k,
                31403,
                vec![
                    vec!["d".into(), CASE.into()],
                    vec!["e".into(), target_id.into(), "".into(), "supersedes".into()],
                ],
                r#"{"action":"reject","reasoning":"withdrawn"}"#,
            )
        };
        let now = sup(&original, &target.event_id).created_at;
        let check = |ev: &NostrEvent, channel| {
            verify_signed_supersession(
                CASE,
                ev,
                &target,
                &roster,
                &agents,
                &refused,
                channel,
                None,
                ProposalExpiry::Never,
                now,
            )
        };
        // The original signer, on any channel.
        for channel in [DecisionChannel::Direct, DecisionChannel::ForumRelay] {
            let v = check(&sup(&original, &target.event_id), channel).unwrap();
            assert_eq!(v.authority, SupersessionAuthority::OriginalSigner);
        }
        // Another roster key: only as relayed by the forum, which checked the role.
        let other = sup(&admin, &target.event_id);
        assert_eq!(
            check(&other, DecisionChannel::Direct).unwrap_err().code(),
            "decision_supersession_unauthorised"
        );
        assert_eq!(
            check(&other, DecisionChannel::ForumRelay)
                .unwrap()
                .authority,
            SupersessionAuthority::ForumHigherRole
        );
        // Off the roster, a custodial key on an agent's case (agent-only),
        // another target, a future date: refused.
        assert_eq!(
            check(
                &sup(&Keys::generate(), &target.event_id),
                DecisionChannel::ForumRelay
            )
            .unwrap_err(),
            DecisionRefusal::NotOnRoster
        );
        assert_eq!(
            check(&sup(&backup, &target.event_id), DecisionChannel::ForumRelay).unwrap_err(),
            DecisionRefusal::AgentOnlySignoff
        );
        assert_eq!(
            check(
                &sup(&original, &"b".repeat(64)),
                DecisionChannel::ForumRelay
            )
            .unwrap_err()
            .code(),
            "decision_binding_mismatch"
        );
        let late = verify_signed_supersession(
            CASE,
            &sup(&original, &target.event_id),
            &target,
            &roster,
            &agents,
            &refused,
            DecisionChannel::ForumRelay,
            None,
            ProposalExpiry::Never,
            now - FUTURE_SKEW_SECS - 1,
        );
        assert_eq!(late.unwrap_err().code(), "decision_future_dated");
    }

    #[test]
    fn the_startup_line_names_the_profile_its_input_and_the_agent_only_state() {
        use crate::config::security_profile::ProductionDetermination;
        let dev = ProductionDetermination {
            production: false,
            from: "build debug/dev-auth, NODE_ENV=development".into(),
        };
        let line = profile_line(&dev, &AgentOnlyPolicy::resolve(false, None, None).unwrap());
        assert_eq!(
            line,
            "decision profile: development (from build debug/dev-auth, NODE_ENV=development); \
             agent-only sign-off ON (profile default)"
        );
        let prod = ProductionDetermination {
            production: true,
            from: "VISIONCLAW_SECURITY_PROFILE=single-tenant".into(),
        };
        let line = profile_line(&prod, &AgentOnlyPolicy::resolve(true, None, None).unwrap());
        assert!(line.starts_with(
            "decision profile: production (from VISIONCLAW_SECURITY_PROFILE=single-tenant)"
        ));
        assert!(
            line.ends_with("agent-only sign-off OFF (profile default)"),
            "{line}"
        );
    }

    #[test]
    fn a_roster_human_decision_bound_to_the_request_verifies() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        let v = verify_signed_decision(CASE, &dec, &req, &roster_of(&[&human])).unwrap();
        assert_eq!(v.signer, human.public_key().to_hex());
        assert_eq!(v.action, "approve");
        assert_eq!(v.event_id, dec.id);
        assert_eq!(v.request_event_id, req.id);
        assert_eq!(v.request_signer, agent.public_key().to_hex());
    }

    #[test]
    fn a_wrong_signature_is_refused() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let mut dec = decision(&human, CASE, &req.id, "approve");
        // Valid shape, wrong bytes: flip the last signature nibble.
        let last = if dec.sig.ends_with('0') { "1" } else { "0" };
        dec.sig.replace_range(dec.sig.len() - 1.., last);
        let err = verify_signed_decision(CASE, &dec, &req, &roster_of(&[&human])).unwrap_err();
        assert!(matches!(err, DecisionRefusal::BadSignature(_)), "{err}");

        // Content changed after signing: the recomputed id no longer matches.
        let mut tampered = decision(&human, CASE, &req.id, "approve");
        tampered.content = tampered.content.replace("approve", "reject");
        let err = verify_signed_decision(CASE, &tampered, &req, &roster_of(&[&human])).unwrap_err();
        assert!(matches!(err, DecisionRefusal::BadSignature(_)), "{err}");

        // A forged request is refused too.
        let mut forged = request(&agent, CASE);
        forged.content = r#"{"fields":{"term":"something else"}}"#.into();
        let dec = decision(&human, CASE, &forged.id, "approve");
        let err = verify_signed_decision(CASE, &dec, &forged, &roster_of(&[&human])).unwrap_err();
        assert!(matches!(err, DecisionRefusal::BadSignature(_)), "{err}");
    }

    #[test]
    fn a_signer_not_on_the_roster_is_refused() {
        let (agent, human, other) = (Keys::generate(), Keys::generate(), Keys::generate());
        let req = request(&agent, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        assert_eq!(
            verify_signed_decision(CASE, &dec, &req, &roster_of(&[&other])),
            Err(DecisionRefusal::NotOnRoster)
        );
        assert_eq!(
            verify_signed_decision(CASE, &dec, &req, &ApproverRoster::default()),
            Err(DecisionRefusal::NotOnRoster),
            "the default roster admits nobody"
        );
    }

    #[test]
    fn the_proposals_own_signer_cannot_approve_it() {
        let agent = Keys::generate();
        let req = request(&agent, CASE);
        let dec = decision(&agent, CASE, &req.id, "approve");
        assert_eq!(
            verify_signed_decision(CASE, &dec, &req, &roster_of(&[&agent])),
            Err(DecisionRefusal::SelfApproval)
        );
    }

    #[test]
    fn a_binding_mismatch_is_refused() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let roster = roster_of(&[&human]);
        let req = request(&agent, CASE);
        let other_req = request(&agent, CASE);

        // Route names a different case.
        let dec = decision(&human, CASE, &req.id, "approve");
        assert!(matches!(
            verify_signed_decision("vc-elev-other", &dec, &req, &roster),
            Err(DecisionRefusal::BindingMismatch(_))
        ));
        // Decision answers a different request.
        let dec = decision(&human, CASE, &other_req.id, "approve");
        assert!(matches!(
            verify_signed_decision(CASE, &dec, &req, &roster),
            Err(DecisionRefusal::BindingMismatch(_))
        ));
        // Decision's d differs from the request's d.
        let dec = decision(&human, "vc-elev-other", &req.id, "approve");
        assert!(matches!(
            verify_signed_decision(CASE, &dec, &req, &roster),
            Err(DecisionRefusal::BindingMismatch(_))
        ));
        // No e tag, and two conflicting e tags.
        let bare = sign(
            &human,
            31403,
            vec![vec!["d".into(), CASE.into()]],
            r#"{"action":"approve","reasoning":"x"}"#,
        );
        assert!(matches!(
            verify_signed_decision(CASE, &bare, &req, &roster),
            Err(DecisionRefusal::BindingMismatch(_))
        ));
        let two = sign(
            &human,
            31403,
            vec![
                vec!["d".into(), CASE.into()],
                vec!["e".into(), req.id.clone()],
                vec!["e".into(), other_req.id.clone()],
            ],
            r#"{"action":"approve","reasoning":"x"}"#,
        );
        assert!(matches!(
            verify_signed_decision(CASE, &two, &req, &roster),
            Err(DecisionRefusal::BindingMismatch(_))
        ));
    }

    #[test]
    fn wrong_kinds_and_empty_actions_are_malformed() {
        let (agent, human) = (Keys::generate(), Keys::generate());
        let roster = roster_of(&[&human]);
        let req = request(&agent, CASE);
        let dec = decision(&human, CASE, &req.id, "approve");
        assert!(matches!(
            verify_signed_decision(CASE, &req, &req, &roster),
            Err(DecisionRefusal::Malformed(_))
        ));
        assert!(matches!(
            verify_signed_decision(CASE, &dec, &dec, &roster),
            Err(DecisionRefusal::Malformed(_))
        ));
        let blank = decision(&human, CASE, &req.id, "  ");
        assert!(matches!(
            verify_signed_decision(CASE, &blank, &req, &roster),
            Err(DecisionRefusal::Malformed(_))
        ));
        assert!(parse_event(&serde_json::json!({"kind": 31403}), "decision").is_err());
    }
}
