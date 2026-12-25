//! A sync writes a public page before it has read the private note the page links to. If it is cut
//! off in between, the next start must not take the record of private notes for complete.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use visionclaw_domain::utils::visibility_filter::visible_subgraph;
use visionclaw_domain::utils::withheld_names::forget_withheld_names;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{
    CorpusPage, CorpusSource, LocalDirectorySource, SourceDescriptor,
};
use visionclaw_server::services::github_sync_service::GitHubSyncService;

/// The vault, whose private note is never handed over while `stuck`.
struct Stuck {
    vault: LocalDirectorySource,
    stuck: AtomicBool,
}

#[async_trait::async_trait]
impl CorpusSource for Stuck {
    fn describe(&self) -> SourceDescriptor {
        self.vault.describe()
    }
    fn base_paths(&self) -> &[String] {
        self.vault.base_paths()
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        let mut pages = self.vault.list_pages().await?;
        // The note comes last, in a batch of its own.
        pages.sort_by_key(|page| (page.path.contains("Diary"), page.path.clone()));
        Ok(pages)
    }
    async fn files_left_out(&self) -> Result<Vec<String>, String> {
        self.vault.files_left_out().await
    }
    fn incomplete_listings(&self) -> u64 {
        self.vault.incomplete_listings()
    }
    fn page_at(&self, path: &str) -> Option<CorpusPage> {
        self.vault.page_at(path)
    }
    async fn list_pages_under(&self, folder: &str) -> Result<Vec<CorpusPage>, String> {
        self.vault.list_pages_under(folder).await
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        if page.path.contains("Diary") && self.stuck.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        self.vault.fetch_page(page).await
    }
}

fn write(vault: &Path, rel: &str, text: &str) {
    let path = vault.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[actix_rt::test]
async fn a_new_private_note_is_not_named_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
    let onto = Arc::new(onto.unwrap());
    let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
    let settings = SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3")).await;
    let source = Arc::new(Stuck {
        vault: LocalDirectorySource::new(vault.path(), vec!["working".into()]),
        stuck: AtomicBool::new(false),
    });
    let sync = GitHubSyncService::new(
        source.clone(),
        graph.clone() as Arc<dyn KnowledgeGraphRepository>,
        onto,
        Arc::new(settings.unwrap()),
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    )
    .serving_views();
    // What an anonymous reader is told about the `maturity` of the page that links.
    let told = || async {
        let graph = graph.load_graph().await.unwrap();
        let view = visible_subgraph(&graph, None, true);
        let page = view.nodes.iter().find(|n| n.label == "Page 10").unwrap();
        page.metadata.get("maturity").cloned().unwrap_or_default()
    };

    write(vault.path(), "working/Old.md", "Mine.\n");
    for i in 0..60 {
        let text = "---\npublic: true\nmaturity: See [[Not written]]\n---\n\nBody.\n";
        write(vault.path(), &format!("working/Page {i}.md"), text);
    }
    sync.sync_graphs().await.unwrap();
    assert_eq!(
        told().await,
        "See [[Not written]]",
        "the record is complete"
    );

    // Every page changes, there is a new note, and the sync ends before it has read that.
    for i in 0..60 {
        let text = "---\npublic: true\nmaturity: See [[Plan]]\n---\n\nBody.\n";
        write(vault.path(), &format!("working/Page {i}.md"), text);
    }
    write(vault.path(), "working/Diary/Plan.md", "Mine.\n");
    source.stuck.store(true, Ordering::SeqCst);
    let cut_off = tokio::time::timeout(Duration::from_secs(8), sync.sync_graphs()).await;
    assert!(cut_off.is_err(), "it was still under way");
    let stored = graph.load_graph().await.unwrap();
    let page = stored.nodes.iter().find(|n| n.label == "Page 10").unwrap();
    assert_eq!(page.metadata["maturity"], "See [[Plan]]", "written");
    assert_eq!(told().await, "See ", "while the sync runs");
    forget_withheld_names();
    sync.load_withheld_names().await.unwrap();
    assert_eq!(told().await, "See ", "after a restart");

    // The next sync finishes the record.
    source.stuck.store(false, Ordering::SeqCst);
    write(
        vault.path(),
        "working/Page 8.md",
        "---\npublic: true\ntitle: Page 8b\nmaturity: See [[Not written]]\n---\n\nBody.\n",
    );
    sync.sync_graphs().await.unwrap();
    assert_eq!(told().await, "See ");
    let graph = graph.load_graph().await.unwrap();
    let view = visible_subgraph(&graph, None, true);
    let page = view.nodes.iter().find(|n| n.label == "Page 8b").unwrap();
    assert_eq!(page.metadata["maturity"], "See [[Not written]]");
}
