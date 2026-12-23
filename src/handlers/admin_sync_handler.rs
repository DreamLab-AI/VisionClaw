// src/handlers/admin_sync_handler.rs
//! Admin endpoint for triggering GitHub synchronization

use crate::{error_json, ok_json};
use actix_web::{web, Responder, Result};
use log::{error, info};
use serde::Serialize;
use std::sync::Arc;

use crate::actors::messages::ReloadGraphFromDatabase;
use crate::services::github_sync_service::{GitHubSyncService, SyncStatistics};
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
            ok_json!(SyncResponse {
                success: true,
                message: format!(
                    "Sync completed: {} nodes, {} edges",
                    stats.total_nodes, stats.total_edges
                ),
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
}
