//! [`PatchProposal`] — contract C4, the payload of a forum 31402
//! `ActionRequest`.
//!
//! The invariant the whole governance loop rests on: **a proposal with a
//! non-empty `blockers` list is never posted.** `vault propose` runs Whelk and
//! the conflict detector first, collects everything they find, and emits the
//! proposal with its blockers so the refusal is auditable — but it does not
//! publish it.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::promotion::Blocker;

/// The namespace a **grouped** proposal's own subject IRI is minted in:
/// `urn:ngm:proposal:<slug of its title>`. A grouped proposal is one decision
/// over many pages, so its subject is the decision, not any one page.
pub const PROPOSAL_NAMESPACE: &str = "urn:ngm:proposal:";

/// How far-reaching a proposal is. Schema-level changes are floored at risk
/// tier High by the panel operator (decision Q7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// A change to one page's content.
    Content,
    /// A change to the vocabulary or to the taxonomy's shape.
    Schema,
    /// A withdrawal.
    Demotion,
}

impl Level {
    /// The tag value used on the 31402 `level` tag.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Content => "content",
            Self::Schema => "schema",
            Self::Demotion => "demotion",
        }
    }

    /// `true` when the panel must floor this proposal at risk tier High.
    #[must_use]
    pub fn floors_tier_high(self) -> bool {
        matches!(self, Self::Schema)
    }
}

impl std::str::FromStr for Level {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "content" => Ok(Self::Content),
            "schema" => Ok(Self::Schema),
            "demotion" => Ok(Self::Demotion),
            other => Err(format!(
                "unknown level {other:?}; expected content, schema or demotion"
            )),
        }
    }
}

/// Whether a proposal changes pages that exist or brings a new one into being.
///
/// An **elevation** — a `working/` note promoted to a new knowledge Class — is
/// a creation: its diff is against `/dev/null`, and the apply side writes a new
/// file rather than editing one (`vault create`, not `vault edit`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProposalKind {
    /// Every page the proposal names already exists.
    #[default]
    Amend,
    /// At least one page the proposal names does not exist yet; the diff's
    /// `--- /dev/null` headers say which.
    Create,
}

impl ProposalKind {
    /// The JSON and tag value.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Amend => "amend",
            Self::Create => "create",
        }
    }
}

/// The C4 JSON document.
///
/// Field order is the contract's order, and the struct is serialised with
/// `preserve_order` maps nowhere in sight, so the JSON is stable across runs —
/// which matters because [`PatchProposal::digest`] hashes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchProposal {
    /// Content, schema or demotion.
    pub level: Level,
    /// Amend existing pages, or create a new one. Absent in a proposal
    /// serialised before creation existed, which was always an amendment.
    #[serde(default)]
    pub kind: ProposalKind,
    /// The subject's stable IRI. For a grouped proposal, the proposal's own
    /// IRI in [`PROPOSAL_NAMESPACE`].
    pub iri: String,
    /// The subject's page id. A grouped proposal has no single page, so this
    /// repeats its [`PatchProposal::iri`]; [`PatchProposal::pages`] lists the
    /// pages it changes.
    pub page: String,
    /// What the proposer believes and why. Free text, shown to the human.
    pub hypothesis: String,
    /// A unified diff of the page's frontmatter.
    pub diff: String,
    /// `sha256:<hex>` over level, iri, page, hypothesis and diff.
    pub digest: String,
    /// Automatic refusals. Non-empty means the proposal is not posted.
    ///
    /// Blockers are **deltas**: a conflict, validation error or
    /// unsatisfiable class present after the change and absent before it.
    pub blockers: Vec<Blocker>,
    /// Findings on the pages this proposal touches that already existed
    /// before it. Informational only — they never stop a post, because a
    /// proposal cannot be held responsible for a defect it did not introduce.
    #[serde(default)]
    pub preexisting: Vec<Blocker>,
    /// The proposing actor, e.g. `process:vault/1.0`.
    pub proposer: String,
    /// The build generation the proposal was computed against.
    pub generation: String,
    /// Only in proposals signed before the owner dropped expiries
    /// (2026-12-28): the RFC 3339 instant after which the forum refuses an
    /// approval, read from the signed request. No new proposal carries one,
    /// and a request without it never expires. Left out when empty: the forum
    /// refuses a `null` it cannot read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_after: Option<String>,
    /// Every page this proposal changes, sorted, including the subject.
    ///
    /// A single-page proposal holds exactly `[page]`. A **grouped** proposal
    /// holds all of them, and `diff` is then a multi-file unified diff.
    ///
    /// Grouping exists because the two largest decisions in the corpus are not
    /// expressible one page at a time: folding `domain: ai` into
    /// `artificial-intelligence` touches 513 pages and the journal base-copy
    /// choice touches 125. Filing those as 513 and 125 separate content
    /// proposals would put a *schema*-shaped decision through the content tier
    /// 638 times, and a human would be asked to sign the same judgement over and
    /// over with no way to accept or reject it as one thing.
    #[serde(default)]
    pub pages: Vec<String>,
    /// What the change does to the corpus's consequences under the RDFS
    /// rule table (ADR-2147): how many conclusions it adds or removes, by
    /// predicate, with examples. Informational — a non-conservative change is
    /// shown to the human, never refused by it. Absent in a proposal computed
    /// before certificates existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consequences: Option<ConsequenceDelta>,
    /// What the page looked like when the change was proposed: the digest of
    /// the WHOLE prior page ([`crate::apply::page_digest`]: `sha256:<hex>`
    /// over its bytes, or `absent` for a creation). Inside the digest, so the
    /// case id commits to it; `vault apply` refuses (`STALE`) a page whose
    /// digest differs in any byte. Absent in a
    /// grouped proposal, and in one made before the binding existed (which
    /// `vault apply` refuses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// What `vault verify` said of the page when a change whose diff shows the
    /// whole of it was proposed (`vault propose --whole-page`). Its signer is
    /// sent every line, and nothing in the diff says which of them no signed
    /// change made. Inside the digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_check: Option<PageCheck>,
    /// The characters in the diff and the hypothesis that a reader does not see
    /// ([`hidden_characters`]). Inside the digest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_characters: Vec<String>,
}

/// What was known of a page when a change that shows the whole of it was
/// proposed, in the words its signer reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageCheck {
    /// The verdict's label ([`crate::verify::Verdict::label`]).
    pub verdict: String,
    /// Its reason, if it gives one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Decisions on this page that git history holds and the page does not:
    /// signing this change leaves them out for good, unless they were
    /// overturned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions_not_on_the_page: Vec<String>,
    /// What [`PageCheck::changed_since`] compares the page with.
    pub compared_with: String,
    /// Every line taken from (`-`) or added to (`+`) the page since then, that
    /// no signed change made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_since: Vec<String>,
}

/// The characters in `text` that are not shown, or change how the text around
/// them is shown: each kind once, with how many there are and the first line it
/// is on. A tab, a line feed, and a carriage return before one are not named;
/// nor is the selector that gives an emoji its colour.
#[must_use]
pub fn hidden_characters(what: &str, text: &str) -> Vec<String> {
    let mut found: std::collections::BTreeMap<char, (usize, usize)> =
        std::collections::BTreeMap::new();
    let mut line = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let hidden = match c {
            '\n' => {
                line += 1;
                false
            }
            '\t' | '\u{fe0f}' => false,
            '\r' => chars.peek() != Some(&'\n'),
            c => is_hidden(c),
        };
        if hidden {
            found.entry(c).or_insert((0, line)).0 += 1;
        }
    }
    found
        .into_iter()
        .map(|(c, (count, line))| {
            format!(
                "U+{:04X} in the {what}: {count}, first on line {line}",
                u32::from(c)
            )
        })
        .collect()
}

/// Unicode's default-ignorable, bidirectional and other blank characters, and
/// the controls.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffc}' | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
}

pub use rdfs_certificate::{
    ConsequenceDelta, CONSERVATIVE, NOT_CONSERVATIVE, RULE_TABLE as CONSEQUENCE_RULE_TABLE,
};

impl PatchProposal {
    /// Assemble a proposal and compute its digest.
    ///
    /// Nothing is read from the clock, so the whole type stays deterministic
    /// and testable. The proposal carries no expiry.
    ///
    /// The parameters are the fields of contract C4 minus those this
    /// constructor derives or leaves empty; collapsing them into a builder would hide the
    /// contract rather than express it.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        level: Level,
        iri: impl Into<String>,
        page: impl Into<String>,
        hypothesis: impl Into<String>,
        diff: impl Into<String>,
        blockers: Vec<Blocker>,
        proposer: impl Into<String>,
        generation: impl Into<String>,
    ) -> Self {
        let (iri, page) = (iri.into(), page.into());
        let (hypothesis, diff) = (hypothesis.into(), diff.into());
        let digest = Self::compute_digest(level, &iri, &page, &hypothesis, &diff);
        Self {
            level,
            kind: ProposalKind::Amend,
            iri,
            pages: vec![page.clone()],
            page,
            hypothesis,
            diff,
            digest,
            blockers,
            preexisting: Vec::new(),
            consequences: None,
            base: None,
            page_check: None,
            hidden_characters: Vec::new(),
            proposer: proposer.into(),
            generation: generation.into(),
            stale_after: None,
        }
    }

    /// Assemble a **grouped** proposal: one decision over `pages`, whose
    /// subject is the decision itself — `iri` and `page` are both
    /// `urn:ngm:proposal:<slug of title>`, and `pages` is the sorted,
    /// deduplicated set of pages changed.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn grouped(
        level: Level,
        title: &str,
        hypothesis: impl Into<String>,
        diff: impl Into<String>,
        blockers: Vec<Blocker>,
        proposer: impl Into<String>,
        generation: impl Into<String>,
        pages: impl IntoIterator<Item = String>,
    ) -> Self {
        let iri = format!("{PROPOSAL_NAMESPACE}{}", crate::slug::slugify(title));
        let mut pages: Vec<String> = pages.into_iter().collect();
        pages.sort();
        pages.dedup();
        let (hypothesis, diff) = (hypothesis.into(), diff.into());
        let digest = Self::compute_digest_grouped(level, &iri, &iri, &hypothesis, &diff, &pages);
        Self {
            level,
            kind: ProposalKind::Amend,
            page: iri.clone(),
            iri,
            hypothesis,
            diff,
            digest,
            blockers,
            preexisting: Vec::new(),
            consequences: None,
            base: None,
            page_check: None,
            hidden_characters: Vec::new(),
            proposer: proposer.into(),
            generation: generation.into(),
            stale_after: None,
            pages,
        }
    }

    /// Attach the informational pre-existing findings. They are outside the
    /// digest and never affect [`PatchProposal::is_postable`].
    #[must_use]
    pub fn with_preexisting(mut self, preexisting: Vec<Blocker>) -> Self {
        self.preexisting = preexisting;
        self
    }

    /// Attach the consequence delta (ADR-2147).
    #[must_use]
    pub fn with_consequences(mut self, consequences: ConsequenceDelta) -> Self {
        self.consequences = Some(consequences);
        self
    }

    /// Mark the proposal as a creation (or back to an amendment), recomputing
    /// the digest.
    ///
    /// The kind is folded into the digest only for a creation, so every
    /// amendment's digest — its 31402 `d` tag and case id — is byte-for-byte
    /// what it was before creation existed.
    #[must_use]
    pub fn with_kind(mut self, kind: ProposalKind) -> Self {
        self.kind = kind;
        self.digest = self.recompute_digest();
        self
    }

    /// Bind the proposal to the page it was made against (`base`, the
    /// [`crate::apply::page_digest`] of the whole prior page, or `absent`),
    /// recomputing the digest.
    #[must_use]
    pub fn with_base(mut self, base: impl Into<String>) -> Self {
        self.base = Some(base.into());
        self.digest = self.recompute_digest();
        self
    }

    /// Say what was known of the page ([`PatchProposal::page_check`]),
    /// recomputing the digest.
    #[must_use]
    pub fn with_page_check(mut self, check: PageCheck) -> Self {
        self.page_check = Some(check);
        self.digest = self.recompute_digest();
        self
    }

    /// The hidden characters this proposal's signer has to be told of.
    #[must_use]
    pub fn find_hidden_characters(&self) -> Vec<String> {
        let mut found = hidden_characters("diff", &self.diff);
        found.extend(hidden_characters("hypothesis", &self.hypothesis));
        found
    }

    /// Name the hidden characters ([`PatchProposal::hidden_characters`]),
    /// recomputing the digest.
    #[must_use]
    pub fn with_hidden_characters(mut self) -> Self {
        self.hidden_characters = self.find_hidden_characters();
        self.digest = self.recompute_digest();
        self
    }

    /// The digest over this proposal's own fields (what `digest` must equal).
    /// What the signer is told of the page is folded in only when there is
    /// something to tell, so every other proposal hashes as it always has.
    #[must_use]
    pub fn recompute_digest(&self) -> String {
        let change = self.digest_of_the_change();
        if self.page_check.is_none() && self.hidden_characters.is_empty() {
            return change;
        }
        // The fields in their order, each preceded by its length.
        let mut h = Sha256::new();
        let mut part = |text: &str| {
            h.update(text.len().to_string());
            h.update(b":");
            h.update(text.as_bytes());
        };
        part(&change);
        for found in &self.hidden_characters {
            part("hidden");
            part(found);
        }
        if let Some(check) = &self.page_check {
            part("page-check");
            part(&check.verdict);
            part(&check.reason);
            part(&check.compared_with);
            for decision in &check.decisions_not_on_the_page {
                part("decision");
                part(decision);
            }
            for line in &check.changed_since {
                part("line");
                part(line);
            }
        }
        format!("sha256:{}", hex::encode(h.finalize()))
    }

    fn digest_of_the_change(&self) -> String {
        Self::compute_digest_full(
            self.level,
            self.kind,
            &self.iri,
            &self.page,
            &self.hypothesis,
            &self.diff,
            &self.pages,
            self.base.as_deref(),
        )
    }

    /// Declare the full page set of a **grouped** proposal, recomputing the
    /// digest.
    ///
    /// The subject is kept at the head of [`PatchProposal::page`] — it is what
    /// names the case — and `pages` becomes the whole set, sorted and
    /// deduplicated.
    #[must_use]
    pub fn with_pages(mut self, pages: impl IntoIterator<Item = String>) -> Self {
        let mut pages: Vec<String> = pages.into_iter().collect();
        pages.sort();
        pages.dedup();
        if !pages.contains(&self.page) {
            pages.push(self.page.clone());
            pages.sort();
        }
        self.pages = pages;
        self.digest = self.recompute_digest();
        self
    }

    /// `true` when the proposal changes more than its subject.
    #[must_use]
    pub fn is_grouped(&self) -> bool {
        self.pages.len() > 1
    }

    /// `sha256:<hex>` over the semantic fields, newline-separated.
    ///
    /// `blockers`, `proposer`, `generation` and `stale_after` are deliberately
    /// *outside* the digest: the same proposed change must hash identically
    /// whoever proposes it and whenever, so a re-proposal after a blocker is
    /// cleared lands on the same case id.
    #[must_use]
    pub fn compute_digest(
        level: Level,
        iri: &str,
        page: &str,
        hypothesis: &str,
        diff: &str,
    ) -> String {
        Self::compute_digest_grouped(level, iri, page, hypothesis, diff, &[])
    }

    /// The digest, including a **grouped** proposal's page set.
    ///
    /// The set is folded in only when it names more than the subject, so a
    /// single-page proposal's digest — and therefore its 31402 `d` tag and its
    /// case id — is exactly what it was before grouping existed. A grouped
    /// proposal must hash differently from a single-page one over the same
    /// subject, or two genuinely different decisions would share a case.
    #[must_use]
    pub fn compute_digest_grouped(
        level: Level,
        iri: &str,
        page: &str,
        hypothesis: &str,
        diff: &str,
        pages: &[String],
    ) -> String {
        Self::compute_digest_of_kind(
            level,
            ProposalKind::Amend,
            iri,
            page,
            hypothesis,
            diff,
            pages,
        )
    }

    /// The digest, including the proposal's [`ProposalKind`].
    ///
    /// An amendment hashes exactly as [`PatchProposal::compute_digest_grouped`]
    /// always has; a creation appends `kind:create`, so a creation never shares
    /// a case with an amendment over the same subject.
    #[must_use]
    pub fn compute_digest_of_kind(
        level: Level,
        kind: ProposalKind,
        iri: &str,
        page: &str,
        hypothesis: &str,
        diff: &str,
        pages: &[String],
    ) -> String {
        Self::compute_digest_full(level, kind, iri, page, hypothesis, diff, pages, None)
    }

    /// The digest, including the prior page's digest (`base`) when there is
    /// one: `base:<value>` is appended, so a proposal without a base hashes
    /// exactly as [`PatchProposal::compute_digest_of_kind`] always has.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn compute_digest_full(
        level: Level,
        kind: ProposalKind,
        iri: &str,
        page: &str,
        hypothesis: &str,
        diff: &str,
        pages: &[String],
        base: Option<&str>,
    ) -> String {
        let mut h = Sha256::new();
        for part in [level.as_str(), iri, page, hypothesis, diff] {
            h.update(part.as_bytes());
            h.update(b"\n");
        }
        if pages.len() > 1 {
            for p in pages {
                h.update(p.as_bytes());
                h.update(b"\n");
            }
        }
        if kind == ProposalKind::Create {
            h.update(b"kind:create\n");
        }
        if let Some(base) = base {
            h.update(b"base:");
            h.update(base.as_bytes());
            h.update(b"\n");
        }
        format!("sha256:{}", hex::encode(h.finalize()))
    }

    /// `true` when nothing blocks the proposal and it may be posted.
    #[must_use]
    pub fn is_postable(&self) -> bool {
        self.blockers.is_empty()
    }

    /// The bare hex digest, for use as the 31402 `d` tag.
    #[must_use]
    pub fn digest_hex(&self) -> &str {
        self.digest.strip_prefix("sha256:").unwrap_or(&self.digest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposal(blockers: Vec<Blocker>) -> PatchProposal {
        PatchProposal::new(
            Level::Content,
            "urn:ngm:class:knowledge-graph",
            "Knowledge Graph",
            "quality is understated",
            "-quality: 0.35\n+quality: 0.55\n",
            blockers,
            "process:vault/1.0",
            "visionGraph@abc1234",
        )
    }

    #[test]
    fn a_clean_proposal_is_postable() {
        assert!(proposal(vec![]).is_postable());
    }

    #[test]
    fn any_blocker_stops_the_post() {
        let p = proposal(vec![Blocker::new("WHELK_INCONSISTENT", "owl:Nothing")]);
        assert!(!p.is_postable());
    }

    #[test]
    fn the_digest_ignores_proposer_and_expiry() {
        let a = proposal(vec![]);
        let mut b = proposal(vec![Blocker::new("X", "y")]);
        b.proposer = "agent:other/9".into();
        b.stale_after = Some("2099-01-01T00:00:00Z".into());
        assert_eq!(a.digest, b.digest);
    }

    #[test]
    fn the_digest_tracks_the_diff() {
        let a = proposal(vec![]);
        let b = PatchProposal::new(
            Level::Content,
            "urn:ngm:class:knowledge-graph",
            "Knowledge Graph",
            "quality is understated",
            "-quality: 0.35\n+quality: 0.65\n",
            vec![],
            "process:vault/1.0",
            "visionGraph@abc1234",
        );
        assert_ne!(a.digest, b.digest);
    }

    #[test]
    fn digest_hex_strips_the_algorithm_prefix() {
        let p = proposal(vec![]);
        assert_eq!(p.digest_hex().len(), 64);
        assert!(!p.digest_hex().contains(':'));
    }

    #[test]
    fn a_grouped_proposal_is_its_own_subject() {
        let pages = vec!["B".to_owned(), "A".to_owned(), "B".to_owned()];
        let p = PatchProposal::grouped(
            Level::Schema,
            "Fold domain ai into artificial-intelligence",
            "one root spelled two ways",
            "diff",
            vec![],
            "process:vault/1.0",
            "visionGraph@abc",
            pages,
        );
        assert_eq!(
            p.iri,
            "urn:ngm:proposal:fold-domain-ai-into-artificial-intelligence"
        );
        assert_eq!(p.page, p.iri);
        assert_eq!(p.pages, vec!["A", "B"]);
        assert!(p.is_grouped());
    }

    #[test]
    fn preexisting_findings_never_block() {
        let p = proposal(vec![]).with_preexisting(vec![Blocker::new("SUBCLASS_CYCLE", "old")]);
        assert!(p.is_postable());
        assert_eq!(p.digest, proposal(vec![]).digest, "outside the digest");
    }

    #[test]
    fn an_amendment_digest_is_the_pre_kind_digest() {
        // Pinned: the digest of `proposal(vec![])` before `kind` existed. A
        // change here re-keys every amendment case already on the relay.
        let p = proposal(vec![]);
        assert_eq!(p.kind, ProposalKind::Amend);
        assert_eq!(p.clone().with_kind(ProposalKind::Amend).digest, p.digest);
        let mut h = Sha256::new();
        for part in [
            "content",
            "urn:ngm:class:knowledge-graph",
            "Knowledge Graph",
            "quality is understated",
            "-quality: 0.35\n+quality: 0.55\n",
        ] {
            h.update(part.as_bytes());
            h.update(b"\n");
        }
        assert_eq!(p.digest, format!("sha256:{}", hex::encode(h.finalize())));
    }

    #[test]
    fn a_creation_hashes_apart_from_an_amendment() {
        let amend = proposal(vec![]);
        let create = amend.clone().with_kind(ProposalKind::Create);
        assert_ne!(amend.digest, create.digest);
        let json = serde_json::to_value(&create).unwrap();
        assert_eq!(json["kind"], "create");
        // A proposal serialised before `kind` existed reads back as an amendment.
        let mut old = serde_json::to_value(&amend).unwrap();
        old.as_object_mut().unwrap().remove("kind");
        let back: PatchProposal = serde_json::from_value(old).unwrap();
        assert_eq!(back.kind, ProposalKind::Amend);
    }

    #[test]
    fn schema_floors_the_tier() {
        assert!(Level::Schema.floors_tier_high());
        assert!(!Level::Content.floors_tier_high());
    }

    #[test]
    fn the_c4_json_shape_is_stable() {
        let json = serde_json::to_value(proposal(vec![])).unwrap();
        for key in [
            "level",
            "kind",
            "iri",
            "page",
            "hypothesis",
            "diff",
            "digest",
            "blockers",
            "proposer",
            "generation",
        ] {
            assert!(json.get(key).is_some(), "missing {key}");
        }
        assert_eq!(json["level"], "content");
        assert_eq!(json["kind"], "amend");
        assert!(json.get("stale_after").is_none(), "{json}");
    }

    /// A proposal signed with an expiry keeps it, and its digest and case id.
    #[test]
    fn a_proposal_signed_with_an_expiry_keeps_it() {
        let p = proposal(vec![]);
        let mut json = serde_json::to_value(&p).unwrap();
        json["stale_after"] = "2026-10-06T00:00:00Z".into();
        let old: PatchProposal = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(old.stale_after.as_deref(), Some("2026-10-06T00:00:00Z"));
        assert_eq!(old.digest, old.recompute_digest());
        assert_eq!(serde_json::to_value(&old).unwrap(), json);
    }

    #[test]
    fn hidden_characters_are_named_and_ordinary_text_is_not() {
        let text = "one\ttab\r\n\u{2764}\u{fe0f} caf\u{e9}\nzero\u{200b}width\u{200b}\nlone\rreturn \u{202e}x\u{e0041}\n";
        assert_eq!(
            hidden_characters("diff", text),
            [
                "U+000D in the diff: 1, first on line 4",
                "U+200B in the diff: 2, first on line 3",
                "U+202E in the diff: 1, first on line 4",
                "U+E0041 in the diff: 1, first on line 4",
            ]
        );
    }

    /// The digest, and so the case and the signature, covers every word the
    /// signer is told; a proposal that tells nothing hashes as before.
    #[test]
    fn the_digest_covers_what_the_signer_is_told() {
        let plain = proposal(vec![]);
        assert_eq!(plain.clone().with_hidden_characters().digest, plain.digest);
        let check = PageCheck {
            verdict: "INVALID".into(),
            reason: "edited".into(),
            decisions_not_on_the_page: vec!["d".into()],
            compared_with: "v".into(),
            changed_since: vec!["-a".into(), "+b".into()],
        };
        let told = plain.clone().with_page_check(check);
        let mut digests = vec![plain.digest.clone(), told.digest.clone()];
        for change in [
            (|c| c.verdict = "VERIFIED".into()) as fn(&mut PageCheck),
            |c| c.reason.clear(),
            |c| c.decisions_not_on_the_page.clear(),
            |c| c.compared_with.clear(),
            |c| c.changed_since = vec!["-a+b".into()],
        ] {
            let mut other = told.clone();
            change(other.page_check.as_mut().unwrap());
            digests.push(other.recompute_digest());
        }
        let mut hidden = plain;
        hidden.hypothesis.push('\u{200b}');
        digests.push(hidden.recompute_digest());
        digests.push(hidden.with_hidden_characters().digest);
        let all: std::collections::HashSet<_> = digests.iter().collect();
        assert_eq!(all.len(), digests.len());
    }
}
