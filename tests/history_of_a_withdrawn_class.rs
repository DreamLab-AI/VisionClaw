//! A class page is made private, and later another public page has the same class. What the history
//! recorded of the first page is not shown again, also if the sync's database was lost meanwhile.

use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_history::{verify_and_record, CorpusAgent};
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::GitHubSyncService;

const CLASS: &str = "urn:t:Plan";

struct Corpus {
    dir: tempfile::TempDir,
    vault: tempfile::TempDir,
    onto: Arc<OxigraphOntologyRepository>,
    graph: Arc<OxigraphGraphRepository>,
}

impl Corpus {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        let onto = Arc::new(onto.unwrap());
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let vault = tempfile::tempdir().unwrap();
        Self {
            dir,
            vault,
            onto,
            graph,
        }
    }

    fn write(&self, name: &str, public: bool) {
        let folder = self.vault.path().join("knowledge");
        std::fs::create_dir_all(&folder).unwrap();
        let text = format!(
            "---\ntype: Class\npublic: {public}\nresource: \"{CLASS}\"\ntitle: {name}\n---\n\nA class.\n"
        );
        std::fs::write(folder.join(format!("{name}.md")), text).unwrap();
    }

    /// An ordinary sync with the settings in the file `settings`.
    async fn sync(&self, settings: &Path) {
        let settings = SqliteSettingsRepository::open(settings).await;
        let service = GitHubSyncService::new(
            Arc::new(LocalDirectorySource::new(
                self.vault.path(),
                vec!["knowledge".into()],
            )),
            self.graph.clone() as Arc<dyn KnowledgeGraphRepository>,
            self.onto.clone(),
            Arc::new(settings.unwrap()),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        );
        let stats = service.sync_graphs().await.unwrap();
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    }

    /// What a full sync with a signing key records.
    async fn record(&self, at: &str) {
        let agent = CorpusAgent::Ready(format!("did:nostr:{}", "b".repeat(64)));
        let graph = self.graph.load_graph().await.unwrap();
        let store = self.onto.store().clone();
        let at: DateTime<Utc> = at.parse().unwrap();
        let report =
            tokio::task::spawn_blocking(move || verify_and_record(&store, &graph, &agent, at));
        assert!(report.await.unwrap().recorded);
    }

    /// Since when the history of the class is shown; `None` if all of it is.
    async fn start(&self) -> Option<DateTime<Utc>> {
        let starts = self.onto.class_history_starts().await.unwrap();
        starts.get(CLASS).copied()
    }
}

#[actix_rt::test]
async fn a_public_page_does_not_bring_back_the_history_of_a_private_one() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    c.write("Former", true);
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    c.sync(&settings).await;
    assert_eq!(c.start().await, None, "public all along");

    c.write("Former", false);
    c.sync(&settings).await;
    c.write("Namesake", true);
    c.sync(&settings).await;
    assert_eq!(c.start().await, "2026-12-01T00:00:01Z".parse().ok());

    // A private page that stays private does not close the history of the public one again.
    c.record("2026-12-05T00:00:00Z").await;
    c.sync(&settings).await;
    let closed = c.start().await;
    c.write("Former", false);
    c.sync(&settings).await;
    assert_eq!(c.start().await, closed);
}

/// A class page that gives no IRI has one from its name, so a namesake has the same.
#[actix_rt::test]
async fn a_namesake_has_the_same_class() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    let write = |folder: &str, public: bool| {
        let folder = c.vault.path().join("knowledge").join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let text = format!("---\ntype: Class\npublic: {public}\ntitle: Same\n---\n\nA class.\n");
        std::fs::write(folder.join("Same.md"), text).unwrap();
    };
    write("A", true);
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    let nodes = c.graph.load_graph().await.unwrap().nodes.clone();
    let iri = nodes.iter().find_map(|n| n.owl_class_iri.clone()).unwrap();
    write("A", false);
    c.sync(&settings).await;
    write("B", true);
    c.sync(&settings).await;
    let starts = c.onto.class_history_starts().await.unwrap();
    assert!(starts.contains_key(&iri), "{iri}: {starts:?}");
}

/// An older settings database says that the page was private all the time, while it was public in
/// between and the history has it.
#[actix_rt::test]
async fn an_older_settings_database_does_not_open_the_history() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    let older = c.dir.path().join("older.sqlite3");
    c.write("Former", false);
    c.sync(&older).await;

    c.write("Former", true);
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    assert_eq!(c.start().await, None);

    c.write("Former", false);
    c.write("Namesake", true);
    c.sync(&older).await;
    assert_eq!(c.start().await, "2026-12-01T00:00:01Z".parse().ok());
}
