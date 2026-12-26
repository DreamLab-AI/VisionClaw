//! What became of the pull request of every case in `elevating` (GOV-2).
//!
//! Shared by the two elevation actors, which differ in their panel, their
//! case prefix and the words of the kind-31404 receipt. The address of a pull
//! request is kept in the store, so the poll goes on after a restart.

use std::future::Future;

use log::{info, warn};

use super::case_application::{cases_in, recheck_open_pull_request};
use crate::adapters::sqlite_enrichment_repository::{CaseState, SqliteEnrichmentRepository};
use crate::services::acsp::client::AcspClient;
use crate::services::acsp::events::{build_case_status_update, UnsignedAcspEvent};
use crate::services::github_pr_service::{GitHubPRService, PrState};

/// The poll of one elevation actor.
pub(crate) struct PullRequestPoll {
    /// The actor's name in the log.
    pub name: &'static str,
    pub panel_id: &'static str,
    pub case_prefix: &'static str,
    /// The receipt's status when the pull request was merged.
    pub merged: &'static str,
    /// The receipt's status when it was closed without a merge.
    pub abandoned: &'static str,
}

impl PullRequestPoll {
    /// Ask GitHub about each open pull request once. Returns how many cases
    /// still wait for one.
    pub async fn run(&self, repo: &SqliteEnrichmentRepository, acsp: &AcspClient) -> usize {
        let waiting = cases_in(repo, self.case_prefix, CaseState::Elevating).await;
        if waiting.is_empty() {
            return 0;
        }
        if !GitHubPRService::has_github_token() {
            warn!(
                "[{}] GOV-2 merge poll DEGRADED: {} PR(s) tracked but no GitHub token; {} cannot fire until PRIVATE_REPO_GITHUB_PAT is configured",
                self.name,
                waiting.len(),
                self.merged
            );
            return waiting.len();
        }
        let github = GitHubPRService::new();
        self.settle(
            repo,
            waiting.into_iter().map(|c| c.case_id).collect(),
            |url| {
                let github = &github;
                async move { github.pr_state(&url).await }
            },
            |receipt| async move { acsp.publish(&receipt).await.map(drop) },
            // The roster and the time are read for each case, not once a run.
            |case_id| async move {
                let (forum, authority) = (acsp.forum(), acsp.decision_authority());
                recheck_open_pull_request(repo, &case_id, &forum, &authority).await
            },
        )
        .await
    }

    /// [`Self::run`], with what asks GitHub (`state_of`), posts a receipt
    /// (`publish`) and asks the forum again about a case whose pull request is
    /// still open (`recheck`, which answers with what a person must hear).
    async fn settle<S, P, R>(
        &self,
        repo: &SqliteEnrichmentRepository,
        case_ids: Vec<String>,
        state_of: impl Fn(String) -> S,
        publish: impl Fn(UnsignedAcspEvent) -> P,
        recheck: impl Fn(String) -> R,
    ) -> usize
    where
        S: Future<Output = Result<PrState, String>>,
        P: Future<Output = Result<(), String>>,
        R: Future<Output = Option<String>>,
    {
        let name = self.name;
        let mut still_open = 0;
        for case_id in case_ids {
            let Ok(Some(url)) = repo.pull_request_of(&case_id).await else {
                warn!("[{name}] case {case_id} is elevating with no pull request recorded");
                continue;
            };
            let (status, merged) = match state_of(url.clone()).await {
                Ok(PrState::Merged) => (self.merged, true),
                Ok(PrState::ClosedUnmerged) => (self.abandoned, false),
                Ok(PrState::Open) => {
                    still_open += 1;
                    // When the forum's verified outcome is no longer an
                    // approval, it is marked for a person (pending-review),
                    // never left silent.
                    if let Some(warning) = recheck(case_id).await {
                        warn!("[{name}] {warning}");
                    }
                    continue;
                }
                Err(e) => {
                    warn!("[{name}] GOV-2 PR state poll failed for {case_id}: {e}");
                    still_open += 1;
                    continue;
                }
            };
            let receipt = build_case_status_update(self.panel_id, &case_id, status, &url);
            if let Err(e) = publish(receipt).await {
                warn!("[{name}] GOV-2 31404 publish failed for {case_id}: {e}");
            }
            if let Err(e) = repo.resolve_pull_request(&case_id, merged).await {
                warn!("[{name}] GOV-2 terminal status persist failed for {case_id}: {e}; retrying next poll");
                still_open += 1;
                continue;
            }
            info!("[{name}] case {case_id} terminal: {status} ({url})");
        }
        still_open
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::adapters::sqlite_enrichment_repository::EnrichmentProposal;

    const POLL: PullRequestPoll = PullRequestPoll {
        name: "Test",
        panel_id: "vc-test",
        case_prefix: "vc-elev-",
        merged: "test_elevated",
        abandoned: "test_abandoned",
    };

    /// Each state of a pull request leaves its case, the receipt and the count
    /// as it should. The receipt goes out before the store closes the case; one
    /// that cannot be posted holds nothing up, and a case the store could not
    /// close is asked about again.
    #[tokio::test]
    async fn each_state_of_a_pull_request_settles_its_case() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("e.sqlite3");
        let repo = SqliteEnrichmentRepository::open(&path).await.unwrap();
        for name in [
            "merged",
            "closed",
            "open",
            "unreachable",
            "unrecorded",
            "stuck",
        ] {
            let mut body = serde_json::json!({ "draft": "# page" });
            if name != "unrecorded" {
                body["pr_url"] = serde_json::json!(name);
            }
            repo.create_or_update(&EnrichmentProposal {
                case_id: format!("vc-elev-{name}"),
                category: Some("knowledge_enrichment".into()),
                source_iri: None,
                proposal_json: body,
                status: "elevating".into(),
                created_at: 0,
                updated_at: 0,
            })
            .await
            .unwrap();
        }
        let ids: Vec<String> = cases_in(&repo, POLL.case_prefix, CaseState::Elevating)
            .await
            .into_iter()
            .map(|c| c.case_id)
            .collect();
        assert_eq!(ids.len(), 6);
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER stuck BEFORE UPDATE ON enrichment_proposals \
                 WHEN OLD.case_id = 'vc-elev-stuck' \
                 BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
            )
            .unwrap();
        let (receipts, rechecked) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
        let still_open = POLL
            .settle(
                &repo,
                ids,
                |url| async move {
                    match url.as_str() {
                        "merged" | "stuck" => Ok(PrState::Merged),
                        "closed" => Ok(PrState::ClosedUnmerged),
                        "open" => Ok(PrState::Open),
                        other => Err(other.to_string()),
                    }
                },
                |receipt| {
                    let content: serde_json::Value =
                        serde_json::from_str(&receipt.content).unwrap();
                    let case_id = content["case_id"].as_str().unwrap().to_string();
                    let status = content["status"].as_str().unwrap().to_string();
                    receipts.borrow_mut().push((case_id.clone(), status));
                    let repo = &repo;
                    async move {
                        let case = repo.get(&case_id).await.unwrap().unwrap();
                        assert_eq!(case.status, "elevating", "{case_id} closed first");
                        Err("the relay is away".to_string())
                    }
                },
                |case_id| {
                    rechecked.borrow_mut().push(case_id);
                    async { Some("no longer approved".to_string()) }
                },
            )
            .await;
        assert_eq!(still_open, 3, "open, not reached, and not stored");
        let mut receipts = receipts.into_inner();
        receipts.sort();
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(
            receipts,
            [
                pair("vc-elev-closed", "test_abandoned"),
                pair("vc-elev-merged", "test_elevated"),
                pair("vc-elev-stuck", "test_elevated")
            ]
        );
        assert_eq!(rechecked.into_inner(), ["vc-elev-open"]);
        for (name, status) in [
            ("merged", "elevated"),
            ("closed", "abandoned"),
            ("open", "elevating"),
            ("unreachable", "elevating"),
            ("unrecorded", "elevating"),
            ("stuck", "elevating"),
        ] {
            let case = repo.get(&format!("vc-elev-{name}")).await.unwrap().unwrap();
            assert_eq!(case.status, status, "{name}");
        }
    }
}
