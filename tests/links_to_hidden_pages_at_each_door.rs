//! Text that does not come from the graph loses the links to pages the reader may not see, as the
//! graph views do. At each door the text of a public page names a hidden one by its alias.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::ports::inference_engine::InferenceEngine;
use visionclaw_domain::ports::ontology_repository::{
    AxiomType, OntologyRepository, OwlAxiom, OwlClass,
};
use visionclaw_domain::utils::visibility_filter::HiddenLinks;
use visionclaw_domain::utils::withheld_names::{set_withheld_names, WithheldNames, WithheldPage};
use visionclaw_ontology::types::ontology_tools::Entailment;
use visionclaw_server::adapters::oxigraph_ontology_repository::{
    OxigraphOntologyRepository, GRAPH_ONTOLOGY, GRAPH_PROVENANCE,
};
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::handlers::graph_access::hidden_classes;
use visionclaw_server::services::ontology_query_service::OntologyQueryService;
use visionclaw_server::services::ontology_visibility::HiddenClasses;
use visionclaw_server::services::schema_service::SchemaService;
use visionclaw_server::test_helpers::create_test_ontology_repo;

const OWNER: &str = "aa";
const TEXT: &str = "A robot. See [[Second name]], [[Note alias|it]] and [[Company]].";
const CUT: &str = "A robot. See ,  and [[Company]].";

/// `Company` is public. `Plan`, alias `Second name`, is its owner's class. The note with the alias
/// `Note alias` is not in the graph.
fn graph() -> Arc<GraphData> {
    let page = |id: u32, name: &str| {
        let mut node = Node::new_with_id(name.to_string(), Some(id));
        node.label = name.to_string();
        node.owl_class_iri = Some(format!("mv:{name}"));
        node
    };
    let mut company = page(1, "Company");
    company.metadata.insert("public".into(), "true".into());
    let mut plan = page(2, "Plan");
    plan.metadata
        .insert("aliases".into(), r#"["Second name"]"#.into());
    plan.metadata.insert("owner_pubkey".into(), OWNER.into());
    let mut graph = GraphData::new();
    graph.nodes = vec![company, plan];
    let names = Arc::new(WithheldNames::complete([&WithheldPage {
        path: "working/Note.md".into(),
        aliases: vec!["Note alias".into(), "Über Plan".into()],
        ..WithheldPage::default()
    }]));
    set_withheld_names(names.clone(), names);
    Arc::new(graph)
}

#[tokio::test]
async fn read_note_and_discover_do_not_name_a_hidden_page() {
    let repo = create_test_ontology_repo();
    let mut company: OwlClass = repo.get_owl_class("mv:Company").await.unwrap().unwrap();
    company.markdown_content = Some(TEXT.into());
    company.description = Some(TEXT.into());
    company.properties.insert("comment".into(), TEXT.into());
    repo.add_owl_class(&company).await.unwrap();
    repo.add_axiom(&OwlAxiom {
        id: None,
        axiom_type: AxiomType::SubClassOf,
        subject: "mv:Company".into(),
        object: "mv:Organization".into(),
        annotations: Default::default(),
    })
    .await
    .unwrap();
    let service = OntologyQueryService::new(
        repo,
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        Arc::new(SchemaService::new()),
    );

    let hidden = hidden_classes(&graph(), None);
    let note = service.read_note("mv:Company", &hidden).await.unwrap();
    assert_eq!(note.markdown_content, CUT);
    // A search for the name does not find the page that links to it.
    for name in ["Second", "alias"] {
        let found = service.discover(name, 10, None, &hidden).await.unwrap();
        assert!(!found.iter().any(|r| r.iri == "mv:Company"), "{name}");
    }
    let found = service.discover("robot", 10, None, &hidden).await.unwrap();
    let texts = serde_json::to_string(&found).unwrap();
    assert!(!found.is_empty() && !texts.contains("Second") && !texts.contains("alias"));

    let class = hidden.class(Some(company.clone())).unwrap();
    assert_eq!(class.description.as_deref(), Some(CUT));
    assert_eq!(class.properties["comment"], CUT);
    let listed = hidden.classes(vec![company]);
    assert_eq!(listed[0].markdown_content.as_deref(), Some(CUT));

    // The summary of a related note.
    let related = service.read_note("mv:Organization", &hidden).await;
    let texts = serde_json::to_string(&related.unwrap().related_notes).unwrap();
    assert!(texts.contains("A robot. See ,  and"), "{texts}");

    // The owner of the class sees it, and still not the note.
    let own = hidden_classes(&graph(), Some(OWNER));
    let note = service.read_note("mv:Company", &own).await.unwrap();
    assert_eq!(
        note.markdown_content,
        "A robot. See [[Second name]],  and [[Company]]."
    );
}

#[test]
fn a_derived_summary_does_not_name_a_hidden_page() {
    let triple = |o: &str| serde_json::json!({"s": "mv:Company", "p": "vc:summary", "o": o});
    let read = hidden_classes(&graph(), None)
        .triples_json(serde_json::json!({"triples": [triple(TEXT), triple("mv:Company")]}));
    let left: BTreeMap<usize, &str> = read["triples"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["o"].as_str().unwrap())
        .enumerate()
        .collect();
    assert_eq!(left, BTreeMap::from([(0, CUT), (1, "mv:Company")]));
}

/// What the history says of a class whose page was withdrawn or deleted is hidden with it.
#[tokio::test]
async fn a_class_that_was_withdrawn_is_known_from_the_history() {
    let store = Arc::new(oxigraph::store::Store::new().unwrap());
    let repo = OxigraphOntologyRepository::from_store(store.clone());
    for name in ["Company", "Gone"] {
        let update = format!(
            "PREFIX rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#>
             INSERT DATA {{ GRAPH <{GRAPH_PROVENANCE}> {{ <urn:v:{name}> rdf:subject <mv:{name}> ;
               rdf:predicate rdf:type ; rdf:object <http://www.w3.org/2002/07/owl#Class> }} }}"
        );
        store.update(&update).unwrap();
    }
    let company = OwlClass {
        iri: "mv:Company".into(),
        ..OwlClass::default()
    };
    repo.add_owl_class(&company).await.unwrap();

    let withdrawn = repo.withdrawn_classes().await.unwrap();
    assert_eq!(withdrawn, HashSet::from(["mv:Gone".to_string()]));
    let hidden = hidden_classes(&graph(), None).with_withdrawn(withdrawn);
    let row = |iri: &str| serde_json::json!({"subject": {"type": "uri", "value": iri}});
    let results = |rows: Vec<serde_json::Value>| serde_json::json!({"results": {"bindings": rows}});
    assert_eq!(
        hidden.sparql_json(results(vec![row("mv:Company"), row("mv:Gone")])),
        results(vec![row("mv:Company")])
    );
}

/// A relation to a page without a class is stored as an IRI made of the page's name. Of a hidden
/// page it goes, wherever it stands; of a page nobody wrote it stays, and so does a class that is
/// in the store without a page.
#[tokio::test]
async fn an_iri_made_of_a_hidden_pages_name_is_hidden() {
    let repo =
        OxigraphOntologyRepository::from_store(Arc::new(oxigraph::store::Store::new().unwrap()));
    let iri = |slug: &str| format!("urn:ngm:class:{slug}");
    let parents = [
        "note-alias",
        "ber-plan",
        "second-name",
        "not-written",
        "note",
    ]
    .map(iri);
    let class = |iri: &str, parents: &[String]| OwlClass {
        iri: iri.into(),
        parent_classes: parents.to_vec(),
        ..OwlClass::default()
    };
    repo.add_owl_class(&class("mv:Company", &parents))
        .await
        .unwrap();
    repo.add_owl_class(&class(&iri("note"), &[])).await.unwrap();
    let left = |hidden: &HiddenClasses, class: &OwlClass, axioms: &[OwlAxiom]| {
        let class = hidden.class(Some(class.clone())).unwrap();
        let mut parents = class.parent_classes;
        parents.sort();
        let axioms = hidden.axioms(axioms.to_vec());
        let mut objects: Vec<String> = axioms.into_iter().map(|a| a.object).collect();
        objects.sort();
        assert_eq!(parents, objects);
        parents
    };
    let company = repo.get_owl_class("mv:Company").await.unwrap().unwrap();
    let axioms = repo.get_axioms().await.unwrap();
    let graph = graph();

    let anyone = hidden_classes(&graph, None).with_only_named(&repo).await;
    let kept = left(&anyone.unwrap(), &company, &axioms);
    assert_eq!(kept, ["not-written", "note"].map(iri));
    let owner = hidden_classes(&graph, Some(OWNER))
        .with_only_named(&repo)
        .await;
    let kept = left(&owner.unwrap(), &company, &axioms);
    assert_eq!(kept, ["not-written", "note", "second-name"].map(iri));

    // Nobody knows yet whether `not-written` is a private note.
    let unknown = Arc::new(WithheldNames::unknown());
    let links = HiddenLinks::for_caller_without(&graph, None, true, unknown);
    let hidden = HiddenClasses::none().with_links(links);
    let kept = left(
        &hidden.with_only_named(&repo).await.unwrap(),
        &company,
        &axioms,
    );
    assert_eq!(kept, ["note"].map(iri));
}

/// A relation to a part of a page was stored with the part in the IRI. That of a hidden page goes;
/// a longer name of a visible page, of a class or of a page nobody wrote is not one.
#[tokio::test]
async fn an_iri_made_of_a_link_to_a_part_of_a_hidden_page_is_hidden() {
    let repo =
        OxigraphOntologyRepository::from_store(Arc::new(oxigraph::store::Store::new().unwrap()));
    let iri = |slug: &str| format!("urn:ngm:class:{slug}");
    let parts = [
        "note-part",
        "note-block",
        "note-md",
        "note-md-a-long-part",
        "second-name-part",
    ];
    // `Note Book` is a public page, `note-taking` a class without one, `Notes` nobody's.
    let others = [
        "note-book",
        "note-book-part",
        "note-taking",
        "notes-part",
        "not-written",
    ];
    let all: Vec<String> = parts.iter().chain(&others).map(|slug| iri(slug)).collect();
    let company = OwlClass {
        iri: "mv:Company".into(),
        parent_classes: all.clone(),
        ..OwlClass::default()
    };
    repo.add_owl_class(&company).await.unwrap();
    let taking = OwlClass {
        iri: iri("note-taking"),
        ..OwlClass::default()
    };
    repo.add_owl_class(&taking).await.unwrap();
    let mut graph = (*graph()).clone();
    let mut book = Node::new_with_id("Note Book".into(), Some(3));
    book.label = "Note Book".into();
    book.metadata.insert("public".into(), "true".into());
    graph.nodes.push(book);

    let hidden = hidden_classes(&Arc::new(graph), None)
        .with_only_named(&repo)
        .await;
    let left = hidden.unwrap().class(Some(company)).unwrap().parent_classes;
    assert_eq!(left, others.map(iri));
}

/// A known limit (ADR-2040), in a store that an older `load_ontology` filled: a name without ASCII
/// letters or digits has no slug, so the IRI of a link to its heading is of the heading alone.
#[tokio::test]
async fn a_heading_of_a_page_without_a_slug_is_not_known_as_hidden() {
    use vault_core::slug::slugify;
    let repo =
        OxigraphOntologyRepository::from_store(Arc::new(oxigraph::store::Store::new().unwrap()));
    let note = "秘密の計画";
    assert_eq!(slugify(note), "");
    let iri = format!(
        "urn:ngm:class:{}",
        slugify(&format!("{note}#First heading"))
    );
    assert_eq!(iri, "urn:ngm:class:first-heading");
    let company = OwlClass {
        iri: "mv:Company".into(),
        parent_classes: vec![iri.clone()],
        ..OwlClass::default()
    };
    repo.add_owl_class(&company).await.unwrap();
    let names = WithheldNames::complete([&WithheldPage {
        path: format!("working/{note}.md"),
        ..WithheldPage::default()
    }]);
    let links = HiddenLinks::for_caller_without(&GraphData::new(), None, true, Arc::new(names));
    let hidden = HiddenClasses::none()
        .with_links(links)
        .with_only_named(&repo)
        .await;
    let left = hidden.unwrap().class(Some(company)).unwrap().parent_classes;
    assert_eq!(left, [iri]);
}

/// Nothing the store said is kept: a class made at run time, one deleted and a new relation all
/// count for the next reader, and so does a new record of the private notes.
#[tokio::test]
async fn the_named_classes_are_those_of_now() {
    let store = Arc::new(oxigraph::store::Store::new().unwrap());
    let repo = &OxigraphOntologyRepository::from_store(store.clone());
    let graph = graph();
    let iri = "urn:ngm:class:note-alias";
    let class = |iri: &str, parent: &str| OwlClass {
        iri: iri.into(),
        parent_classes: vec![parent.into()],
        ..OwlClass::default()
    };
    let hidden = || async {
        hidden_classes(&graph, None)
            .with_only_named(repo)
            .await
            .unwrap()
    };
    // The graph has `mv:Plan`, whose page is private.
    let axioms_name = |hidden: HiddenClasses| async move {
        let settled = hidden.settled(repo).await.unwrap();
        assert!(hidden.contains(iri));
        settled.as_set().contains(iri)
    };

    // Not in the ontology, but the history may know it.
    let before = hidden().await;
    assert!(!before.contains("urn:ngm:class:not-written"));
    assert!(!axioms_name(before).await);

    repo.add_owl_class(&class("mv:Company", iri)).await.unwrap();
    assert!(axioms_name(hidden().await).await);

    // Somebody writes to the store and not through the repository.
    let a_class = format!(
        "GRAPH <{GRAPH_ONTOLOGY}> {{ <{iri}> a <https://narrativegoldmine.com/ns/v1#OntologyClass> }}"
    );
    store
        .update(&format!("INSERT DATA {{ {a_class} }}"))
        .unwrap();
    assert!(!hidden().await.contains(iri));
    store
        .update(&format!("DELETE DATA {{ {a_class} }}"))
        .unwrap();
    assert!(axioms_name(hidden().await).await);

    let after = |names: WithheldNames| {
        let links = HiddenLinks::for_caller_without(&graph, None, true, Arc::new(names));
        HiddenClasses::none().with_links(links)
    };
    let known = after(WithheldNames::complete([]))
        .with_only_named(repo)
        .await;
    assert!(!known.unwrap().contains(iri));
    let unknown = after(WithheldNames::unknown()).with_only_named(repo).await;
    assert!(axioms_name(unknown.unwrap()).await);
}

/// What follows only through a hidden page's IRI is not inferred for a reader, though no class is
/// hidden from them.
#[tokio::test]
async fn nothing_is_inferred_through_an_iri_that_is_hidden() {
    let repo = Arc::new(OxigraphOntologyRepository::from_store(Arc::new(
        oxigraph::store::Store::new().unwrap(),
    )));
    let through = ["urn:ngm:class:note-alias", "urn:ngm:class:not-written"];
    for (name, via) in ["mv:A", "mv:B"].into_iter().zip(through) {
        for iri in [name, &format!("{name}Top")] {
            let class = OwlClass {
                iri: iri.into(),
                ..OwlClass::default()
            };
            repo.add_owl_class(&class).await.unwrap();
        }
        for (subject, object) in [(name, via), (via, &*format!("{name}Top"))] {
            repo.add_axiom(&OwlAxiom {
                id: None,
                axiom_type: AxiomType::SubClassOf,
                subject: subject.into(),
                object: object.into(),
                annotations: Default::default(),
            })
            .await
            .unwrap();
        }
    }
    let mut whelk = WhelkInferenceEngine::new();
    let classes = repo.list_owl_classes().await.unwrap();
    let axioms = repo.get_axioms().await.unwrap();
    whelk.load_ontology(classes, axioms).await.unwrap();
    whelk.infer().await.unwrap();
    let whelk = Arc::new(tokio::sync::RwLock::new(whelk));
    let service = OntologyQueryService::new(repo.clone(), whelk, Arc::new(SchemaService::new()));
    // Only the note is withheld: no class of the graph is hidden.
    let mut open = (*graph()).clone();
    open.nodes.truncate(1);
    let hidden = hidden_classes(&Arc::new(open), None);
    let hidden = hidden.with_only_named(repo.as_ref()).await.unwrap();
    assert!(hidden.is_empty());
    let nothing = HiddenClasses::none();
    let entailed = |name: &'static str, hidden| {
        let service = &service;
        async move {
            let answer = service
                .check_membership(name, &format!("{name}Top"), hidden)
                .await;
            answer.unwrap().verdict == Entailment::Entailed
        }
    };
    assert!(entailed("mv:A", &nothing).await);
    assert!(!entailed("mv:A", &hidden).await);
    assert!(entailed("mv:B", &hidden).await);
    // Nobody is told that by the whole closure either.
    let found = service.discover("ATop", 10, None, &hidden).await.unwrap();
    assert!(!found.iter().any(|r| r.iri == "mv:A"), "{found:?}");
}

/// What a class route waits for before it reads. Run with `--ignored --nocapture`.
#[tokio::test]
#[ignore = "a measurement"]
async fn cost_of_the_named_classes() {
    let dir = tempfile::tempdir().unwrap();
    let repo = OxigraphOntologyRepository::open(dir.path()).await.unwrap();
    let iri = |i: usize| format!("urn:ngm:class:page-{i}");
    let classes: Vec<OwlClass> = (0..9_000)
        .map(|i| OwlClass {
            iri: iri(i),
            label: Some(format!("Page {i}")),
            markdown_content: Some(format!("Text of page {i}. ").repeat(100)),
            parent_classes: vec![iri(i / 2), format!("urn:ngm:class:nobody-{i}")],
            relates_to: vec![iri(i / 3), format!("urn:ngm:class:private-note-{i}")],
            ..OwlClass::default()
        })
        .collect();
    repo.save_ontology(&classes, &[], &[]).await.unwrap();
    for notes in [500, 30_000, 100_000] {
        let pages: Vec<WithheldPage> = (0..notes)
            .map(|i| WithheldPage {
                path: format!("working/Diary/Private note {i}.md"),
                ..WithheldPage::default()
            })
            .collect();
        for names in [
            WithheldNames::complete(&pages),
            WithheldNames::incomplete(&pages),
        ] {
            let names = Arc::new(names);
            let whole = names.is_complete();
            for _ in 0..3 {
                let links =
                    HiddenLinks::for_caller_without(&GraphData::new(), None, true, names.clone());
                let start = std::time::Instant::now();
                let hidden = HiddenClasses::none()
                    .with_links(links)
                    .with_only_named(&repo)
                    .await;
                println!(
                    "{notes} notes, complete {whole}: {:?}, hides one: {}",
                    start.elapsed(),
                    hidden.unwrap().contains("urn:ngm:class:private-note-1")
                );
            }
        }
    }
}
