//! While a sync writes, the ontology store has classes whose pages the running graph does not have.
//! Nobody can say then who may see them, so nobody is told of them; a class written at runtime has
//! no page and stays.

use std::collections::BTreeSet;
use std::sync::Arc;

use actix_web::web;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::ports::ontology_repository::{OntologyRepository, OwlClass};
use visionclaw_server::actors::messages::ReloadGraphFromDatabase;
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::graph_access::{caller_hidden_classes, report_reader};
use visionclaw_server::middleware::classes_of_one_moment::classes_of_one_moment;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::settings::auth_extractor::{AuthenticatedUser, OptionalAuth};

const BEFORE: &str = "urn:t:Before";
const PUBLIC: &str = "urn:t:NewPublic";
const PRIVATE: &str = "urn:t:NewPrivate";
/// A page that names no class IRI: the store makes one of the page's name.
const UNNAMED: &str = "urn:ngm:class:unnamed-private";
const RUNTIME: &str = "urn:t:Runtime";

fn pages(iris: &[&str]) -> GraphData {
    let mut graph = GraphData::new();
    for (i, iri) in iris.iter().enumerate() {
        let mut node = Node::new_with_id(iri.to_string(), Some(i as u32 + 1));
        node.owl_class_iri = Some(iri.to_string());
        if *iri == UNNAMED {
            node.metadata_id = "Unnamed private".into();
            node.owl_class_iri = None;
        }
        let (key, value) = match *iri {
            PRIVATE | UNNAMED => ("owner_pubkey", owner()),
            _ => ("public", "true".into()),
        };
        node.metadata.insert(key.into(), value);
        graph.nodes.push(node);
    }
    graph
}

fn owner() -> String {
    "a".repeat(64)
}

#[actix_web::test]
async fn they_are_nobodys_until_their_pages_are_loaded() {
    visionclaw_gpu::test_device::hide_unless_asked_for("classes_of_pages_not_loaded");
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    std::env::remove_var("ORCHESTRATOR_WS_URL");
    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared).await;
    let github = Arc::new(github.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let state = AppState::new(settings, github, content, None, None, None, "s".into());
    let state = web::Data::new(state.await.expect("application state"));
    let ontology = state.ontology_repository.clone();
    let load = |iris: &'static [&'static str]| {
        let state = state.clone();
        async move {
            let pages = pages(iris);
            state.graph_adapter.save_graph(&pages).await.unwrap();
            let loaded = state.graph_service_addr.send(ReloadGraphFromDatabase);
            loaded.await.unwrap().unwrap();
        }
    };
    // What a visitor, a stranger and the owner of the private page may see, by the ontology routes
    // and by a report, and whether the reader of a report counts as one who sees everything.
    let seen = || async {
        let mut all = Vec::new();
        for who in [None, Some("b".repeat(64)), Some(owner())] {
            let caller = OptionalAuth(who.clone().map(|pubkey| AuthenticatedUser {
                pubkey,
                is_power_user: false,
            }));
            let graph = &state.graph_service_addr;
            let by_route = caller_hidden_classes(graph, &*ontology, &caller).await;
            let by_route = by_route.expect("pages are loaded");
            let report = report_reader(graph, &*ontology, who.as_deref()).await;
            let (by_report, everything) = report.expect("pages are loaded");
            assert_eq!(by_route.as_set(), by_report.as_set());
            let classes = by_route.classes(ontology.list_owl_classes().await.unwrap());
            let classes: BTreeSet<String> = classes.into_iter().map(|c| c.iri).collect();
            all.push((classes, everything));
        }
        all
    };
    let these = |iris: &[&str], everything| {
        let iris: BTreeSet<String> = iris.iter().map(|iri| iri.to_string()).collect();
        (iris, everything)
    };

    ontology
        .rebuild_from_corpus(&pages(&[BEFORE]))
        .await
        .unwrap();
    let runtime = OwlClass {
        iri: RUNTIME.into(),
        ..OwlClass::default()
    };
    ontology.add_owl_class(&runtime).await.unwrap();
    load(&[BEFORE]).await;
    let all = these(&[BEFORE, RUNTIME], true);
    assert_eq!(seen().await, [all.clone(), all.clone(), all]);

    // An ordinary sync has added two classes, and the graph has not been loaded again.
    let now = pages(&[BEFORE, PUBLIC, PRIVATE, UNNAMED]);
    ontology.add_new_corpus_classes(&now).await.unwrap();
    let known = these(&[BEFORE, RUNTIME], false);
    assert_eq!(seen().await, [known.clone(), known.clone(), known]);

    load(&[BEFORE, PUBLIC, PRIVATE, UNNAMED]).await;
    let others = these(&[BEFORE, PUBLIC, RUNTIME], false);
    let owners = these(&[BEFORE, PUBLIC, PRIVATE, UNNAMED, RUNTIME], true);
    assert_eq!(seen().await, [others.clone(), others, owners]);

    // A full sync stopped after it had written the first page, and the server started again.
    ontology.rebuild_from_corpus(&now).await.unwrap();
    load(&[BEFORE]).await;
    let known = these(&[BEFORE], false);
    assert_eq!(seen().await, [known.clone(), known.clone(), known]);

    // A sync that writes between the moment a request is judged and the moment it reads.
    ontology
        .rebuild_from_corpus(&pages(&[BEFORE]))
        .await
        .unwrap();
    // `leaves`: the classes whose pages it finds gone, each withdrawn by itself.
    let read = |leaves: &'static [&'static str], sync: Option<GraphData>| {
        let state = state.clone();
        async move {
            let route = move |state: web::Data<AppState>| {
                let sync = sync.clone();
                async move {
                    let graph = &state.graph_service_addr;
                    let ontology = &state.ontology_repository;
                    let visitor = OptionalAuth(None);
                    let hidden = caller_hidden_classes(graph, &**ontology, &visitor).await?;
                    for iri in leaves {
                        ontology.withdraw_corpus_class(iri).await.unwrap();
                    }
                    if let Some(pages) = sync {
                        ontology.add_new_corpus_classes(&pages).await.unwrap();
                    }
                    let classes = hidden.classes(ontology.list_owl_classes().await.unwrap());
                    let classes: Vec<String> = classes.into_iter().map(|c| c.iri).collect();
                    Ok::<_, actix_web::Error>(web::Json(classes))
                }
            };
            let app = actix_web::App::new().app_data(state).service(
                web::scope("/api")
                    .wrap(actix_web::middleware::from_fn(classes_of_one_moment))
                    .route("/classes/{of}", web::get().to(route)),
            );
            let app = actix_web::test::init_service(app).await;
            let request = actix_web::test::TestRequest::get().uri("/api/classes/all");
            let answer = actix_web::test::call_service(&app, request.to_request()).await;
            let status = answer.status().as_u16();
            let body = actix_web::test::read_body(answer).await;
            (status, String::from_utf8(body.to_vec()).unwrap())
        }
    };
    let quiet = (200, format!("[\"{BEFORE}\"]"));
    assert_eq!(read(&[], None).await, quiet);
    // One that adds nothing does not disturb a reader, however many pages have left.
    let many: Vec<&str> = (0..50)
        .map(|i| &*format!("urn:t:Leaves{i}").leak())
        .collect();
    let many: &[&str] = many.leak();
    let all = pages(&[&[BEFORE], many].concat());
    ontology.rebuild_from_corpus(&all).await.unwrap();
    assert_eq!(read(many, Some(pages(&[BEFORE]))).await, quiet);
    // A page that leaves its class for a new one, which it is given at the end of the sync.
    ontology.add_new_corpus_classes(&all).await.unwrap();
    let left = many.split_at(1).0;
    let (status, body) = read(left, Some(pages(&[BEFORE, PRIVATE]))).await;
    assert_eq!(status, 503, "{body}");
    assert!(!body.contains(PRIVATE), "{body}");
    ontology
        .rebuild_from_corpus(&pages(&[BEFORE]))
        .await
        .unwrap();

    let (status, body) = read(&[], Some(now)).await;
    assert_eq!(status, 503, "{body}");
    assert!(
        body.contains("graph_loading") && !body.contains(PRIVATE),
        "{body}"
    );
    assert_eq!(read(&[], None).await, quiet);
}

/// Not a check, a measurement: how long it takes to find the classes without a loaded page.
#[actix_web::test]
#[ignore = "measurement"]
async fn the_time_it_takes() {
    use visionclaw_server::adapters::OxigraphOntologyRepository;
    use visionclaw_server::services::ontology_visibility::HiddenClasses;
    for n in [10_000, 30_000] {
        let dir = tempfile::tempdir().unwrap();
        let ontology = OxigraphOntologyRepository::open(dir.path()).await.unwrap();
        let names: Vec<String> = (0..n).map(|i| format!("urn:t:Class{i}")).collect();
        let graph = pages(&names.iter().map(String::as_str).collect::<Vec<_>>());
        ontology.rebuild_from_corpus(&graph).await.unwrap();
        let mut times = Vec::new();
        for _ in 0..7 {
            let begun = std::time::Instant::now();
            let hidden = HiddenClasses::none().with_unknown(&graph, None, &ontology);
            assert!(hidden.await.unwrap().is_empty());
            times.push(begun.elapsed());
        }
        times.sort();
        println!(
            "{n} classes: {:?} to {:?}, median {:?}",
            times[0], times[6], times[3]
        );
    }
}
