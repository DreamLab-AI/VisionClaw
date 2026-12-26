//! A private note is not named to others whatever way a link to it is spelt: not in the graph after
//! a sync, and not in the ontology. One file: the record of these names is one for the process.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use vault_core::vocabulary::Vocabulary;
use visionclaw_domain::utils::visibility_filter::visible_subgraph;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
use visionclaw_server::handlers::graph_access::hidden_classes;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::ports::ontology_repository::OntologyRepository;
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github_sync_service::GitHubSyncService;
use visionclaw_server::services::page_parser::{parse_page, project_ontology};
use visionclaw_server::services::withheld_pages;

/// In every spelling of the name.
const MARK: &str = "zyx";
const COMPOSED: &str = "Zyx \u{dc}berplan";
const DECOMPOSED: &str = "Zyx U\u{308}berplan";
const VOCABULARY: &str = r#"version: 3
namespace: "urn:ngm:class:"
relations:
  is-a:       { owl: "rdfs:subClassOf", characteristics: [transitive] }
  related-to: { owl: "vc:relatedTo" }
"#;

fn write(vault: &Path, rel: &str, text: &str) {
    let path = vault.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A public class page with a link to `target` in each field that can have one, and links to pages
/// that are not private: one spelt like `target`, and one nobody has written.
fn page(target: &str, public: &str) -> String {
    // Between double quotes in the front matter.
    let quoted = target.replace('\\', "\\\\");
    format!(
        "---\ntype: Class\ntitle: \"Company [[{quoted}]]\"\nstatus: \"[[{quoted}]]\"\npublic: true\n\
         resource: urn:ngm:class:company\ndomain: data\nmaturity: \"[[{quoted}]]\"\nquality: 0.5\n\
         tags: [robots, \"[[{quoted}]]\"]\naliases: [\"[[{quoted}]]\"]\nis-a:\n- '[[{target}]]'\n\
         - '[[{public}]]'\n- '[[TCP/IP]]'\nrelated-to:\n- '[[{target}|it]]'\n\
         - '[[{target}#Part]]'\nlinks:\n- '[[{target}]]'\n---\n\n\
         Robots, see [[{target}]], [[{target}#Part]], [it](<{target}.md>), [it]({target}.md) and [[{public}]].\n"
    )
}

/// Where `text` has the mark, with what stands around it.
fn named(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let mark: Vec<char> = MARK.chars().collect();
    let at = chars.windows(mark.len()).enumerate();
    let at = at.filter(|(_, w)| *w == mark.as_slice());
    at.map(|(at, _)| chars[at.saturating_sub(60)..].iter().take(90).collect())
        .collect()
}

type Spelling = fn(&str) -> String;

/// How a link can write a name, and whether an IRI made of it needs the link to be on record.
fn spellings() -> Vec<(&'static str, &'static str, Spelling, bool)> {
    let encoded: Spelling = |name| urlencoding::encode(name).into_owned();
    let blanks: Spelling = |name| name.replace(' ', "%20");
    let folder: Spelling = |name| format!("Elsewhere/{name}");
    let both: Spelling = |name| format!("Elsewhere/Sub folder/{name}").replace(' ', "%20");
    let nowhere: Spelling = |name| format!("Nowhere/{name}");
    let windows: Spelling = |name| format!(r"Elsewhere\{name}").replace(' ', "%20");
    let same: Spelling = |name| name.to_string();
    let decomposed: Spelling = |name| name.replace('\u{dc}', "U\u{308}");
    let composed: Spelling = |name| name.replace("U\u{308}", "\u{dc}");
    vec![
        ("the same", COMPOSED, same, false),
        ("decomposed", COMPOSED, decomposed, false),
        ("composed", DECOMPOSED, composed, false),
        ("encoded", COMPOSED, encoded, false),
        (
            "composed and encoded",
            DECOMPOSED,
            |n| urlencoding::encode(&n.replace("U\u{308}", "\u{dc}")).into_owned(),
            false,
        ),
        (
            "encoded in lower case",
            COMPOSED,
            |n| urlencoding::encode(&n.to_lowercase()).into_owned(),
            false,
        ),
        ("encoded blanks", "Zyx Secret Plan", blanks, false),
        ("encoded blanks and an umlaut", COMPOSED, blanks, false),
        ("encoded sign", "Zyx R&D Plan", encoded, false),
        ("folder", "Zyx Secret Plan", folder, false),
        ("folder and umlaut", COMPOSED, folder, false),
        ("folder, all encoded", "Zyx Secret Plan", both, false),
        ("folder before one word", "Zyxplan", folder, false),
        ("folder and backslash", "Zyx Secret Plan", windows, false),
        ("no folder", "Zyx Secret Plan", nowhere, true),
        ("no folder before one word", "Zyxplan", nowhere, true),
    ]
}

#[actix_rt::test]
async fn no_spelling_of_a_link_names_a_private_note() {
    let mut failed = Vec::new();
    for (how, name, spelt, on_record) in spellings() {
        for by_title in [false, true] {
            let case = format!("{how}, by title: {by_title}");
            let (dir, vault) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            write(vault.path(), "ontology/vocabulary.yaml", VOCABULARY);
            let open = name.replace("Zyx", "Open");
            let company = page(&spelt(name), &spelt(&open));
            write(vault.path(), "knowledge/Company.md", &company);
            let public = "---\ntype: Class\npublic: true\n---\n\nOpen.\n";
            write(vault.path(), &format!("knowledge/{open}.md"), public);
            let (file, title) = match by_title {
                true => ("Diary", format!("title: {name}\n")),
                false => (name, String::new()),
            };
            let file = format!("working/{file}.md");
            let note = format!("---\npublic: false\n{title}---\n\nPrivate.\n");
            write(vault.path(), &file, &note);
            // The only page in the folder that links name.
            let other = "---\npublic: false\n---\n\nPrivate.\n";
            let path = "working/Elsewhere/Sub folder/Journal.md";
            write(vault.path(), path, other);

            let onto = OxigraphOntologyRepository::open(&dir.path().join("oxigraph")).await;
            let onto = Arc::new(onto.unwrap());
            let graph = Arc::new(OxigraphGraphRepository::from_store(onto.store().clone()));
            let settings =
                SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3")).await;
            let settings = Arc::new(settings.unwrap());
            let bases = vec!["knowledge".to_string(), "working".to_string()];
            let sync = GitHubSyncService::new(
                Arc::new(LocalDirectorySource::new(
                    vault.path(),
                    bases.iter().map(Into::into).collect(),
                )),
                graph.clone() as Arc<dyn KnowledgeGraphRepository>,
                onto.clone(),
                settings.clone(),
                Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
            )
            .serving_views();
            let stats = sync.sync_graphs().await.unwrap();
            assert!(stats.errors.is_empty(), "{:?}", stats.errors);

            let graph = graph.load_graph().await.unwrap();
            let whole = named(&serde_json::to_string(&*graph).unwrap());
            assert!(whole.len() > 5, "{case}: the store has them: {whole:#?}");
            let view = visible_subgraph(&graph, None, true);
            let left = serde_json::to_string(&*view).unwrap();
            assert!(left.contains("Robots"));
            if !named(&left).is_empty() {
                failed.push((case.clone(), "graph", named(&left)));
            }

            // As load_ontology projects the pages, before and after it recorded the links.
            let vocabulary = Vocabulary::from_yaml_str(VOCABULARY).unwrap();
            let parsed = |text: &str, path: &str| {
                let page = parse_page(text, path, &bases).unwrap();
                page.expect("a class")
            };
            let pages = [
                parsed(&company, "knowledge/Company.md"),
                parsed(public, &format!("knowledge/{open}.md")),
            ];
            let made = project_ontology(&pages, &vocabulary);
            for minted in ["before", "now"] {
                if minted == "now" {
                    let written = made.written.clone();
                    settings.put_written_links(written).await.unwrap();
                    withheld_pages::install(&settings).await.unwrap();
                } else if on_record {
                    continue;
                }
                let store = tempfile::tempdir().unwrap();
                let onto = OxigraphOntologyRepository::open(&store.path().join("o")).await;
                let onto = onto.unwrap();
                onto.save_ontology(&made.classes, &[], &made.axioms)
                    .await
                    .unwrap();
                let hidden = hidden_classes(&graph, None)
                    .with_only_named(&onto)
                    .await
                    .unwrap();
                let axioms = onto.get_axioms().await.unwrap();
                assert!(
                    !named(&format!("{axioms:?}")).is_empty(),
                    "{case}: {axioms:?}"
                );
                let stored = onto.load_ontology_graph().await.unwrap();
                let shown = hidden.graph(&stored, &axioms, |a| a.subject.clone());
                let classes = hidden.classes(onto.list_owl_classes().await.unwrap());
                let kept: Vec<_> = axioms.iter().filter(|a| !hidden.mentions(a)).collect();
                let said = format!(
                    "{} {classes:?} {kept:?}",
                    serde_json::to_string(&shown).unwrap()
                );
                if !named(&said).is_empty() {
                    failed.push((case.clone(), minted, named(&said)));
                }
                // Each is there as an axiom and as a parent of the class.
                let parents: BTreeSet<&str> = kept.iter().map(|a| a.object.as_str()).collect();
                assert_eq!(parents.len(), 2, "{case}, {minted}: {parents:?}");
                assert!(
                    parents.contains("urn:ngm:class:tcp-ip"),
                    "{case}: {parents:?}"
                );
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
