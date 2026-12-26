//! What the command `load_ontology` stores of a relation to a private page, run as it is installed.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::handlers::graph_access::hidden_classes;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::ports::ontology_repository::{OntologyRepository, OwlAxiom};
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::GitHubSyncService;
use visionclaw_server::services::withheld_pages;

fn write(vault: &Path, rel: &str, text: impl AsRef<[u8]>) {
    let path = vault.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The slugs of the parents in the store, and those of them that a reader without a key sees.
async fn parents(data: &Path) -> (BTreeSet<String>, BTreeSet<String>) {
    let store = OxigraphOntologyRepository::open(&data.join("oxigraph")).await;
    let store = store.unwrap();
    let graph = OxigraphGraphRepository::from_store(store.store().clone());
    let graph = graph.load_graph().await.unwrap();
    let hidden = hidden_classes(&graph, None).with_only_named(&store).await;
    let hidden = hidden.unwrap();
    let axioms = store.get_axioms().await.unwrap();
    let slug = |axiom: &OwlAxiom| {
        axiom
            .object
            .trim_start_matches("urn:ngm:class:")
            .to_string()
    };
    let seen = axioms.iter().filter(|axiom| !hidden.mentions(axiom));
    (axioms.iter().map(slug).collect(), seen.map(slug).collect())
}

fn load(data: &Path, vault: &Path) {
    let out = Command::new(env!("CARGO_BIN_EXE_load_ontology"))
        .arg(vault)
        .env("DATA_DIR", data)
        .env("VAULT_BASE_PATHS", "knowledge,working")
        .env("CUDA_VISIBLE_DEVICES", "")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
}

/// Sync `vault` as the server does. That installs the record of private pages.
async fn sync(data: &Path, vault: &Path) {
    let onto = OxigraphOntologyRepository::open(&data.join("oxigraph")).await;
    let onto = Arc::new(onto.unwrap());
    let settings = SqliteSettingsRepository::open(&data.join("settings.sqlite3")).await;
    let bases = vec!["knowledge".into(), "working".into()];
    let sync = GitHubSyncService::new(
        Arc::new(LocalDirectorySource::new(vault, bases)),
        Arc::new(OxigraphGraphRepository::from_store(onto.store().clone())),
        onto,
        Arc::new(settings.unwrap()),
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    )
    .serving_views();
    sync.sync_graphs().await.unwrap();
}

/// The IRI is the one `vault build` makes, whatever is private. A reader does not see it as long as
/// the link it was made of leads to a private page.
#[actix_rt::test]
async fn an_iri_is_hidden_while_its_link_leads_to_a_private_page() {
    let (data, vault) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (data, vault) = (data.path(), vault.path());
    write(
        vault,
        "ontology/vocabulary.yaml",
        "version: 3\nnamespace: \"urn:ngm:class:\"\nrelations:\n  \
         is-a: { owl: \"rdfs:subClassOf\", characteristics: [transitive] }\n",
    );
    let company = "---\ntype: Class\ntitle: Company\npublic: true\nis-a:\n- '[[TCP/IP]]'\n\
                   - '[[Else/Gulltitle]]'\n- '[[Else/Gullalias]]'\n- '[[Else/Gullbroken]]'\n\
                   - '[[Else/Gullclass]]'\n- '[[Else/Nobody]]'\n- '[[Else/Open]]'\n---\n\nOpen.\n";
    write(vault, "knowledge/Company.md", company);
    write(
        vault,
        "knowledge/Open.md",
        "---\npublic: true\n---\n\nOpen.\n",
    );
    write(vault, "working/IP.md", "Private.\n");
    write(
        vault,
        "working/Diary.md",
        "---\npublic: false\ntitle: Gulltitle\naliases: [Gullalias]\n---\n\nPrivate.\n",
    );
    write(
        vault,
        "knowledge/Gullclass.md",
        "---\ntype: Class\npublic: false\n---\n\nPrivate.\n",
    );
    write(vault, "working/Gullbroken.md", b"\xff\xfe\xff");

    sync(data, vault).await;
    load(data, vault);
    // As when the server starts.
    let settings = SqliteSettingsRepository::open(&data.join("settings.sqlite3")).await;
    withheld_pages::install(&settings.unwrap()).await.unwrap();

    let set = |slugs: &[&str]| slugs.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    let made = set(&[
        "else-gullalias",
        "else-gullbroken",
        "else-gullclass",
        "else-gulltitle",
        "else-nobody",
        "else-open",
        "tcp-ip",
    ]);
    // Not every page could be read: only what leads to a page the reader sees.
    let (stored, seen) = parents(data).await;
    assert_eq!(stored, made);
    assert!(seen.iter().all(|slug| slug == "else-open"), "{seen:?}");

    std::fs::remove_file(vault.join("working/Gullbroken.md")).unwrap();
    sync(data, vault).await;
    let (stored, seen) = parents(data).await;
    assert_eq!(stored, made);
    assert_eq!(seen, set(&["else-gullbroken", "else-nobody", "else-open"]));

    // Another load makes the same IRIs. One keeps an IRI whose relation is gone, and what is known
    // of the link it was made of.
    load(data, vault);
    let without = company.replace("- '[[TCP/IP]]'\n", "");
    assert_ne!(without, company);
    write(vault, "knowledge/Company.md", without);
    load(data, vault);
    let settings = SqliteSettingsRepository::open(&data.join("settings.sqlite3")).await;
    withheld_pages::install(&settings.unwrap()).await.unwrap();
    let (stored, seen) = parents(data).await;
    assert_eq!(stored, made);
    assert_eq!(seen, set(&["else-gullbroken", "else-nobody", "else-open"]));
    write(vault, "knowledge/Company.md", company);

    // A sync judges them by the pages it finds.
    std::fs::remove_file(vault.join("working/IP.md")).unwrap();
    write(
        vault,
        "knowledge/IP.md",
        "---\npublic: true\n---\n\nOpen.\n",
    );
    write(vault, "working/Nobody.md", "Private.\n");
    sync(data, vault).await;
    let (stored, seen) = parents(data).await;
    assert_eq!(stored, made);
    assert_eq!(seen, set(&["else-gullbroken", "else-open", "tcp-ip"]));
}
