// src/handlers/admin_sync_handler.rs
//! Admin endpoint for triggering GitHub synchronization

use crate::{error_json, ok_json};
use actix_web::{web, Responder, Result};
use log::{error, info};
use serde::Serialize;
use std::sync::Arc;

use crate::actors::messages::ReloadGraphFromDatabase;
use crate::services::github_sync_service::{ApprovalCounts, GitHubSyncService, SyncStatistics};
use crate::AppState;

#[derive(Serialize)]
pub struct SyncResponse {
    pub success: bool,
    pub message: String,
    pub statistics: Option<SyncStatisticsDto>,
}

impl std::fmt::Display for SyncResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SyncResponse {{ success: {}, message: {} }}",
            self.success, self.message
        )
    }
}

#[derive(Serialize)]
pub struct SyncStatisticsDto {
    pub total_files: usize,
    pub kg_files_processed: usize,
    pub ontology_files_processed: usize,
    pub skipped_files: usize,
    pub errors: Vec<String>,
    pub duration_secs: f64,
    pub total_nodes: usize,
    pub total_edges: usize,
    /// Public files with one node id: only one file of each group is in the graph.
    pub pages_sharing_a_node: Vec<Vec<String>>,
    /// The published pages this sync read, by what the offline check of their
    /// approval stamp says (ADR-2267). A claim: no signature is checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approvals: Option<ApprovalCounts>,
    /// Pages no sync could ever read. While there are any, every view leaves out the links to pages
    /// that nobody can see, because one of them may be such a page.
    pub unread_pages: usize,
    /// Whether the store was emptied and built anew. Classes and nodes made at run time are gone.
    pub store_replaced: bool,
    /// Why every page was read and not only the changed ones; empty if that was not so.
    pub every_page_read_because: Vec<&'static str>,
}

impl From<SyncStatistics> for SyncStatisticsDto {
    fn from(stats: SyncStatistics) -> Self {
        Self {
            total_files: stats.total_files,
            kg_files_processed: stats.kg_files_processed,
            ontology_files_processed: stats.ontology_files_processed,
            skipped_files: stats.skipped_files,
            errors: stats.errors,
            duration_secs: stats.duration.as_secs_f64(),
            total_nodes: stats.total_nodes,
            total_edges: stats.total_edges,
            pages_sharing_a_node: stats.pages_sharing_a_node,
            approvals: stats.approvals,
            unread_pages: stats.unread_pages,
            store_replaced: stats.store_replaced,
            every_page_read_because: stats.every_page_read_because,
        }
    }
}

#[derive(serde::Deserialize)]
pub struct SyncQuery {
    /// `?force_full=true` clears the store and re-processes every file,
    /// bypassing the SHA1 incremental filter — equivalent to a restart with
    /// `FORCE_FULL_SYNC=1`.
    #[serde(default)]
    pub force_full: bool,
}

/// Sync the configured corpus into the store, then tell the graph to reload
/// what was stored. Every route that refreshes the graph from its corpus goes
/// through here, so there is one ingest path: one source (`CORPUS_SOURCE`), one
/// id scheme and one publication gate.
pub(crate) async fn sync_and_reload(
    sync_service: &GitHubSyncService,
    graph: actix::Recipient<ReloadGraphFromDatabase>,
    force_full: bool,
) -> Result<SyncStatistics, String> {
    let stats = sync_service.sync_graphs_with(force_full).await?;
    info!(
        "Sync completed: {} nodes, {} edges from {} files ({} read, {} errors)",
        stats.total_nodes,
        stats.total_edges,
        stats.total_files,
        stats.kg_files_processed,
        stats.errors.len()
    );
    // Reload even when no page was read: the sync may have withdrawn some.
    graph.do_send(ReloadGraphFromDatabase);
    Ok(stats)
}

/// What the older reload routes answer from: the published pages stored and how
/// many errors the sync met. `Err` when it met errors and stored nothing, which
/// must not read as "no updates needed". The errors themselves name pages, so
/// they stay in the log and in the reply of `/admin/sync`.
pub(crate) fn pages_stored(stats: SyncStatistics) -> Result<(Vec<String>, usize), String> {
    let errors = stats.errors.len();
    if errors > 0 && stats.processed_pages.is_empty() {
        return Err(format!(
            "the sync stored no page and met {errors} error(s); see the server log"
        ));
    }
    Ok((stats.processed_pages, errors))
}

pub async fn trigger_sync(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    sync_service: web::Data<Arc<GitHubSyncService>>,
    app_state: web::Data<AppState>,
    query: web::Query<SyncQuery>,
) -> Result<impl Responder> {
    _auth.require_power_user()?;
    info!(
        "Admin sync endpoint triggered (force_full={})",
        query.force_full
    );

    match sync_and_reload(
        &sync_service,
        app_state.graph_service_addr.clone().recipient(),
        query.force_full,
    )
    .await
    {
        Ok(stats) => {
            let mut message = format!(
                "Sync completed: {} nodes, {} edges",
                stats.total_nodes, stats.total_edges
            );
            if stats.store_replaced {
                message.push_str(&format!(
                    "; the store was built anew ({})",
                    stats.every_page_read_because.join("; ")
                ));
            }
            ok_json!(SyncResponse {
                success: true,
                message,
                statistics: Some(stats.into()),
            })
        }
        Err(e) => {
            error!("Sync failed: {}", e);
            error_json!(SyncResponse {
                success: false,
                message: format!("Sync failed: {}", e),
                statistics: None,
            })
        }
    }
}

/// SECURITY: Admin sync endpoints require power user authentication
/// Auth is enforced by the AuthenticatedUser extractor + require_power_user() in the handler.
pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    use crate::middleware::unsigned_write_audit::{Surface, UnsignedWriteAudit};

    cfg.service(
        web::scope("/admin").service(
            web::resource("/sync")
                .wrap(UnsignedWriteAudit::new(Surface::CorpusReload))
                .route(web::post().to(trigger_sync)),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::sqlite_settings_repository::SqliteSettingsRepository;
    use crate::adapters::whelk_inference_engine::WhelkInferenceEngine;
    use crate::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
    use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;
    use crate::services::corpus_source::LocalDirectorySource;
    use actix::{Actor, Context, Handler};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Stands in for the graph supervisor: counts the reloads it is asked for.
    struct Reloads(Arc<AtomicUsize>);

    impl Actor for Reloads {
        type Context = Context<Self>;
    }

    impl Handler<ReloadGraphFromDatabase> for Reloads {
        type Result = Result<(), String>;
        fn handle(&mut self, _: ReloadGraphFromDatabase, _: &mut Context<Self>) -> Self::Result {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    /// The legacy reload routes used to add already-synced pages a second time
    /// under small, sequential ids. Through the sync a repeat changes neither
    /// the nodes nor their ids, and a new page appears once, marked public.
    #[actix_rt::test]
    async fn a_reload_adds_no_second_node_for_a_page_already_synced() {
        let dir = tempfile::tempdir().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let page = "---\npublic: true\n---\n\nBody.\n";
        std::fs::create_dir_all(vault.path().join("knowledge")).unwrap();
        std::fs::write(vault.path().join("knowledge/Foo.md"), page).unwrap();
        let onto = Arc::new(
            OxigraphOntologyRepository::open(&dir.path().join("oxigraph"))
                .await
                .unwrap(),
        );
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let settings = SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3"))
            .await
            .unwrap();
        let sync = GitHubSyncService::new(
            Arc::new(LocalDirectorySource::new(
                vault.path(),
                vec!["knowledge".into()],
            )),
            graph.clone() as Arc<dyn KnowledgeGraphRepository>,
            onto,
            Arc::new(settings),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        );
        let reloads = Arc::new(AtomicUsize::new(0));
        let addr = Reloads(reloads.clone()).start();
        let ids = |g: &visionclaw_domain::models::graph::GraphData| {
            let mut ids: Vec<u32> = g.nodes.iter().map(|n| n.id).collect();
            ids.sort_unstable();
            ids
        };

        let first = sync_and_reload(&sync, addr.clone().recipient(), false)
            .await
            .unwrap();
        assert_eq!(first.processed_pages, ["Foo.md"]);
        let before = graph.load_graph().await.unwrap();
        assert_eq!(before.nodes.iter().filter(|n| n.label == "Foo").count(), 1);

        let again = sync_and_reload(&sync, addr.clone().recipient(), false)
            .await
            .unwrap();
        assert!(again.processed_pages.is_empty(), "nothing changed");
        assert_eq!(ids(&graph.load_graph().await.unwrap()), ids(&before));

        std::fs::write(vault.path().join("knowledge/Bar.md"), page).unwrap();
        let third = sync_and_reload(&sync, addr.clone().recipient(), false)
            .await
            .unwrap();
        assert_eq!(third.processed_pages, ["Bar.md"]);
        let after = graph.load_graph().await.unwrap();
        let bar: Vec<_> = after.nodes.iter().filter(|n| n.label == "Bar").collect();
        assert_eq!(bar.len(), 1);
        assert_eq!(
            bar[0].metadata.get("public").map(String::as_str),
            Some("true")
        );

        // Each run asked for a reload, even the one that read nothing.
        addr.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
        assert_eq!(reloads.load(Ordering::SeqCst), 3 + 1);
    }

    /// A sync of `vault` into `graph`, with its other stores under `dir`.
    async fn sync_into(
        graph: Arc<dyn KnowledgeGraphRepository>,
        vault: &std::path::Path,
        dir: &std::path::Path,
    ) -> GitHubSyncService {
        let settings = SqliteSettingsRepository::open(&dir.join("settings.sqlite3"))
            .await
            .unwrap();
        GitHubSyncService::new(
            Arc::new(LocalDirectorySource::new(vault, vec!["knowledge".into()])),
            graph,
            Arc::new(
                OxigraphOntologyRepository::open(&dir.join("ontology"))
                    .await
                    .unwrap(),
            ),
            Arc::new(settings),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        )
    }

    fn vault_with(pages: &[(&str, &[u8])]) -> tempfile::TempDir {
        let vault = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(vault.path().join("knowledge")).unwrap();
        for (name, content) in pages {
            std::fs::write(vault.path().join("knowledge").join(name), content).unwrap();
        }
        vault
    }

    const PUBLIC: &[u8] = b"---\npublic: true\n---\n\nBody.\n";
    const NOT_UTF8: &[u8] = b"---\npublic: true\n---\n\xff\xfe\n";

    /// The older routes put these names in their replies, so a held-back page
    /// must not be among them, nor one that was not stored.
    #[actix_rt::test]
    async fn only_published_pages_that_were_stored_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let vault = vault_with(&[
            ("Foo.md", PUBLIC),
            ("Salary-review.md", b"---\ntitle: x\n---\n\nBody.\n"),
            ("Broken.md", b"---\npublic: [true\n---\n\nBody.\n"),
            ("Unreadable.md", NOT_UTF8),
        ]);
        let store = oxigraph::store::Store::new().unwrap();
        let graph = Arc::new(OxigraphGraphRepository::from_store(Arc::new(store)));
        let sync = sync_into(graph, vault.path(), dir.path()).await;
        let addr = Reloads(Arc::default()).start();
        let stats = sync_and_reload(&sync, addr.recipient(), false)
            .await
            .unwrap();
        assert_eq!(stats.processed_pages, ["Foo.md"]);
        // The page that could not be read is counted, not passed over.
        let (pages, errors) = pages_stored(stats).unwrap();
        assert_eq!(pages, ["Foo.md"]);
        assert!(errors >= 1);
    }

    /// A sync that met errors and stored nothing is a failure for the older
    /// routes, whether the pages could not be read or could not be written.
    #[actix_rt::test]
    async fn a_reload_that_stored_nothing_because_of_errors_is_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let vault = vault_with(&[("Foo.md", NOT_UTF8)]);
        let store = oxigraph::store::Store::new().unwrap();
        let graph = Arc::new(OxigraphGraphRepository::from_store(Arc::new(store)));
        let sync = sync_into(graph, vault.path(), dir.path()).await;
        let addr = Reloads(Arc::default()).start();
        let stats = sync_and_reload(&sync, addr.clone().recipient(), false)
            .await
            .unwrap();
        assert!(pages_stored(stats).is_err(), "no page could be read");

        // A store that takes no writes.
        let dir = tempfile::tempdir().unwrap();
        let vault = vault_with(&[("Foo.md", PUBLIC)]);
        let path = dir.path().join("graph");
        drop(oxigraph::store::Store::open(&path).unwrap());
        let store = oxigraph::store::Store::open_read_only(&path).unwrap();
        let graph = Arc::new(OxigraphGraphRepository::from_store(Arc::new(store)));
        let sync = sync_into(graph, vault.path(), dir.path()).await;
        let stats = sync_and_reload(&sync, addr.recipient(), false)
            .await
            .unwrap();
        assert!(
            stats.errors.iter().any(|e| e.contains("batch_add_nodes")),
            "{:?}",
            stats.errors
        );
        assert!(stats.processed_pages.is_empty());
        assert!(pages_stored(stats).is_err());
    }
}
