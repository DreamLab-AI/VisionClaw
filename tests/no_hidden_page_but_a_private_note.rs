//! Every page of the graph is public, and there is a note that was not published. No figure is held
//! back from anybody, so a route that only asks whether a page is hidden could take the graph as it
//! is; the links to the note must be gone from every text all the same (ADR-060). Its own binary:
//! the names of unpublished pages are one record per process.

use std::sync::Arc;
use std::time::Duration;

use actix_web::{test, web, App, HttpServer};
use futures_util::{SinkExt, StreamExt};
use nostr_sdk::prelude::Keys;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::withheld_names::{set_withheld_names, WithheldNames, WithheldPage};
use visionclaw_server::actors::messages::ReloadGraphFromDatabase;
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::{analytics, graph};
use visionclaw_server::handlers::schema_handler::configure_schema_routes;
use visionclaw_server::handlers::socket_flow_handler::socket_flow_handler;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::node_analytics;
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::schema_service::SchemaService;
use visionclaw_server::utils::nip98::{generate_nip98_token, Nip98Config};

const NOTE: &str = "Unpublished note";
/// Stays in the text of every page, so an answer that has it gives out that text.
const KEPT: &str = "Robots";
const PAGES: u32 = 12;

/// In any case, as the terms of a community are in lower case.
fn names_the_note(said: &str) -> bool {
    said.to_lowercase().contains("unpublished")
}

fn token(keys: &Keys, method: &str, url: String) -> String {
    let (method, body) = (method.into(), None);
    let token = generate_nip98_token(keys, &Nip98Config { url, method, body }).unwrap();
    format!("Nostr {token}")
}

/// All text `/wss` sends until the initial graph and the graph of a changed filter have come.
async fn told_by_the_socket(port: u16, who: &Keys) -> String {
    let at = format!("127.0.0.1:{port}");
    let mut request = format!("ws://{at}/wss").into_client_request().unwrap();
    for (name, value) in [
        ("Origin", format!("http://{at}")),
        (
            "Authorization",
            token(who, "GET", format!("http://{at}/wss")),
        ),
    ] {
        request.headers_mut().insert(name, value.parse().unwrap());
    }
    let opened = tokio_tungstenite::connect_async(request).await;
    let mut socket = opened.expect("the socket opens").0;
    let mut told = String::new();
    let listen = async {
        let mut graphs = 0;
        while graphs < 2 {
            let frame = socket.next().await.expect("the socket stays open").unwrap();
            let Message::Text(text) = frame else { continue };
            told.push_str(&text);
            if !text.contains(KEPT) {
                continue;
            }
            graphs += 1;
            if graphs == 1 {
                let filter = json!({ "type": "filter_update", "enabled": true, "max_nodes": 5 });
                let filter = Message::Text(filter.to_string());
                socket.send(filter).await.unwrap();
            }
        }
    };
    let listened = tokio::time::timeout(Duration::from_secs(60), listen).await;
    listened.expect("two graphs with the text of the pages");
    told
}

#[actix_web::test]
async fn text_loses_the_links_to_a_private_note_where_no_page_is_hidden() {
    visionclaw_gpu::test_device::hide_unless_asked_for("no_hidden_page_but_a_private_note");
    let data = tempfile::tempdir().unwrap();
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    for unset in [
        "VISIONCLAW_DEV_MODE",
        "PUBKEY_VISIBILITY_FILTER",
        "ORCHESTRATOR_WS_URL",
    ] {
        std::env::remove_var(unset);
    }
    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared).await;
    let github = Arc::new(github.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let mut state = AppState::new(settings, github, content, None, None, None, "s".into())
        .await
        .expect("application state");
    state.set_nostr_service(NostrService::new());

    let pages = (1..=PAGES)
        .map(|id| {
            let mut page = Node::new_with_id(format!("n{id}"), None);
            page.id = id;
            for (key, value) in [
                ("public", "true"),
                ("type", "ontology_node"),
                ("domain", "robotics"),
            ] {
                page.metadata.insert(key.into(), value.into());
            }
            let text = format!("{KEPT}, see [[n1]] and [[{NOTE}]].");
            page.metadata.insert("definition".into(), text);
            // Titled with a link too, and the slug is made of the title as it was written.
            page.label = format!("{id} [[{NOTE}]]");
            let slug = vault_core::slug::slugify(&page.label);
            page.metadata.insert("slug".into(), slug);
            page
        })
        .collect();
    state.graph_adapter.batch_add_nodes(pages).await.unwrap();
    let edges = (2..=PAGES)
        .map(|id| Edge {
            edge_type: Some("explicit_link".into()),
            ..Edge::new(1, id, 1.0)
        })
        .collect();
    state.graph_adapter.batch_add_edges(edges).await.unwrap();
    let names = Arc::new(WithheldNames::complete([&WithheldPage {
        path: format!("working/{NOTE}.md"),
        ..WithheldPage::default()
    }]));
    set_withheld_names(names.clone(), names);
    let supervisor = state.graph_service_addr.clone();
    let reloaded = supervisor.send(ReloadGraphFromDatabase).await;
    reloaded.unwrap().unwrap();

    // One community, so that its terms are taken from the text.
    let numbering = state.node_analytics.read().unwrap().numbering();
    node_analytics::publish(&state.node_analytics, numbering, |of| {
        for id in 0..=PAGES {
            of.entry(id).or_default().community_id = 1;
        }
    })
    .unwrap();

    let state = web::Data::new(state);
    let schema = web::Data::new(Arc::new(SchemaService::new()));
    let app = move || {
        App::new()
            .app_data(state.clone())
            .app_data(web::Data::new(NostrService::new()))
            .app_data(web::Data::new(state.graph_service_addr.clone()))
            .app_data(schema.clone())
            .route("/wss", web::get().to(socket_flow_handler))
            .service(
                web::scope("/api")
                    .configure(graph::config)
                    .configure(analytics::config)
                    .configure(configure_schema_routes),
            )
    };
    let server = HttpServer::new(app.clone()).workers(1);
    let server = server.bind(("127.0.0.1", 0)).unwrap();
    let port = server.addrs()[0].port();
    actix_web::rt::spawn(server.run());
    let app = test::init_service(app()).await;

    let someone = Keys::generate();
    let pattern = json!({ "triples": [
        { "src": 1, "edgeType": "*", "tgt": "x" }] });
    let expand = json!({ "edgeType": "explicit_link", "direction": "outgoing" });
    // Path, body of a POST, and whether the answer gives out the text of pages as it is.
    let routes: [(&str, Option<Value>, bool); 10] = [
        ("/api/graph/data", None, true),
        ("/api/graph/data/paginated", None, true),
        ("/api/graph/positions", None, false),
        ("/api/graph/fold?level=1", None, false),
        ("/api/graph/node/1/relations", None, false),
        ("/api/graph/node/1/expand", Some(expand), false),
        ("/api/graph/query/pattern", Some(pattern), false),
        ("/api/analytics/communities/labels", None, false),
        ("/api/schema", None, true),
        ("/api/schema/llm-context", None, true),
    ];
    for (path, body, text) in routes {
        for who in [None, Some(&someone)] {
            // The schema is for those who are signed in.
            if who.is_none() && path.starts_with("/api/schema") {
                continue;
            }
            let method = if body.is_some() { "POST" } else { "GET" };
            let mut request = match &body {
                Some(body) => test::TestRequest::post().set_json(body),
                None => test::TestRequest::get(),
            }
            .uri(path)
            .insert_header(("Host", "localhost"));
            if let Some(keys) = who {
                let token = token(keys, method, format!("http://localhost{path}"));
                request = request.insert_header(("Authorization", token));
            }
            let reply = test::call_service(&app, request.to_request()).await;
            let status = reply.status();
            let said = test::read_body(reply).await;
            let said = String::from_utf8_lossy(&said);
            assert!(status.is_success(), "{path}: {status} {said}");
            assert!(!names_the_note(&said), "{path} names the note: {said}");
            if path.ends_with("/labels") {
                // Three terms are given, and the text without the note has only two.
                assert!(said.contains(r#""terms":["robots","see"]"#), "{said}");
            }
            assert_eq!(
                said.contains(&format!("{KEPT}, see")),
                text,
                "{path}: {said}"
            );
        }
    }
    let said = told_by_the_socket(port, &someone).await;
    assert!(!names_the_note(&said), "the socket names the note: {said}");
}
