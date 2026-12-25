//! The routes that answer about the past do not tell of a class whose page is not public any more.

use std::sync::Arc;

use actix_web::{body::to_bytes, web, HttpResponse};
use serde_json::Value;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::ports::ontology_repository::OntologyRepository;
use visionclaw_server::actors::messages::ReloadGraphFromDatabase;
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::ontology::{get_provenance, state_at};
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_history::{verify_and_record, CorpusAgent};
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::history_givers::Givers;
use visionclaw_server::settings::auth_extractor::AuthenticatedUser;

const STAYS: &str = "urn:t:Stays";
const GONE: &str = "urn:t:Gone";

async fn text(reply: Result<HttpResponse, actix_web::Error>) -> Value {
    let reply = reply.expect("a reply");
    assert!(reply.status().is_success(), "{}", reply.status());
    let bytes = to_bytes(reply.into_body()).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[actix_web::test]
async fn it_is_not_in_state_at_and_has_no_provenance() {
    visionclaw_gpu::test_device::hide_unless_asked_for("the_past_of_a_withdrawn_page");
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
    let givers = Givers::load(&state.sqlite_settings_repository).await;
    let givers = Arc::new(givers.unwrap());
    let sync = |iris: &'static [&'static str], day: u32| {
        let (ontology, givers) = (ontology.clone(), givers.clone());
        async move {
            let mut graph = GraphData::new();
            for (i, iri) in iris.iter().enumerate() {
                let mut node = Node::new_with_id(iri.to_string(), Some(i as u32 + 1));
                node.owl_class_iri = Some(iri.to_string());
                node.metadata.insert("public".into(), "true".into());
                node.metadata.insert("ontology_type".into(), "Class".into());
                node.metadata.insert("file_token".into(), iri.to_string());
                graph.nodes.push(node);
            }
            ontology.rebuild_from_corpus(&graph).await.unwrap();
            let now = givers.of_public_classes(&graph);
            let files = [STAYS, GONE].map(|token| givers.of_token(token)).into();
            let settled = ontology.settle_class_givers(&now, files, &graph).await;
            assert!(settled.unwrap().is_empty());
            let agent = CorpusAgent::Ready(format!("did:nostr:{}", "b".repeat(64)));
            let at = format!("2026-12-{day:02}T00:00:00Z").parse().unwrap();
            let report = verify_and_record(ontology.store(), &graph, &agent, at);
            assert!(report.recorded, "{report:?}");
            graph
        }
    };
    let load = |pages: GraphData| {
        let state = state.clone();
        async move {
            state.graph_adapter.save_graph(&pages).await.unwrap();
            let loaded = state.graph_service_addr.send(ReloadGraphFromDatabase);
            loaded.await.unwrap().unwrap();
        }
    };
    let caller = || AuthenticatedUser {
        pubkey: "c".repeat(64),
        is_power_user: false,
    };
    let past = |view: &str| {
        let query = format!("t=2026-12-02T00:00:00Z{view}");
        let params = web::Query::from_query(&query).unwrap();
        state_at(caller(), state.clone(), params)
    };
    let provenance = |iri: &str| {
        let params = web::Query::from_query(&format!("entity={iri}")).unwrap();
        get_provenance(caller(), state.clone(), params)
    };

    let pages = sync(&[STAYS, GONE], 1).await;
    // No page is loaded yet, so nobody can say what this caller may not see.
    for refused in [past("").await, provenance(GONE).await] {
        let refused = refused.expect_err("an answer without the pages");
        assert_eq!(refused.as_response_error().status_code(), 503);
    }
    load(pages).await;
    // Both are on record, and both pages are there.
    let before = text(past("").await).await.to_string();
    assert!(before.contains(STAYS) && before.contains(GONE), "{before}");
    assert_ne!(text(provenance(GONE).await).await["data"]["count"], 0);

    let pages = sync(&[STAYS], 3).await;
    load(pages).await;
    for view in ["", "&view=subjects"] {
        let after = text(past(view).await).await.to_string();
        assert!(after.contains(STAYS), "{after}");
        assert!(!after.contains(GONE), "{after}");
    }
    assert_eq!(text(provenance(GONE).await).await["data"]["count"], 0);
    assert_ne!(text(provenance(STAYS).await).await["data"]["count"], 0);
}
