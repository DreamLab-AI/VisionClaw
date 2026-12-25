//! The markdown mirror is filled once from GitHub; the corpus moves on. A copy
//! may be read only while the page it was made from is still shown with that
//! text. A sync deletes the copies of pages that are gone or withdrawn, and puts
//! in the texts it read.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use actix_web::body::MessageBody;
use sha1::{Digest, Sha1};
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::metadata::{Metadata, MetadataOps, MetadataStore};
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
    /// The next fetch of this path has read its text, and answers only when
    /// `release` says so.
    slow: Mutex<Option<String>>,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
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
        let text = self.pages.lock().unwrap().get(&page.path).cloned();
        let slow = self.slow.lock().unwrap().take_if(|p| *p == page.path);
        if slow.is_some() {
            self.entered.notify_one();
            self.release.notified().await;
        }
        text.ok_or("gone".into())
    }
}

fn service_over(
    source: &Arc<FakeGitHub>,
    graph: &Arc<OxigraphGraphRepository>,
    onto: &Arc<OxigraphOntologyRepository>,
    settings: &Arc<SqliteSettingsRepository>,
) -> GitHubSyncService {
    GitHubSyncService::new(
        source.clone(),
        graph.clone() as Arc<dyn KnowledgeGraphRepository>,
        onto.clone(),
        settings.clone(),
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    )
}

struct Harness {
    dir: tempfile::TempDir,
    source: Arc<FakeGitHub>,
    service: GitHubSyncService,
    graph: Arc<OxigraphGraphRepository>,
    onto: Arc<OxigraphOntologyRepository>,
    settings: Arc<SqliteSettingsRepository>,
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
        let settings = Arc::new(settings.unwrap());
        let mirror = pruned.then(|| MirrorPaths {
            pages: dir.path().join("pages"),
            metadata: dir.path().join("metadata.json"),
        });
        let service = service_over(&source, &graph, &onto, &settings).with_mirror(mirror);
        let h = Self {
            dir,
            source,
            service,
            graph,
            onto,
            settings,
        };
        h.publish("knowledge/Stays.md", &public("Stays."));
        h.publish("working/Stays Too.md", &public("Stays too."));
        h
    }

    /// Another service over the same stores and mirror, as the server has two.
    fn second_service(&self, source: &Arc<FakeGitHub>) -> GitHubSyncService {
        let mirror = MirrorPaths {
            pages: self.pages(),
            metadata: self.dir.path().join("metadata.json"),
        };
        service_over(source, &self.graph, &self.onto, &self.settings).with_mirror(Some(mirror))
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
            self.service.synced_pages_for(name).await.unwrap(),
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
    let synced = h.service.synced_pages_for("Stays.md").await.unwrap();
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
async fn a_sync_deletes_the_copies_of_withdrawn_and_vanished_pages() {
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
    assert!(!h.listed().contains_key("Hidden.md") && !h.listed().contains_key("Deleted.md"));
}

#[actix_rt::test]
async fn what_cannot_be_judged_stays_and_the_rest_goes_all_the_same() {
    let h = Harness::new(true).await;
    for page in ["Alpha", "Beta", "Hidden"] {
        let path = format!("knowledge/{page}.md");
        h.publish(&path, &public("First text."));
        h.mirror(&path);
    }
    h.sync().await;

    h.source.listing_fails.store(true, Ordering::SeqCst);
    assert!(h.service.sync_graphs().await.is_err());
    assert!(h.holds("Alpha.md"), "no listing");
    h.source.listing_fails.store(false, Ordering::SeqCst);

    // A listing cut short: Alpha may still be there, Hidden is withdrawn.
    *h.source.cut_short.lock().unwrap() = Some("knowledge/Alpha.md".into());
    h.publish("knowledge/Hidden.md", PRIVATE);
    h.service.sync_graphs().await.unwrap();
    assert!(h.holds("Alpha.md"), "not listed");
    assert_eq!(h.read("Alpha.md").await.0, 200, "and still a page");
    assert!(!h.holds("Hidden.md"), "listed and withdrawn");
    *h.source.cut_short.lock().unwrap() = None;

    // One page fails on every sync. It holds up no other.
    h.delete("knowledge/Alpha.md");
    h.publish("knowledge/Beta.md", &public("Second text."));
    *h.source.unreadable.lock().unwrap() = Some("knowledge/Beta.md".into());
    for _ in 0..2 {
        h.service.sync_graphs().await.unwrap();
        assert!(!h.holds("Alpha.md"), "gone from the source");
        assert!(h.holds("Beta.md"), "nobody knows what it is now");
        assert_eq!(h.read("Beta.md").await.0, 404);
    }
    *h.source.unreadable.lock().unwrap() = None;
    h.sync().await;
    assert_eq!(h.read("Beta.md").await, (200, public("Second text.")));
}

/// The mirror can hold the text of one page and list the other of its name.
#[actix_rt::test]
async fn a_copy_listed_for_the_other_page_of_its_name_goes_too() {
    for sync_first in [true, false] {
        let h = Harness::new(true).await;
        h.publish("knowledge/X.md", &public("From knowledge."));
        h.publish("working/X.md", &public("From working."));
        if !sync_first {
            h.sync().await;
        }
        h.mirror("working/X.md");
        let listed = public("From knowledge.");
        h.put_on_the_list("X.md", &listed, Some("blob".into()));
        if sync_first {
            h.sync().await;
            assert!(h.holds("X.md"));
        }

        h.publish("knowledge/X.md", PRIVATE);
        h.publish("working/X.md", PRIVATE);
        h.sync().await;
        assert!(!h.holds("X.md"), "sync_first: {sync_first}");
        assert!(!h.listed().contains_key("X.md"));
    }
}

#[actix_rt::test]
async fn an_edited_or_returning_page_is_mirrored_by_the_sync_that_reads_it() {
    let h = Harness::new(true).await;
    h.publish("knowledge/Edited.md", &public("First text."));
    h.publish("knowledge/Back.md", &public("First text."));
    h.mirror("knowledge/Edited.md");
    h.mirror("knowledge/Back.md");
    h.sync().await;

    h.publish("knowledge/Edited.md", &public("Second text."));
    h.publish("knowledge/Back.md", PRIVATE);
    h.publish("knowledge/Private.md", PRIVATE);
    h.sync().await;
    assert_eq!(h.read("Edited.md").await, (200, public("Second text.")));
    let entry = h.listed()["Edited.md"].clone();
    assert_eq!(entry.sha1, hex_sha1(public("Second text.")));
    assert!(!h.holds("Back.md") && !h.holds("Private.md"));

    h.publish("knowledge/Back.md", &public("Third text."));
    h.sync().await;
    assert_eq!(h.read("Back.md").await, (200, public("Third text.")));

    // What the sync wrote, it also deletes.
    h.delete("knowledge/Back.md");
    h.sync().await;
    assert!(!h.holds("Back.md"));
    // The next start keeps the mirror: each listed page has its file.
    assert!(h.listed().validate_files(h.pages().to_str().unwrap()));
}

/// The start fills an empty mirror, and would not if a sync put a page in it.
/// The answer is cut, not the copy: a sync compares the copy with its page.
#[actix_rt::test]
async fn a_copy_is_read_without_the_links_to_hidden_pages() {
    let h = Harness::new(true).await;
    let class = "---\ntype: Class\npublic: false\nowl-class: \"urn:t:Plan\"\naliases: [Second name]\n---\n\nMine.\n";
    let text = public("See [[Second name]] and [[Stays]].");
    h.publish("knowledge/Plan.md", class);
    h.publish("knowledge/Linker.md", &text);
    h.mirror("knowledge/Linker.md");
    h.sync().await;
    assert_eq!(
        h.read("Linker.md").await,
        (200, public("See  and [[Stays]]."))
    );
    let copy = || std::fs::read_to_string(h.pages().join("Linker.md")).unwrap();
    assert_eq!(copy(), text);
    h.sync().await;
    assert_eq!(copy(), text);
}

#[actix_rt::test]
async fn a_sync_does_not_begin_a_mirror() {
    let h = Harness::new(true).await;
    h.sync().await;
    assert!(h.listed().is_empty() && !h.holds("Stays.md"));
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
    // A page of the corpus whose name somebody else's file has.
    h.publish("knowledge/Foreign.md", &public("Of the corpus."));
    // The one that may go.
    put("Gone.md", &text);
    h.put_on_the_list("Gone.md", &text, Some("blob".into()));

    h.sync().await;
    assert!(!h.holds("Gone.md"));
    for kept in ["Foreign.md", "Scanned.md", "Changed.md", "Link.md"] {
        assert!(h.holds(kept), "{kept}");
    }
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), text);
    let foreign = std::fs::read_to_string(h.pages().join("Foreign.md")).unwrap();
    assert_eq!(foreign, text, "nor overwritten");
}

/// A page held back by the sync leaves the mirror even when the copy has the
/// text the sync read.
#[actix_rt::test]
async fn a_copy_of_a_page_the_sync_holds_back_is_deleted() {
    let h = Harness::new(true).await;
    h.publish("knowledge/Held.md", PRIVATE);
    h.mirror("knowledge/Held.md");
    h.sync().await;
    assert!(!h.holds("Held.md"));
}

/// Two pages can share an identity without sharing a file name. The stored one keeps the node, and
/// only it is read; what another source had stored counts for nothing.
#[actix_rt::test]
async fn of_two_files_with_one_identity_only_the_one_that_has_the_node_is_read() {
    let mut h = Harness::new(false).await;
    h.publish("working/Ns___Page.md", &public("One."));
    h.mirror("working/Ns___Page.md");
    h.sync().await;
    assert_eq!(h.read("Ns___Page.md").await.0, 200, "alone");
    h.publish("working/Ns/Page.md", &public("The other."));
    h.mirror("working/Ns/Page.md");
    h.sync().await;
    assert_eq!(h.read("Ns___Page.md").await, (200, public("One.")));
    assert_eq!(h.read("Page.md").await.0, 404);

    let source = Arc::new(FakeGitHub {
        bases: vec!["working".into()],
        pages: Mutex::new(h.source.pages.lock().unwrap().clone()),
        ..Default::default()
    });
    h.source = source;
    h.service = service_over(&h.source, &h.graph, &h.onto, &h.settings);
    h.sync().await;
    assert_eq!(h.read("Page.md").await, (200, public("The other.")));
    assert_eq!(h.read("Ns___Page.md").await.0, 404);
}

/// When the base paths change, nothing is read until a sync has succeeded, and
/// then only what lies under the new ones.
#[actix_rt::test]
async fn a_changed_base_path_takes_its_pages_out_of_the_mirror() {
    let mut h = Harness::new(true).await;
    h.mirror("knowledge/Stays.md");
    h.mirror("working/Stays Too.md");
    h.sync().await;
    assert_eq!(h.read("Stays Too.md").await.0, 200);

    let source = Arc::new(FakeGitHub {
        bases: vec!["knowledge".into()],
        pages: Mutex::new(h.source.pages.lock().unwrap().clone()),
        listing_fails: true.into(),
        ..Default::default()
    });
    h.service = h.second_service(&source);
    h.source = source;
    assert!(h.service.sync_graphs().await.is_err());
    for page in ["Stays.md", "Stays Too.md"] {
        assert_eq!(h.read(page).await.0, 404, "{page}");
        assert!(h.holds(page), "{page}: nobody knows yet");
    }

    h.source.listing_fails.store(false, Ordering::SeqCst);
    h.sync().await;
    let graph = h.loaded().await;
    let shown = |label: &str| graph.nodes.iter().any(|n| n.label == label);
    assert!(shown("Stays") && !shown("Stays Too"));
    assert_eq!(h.read("Stays.md").await.0, 200);
    assert_eq!(h.read("Stays Too.md").await.0, 404);
    assert!(h.holds("Stays.md") && !h.holds("Stays Too.md"));
}

/// Of two syncs at once, the one that read a page before it was withdrawn must
/// not store it after the other withdrew it.
#[actix_rt::test]
async fn an_older_sync_does_not_bring_a_withdrawn_page_back() {
    const PAGE: &str = "knowledge/Withdrawn.md";
    let h = Harness::new(true).await;
    h.publish(PAGE, &public("First text."));
    h.mirror(PAGE);
    h.sync().await;
    assert!(h.holds("Withdrawn.md"));
    let nodes = h.loaded().await.nodes.len();

    h.publish(PAGE, &public("Second text."));
    *h.source.slow.lock().unwrap() = Some(PAGE.into());
    let second = h.second_service(&h.source);
    let newer = async {
        h.source.entered.notified().await;
        h.publish(PAGE, PRIVATE);
        let mut sync = std::pin::pin!(second.sync_graphs());
        // Long enough to finish if it does not wait for the older one.
        let early = tokio::time::timeout(std::time::Duration::from_secs(3), &mut sync).await;
        h.source.release.notify_one();
        match early {
            Ok(done) => done,
            Err(_) => sync.await,
        }
    };
    let (older, newer) = tokio::join!(h.service.sync_graphs(), newer);
    older.unwrap();
    newer.unwrap();
    assert_eq!(h.loaded().await.nodes.len(), nodes - 1);
    assert!(!h.holds("Withdrawn.md"));
    assert_eq!(h.read("Withdrawn.md").await.0, 404);
}
