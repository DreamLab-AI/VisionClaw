// tests/corpus_local_sync.rs
//! ADR-2114 — the sync pipeline over `LocalDirectorySource`.
//!
//! `sync_graphs()` is unchanged by the source extraction, so this exercises it
//! end to end against a twenty-page vault fixture on disk: both base paths,
//! the dual-graph split, wikilink edges, post-sync Whelk reasoning and the
//! change-marker filter on a second run.

use std::sync::Arc;

use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{
    OxigraphGraphRepository, OxigraphOntologyRepository, SqliteSettingsRepository,
};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::ports::OntologyRepository;
use visionclaw_server::services::corpus_source::{
    CorpusPage, CorpusSource, LocalDirectorySource, SourceDescriptor,
};
use visionclaw_server::services::github_sync_service::{GitHubSyncService, SyncStatistics};

/// Twenty pages: sixteen published pages wired into a wikilink ring, and four
/// ontology pages whose frontmatter `is-a` lists form a subclass chain, plus
/// the vocabulary that makes `is-a` mean `rdfs:subClassOf`.
fn write_fixture_vault(root: &std::path::Path) {
    let write = |rel: &str, body: String| {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    };

    write(
        "ontology/vocabulary.yaml",
        r#"version: 3
namespace: "urn:ngm:class:"
relations:
  is-a:     { owl: "rdfs:subClassOf", characteristics: [transitive] }
  requires: { owl: "vc:requires", restriction: true }
"#
        .to_string(),
    );

    // Four ontology pages in knowledge: OKF frontmatter with
    // Alpha :> Beta :> Gamma :> Delta as the subclass chain the reasoner
    // closes over.
    let chain = ["Alpha", "Beta", "Gamma", "Delta"];
    for (i, name) in chain.iter().enumerate() {
        let slug = name.to_lowercase();
        let parent = if i == 0 {
            String::new()
        } else {
            format!("is-a:\n- '[[{}]]'\n", chain[i - 1])
        };
        write(
            &format!("knowledge/{}.md", name),
            format!(
                "---\ntype: Class\ntitle: {name}\nresource: urn:ngm:class:{slug}\n\
                 status: stable\npublic: true\ndomain: data\nmaturity: established\n\
                 quality: 0.5\n{parent}---\n\nFixture class {name}.\n"
            ),
        );
    }

    // Twelve published knowledge pages in a wikilink ring.
    for i in 0..12 {
        let next = (i + 1) % 12;
        write(
            &format!("knowledge/Page {:02}.md", i),
            format!(
                "---\npublic: true\n---\n\n# Page {:02}\n\nLinks to [[Page {:02}]] and [[Alpha]].\n",
                i, next
            ),
        );
    }

    // Four working-graph pages, one of them private (it must not ingest).
    for i in 0..4 {
        let visibility = if i == 3 { "private" } else { "public" };
        write(
            &format!("working/Note {:02}.md", i),
            format!(
                "---\nvisibility: {}\n---\n\n# Note {:02}\n\nSee [[Page 00]].\n",
                visibility, i
            ),
        );
    }

    // Excluded by the walk: app config, a non-markdown asset, and the
    // Obsidian furniture that sits beside the pages at a flat vault root
    // (owner decision 2026-10-16). Each says it is public so that, were
    // it ingested, it would show up as an extra node.
    write("knowledge/.obsidian/workspace.json", "{}".to_string());
    write("knowledge/diagram.png", "binary".to_string());
    write(
        "knowledge/templates/Class.md",
        "---\ntype: Class\npublic: true\n---\n\n# Template\n".to_string(),
    );
    write(
        "knowledge/bases/All Classes.md",
        "---\npublic: true\n---\n\nnot a page\n".to_string(),
    );
    write(
        "working/assets/diagram.md",
        "---\nvisibility: public\n---\n\nnot a page\n".to_string(),
    );
    write(
        "working/journals/2026-09-22.md",
        "---\nvisibility: public\n---\n\nSee [[Page 00]].\n".to_string(),
    );
}

struct Harness {
    _dir: tempfile::TempDir,
    vault: tempfile::TempDir,
    service: GitHubSyncService,
    kg_repo: Arc<OxigraphGraphRepository>,
    onto_repo: Arc<OxigraphOntologyRepository>,
    sync_db: Arc<SqliteSettingsRepository>,
    engine: Arc<tokio::sync::RwLock<WhelkInferenceEngine>>,
}

async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let vault = tempfile::tempdir().unwrap();
    write_fixture_vault(vault.path());

    let onto_repo = Arc::new(
        OxigraphOntologyRepository::open(&dir.path().join("oxigraph"))
            .await
            .expect("oxigraph store"),
    );
    let kg_repo = Arc::new(OxigraphGraphRepository::from_store(
        onto_repo.store().clone(),
    ));

    // Exercise first ingestion without pre-creating the ontology graph.
    let sync_db = Arc::new(
        SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3"))
            .await
            .expect("sqlite settings"),
    );

    let source = Arc::new(LocalDirectorySource::new(
        vault.path(),
        vec![
            std::path::PathBuf::from("knowledge"),
            std::path::PathBuf::from("working"),
        ],
    ));

    let engine = Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new()));
    let service = GitHubSyncService::new(
        source,
        kg_repo.clone() as Arc<dyn KnowledgeGraphRepository>,
        onto_repo.clone(),
        sync_db.clone(),
        engine.clone(),
    );

    Harness {
        _dir: dir,
        vault,
        service,
        kg_repo,
        onto_repo,
        sync_db,
        engine,
    }
}

/// Store the quality-gate document the sync reads its ADR-2192 switches from.
async fn store_quality_gates(h: &Harness, gates: serde_json::Value) {
    use visionclaw_server::ports::settings_repository::{SettingValue, SettingsRepository};
    h.sync_db
        .set_setting("quality_gates", SettingValue::Json(gates), None)
        .await
        .expect("store quality gates");
}

fn domain_roots(graph: &visionclaw_domain::models::graph::GraphData) -> usize {
    graph
        .nodes
        .iter()
        .filter(|n| {
            n.node_type.as_deref() == Some("domain_root")
                || n.metadata.get("type").map(String::as_str) == Some("domain_root")
        })
        .count()
}

/// ADR-2192, through the real sync over temporary stores: with `ontologyReasoning` and
/// `materialiseDomainRoots` off the sync never loads Whelk and writes no domain roots (the
/// start-up load is skipped too); switching the roots off after a sync that wrote them purges
/// them, and switching them back on restores them.
#[actix_rt::test]
async fn adr_2192_sync_switches_skip_reasoning_and_purge_domain_roots() {
    use visionclaw_domain::ports::inference_engine::InferenceEngine;

    // Off from the start: nothing reasoned, no roots.
    let off = harness().await;
    store_quality_gates(
        &off,
        serde_json::json!({ "ontologyReasoning": false, "materialiseDomainRoots": false }),
    )
    .await;
    assert_eq!(off.service.load_shared_inference().await.unwrap(), 0);
    let stats = off.service.sync_graphs_with(true).await.expect("sync");
    assert_no_stage_failed(&stats);
    assert_eq!(domain_roots(&off.kg_repo.load_graph().await.unwrap()), 0);
    let engine_stats = off.engine.read().await.get_statistics().await.unwrap();
    assert_eq!(engine_stats.loaded_classes, 0, "Whelk never loaded");

    // Default (no document): reasoning runs and roots are written.
    let on = harness().await;
    let stats = on.service.sync_graphs_with(true).await.expect("sync");
    assert_no_stage_failed(&stats);
    let roots = domain_roots(&on.kg_repo.load_graph().await.unwrap());
    assert!(roots > 0, "the fixture populates at least one domain");
    let engine_stats = on.engine.read().await.get_statistics().await.unwrap();
    assert!(
        engine_stats.loaded_classes > 0,
        "Whelk ran over the fixture's classes"
    );

    // Roots switched off after a sync wrote them: the next sync purges them.
    store_quality_gates(&on, serde_json::json!({ "materialiseDomainRoots": false })).await;
    let stats = on.service.sync_graphs().await.expect("sync");
    assert_no_stage_failed(&stats);
    assert_eq!(domain_roots(&on.kg_repo.load_graph().await.unwrap()), 0);

    // And back on: restored.
    store_quality_gates(&on, serde_json::json!({ "materialiseDomainRoots": true })).await;
    let stats = on.service.sync_graphs().await.expect("sync");
    assert_no_stage_failed(&stats);
    assert_eq!(domain_roots(&on.kg_repo.load_graph().await.unwrap()), roots);

    // Reasoning switched off after a run: the closure and the stored results are forgotten,
    // so nothing keeps serving the old inference.
    {
        use visionclaw_domain::ports::ontology_repository::OntologyRepository;
        assert!(
            on.engine.read().await.has_closure(),
            "the earlier run left a closure"
        );
        assert!(on
            .onto_repo
            .get_inference_results()
            .await
            .unwrap()
            .is_some());
        store_quality_gates(&on, serde_json::json!({ "ontologyReasoning": false })).await;
        let stats = on.service.sync_graphs().await.expect("sync");
        assert_no_stage_failed(&stats);
        assert!(!on.engine.read().await.has_closure(), "closure cleared");
        assert!(
            on.onto_repo
                .get_inference_results()
                .await
                .unwrap()
                .is_none(),
            "stored inference results cleared"
        );
    }
}

fn assert_no_stage_failed(stats: &SyncStatistics) {
    assert!(
        stats.errors.is_empty(),
        "no sync stage may fail on the fixture: {:?}",
        stats.errors
    );
}

#[actix_rt::test]
async fn header_only_space_domains_survive_fresh_ingest_and_have_navigation_roots() {
    let h = harness().await;
    for (slug, title) in [
        ("space-science-and-systems", "Space Vocabulary"),
        (
            "earth-observation-and-geospatial-sensing",
            "Earth Vocabulary",
        ),
        ("supply-chains-and-logistics", "Supply Vocabulary"),
    ] {
        std::fs::write(
            h.vault.path().join(format!("knowledge/{title}.md")),
            format!("---\ntype: Class\ntitle: {title}\nresource: urn:ngm:class:{slug}-fixture\npublic: true\nstatus: draft\nmaturity: draft\ndomain: {slug}\n---\n"),
        ).unwrap();
    }
    let stats = h.service.sync_graphs_with(true).await.expect("fresh sync");
    assert_no_stage_failed(&stats);
    let graph = h.kg_repo.load_graph().await.unwrap();
    let classes = h.onto_repo.get_classes().await.unwrap();
    for slug in [
        "space-science-and-systems",
        "earth-observation-and-geospatial-sensing",
        "supply-chains-and-logistics",
    ] {
        let iri = format!("urn:ngm:class:{slug}-fixture");
        let class = classes
            .iter()
            .find(|c| c.iri == iri)
            .expect("asserted class");
        assert_eq!(class.source_domain.as_deref(), Some(slug));
        assert_eq!(class.maturity.as_deref(), Some("draft"));
        assert!(graph
            .nodes
            .iter()
            .any(|n| n.metadata_id == format!("domain-root-{slug}")
                && n.group.as_deref() == Some(slug)));
    }
}

/// Whatever is only in the store's log is replayed at the next start, which took 49 s after a full
/// sync of the live corpus. So the tables alone must hold everything a sync wrote.
#[actix_rt::test]
async fn a_sync_leaves_nothing_that_only_the_log_holds() {
    let h = harness().await;
    assert!(h.kg_repo.is_empty().await.unwrap());
    h.service.sync_graphs().await.expect("sync should succeed");
    assert!(!h.kg_repo.is_empty().await.unwrap());
    let written = h.onto_repo.store().len().unwrap();

    let tables = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(h._dir.path().join("oxigraph")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "log") {
            std::fs::copy(&path, tables.path().join(path.file_name().unwrap())).unwrap();
        }
    }
    let reopened = oxigraph::store::Store::open(tables.path()).unwrap();
    assert_eq!(reopened.len().unwrap(), written);
}

#[actix_rt::test]
async fn sync_graphs_ingests_the_local_vault() {
    let h = harness().await;

    let stats = h.service.sync_graphs().await.expect("sync should succeed");
    assert_no_stage_failed(&stats);

    // 4 ontology + 12 knowledge + 4 working = 20 listed pages; `.obsidian/`,
    // the PNG and everything outside the two base paths are not listed.
    assert_eq!(stats.total_files, 20, "the source lists exactly the corpus");

    let graph = h.kg_repo.load_graph().await.expect("graph loads");

    // The private working page is gated out; every other page is a node, and
    // untyped prose defaults to the infrastructure group, represented by one
    // navigation root; the explicit legacy `data` group remains unrecognised.
    assert_eq!(
        graph.nodes.len(),
        20,
        "19 public pages plus the infrastructure navigation root"
    );
    let root = graph
        .nodes
        .iter()
        .find(|n| {
            n.metadata_id == "domain-root-infrastructure"
                && n.group.as_deref() == Some("infrastructure")
        })
        .expect("the infrastructure navigation root");

    // ADR-2035 (amended 2026-10-02): the root's edges to its members survive
    // the store round trip as membership, never as subsumption, so the DAG
    // ranker cannot hang the root beneath the pages it groups.
    let membership: Vec<_> = graph.edges.iter().filter(|e| e.source == root.id).collect();
    assert!(!membership.is_empty(), "the root reaches its members");
    for edge in membership {
        assert_eq!(edge.edge_type.as_deref(), Some("domain_member"));
        assert!(!edge.asserts_subsumption(), "membership is not subClassOf");
    }
    assert!(
        !graph.edges.is_empty(),
        "the wikilink ring and the subclass chain produce edges"
    );
}

/// The domain-root invariant every sync must leave behind: exactly one root
/// node per populated domain, at the id its slug derives, and exactly one
/// `domain_member` spoke per member. No root is a member of another root, no
/// spoke is duplicated, and no membership edge wears the `hierarchical` label.
fn assert_one_root_one_spoke_per_member(
    graph: &visionclaw_domain::models::graph::GraphData,
    slug: &str,
) {
    let roots: Vec<_> = graph
        .nodes
        .iter()
        .filter(|n| n.metadata.get("type").map(String::as_str) == Some("domain_root"))
        .filter(|n| n.group.as_deref() == Some(slug))
        .collect();
    assert_eq!(
        roots.len(),
        1,
        "one {slug} root, found {:?}",
        roots.iter().map(|n| n.id).collect::<Vec<_>>()
    );
    let root = roots[0];
    assert_eq!(
        root.id,
        visionclaw_server::services::github_sync_service::domain_root_node_id(slug),
        "the root sits at the id its slug derives, stable across processes"
    );

    let members: std::collections::BTreeSet<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.group.as_deref() == Some(slug))
        .filter(|n| n.metadata.get("type").map(String::as_str) != Some("domain_root"))
        .map(|n| n.id)
        .collect();
    assert!(!members.is_empty(), "the fixture populates {slug}");

    let all_root_ids: std::collections::HashSet<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.metadata.get("type").map(String::as_str) == Some("domain_root"))
        .map(|n| n.id)
        .collect();
    let mut spokes: Vec<(u32, u32)> = Vec::new();
    for e in &graph.edges {
        if all_root_ids.contains(&e.source) || all_root_ids.contains(&e.target) {
            assert_eq!(e.source, root.id, "only the live root has spokes: {:?}", e);
            assert_eq!(
                e.edge_type.as_deref(),
                Some("domain_member"),
                "spoke label: {:?}",
                e
            );
            assert!(e.owl_property_iri.is_none());
            spokes.push((e.source, e.target));
        }
    }
    let unique: std::collections::BTreeSet<u32> = spokes.iter().map(|&(_, t)| t).collect();
    assert_eq!(
        spokes.len(),
        unique.len(),
        "no (root, member) spoke is duplicated"
    );
    assert_eq!(
        unique, members,
        "exactly one spoke per member, and no root is a member"
    );
}

#[actix_rt::test]
async fn re_syncing_leaves_one_root_and_one_membership_spoke_per_member() {
    let h = harness().await;
    // First a full ingest, then the incremental sync every boot runs.
    for full in [true, false, false] {
        let stats = h.service.sync_graphs_with(full).await.expect("sync");
        assert_no_stage_failed(&stats);
        let graph = h.kg_repo.load_graph().await.unwrap();
        assert_one_root_one_spoke_per_member(&graph, "infrastructure");
    }
}

/// A new install does an ordinary first sync. It must get its ontology from that, and a later
/// ordinary sync must leave a class added at runtime alone.
#[actix_rt::test]
async fn the_first_ordinary_sync_brings_the_classes_and_later_ones_keep_runtime_classes() {
    use visionclaw_domain::ports::ontology_repository::OwlClass;
    let h = harness().await;
    let stats = h.service.sync_graphs().await.expect("first sync");
    assert_no_stage_failed(&stats);
    let first = h.onto_repo.get_classes().await.unwrap();
    assert!(!first.is_empty(), "a new install has its classes");

    let runtime = "urn:ngm:class:added-at-runtime";
    h.onto_repo
        .add_owl_class(&OwlClass {
            iri: runtime.to_string(),
            label: Some("Added at runtime".to_string()),
            ..Default::default()
        })
        .await
        .unwrap();
    h.service.sync_graphs().await.expect("second sync");
    let second = h.onto_repo.get_classes().await.unwrap();
    assert_eq!(second.len(), first.len() + 1);
    assert!(second.iter().any(|c| c.iri == runtime));
}

/// Review: a store without classes may still hold runtime statements in the assert graph (every
/// store filled by ordinary syncs has no class). The first-class bootstrap must not clear them.
#[actix_rt::test]
async fn an_ordinary_sync_keeps_runtime_axioms_and_properties_in_a_store_without_classes() {
    use visionclaw_domain::ports::ontology_repository::{AxiomType, OwlAxiom, OwlProperty};
    let h = harness().await;
    let property = h
        .onto_repo
        .add_owl_property(&OwlProperty {
            iri: "urn:ngm:property:added-at-runtime".to_string(),
            ..Default::default()
        })
        .await
        .unwrap();
    h.onto_repo
        .add_axiom(&OwlAxiom {
            id: None,
            axiom_type: AxiomType::SubClassOf,
            subject: "urn:ngm:class:runtime-child".to_string(),
            object: "urn:ngm:class:runtime-parent".to_string(),
            annotations: Default::default(),
        })
        .await
        .unwrap();
    let held = || {
        let ask = "ASK { GRAPH <urn:ngm:graph:ontology:assert> { \
                   ?a <https://narrativegoldmine.com/ns/v1#subject> \
                   <urn:ngm:class:runtime-child> } }";
        matches!(
            h.onto_repo.store().query(ask).unwrap(),
            oxigraph::sparql::QueryResults::Boolean(true)
        )
    };
    assert!(held());

    h.service.sync_graphs().await.expect("ordinary sync");

    let property_kept = h
        .onto_repo
        .get_owl_property(&property)
        .await
        .unwrap()
        .is_some();
    assert_eq!(
        (held(), property_kept),
        (true, true),
        "(runtime axiom, runtime property) still asserted"
    );
}

/// Review: one class added at runtime before the first sync finishes must not keep the corpus
/// ontology out of a new install.
#[actix_rt::test]
async fn a_runtime_class_does_not_keep_the_corpus_classes_out_of_a_new_install() {
    use visionclaw_domain::ports::ontology_repository::OwlClass;
    let h = harness().await;
    h.onto_repo
        .add_owl_class(&OwlClass {
            iri: "urn:ngm:class:added-before-the-first-sync".to_string(),
            label: Some("Early".to_string()),
            ..Default::default()
        })
        .await
        .unwrap();
    h.service.sync_graphs().await.expect("first sync");
    let classes = h.onto_repo.get_classes().await.unwrap();
    assert!(
        classes.len() > 1,
        "corpus classes missing: {}",
        classes.len()
    );
}

/// The corpus classes come once. What the store already says of one of them stays, and one removed
/// afterwards is not brought back by the next sync. A full sync counts as that once.
#[actix_rt::test]
async fn corpus_classes_are_added_once_and_leave_what_is_there() {
    use visionclaw_domain::ports::ontology_repository::OwlClass;
    let alpha = "urn:ngm:class:alpha";
    let label = |classes: &[OwlClass]| {
        let alpha = classes.iter().find(|c| c.iri == alpha);
        alpha.map(|c| c.label.clone().unwrap_or_default())
    };
    let h = harness().await;
    h.onto_repo
        .add_owl_class(&OwlClass {
            iri: alpha.to_string(),
            label: Some("Named by hand".to_string()),
            ..Default::default()
        })
        .await
        .unwrap();
    h.service.sync_graphs().await.expect("first sync");
    let first = h.onto_repo.get_classes().await.unwrap();
    assert_eq!(label(&first).as_deref(), Some("Named by hand"));
    let labels = "SELECT ?l WHERE { GRAPH <urn:ngm:graph:ontology:assert> { \
                  <urn:ngm:class:alpha> <http://www.w3.org/2000/01/rdf-schema#label> ?l } }";
    let oxigraph::sparql::QueryResults::Solutions(rows) =
        h.onto_repo.store().query(labels).unwrap()
    else {
        panic!("a SELECT")
    };
    assert!(rows.count() <= 1, "one label");

    h.onto_repo.remove_owl_class(alpha).await.unwrap();
    h.service.sync_graphs().await.expect("second sync");
    let second = h.onto_repo.get_classes().await.unwrap();
    assert_eq!(label(&second), None, "removed stays removed");
    assert_eq!(second.len(), first.len() - 1);

    let full = harness().await;
    full.service
        .sync_graphs_with(true)
        .await
        .expect("full sync");
    full.onto_repo.remove_owl_class(alpha).await.unwrap();
    full.service.sync_graphs().await.expect("ordinary sync");
    assert_eq!(label(&full.onto_repo.get_classes().await.unwrap()), None);
}

/// Review: a first sync that could not read one ontology page has not written the corpus classes.
/// The next sync reads the page again, and its class must reach the assert graph.
#[actix_rt::test]
async fn a_page_unread_at_the_first_sync_still_gets_its_class_later() {
    let h = harness().await;
    let page = h.vault.path().join("knowledge/Delta.md");
    let good = std::fs::read(&page).unwrap();
    std::fs::write(&page, [0xff, 0xfe, 0x00]).unwrap();
    let first = h.service.sync_graphs().await.expect("first sync");
    assert!(!first.errors.is_empty(), "the page was not read");

    std::fs::write(&page, good).unwrap();
    let second = h.service.sync_graphs().await.expect("second sync");
    assert_no_stage_failed(&second);
    let classes = h.onto_repo.get_classes().await.unwrap();
    assert!(
        classes.iter().any(|c| c.iri == "urn:ngm:class:delta"),
        "urn:ngm:class:delta never written; the store holds {} classes",
        classes.len()
    );
}

/// A page that joins the corpus later brings its class with the next ordinary sync, related to the
/// classes that are there and not to one that was deleted.
#[actix_rt::test]
async fn a_later_page_brings_its_class_but_not_a_deleted_one() {
    let h = harness().await;
    h.service.sync_graphs().await.expect("first sync");
    h.onto_repo
        .remove_owl_class("urn:ngm:class:beta")
        .await
        .unwrap();
    std::fs::write(
        h.vault.path().join("knowledge/Epsilon.md"),
        "---\ntype: Class\ntitle: Epsilon\nresource: urn:ngm:class:epsilon\nstatus: stable\n\
         public: true\ndomain: data\nmaturity: established\nquality: 0.5\n\
         is-a:\n- '[[Delta]]'\n- '[[Beta]]'\n---\n\nFixture class Epsilon.\n",
    )
    .unwrap();
    let second = h.service.sync_graphs().await.expect("second sync");
    assert_no_stage_failed(&second);
    let holds = |triple: &str| {
        let ask = format!("ASK {{ GRAPH <urn:ngm:graph:ontology:assert> {{ {triple} }} }}");
        matches!(
            h.onto_repo.store().query(&ask).unwrap(),
            oxigraph::sparql::QueryResults::Boolean(true)
        )
    };
    let parent = "<urn:ngm:class:epsilon> \
                  <http://www.w3.org/2000/01/rdf-schema#subClassOf>";
    assert!(holds("<urn:ngm:class:epsilon> a ?t"), "the new class");
    assert!(holds(&format!("{parent} <urn:ngm:class:delta>")));
    assert!(!holds(&format!("{parent} <urn:ngm:class:beta>")));
    assert!(
        !holds("<urn:ngm:class:beta> ?p ?o"),
        "deleted stays deleted"
    );
}

/// A page that leaves the corpus takes its class and the record of it along, so nothing names it
/// any more. When it comes back, so does its class.
#[actix_rt::test]
async fn a_withdrawn_page_leaves_no_trace_of_its_class_and_gets_it_back() {
    let h = harness().await;
    h.service.sync_graphs().await.expect("first sync");
    let named = || {
        let ask = "ASK { GRAPH ?g { { <urn:ngm:class:delta> ?p ?o } UNION \
                   { ?s ?q <urn:ngm:class:delta> } } \
                   FILTER(?g IN (<urn:ngm:graph:ontology:assert>, <urn:ngm:graph:migrations>)) }";
        matches!(
            h.onto_repo.store().query(ask).unwrap(),
            oxigraph::sparql::QueryResults::Boolean(true)
        )
    };
    assert!(named());
    let page = h.vault.path().join("knowledge/Delta.md");
    let public = std::fs::read_to_string(&page).unwrap();
    let withdrawn = [None, Some(public.replace("public: true", "public: false"))];
    for text in withdrawn {
        match text {
            Some(text) => std::fs::write(&page, text).unwrap(),
            None => std::fs::remove_file(&page).unwrap(),
        }
        h.service.sync_graphs().await.expect("withdrawing sync");
        assert!(!named(), "withdrawn");
        std::fs::write(&page, &public).unwrap();
        h.service.sync_graphs().await.expect("restoring sync");
        let classes = h.onto_repo.get_classes().await.unwrap();
        assert!(classes.iter().any(|c| c.iri == "urn:ngm:class:delta"));
    }
}

/// The live store on 2 Oct held what every pre-fix process left behind: an
/// older root at a process-counter id with `hierarchical` spokes and no
/// provenance. A sync must replace that state, not add a second root beside it.
#[actix_rt::test]
async fn a_sync_replaces_a_legacy_root_and_its_hierarchical_spokes() {
    let h = harness().await;
    h.service.sync_graphs_with(true).await.expect("first sync");
    let graph = h.kg_repo.load_graph().await.unwrap();
    let members: Vec<u32> = graph
        .nodes
        .iter()
        .filter(|n| n.group.as_deref() == Some("infrastructure"))
        .filter(|n| n.metadata.get("type").map(String::as_str) != Some("domain_root"))
        .map(|n| n.id)
        .collect();

    let mut legacy = visionclaw_domain::models::node::Node::new_with_id(
        "domain-root-infrastructure".to_string(),
        Some(937),
    );
    legacy.label = "Infrastructure".to_string();
    legacy.node_type = Some("domain_root".to_string());
    legacy.group = Some("infrastructure".to_string());
    legacy.owl_class_iri = Some("urn:ngm:domain:infrastructure".to_string());
    legacy
        .metadata
        .insert("type".to_string(), "domain_root".to_string());
    h.kg_repo.batch_add_nodes(vec![legacy]).await.unwrap();
    let spokes: Vec<visionclaw_domain::models::edge::Edge> = members
        .iter()
        .map(|&m| visionclaw_domain::models::edge::Edge {
            id: format!("domain_937_{m}"),
            source: 937,
            target: m,
            weight: 1.5,
            edge_type: Some("hierarchical".to_string()),
            owl_property_iri: None,
            metadata: None,
            // A legacy spoke written before provenance existed.
            provenance: None,
        })
        .collect();
    h.kg_repo.batch_add_edges(spokes).await.unwrap();

    // The incremental sync every boot runs, as on the live stack.
    let stats = h.service.sync_graphs().await.expect("re-sync");
    assert_no_stage_failed(&stats);
    let graph = h.kg_repo.load_graph().await.unwrap();
    assert!(
        graph.nodes.iter().all(|n| n.id != 937),
        "the legacy root is purged"
    );
    assert_one_root_one_spoke_per_member(&graph, "infrastructure");
}

/// The ontology half: a full sync rebuilds the assert graph from the freshly
/// ingested corpus and runs Whelk over it, materialising inferred edges.
#[actix_rt::test]
async fn a_full_sync_rebuilds_the_assert_graph_and_reasons() {
    let h = harness().await;

    let stats = h
        .service
        .sync_graphs_with(true)
        .await
        .expect("full sync should succeed");
    assert_no_stage_failed(&stats);
    assert_eq!(stats.skipped_files, 0, "a full sync bypasses the marker");

    let classes = h.onto_repo.get_classes().await.expect("classes");
    assert!(
        classes.len() >= 4,
        "the four frontmatter classes reach the assert graph, got {}",
        classes.len()
    );

    // Whelk ran and its closure was persisted. The fixture's chain asserts
    // every immediate parent explicitly, so ADR-2071 suppression correctly
    // emits no *graph* edges — the evidence that reasoning ran is the
    // populated inferred named graph.
    let inferred = h
        .onto_repo
        .store()
        .query("ASK { GRAPH <urn:ngm:graph:ontology:inferred> { ?s ?p ?o } }")
        .expect("inferred-graph query");
    match inferred {
        oxigraph::sparql::QueryResults::Boolean(present) => assert!(
            present,
            "post-sync Whelk reasoning persisted an inferred closure"
        ),
        _ => panic!("ASK must return a boolean"),
    }
}

/// Frontmatter relations become typed edges, and a class keeps its node when a
/// public working page shares its identity (the cross-graph twin join).
#[actix_rt::test]
async fn frontmatter_relations_are_typed_edges_and_a_class_wins_its_working_twin() {
    let h = harness().await;
    // A public working note twinned with the Alpha class. `working/` sorts
    // after `knowledge/`, so without the yield rule its batch would upsert
    // over the class node.
    std::fs::write(
        h.vault.path().join("working/Alpha.md"),
        "---\ntype: Note\nvisibility: public\n---\n\n# Alpha\n\nA working note.\n",
    )
    .unwrap();

    let stats = h.service.sync_graphs_with(true).await.expect("sync");
    assert_no_stage_failed(&stats);
    assert_eq!(stats.total_files, 21);

    let graph = h.kg_repo.load_graph().await.expect("graph loads");
    assert_eq!(
        graph.nodes.len(),
        20,
        "the twin joins the class node and the data-domain root remains"
    );
    let alpha = graph
        .nodes
        .iter()
        .find(|n| n.metadata_id == "Alpha")
        .expect("the Alpha node");
    assert_eq!(
        alpha.metadata.get("ontology_type").map(String::as_str),
        Some("Class"),
        "the class, not its working twin, owns the node"
    );
    assert_eq!(alpha.owl_class_iri.as_deref(), Some("urn:ngm:class:alpha"));

    let beta = graph
        .nodes
        .iter()
        .find(|n| n.metadata_id == "Beta")
        .expect("the Beta node");
    let subclass = graph
        .edges
        .iter()
        .find(|e| e.source == beta.id && e.target == alpha.id)
        .expect("Beta is-a Alpha is an edge");
    assert_eq!(subclass.edge_type.as_deref(), Some("hierarchical"));
    assert_eq!(
        subclass.owl_property_iri.as_deref(),
        Some("http://www.w3.org/2000/01/rdf-schema#subClassOf"),
        "the predicate survives the store round trip"
    );
    assert!(
        subclass.asserts_subsumption(),
        "the live ingest's subclass edge is what the DAG ranker layers"
    );

    let axioms = h.onto_repo.get_axioms().await.expect("axioms");
    assert!(
        axioms
            .iter()
            .any(|a| a.subject == "urn:ngm:class:beta" && a.object == "urn:ngm:class:alpha"),
        "the assert graph carries Beta SubClassOf Alpha"
    );
}

/// Two pages can get one node id: by the same slug, or by different slugs with the same hash. Then
/// only one of them is in the graph, and every sync says so, also one that reads no page again.
#[actix_rt::test]
async fn pages_that_share_a_node_are_reported() {
    let h = harness().await;
    let first = h.service.sync_graphs().await.expect("first sync");
    assert!(first.pages_sharing_a_node.is_empty(), "twins are one page");

    for name in ["C", "C++", "Page 16092", "Page 44560"] {
        std::fs::write(
            h.vault.path().join(format!("knowledge/{name}.md")),
            format!("---\npublic: true\n---\n\n# {name}\n"),
        )
        .unwrap();
    }
    for sync in ["with them", "without a change"] {
        let stats = h.service.sync_graphs().await.expect(sync);
        let mut groups = stats.pages_sharing_a_node;
        groups.sort();
        assert_eq!(
            groups,
            [["C", "C++"], ["Page 16092", "Page 44560"]],
            "{sync}"
        );
    }
    let graph = h.kg_repo.load_graph().await.expect("graph");
    let stored = |name: &str| graph.nodes.iter().any(|n| n.metadata_id == name);
    assert!(stored("C") != stored("C++"));
    assert!(stored("Page 16092") != stored("Page 44560"));
}

#[actix_rt::test]
async fn a_second_sync_skips_unchanged_pages() {
    let h = harness().await;
    h.service.sync_graphs().await.expect("first sync");

    let second = h.service.sync_graphs().await.expect("second sync");
    assert_no_stage_failed(&second);
    assert_eq!(
        second.skipped_files, second.total_files,
        "an untouched vault re-syncs nothing — the mtime:size marker holds"
    );

    std::fs::write(
        h.vault.path().join("knowledge/Page 00.md"),
        "---\npublic: true\n---\n\n# Page 00\n\nLinks to [[Page 01]].\n",
    )
    .unwrap();

    let third = h.service.sync_graphs().await.expect("third sync");
    assert_eq!(
        third.total_files - third.skipped_files,
        1,
        "exactly the rewritten page re-processes"
    );
}

/// The vault, but one page never arrives.
struct Stalls(LocalDirectorySource);

#[async_trait::async_trait]
impl CorpusSource for Stalls {
    fn describe(&self) -> SourceDescriptor {
        self.0.describe()
    }
    fn base_paths(&self) -> &[String] {
        self.0.base_paths()
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        self.0.list_pages().await
    }
    async fn list_pages_under(&self, prefix: &str) -> Result<Vec<CorpusPage>, String> {
        self.0.list_pages_under(prefix).await
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        if page.path.ends_with("Page 05.md") {
            std::future::pending::<()>().await;
        }
        self.0.fetch_page(page).await
    }
}

/// A full sync empties the store first. If the server stops in the middle of it, the next
/// ordinary sync must not take the pages for stored.
#[actix_rt::test]
async fn an_ordinary_sync_finishes_a_full_one_that_was_stopped() {
    let h = harness().await;
    h.service.sync_graphs().await.expect("first sync");
    let ids = |graph: Arc<visionclaw_domain::models::graph::GraphData>| {
        let mut ids: Vec<u32> = graph.nodes.iter().map(|n| n.id).collect();
        ids.sort_unstable();
        ids
    };
    let whole = ids(h.kg_repo.load_graph().await.unwrap());

    let stalls = GitHubSyncService::new(
        Arc::new(Stalls(LocalDirectorySource::new(
            h.vault.path(),
            vec!["knowledge".into(), "working".into()],
        ))),
        h.kg_repo.clone() as Arc<dyn KnowledgeGraphRepository>,
        h.onto_repo.clone(),
        h.sync_db.clone(),
        h.engine.clone(),
    );
    let stopped = std::time::Duration::from_secs(3);
    let full = tokio::time::timeout(stopped, stalls.sync_graphs_with(true)).await;
    assert!(full.is_err(), "stopped in the middle");
    assert_ne!(ids(h.kg_repo.load_graph().await.unwrap()), whole);

    let next = h.service.sync_graphs().await.expect("ordinary sync");
    assert_no_stage_failed(&next);
    assert_eq!(ids(h.kg_repo.load_graph().await.unwrap()), whole);
    let later = h.service.sync_graphs().await.expect("one more");
    assert_eq!(later.skipped_files, later.total_files, "it is finished now");
}

/// PRD-sovereign-corpus §5 acceptance 3, without a deploy: a full sync of the
/// REAL vault through `LocalDirectorySource`, reporting the node, edge and
/// ontology-class counts to set against the pre-change GitHub-ingest baseline
/// (13,165 nodes / 153,960 edges / 4,167 classes).
///
/// Ignored by default — it reads `VAULT_ROOT` (plus the optional
/// `VAULT_BASE_PATHS`) and walks ~11k pages. Run it with
/// `VAULT_ROOT=/path/to/visionGraph cargo test --test corpus_local_sync \
///  -- --ignored --nocapture real_vault`.
#[actix_rt::test]
#[ignore = "reads the real vault named by VAULT_ROOT"]
async fn real_vault_ingest_counts() {
    let source =
        Arc::new(LocalDirectorySource::from_env().expect("VAULT_ROOT must name the vault"));
    let dir = tempfile::tempdir().unwrap();
    let onto_repo = Arc::new(
        OxigraphOntologyRepository::open(&dir.path().join("oxigraph"))
            .await
            .expect("oxigraph store"),
    );
    let kg_repo = Arc::new(OxigraphGraphRepository::from_store(
        onto_repo.store().clone(),
    ));
    let sync_db = Arc::new(
        SqliteSettingsRepository::open(&dir.path().join("settings.sqlite3"))
            .await
            .expect("sqlite settings"),
    );
    let service = GitHubSyncService::new(
        source,
        kg_repo.clone() as Arc<dyn KnowledgeGraphRepository>,
        onto_repo.clone(),
        sync_db,
        Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
    );

    let stats = service
        .sync_graphs_with(true)
        .await
        .expect("full sync of the real vault");
    let graph = kg_repo.load_graph().await.expect("graph loads");
    let classes = onto_repo.get_classes().await.expect("classes");

    let mut by_type: std::collections::BTreeMap<String, usize> = Default::default();
    for node in &graph.nodes {
        *by_type
            .entry(node.node_type.clone().unwrap_or_default())
            .or_default() += 1;
    }
    let mut ontology_types: std::collections::BTreeMap<String, usize> = Default::default();
    for node in &graph.nodes {
        if let Some(t) = node.metadata.get("ontology_type") {
            *ontology_types.entry(t.clone()).or_default() += 1;
        }
    }
    let mut edge_types: std::collections::BTreeMap<String, usize> = Default::default();
    for edge in &graph.edges {
        *edge_types
            .entry(edge.edge_type.clone().unwrap_or_default())
            .or_default() += 1;
    }

    println!("REAL-VAULT total_files      = {}", stats.total_files);
    println!("REAL-VAULT sync errors      = {:?}", stats.errors);
    println!("REAL-VAULT nodes            = {}", graph.nodes.len());
    println!("REAL-VAULT edges            = {}", graph.edges.len());
    println!("REAL-VAULT ontology classes = {}", classes.len());
    println!("REAL-VAULT node types       = {:?}", by_type);
    println!("REAL-VAULT ontology_type    = {:?}", ontology_types);
    println!("REAL-VAULT edge types       = {:?}", edge_types);

    assert!(!graph.nodes.is_empty(), "the real vault ingests");
}

/// Run `git` in the fixture vault with a fixed identity and commit time.
fn git(vault: &std::path::Path, at: &str, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(vault)
        .args([
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_AUTHOR_DATE", at)
        .env("GIT_COMMITTER_DATE", at)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?}");
}

fn node_meta<'a>(
    graph: &'a visionclaw_domain::models::graph::GraphData,
    id: &str,
) -> &'a std::collections::HashMap<String, String> {
    &graph
        .nodes
        .iter()
        .find(|n| n.metadata_id == id)
        .unwrap_or_else(|| panic!("node {id}"))
        .metadata
}

/// ADR-2184/2185: a vault that is a git checkout gives every synced page its real commit
/// history, on the class path and the plain path alike.
#[actix_rt::test]
async fn synced_pages_carry_their_commit_history() {
    let h = harness().await;
    let v = h.vault.path();
    git(v, "2026-10-01T08:00:00+02:00", &["init", "-q"]);
    git(v, "2026-10-01T08:00:00+02:00", &["add", "-A"]);
    git(
        v,
        "2026-10-01T08:00:00+02:00",
        &["commit", "-q", "-m", "fixture"],
    );
    std::fs::write(
        v.join("knowledge/Page 00.md"),
        "---\npublic: true\n---\n\n# Page 00\n\nEdited. Links to [[Page 01]].\n",
    )
    .unwrap();
    git(v, "2026-11-04T14:51:04Z", &["commit", "-q", "-am", "edit"]);

    let stats = h.service.sync_graphs_with(true).await.expect("sync");
    assert_no_stage_failed(&stats);
    let graph = h.kg_repo.load_graph().await.unwrap();

    let class = node_meta(&graph, "Alpha");
    assert_eq!(class["last_commit"], "2026-10-01T06:00:00Z");
    assert_eq!(class["last_modified"], "2026-10-01T06:00:00Z");
    assert_eq!(class["change_count"], "1");

    let page = node_meta(&graph, "Page 00");
    assert_eq!(page["last_commit"], "2026-11-04T14:51:04Z");
    assert_eq!(page["change_count"], "2");
}

/// Without history (the vault is not a git checkout) the keys are omitted, never invented
/// from the sync time or a file mtime.
#[actix_rt::test]
async fn without_history_synced_pages_omit_the_temporal_keys() {
    let h = harness().await;
    let stats = h.service.sync_graphs_with(true).await.expect("sync");
    assert_no_stage_failed(&stats);
    let graph = h.kg_repo.load_graph().await.unwrap();
    for id in ["Alpha", "Page 00"] {
        let m = node_meta(&graph, id);
        for key in ["last_modified", "last_commit", "change_count"] {
            assert!(!m.contains_key(key), "{id} must not carry {key}: {m:?}");
        }
    }
}

const REVIEWER: &str = "b41654017f6850b13857d19d8ae0e3f88f1365600cab0321e8101c9e92682f7a";

/// `page` as `vault apply` leaves it after `REVIEWER` approved a change to it.
fn approved(id: &str, page: &str) -> String {
    use vault_core::apply::{apply_promotion, case_id_for, page_digest, Citation};
    use vault_core::proposal::{Level, PatchProposal};
    let after = page.replace("quality: 0.35", "quality: 0.55");
    let n = page.lines().count();
    let mut diff = format!("--- a/{id}\n+++ b/{id}\n@@ -1,{n} +1,{n} @@\n");
    for (old, new) in page.lines().zip(after.lines()) {
        if old == new {
            diff.push_str(&format!(" {old}\n"));
        } else {
            diff.push_str(&format!("-{old}\n+{new}\n"));
        }
    }
    let proposal = PatchProposal::new(
        Level::Content,
        "urn:ngm:class:fixture",
        id,
        "why",
        diff,
        vec![],
        "process:vault/1.0",
        "g",
        "2027-01-01T00:00:00Z",
    )
    .with_base(page_digest(Some(page)));
    let citation = Citation {
        case_id: case_id_for(&proposal),
        proposal_event_id: "a".repeat(64),
        proposal_signed_at: "2026-12-20T10:00:00Z".into(),
        decision_event_id: "b".repeat(64),
        decision_signed_at: "2026-12-21T10:00:00Z".into(),
        decider: REVIEWER.into(),
        human: true,
    };
    let roster = vault_core::roster::Roster::from_yaml_str(&roster_yaml());
    apply_promotion(id, Some(page), &proposal, &citation, &roster)
        .expect("a fixture change applies")
        .text
}

fn roster_yaml() -> String {
    format!("principals:\n  - did: did:nostr:{REVIEWER}\n    label: reviewer\n    kind: human\n")
}

fn write_page(h: &Harness, rel: &str, text: &str) {
    std::fs::write(h.vault.path().join(rel), text).unwrap();
}

/// The approval state a caller sees on the node labelled `label`: `None` for a
/// node with no state, a panic for a node the caller is not given.
fn state_of(graph: &visionclaw_domain::models::graph::GraphData, label: &str) -> Option<String> {
    graph
        .nodes
        .iter()
        .find(|n| n.label == label)
        .unwrap_or_else(|| panic!("no node {label}"))
        .metadata
        .get("approval_state")
        .cloned()
}

/// ADR-2267: a sync says of each published page whether its approval stamp
/// stands, was overtaken by an edit, or is not there. It holds nothing back.
#[actix_rt::test]
async fn a_sync_reports_the_approval_state_of_each_published_page() {
    use visionclaw_domain::utils::visibility_filter::visible_subgraph;
    let h = harness().await;
    std::fs::write(
        h.vault.path().join("ontology/attribution.yaml"),
        roster_yaml(),
    )
    .unwrap();
    let page = |name: &str, publication: &str| {
        format!("---\ntype: Class\ntitle: {name}\nresource: urn:ngm:class:{}\n{publication}domain: data\nquality: 0.35\n---\n\nFixture.\n", name.to_lowercase())
    };
    let public = "public: true\n";
    write_page(
        &h,
        "knowledge/Stands.md",
        &approved("Stands", &page("Stands", public)),
    );
    let edited = approved("Edited", &page("Edited", public)) + "A later line.\n";
    write_page(&h, "knowledge/Edited.md", &edited);
    let broken = approved("Broken", &page("Broken", public)).replace("base: ", "was: ");
    write_page(&h, "knowledge/Broken.md", &broken);
    // Held back: one that no reader may know of, and one that is in the graph as
    // a formal class but is not published.
    write_page(
        &h,
        "knowledge/Secret.md",
        &approved("Secret", &page("Secret", "")),
    );
    write_page(
        &h,
        "knowledge/Unpublished.md",
        &approved(
            "Unpublished",
            "---\ntitle: Unpublished\nowl-class: mv:Unpublished\nquality: 0.35\n---\n\nFixture.\n",
        ),
    );

    let stats = h.service.sync_graphs().await.expect("sync");
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    let counts = stats.approvals.expect("the roster loads");
    assert_eq!(
        (
            counts.approval_claimed,
            counts.approval_mismatch,
            counts.unconfirmed
        ),
        (1, 1, 1),
        "held-back pages are not counted: {counts:?}"
    );
    // The nineteen published fixture pages carry no stamp.
    assert_eq!(counts.never_approved, 19);

    let graph = h.kg_repo.load_graph().await.unwrap();
    let state = |label: &str| state_of(&graph, label);
    assert_eq!(state("Stands").as_deref(), Some("approval_claimed"));
    assert_eq!(state("Edited").as_deref(), Some("approval_mismatch"));
    assert_eq!(state("Broken").as_deref(), Some("unconfirmed"));
    assert_eq!(state("Alpha").as_deref(), Some("never_approved"));
    assert_eq!(state("Page 00").as_deref(), Some("never_approved"));
    assert_eq!(state("Unpublished").as_deref(), Some("approval_claimed"));

    // What a caller who may not see a page is given: neither node nor state.
    let seen = visible_subgraph(&graph, None, true);
    for hidden in ["Secret", "Unpublished"] {
        assert!(!seen.nodes.iter().any(|n| n.label == hidden), "{hidden}");
    }
    assert!(seen.nodes.iter().any(|n| n.label == "Edited"));

    // An edit after approval is noticed at the next sync, which counts only
    // what it read.
    let stands = h.vault.path().join("knowledge/Stands.md");
    let text = std::fs::read_to_string(&stands).unwrap();
    std::fs::write(&stands, text + "Edited by hand.\n").unwrap();
    let again = h.service.sync_graphs().await.expect("second sync");
    let counts = again.approvals.unwrap();
    assert_eq!((counts.approval_mismatch, counts.never_approved), (1, 0));
    let graph = h.kg_repo.load_graph().await.unwrap();
    assert_eq!(
        state_of(&graph, "Stands").as_deref(),
        Some("approval_mismatch")
    );
}

/// A key that leaves the roster confirms nothing any more, and an ordinary sync
/// notices. A roster that does not load for once changes no state.
#[actix_rt::test]
async fn a_changed_roster_judges_every_page_again() {
    let h = harness().await;
    write_page(&h, "ontology/attribution.yaml", &roster_yaml());
    let page = "---\ntype: Class\ntitle: Stands\nresource: urn:ngm:class:stands\npublic: true\ndomain: data\nquality: 0.35\n---\n\nFixture.\n";
    write_page(&h, "knowledge/Stands.md", &approved("Stands", page));
    let sync = || async {
        let stats = h.service.sync_graphs().await.expect("sync");
        assert!(stats.errors.is_empty(), "{:?}", stats.errors);
        let graph = h.kg_repo.load_graph().await.unwrap();
        (state_of(&graph, "Stands"), stats.skipped_files)
    };
    let claimed = Some("approval_claimed".to_string());
    assert_eq!(sync().await.0, claimed);
    let (state, skipped) = sync().await;
    assert!(state == claimed && skipped > 0, "nothing changed");

    write_page(&h, "ontology/attribution.yaml", "principals: 3\n");
    let (state, skipped) = sync().await;
    assert!(state == claimed && skipped > 0, "it did not load");

    write_page(&h, "ontology/attribution.yaml", "principals: []\n");
    assert_eq!(sync().await, (Some("unconfirmed".to_string()), 0));
    assert!(sync().await.1 > 0, "read again once");
}

/// The check reports; it cannot fail a sync. A roster that does not load leaves
/// the states unsaid, not "never approved".
#[actix_rt::test]
async fn a_roster_that_does_not_load_costs_only_the_approval_states() {
    let h = harness().await;
    std::fs::write(
        h.vault.path().join("ontology/attribution.yaml"),
        "principals: 3\n",
    )
    .unwrap();
    let stats = h.service.sync_graphs().await.expect("sync");
    assert_no_stage_failed(&stats);
    assert_eq!(stats.approvals, None);
    let graph = h.kg_repo.load_graph().await.unwrap();
    assert_eq!(state_of(&graph, "Alpha"), None);
}

/// The vault seen as a source that has no roster to give, as GitHub is.
struct NoRoster(LocalDirectorySource);

#[async_trait::async_trait]
impl CorpusSource for NoRoster {
    fn describe(&self) -> SourceDescriptor {
        self.0.describe()
    }
    fn base_paths(&self) -> &[String] {
        self.0.base_paths()
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        self.0.list_pages().await
    }
    async fn list_pages_under(&self, prefix: &str) -> Result<Vec<CorpusPage>, String> {
        self.0.list_pages_under(prefix).await
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        self.0.fetch_page(page).await
    }
}

#[actix_rt::test]
async fn a_source_without_a_roster_confirms_no_stamp_and_the_answer_says_so() {
    let mut h = harness().await;
    write_page(&h, "ontology/attribution.yaml", &roster_yaml());
    let page = "---\ntype: Class\ntitle: Stands\nresource: urn:ngm:class:stands\npublic: true\ndomain: data\nquality: 0.35\n---\n\nFixture.\n";
    write_page(&h, "knowledge/Stands.md", &approved("Stands", page));
    h.service = GitHubSyncService::new(
        Arc::new(NoRoster(LocalDirectorySource::new(
            h.vault.path(),
            vec!["knowledge".into(), "working".into()],
        ))),
        h.kg_repo.clone() as Arc<dyn KnowledgeGraphRepository>,
        h.onto_repo.clone(),
        h.sync_db.clone(),
        h.engine.clone(),
    );
    let stats = h.service.sync_graphs().await.expect("sync");
    assert_eq!(stats.approvals.expect("counted").unconfirmed, 1);
    let graph = h.kg_repo.load_graph().await.unwrap();
    assert_eq!(state_of(&graph, "Stands").as_deref(), Some("unconfirmed"));

    // The route's answer carries the same counts.
    let answer = serde_json::to_value(
        visionclaw_server::handlers::admin_sync_handler::SyncStatisticsDto::from(stats),
    )
    .unwrap();
    assert_eq!(answer["approvals"]["unconfirmed"], 1);
}

#[actix_rt::test]
async fn a_twin_read_again_to_take_over_a_node_is_counted_once() {
    let h = harness().await;
    write_page(
        &h,
        "knowledge/Twin.md",
        "---\npublic: true\n---\n\nKnowledge.\n",
    );
    write_page(
        &h,
        "working/Twin.md",
        "---\nvisibility: public\n---\n\nWorking.\n",
    );
    h.service.sync_graphs().await.expect("sync");
    write_page(
        &h,
        "knowledge/Twin.md",
        "---\npublic: false\n---\n\nWithdrawn.\n",
    );
    write_page(
        &h,
        "working/Twin.md",
        "---\nvisibility: public\n---\n\nWorking, edited.\n",
    );
    let stats = h.service.sync_graphs().await.expect("second sync");
    assert!(stats.errors.is_empty(), "{:?}", stats.errors);
    assert_eq!(stats.approvals.expect("counted").never_approved, 1);
}
