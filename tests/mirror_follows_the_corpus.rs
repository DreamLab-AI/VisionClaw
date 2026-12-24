//! The markdown mirror is filled once from GitHub; the corpus moves on. A copy
//! may be read only while the page it was made from is still shown with that
//! text, and a sync that read its source completely deletes the others.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use actix_web::body::MessageBody;
use sha1::{Digest, Sha1};
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::metadata::{Metadata, MetadataStore};
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::handlers::api_handler::files::serve_mirrored_page;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{CorpusPage, CorpusSource, SourceDescriptor};
use visionclaw_server::services::github_sync_service::GitHubSyncService;
use visionclaw_server::services::markdown_mirror::MirrorPaths;

const PRIVATE: &str = "---\npublic: false\n---\n\nHeld back.\n";

fn public(body: &str) -> String {
    format!("---\npublic: true\n---\n\n{body}\n")
}

fn hex_sha1(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha1::digest(bytes))
}

/// A repository in memory that lists pages as GitHub does, by git blob id.
#[derive(Default)]
struct FakeGitHub {
    bases: Vec<String>,
    pages: Mutex<BTreeMap<String, String>>,
    /// The listing leaves out this path and says that it is not complete.
    cut_short: Mutex<Option<String>>,
    incomplete: AtomicU64,
    listing_fails: AtomicBool,
    unreadable: Mutex<Option<String>>,
}

#[async_trait::async_trait]
impl CorpusSource for FakeGitHub {
    fn describe(&self) -> SourceDescriptor {
        SourceDescriptor {
            kind: "github",
            location: "synthetic/corpus@main".into(),
            base_paths: self.bases.clone(),
        }
    }
    fn base_paths(&self) -> &[String] {
        &self.bases
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        if self.listing_fails.load(Ordering::SeqCst) {
            return Err("no listing".into());
        }
        let left_out = self.cut_short.lock().unwrap().clone();
        if left_out.is_some() {
            self.incomplete.fetch_add(1, Ordering::SeqCst);
        }
        let pages = self.pages.lock().unwrap();
        Ok(pages
            .iter()
            .filter(|(path, _)| Some(*path) != left_out.as_ref())
            .map(|(path, text)| CorpusPage {
                name: path.rsplit('/').next().unwrap().into(),
                path: path.clone(),
                change_marker: hex_sha1(format!("blob {}\0{text}", text.len())),
                size: text.len() as u64,
                fetch_ref: path.clone(),
            })
            .collect())
    }
    fn incomplete_listings(&self) -> u64 {
        self.incomplete.load(Ordering::SeqCst)
    }
    async fn list_pages_under(&self, _: &str) -> Result<Vec<CorpusPage>, String> {
        Err("no such folder".into())
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        if self.unreadable.lock().unwrap().as_ref() == Some(&page.path) {
            return Err("not readable now".into());
        }
        let pages = self.pages.lock().unwrap();
        pages.get(&page.path).cloned().ok_or("gone".into())
    }
}

struct Harness {
    dir: tempfile::TempDir,
    source: Arc<FakeGitHub>,
    service: GitHubSyncService,
    graph: Arc<OxigraphGraphRepository>,
}

impl Harness {
    /// `pruned`: whether the syncs know the mirror, or only the route's own
    /// check stands between a reader and an old copy.
    async fn new(pruned: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("pages")).unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        let onto = Arc::new(onto.unwrap());
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let settings = SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3")).await;
        let source = Arc::new(FakeGitHub {
            bases: vec!["knowledge".into(), "working".into()],
            ..Default::default()
        });
        let service = GitHubSyncService::new(
            source.clone(),
            graph.clone() as Arc<dyn KnowledgeGraphRepository>,
            onto,
            Arc::new(settings.unwrap()),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        )
        .with_mirror(pruned.then(|| MirrorPaths {
            pages: dir.path().join("pages"),
            metadata: dir.path().join("metadata.json"),
        }));
        let h = Self {
            dir,
            source,
            service,
            graph,
        };
        h.publish("knowledge/Stays.md", &public("Stays."));
        h.publish("working/Stays Too.md", &public("Stays too."));
        h
    }

    fn publish(&self, path: &str, text: &str) {
        let mut pages = self.source.pages.lock().unwrap();
        pages.insert(path.into(), text.into());
    }

    fn delete(&self, path: &str) {
        self.source.pages.lock().unwrap().remove(path);
    }

    fn pages(&self) -> std::path::PathBuf {
        self.dir.path().join("pages")
    }

    fn listed(&self) -> MetadataStore {
        let text = std::fs::read_to_string(self.dir.path().join("metadata.json"));
        text.map(|t| serde_json::from_str(&t).unwrap())
            .unwrap_or_default()
    }

    /// What `FileService` leaves for a page it mirrored.
    fn mirror(&self, path: &str) {
        let text = self.source.pages.lock().unwrap()[path].clone();
        let name = path.rsplit('/').next().unwrap();
        std::fs::write(self.pages().join(name), &text).unwrap();
        self.put_on_the_list(name, &text, Some("blob".into()));
    }

    fn put_on_the_list(&self, name: &str, text: &str, blob: Option<String>) {
        let mut list = self.listed();
        list.insert(
            name.into(),
            Metadata {
                file_name: name.into(),
                sha1: hex_sha1(text),
                file_blob_sha: blob,
                ..Default::default()
            },
        );
        let json = serde_json::to_string(&list).unwrap();
        std::fs::write(self.dir.path().join("metadata.json"), json).unwrap();
    }

    fn holds(&self, name: &str) -> bool {
        std::fs::symlink_metadata(self.pages().join(name)).is_ok()
    }

    async fn loaded(&self) -> Arc<GraphData> {
        self.graph.load_graph().await.unwrap()
    }

    async fn read(&self, name: &str) -> (u16, String) {
        let (graph, synced) = (
            self.loaded().await,
            self.service.synced_pages().await.unwrap(),
        );
        answer(&self.pages(), name, Some((&graph, &synced)))
    }

    async fn sync(&self) {
        let stats = self.service.sync_graphs().await.unwrap();
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    }
}

type Corpus<'a> = (
    &'a GraphData,
    &'a visionclaw_server::services::markdown_mirror::SyncedPages,
);

fn answer(dir: &Path, name: &str, corpus: Option<Corpus<'_>>) -> (u16, String) {
    let reply = serve_mirrored_page(dir, name, corpus, None, true);
    let status = reply.status().as_u16();
    let body = reply.into_body().try_into_bytes().unwrap_or_default();
    (status, String::from_utf8_lossy(&body).replace(name, "NAME"))
}

#[actix_rt::test]
async fn a_copy_is_read_only_while_its_page_is_shown_with_that_text() {
    let h = Harness::new(false).await;
    for page in ["Hidden", "Deleted", "Edited"] {
        h.publish(&format!("knowledge/{page}.md"), &public("First text."));
        h.mirror(&format!("knowledge/{page}.md"));
    }
    h.mirror("knowledge/Stays.md");
    assert_eq!(h.read("Stays.md").await.0, 404, "nothing is synced yet");
    h.sync().await;
    for page in ["Hidden.md", "Deleted.md", "Edited.md", "Stays.md"] {
        assert_eq!(h.read(page).await.0, 200, "{page}");
    }

    h.publish("knowledge/Hidden.md", PRIVATE);
    h.delete("knowledge/Deleted.md");
    h.publish("knowledge/Edited.md", &public("Second text."));
    h.sync().await;
    let unknown = h.read("Unknown.md").await;
    assert_eq!(unknown.0, 404);
    for page in ["Hidden.md", "Deleted.md", "Edited.md"] {
        assert!(h.holds(page), "the copy still lies there");
        assert_eq!(h.read(page).await, unknown, "{page}");
    }
    assert_eq!(h.read("Stays.md").await, (200, public("Stays.")));

    // No graph, an empty one, no sync record: closed.
    let graph = h.loaded().await;
    let synced = h.service.synced_pages().await.unwrap();
    let read = |corpus| answer(&h.pages(), "Stays.md", corpus);
    assert_eq!(read(Some((&graph, &synced))).0, 200);
    assert_eq!(read(None), unknown);
    assert_eq!(read(Some((&GraphData::new(), &synced))), unknown);
}

/// `knowledge/X.md`, `working/X.md` and `knowledge/topic/X.md` are all `X.md` in
/// the mirror.
#[actix_rt::test]
async fn of_pages_with_one_flat_name_only_the_one_shown_is_read() {
    let h = Harness::new(false).await;
    h.publish("knowledge/X.md", &public("From knowledge."));
    h.publish("working/X.md", &public("From working."));
    h.mirror("knowledge/X.md");
    h.sync().await;
    assert_eq!(h.read("X.md").await.0, 200);

    // The knowledge page is shown, so the working page's copy is not it.
    h.mirror("working/X.md");
    assert_eq!(h.read("X.md").await.0, 404);

    // The working page takes the node over; the copy is of the other.
    h.mirror("knowledge/X.md");
    h.publish("knowledge/X.md", PRIVATE);
    h.sync().await;
    assert!(h.loaded().await.nodes.iter().any(|n| n.label == "X"));
    assert_eq!(h.read("X.md").await.0, 404);

    // Two folders: the node that is left is for the other page.
    h.publish("knowledge/topic/Y.md", &public("In a folder."));
    h.publish("knowledge/Y.md", &public("At the top."));
    h.mirror("knowledge/topic/Y.md");
    h.sync().await;
    assert_eq!(h.read("Y.md").await.0, 200);
    h.publish("knowledge/topic/Y.md", PRIVATE);
    h.sync().await;
    assert_eq!(h.read("Y.md").await.0, 404);
}

#[actix_rt::test]
async fn a_complete_sync_deletes_the_copies_of_withdrawn_and_vanished_pages() {
    let h = Harness::new(true).await;
    for page in ["Hidden", "Deleted"] {
        h.publish(&format!("knowledge/{page}.md"), &public("First text."));
        h.mirror(&format!("knowledge/{page}.md"));
    }
    h.mirror("knowledge/Stays.md");
    h.sync().await;
    assert!(h.holds("Hidden.md") && h.holds("Deleted.md") && h.holds("Stays.md"));

    h.publish("knowledge/Hidden.md", PRIVATE);
    h.delete("knowledge/Deleted.md");
    h.sync().await;
    assert!(!h.holds("Hidden.md"), "withdrawn");
    assert!(!h.holds("Deleted.md"), "gone from the source");
    assert!(h.holds("Stays.md"));
    assert_eq!(h.listed().keys().collect::<Vec<_>>(), ["Stays.md"]);
}

#[actix_rt::test]
async fn a_failed_or_partial_reading_deletes_nothing() {
    let h = Harness::new(true).await;
    h.publish("knowledge/Alpha.md", &public("First text."));
    h.publish("knowledge/Beta.md", &public("First text."));
    h.mirror("knowledge/Alpha.md");
    h.sync().await;

    h.source.listing_fails.store(true, Ordering::SeqCst);
    assert!(h.service.sync_graphs().await.is_err());
    assert!(h.holds("Alpha.md"), "no listing");
    h.source.listing_fails.store(false, Ordering::SeqCst);

    *h.source.cut_short.lock().unwrap() = Some("knowledge/Alpha.md".into());
    h.service.sync_graphs().await.unwrap();
    assert!(h.holds("Alpha.md"), "a listing cut short");
    *h.source.cut_short.lock().unwrap() = None;

    h.delete("knowledge/Alpha.md");
    h.publish("knowledge/Beta.md", &public("Second text."));
    *h.source.unreadable.lock().unwrap() = Some("knowledge/Beta.md".into());
    h.service.sync_graphs().await.unwrap();
    assert!(h.holds("Alpha.md"), "a page could not be read");
    *h.source.unreadable.lock().unwrap() = None;

    h.sync().await;
    assert!(!h.holds("Alpha.md"), "read completely again");
}

#[actix_rt::test]
async fn only_files_the_mirror_wrote_are_deleted() {
    let h = Harness::new(true).await;
    let text = public("Not in the corpus.");
    let outside = h.dir.path().join("Outside.md");
    std::fs::write(&outside, &text).unwrap();
    let put = |name: &str, content: &str| std::fs::write(h.pages().join(name), content).unwrap();
    // Not on the list; on it without a GitHub marker; changed by somebody.
    put("Foreign.md", &text);
    put("Scanned.md", &text);
    h.put_on_the_list("Scanned.md", &text, None);
    put("Changed.md", "somebody's own words\n");
    h.put_on_the_list("Changed.md", &text, Some("blob".into()));
    // A link and a path out of the folder.
    std::os::unix::fs::symlink(&outside, h.pages().join("Link.md")).unwrap();
    h.put_on_the_list("Link.md", &text, Some("blob".into()));
    h.put_on_the_list("../Outside.md", &text, Some("blob".into()));
    // The one that may go.
    put("Gone.md", &text);
    h.put_on_the_list("Gone.md", &text, Some("blob".into()));

    h.sync().await;
    assert!(!h.holds("Gone.md"));
    for kept in ["Foreign.md", "Scanned.md", "Changed.md", "Link.md"] {
        assert!(h.holds(kept), "{kept}");
    }
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), text);
}
