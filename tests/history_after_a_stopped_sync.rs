//! Full syncs that find a page private that had a class before, also after one that was stopped when
//! it had emptied the graph. What the history has of the page is closed, whatever class the page
//! names today and whichever other page has the old one now.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};

use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{
    CorpusPage, CorpusSource, LocalDirectorySource, SourceDescriptor,
};
use visionclaw_server::services::github_sync_service::GitHubSyncService;

const UNFINISHED: &str = "corpus_full_sync_unfinished";
const CLASSES_BEFORE: &str = "corpus_classes_before_full_sync";
const UNREAD: &str = "corpus_history_unread_classes";

/// The vault. The page called `Zz` comes last, and if `stuck`, the sync gets no further.
struct Vault {
    files: LocalDirectorySource,
    stuck: bool,
    reached: tokio::sync::Notify,
    /// Whether the listing leaves out the page called `Plan`, and says that it is not complete.
    cut_short: bool,
    incomplete: AtomicU64,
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
        let mut pages = self.files.list_pages().await?;
        pages.sort_by_key(|page| (page.name.starts_with("Zz"), page.path.clone()));
        if self.cut_short {
            pages.retain(|page| page.name != "Plan.md");
            self.incomplete.fetch_add(1, Ordering::SeqCst);
        }
        Ok(pages)
    }
    async fn files_left_out(&self) -> Result<Vec<String>, String> {
        self.files.files_left_out().await
    }
    fn incomplete_listings(&self) -> u64 {
        self.files.incomplete_listings() + self.incomplete.load(Ordering::SeqCst)
    }
    fn page_at(&self, path: &str) -> Option<CorpusPage> {
        self.files.page_at(path)
    }
    async fn list_pages_under(&self, folder: &str) -> Result<Vec<CorpusPage>, String> {
        self.files.list_pages_under(folder).await
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        if self.stuck && page.name.starts_with("Zz") {
            self.reached.notify_one();
            std::future::pending::<()>().await;
        }
        self.files.fetch_page(page).await
    }
}

struct Corpus {
    dir: tempfile::TempDir,
    onto: Arc<OxigraphOntologyRepository>,
}

impl Corpus {
    /// `Plan` and `Other` are public and in the history.
    async fn recorded() -> Self {
        static KEY: Once = Once::new();
        KEY.call_once(|| {
            for var in ["ACSP_PANEL_KEY_FILE", "VISIONCLAW_NOSTR_KEY_FILE"] {
                std::env::remove_var(var);
            }
            std::env::set_var("ACSP_PANEL_NOSTR_PRIVKEY", "1".repeat(64));
        });
        let dir = tempfile::tempdir().unwrap();
        for base in ["knowledge", "working"] {
            std::fs::create_dir_all(dir.path().join("vault").join(base)).unwrap();
        }
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        let c = Self {
            dir,
            onto: Arc::new(onto.unwrap()),
        };
        c.write("knowledge/Plan", "Plan", true);
        c.write("knowledge/Other", "Other", true);
        c.write("knowledge/Zz", "Last", true);
        c.sync(true).await;
        c
    }

    fn page(&self, page: &str) -> std::path::PathBuf {
        self.dir.path().join(format!("vault/{page}.md"))
    }

    fn write(&self, page: &str, class: &str, public: bool) {
        let title = page.rsplit('/').next().unwrap();
        let text = format!(
            "---\ntype: Class\npublic: {public}\nresource: \"urn:t:{class}\"\ntitle: {title}\n---\n\nA class.\n"
        );
        std::fs::write(self.page(page), text).unwrap();
    }

    async fn settings(&self) -> SqliteSettingsRepository {
        let path = self.dir.path().join("settings.sqlite3");
        SqliteSettingsRepository::open(&path).await.unwrap()
    }

    async fn noted(&self, key: &str) -> String {
        let noted = self.settings().await.get_sync_config(key).await;
        noted.unwrap().unwrap_or_default()
    }

    async fn note(&self, key: &str, value: &str) {
        let settings = self.settings().await;
        settings.set_sync_config(key, value).await.unwrap();
    }

    fn graph(&self) -> OxigraphGraphRepository {
        OxigraphGraphRepository::from_store(self.onto.store().clone())
    }

    async fn service(&self, stuck: bool) -> (Arc<Vault>, GitHubSyncService) {
        self.service_of(stuck, false).await
    }

    async fn service_of(&self, stuck: bool, cut_short: bool) -> (Arc<Vault>, GitHubSyncService) {
        let vault = Arc::new(Vault {
            files: LocalDirectorySource::new(
                self.dir.path().join("vault"),
                vec!["knowledge".into(), "working".into()],
            ),
            stuck,
            reached: tokio::sync::Notify::new(),
            cut_short,
            incomplete: AtomicU64::new(0),
        });
        let service = GitHubSyncService::new(
            vault.clone(),
            Arc::new(self.graph()) as Arc<dyn KnowledgeGraphRepository>,
            self.onto.clone(),
            Arc::new(self.settings().await),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        );
        (vault, service)
    }

    async fn sync(&self, full: bool) {
        let (_, service) = self.service(false).await;
        let stats = service.sync_graphs_with(full).await.unwrap();
        assert_eq!(stats.errors, Vec::<String>::new());
    }

    /// A full sync that ends when it has emptied the graph and comes to the last page.
    async fn stopped_sync(&self) {
        let (vault, service) = self.service(true).await;
        tokio::select! {
            done = service.sync_graphs_with(true) => panic!("not stopped: {done:?}"),
            _ = vault.reached.notified() => {}
        }
        assert_eq!(self.noted(UNFINISHED).await, "1");
    }

    /// From when on the history of the class is shown; `None` if all of it is.
    async fn start(&self, class: &str) -> Option<String> {
        let starts = self.onto.class_history_starts().await.unwrap();
        let start = starts.get(&format!("urn:t:{class}"));
        start.map(|at| at.to_rfc3339())
    }

    /// The history of `Plan` is closed, that of the page that has the class now is shown from then
    /// on, and nothing happened to `Other`.
    async fn only_the_past_of_plan_is_closed(&self, case: &str) {
        assert!(self.start("Plan").await.is_some(), "{case}");
        self.sync(true).await;
        let start = self.start("Plan").await.expect(case);
        let recorded = self.onto.latest_history_instant().unwrap().unwrap();
        assert!(start <= recorded.to_rfc3339(), "{case}: {start}");
        let open = self.onto.classes_with_open_history().await.unwrap();
        assert!(open.contains("urn:t:Plan"), "{case}: it has a new history");
        self.sync(true).await;
        assert_eq!(self.start("Plan").await, Some(start), "{case}: once");
        assert_eq!(self.start("Other").await, None, "{case}");
    }
}

/// How often the full sync before was stopped, and whether the one that finds it is a full one.
const COURSES: [(usize, bool); 5] = [(0, true), (0, false), (1, true), (1, false), (2, false)];

#[actix_rt::test]
async fn a_page_that_is_private_and_names_another_class() {
    for (stops, full) in COURSES {
        let c = Corpus::recorded().await;
        if stops > 0 {
            c.stopped_sync().await;
            let graph = c.graph().load_graph().await.unwrap();
            assert!(graph.nodes.iter().all(|n| n.owl_class_iri.is_none()));
        }
        c.write("knowledge/Plan", "Elsewhere", false);
        c.write("knowledge/Namesake", "Plan", true);
        if stops > 1 {
            // This one stores the new page, and does not come to the last one.
            for i in 0..50 {
                c.write(
                    &format!("knowledge/Quite another {i}"),
                    &format!("F{i}"),
                    true,
                );
            }
            let kept = c.noted(CLASSES_BEFORE).await;
            c.stopped_sync().await;
            let graph = c.graph().load_graph().await.unwrap();
            let class = |iri: &str| {
                let mut nodes = graph.nodes.iter();
                nodes.any(|n| n.owl_class_iri.as_deref() == Some(iri))
            };
            assert!(class("urn:t:Plan") && !class("urn:t:Last"), "half of it");
            assert_eq!(c.noted(CLASSES_BEFORE).await, kept, "of the whole graph");
        }
        c.sync(full).await;
        let case = format!("stops: {stops}, full: {full}");
        assert_eq!(c.noted(UNFINISHED).await.replace('0', ""), "", "{case}");
        assert_eq!(c.noted(CLASSES_BEFORE).await, "", "{case}: dropped");
        c.only_the_past_of_plan_is_closed(&case).await;
    }
}

/// The other page had the class before. The history does not say which of the two gave a version, so
/// all of it up to now is closed, as by an ordinary sync.
#[actix_rt::test]
async fn one_of_two_public_pages_with_the_class_becomes_private() {
    for (stops, full) in COURSES {
        let c = Corpus::recorded().await;
        c.write("knowledge/Namesake", "Plan", true);
        c.sync(true).await;
        assert_eq!(c.start("Plan").await, None);
        for _ in 0..stops {
            c.stopped_sync().await;
        }
        c.write("knowledge/Plan", "Elsewhere", false);
        c.sync(full).await;
        c.only_the_past_of_plan_is_closed(&format!("stops: {stops}, full: {full}"))
            .await;
    }
}

/// The other page had the class before, so it is not the deleted one under another name.
#[actix_rt::test]
async fn one_of_two_public_pages_with_the_class_is_deleted() {
    for (stops, full) in COURSES {
        let c = Corpus::recorded().await;
        c.write("knowledge/Namesake", "Plan", true);
        c.sync(true).await;
        assert_eq!(c.start("Plan").await, None);
        for _ in 0..stops {
            c.stopped_sync().await;
        }
        std::fs::remove_file(c.page("knowledge/Plan")).unwrap();
        c.sync(full).await;
        c.only_the_past_of_plan_is_closed(&format!("stops: {stops}, full: {full}"))
            .await;
    }
}

/// A listing that is not complete does not say that the page is gone. The next one that is does.
#[actix_rt::test]
async fn a_deleted_page_that_an_incomplete_listing_leaves_out() {
    for stopped in [false, true] {
        let c = Corpus::recorded().await;
        c.write("knowledge/Namesake", "Plan", true);
        c.sync(true).await;
        if stopped {
            c.stopped_sync().await;
        }
        std::fs::remove_file(c.page("knowledge/Plan")).unwrap();
        let (_, service) = c.service_of(false, true).await;
        let stats = service.sync_graphs_with(true).await.unwrap();
        assert!(
            stats.errors[0].starts_with("incomplete listing"),
            "{stats:?}"
        );
        assert_eq!(c.start("Plan").await, None, "stopped: {stopped}");
        c.sync(false).await;
        c.only_the_past_of_plan_is_closed(&format!("stopped: {stopped}"))
            .await;
    }
}

/// Neither could be read by a full sync. One can be again; the other is private or deleted.
#[actix_rt::test]
async fn one_of_two_unreadable_pages_with_the_class_is_withdrawn() {
    for deleted in [false, true] {
        let c = Corpus::recorded().await;
        c.write("knowledge/Namesake", "Plan", true);
        c.sync(true).await;
        for page in ["knowledge/Plan", "knowledge/Namesake"] {
            std::fs::write(c.page(page), [0xff, 0xfe, 0x00]).unwrap();
        }
        let (_, service) = c.service(false).await;
        service.sync_graphs_with(true).await.unwrap();
        assert_eq!(c.start("Plan").await, None, "only unreadable");
        c.write("knowledge/Namesake", "Plan", true);
        if deleted {
            std::fs::remove_file(c.page("knowledge/Plan")).unwrap();
        } else {
            c.write("knowledge/Plan", "Elsewhere", false);
        }
        c.sync(false).await;
        c.only_the_past_of_plan_is_closed(&format!("deleted: {deleted}"))
            .await;
    }
}

/// None of these was public with the class, so nothing is closed.
#[actix_rt::test]
async fn private_pages_beside_a_public_one_close_nothing() {
    for (stops, full) in COURSES {
        let c = Corpus::recorded().await;
        for _ in 0..stops {
            c.stopped_sync().await;
        }
        c.write("knowledge/Draft", "Plan", false);
        // It has the node of the public page.
        c.write("working/Plan", "Plan", false);
        c.write("knowledge/Namesake", "Plan", true);
        c.sync(full).await;
        c.sync(true).await;
        let case = format!("stops: {stops}, full: {full}");
        assert_eq!(c.start("Plan").await, None, "{case}");
        assert_eq!(c.start("Other").await, None, "{case}");
    }
}

/// The page cannot be read by the sync that finishes the work, and turns out to be private later.
#[actix_rt::test]
async fn a_page_that_is_unreadable_after_the_stop() {
    for private in [false, true] {
        let c = Corpus::recorded().await;
        c.stopped_sync().await;
        std::fs::write(c.page("knowledge/Plan"), [0xff, 0xfe, 0x00]).unwrap();
        let (_, service) = c.service(false).await;
        service.sync_graphs().await.unwrap();
        assert_eq!(c.start("Plan").await, None, "only unreadable");
        c.write("knowledge/Namesake", "Plan", true);
        let class = if private { "Elsewhere" } else { "Plan" };
        c.write("knowledge/Plan", class, !private);
        c.sync(false).await;
        assert_eq!(c.start("Plan").await.is_some(), private);
        assert_eq!(c.start("Other").await, None);
    }
}

/// Stopped when the classes were noted and the graph was whole: before the sync was marked as
/// unfinished, or after that.
#[actix_rt::test]
async fn a_stop_before_the_graph_is_emptied() {
    let c = Corpus::recorded().await;
    c.stopped_sync().await;
    let kept = c.noted(CLASSES_BEFORE).await;
    for unfinished in ["0", "1"] {
        for full in [false, true] {
            let c = Corpus::recorded().await;
            c.note(CLASSES_BEFORE, &kept).await;
            c.note(UNFINISHED, unfinished).await;
            c.write("knowledge/Plan", "Elsewhere", false);
            c.write("knowledge/Namesake", "Plan", true);
            c.sync(full).await;
            c.only_the_past_of_plan_is_closed(&format!("{unfinished}, full: {full}"))
                .await;
        }
    }
}

/// A list that is left of a sync that was finished is of another time.
#[actix_rt::test]
async fn a_list_left_over_does_not_count() {
    let c = Corpus::recorded().await;
    c.stopped_sync().await;
    let old = c.noted(CLASSES_BEFORE).await;
    let old = old.replace("urn:t:Plan", "urn:t:Then");
    let old = old.replace("urn:t:Other", "urn:t:Plan");
    let old = old.replace("urn:t:Then", "urn:t:Other");
    c.sync(true).await;
    c.note(CLASSES_BEFORE, &old).await;
    c.stopped_sync().await;
    assert_ne!(c.noted(CLASSES_BEFORE).await, old);
    c.write("knowledge/Plan", "Elsewhere", false);
    c.write("knowledge/Namesake", "Plan", true);
    c.sync(false).await;
    c.only_the_past_of_plan_is_closed("left over").await;
}

/// If the histories cannot be closed, the next sync does it, and still knows whose classes they were.
#[actix_rt::test]
async fn histories_that_could_not_be_closed_are_closed_by_the_next_sync() {
    let c = Corpus::recorded().await;
    c.write("knowledge/Plan", "Elsewhere", false);
    c.write("knowledge/Namesake", "Plan", true);
    c.note(UNREAD, "no list").await;
    let (_, service) = c.service(false).await;
    let stats = service.sync_graphs_with(true).await.unwrap();
    assert!(
        stats.errors[0].starts_with("closing histories"),
        "{stats:?}"
    );
    assert_eq!(c.start("Plan").await, None);
    c.note(UNREAD, "{}").await;
    c.sync(false).await;
    c.only_the_past_of_plan_is_closed("failed once").await;
}

/// The limit ADR-2040 names: with a deleted page the full sync cannot tell this from a page that got
/// another name, and after a stop the next sync is always a full one.
#[actix_rt::test]
async fn a_page_that_takes_the_place_of_a_deleted_one() {
    for (stops, full) in COURSES {
        let c = Corpus::recorded().await;
        for _ in 0..stops {
            c.stopped_sync().await;
        }
        std::fs::remove_file(c.page("knowledge/Plan")).unwrap();
        c.write("knowledge/Namesake", "Plan", true);
        c.sync(full).await;
        let ordinary = stops == 0 && !full;
        let case = format!("stops: {stops}, full: {full}");
        assert_eq!(c.start("Plan").await.is_some(), ordinary, "{case}");
        assert_eq!(c.start("Other").await, None, "{case}");
    }
}
