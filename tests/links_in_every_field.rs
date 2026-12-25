//! A public page may name a private note in any field of its frontmatter. None of them reaches a
//! reader who may not see the note: not in a node, not in its class, not in what is worked out from
//! them.

use std::collections::BTreeSet;
use std::sync::Arc;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::graph_export::ExportFormat;
use visionclaw_domain::ports::ontology_repository::OntologyRepository;
use visionclaw_domain::utils::visibility_filter::visible_subgraph;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::handlers::graph_access::hidden_classes;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::GitHubSyncService;
use visionclaw_server::services::graph_serialization::GraphSerializationService;
use visionclaw_server::services::schema_service::SchemaService;
use visionclaw_server::services::share_contents::{as_of_today, read_pages};

/// Every name of the note has this in it, and nothing else has.
const MARK: &str = "qz";
const NOTE: &str = "---\ntitle: Qztitle note\naliases: [Qzalias]\n---\n\nMine.\n";

/// The keys a reader of the frontmatter knows, and one that none does.
fn keys() -> Vec<&'static str> {
    let more = [
        "alias",
        "tags",
        "source-domain",
        "owl-class",
        "elevatedFrom",
        "requires",
        "has-part",
        "related-to",
        "quality-score",
        "unheard-of",
    ];
    // What decides whether the page is there at all.
    let gate = ["type", "public"];
    let known = vault_core::frontmatter::CANONICAL_ORDER.iter().copied();
    known.filter(|k| !gate.contains(k)).chain(more).collect()
}

const SHAPES: &[&str] = &[
    "\"[[Qzplan]]\"",
    "\"about [[Qztitle note|this]] and more\"",
    "[\"[[Qzalias]]\", \"[x](../Diary/Qzplan.md)\"]",
    "[[\"[[Qzplan]]\"], {deep: [\"[[Qzalias]]\"]}]",
    "{by: \"[[Qzplan]]\", at: \"[[Qzalias]]\"}",
    "'[x](../Diary/Qzplan.md)'",
    "'[x](Elsewhere\\Qztitle%20note.md) and more'",
    "'[x](<Elsewhere/Qzalias>)'",
    "'[x]: Qzplan.md'",
    "'![x](Qzplan.md)'",
];

/// A name in brackets is no link, and stays as a word does. A page that calls itself so by one of
/// `NAMES` shares the name with the note, and a name that a visible page has is not hidden.
const WORD: &str = "'[Qzplan]'";
const NAMES: &[&str] = &["title", "alias", "aliases", "slug", "page_resource"];

/// Where `MARK` stands in `value`, by path.
fn found(value: &serde_json::Value, at: &str, out: &mut BTreeSet<String>) {
    use serde_json::Value;
    match value {
        Value::String(text) if text.to_lowercase().contains(MARK) => {
            out.insert(format!("{at} = {text}"));
        }
        Value::Array(items) => items.iter().for_each(|v| found(v, at, out)),
        Value::Object(map) => {
            for (key, v) in map {
                if key.to_lowercase().contains(MARK) {
                    out.insert(format!("{at}: key {key}"));
                }
                found(v, &format!("{at}.{key}"), out);
            }
        }
        _ => {}
    }
}

/// The text of a stored share.
fn plain(bytes: &[u8]) -> String {
    let mut text = String::new();
    let mut read = flate2::read::GzDecoder::new(bytes);
    std::io::Read::read_to_string(&mut read, &mut text).unwrap();
    text
}

#[actix_rt::test]
async fn no_field_of_a_public_page_names_a_private_note() {
    let dir = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let path = vault.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("working/Diary/Qzplan.md", NOTE);
    let mut pages = 0;
    for key in keys() {
        let word = (!NAMES.contains(&key)).then_some(&WORD);
        for (i, shape) in SHAPES.iter().chain(word).enumerate() {
            let front = format!("public: true\n{key}: {shape}\n");
            write(
                &format!("working/P/{key} {i}.md"),
                &format!("---\n{front}---\n\nBody.\n"),
            );
            pages += 1;
            // The IRI of a class without one of its own is made of its title.
            let front = match key {
                "title" => format!("{front}resource: urn:ngm:class:titled-{i}\n"),
                _ => front,
            };
            write(
                &format!("knowledge/C/{key} {i} class.md"),
                &format!("---\ntype: Class\n{front}---\n\nBody.\n"),
            );
            pages += 1;
        }
    }

    let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
    let onto = Arc::new(onto.unwrap());
    let repo = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
    let settings = SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3")).await;
    let sync = GitHubSyncService::new(
        Arc::new(LocalDirectorySource::new(
            vault.path(),
            vec!["knowledge".into(), "working".into()],
        )),
        repo.clone() as Arc<dyn KnowledgeGraphRepository>,
        onto.clone(),
        Arc::new(settings.unwrap()),
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    )
    .serving_views();
    sync.sync_graphs_with(true).await.unwrap();

    let graph: Arc<GraphData> = repo.load_graph().await.unwrap();
    assert!(graph.nodes.len() > pages / 2, "{}", graph.nodes.len());
    let mut stored = BTreeSet::new();
    found(&serde_json::to_value(&*graph).unwrap(), "", &mut stored);
    assert!(stored.len() > 10, "the store has the text as written");

    let mut left = BTreeSet::new();
    let view = visible_subgraph(&graph, None, true);
    assert_eq!(view.nodes.len(), graph.nodes.len());
    assert!(view.nodes.iter().all(|n| !n.label.trim().is_empty()));
    found(&serde_json::to_value(&*view).unwrap(), "view", &mut left);

    let schema = SchemaService::new().extract_schema(&view).await;
    let text = serde_json::json!([schema, schema.to_llm_context()]);
    found(&text, "schema", &mut left);

    let hidden = hidden_classes(&graph, None);
    let classes = hidden.classes(onto.list_owl_classes().await.unwrap());
    assert!(!classes.is_empty());
    found(&serde_json::to_value(&classes).unwrap(), "class", &mut left);
    let stored = onto.load_ontology_graph().await.unwrap();
    let axioms = onto.get_axioms().await.unwrap();
    let shown = hidden.graph(&stored, &axioms, |a| a.subject.clone());
    found(
        &serde_json::to_value(&shown).unwrap(),
        "ontology",
        &mut left,
    );

    for axiom in hidden.axioms(axioms) {
        found(&serde_json::json!([axiom]), "axiom", &mut left);
    }

    // A file made of the whole graph, as when the note was public, opened today.
    let service = GraphSerializationService::new(dir.path().join("files"));
    for format in [ExportFormat::Json, ExportFormat::Gexf, ExportFormat::Dot] {
        let request = serde_json::json!({
            "title": "t", "export_format": format, "include_metadata": true, "is_public": true,
        });
        let request = serde_json::from_value(request).unwrap();
        let made = service.create_shared_graph(&graph, &request, None).await;
        let file = std::path::PathBuf::from(made.unwrap().0.file_path);
        let bytes = std::fs::read(&file).unwrap();
        let had = plain(&bytes).to_lowercase();
        assert!(had.contains(MARK), "{format:?} has the text as written");
        let pages = read_pages(&file).unwrap();
        let seen = as_of_today(bytes, pages.as_ref(), true, &format, &graph, None, true).unwrap();
        assert_eq!(seen.left_out, 0);
        for line in plain(&seen.bytes).lines() {
            found(&line.into(), &format!("{format:?}"), &mut left);
        }
    }

    // The word itself: `[Qzplan]`, and `Qzplan` where a list is read from it.
    let word = |line: &String| {
        let rest = line.replace("[Qzplan]", "").replace("= Qzplan", "");
        !line.contains("[[") && !rest.to_lowercase().contains(MARK)
    };
    left.retain(|line| !word(line));
    assert!(left.is_empty(), "{left:#?}");
}
