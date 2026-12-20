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
//!    can approve by signature until an operator names the approvers.
//!
//! The caller then binds the verified decision to the stored case, records it
//! with its `decision_event_id` (unique, so a replay is idempotent) and only
//! then writes back. A decision that arrives without a signed 31403 is recorded
//! unattributed and writes nothing back.

use std::collections::BTreeSet;

use nostr_bbs_core::event::{verify_event_strict, NostrEvent};
use nostr_bbs_core::governance::{
    check_rationale, effective_tier, extract_d_tag, extract_tag, validate_governance_event,
    RiskTier, TaskProperties, KIND_ACTION_REQUEST, KIND_ACTION_RESPONSE,
};
use serde::Deserialize;

/// Environment variable naming the humans whose signed kind-31403 decisions
/// VisionClaw accepts as attributed: a comma- or whitespace-separated list of
/// 64-character hex x-only public keys (a `did:nostr:` prefix is accepted).
///
/// Unset or empty means **nobody**: every decision is recorded unattributed and
/// nothing is written back until the operator names the approvers. A malformed
/// entry makes the whole value invalid, which also fails closed to nobody (a
/// typo must never widen who can approve).
pub const DECISION_APPROVERS_ENV: &str = "VISIONCLAW_DECISION_APPROVERS";

/// The set of humans entitled to approve by signature.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApproverRoster {
    keys: BTreeSet<String>,
}

impl ApproverRoster {
    /// Parse a roster value. Entries are separated by commas or whitespace;
    /// each must be a 64-character hex key, optionally prefixed `did:nostr:`,
    /// and is stored lowercased. Any malformed entry rejects the whole value.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut keys = BTreeSet::new();
        for entry in raw
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|e| !e.is_empty())
        {
            let key = entry.strip_prefix("did:nostr:").unwrap_or(entry);
            let key = key.to_ascii_lowercase();
            if !crate::uri::is_pubkey_hex(&key) {
                return Err(format!(
                    "{DECISION_APPROVERS_ENV}: '{entry}' is not a 64-character hex public key"
                ));
            }
            keys.insert(key);
        }
        Ok(Self { keys })
    }

    /// Read [`DECISION_APPROVERS_ENV`] from the process environment. Unset,
    /// empty or invalid all yield the empty roster; an invalid value is logged.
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
        self.keys.contains(&pubkey.to_ascii_lowercase())
    }

    /// Number of approvers configured.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// True when nobody may approve by signature.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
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
    /// The signed 31403 exactly as received, for forwarding to the forum.
    pub event: NostrEvent,
}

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
        }
    }

    /// Human-readable explanation.
    pub fn message(&self) -> String {
        match self {
            Self::Malformed(m)
            | Self::BadSignature(m)
            | Self::BindingMismatch(m)
            | Self::RationaleRequired(m) => m.clone(),
            Self::SelfApproval => {
                "the decision is signed by the key that signed the proposal it answers".into()
            }
            Self::NotOnRoster => format!(
                "the decision's signer is not on the approver roster ({DECISION_APPROVERS_ENV})"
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

    // The forum's own rationale rule at the request's effective tier: the
    // relay refuses such a decision, so it must not be applied here either.
    let tier = effective_tier(
        None,
        TaskProperties::from_tags(&request.tags).as_ref(),
        extract_tag(&request.tags, "risk-tier").map(RiskTier::parse),
        RiskTier::default(),
    );
    check_rationale(tier, &action, content.reasoning.as_deref()).map_err(|e| {
        DecisionRefusal::RationaleRequired(format!(
            "a {}-tier request needs the deciding human's own rationale: {e}",
            tier.as_str()
        ))
    })?;

    Ok(VerifiedDecision {
        case_id: case_id.to_string(),
        action,
        reasoning: content.reasoning.unwrap_or_default(),
        signer: decision.pubkey.to_ascii_lowercase(),
        event_id: decision.id.clone(),
        created_at: decision.created_at,
        request_event_id: request.id.clone(),
        request_signer: request.pubkey.to_ascii_lowercase(),
        event: decision.clone(),
    })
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
        // An untiered request (VisionClaw's own) takes the default tier: no
        // rationale is demanded of it.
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
