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
use vault_core::proposal::PatchProposal;

use crate::adapters::sqlite_enrichment_repository::EnrichmentProposal;
use crate::handlers::enrichment_proposals_handler::{admit_signed_decision, DecisionAuthority};
use crate::services::acsp::forum_confirmation::{
    self, decision_id_for_event, FailureClass, ForumDecisionRow, ForumFailure, ForumHealth,
    ForumReader, LiveForum,
};
use crate::services::signed_decision::{
    supersedes_target, AgentOnlyPolicy, ApproverLabel, ApproverRoster,
};
use crate::services::vault_apply::rfc3339;

/// The signed events behind a stamp, checked.
#[derive(Debug, Clone)]
pub struct Backing {
    /// Where the events came from.
    pub source: String,
    /// The proposal the human was shown.
    pub proposal: PatchProposal,
    /// What `vault apply` cites for it.
    pub citation: Citation,
}

/// Why the signed events do not back a stamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotBacked {
    /// The reason, naming no other page.
    pub why: String,
    /// The other page the events name, when that is the reason.
    pub other_page: Option<String>,
    /// The forum could not be asked, or has not settled: this says nothing
    /// about the page.
    pub unanswered: bool,
}

impl NotBacked {
    fn unanswered(why: String) -> Self {
        Self {
            unanswered: true,
            ..why.into()
        }
    }

    /// What `f` says of the stamp: nothing, when the forum was not heard.
    fn of(f: &ForumFailure, why: String) -> Self {
        match f.class {
            FailureClass::Unreachable
            | FailureClass::NotConfigured
            | FailureClass::NotYetConsistent => Self::unanswered(why),
            FailureClass::Disagreement | FailureClass::NotHeld | FailureClass::InvalidResponse => {
                why.into()
            }
        }
    }
}

impl From<String> for NotBacked {
    fn from(why: String) -> Self {
        Self {
            why,
            other_page: None,
            unanswered: false,
        }
    }
}

impl From<&str> for NotBacked {
    fn from(why: &str) -> Self {
        why.to_string().into()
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
                relay.add_relay(relay_url.as_str()).await.map_err(|e| format!("relay {relay_url}: {e}"))?;
                relay.connect().await;
                relay.wait_for_connection(forum_confirmation::FORUM_REQUEST_TIMEOUT).await;
                let http = forum_confirmation::forum_http_client()?;
                let forum = LiveForum::new(api.as_deref(), http, keys.secret_key().to_secret_bytes(), relay.clone(), ForumHealth::default());
                if let Err(why) = &forum.api {
                    return Err(why.clone());
                }
                let label = format!("the forum at {} and the relay {relay_url}", forum.api.as_deref().unwrap_or_default());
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

    async fn request(&self, id: &str) -> Result<Option<NostrEvent>, String> {
        match &self.reader {
            Reader::Directory(d) => Ok(d.by_id(id)),
            Reader::Live { forum, .. } => forum.event_by_id(id).await,
        }
    }

    /// Check `stamp`, a decision stamp of page `page_id`. `Ok` is
    /// what the page must have been made from; `Err` is why the stamp is
    /// invalid.
    ///
    /// # Errors
    /// Why the signed events do not back the stamp; or that the forum could not
    /// be read ([`NotBacked::unanswered`]).
    pub async fn check(&self, page_id: &str, stamp: &DecisionStamp) -> Result<Backing, NotBacked> {
        let case_id = stamp.case.as_deref().ok_or("the stamp names no case")?;
        let request_id = stamp
            .proposal
            .as_deref()
            .ok_or("the stamp names no proposal")?;
        // The proposal.
        let request = self
            .request(request_id)
            .await
            .map_err(|e| {
                NotBacked::unanswered(format!(
                    "the proposal {request_id} could not be fetched: {e}"
                ))
            })?
            .ok_or_else(|| format!("the proposal {request_id} the stamp cites is not found"))?;
        nostr_bbs_core::event::verify_event_strict(&request)
            .map_err(|e| format!("the proposal {request_id} does not verify: {e}"))?;
        if request.kind != nostr_bbs_core::governance::KIND_ACTION_REQUEST
            || nostr_bbs_core::governance::extract_d_tag(&request.tags) != Some(case_id)
        {
            return Err(format!(
                "the proposal {request_id} is not a kind-31402 for case {case_id}"
            )
            .into());
        }
        let proposal = bind_request(case_id, &request.content)
            .map_err(|r| format!("the proposal does not bind: {r}"))?;
        if proposal.page != page_id {
            return Err(NotBacked {
                why: "the proposal is for another page, not this page".into(),
                other_page: Some(proposal.page),
                unanswered: false,
            });
        }
        if proposal.base != stamp.base {
            return Err("the stamp's base is not the prior page the proposal committed to".into());
        }
        // The decision chain, admitted as `vault apply` admits it.
        let view = match &self.reader {
            Reader::Directory(d) => forum_confirmation::read_forum_view(d, case_id).await,
            Reader::Live { forum, .. } => forum_confirmation::read_forum_view(forum, case_id).await,
        }
        .map_err(|f| {
            NotBacked::of(
                &f,
                format!("the forum's decisions on {case_id} could not be read: {f}"),
            )
        })?;
        let authority = DecisionAuthority {
            roster: self.roster.clone(),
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
                    NotBacked::of(&f, format!("the decisions on {case_id} do not verify: {f}"))
                })?;
        let f = &chain.in_force;
        if !f.permits_application() {
            return Err(format!(
                "the outcome in force on {case_id} is '{}' ({}, after {} supersession(s)), not an approval in force",
                f.outcome, f.event_id, f.depth
            )
            .into());
        }
        // Every link is an approval, so a page applied under one that a later
        // approval superseded still stands.
        if !chain
            .links
            .iter()
            .any(|l| l.event_id.eq_ignore_ascii_case(&stamp.decision))
        {
            return Err(format!(
                "the decision in force on {case_id} is {}, and the stamp's {} is not on its chain",
                f.event_id, stamp.decision
            )
            .into());
        }
        let served: Vec<NostrEvent> = view
            .rows
            .iter()
            .filter_map(|r| r.signed_event.clone())
            .filter_map(|v| serde_json::from_value(v).ok())
            .chain(view.relay.clone().unwrap_or_default())
            .collect();
        let event = |id: &str| {
            served
                .iter()
                .chain(chain.supersessions.iter())
                .find(|e| e.id.eq_ignore_ascii_case(id))
                .ok_or_else(|| format!("the decision {id} was not among the events read"))
        };
        for id in [&f.event_id, &stamp.decision] {
            let signer = &event(id)?.pubkey;
            if self.roster.label_of(&signer.to_ascii_lowercase()) != Some(ApproverLabel::Human) {
                return Err(format!(
                    "the decision {id} is signed by {signer}, which is not a human roster key"
                )
                .into());
            }
        }
        let decision = event(&stamp.decision)?;
        let decider = decision.pubkey.to_ascii_lowercase();
        if stamp.by != format!("{}{decider}", vault_core::principal::DID_NOSTR) {
            return Err(format!(
                "the stamp names decider {}, but the decision is signed by {decider}",
                stamp.by
            )
            .into());
        }
        Ok(Backing {
            source: self.source.clone(),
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
        })
    }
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
        let p = PatchProposal::new(
            Level::Content,
            "urn:x:golden",
            "Golden",
            "h",
            diff,
            vec![],
            "process:vault/1.0",
            "g",
            "2027-01-01T00:00:00Z",
        )
        .with_base(page_digest(Some(BEFORE)));
        let case_id = case_id_for(&p);
        let now = Timestamp::now().as_u64();
        let request = EventBuilder::new(Kind::Custom(31402), serde_json::to_string(&p).unwrap())
            .tags([Tag::identifier(&case_id)])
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
        let other = v.check("Other", &stamp).await.unwrap_err();
        assert!(
            other.why.contains("another page") && !other.why.contains("Golden"),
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
            approvers,
        )
        .await
        .unwrap();
        let why = v.check("Golden", &stamp).await.unwrap_err();
        assert!(why.why.contains("not an approval in force"), "{why:?}");

        // A decider VisionClaw's roster does not hold: not admitted.
        std::fs::remove_file(dir.path().join("later.json")).unwrap();
        let other = ApproverRoster::parse(&Keys::generate().public_key().to_hex()).unwrap();
        let v =
            VaultVerifier::connect_with(EventSource::Directory(dir.path().to_path_buf()), other)
                .await
                .unwrap();
        assert!(v.check("Golden", &stamp).await.is_err());
    }
}
