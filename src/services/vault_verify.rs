//! `vault verify`'s check of the signed events a page's stamp cites
//! (VisionClaw ADR-2234).
//!
//! `vault apply` writes into the page a `verified` stamp citing the decision
//! (kind 31403), the proposal (kind 31402), the case, the prior page's
//! digest the proposal committed to, and the whole page's digest. Offline,
//! `vault verify` can establish only that such a stamp is consistent with the
//! page (`vault::verify`); that is still a claim. This module establishes the
//! rest from the signed events, read the way `vault apply` reads them before
//! it writes (the forum's decisions API and relay, through
//! [`forum_confirmation::read_forum_view`] and
//! [`forum_confirmation::verify_forum_view`], the admission
//! [`admit_signed_decision`]), or from a directory of signed events:
//!
//! * the cited proposal exists, verifies, is a kind-31402 for the case, and
//!   its content hashes to the case's digest and commits to the stamp's
//!   base and to this page;
//! * the forum's chain for the case verifies link by link and is admitted
//!   under VisionClaw's roster (`VISIONCLAW_DECISION_APPROVERS`) with
//!   custodial sign-off refused;
//! * the outcome in force is an approval, every link approval-class, and the
//!   stamp's decision is a link of that chain (the last one, or an earlier one
//!   that later approvals confirmed);
//! * that decision's signer is a human roster key, and is the stamp's
//!   decider.
//!
//! What it returns ([`Backing`]) is what the page must be made from: `vault
//! verify` makes the signed change again from the prior page and compares
//! (`vault::verify`). Backed events alone say nothing about the page's
//! content.
//!
//! A directory of events shows only what it holds: a later supersession
//! that is not in it cannot be seen, so "in force" from a directory means "in
//! force among the events supplied", and the verdict's source says so.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nostr_bbs_core::event::NostrEvent;
use vault_core::apply::{bind_request, Citation, DecisionStamp};
use vault_core::verify::{Backing, NotBacked, Reason};

use crate::adapters::sqlite_enrichment_repository::EnrichmentProposal;
use crate::handlers::enrichment_proposals_handler::{admit_signed_decision, DecisionAuthority};
use crate::services::acsp::forum_confirmation::{
    self, decision_id_for_event, FailureClass, ForumDecisionRow, ForumFailure, ForumHealth,
    ForumReader, LiveForum,
};
use crate::services::signed_decision::{
    supersedes_target, AgentOnlyPolicy, ApproverLabel, ApproverRoster, DECIDED_AFTER_EXPIRY,
    EXPIRED_CODE,
};
use crate::services::vault_apply::rfc3339;
use crate::utils::log_filter::{origin, origins_only};

/// What a stamp that is not backed by the signed events says to a reader.
const REFUTED: &str = "the signed events do not back its stamp";
const UNANSWERED: &str = "the forum could not be asked; run it again later";
const MISSING: &str = "the signed events its stamp cites are not held there";
const SIGNER_UNKNOWN: &str =
    "a signer is not on the list of approvers (VISIONCLAW_DECISION_APPROVERS)";

fn refuted(why: impl Into<String>) -> NotBacked {
    NotBacked::Refuted(Reason::new(REFUTED, why))
}

fn unanswered(why: impl Into<String>) -> NotBacked {
    NotBacked::Unanswered(Reason::new(UNANSWERED, why))
}

fn missing(why: impl Into<String>) -> NotBacked {
    NotBacked::Missing(Reason::new(MISSING, why))
}

/// What `f`, the reason the decisions on a case do not verify, says of a
/// stamp.
fn of_failure(f: &ForumFailure, why: String) -> NotBacked {
    match f.class {
        FailureClass::Unreachable
        | FailureClass::NotConfigured
        | FailureClass::NotYetConsistent => unanswered(why),
        FailureClass::NotHeld => missing(why),
        _ if f.why.starts_with("the forum holds no decision")
            || f.why.contains("without the first-order decision") =>
        {
            missing(why)
        }
        FailureClass::Disagreement if f.why.contains(EXPIRED_CODE) => {
            NotBacked::Refuted(Reason::new(DECIDED_AFTER_EXPIRY, why))
        }
        FailureClass::Disagreement | FailureClass::InvalidResponse => refuted(why),
    }
}

/// A forum, or what stands for one, that also serves the request a stamp
/// cites.
pub(crate) trait EventReader: ForumReader {
    /// The signed event `id`, or `None` when it is not held.
    async fn signed_event(&self, id: &str) -> Result<Option<NostrEvent>, String>;
}

impl EventReader for LiveForum {
    async fn signed_event(&self, id: &str) -> Result<Option<NostrEvent>, String> {
        self.event_by_id(id).await
    }
}

impl EventReader for DirectoryForum {
    async fn signed_event(&self, id: &str) -> Result<Option<NostrEvent>, String> {
        Ok(self.by_id(id))
    }
}

/// Where the signed events come from.
#[derive(Debug, Clone)]
pub enum EventSource {
    /// The forum: its decisions API (`FORUM_API_URL`, NIP-98) and its relay.
    Forum {
        /// The API origin (validated as `vault apply` validates it).
        api: Option<String>,
        /// The relay's websocket URL.
        relay_url: String,
        /// The key the NIP-98 tokens are signed with (any key the forum
        /// accepts a token from; a fresh one when `None`).
        secret_hex: Option<String>,
    },
    /// A directory of signed events: `*.json` files, each one event or an
    /// array of events.
    Directory(PathBuf),
}

/// The signed events of a directory, as the forum would serve them.
pub(crate) struct DirectoryForum {
    events: Vec<NostrEvent>,
}

impl DirectoryForum {
    /// Read every `*.json` file under `dir` (not following links).
    pub(crate) fn load(dir: &Path) -> Result<Self, String> {
        let mut events = Vec::new();
        let entries = std::fs::read_dir(dir)
            .map_err(|e| format!("events directory {}: {e}", dir.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json")
                || !entry.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let value: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| format!("{}: not JSON: {e}", path.display()))?;
            let items = match value {
                serde_json::Value::Array(a) => a,
                other => vec![other],
            };
            for item in items {
                let e: NostrEvent = serde_json::from_value(item)
                    .map_err(|e| format!("{}: not a signed event: {e}", path.display()))?;
                if !events
                    .iter()
                    .any(|x: &NostrEvent| x.id.eq_ignore_ascii_case(&e.id))
                {
                    events.push(e);
                }
            }
        }
        Ok(Self { events })
    }

    fn decisions(&self, case_id: &str) -> Vec<&NostrEvent> {
        self.events
            .iter()
            .filter(|e| {
                e.kind == nostr_bbs_core::governance::KIND_ACTION_RESPONSE
                    && nostr_bbs_core::governance::extract_d_tag(&e.tags) == Some(case_id)
            })
            .collect()
    }

    fn by_id(&self, id: &str) -> Option<NostrEvent> {
        self.events
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(id))
            .cloned()
    }
}

impl ForumReader for DirectoryForum {
    async fn decisions_page(
        &self,
        case_id: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ForumDecisionRow>, ForumFailure> {
        let mut decisions = self.decisions(case_id);
        decisions.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        let successor: HashMap<String, String> = decisions
            .iter()
            .filter_map(|e| {
                supersedes_target(&e.tags)
                    .map(|t| (decision_id_for_event(t), decision_id_for_event(&e.id)))
            })
            .collect();
        Ok(decisions
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|e| {
                let id = decision_id_for_event(&e.id);
                ForumDecisionRow {
                    decision_id: id.clone(),
                    case_id: case_id.to_string(),
                    outcome: serde_json::from_str::<serde_json::Value>(&e.content)
                        .ok()
                        .and_then(|v| v.get("action").and_then(|a| a.as_str()).map(str::to_string))
                        .unwrap_or_default(),
                    broker_pubkey: Some(e.pubkey.clone()),
                    prior_decision_id: supersedes_target(&e.tags).map(decision_id_for_event),
                    superseded_by: successor.get(&id).cloned(),
                    signed_event: serde_json::to_value(e).ok(),
                }
            })
            .collect())
    }

    async fn case_events(&self, case_id: &str) -> Result<Vec<NostrEvent>, String> {
        Ok(self.decisions(case_id).into_iter().cloned().collect())
    }
}

enum Reader {
    Live {
        forum: LiveForum,
        relay: nostr_sdk::Client,
    },
    Directory(DirectoryForum),
}

/// Checks a stamp's signed events against one [`EventSource`].
pub struct VaultVerifier {
    reader: Reader,
    roster: ApproverRoster,
    source: String,
}

impl VaultVerifier {
    /// Connect to `source`. The roster is VisionClaw's
    /// (`VISIONCLAW_DECISION_APPROVERS`); without one no decision can be
    /// checked.
    ///
    /// # Errors
    /// No roster, an unusable key, relay URL or events directory.
    pub async fn connect(source: EventSource) -> Result<Self, String> {
        Self::connect_with(source, ApproverRoster::from_env()).await
    }

    /// [`Self::connect`] with the roster given.
    ///
    /// # Errors
    /// As [`Self::connect`].
    pub async fn connect_with(source: EventSource, roster: ApproverRoster) -> Result<Self, String> {
        if roster.is_empty() {
            return Err(format!(
                "{} is not set: no decision can be checked against VisionClaw's roster",
                crate::services::signed_decision::DECISION_APPROVERS_ENV
            ));
        }
        let (reader, source) = match source {
            EventSource::Directory(dir) => (
                Reader::Directory(DirectoryForum::load(&dir)?),
                format!(
                    "the events in {} (in force among those events only: a later supersession not among them is not \
                     seen)",
                    dir.display()
                ),
            ),
            EventSource::Forum { api, relay_url, secret_hex } => {
                let keys = match secret_hex {
                    Some(s) => nostr_sdk::Keys::parse(s.trim()).map_err(|e| format!("signing key: {e}"))?,
                    None => nostr_sdk::Keys::generate(),
                };
                let relay = nostr_sdk::Client::new(keys.clone());
                relay.add_relay(relay_url.as_str()).await.map_err(|e| format!("relay {}: {}", origin(&relay_url), origins_only(&e.to_string())))?;
                relay.connect().await;
                relay.wait_for_connection(forum_confirmation::FORUM_REQUEST_TIMEOUT).await;
                let http = forum_confirmation::forum_http_client()?;
                let forum = LiveForum::new(api.as_deref(), http, keys.secret_key().to_secret_bytes(), relay.clone(), ForumHealth::default());
                if let Err(why) = &forum.api {
                    return Err(why.clone());
                }
                let label = format!("the forum at {} and the relay {}", origin(forum.api.as_deref().unwrap_or_default()), origin(&relay_url));
                (Reader::Live { forum, relay }, label)
            }
        };
        Ok(Self {
            reader,
            roster,
            source,
        })
    }

    /// Disconnect from the relay, if any.
    pub async fn close(self) {
        if let Reader::Live { relay, .. } = self.reader {
            relay.disconnect().await;
        }
    }

    /// Check `stamp`, a decision stamp of page `page_id`. `Ok` is
    /// what the page must have been made from.
    ///
    /// # Errors
    /// Why the signed events do not back the stamp.
    pub async fn check(&self, page_id: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked> {
        match &self.reader {
            Reader::Directory(d) => {
                check_stamp(d, &self.roster, &self.source, page_id, stamp).await
            }
            Reader::Live { forum, .. } => {
                check_stamp(forum, &self.roster, &self.source, page_id, stamp).await
            }
        }
    }
}

/// [`VaultVerifier::check`] against `reader`, under the approvers `roster`;
/// `vault apply` asks its own forum with it before it writes.
pub(crate) async fn check_stamp(
    reader: &impl EventReader,
    roster: &ApproverRoster,
    source: &str,
    page_id: &str,
    stamp: &DecisionStamp,
) -> Result<Backing, NotBacked> {
    let case_id = stamp
        .case
        .as_deref()
        .ok_or_else(|| refuted("the stamp names no case"))?;
    let request_id = stamp
        .proposal
        .as_deref()
        .ok_or_else(|| refuted("the stamp names no proposal"))?;
    // The proposal.
    let request = reader
        .signed_event(request_id)
        .await
        .map_err(|e| {
            unanswered(format!(
                "the proposal {request_id} could not be fetched: {e}"
            ))
        })?
        .ok_or_else(|| {
            missing(format!(
                "the proposal {request_id} the stamp cites is not found"
            ))
        })?;
    nostr_bbs_core::event::verify_event_strict(&request)
        .map_err(|e| refuted(format!("the proposal {request_id} does not verify: {e}")))?;
    if request.kind != nostr_bbs_core::governance::KIND_ACTION_REQUEST
        || nostr_bbs_core::governance::extract_d_tag(&request.tags) != Some(case_id)
    {
        return Err(refuted(format!(
            "the proposal {request_id} is not a kind-31402 for case {case_id}"
        )));
    }
    let proposal = bind_request(case_id, &request.content)
        .map_err(|r| refuted(format!("the proposal does not bind: {r}")))?;
    if proposal.page != page_id {
        return Err(NotBacked::Refuted(Reason {
            other_page: Some(proposal.page),
            ..Reason::new(REFUTED, "the proposal is for another page, not this page")
        }));
    }
    if proposal.base != stamp.base {
        return Err(refuted(
            "the stamp's base is not the prior page the proposal committed to",
        ));
    }
    // The decision chain, admitted as `vault apply` admits it.
    let view = forum_confirmation::read_forum_view(reader, case_id)
        .await
        .map_err(|f| {
            of_failure(
                &f,
                format!("the forum's decisions on {case_id} could not be read: {f}"),
            )
        })?;
    let authority = DecisionAuthority {
        roster: roster.clone(),
        agent_keys: [request.pubkey.to_ascii_lowercase()].into_iter().collect(),
        policy: AgentOnlyPolicy::refused(),
        now_s: crate::handlers::enrichment_proposals_handler::now_s(),
    };
    let stored = EnrichmentProposal {
        case_id: case_id.to_string(),
        category: Some(crate::services::vault_apply::VAULT_CASE_CATEGORY.to_string()),
        source_iri: Some(proposal.iri.clone()),
        proposal_json: serde_json::json!({
            "proposal": proposal,
            "request_event_id": request.id.to_ascii_lowercase(),
        }),
        status: "approved".to_string(),
        created_at: 0,
        updated_at: 0,
    };
    // The decisions the forum itself holds.
    let served: Vec<NostrEvent> = view
        .rows
        .iter()
        .filter_map(|r| r.signed_event.clone())
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect();
    let label = |e: &NostrEvent| roster.label_of(&e.pubkey.to_ascii_lowercase());
    let admit_root = |ev: &NostrEvent| {
        admit_signed_decision(
            case_id,
            ev,
            Some(request.clone()),
            Some(&stored),
            |_| None,
            &authority,
        )
        .map(|v| forum_confirmation::AdmittedRoot {
            action: v.action,
            signer: v.signer,
            created_at: v.created_at,
            request_signer: v.request_signer,
        })
        .map_err(|r| {
            format!(
                "the decision {} is not admissible: {} {}",
                ev.id, r.code, r.error
            )
        })
    };
    let chain =
        forum_confirmation::verify_forum_view(case_id, &view, &admit_root, &authority, &stored)
            .map_err(|f| {
                let why = format!("the decisions on {case_id} do not verify: {f}");
                // A signer who has left the list (or a list that is wrong) is not
                // a forgery: it is not known who that was.
                match (
                    of_failure(&f, why.clone()),
                    served.iter().find(|e| label(e).is_none()),
                ) {
                    (NotBacked::Refuted(_), Some(e)) => NotBacked::SignerUnknown(Reason::new(
                        SIGNER_UNKNOWN,
                        format!("the decision {} is signed by {}: {why}", e.id, e.pubkey),
                    )),
                    (other, _) => other,
                }
            })?;
    let f = &chain.in_force;
    let Some(link) = chain
        .links
        .iter()
        .find(|l| l.event_id.eq_ignore_ascii_case(&stamp.decision))
    else {
        return Err(refuted(format!(
            "the decision in force on {case_id} is {}, and the stamp's {} is not on its chain",
            f.event_id, stamp.decision
        )));
    };
    let relayed = view.relay.clone().unwrap_or_default();
    let event = |id: &str| {
        served
            .iter()
            .chain(&relayed)
            .chain(&chain.supersessions)
            .find(|e| e.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| missing(format!("the decision {id} was not among the events read")))
    };
    for id in [&f.event_id, &stamp.decision] {
        let e = event(id)?;
        if label(e) != Some(ApproverLabel::Human) {
            return Err(refuted(format!(
                "the decision {id} is signed by {}, which is not a human roster key",
                e.pubkey
            )));
        }
    }
    let decision = event(&stamp.decision)?;
    let decider = decision.pubkey.to_ascii_lowercase();
    if stamp.by != format!("{}{decider}", vault_core::principal::DID_NOSTR) {
        return Err(refuted(format!(
            "the stamp names decider {}, but the decision is signed by {decider}",
            stamp.by
        )));
    }
    let backing = Backing {
        source: source.to_string(),
        citation: Citation {
            case_id: case_id.to_string(),
            proposal_event_id: request.id.to_ascii_lowercase(),
            proposal_signed_at: rfc3339(request.created_at),
            decision_event_id: decision.id.to_ascii_lowercase(),
            decision_signed_at: rfc3339(decision.created_at),
            decider,
            human: true,
        },
        proposal,
    };
    // When every link is an approval, a page applied under one that a later
    // approval superseded still stands.
    if f.permits_application() {
        return Ok(backing);
    }
    let why = format!(
        "the outcome in force on {case_id} is '{}' ({}, after {} supersession(s)), not an approval in force",
        f.outcome, f.event_id, f.depth
    );
    Err(if f.rule.approves(&link.action) {
        NotBacked::Overturned(Reason::new(REFUTED, why), Box::new(backing))
    } else {
        refuted(why)
    })
}

#[cfg(test)]
mod tests {
    //! The verifier against a directory of signed events: the events of a
    //! case `vault apply` applied, written as a person would save them.
    use nostr_sdk::prelude::*;
    use vault_core::apply::{apply_promotion, case_id_for, decision_stamps, page_digest, Citation};
    use vault_core::proposal::{Level, PatchProposal};

    use super::*;

    const BEFORE: &str = "---\ntype: Class\nquality: 0.35\n---\nbody\n";

    fn human() -> Keys {
        Keys::parse("7f3b6c1a2d4e5f60718293a4b5c6d7e8f90112233445566778899aabbccddeef").unwrap()
    }

    fn json(e: &Event) -> serde_json::Value {
        serde_json::from_str(&e.as_json()).unwrap()
    }

    /// Item 4b: VERIFIED from the events that back the stamp; INVALID when
    /// the directory also holds a rejection superseding the approval, or when
    /// the decider is not a human roster key.
    #[tokio::test]
    async fn a_stamp_is_verified_from_its_signed_events() {
        let dir = tempfile::tempdir().unwrap();
        let proposer = Keys::generate();
        let diff = "--- a/Golden\n+++ b/Golden\n@@ -1,5 +1,5 @@\n ---\n type: Class\n-quality: 0.35\n+quality: 0.55\n ---\n body\n";
        let now = Timestamp::now().as_u64();
        let mut p = PatchProposal::new(
            Level::Content,
            "urn:x:golden",
            "Golden",
            "h",
            diff,
            vec![],
            "process:vault/1.0",
            "g",
        )
        .with_base(page_digest(Some(BEFORE)));
        // In time for the decision 50 s ago, past for anything later.
        p.stale_after = Some(rfc3339(now - 45));
        let case_id = case_id_for(&p);
        let request = EventBuilder::new(Kind::Custom(31402), serde_json::to_string(&p).unwrap())
            .tags([
                Tag::identifier(&case_id),
                Tag::parse(["level", p.level.as_str()]).unwrap(),
            ])
            .custom_created_at(Timestamp::from(now - 100))
            .sign_with_keys(&proposer)
            .unwrap();
        let decide = |keys: &Keys| {
            EventBuilder::new(
                Kind::Custom(31403),
                r#"{"action":"approve","reasoning":"Checked."}"#,
            )
            .tags([Tag::identifier(&case_id), Tag::event(request.id)])
            .custom_created_at(Timestamp::from(now - 50))
            .sign_with_keys(keys)
            .unwrap()
        };
        let decision = decide(&human());
        let roster = vault_core::roster::Roster::from_yaml_str(&format!(
            "principals:\n  - did: did:nostr:{}\n    label: owner\n    kind: human\n",
            human().public_key().to_hex()
        ));
        let citation = Citation {
            case_id: case_id.clone(),
            proposal_event_id: request.id.to_hex(),
            proposal_signed_at: rfc3339(now - 100),
            decision_event_id: decision.id.to_hex(),
            decision_signed_at: rfc3339(now - 50),
            decider: human().public_key().to_hex(),
            human: true,
        };
        let text = apply_promotion("Golden", Some(BEFORE), &p, &citation, &roster)
            .unwrap()
            .text;
        let stamp = decision_stamps(&text).unwrap().pop().unwrap();
        std::fs::write(
            dir.path().join("events.json"),
            serde_json::json!([json(&request), json(&decision)]).to_string(),
        )
        .unwrap();
        let approvers = ApproverRoster::parse(&human().public_key().to_hex()).unwrap();
        let v = VaultVerifier::connect_with(
            EventSource::Directory(dir.path().to_path_buf()),
            approvers.clone(),
        )
        .await
        .unwrap();
        let backing = v.check("Golden", &stamp).await.unwrap();
        assert!(
            backing.source.contains("in force among those events only"),
            "{}",
            backing.source
        );
        assert_eq!((&backing.proposal, &backing.citation), (&p, &citation));
        let Err(NotBacked::Refuted(other)) = v.check("Other", &stamp).await else {
            panic!()
        };
        assert!(
            other.detail.contains("another page") && !other.detail.contains("Golden"),
            "{other:?}"
        );
        assert_eq!(other.other_page.as_deref(), Some("Golden"));

        // A rejection superseding the approval: not in force.
        let reject = EventBuilder::new(
            Kind::Custom(31403),
            r#"{"action":"reject","reasoning":"Withdrawn."}"#,
        )
        .tags([
            Tag::identifier(&case_id),
            Tag::parse(["e", &decision.id.to_hex(), "", "supersedes"]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(now - 40))
        .sign_with_keys(&human())
        .unwrap();
        std::fs::write(dir.path().join("later.json"), json(&reject).to_string()).unwrap();
        let v = VaultVerifier::connect_with(
            EventSource::Directory(dir.path().to_path_buf()),
            approvers.clone(),
        )
        .await
        .unwrap();
        let Err(NotBacked::Overturned(why, was)) = v.check("Golden", &stamp).await else {
            panic!()
        };
        assert!(why.detail.contains("not an approval in force"), "{why:?}");
        assert_eq!((&was.proposal, &was.citation), (&p, &citation));

        // An approval superseding it after the proposal expired: said so, and
        // not as a forged or withdrawn decision.
        let late = EventBuilder::new(
            Kind::Custom(31403),
            r#"{"action":"approve","reasoning":"Checked again."}"#,
        )
        .tags([
            Tag::identifier(&case_id),
            Tag::parse(["e", &decision.id.to_hex(), "", "supersedes"]).unwrap(),
        ])
        .custom_created_at(Timestamp::from(now - 40))
        .sign_with_keys(&human())
        .unwrap();
        std::fs::write(dir.path().join("later.json"), json(&late).to_string()).unwrap();
        let v = VaultVerifier::connect_with(
            EventSource::Directory(dir.path().to_path_buf()),
            approvers.clone(),
        )
        .await
        .unwrap();
        let Err(NotBacked::Refuted(why)) = v.check("Golden", &stamp).await else {
            panic!()
        };
        assert_eq!(why.kind, DECIDED_AFTER_EXPIRY, "{why:?}");

        // A decider VisionClaw's roster does not hold: who it was is unknown.
        std::fs::remove_file(dir.path().join("later.json")).unwrap();
        let other = ApproverRoster::parse(&Keys::generate().public_key().to_hex()).unwrap();
        let v =
            VaultVerifier::connect_with(EventSource::Directory(dir.path().to_path_buf()), other)
                .await
                .unwrap();
        assert!(matches!(
            v.check("Golden", &stamp).await,
            Err(NotBacked::SignerUnknown(_))
        ));

        // The decision is lost, and then every event.
        let connect = || {
            VaultVerifier::connect_with(
                EventSource::Directory(dir.path().to_path_buf()),
                approvers.clone(),
            )
        };
        for left in [serde_json::json!([json(&request)]), serde_json::json!([])] {
            std::fs::write(dir.path().join("events.json"), left.to_string()).unwrap();
            let got = connect().await.unwrap().check("Golden", &stamp).await;
            assert!(matches!(got, Err(NotBacked::Missing(_))), "{got:?}");
        }
    }
}
