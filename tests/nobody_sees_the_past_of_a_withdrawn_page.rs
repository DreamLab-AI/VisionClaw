//! One rule: nobody is shown what the history has of a page from before it stopped being public with
//! its class, whatever happens to the page, whatever kind of sync finds it, and wherever that sync
//! ends or fails. Asked is what the routes ask ([`withdrawn_from_history`]), with the graph of the
//! store, as after a restart, and with the one that was loaded before the sync.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Once};
use std::task::Poll;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::handlers::api_handler::ontology::withdrawn_from_history;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{
    CorpusPage, CorpusSource, LocalDirectorySource, SourceDescriptor,
};
use visionclaw_server::services::github_sync_service::{GitHubSyncService, SyncStatistics};
use visionclaw_server::services::history_givers::Givers;
use visionclaw_server::services::ontology_visibility::HiddenClasses;

const KEY: &str = "corpus_history_giver_key";
const PLAN: &str = "urn:t:Plan";

/// The vault. With `spoil`, the settings lose the key when the pages have been read, so that the
/// histories cannot be settled at the end of the sync.
struct Vault {
    files: LocalDirectorySource,
    spoil: Option<Arc<SqliteSettingsRepository>>,
    /// Its listings leave out `Plan`, and say that they are incomplete.
    gaps: bool,
    listings: std::sync::atomic::AtomicU64,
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
        self.listings.fetch_add(1, SeqCst);
        let mut pages = self.files.list_pages().await?;
        pages.retain(|page| !(self.gaps && page.path.ends_with("/Plan.md")));
        Ok(pages)
    }
    fn incomplete_listings(&self) -> u64 {
        self.listings.load(SeqCst) * u64::from(self.gaps)
    }
    async fn files_left_out(&self) -> Result<Vec<String>, String> {
        if let Some(settings) = &self.spoil {
            settings.set_sync_config(KEY, "no key").await.unwrap();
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
        self.files.fetch_page(page).await
    }
    async fn vocabulary(&self) -> Result<Option<vault_core::vocabulary::Vocabulary>, String> {
        self.files.vocabulary().await
    }
}

struct Corpus {
    dir: tempfile::TempDir,
    onto: Arc<OxigraphOntologyRepository>,
    settings: tokio::sync::Mutex<Option<Arc<SqliteSettingsRepository>>>,
    root: &'static str,
    folders: Vec<std::path::PathBuf>,
    gaps: bool,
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
        std::fs::create_dir_all(dir.path().join("vault/knowledge/Sub")).unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        Self {
            dir,
            onto: Arc::new(onto.unwrap()),
            settings: Default::default(),
            root: "vault",
            folders: vec!["knowledge".into()],
            gaps: false,
        }
    }

    /// `Plan` and `Other` are public and in the history.
    async fn recorded() -> Self {
        let c = Self::new().await;
        c.write("Plan", "Plan", true);
        c.write("Other", "Other", true);
        c.sync(true).await;
        assert!(c.sees(PLAN, &*c.graph().await).await, "public so far");
        c
    }

    fn page(&self, page: &str) -> std::path::PathBuf {
        self.dir
            .path()
            .join(format!("{}/knowledge/{page}.md", self.root))
    }

    fn write(&self, page: &str, class: &str, public: bool) {
        let title = page.rsplit('/').next().unwrap();
        let text = format!(
            "---\ntype: Class\npublic: {public}\nresource: \"urn:t:{class}\"\ntitle: {title}\n---\n\nA class.\n"
        );
        std::fs::write(self.page(page), text).unwrap();
    }

    fn settings_file(&self) -> std::path::PathBuf {
        self.dir.path().join("settings.sqlite3")
    }

    async fn settings(&self) -> Arc<SqliteSettingsRepository> {
        let mut settings = self.settings.lock().await;
        if settings.is_none() {
            let opened = SqliteSettingsRepository::open(&self.settings_file()).await;
            *settings = Some(Arc::new(opened.unwrap()));
        }
        settings.clone().unwrap()
    }

    /// The settings are lost, or those in `from` are put in their place.
    async fn replace_settings(&self, from: Option<&std::path::Path>) {
        *self.settings.lock().await = None;
        for end in ["", "-wal", "-shm"] {
            let file = format!("settings.sqlite3{end}");
            let _ = std::fs::remove_file(self.dir.path().join(file));
        }
        if let Some(from) = from {
            std::fs::copy(from, self.settings_file()).unwrap();
        }
    }

    fn copy_of_the_settings(&self) -> std::path::PathBuf {
        let copy = self.dir.path().join("copy.sqlite3");
        let db = rusqlite::Connection::open(self.settings_file()).unwrap();
        db.execute("VACUUM INTO ?1", [copy.to_str().unwrap()])
            .unwrap();
        copy
    }

    fn graph_store(&self) -> OxigraphGraphRepository {
        OxigraphGraphRepository::from_store(self.onto.store().clone())
    }

    async fn graph(&self) -> Arc<GraphData> {
        self.graph_store().load_graph().await.unwrap()
    }

    async fn service(&self) -> GitHubSyncService {
        self.service_of(None).await
    }

    async fn service_of(&self, spoil: Option<Arc<SqliteSettingsRepository>>) -> GitHubSyncService {
        let files = self.dir.path().join(self.root);
        let files = LocalDirectorySource::new(files, self.folders.clone());
        GitHubSyncService::new(
            Arc::new(Vault {
                files,
                spoil,
                gaps: self.gaps,
                listings: Default::default(),
            }),
            Arc::new(self.graph_store()) as Arc<dyn KnowledgeGraphRepository>,
            self.onto.clone(),
            self.settings().await,
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        )
    }

    async fn try_sync(&self, full: bool) -> SyncStatistics {
        let service = self.service().await;
        service.sync_graphs_with(full).await.unwrap()
    }

    async fn sync(&self, full: bool) {
        assert_eq!(self.try_sync(full).await.errors, Vec::<String>::new());
    }

    /// A sync that is dropped after so many steps. Whether it came to its end before.
    async fn sync_stopped_after(&self, full: bool, steps: usize) -> bool {
        let service = self.service().await;
        let mut sync = Box::pin(service.sync_graphs_with(full));
        let mut left = steps;
        std::future::poll_fn(|cx| {
            if left == 0 {
                return Poll::Ready(false);
            }
            left -= 1;
            sync.as_mut().poll(cx).map(|done| done.is_ok())
        })
        .await
    }

    /// A sync that cannot settle the histories: not when it begins, and then it stores nothing, or
    /// not at its end.
    async fn sync_that_cannot_close(&self, full: bool, at_its_end: bool) {
        let settings = self.settings().await;
        let key = settings.get_sync_config(KEY).await.unwrap().unwrap();
        if at_its_end {
            let service = self.service_of(Some(self.settings().await)).await;
            let stats = service.sync_graphs_with(full).await.unwrap();
            let of_histories = |e: &String| e.starts_with("settling histories");
            assert!(stats.errors.iter().any(of_histories), "{stats:?}");
            assert!(!full || stats.corpus_history_not_recorded.is_some());
        } else {
            settings.set_sync_config(KEY, "no key").await.unwrap();
            let service = self.service().await;
            assert!(service.sync_graphs_with(full).await.is_err());
        }
        settings.set_sync_config(KEY, &key).await.unwrap();
    }

    /// The starts of the versions that a reader is shown of the class while `graph` is loaded.
    async fn past(&self, class: &str, graph: &GraphData) -> BTreeSet<String> {
        let givers = Givers::load(&*self.settings().await).await.unwrap();
        let now = givers.of_public_classes(graph);
        let hidden = withdrawn_from_history(&self.onto, HiddenClasses::none(), &now);
        let rows = self.onto.sparql_select_json(format!(
            "PREFIX rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> \
             SELECT ?class ?validFrom WHERE {{ GRAPH <urn:ngm:graph:provenance> {{ \
             ?version rdf:subject ?class ; rdf:predicate rdf:type ; \
             <{}validFrom> ?validFrom }} }}",
            visionclaw_adapters::provenance_writer::TEMPORAL_NS
        ));
        let rows = hidden.await.unwrap().sparql_json(rows.await.unwrap());
        let rows = rows["results"]["bindings"].as_array().unwrap().clone();
        rows.iter()
            .filter(|row| row["class"]["value"] == class)
            .map(|row| row["validFrom"]["value"].as_str().unwrap().to_string())
            .collect()
    }

    async fn sees(&self, class: &str, graph: &GraphData) -> bool {
        !self.past(class, graph).await.is_empty()
    }

    /// What was recorded up to now.
    async fn before(&self) -> BTreeSet<String> {
        self.past(PLAN, &*self.graph().await).await
    }
}

/// What happens to `Plan`, which is public with the class.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Event {
    Private,
    PrivateWithAnotherClass,
    Deleted,
    /// The file lies elsewhere now, public and with its class.
    Moved,
    /// It is deleted, and `Namesake` is new with its class.
    Replaced,
    PublicWithAnotherClass,
}
const EVENTS: [Event; 6] = [
    Event::PublicWithAnotherClass,
    Event::Private,
    Event::PrivateWithAnotherClass,
    Event::Deleted,
    Event::Moved,
    Event::Replaced,
];

impl Event {
    fn happen(self, c: &Corpus) {
        match self {
            Event::Private => c.write("Plan", "Plan", false),
            Event::PrivateWithAnotherClass => c.write("Plan", "Elsewhere", false),
            Event::PublicWithAnotherClass => c.write("Plan", "Elsewhere", true),
            Event::Deleted => std::fs::remove_file(c.page("Plan")).unwrap(),
            Event::Moved => {
                std::fs::rename(c.page("Plan"), c.page("Sub/Plan")).unwrap();
            }
            Event::Replaced => {
                std::fs::remove_file(c.page("Plan")).unwrap();
                c.write("Namesake", "Plan", true);
            }
        }
    }
}

/// Another page with the class: none, one that comes with the event, one that had it all along.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Other {
    None,
    New,
    Before,
}
const OTHERS: [Other; 3] = [Other::None, Other::New, Other::Before];

/// The page with its past, then the event. Returns the graph and the past of before.
async fn after(event: Event, other: Other) -> (Corpus, Arc<GraphData>, BTreeSet<String>) {
    let c = Corpus::recorded().await;
    if other == Other::Before {
        c.write("Second", "Plan", true);
        c.sync(true).await;
    }
    let (graph, past) = (c.graph().await, c.before().await);
    assert!(!past.is_empty());
    event.happen(&c);
    if other == Other::New {
        c.write("Second", "Plan", true);
    }
    (c, graph, past)
}

/// The rule, when a sync has come to its end.
async fn check(c: &Corpus, loaded: &GraphData, past: &BTreeSet<String>, case: &str) {
    for (graph, which) in [(&*c.graph().await, "stored"), (loaded, "loaded before")] {
        let seen = c.past(PLAN, graph).await;
        assert!(seen.is_disjoint(past), "{case}, {which}: {seen:?}");
    }
    assert!(c.sees("urn:t:Other", &*c.graph().await).await, "{case}");
}

/// Then a page that has the class has a past of its own, and the old one stays closed.
async fn check_later(c: &Corpus, loaded: &GraphData, past: &BTreeSet<String>, case: &str) {
    let graph = c.graph().await;
    let class = |n: &visionclaw_domain::models::node::Node| {
        n.owl_class_iri.as_deref() == Some(PLAN)
            && n.metadata
                .get("public")
                .is_some_and(|public| public == "true")
    };
    let given = graph.nodes.iter().any(class);
    c.sync(true).await;
    check(c, loaded, past, case).await;
    assert_eq!(c.sees(PLAN, &*c.graph().await).await, given, "{case}");
    c.write("Later", "Plan", true);
    c.sync(false).await;
    c.sync(true).await;
    check(c, loaded, past, case).await;
    assert!(c.sees(PLAN, &*c.graph().await).await, "{case}: its own");
}

#[actix_rt::test]
async fn an_ordinary_or_a_full_sync() {
    for event in EVENTS {
        for other in OTHERS {
            for full in [false, true] {
                let (c, loaded, past) = after(event, other).await;
                c.sync(full).await;
                let case = format!("{event:?}, {other:?}, full: {full}");
                check(&c, &loaded, &past, &case).await;
                check_later(&c, &loaded, &past, &case).await;
            }
        }
    }
}

/// The closing fails, once or again and again, while pages come and go. Nothing is shown meanwhile,
/// and the next sync that can, does it: no full one is needed.
#[actix_rt::test]
async fn a_closing_that_fails() {
    for event in EVENTS {
        for other in OTHERS {
            for full in [false, true] {
                let (c, loaded, past) = after(event, other).await;
                let case = format!("{event:?}, {other:?}, full: {full}");
                for round in 0..3 {
                    c.sync_that_cannot_close(full, round != 1).await;
                    let seen = c.past(PLAN, &*c.graph().await).await;
                    assert!(seen.is_disjoint(&past), "{case}, round {round}: {seen:?}");
                    c.write(&format!("Page {round}"), &format!("P{round}"), true);
                }
                c.write("Page 0", "Plan", true);
                c.write("Page 1", "P9", false);
                c.sync(false).await;
                check(&c, &loaded, &past, &case).await;
                check_later(&c, &loaded, &past, &case).await;
            }
        }
    }
}

/// A sync ends anywhere, and an ordinary one follows. In between, the past is shown only while the
/// graph still has the page public with its class.
#[actix_rt::test]
async fn a_sync_that_is_stopped_anywhere() {
    for (event, other) in [
        (Event::PrivateWithAnotherClass, Other::New),
        (Event::Deleted, Other::Before),
        (Event::Replaced, Other::None),
    ] {
        for full in [false, true] {
            let mut steps = 1;
            let mut stops = 0;
            loop {
                let (c, loaded, past) = after(event, other).await;
                let tokens = |graph: &GraphData| -> BTreeSet<String> {
                    let nodes = graph.nodes.iter();
                    let of_plan = nodes.filter(|n| {
                        n.owl_class_iri.as_deref() == Some(PLAN) && n.metadata["public"] == "true"
                    });
                    of_plan.map(|n| n.metadata["file_token"].clone()).collect()
                };
                let whole = tokens(&loaded);
                let case = format!("{event:?}, {other:?}, full: {full}, stopped after {steps}");
                let ended = c.sync_stopped_after(full, steps).await;
                let graph = c.graph().await;
                if !whole.is_subset(&tokens(&graph)) {
                    let seen = c.past(PLAN, &graph).await;
                    assert!(seen.is_disjoint(&past), "{case}: {seen:?}");
                }
                c.sync(false).await;
                check(&c, &loaded, &past, &case).await;
                if ended {
                    break;
                }
                stops += 1;
                steps += 1 + steps / 4;
            }
            assert!(stops > 8, "{stops} stops");
        }
    }
}

/// A store in which an older server recorded the history does not say who gave the classes.
#[actix_rt::test]
async fn the_first_start_with_an_older_store() {
    let c = Corpus::recorded().await;
    c.write("Private", "Hidden", true);
    c.sync(true).await;
    c.write("Private", "Hidden", false);
    c.sync(true).await;
    // The relation is in the history alone: another page may have said so.
    let related = |more: &str| {
        let text = "---\ntype: Class\npublic: true\nresource: \"urn:t:More\"\n";
        let text = format!("{text}title: More\n{more}---\n\nA class.\n");
        std::fs::write(c.page("More"), text).unwrap();
    };
    let vocabulary = c.dir.path().join("vault/ontology/vocabulary.yaml");
    std::fs::create_dir_all(vocabulary.parent().unwrap()).unwrap();
    let is_a = "version: 3\nnamespace: \"urn:ngm:class:\"\nrelations:\n  \
                is-a: { owl: \"rdfs:subClassOf\", characteristics: [transitive] }\n";
    std::fs::write(vocabulary, is_a).unwrap();
    related("is-a:\n- '[[Other]]'\n");
    c.sync(true).await;
    let recorded = c.onto.store().iter().any(|quad| {
        let quad = quad.unwrap().to_string();
        quad.contains("#subClassOf>") && quad.contains("<urn:ngm:graph:provenance>")
    });
    assert!(recorded, "the relation is in the history");
    let more = c.past("urn:t:More", &*c.graph().await).await;
    assert!(!more.is_empty());
    related("");
    c.sync(true).await;
    for forgotten in ["historyGiver", "historyGiversKept"] {
        let ns = "https://narrativegoldmine.com/ns/v1#";
        let all = format!("GRAPH <urn:ngm:graph:migrations> {{ ?s <{ns}{forgotten}> ?o }}");
        let store = c.onto.store();
        store.update(&*format!("DELETE WHERE {{ {all} }}")).unwrap();
    }
    let graph = c.graph().await;
    assert!(!c.sees(PLAN, &graph).await, "until a sync has been");
    let stats = c.try_sync(false).await;
    assert_eq!(
        (stats.skipped_files, stats.total_files),
        (4, 4),
        "nothing read"
    );
    let graph = c.graph().await;
    assert!(c.sees(PLAN, &graph).await && c.sees("urn:t:Other", &graph).await);
    assert!(!c.sees("urn:t:Hidden", &graph).await);
    let seen = c.past("urn:t:More", &graph).await;
    assert!(seen.is_disjoint(&more), "{seen:?}");
}

/// A token is of one file: none is handed on with the text.
#[actix_rt::test]
async fn a_copy_and_a_new_file_do_not_speak_for_the_old_one() {
    // A copy, and then the first one is private.
    let c = Corpus::recorded().await;
    let past = c.before().await;
    std::fs::copy(c.page("Plan"), c.page("Copy of the plan")).unwrap();
    c.sync(false).await;
    assert!(c.sees(PLAN, &*c.graph().await).await, "both are public");
    c.write("Plan", "Plan", false);
    c.sync(false).await;
    check(&c, &GraphData::new(), &past, "a copy").await;

    // Deleted, and later there is another file at its path.
    let c = Corpus::recorded().await;
    let past = c.before().await;
    std::fs::remove_file(c.page("Plan")).unwrap();
    c.sync(false).await;
    c.write("Plan", "Plan", true);
    c.sync(false).await;
    check(&c, &GraphData::new(), &past, "the same path").await;
}

/// The settings are put back to a time before the page existed, or are lost.
#[actix_rt::test]
async fn an_older_settings_database() {
    for lost in [false, true] {
        for private in [false, true] {
            let c = Corpus::new().await;
            c.write("Other", "Other", true);
            c.sync(true).await;
            let old = c.copy_of_the_settings();
            c.write("Plan", "Plan", true);
            c.sync(true).await;
            let past = c.before().await;
            c.replace_settings((!lost).then_some(&*old)).await;
            c.write("Plan", "Plan", !private);
            c.write("Namesake", "Plan", true);
            let case = format!("lost: {lost}, private: {private}");
            let seen = c.past(PLAN, &*c.graph().await).await;
            assert!(!lost || seen.is_disjoint(&past), "{case}, before the sync");
            c.sync(false).await;
            let seen = c.past(PLAN, &*c.graph().await).await;
            assert!(seen.is_disjoint(&past), "{case}: {seen:?}");
            c.sync(true).await;
            let seen = c.past(PLAN, &*c.graph().await).await;
            assert!(seen.is_disjoint(&past), "{case}: {seen:?}");
        }
    }
}

/// Settings that are lost hide the past, but nobody knows that a page was withdrawn: with the right
/// ones it is there again.
#[actix_rt::test]
async fn settings_that_are_put_back() {
    let c = Corpus::recorded().await;
    let past = c.before().await;
    let kept = c.copy_of_the_settings();
    c.replace_settings(None).await;
    // Another page comes with the class, and is private again when the right settings are back.
    for full in [false, true] {
        c.write("Second", "Plan", true);
        c.sync(full).await;
        assert!(!c.sees(PLAN, &*c.graph().await).await, "full: {full}");
        c.write("Second", "Elsewhere", false);
        c.replace_settings(Some(&kept)).await;
        c.sync(false).await;
        assert_eq!(c.before().await, past, "full: {full}");
        c.replace_settings(None).await;
    }
}

/// Every page is read once when the settings were lost, and not at each start from then on: also if a
/// page left the corpus meanwhile, of which the new settings know nothing.
#[actix_rt::test]
async fn after_lost_settings_every_page_is_read_once() {
    let c = Corpus::recorded().await;
    c.write("Third", "Third", true);
    c.sync(true).await;
    c.replace_settings(None).await;
    std::fs::remove_file(c.page("Third")).unwrap();
    assert_eq!(c.try_sync(false).await.skipped_files, 0);
    let graph = c.graph().await;
    let left: Vec<_> = graph.nodes.iter().map(|n| n.label.clone()).collect();
    let stats = c.try_sync(false).await;
    assert_eq!((stats.skipped_files, stats.total_files), (2, 2), "{left:?}");
    assert!(!c.sees("urn:t:Third", &graph).await);
}

/// The page is public again with its class, before a closing has succeeded.
#[actix_rt::test]
async fn a_page_that_comes_back_does_not_bring_its_past() {
    for event in [
        Event::Private,
        Event::PrivateWithAnotherClass,
        Event::Deleted,
    ] {
        for full in [false, true] {
            let (c, loaded, past) = after(event, Other::None).await;
            c.sync_that_cannot_close(full, true).await;
            c.write("Plan", "Plan", true);
            c.sync(full).await;
            let case = format!("{event:?}, full: {full}");
            check(&c, &GraphData::new(), &past, &case).await;
            check_later(&c, &GraphData::new(), &past, &case).await;
            drop(loaded);
        }
    }
}

/// A class that is recorded while an earlier closing is still due.
#[actix_rt::test]
async fn a_class_that_is_new_while_closings_fail() {
    for full in [false, true] {
        let (c, _, _) = after(Event::Deleted, Other::New).await;
        c.sync_that_cannot_close(full, true).await;
        c.write("New", "Fresh", true);
        c.sync_that_cannot_close(true, true).await;
        assert!(!c.sees("urn:t:Fresh", &*c.graph().await).await);
        c.sync(true).await;
        let before = c.past("urn:t:Fresh", &*c.graph().await).await;
        assert!(!before.is_empty());
        c.write("New", "Elsewhere", false);
        c.write("Another", "Fresh", true);
        c.sync_that_cannot_close(full, true).await;
        c.sync(full).await;
        let seen = c.past("urn:t:Fresh", &*c.graph().await).await;
        assert!(seen.is_disjoint(&before), "full: {full}");
    }
}

/// Nothing of these was ever public with the class.
#[actix_rt::test]
async fn private_pages_beside_the_public_one_close_nothing() {
    for full in [false, true] {
        let c = Corpus::recorded().await;
        let past = c.before().await;
        c.write("Draft", "Plan", false);
        c.write("Sub/Plan", "Plan", false);
        c.sync(full).await;
        c.write("Draft", "Elsewhere", false);
        c.sync(true).await;
        assert!(c.before().await.is_superset(&past), "full: {full}");
        // The copy is the only one that is left, and public now.
        std::fs::remove_file(c.page("Plan")).unwrap();
        c.write("Sub/Plan", "Plan", true);
        c.sync(full).await;
        check(&c, &GraphData::new(), &past, "the copy").await;
    }
}

/// An unreadable page is not withdrawn. While a full sync has no node of it, its past is not shown.
#[actix_rt::test]
async fn a_page_that_cannot_be_read_for_a_while() {
    for full in [false, true] {
        let c = Corpus::recorded().await;
        let past = c.before().await;
        std::fs::write(c.page("Plan"), [0xff, 0xfe, 0x00]).unwrap();
        c.try_sync(full).await;
        assert_eq!(c.sees(PLAN, &*c.graph().await).await, !full);
        c.write("Second", "Plan", true);
        c.try_sync(full).await;
        c.write("Plan", "Plan", true);
        c.sync(false).await;
        assert!(c.before().await.is_superset(&past), "full: {full}");
        // Not when it turns out to be private.
        std::fs::write(c.page("Plan"), [0xff, 0xfe, 0x00]).unwrap();
        c.try_sync(full).await;
        c.write("Plan", "Elsewhere", false);
        c.sync(false).await;
        check(&c, &GraphData::new(), &past, &format!("full: {full}")).await;
    }
}

/// A power user may query the store directly, and the nodes have the token of their file. The record must not lead
/// from a class to a file.
#[actix_rt::test]
async fn the_record_does_not_name_a_file() {
    let c = Corpus::recorded().await;
    let tokens: Vec<String> = c
        .graph()
        .await
        .nodes
        .iter()
        .filter_map(|n| n.metadata.get("file_token").cloned())
        .collect();
    assert!(tokens.len() >= 2);
    let mut noted = 0;
    for quad in c.onto.store().iter() {
        let quad = quad.unwrap();
        if quad.graph_name.to_string() == "<urn:ngm:graph:migrations>" {
            let quad = quad.to_string();
            noted += usize::from(quad.contains("#historyGiver>"));
            assert!(!tokens.iter().any(|token| quad.contains(token)), "{quad}");
            assert!(!quad.contains("Plan.md"), "{quad}");
        }
    }
    assert_eq!(noted, 2);
    let export = visionclaw_adapters::rdf_serializer::export_dataset(
        c.onto.store(),
        visionclaw_adapters::rdf_serializer::DatasetFormat::NQuads,
    );
    let export = String::from_utf8(export.unwrap()).unwrap();
    assert!(!export.contains("historyGiver"));
}

/// What it costs when nothing is open. `cargo test --release … -- --ignored --nocapture`
#[actix_rt::test]
#[ignore]
async fn figures_for_9900_pages() {
    let c = Corpus::new().await;
    for i in 0..9_900 {
        c.write(&format!("Page {i}"), &format!("C{i}"), true);
    }
    c.sync(true).await;
    let graph = c.graph().await;
    let settings = c.settings().await;
    let files = settings.known_file_tokens().await.unwrap();
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let givers = Givers::load(&settings).await.unwrap();
        let now = givers.of_public_classes(&graph);
        let judged = t.elapsed();
        let hidden = c.onto.classes_without_their_givers(&now).await.unwrap();
        println!(
            "reader: givers {judged:?}, with the record {:?}",
            t.elapsed()
        );
        assert!(hidden.is_empty());
        let t = std::time::Instant::now();
        withdrawn_from_history(&c.onto, HiddenClasses::none(), &now)
            .await
            .unwrap();
        println!("reader: all that is hidden in history {:?}", t.elapsed());
        // What a settling reads, twice in each sync, and then the store.
        let t = std::time::Instant::now();
        let loaded = c.graph().await;
        println!("settling, the graph loaded: {:?}", t.elapsed());
        givers.of_public_classes(&loaded);
        settings.withheld_pages().await.unwrap();
        let known = settings.known_file_tokens().await.unwrap();
        let known = known.iter().map(|token| givers.of_token(token)).collect();
        c.onto.classes_with_other_givers(&known).await.unwrap();
        println!("settling, all that it reads: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        let settled = files.iter().map(|token| givers.of_token(token)).collect();
        c.onto
            .settle_class_givers(&now, settled, &graph)
            .await
            .unwrap();
        println!("settling, in the store: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        c.sync(false).await;
        println!("a whole sync with nothing to do: {:?}", t.elapsed());
    }
}

/// The graph is lost and the history is not. What was withdrawn meanwhile is closed, whoever has the
/// class now, and what is still public has its past again when it is back in the graph.
#[actix_rt::test]
async fn a_graph_that_was_emptied() {
    for deleted in [false, true] {
        for full in [false, true] {
            let case = format!("deleted: {deleted}, full: {full}");
            let c = Corpus::recorded().await;
            let past = c.before().await;
            let others = c.past("urn:t:Other", &*c.graph().await).await;
            c.graph_store().clear_graph().await.unwrap();
            if deleted {
                std::fs::remove_file(c.page("Plan")).unwrap();
            } else {
                c.write("Plan", "Plan", false);
            }
            c.write("New", "Plan", true);
            c.sync(full).await;
            // `Other` may not be in the graph yet.
            let seen = c.past(PLAN, &*c.graph().await).await;
            assert!(seen.is_disjoint(&past), "{case}: {seen:?}");
            c.sync(true).await;
            let graph = c.graph().await;
            assert_eq!(c.past("urn:t:Other", &graph).await, others, "{case}");
            // Public again: nothing of before.
            c.write("New", "Elsewhere", true);
            c.write("Plan", "Plan", true);
            c.sync(false).await;
            check(&c, &GraphData::new(), &past, &case).await;
        }
    }
}

/// An older server recorded the class while this one was away. Who gave it then is not known, and
/// the first start, which judges by the words, is over.
#[actix_rt::test]
async fn a_history_that_an_older_server_recorded_meanwhile() {
    for full in [false, true] {
        let c = Corpus::recorded().await;
        let past = c.before().await;
        let giver = "<https://narrativegoldmine.com/ns/v1#historyGiver>";
        let of_plan = format!("GRAPH <urn:ngm:graph:migrations> {{ <{PLAN}> {giver} ?o }}");
        let store = c.onto.store();
        store
            .update(&*format!("DELETE WHERE {{ {of_plan} }}"))
            .unwrap();
        check(&c, &GraphData::new(), &past, "until a sync has been").await;
        c.sync(full).await;
        check(&c, &GraphData::new(), &past, &format!("full: {full}")).await;
        check_later(&c, &GraphData::new(), &past, &format!("full: {full}")).await;
    }
}

/// A page that is not in the graph, and a listing that does not say that it is there: it may have
/// been left out. Nothing is closed until a complete one says that it is gone.
#[actix_rt::test]
async fn a_page_that_is_not_listed_for_a_while() {
    for deleted in [false, true] {
        let mut c = Corpus::recorded().await;
        c.write("Second", "Plan", true);
        c.sync(true).await;
        let past = c.before().await;
        std::fs::write(c.page("Plan"), [0xff, 0xfe, 0x00]).unwrap();
        c.try_sync(true).await;
        if deleted {
            std::fs::remove_file(c.page("Plan")).unwrap();
        }
        c.gaps = true;
        c.try_sync(false).await;
        assert!(!c.sees(PLAN, &*c.graph().await).await);
        c.gaps = false;
        if !deleted {
            c.write("Plan", "Plan", true);
        }
        c.sync(false).await;
        assert_eq!(c.before().await.is_superset(&past), !deleted);
        assert_eq!(c.before().await.is_disjoint(&past), deleted);
    }
}

/// Neither can be read by a full sync, the second time after one that was stopped when the graph was
/// empty. One can be read again, the other is private, or is gone, or is public as well.
#[actix_rt::test]
async fn two_pages_of_a_class_that_cannot_be_read() {
    for stopped in [false, true] {
        for then in ["private", "gone", "public"] {
            let c = Corpus::recorded().await;
            c.write("Second", "Plan", true);
            c.sync(true).await;
            let past = c.before().await;
            let mut steps = 1;
            while stopped && c.graph().await.nodes.iter().any(|n| n.label == "Plan") {
                assert!(!c.sync_stopped_after(true, steps).await);
                steps += 1 + steps / 4;
            }
            for page in ["Plan", "Second"] {
                std::fs::write(c.page(page), [0xff, 0xfe, 0x00]).unwrap();
            }
            c.try_sync(!stopped).await;
            assert!(!c.sees(PLAN, &*c.graph().await).await);
            c.write("Second", "Plan", true);
            match then {
                "gone" => std::fs::remove_file(c.page("Plan")).unwrap(),
                _ => c.write("Plan", "Plan", then == "public"),
            }
            c.sync(false).await;
            let case = format!("{then}, stopped: {stopped}");
            if then == "public" {
                assert!(c.before().await.is_superset(&past), "{case}");
            } else {
                check(&c, &GraphData::new(), &past, &case).await;
            }
        }
    }
}

/// The server gets another folder as well, and the store is built anew. A page that cannot be read
/// just then is on the record of the unpublished ones, but nobody has read it as a private one.
#[actix_rt::test]
async fn a_page_that_cannot_be_read_when_the_folders_change() {
    // Also if the listing leaves it out.
    for gaps in [false, true] {
        let mut c = Corpus::recorded().await;
        let past = c.before().await;
        std::fs::write(c.page("Plan"), [0xff, 0xfe, 0x00]).unwrap();
        let more = c.dir.path().join("vault/working");
        std::fs::create_dir_all(&more).unwrap();
        let text = std::fs::read_to_string(c.page("Other")).unwrap();
        std::fs::write(more.join("Draft.md"), text.replace("Other", "Draft")).unwrap();
        c.folders.push("working".into());
        c.gaps = gaps;
        c.try_sync(false).await;
        assert!(!c.sees(PLAN, &*c.graph().await).await);
        c.gaps = false;
        c.write("Plan", "Plan", true);
        c.sync(false).await;
        assert!(c.before().await.is_superset(&past), "gaps: {gaps}");
    }
}

/// The sync that takes in the other folder is stopped, again and again, a little later each time.
#[actix_rt::test]
async fn a_stop_while_the_folders_change() {
    let mut c = Corpus::recorded().await;
    let past = c.before().await;
    std::fs::create_dir_all(c.dir.path().join("vault/working")).unwrap();
    c.folders.push("working".into());
    let (mut steps, mut stops) = (1, 0);
    while !c.sync_stopped_after(false, steps).await {
        steps += 1 + steps / 4;
        stops += 1;
    }
    assert!(stops > 8, "{stops}");
    assert!(c.before().await.is_superset(&past));
    c.sync(true).await;
    assert!(c.before().await.is_superset(&past));
}

/// Most of the corpus is not read any more, and so its pages are gone. The others are the same files.
#[actix_rt::test]
async fn a_folder_that_leaves_the_corpus() {
    let mut c = Corpus::recorded().await;
    c.write("Sub/Kept", "Kept", true);
    c.sync(true).await;
    let graph = c.graph().await;
    let (past, kept) = (c.before().await, c.past("urn:t:Kept", &graph).await);
    assert!(!kept.is_empty());
    c.folders = vec!["knowledge/Sub".into()];
    c.write("Sub/New", "Plan", true);
    c.sync(false).await;
    let now = c.graph().await;
    assert_eq!(c.past("urn:t:Kept", &now).await, kept);
    let pages = c.settings().await.get_file_sha1s().await.unwrap();
    let in_the_folder = |page: &String| page.starts_with("knowledge/Sub/");
    assert!(pages.keys().all(in_the_folder), "{pages:?}");
    // The past of `Plan` is closed and not only hidden: the new page has one of its own.
    c.sync(true).await;
    let seen = c.before().await;
    assert!(!seen.is_empty() && seen.is_disjoint(&past), "{seen:?}");
    assert!(c.past(PLAN, &graph).await.is_disjoint(&past));
}

/// The settings are lost, and the store is of a server that kept no record. The files of the lost
/// settings do not get on record: no database would ever know them again.
#[actix_rt::test]
async fn lost_settings_and_a_store_without_a_record() {
    let c = Corpus::recorded().await;
    let past = c.before().await;
    let giver = "<https://narrativegoldmine.com/ns/v1#historyGiver>";
    let all = format!("GRAPH <urn:ngm:graph:migrations> {{ ?class {giver} ?o }}");
    let store = c.onto.store();
    store.update(&*format!("DELETE WHERE {{ {all} }}")).unwrap();
    c.replace_settings(None).await;
    c.sync(false).await;
    c.sync(true).await;
    let seen = c.before().await;
    assert!(!seen.is_empty() && seen.is_disjoint(&past), "{seen:?}");
}

/// Another corpus has other files, also at the same paths and with the same words. Its classes have
/// a past of their own from then on.
#[actix_rt::test]
async fn another_corpus() {
    let mut c = Corpus::recorded().await;
    let (graph, past) = (c.graph().await, c.before().await);
    let others = c.past("urn:t:Other", &graph).await;
    c.root = "another";
    std::fs::create_dir_all(c.dir.path().join("another/knowledge")).unwrap();
    c.write("Plan", "Plan", true);
    c.write("Other", "Other", true);
    c.sync(false).await;
    for _ in 0..2 {
        let now = c.graph().await;
        for (class, past) in [(PLAN, &past), ("urn:t:Other", &others)] {
            assert!(c.past(class, &graph).await.is_disjoint(past));
            let seen = c.past(class, &now).await;
            assert!(!seen.is_empty() && seen.is_disjoint(past), "{seen:?}");
        }
        c.sync(true).await;
    }
}

/// The graph is lost, and the sync after that is stopped, a little later each time. Nothing says that
/// a page was withdrawn, so nothing is closed, but what was withdrawn meanwhile is.
#[actix_rt::test]
async fn a_stop_while_an_emptied_graph_is_filled() {
    for withdrawn in [false, true] {
        let c = Corpus::recorded().await;
        let past = c.before().await;
        let others = c.past("urn:t:Other", &*c.graph().await).await;
        c.graph_store().clear_graph().await.unwrap();
        if withdrawn {
            c.write("Plan", "Plan", false);
            c.write("New", "Plan", true);
        }
        let mut steps = 1;
        while !c.sync_stopped_after(false, steps).await {
            steps += 1 + steps / 4;
        }
        c.sync(true).await;
        assert_eq!(c.past("urn:t:Other", &*c.graph().await).await, others);
        assert_eq!(c.before().await.is_superset(&past), !withdrawn);
        assert_eq!(c.before().await.is_disjoint(&past), withdrawn);
    }
}
