//! A page that stops being public must stop being served by an INCREMENTAL
//! corpus sync: its node (label, tags, links) and its ontology class are read
//! by anonymous callers. A full sync clears the graph and cannot show the
//! fault, so every test here ends on `sync_graphs()`.

use std::sync::Arc;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::ports::ontology_repository::OntologyRepository;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::GitHubSyncService;

struct Harness {
    _dir: tempfile::TempDir,
    vault: tempfile::TempDir,
    service: GitHubSyncService,
    kg_repo: Arc<OxigraphGraphRepository>,
    onto_repo: Arc<OxigraphOntologyRepository>,
    sync_db: Arc<SqliteSettingsRepository>,
}

const PUBLIC: &str = "---\npublic: true\n---\n\nBody.\n";
const PRIVATE: &str = "---\npublic: false\n---\n\nBody, now held back.\n";
const CLASS: &str =
    "---\ntype: Class\npublic: true\nowl-class: \"urn:t:Beta\"\ntitle: Beta\n---\n\nA class.\n";

impl Harness {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = tempfile::tempdir().unwrap();
        let onto_repo = Arc::new(
            OxigraphOntologyRepository::open(&dir.path().join("oxigraph"))
                .await
                .unwrap(),
        );
        let kg_repo = Arc::new(OxigraphGraphRepository::from_store(
            onto_repo.store().clone(),
        ));
        let sync_db = Arc::new(
            SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3"))
                .await
                .unwrap(),
        );
        let source = Arc::new(LocalDirectorySource::new(
            vault.path(),
            vec!["knowledge".into(), "working".into()],
        ));
        let service = GitHubSyncService::new(
            source,
            kg_repo.clone() as Arc<dyn KnowledgeGraphRepository>,
            onto_repo.clone(),
            sync_db.clone(),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        );
        let h = Self {
            _dir: dir,
            vault,
            service,
            kg_repo,
            onto_repo,
            sync_db,
        };
        // Pages every test leaves alone, one under each base path.
        h.write("knowledge/Stays.md", PUBLIC);
        h.write("working/Stays Too.md", PUBLIC);
        h
    }

    fn write(&self, rel: &str, body: &str) {
        let path = self.vault.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn remove(&self, rel: &str) {
        std::fs::remove_file(self.vault.path().join(rel)).unwrap();
    }

    async fn sync(&self) {
        let stats = self.service.sync_graphs().await.unwrap();
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    }

    async fn graph(&self) -> Arc<GraphData> {
        self.kg_repo.load_graph().await.unwrap()
    }

    async fn node(&self, label: &str) -> Option<Node> {
        let graph = self.graph().await;
        graph.nodes.iter().find(|n| n.label == label).cloned()
    }

    async fn class_iris(&self) -> Vec<String> {
        let classes = self.onto_repo.list_owl_classes().await.unwrap();
        classes.into_iter().map(|c| c.iri).collect()
    }
}

fn is_public(node: &Node) -> bool {
    node.metadata.get("public").map(String::as_str) == Some("true")
}

#[actix_rt::test]
async fn a_page_edited_to_be_held_back_leaves_the_graph() {
    let h = Harness::new().await;
    h.write("knowledge/Alpha.md", PUBLIC);
    h.write(
        "knowledge/Linker.md",
        "---\npublic: true\n---\n\nSee [[Alpha]] and [[Stays]].\n",
    );
    h.sync().await;
    assert!(is_public(&h.node("Alpha").await.expect("served first")));

    h.write("knowledge/Alpha.md", PRIVATE);
    h.sync().await;
    assert!(h.node("Alpha").await.is_none(), "still in the graph");
    let graph = h.graph().await;
    let ids: Vec<u32> = graph.nodes.iter().map(|n| n.id).collect();
    for edge in &graph.edges {
        assert!(ids.contains(&edge.source) && ids.contains(&edge.target));
    }
    assert!(h.node("Linker").await.is_some() && h.node("Stays").await.is_some());

    // Public again: back in the graph.
    h.write("knowledge/Alpha.md", PUBLIC);
    h.sync().await;
    assert!(is_public(&h.node("Alpha").await.expect("served again")));
}

/// The ontology routes hide a class through its hidden node, so taking the node
/// away without the class would show the class to everyone.
#[actix_rt::test]
async fn a_withdrawn_class_page_takes_its_class_with_it() {
    let h = Harness::new().await;
    h.write("knowledge/Beta.md", CLASS);
    h.write("knowledge/Gamma.md", &CLASS.replace("Beta", "Gamma"));
    h.service.sync_graphs_with(true).await.unwrap();
    let before = h.class_iris().await;
    let beta = h.node("Beta").await.expect("the class page is a node");
    let iri = beta.owl_class_iri.clone().expect("and carries its class");
    assert!(before.contains(&iri), "{iri} not in {before:?}");

    h.write("knowledge/Beta.md", PRIVATE);
    h.sync().await;
    let after = h.class_iris().await;
    assert!(
        !after.contains(&iri),
        "the class is still listed: {after:?}"
    );
    assert_eq!(after.len(), before.len() - 1, "and only that class went");
}

#[actix_rt::test]
async fn a_deleted_page_leaves_the_graph() {
    let h = Harness::new().await;
    h.write("knowledge/Alpha.md", PUBLIC);
    h.sync().await;
    assert!(h.node("Alpha").await.is_some());
    h.remove("knowledge/Alpha.md");
    h.sync().await;
    assert!(h.node("Alpha").await.is_none(), "still in the graph");
    assert!(h.node("Stays").await.is_some());
}

/// A base path with no pages at all is an unmounted half, not a mass deletion.
#[actix_rt::test]
async fn a_missing_base_path_withdraws_nothing() {
    let h = Harness::new().await;
    h.sync().await;
    h.remove("working/Stays Too.md");
    h.sync().await;
    assert!(h.node("Stays Too").await.is_some());
}

/// Two pages share one node; the one that stays public keeps it, with its own
/// content, whichever of the two is held back.
#[actix_rt::test]
async fn a_public_twin_takes_the_node_over() {
    let titled = |t: &str| format!("---\npublic: true\ntags: [{t}]\n---\n\nBody.\n");
    let h = Harness::new().await;
    h.write("knowledge/Twin.md", &titled("from-knowledge"));
    h.write("working/Twin.md", &titled("from-working"));
    h.sync().await;
    let tags = |n: &Node| format!("{:?}", n.metadata.get("tags"));
    assert!(tags(&h.node("Twin").await.unwrap()).contains("from-knowledge"));

    h.write("working/Twin.md", PRIVATE);
    h.sync().await;
    let node = h.node("Twin").await.expect("the knowledge page is public");
    assert!(tags(&node).contains("from-knowledge"), "{node:?}");

    h.write("working/Twin.md", &titled("from-working"));
    h.write("knowledge/Twin.md", PRIVATE);
    h.sync().await;
    let node = h.node("Twin").await.expect("the working page is public");
    assert!(
        is_public(&node) && tags(&node).contains("from-working"),
        "{node:?}"
    );
}

/// A release that changes the publication rule must re-read pages that did not
/// change. The store here is as an older release left it: the page is recorded
/// as synced, its node says public, and no rule is recorded.
#[actix_rt::test]
async fn a_changed_rule_re_evaluates_unchanged_pages() {
    let h = Harness::new().await;
    h.write("knowledge/misc/Held.md", PUBLIC);
    h.write(
        "knowledge/Formal.md",
        "---\npublic: false\nowl-class: \"urn:t:Formal\"\n---\n\nBody.\n",
    );
    h.sync().await;
    assert!(h.node("Held").await.is_none(), "held back by the rule");
    let mut formal = h.node("Formal").await.expect("a class page is a node");
    assert!(!is_public(&formal));

    formal.metadata.insert("public".into(), "true".into());
    h.kg_repo.batch_add_nodes(vec![formal]).await.unwrap();
    h.sync().await;
    assert!(
        is_public(&h.node("Formal").await.unwrap()),
        "an unchanged page under an unchanged rule is not read again"
    );

    h.sync_db
        .set_sync_config("corpus_publication_rule", "an older rule")
        .await
        .unwrap();
    h.sync().await;
    assert!(!is_public(&h.node("Formal").await.unwrap()), "still public");
}

/// A page whose text could not be read is not recorded as synced.
#[cfg(unix)]
#[actix_rt::test]
async fn a_page_that_could_not_be_read_is_tried_again() {
    let h = Harness::new().await;
    h.write("knowledge/Alpha.md", PUBLIC);
    h.sync().await;
    // Not UTF-8, so the read fails; same length as the held-back text.
    let path = h.vault.path().join("knowledge/Alpha.md");
    std::fs::write(&path, [0xffu8, 0xfe, 0x00, 0xff]).unwrap();
    let stats = h.service.sync_graphs().await.unwrap();
    assert!(!stats.errors.is_empty(), "the read was meant to fail");
    let marks = h.sync_db.get_file_sha1s().await.unwrap();
    assert_eq!(
        marks.get("knowledge/Alpha.md").map(String::as_str),
        Some("")
    );
}
