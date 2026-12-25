//! A public page that links to a private note must not name it to a reader who may not see it: not
//! in the graph, not in an export and not in a share. An ordinary private note has no `owl-class`,
//! so the sync leaves it out of the graph and only the sync knows that it exists.
//!
//! One test: the record of these names is one for the process.

use std::path::Path;
use std::sync::Arc;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::graph_export::{ExportFormat, ShareRequest};
use visionclaw_domain::utils::visibility_filter::visible_subgraph;
use visionclaw_domain::utils::withheld_names::forget_withheld_names;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::GitHubSyncService;
use visionclaw_server::services::graph_serialization::GraphSerializationService;
use visionclaw_server::services::share_contents::as_of_today;

/// The private note, by title, file name, path, alias and encoded.
const LINKS: &[&str] = &[
    "[[What I want|t]]",
    "[[My Plan]]",
    "[p](../working/Diary/My%20Plan.md)",
    "[[Second name]]",
    "[e](My%2520Plan)",
];
const OTHERS: &str = "[[Stays]] and [[Not written yet]]";
const MAKER: &str = "aa";

struct Corpus {
    dir: tempfile::TempDir,
    vault: tempfile::TempDir,
    graph: Arc<OxigraphGraphRepository>,
    sync: GitHubSyncService,
}

impl Corpus {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
        let onto = Arc::new(onto.unwrap());
        let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
        let sync = service(vault.path(), &graph, &onto, dir.path()).await;
        Self {
            dir,
            vault,
            graph,
            sync,
        }
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.vault.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    async fn sync(&self) {
        let stats = self.sync.sync_graphs().await.unwrap();
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    }

    /// The text of the public page in the graph view, in an export and in a share of it.
    async fn read(&self) -> [String; 3] {
        let graph = self.graph.load_graph().await.unwrap();
        let view = visible_subgraph(&graph, None, true);
        let file = self.share(&view, "export").await;
        // A share made of the whole graph, as one from before a page was withheld.
        let old = self.share(&graph, "share").await;
        let opened = as_of_today(
            old,
            None,
            true,
            &ExportFormat::Json,
            &graph,
            Some(MAKER),
            true,
        );
        [
            definition(&view),
            in_file(&file),
            in_file(&opened.unwrap().bytes),
        ]
    }

    async fn share(&self, graph: &GraphData, name: &str) -> Vec<u8> {
        let request = ShareRequest {
            title: "Shared".into(),
            description: None,
            expires_in_hours: None,
            max_access_count: None,
            is_public: true,
            password: None,
            graph_id: None,
            export_format: ExportFormat::Json,
            include_metadata: true,
        };
        let (made, _) = GraphSerializationService::new(self.dir.path().join(name))
            .create_shared_graph(graph, &request, Some(MAKER.into()))
            .await
            .unwrap();
        std::fs::read(made.file_path).unwrap()
    }
}

async fn service(
    vault: &Path,
    graph: &Arc<OxigraphGraphRepository>,
    onto: &Arc<OxigraphOntologyRepository>,
    dir: &Path,
) -> GitHubSyncService {
    let settings = SqliteSettingsRepository::open(&dir.join("settings.sqlite3")).await;
    GitHubSyncService::new(
        Arc::new(LocalDirectorySource::new(
            vault,
            vec!["knowledge".into(), "working".into()],
        )),
        graph.clone() as Arc<dyn KnowledgeGraphRepository>,
        onto.clone(),
        Arc::new(settings.unwrap()),
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    )
    .serving_views()
}

fn definition(graph: &GraphData) -> String {
    let page = graph.nodes.iter().find(|n| n.label == "Linker").unwrap();
    page.metadata["definition"].clone()
}

fn in_file(bytes: &[u8]) -> String {
    let file: serde_json::Value =
        serde_json::from_reader(flate2::read::GzDecoder::new(bytes)).unwrap();
    let nodes = file["nodes"].as_array().unwrap();
    let page = nodes.iter().find(|n| n["label"] == "Linker").unwrap();
    page["metadata"]["definition"].as_str().unwrap().to_string()
}

fn linker(links: &str) -> String {
    format!(
        "---\ntype: Class\npublic: true\nowl-class: \"urn:t:Linker\"\ntitle: Linker\n---\n\n\
         See {links}, {OTHERS}.\n"
    )
}

#[actix_rt::test]
async fn a_public_page_does_not_name_a_private_note() {
    const NOTE: &str = "---\ntitle: What I want\naliases: [Second name]\n---\n\nMine.\n";
    let c = Corpus::new().await;
    c.write("knowledge/Stays.md", "---\npublic: true\n---\n\nBody.\n");
    c.write("working/Diary/My Plan.md", NOTE);
    c.write("knowledge/Linker.md", &linker(&LINKS.join("; ")));
    c.sync().await;
    let hidden = format!("See {}, {OTHERS}.", vec![""; LINKS.len()].join("; "));
    let shown = format!("See {}, {OTHERS}.", LINKS.join("; "));
    assert_eq!(c.read().await, vec![hidden.clone(); 3][..]);

    // The next sync reads neither page, and a new start knows the names from the store.
    c.sync().await;
    assert_eq!(c.read().await, vec![hidden.clone(); 3][..]);
    forget_withheld_names();
    c.sync.load_withheld_names().await.unwrap();
    assert_eq!(c.read().await, vec![hidden.clone(); 3][..]);

    // Public: named. Private again: not.
    let public = NOTE.replace("title", "visibility: public\npublic: true\ntitle");
    c.write("working/Diary/My Plan.md", &public);
    c.sync().await;
    assert_eq!(c.read().await, vec![shown.clone(); 3][..]);
    c.write("working/Diary/My Plan.md", NOTE);
    c.sync().await;
    assert_eq!(c.read().await, vec![hidden.clone(); 3][..]);

    // Deleted: a page nobody wrote, except for the share made while it existed.
    std::fs::remove_file(c.vault.path().join("working/Diary/My Plan.md")).unwrap();
    c.write("working/Other.md", "No frontmatter.\n");
    c.sync().await;
    assert_eq!(
        c.read().await,
        [shown.clone(), shown.clone(), hidden.clone()]
    );

    // A note with broken frontmatter, a journal, a file outside the base paths.
    c.write(
        "working/Broken.md",
        "---\ntitle: \"Bad: one\naliases:\n  - Worse\n---\n\nMine.\n",
    );
    c.write("working/journals/2026-12-24.md", "Today.\n");
    c.write("private/Outside.md", "Mine.\n");
    c.write(
        "knowledge/Linker.md",
        &linker("[[Broken]]; [[Bad: one]]; [[Worse]]; [[Other]]; [[2026-12-24]]; [[Outside]]"),
    );
    c.sync().await;
    let hidden = format!("See {}, {OTHERS}.", [""; 6].join("; "));
    assert_eq!(c.read().await, vec![hidden.clone(); 3][..]);

    // A note that cannot be read may have any name, so no unknown name stays until it can.
    c.write("knowledge/Linker.md", &linker("[[Other]]"));
    let locked = c.vault.path().join("working/Locked.md");
    std::fs::write(&locked, b"---\ntitle: x\n---\n\xff\xfe\n").unwrap();
    let stats = c.sync.sync_graphs().await.unwrap();
    assert!(!stats.errors.is_empty());
    assert_eq!(stats.unread_pages, 1);
    let unknown = "See , [[Stays]] and .".to_string();
    assert_eq!(c.read().await, vec![unknown; 3][..]);
    std::fs::write(&locked, "Readable.\n").unwrap();
    c.sync().await;
    assert_eq!(c.read().await, vec![format!("See , {OTHERS}."); 3][..]);

    // One that was read before keeps its names, and the others stay known.
    std::fs::write(&locked, b"\xff\xfe").unwrap();
    c.write("knowledge/Linker.md", &linker("[[Locked]]"));
    let stats = c.sync.sync_graphs().await.unwrap();
    assert!(!stats.errors.is_empty());
    assert_eq!(stats.unread_pages, 0);
    assert_eq!(c.read().await, vec![format!("See , {OTHERS}."); 3][..]);

    // A note that comes out at the node of a public page gives way to it and is in no listing the
    // graph is made of. Its own names stay hidden, those it shares with the page do not.
    std::fs::write(&locked, "Readable.\n").unwrap();
    let twin = "---\ntitle: Only mine\naliases: [Mine too]\n---\n\nMine.\n";
    c.write("knowledge/Ns/Both.md", "---\npublic: true\n---\n\nBody.\n");
    c.write("knowledge/Ns___Both.md", twin);
    c.write(
        "knowledge/Linker.md",
        &linker("[[Only mine]]; [[Mine too]]; [[Ns/Both]]"),
    );
    let hidden = format!("See ; ; [[Ns/Both]], {OTHERS}.");
    c.sync().await;
    assert_eq!(c.read().await, vec![hidden.clone(); 3][..]);
    c.sync().await;
    assert_eq!(c.read().await, vec![hidden.clone(); 3][..]);

    // Deleted, it is like any other deleted note.
    std::fs::remove_file(c.vault.path().join("knowledge/Ns___Both.md")).unwrap();
    c.sync().await;
    let shown = format!("See [[Only mine]]; [[Mine too]]; [[Ns/Both]], {OTHERS}.");
    assert_eq!(c.read().await, [shown.clone(), shown, hidden]);

    // A note that gives way is all that is new, so the sync reads no page, and its names cannot be
    // stored. Then no unknown name stays, also after a restart, until a sync has stored them.
    c.write("knowledge/Ns/Two.md", "---\npublic: true\n---\n\nBody.\n");
    c.write("knowledge/Linker.md", &linker("[[Unheard of]]"));
    c.sync().await;
    assert_eq!(
        definition_of(&c).await,
        format!("See [[Unheard of]], {OTHERS}.")
    );
    let settings = rusqlite::Connection::open(c.dir.path().join("settings.sqlite3")).unwrap();
    let refuse = "CREATE TRIGGER refuse BEFORE INSERT ON withheld_pages
                  BEGIN SELECT RAISE(ABORT, 'no'); END";
    settings.execute_batch(refuse).unwrap();
    let note = "---\ntitle: Unheard of\n---\n\nMine.\n";
    c.write("knowledge/Ns___Two.md", note);
    assert!(!c.sync.sync_graphs().await.unwrap().errors.is_empty());
    let unknown = "See , [[Stays]] and .";
    assert_eq!(definition_of(&c).await, unknown);
    forget_withheld_names();
    c.sync.load_withheld_names().await.unwrap();
    assert_eq!(definition_of(&c).await, unknown);
    settings.execute_batch("DROP TRIGGER refuse").unwrap();
    c.sync().await;
    assert_eq!(definition_of(&c).await, format!("See , {OTHERS}."));
}

async fn definition_of(c: &Corpus) -> String {
    let [shown, _, _] = c.read().await;
    shown
}
