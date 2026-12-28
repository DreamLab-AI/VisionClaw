// src/adapters/decision_elevation_store.rs
//! Durable case-state authority for ADR-050 decision elevation (ADR-2101).
//!
//! [`crate::actors::decision_elevation_actor::DecisionElevationActor`] used to
//! keep every open governance case in two in-process `HashMap`s (`pending`
//! awaiting a human decision, `elevating` awaiting a terminal git state). A
//! crash — in particular between the kind-31404 terminal publish and any local
//! bookkeeping — silently lost an open decision, and nothing on restart could
//! tell that a case had ever been opened. ADR-2006's closeout named exactly this
//! gap ("current elevation processing owns pending state"; "the durable
//! case-state authority is still not named").
//!
//! This module names it: the **same** `data/enrichment.sqlite3` store the
//! sibling [`crate::actors::elevation_actor::ElevationActor`] already writes
//! through, reached via [`SqliteEnrichmentRepository`]. Decision-elevation cases
//! are rows in `enrichment_proposals` tagged with [`CATEGORY`]; broker decisions
//! are rows in `enrichment_decisions` written by
//! [`SqliteEnrichmentRepository::record_decision`], so the ADR-2006 signed-event
//! correlation columns (`decision_event_id` / `decision_created_at_s`) and the
//! re-delivery suppression they guard come for free.
//!
//! ## Why reuse the enrichment store rather than a new table
//!
//! A decision-elevation case *is* a governance case with the same shape as an
//! enrichment case: an opaque proposal body, a fine-grained lifecycle status and
//! zero-or-more attributed decisions. Reusing the table means one backup unit
//! (`enrichment.sqlite3` is already in the required-DB manifest), one
//! single-writer connection, one migration lineage, and the ADR-2006 duplicate
//! suppression applying to both elevation paths identically. The [`CATEGORY`]
//! tag keeps the two case families disjoint on read.
//!
//! ## Lifecycle
//!
//! A decision-elevation case moves only through the one state machine,
//! [`crate::adapters::sqlite_enrichment_repository::lifecycle`], shared with
//! the class-elevation actor: `pending → approved → applying → elevating →
//! elevated | abandoned`, `applying → failed` (with the reason; a deliberate
//! retry returns it to `approved`), `pending → rejected | reviewed | expired
//! | publish_failed`, `approved → superseded`. Until the third independent
//! review (2026-12-21) this module wrote its own statuses (`published`,
//! `mark_terminal`, a read-then-upsert `mark_elevating`); rows written then
//! are read as they are (`published` reads as `elevated`).

use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::adapters::sqlite_enrichment_repository::{
    CaseState, EnrichmentProposal, Result, SqliteEnrichmentRepository,
};
use crate::services::acsp::events::ELEVATION_RISK_TIER;

/// `enrichment_proposals.category` tag marking a decision-elevation case. Read
/// paths filter on it so decision cases and enrichment cases stay disjoint.
pub const CATEGORY: &str = "decision-elevation";

/// One durable decision-elevation case. `case_id` and `status` are columns; the
/// remaining fields ride in `proposal_json` (see [`CaseBody`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionCase {
    pub case_id: String,
    pub decision_urn: String,
    pub file_path: String,
    /// The rendered corpus page. Persisted so an approval that crashed before
    /// the PR opened can be resumed after a restart without re-drafting.
    pub draft: String,
    pub summary: String,
    pub status: String,
    /// Set once the corpus PR is open (status `elevating` onwards).
    pub pr_url: Option<String>,
    /// Unix seconds at which the case was opened. Drives the TTL timeout.
    pub opened_at_s: i64,
    /// The signed kind-31402 that opened the case, recorded once after it was
    /// published ([`DecisionElevationStore::stamp_request`]).
    pub request_event_id: Option<String>,
    /// The tier the request declares; the decide routes ask a written reason on it. `None` on a
    /// case opened before elevations declared one.
    pub risk_tier: Option<String>,
}

/// The `proposal_json` body — everything not already carried by a column.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CaseBody {
    decision_urn: String,
    file_path: String,
    draft: String,
    summary: String,
    #[serde(default)]
    pr_url: Option<String>,
    #[serde(default)]
    opened_at_s: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    request_event_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    risk_tier: Option<String>,
}

impl DecisionCase {
    /// A freshly opened case, stamped `pending` at `opened_at_s`.
    pub fn opening(
        case_id: impl Into<String>,
        decision_urn: impl Into<String>,
        file_path: impl Into<String>,
        draft: impl Into<String>,
        summary: impl Into<String>,
        opened_at_s: i64,
    ) -> Self {
        Self {
            case_id: case_id.into(),
            decision_urn: decision_urn.into(),
            file_path: file_path.into(),
            draft: draft.into(),
            summary: summary.into(),
            status: CaseState::Pending.as_str().into(),
            pr_url: None,
            opened_at_s,
            request_event_id: None,
            risk_tier: Some(ELEVATION_RISK_TIER.as_str().into()),
        }
    }

    fn to_row(&self) -> std::result::Result<EnrichmentProposal, serde_json::Error> {
        let body = CaseBody {
            decision_urn: self.decision_urn.clone(),
            file_path: self.file_path.clone(),
            draft: self.draft.clone(),
            summary: self.summary.clone(),
            pr_url: self.pr_url.clone(),
            opened_at_s: self.opened_at_s,
            request_event_id: self.request_event_id.clone(),
            risk_tier: self.risk_tier.clone(),
        };
        Ok(EnrichmentProposal {
            case_id: self.case_id.clone(),
            category: Some(CATEGORY.to_string()),
            source_iri: Some(self.decision_urn.clone()),
            proposal_json: serde_json::to_value(body)?,
            status: self.status.clone(),
            // `create_or_update` stamps both timestamps itself.
            created_at: 0,
            updated_at: 0,
        })
    }

    /// Rebuild a case from its stored row. `None` when the body is not a
    /// decision-elevation payload (a foreign row, or one written by an older
    /// schema) — the caller skips it rather than failing the whole scan.
    fn from_row(p: &EnrichmentProposal) -> Option<Self> {
        let body: CaseBody = serde_json::from_value(p.proposal_json.clone()).ok()?;
        Some(Self {
            case_id: p.case_id.clone(),
            decision_urn: body.decision_urn,
            file_path: body.file_path,
            draft: body.draft,
            summary: body.summary,
            status: p.status.clone(),
            pr_url: body.pr_url,
            request_event_id: body.request_event_id,
            risk_tier: body.risk_tier,
            // Fall back to the row's own creation stamp for a body written
            // before `opened_at_s` existed, so the TTL still has an anchor.
            opened_at_s: if body.opened_at_s > 0 {
                body.opened_at_s
            } else {
                p.created_at
            },
        })
    }
}

/// Typed facade over [`SqliteEnrichmentRepository`] for decision-elevation cases.
///
/// Cheap to clone (one `Arc`), and safe to share: `tokio-rusqlite` serialises
/// every call onto the store's own worker thread.
pub struct DecisionElevationStore {
    repo: Arc<SqliteEnrichmentRepository>,
}

impl DecisionElevationStore {
    /// [`SqliteEnrichmentRepository::close`], for the store this one wraps.
    /// The test must hold no other handle to it.
    #[cfg(test)]
    pub(crate) async fn close(self) {
        std::sync::Arc::into_inner(self.repo)
            .expect("the only handle to the store")
            .close()
            .await;
    }

    /// Wrap an already-open enrichment repository (the wiring `AppState` would
    /// use, and what the tests use).
    pub fn new(repo: Arc<SqliteEnrichmentRepository>) -> Self {
        Self { repo }
    }

    /// Open (or create) the enrichment store at `db_path` and wrap it.
    ///
    /// The actor boots before `AppState` hands anything out, so it opens its own
    /// connection to the same file. SQLite in WAL mode (set by the shared
    /// schema) supports multiple connections to one database; every write here
    /// is a short single-statement or single-transaction call.
    pub async fn open(db_path: &Path) -> Result<Self> {
        Ok(Self::new(Arc::new(
            SqliteEnrichmentRepository::open(db_path).await?,
        )))
    }

    /// The `data/enrichment.sqlite3` path, resolved exactly as `AppState` does.
    pub fn default_db_path() -> std::path::PathBuf {
        let data_dir = std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".to_string());
        Path::new(&data_dir).join("enrichment.sqlite3")
    }

    /// Persist a newly opened case (status `pending`, no request id yet).
    /// Written *before* the kind-31402 publish so the durable record is never
    /// the thing that is missing; a publish that fails, or a case the forum
    /// did not take, is closed with [`Self::mark_publish_failed`].
    ///
    /// Insert-only: a case id that already has a row, in any status, is
    /// refused (`CaseExists`) and the row is left as it is.
    pub async fn open_case(&self, case: &DecisionCase) -> Result<()> {
        self.repo.open_case(&Self::row(case)?).await
    }

    fn row(case: &DecisionCase) -> Result<EnrichmentProposal> {
        case.to_row().map_err(|e| {
            crate::adapters::sqlite_enrichment_repository::EnrichmentStoreError::Serialization(
                e.to_string(),
            )
        })
    }

    /// Record the id of the signed request that opened a pending case, once.
    pub async fn stamp_request(&self, case_id: &str, request_event_id: &str) -> Result<bool> {
        self.repo.stamp_request(case_id, request_event_id).await
    }

    /// `pending → publish_failed`, with the reason.
    pub async fn mark_publish_failed(&self, case_id: &str, reason: &str) -> Result<bool> {
        self.repo.mark_publish_failed(case_id, reason).await
    }

    /// Time out a case only if it is still pending.
    pub async fn expire_if_pending(&self, case_id: &str) -> Result<bool> {
        self.repo.expire_if_pending(case_id).await
    }

    /// The underlying enrichment repository.
    pub fn repository(&self) -> &SqliteEnrichmentRepository {
        &self.repo
    }

    /// The shared repository handle.
    pub fn repository_arc(&self) -> Arc<SqliteEnrichmentRepository> {
        self.repo.clone()
    }

    /// Fetch one decision-elevation case, with its recorded pull-request URL.
    /// `None` for an unknown id or a row belonging to another case family.
    pub async fn get(&self, case_id: &str) -> Result<Option<DecisionCase>> {
        let Some(mut case) = self
            .repo
            .get(case_id)
            .await?
            .filter(|p| p.category.as_deref() == Some(CATEGORY))
            .as_ref()
            .and_then(DecisionCase::from_row)
        else {
            return Ok(None);
        };
        if let Some(url) = self.repo.pull_request_of(case_id).await? {
            case.pr_url = Some(url);
        }
        Ok(Some(case))
    }

    /// Every decision-elevation case under `prefix`, in any status, each with
    /// its recorded pull-request URL.
    pub async fn cases(&self, prefix: &str) -> Result<Vec<DecisionCase>> {
        let mut out = Vec::new();
        for p in self.repo.cases_with_prefix(prefix).await? {
            if p.category.as_deref() != Some(CATEGORY) {
                continue;
            }
            let Some(mut case) = DecisionCase::from_row(&p) else {
                continue;
            };
            if case.status == CaseState::Elevating.as_str() {
                case.pr_url = self.repo.pull_request_of(&case.case_id).await?;
            }
            out.push(case);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::sqlite_enrichment_repository::{EnrichmentStoreError, StoredDecision};

    async fn store() -> (DecisionElevationStore, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("enrichment.sqlite3");
        let s = DecisionElevationStore::open(&path).await.expect("open");
        (s, dir)
    }

    fn case(id: &str, at: i64) -> DecisionCase {
        DecisionCase::opening(
            id,
            format!("urn:ngm:kg:decision:{id}"),
            format!("decisions/{id}.md"),
            "# draft page\n\nbody",
            "a significant decision",
            at,
        )
    }

    /// A signed-looking approval row (tests seed rows directly).
    fn signed_approval(case_id: &str) -> StoredDecision {
        StoredDecision {
            case_id: case_id.into(),
            outcome: "approve".into(),
            attributed: true,
            activity_urn: format!("urn:visionclaw:execution:{case_id}"),
            decision_event_id: Some(format!("{:0>64}", case_id.len())),
            decision_created_at_s: Some(1),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn application_claim_is_conditional_and_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cases.sqlite3");
        let store = DecisionElevationStore::open(&path).await.unwrap();
        store.open_case(&case("vc-decelev-claim", 1)).await.unwrap();
        let repo = store.repository();
        assert!(!repo.claim_application("vc-decelev-claim").await.unwrap());
        assert!(!repo.claim_application("missing").await.unwrap());
        repo.record_decision(&signed_approval("vc-decelev-claim"))
            .await
            .unwrap();
        assert!(repo.claim_application("vc-decelev-claim").await.unwrap());
        assert!(!repo.claim_application("vc-decelev-claim").await.unwrap());
        store.close().await;
        let reopened = DecisionElevationStore::open(&path).await.unwrap();
        assert!(!reopened
            .repository()
            .claim_application("vc-decelev-claim")
            .await
            .unwrap());
        assert_eq!(
            reopened
                .get("vc-decelev-claim")
                .await
                .unwrap()
                .unwrap()
                .status,
            "applying"
        );
    }

    /// Opening a case is insert-only. Proposing the same decision again
    /// never reopens its closed case in place, and a stamped request never
    /// moves.
    #[tokio::test]
    async fn a_closed_case_is_never_reopened_and_its_request_never_moves() {
        let (store, _d) = store().await;
        let c = case("vc-decelev-once", 1);
        store.open_case(&c).await.unwrap();
        let r1 = "1".repeat(64);
        assert!(store.stamp_request("vc-decelev-once", &r1).await.unwrap());
        assert!(!store
            .stamp_request("vc-decelev-once", &"2".repeat(64))
            .await
            .unwrap());
        assert!(store.expire_if_pending("vc-decelev-once").await.unwrap());
        let mut again = case("vc-decelev-once", 2);
        again.draft = "# a different draft".into();
        match store.open_case(&again).await {
            Err(EnrichmentStoreError::CaseExists { status, .. }) => assert_eq!(status, "expired"),
            other => panic!("a closed case was reopened: {other:?}"),
        }
        let kept = store.get("vc-decelev-once").await.unwrap().unwrap();
        assert_eq!(kept.status, "expired");
        assert_eq!(kept.draft, c.draft);
        assert_eq!(kept.request_event_id.as_deref(), Some(r1.as_str()));
        // A stamp on a closed case is refused too.
        store.open_case(&case("vc-decelev-late", 1)).await.unwrap();
        assert!(store
            .mark_publish_failed("vc-decelev-late", "forum answered OK false")
            .await
            .unwrap());
        assert!(!store.stamp_request("vc-decelev-late", &r1).await.unwrap());
    }

    #[tokio::test]
    async fn open_case_round_trips_every_field() {
        let (store, _d) = store().await;
        let c = case("vc-decelev-alpha", 1_700_000_000);
        store.open_case(&c).await.unwrap();
        let got = store
            .get("vc-decelev-alpha")
            .await
            .unwrap()
            .expect("stored");
        assert_eq!(got, c, "the whole case must survive the round trip");
        assert_eq!(got.status, "pending");
        assert!(got.pr_url.is_none());
        // The decide routes read the tier here; a row from before it was declared has none.
        let row = store.repo.get("vc-decelev-alpha").await.unwrap().unwrap();
        assert_eq!(row.proposal_json["risk_tier"], "critical");
        let mut older = row.clone();
        older
            .proposal_json
            .as_object_mut()
            .unwrap()
            .remove("risk_tier");
        assert_eq!(DecisionCase::from_row(&older).unwrap().risk_tier, None);
    }

    #[tokio::test]
    async fn get_ignores_rows_from_another_case_family() {
        let (store, _d) = store().await;
        store
            .repo
            .open_case(&EnrichmentProposal {
                case_id: "vc-enrich-1".into(),
                category: Some("enrichment".into()),
                source_iri: None,
                proposal_json: serde_json::json!({"label": "not a decision case"}),
                status: "pending".into(),
                created_at: 0,
                updated_at: 0,
            })
            .await
            .unwrap();
        assert!(store.get("vc-enrich-1").await.unwrap().is_none());
        assert!(store.cases("vc-").await.unwrap().is_empty());
    }

    /// The pull-request URL is kept by the transition into `elevating`, and
    /// survives a restart with the draft.
    #[tokio::test]
    async fn the_pull_request_url_is_durable_and_the_merge_is_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("enrichment.sqlite3");
        {
            let store = DecisionElevationStore::open(&path).await.unwrap();
            store.open_case(&case("vc-decelev-beta", 1)).await.unwrap();
            let repo = store.repository();
            repo.record_decision(&signed_approval("vc-decelev-beta"))
                .await
                .unwrap();
            assert!(repo.claim_application("vc-decelev-beta").await.unwrap());
            assert!(repo
                .mark_elevating("vc-decelev-beta", "https://github.com/o/r/pull/7")
                .await
                .unwrap());
            store.close().await;
        }
        let store = DecisionElevationStore::open(&path).await.unwrap();
        let got = store.get("vc-decelev-beta").await.unwrap().unwrap();
        assert_eq!(got.status, "elevating");
        assert_eq!(got.pr_url.as_deref(), Some("https://github.com/o/r/pull/7"));
        assert_eq!(
            got.draft, "# draft page\n\nbody",
            "the draft survives the PR stamp"
        );
        assert!(store
            .repository()
            .resolve_pull_request("vc-decelev-beta", true)
            .await
            .unwrap());
        assert_eq!(
            store.get("vc-decelev-beta").await.unwrap().unwrap().status,
            "elevated"
        );
    }
}
