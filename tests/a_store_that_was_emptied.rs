//! The page markers are in the settings database. When the graph store is lost and that is not, the
//! markers say that nothing changed, and the graph would stay empty.

use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::Arc;

use vault_core::roster::Roster;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::ports::ontology_repository::OntologyRepository;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{
    CorpusPage, CorpusSource, LocalDirectorySource, SourceDescriptor,
};
use visionclaw_server::services::github_sync_service::{GitHubSyncService, SyncStatistics};

const LOST: &str = "the graph store had none of the published pages";
const STOPPED: &str = "filling the graph store again was stopped";
const NOTE: &str = "corpus_full_sync_unfinished";
const BATCH: usize = 50;

/// The vault, of which only so many pages can be read. Then the server is stopped: nothing answers
/// any more.
struct Vault {
    files: LocalDirectorySource,
    pages_left: AtomicIsize,
    /// Its listings are incomplete.
    gaps: bool,
    listings: AtomicU64,
    stopped: Arc<tokio::sync::Notify>,
}

impl Vault {
    async fn stop(&self) {
        self.stopped.notify_one();
        std::future::pending().await
    }
}

#[async_trait::async_trait]
impl CorpusSource for Vault {
    fn describe(&self) -> SourceDescriptor {
        self.files.describe()
    }
    fn base_paths(&self) -> &[String] {
        self.files.base_paths()
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        self.listings.fetch_add(1, Ordering::SeqCst);
        self.files.list_pages().await
    }
    fn incomplete_listings(&self) -> u64 {
        self.listings.load(Ordering::SeqCst) * u64::from(self.gaps)
    }
    /// Asked for when every page is stored and before the outcome is recorded.
    async fn files_left_out(&self) -> Result<Vec<String>, String> {
        if self.pages_left.load(Ordering::SeqCst) == 0 {
            self.stop().await;
        }
        self.files.files_left_out().await
    }
    fn page_at(&self, path: &str) -> Option<CorpusPage> {
        self.files.page_at(path)
    }
    async fn list_pages_under(&self, folder: &str) -> Result<Vec<CorpusPage>, String> {
        self.files.list_pages_under(folder).await
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        if self.pages_left.fetch_sub(1, Ordering::SeqCst) <= 0 {
            self.stop().await;
        }
        self.files.fetch_page(page).await
    }
    async fn vocabulary(&self) -> Result<Option<vault_core::vocabulary::Vocabulary>, String> {
        self.files.vocabulary().await
    }
    async fn roster(&self) -> Result<Option<Roster>, String> {
        self.files.roster().await
    }
}

struct Corpus {
    dir: tempfile::TempDir,
    gaps: bool,
}

impl Corpus {
    fn new(pages: &[(&str, bool)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("vault/knowledge")).unwrap();
        let c = Self { dir, gaps: false };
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
        let server = self.server(store, isize::MAX).await;
        let stats = server.sync.sync_graphs_with(full).await?;
        assert_eq!(stats.errors, Vec::<String>::new());
        let classes = server.onto.class_iris().await.unwrap().len();
        Ok((stats, server.pages().await, classes))
    }

    /// A start that is stopped when so many pages were read. How many are in the graph then.
    async fn stopped_after(&self, pages: usize, store: &str, full: bool) -> usize {
        let server = self.server(store, pages as isize).await;
        tokio::select! {
            _ = server.sync.sync_graphs_with(full) => panic!("not stopped"),
            _ = server.stopped.notified() => {}
        }
        server.pages().await.len()
    }

    async fn server(&self, store: &str, pages_left: isize) -> Server {
        let onto = OxigraphOntologyRepository::open(&self.dir.path().join(store)).await;
        let onto = Arc::new(onto.unwrap());
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let settings = self.dir.path().join("settings.sqlite3");
        let settings = SqliteSettingsRepository::open(&settings).await;
        let settings = Arc::new(settings.unwrap());
        let stopped = Arc::new(tokio::sync::Notify::new());
        let vault = self.dir.path().join("vault");
        let source = Vault {
            files: LocalDirectorySource::new(vault, vec!["knowledge".into()]),
            pages_left: AtomicIsize::new(pages_left),
            gaps: self.gaps,
            listings: AtomicU64::new(0),
            stopped: stopped.clone(),
        };
        let sync = GitHubSyncService::new(
            Arc::new(source),
            graph.clone() as Arc<dyn KnowledgeGraphRepository>,
            onto.clone(),
            settings.clone(),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        );
        Server {
            sync,
            onto,
            graph,
            settings,
            stopped,
        }
    }
}

struct Server {
    sync: GitHubSyncService,
    onto: Arc<OxigraphOntologyRepository>,
    graph: Arc<OxigraphGraphRepository>,
    settings: Arc<SqliteSettingsRepository>,
    stopped: Arc<tokio::sync::Notify>,
}

impl Server {
    /// The public pages in the graph.
    async fn pages(&self) -> Vec<String> {
        let graph = self.graph.load_graph().await.unwrap();
        let public = graph
            .nodes
            .iter()
            .filter(|n| n.metadata.get("public").is_some_and(|v| v == "true"))
            .filter(|n| n.metadata.contains_key("file_token")); // not the hub of a domain
        let mut pages: Vec<String> = public.map(|n| n.label.clone()).collect();
        pages.sort();
        pages
    }
}

/// More than two batches of public pages, and all of them in the store `first`.
async fn three_batches() -> (Corpus, Vec<String>, usize) {
    let names: Vec<String> = (0..2 * BATCH + 11).map(|i| format!("Page{i:03}")).collect();
    let pages: Vec<(&str, bool)> = names.iter().map(|name| (name.as_str(), true)).collect();
    let c = Corpus::new(&pages);
    let (_, pages, classes) = c.start("first", false).await;
    assert_eq!(pages, names);
    (c, pages, classes)
}

/// With its first page the store does not look lost any more. Whatever was stored when the server
/// stopped, the next start reads every page.
#[actix_rt::test]
async fn is_filled_to_the_end_after_a_stop() {
    let (c, whole, classes) = three_batches().await;
    let all = whole.len();
    for full in [false, true] {
        for stop in [0, BATCH, 2 * BATCH, all] {
            let twice = [None, Some(0), Some(BATCH), Some(all)];
            for again in twice.into_iter().take(if full { 1 } else { 4 }) {
                let case = format!("full: {full}, stopped after {stop}, then {again:?}");
                let store = format!("{full} {stop} {again:?}");
                assert_eq!(c.stopped_after(stop, &store, full).await, stop, "{case}");
                if let Some(again) = again {
                    c.stopped_after(again, &store, false).await;
                }
                // Changed in between, and the text is the one of now.
                let page = c.dir.path().join("vault/knowledge/Page003.md");
                let text = std::fs::read_to_string(&page).unwrap();
                std::fs::write(&page, format!("{text}{case}\n")).unwrap();
                let (stats, pages, there) = c.start(&store, false).await;
                assert_eq!((pages, there), (whole.clone(), classes), "{case}");
                assert_eq!(stats.store_replaced, full, "{case}");
                let (stats, ..) = c.start(&store, false).await;
                assert_eq!(stats.every_page_read_because, Vec::<&str>::new(), "{case}");
                assert_eq!(stats.skipped_files, all, "{case}");
            }
        }
    }
}

/// The server stopped when all was recorded but the note: every page is read once more, and what was
/// made at run time stays.
#[actix_rt::test]
async fn is_not_emptied_when_the_note_is_left_over() {
    let c = Corpus::new(&[("Alpha", true), ("Beta", true)]);
    c.start("store", false).await;
    let server = c.server("store", isize::MAX).await;
    let note = server.settings.set_sync_config(NOTE, "refill");
    note.await.unwrap();
    let made = Node::new_with_id("made at run time".into(), Some(900_000));
    server.graph.add_node(&made).await.unwrap();
    drop(server);
    let (stats, pages, _) = c.start("store", false).await;
    assert_eq!(pages, ["Alpha", "Beta"]);
    assert_eq!(stats.every_page_read_because, [STOPPED]);
    assert!(!stats.store_replaced);
    let (stats, ..) = c.start("store", false).await;
    assert_eq!((stats.skipped_files, stats.total_files), (2, 2));
    let graph = c.server("store", 0).await.graph.load_graph().await.unwrap();
    assert!(graph.nodes.iter().any(|n| n.id == made.id));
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
    let server = c.server("store", 0).await;
    let unfinished = server.settings.set_sync_config(NOTE, "1");
    unfinished.await.unwrap();
    drop(server);
    let (stats, ..) = c.start("store", false).await;
    assert!(stats.store_replaced);
    assert_eq!(
        stats.every_page_read_because,
        ["the last full sync was stopped"]
    );
}

/// The outcome cannot be recorded, so the markers are the old ones, and the pages of the first sync
/// that failed are in the store. The next one reads every page all the same.
#[actix_rt::test]
async fn is_filled_to_the_end_after_a_sync_that_failed() {
    let c = Corpus::new(&[("Alpha", true), ("Beta", true)]);
    let (_, whole, classes) = c.start("first", false).await;
    let db = rusqlite::Connection::open(c.dir.path().join("settings.sqlite3")).unwrap();
    let refuse = "CREATE TRIGGER refuse BEFORE INSERT ON sync_file_metadata \
                  BEGIN SELECT RAISE(ABORT, 'refused'); END";
    db.execute_batch(refuse).unwrap();
    let server = c.server("second", isize::MAX).await;
    let stats = server.sync.sync_graphs_with(false).await.unwrap();
    assert!(stats.errors.iter().any(|e| e.starts_with("record outcome")));
    assert_eq!(server.pages().await, whole);
    // One of them is lost again: nothing but the note says so.
    let graph = server.graph.load_graph().await.unwrap();
    let beta = graph.nodes.iter().find(|n| n.label == "Beta").unwrap().id;
    server.graph.remove_node(beta).await.unwrap();
    drop(server);
    db.execute_batch("DROP TRIGGER refuse").unwrap();
    drop(db);
    let (stats, pages, there) = c.start("second", false).await;
    assert_eq!(stats.every_page_read_because, [STOPPED]);
    assert_eq!((pages, there), (whole, classes));
    let (stats, ..) = c.start("second", false).await;
    assert_eq!(stats.skipped_files, 2);
}

/// Nodes that no page made do not make up for the pages.
#[actix_rt::test]
async fn is_filled_again_beside_what_was_made_at_run_time() {
    let c = Corpus::new(&[("Alpha", true), ("Beta", true)]);
    c.start("first", false).await;
    let made = Node::new_with_id("made at run time".into(), Some(900_000));
    let server = c.server("second", 0).await;
    server.graph.add_node(&made).await.unwrap();
    drop(server);
    let (stats, pages, _) = c.start("second", false).await;
    assert_eq!(stats.every_page_read_because, [LOST]);
    assert_eq!(pages, ["Alpha", "Beta"]);
    let graph = c
        .server("second", 0)
        .await
        .graph
        .load_graph()
        .await
        .unwrap();
    assert!(graph.nodes.iter().any(|n| n.id == made.id));
}

/// A page that is public but could not be stored has an empty marker. That it is not in the graph
/// does not say that the store was lost.
#[actix_rt::test]
async fn is_not_taken_for_lost_when_the_only_public_page_was_never_stored() {
    let c = Corpus::new(&[("Not an IRI", true)]);
    for _ in 0..2 {
        let server = c.server("store", isize::MAX).await;
        let stats = server.sync.sync_graphs_with(false).await.unwrap();
        assert!(stats.errors.iter().any(|e| e.contains("batch_add_nodes")));
        assert!(server.pages().await.is_empty());
        let marker = server.settings.get_file_sha1s().await.unwrap();
        assert!(marker.values().all(String::is_empty), "{marker:?}");
        assert!(!stats.every_page_read_because.contains(&LOST));
    }
}

/// A full sync over a listing with gaps does not empty the store, so it is a refill if the store is
/// lost. It does not make one of a full sync that was stopped.
#[actix_rt::test]
async fn is_filled_to_the_end_after_a_full_sync_with_gaps() {
    let (mut c, whole, _) = three_batches().await;
    c.gaps = true;
    assert_eq!(c.stopped_after(BATCH, "refill", true).await, BATCH);
    c.gaps = false;
    let (stats, pages, _) = c.start("refill", false).await;
    assert_eq!(stats.every_page_read_because, [STOPPED]);
    assert_eq!((pages, stats.store_replaced), (whole.clone(), false));

    c.stopped_after(0, "full", true).await;
    c.gaps = true;
    assert_eq!(c.stopped_after(BATCH, "full", false).await, BATCH);
    c.gaps = false;
    let (stats, pages, _) = c.start("full", false).await;
    assert_eq!((pages, stats.store_replaced), (whole, true));
}
