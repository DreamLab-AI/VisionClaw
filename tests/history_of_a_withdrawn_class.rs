//! A class page is made private, and later another public page has the same class. What the history
//! recorded of the first page is not shown again, also if the sync's database was lost meanwhile.

use std::path::Path;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use visionclaw_domain::models::{edge::Edge, graph::GraphData};
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_history::{verify_and_record, CorpusAgent};
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::{GitHubSyncService, SyncStatistics};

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
    async fn sync(&self, settings: &Path) -> SyncStatistics {
        let stats = self.sync_with(settings, false).await;
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
        stats
    }

    async fn sync_with(&self, settings: &Path, full: bool) -> SyncStatistics {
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
        service.sync_graphs_with(full).await.unwrap()
    }

    /// What a full sync with a signing key records.
    async fn record(&self, at: &str) {
        let graph = self.graph.load_graph().await.unwrap();
        self.record_graph(GraphData::clone(&graph), at).await;
    }

    async fn record_graph(&self, graph: GraphData, at: &str) {
        let agent = CorpusAgent::Ready(format!("did:nostr:{}", "b".repeat(64)));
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
    c.sync(&settings).await;
    write("C", false);
    c.sync(&settings).await;
    let starts = c.onto.class_history_starts().await.unwrap();
    assert!(starts.is_empty(), "C was never public: {starts:?}");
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

/// A private copy of a public page closes nothing: it was never public. Nor does one that could not
/// be read at first.
#[actix_rt::test]
async fn a_new_private_page_does_not_close_the_history_of_a_public_one() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    c.write("Plan", true);
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    c.sync(&settings).await;

    c.write("Draft", false);
    c.sync(&settings).await;
    assert_eq!(c.start().await, None, "a new private copy");

    let unreadable = c.vault.path().join("knowledge/Unreadable.md");
    std::fs::write(&unreadable, [0xff, 0xfe, 0x00]).unwrap();
    c.sync_with(&settings, false).await;
    c.write("Unreadable", false);
    c.sync(&settings).await;
    assert_eq!(c.start().await, None, "one that could not be read");

    c.sync_with(&settings, true).await;
    assert_eq!(c.start().await, None, "a full sync");
}

/// The record of the pages does not fit the history: at the first sync with this code, or after the
/// settings were lost. The public page gave the class before, and the history has nothing else.
#[actix_rt::test]
async fn a_public_page_keeps_its_history_when_the_record_is_lost() {
    for full in [false, true] {
        let c = Corpus::new().await;
        let settings = c.dir.path().join("settings.sqlite3");
        c.write("Plan", true);
        c.write("Draft", false);
        c.sync(&settings).await;
        c.record("2026-12-01T00:00:00Z").await;
        c.sync_with(&settings, full).await;
        assert_eq!(c.start().await, None, "first sync, full: {full}");
        c.sync_with(&c.dir.path().join("new.sqlite3"), full).await;
        assert_eq!(c.start().await, None, "settings lost, full: {full}");
    }
}

/// The same, but the history has a relation that no public page gives now: it may be of the page
/// that is private.
#[actix_rt::test]
async fn a_history_that_says_more_than_the_public_page_is_closed_when_the_record_is_lost() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    c.write("Plan", true);
    c.write("Other", true);
    let other = c.vault.path().join("knowledge/Other.md");
    let text = std::fs::read_to_string(&other).unwrap();
    std::fs::write(&other, text.replace(CLASS, "urn:t:Other")).unwrap();
    c.write("Draft", false);
    c.sync(&settings).await;
    let mut graph = GraphData::clone(&*c.graph.load_graph().await.unwrap());
    let id = |class: &str| {
        let public = |n: &&visionclaw_domain::models::node::Node| {
            n.owl_class_iri.as_deref() == Some(class)
                && n.metadata.get("public").is_some_and(|v| v == "true")
        };
        graph.nodes.iter().find(public).unwrap().id
    };
    let mut edge = Edge::new(id(CLASS), id("urn:t:Other"), 1.0);
    edge.edge_type = Some("is_subclass_of".into());
    graph.edges.push(edge);
    c.record_graph(graph, "2026-12-01T00:00:00Z").await;

    c.sync(&c.dir.path().join("new.sqlite3")).await;
    let starts = c.onto.class_history_starts().await.unwrap();
    assert_eq!(starts.keys().collect::<Vec<_>>(), [CLASS]);
}

/// The instant of the history is noted, or every sync would read every page.
#[actix_rt::test]
async fn a_sync_after_a_recorded_one_reads_only_what_changed() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    c.write("Plan", true);
    c.write("Draft", false);
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    assert_eq!(c.sync(&settings).await.skipped_files, 0);
    assert_eq!(c.sync(&settings).await.skipped_files, 2);
}

/// The history was recorded once and is not any more (no signing key here).
#[actix_rt::test]
async fn a_full_sync_without_history_closes_that_of_a_deleted_page() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    c.write("Former", true);
    c.write("Other", true);
    let other = c.vault.path().join("knowledge/Other.md");
    let text = std::fs::read_to_string(&other).unwrap();
    std::fs::write(&other, text.replace(CLASS, "urn:t:Other")).unwrap();
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    c.sync(&settings).await;

    std::fs::remove_file(c.vault.path().join("knowledge/Former.md")).unwrap();
    c.sync_with(&settings, true).await;
    c.write("Namesake", true);
    c.sync(&settings).await;
    assert_eq!(c.start().await, "2026-12-01T00:00:01Z".parse().ok());
    let starts = c.onto.class_history_starts().await.unwrap();
    assert!(!starts.contains_key("urn:t:Other"), "{starts:?}");
}

/// The page could not be read, so the graph lost it, and then the settings are lost as well: nobody
/// knows any more that it was public. It is private now. Another page that gives the class does not
/// vouch for it, even if it says the same.
#[actix_rt::test]
async fn a_new_page_with_the_class_does_not_speak_for_the_withdrawn_one() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    c.write("Former", true);
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    c.sync(&settings).await;
    let former = c.vault.path().join("knowledge/Former.md");
    std::fs::write(former, [0xff, 0xfe, 0x00]).unwrap();
    c.sync_with(&settings, true).await;
    assert_eq!(c.start().await, None, "only unreadable");
    c.write("Former", false);
    c.write("Namesake", true);
    c.sync(&c.dir.path().join("new.sqlite3")).await;
    assert!(c.start().await.is_some());
}

/// The server stopped after a page was published and before it was taken off the record of the
/// unpublished ones.
#[actix_rt::test]
async fn a_page_that_is_still_on_the_record_is_withdrawn_like_any_other() {
    let c = Corpus::new().await;
    let settings = c.dir.path().join("settings.sqlite3");
    let sql = |statements: &str| {
        let db = rusqlite::Connection::open(&settings).unwrap();
        db.execute_batch(statements).unwrap();
    };
    c.write("Former", false);
    c.write("Namesake", true);
    c.sync(&settings).await;
    sql("CREATE TABLE saved AS SELECT * FROM withheld_pages");
    c.write("Former", true);
    c.sync(&settings).await;
    c.record("2026-12-01T00:00:00Z").await;
    c.sync(&settings).await;
    assert_eq!(c.start().await, None);
    let rows = || -> i64 {
        let db = rusqlite::Connection::open(&settings).unwrap();
        let count = "SELECT count(*) FROM withheld_pages";
        db.query_row(count, [], |row| row.get(0)).unwrap()
    };
    assert_eq!(rows(), 0, "taken off");
    sql("INSERT OR REPLACE INTO withheld_pages SELECT * FROM saved");
    assert_eq!(rows(), 1);
    c.write("Former", false);
    let stats = c.sync_with(&settings, true).await;
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    assert!(c.start().await.is_some());
    // It stays private, and is not withdrawn again.
    c.record("2026-12-05T00:00:00Z").await;
    c.sync(&settings).await;
    let closed = c.start().await;
    let stats = c.sync_with(&settings, true).await;
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    c.record("2026-12-06T00:00:00Z").await;
    c.sync(&settings).await;
    assert_eq!(c.start().await, closed);
}
