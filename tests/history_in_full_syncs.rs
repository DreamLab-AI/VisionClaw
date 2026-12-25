//! Full syncs that record the history (with a synthetic signing key), as at every start with
//! `FORCE_FULL_SYNC=1`. What such a sync cannot read is not gone; what was deleted is.

use std::sync::{Arc, Once};

use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::GitHubSyncService;

struct Corpus {
    dir: tempfile::TempDir,
    onto: Arc<OxigraphOntologyRepository>,
    settings: tokio::sync::OnceCell<Arc<SqliteSettingsRepository>>,
}

impl Corpus {
    async fn new() -> Self {
        static KEY: Once = Once::new();
        KEY.call_once(|| {
            for var in ["ACSP_PANEL_KEY_FILE", "VISIONCLAW_NOSTR_KEY_FILE"] {
                std::env::remove_var(var);
            }
            std::env::set_var("ACSP_PANEL_NOSTR_PRIVKEY", "1".repeat(64));
        });
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("vault/knowledge")).unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        Self {
            dir,
            onto: Arc::new(onto.unwrap()),
            settings: Default::default(),
        }
    }

    fn page(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(format!("vault/knowledge/{name}.md"))
    }

    fn write(&self, name: &str, class: &str, public: bool) {
        let text = format!(
            "---\ntype: Class\npublic: {public}\nresource: \"urn:t:{class}\"\ntitle: {name}\n---\n\nA class.\n"
        );
        std::fs::write(self.page(name), text).unwrap();
    }

    fn unreadable(&self, name: &str) {
        std::fs::write(self.page(name), [0xff, 0xfe, 0x00]).unwrap();
    }

    async fn full_sync(&self) {
        self.sync(true).await;
    }

    async fn sync(&self, full: bool) {
        let file = self.dir.path().join("settings.sqlite3");
        let open = || async { Arc::new(SqliteSettingsRepository::open(&file).await.unwrap()) };
        let settings = self.settings.get_or_init(open).await;
        let service = GitHubSyncService::new(
            Arc::new(LocalDirectorySource::new(
                self.dir.path().join("vault"),
                vec!["knowledge".into()],
            )),
            Arc::new(OxigraphGraphRepository::from_store(
                self.onto.store().clone(),
            )) as Arc<dyn KnowledgeGraphRepository>,
            self.onto.clone(),
            settings.clone(),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        );
        let stats = service.sync_graphs_with(full).await.unwrap();
        assert_eq!(stats.corpus_history_not_recorded, None);
        let of_history = |e: &&String| e.starts_with("corpus_history");
        assert_eq!(stats.errors.iter().find(of_history), None);
    }

    /// Whether all of the history of the class is shown.
    async fn is_whole(&self, class: &str) -> bool {
        let starts = self.onto.class_history_starts().await.unwrap();
        !starts.contains_key(&format!("urn:t:{class}"))
    }
}

/// Unreadable at two starts in a row, while another page is deleted.
#[actix_rt::test]
async fn a_page_that_cannot_be_read_for_a_while_keeps_its_history() {
    let c = Corpus::new().await;
    for (page, class) in [("Plan", "Plan"), ("Gone", "Gone"), ("Other", "Other")] {
        c.write(page, class, true);
    }
    c.full_sync().await;
    c.unreadable("Plan");
    c.full_sync().await;
    std::fs::remove_file(c.page("Gone")).unwrap();
    c.full_sync().await;
    c.write("Plan", "Plan", true);
    c.write("Namesake", "Gone", true);
    c.full_sync().await;
    assert!(c.is_whole("Plan").await, "it was only unreadable");
    assert!(c.is_whole("Other").await, "it was there all along");
    assert!(!c.is_whole("Gone").await, "it was deleted");
}

/// What was unreadable turns out to be private, or is deleted.
#[actix_rt::test]
async fn a_page_that_was_unreadable_and_is_withdrawn_closes_its_history() {
    for deleted in [false, true] {
        let c = Corpus::new().await;
        c.write("Plan", "Plan", true);
        c.write("Other", "Other", true);
        c.full_sync().await;
        c.unreadable("Plan");
        c.full_sync().await;
        if deleted {
            std::fs::remove_file(c.page("Plan")).unwrap();
        } else {
            c.write("Plan", "Plan", false);
        }
        c.full_sync().await;
        c.write("Namesake", "Plan", true);
        c.full_sync().await;
        assert!(!c.is_whole("Plan").await, "deleted: {deleted}");
        assert!(c.is_whole("Other").await);
    }
}

/// The class never leaves the graph: another page has it from the same sync on.
#[actix_rt::test]
async fn a_page_that_becomes_private_as_another_takes_its_class_closes_its_history() {
    let c = Corpus::new().await;
    c.write("Former", "Plan", true);
    c.full_sync().await;
    c.write("Former", "Plan", false);
    c.write("Namesake", "Plan", true);
    c.full_sync().await;
    assert!(!c.is_whole("Plan").await);
}

#[actix_rt::test]
async fn a_private_copy_does_not_close_the_history_at_a_start() {
    let c = Corpus::new().await;
    c.write("Plan", "Plan", true);
    c.full_sync().await;
    c.write("Draft", "Plan", false);
    c.full_sync().await;
    c.full_sync().await;
    assert!(c.is_whole("Plan").await);
}

/// An ordinary sync is the first to see what became of the page. Another one takes its class then,
/// or had it before.
#[actix_rt::test]
async fn an_ordinary_sync_settles_a_page_that_was_unreadable() {
    for (deleted, taken_before) in [(true, false), (true, true), (false, false), (false, true)] {
        let c = Corpus::new().await;
        c.write("Plan", "Plan", true);
        c.write("Other", "Other", true);
        c.full_sync().await;
        c.unreadable("Plan");
        c.full_sync().await;
        if taken_before {
            c.write("Namesake", "Plan", true);
            c.full_sync().await;
        }
        c.sync(false).await;
        if deleted {
            std::fs::remove_file(c.page("Plan")).unwrap();
        } else {
            // Private, and of another class than it was.
            c.write("Plan", "Elsewhere", false);
        }
        c.sync(false).await;
        c.write("Namesake", "Plan", true);
        c.sync(false).await;
        let case = format!("deleted: {deleted}, taken before: {taken_before}");
        assert!(!c.is_whole("Plan").await, "{case}");
        assert!(c.is_whole("Other").await, "{case}");
    }
}

#[actix_rt::test]
async fn a_page_that_an_ordinary_sync_can_read_again_keeps_its_history() {
    let c = Corpus::new().await;
    c.write("Plan", "Plan", true);
    c.write("Other", "Other", true);
    c.full_sync().await;
    c.unreadable("Plan");
    c.full_sync().await;
    // Still unreadable, while there is something else to do.
    c.write("New", "New", true);
    c.sync(false).await;
    c.write("Plan", "Plan", true);
    c.sync(false).await;
    c.full_sync().await;
    assert!(c.is_whole("Plan").await);
}
