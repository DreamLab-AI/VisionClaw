//! The page markers are in the settings database. When the graph store is lost and that is not, the
//! markers say that nothing changed, and the graph would stay empty.

use std::sync::Arc;

use visionclaw_domain::ports::ontology_repository::OntologyRepository;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::{GitHubSyncService, SyncStatistics};

const LOST: &str = "the graph store had none of the published pages";

struct Corpus {
    dir: tempfile::TempDir,
}

impl Corpus {
    fn new(pages: &[(&str, bool)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("vault/knowledge")).unwrap();
        let c = Self { dir };
        for (page, public) in pages {
            c.write(page, *public);
        }
        c
    }

    fn write(&self, page: &str, public: bool) {
        let text = format!(
            "---\ntype: Class\npublic: {public}\nresource: \"urn:t:{page}\"\ntitle: {page}\n---\n\nText.\n"
        );
        let path = self.dir.path().join(format!("vault/knowledge/{page}.md"));
        std::fs::write(path, text).unwrap();
    }

    /// One start of the server with its store in `store`: the sync's answer, the pages in the graph
    /// and the classes of the ontology.
    async fn start(&self, store: &str, full: bool) -> (SyncStatistics, Vec<String>, usize) {
        self.try_start(store, full).await.unwrap()
    }

    async fn try_start(
        &self,
        store: &str,
        full: bool,
    ) -> Result<(SyncStatistics, Vec<String>, usize), String> {
        let onto = OxigraphOntologyRepository::open(&self.dir.path().join(store)).await;
        let onto = Arc::new(onto.unwrap());
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let settings = self.dir.path().join("settings.sqlite3");
        let settings = SqliteSettingsRepository::open(&settings);
        let service = GitHubSyncService::new(
            Arc::new(LocalDirectorySource::new(
                self.dir.path().join("vault"),
                vec!["knowledge".into()],
            )),
            graph.clone() as Arc<dyn KnowledgeGraphRepository>,
            onto.clone(),
            Arc::new(settings.await.unwrap()),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        );
        let stats = service.sync_graphs_with(full).await?;
        let graph = graph.load_graph().await.unwrap();
        let public = graph
            .nodes
            .iter()
            .filter(|n| n.metadata.get("public").is_some_and(|v| v == "true"))
            .filter(|n| n.metadata.contains_key("file_token")); // not the hub of a domain
        let mut pages: Vec<String> = public.map(|n| n.label.clone()).collect();
        pages.sort();
        Ok((stats, pages, onto.class_iris().await.unwrap().len()))
    }
}

#[actix_rt::test]
async fn is_filled_again_by_the_next_start() {
    let c = Corpus::new(&[("Alpha", true), ("Beta", true), ("Secret", false)]);
    let first = c.start("first", false).await;
    assert_eq!(first.1, ["Alpha", "Beta"]);
    let (stats, pages, classes) = c.start("second", false).await;
    assert_eq!((pages, classes), (first.1, first.2));
    assert_eq!(stats.every_page_read_because, [LOST]);
    assert!(!stats.store_replaced);
    let (stats, ..) = c.start("second", false).await;
    assert_eq!(stats.every_page_read_because, Vec::<&str>::new());
    assert_eq!((stats.skipped_files, stats.total_files), (3, 3));
}

/// A graph without pages is right for these. They are not read again at every start.
#[actix_rt::test]
async fn is_right_for_a_corpus_without_a_public_page() {
    let withdrawn = Corpus::new(&[("Alpha", true), ("Beta", true)]);
    withdrawn.start("store", false).await;
    withdrawn.write("Alpha", false);
    std::fs::remove_file(withdrawn.dir.path().join("vault/knowledge/Beta.md")).unwrap();
    withdrawn.start("store", false).await;
    let private = Corpus::new(&[("Alpha", false)]);
    private.start("store", false).await;
    // A folder without any page is taken for one that is not mounted, and nothing is read.
    let empty = Corpus::new(&[]);
    assert!(empty.try_start("store", false).await.is_err());
    for (c, pages) in [(withdrawn, 1), (private, 1)] {
        for store in ["store", "another"] {
            let (stats, public, _) = c.start(store, false).await;
            assert_eq!(public, Vec::<String>::new());
            assert_eq!(stats.every_page_read_because, Vec::<&str>::new());
            assert_eq!((stats.skipped_files, stats.total_files), (pages, pages));
        }
    }
}

/// An ordinary sync that repeats a stopped full one removes what was made at run time, so its answer
/// says that it did.
#[actix_rt::test]
async fn a_sync_says_that_it_built_the_store_anew() {
    let c = Corpus::new(&[("Alpha", true)]);
    let (stats, ..) = c.start("store", false).await;
    assert!(!stats.store_replaced);
    let (stats, ..) = c.start("store", true).await;
    assert!(stats.store_replaced);
    assert_eq!(stats.every_page_read_because, ["a full sync was asked for"]);
    let settings = SqliteSettingsRepository::open(&c.dir.path().join("settings.sqlite3")).await;
    let settings = settings.unwrap();
    let unfinished = settings.set_sync_config("corpus_full_sync_unfinished", "1");
    unfinished.await.unwrap();
    let (stats, ..) = c.start("store", false).await;
    assert!(stats.store_replaced);
    assert_eq!(
        stats.every_page_read_because,
        ["the last full sync was stopped"]
    );
}
