//! What the engine and its analysers say of the whole graph, asked for over the routes by somebody
//! signed out, somebody signed in from whom a page is hidden, and the owner of that page. The two
//! who are signed in ask over the analytics socket as well.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use actix_web::{test, web, App, HttpServer};
use futures_util::{SinkExt, StreamExt};
use nostr_sdk::prelude::Keys;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::ports::ontology_repository::{OntologyRepository, OwlClass};
use visionclaw_domain::utils::withheld_names::{set_withheld_names, WithheldNames, WithheldPage};
use visionclaw_server::actors::messages::{
    GetPhysicsStats, LoadOntologyAxioms, ReloadGraphFromDatabase, ValidateOntology, ValidationMode,
};
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::api_handler::analytics::{
    self, ClusteringTask, CLUSTERING_TASKS, FEATURE_FLAGS,
};
use visionclaw_server::handlers::api_handler::{ontology, ontology_physics};
use visionclaw_server::handlers::consolidated_health_handler;
use visionclaw_server::handlers::ontology_agent_handler::configure_ontology_agent_routes;
use visionclaw_server::handlers::ontology_derived_handler;
use visionclaw_server::handlers::socket_flow_handler::socket_flow_handler;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::ontology_query_service::OntologyQueryService;
use visionclaw_server::services::owl_validator::{GraphEdge, PropertyGraph};
use visionclaw_server::services::schema_service::SchemaService;
use visionclaw_server::utils::nip98::{generate_nip98_token, Nip98Config};

/// Pages everybody sees, and those of the owner beside them. Without a card the engine reports no
/// node at all and with one every node, so its figure is never [`PUBLIC`]. The same holds for edges.
const PUBLIC: u32 = 2;
const PRIVATE: u32 = 3;
/// One edge between public pages, one that leads to a private page, one between private pages.
const EDGES: [(u32, u32); 3] = [(1, 2), (2, 3), (3, 4)];
const PUBLIC_EDGES: u32 = 1;
/// A page that was not published.
const NOTE: &str = "Unpublished note";
/// The IRI that a relation to it gets.
const NOTE_CLASS: &str = "urn:ngm:class:unpublished-note";
/// The ontology class of the private pages.
const PRIVATE_CLASS: &str = "urn:t:PrivateClass";
/// Clusters of a finished run over the whole graph.
const CLUSTERS: usize = 3;

fn token(keys: &Keys, url: String) -> String {
    token_for(keys, "GET", url)
}

fn token_for(keys: &Keys, method: &str, url: String) -> String {
    let method = method.into();
    let body = None;
    let token = generate_nip98_token(keys, &Nip98Config { url, method, body }).unwrap();
    format!("Nostr {token}")
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Open the socket at `path` as `who`, or be refused.
async fn try_dial(
    port: u16,
    path: &str,
    who: Option<&Keys>,
) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
    let at = format!("127.0.0.1:{port}");
    let mut request = format!("ws://{at}{path}").into_client_request().unwrap();
    let headers = request.headers_mut();
    headers.insert("Origin", format!("http://{at}").parse().unwrap());
    if let Some(who) = who {
        let token = token(who, format!("http://{at}{path}"));
        headers.insert("Authorization", token.parse().unwrap());
    }
    let (socket, _) = tokio_tungstenite::connect_async(request).await?;
    Ok(socket)
}

async fn dial(port: u16, path: &str, who: &Keys) -> Socket {
    let opened = try_dial(port, path, Some(who)).await;
    opened.expect("the socket opens")
}

/// The next message on `socket` that `wanted` says yes to.
async fn next(socket: &mut Socket, wanted: impl Fn(&Value) -> bool) -> Value {
    let listen = async {
        loop {
            let frame = socket.next().await.expect("the socket stays open").unwrap();
            let Message::Text(text) = frame else { continue };
            let message: Value = serde_json::from_str(&text).unwrap_or_default();
            if wanted(&message) {
                return message;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), listen)
        .await
        .expect("the message comes")
}

/// What `/wss` answers when asked for the validation of `ontology`.
async fn validation_told(socket: &mut Socket, ontology: &str) -> Value {
    let ask = json!({ "type": "ontology_validation", "ontologyId": ontology });
    socket.send(Message::Text(ask.to_string())).await.unwrap();
    next(socket, |m| {
        m["type"] == "ontology_validation_update" && m.get("jobId").is_none()
    })
    .await
}

/// The metrics and the clustering progress that the analytics socket on `port` sends `who`.
async fn told_by_the_socket(port: u16, who: &Keys) -> (Value, Value) {
    let mut socket = dial(port, "/api/analytics/ws", who).await;
    let ask = json!({ "messageType": "requestImmediateUpdate", "data": null,
                      "timestamp": 0, "clientId": null });
    socket.send(Message::Text(ask.to_string())).await.unwrap();
    let (mut metrics, mut progress) = (None, None);
    let listen = async {
        while metrics.is_none() || progress.is_none() {
            let frame = socket.next().await.expect("the socket stays open").unwrap();
            let Message::Text(text) = frame else { continue };
            let message: Value = serde_json::from_str(&text).unwrap();
            match message["messageType"].as_str() {
                Some("gpuMetricsUpdate") => metrics = Some(message["data"].clone()),
                Some("clusteringProgress") => progress = Some(message["data"].clone()),
                _ => {}
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), listen)
        .await
        .expect("both messages");
    (metrics.unwrap(), progress.unwrap())
}

/// Routes that ask who the caller is before anything else.
const SIGNED_IN_ONLY: [&str; 2] = ["/state-at", "/provenance"];

/// `reply` is the refusal of a route that has no page to judge by.
async fn refuses<B: actix_web::body::MessageBody>(
    path: &str,
    reply: actix_web::dev::ServiceResponse<B>,
) {
    let status = reply.status().as_u16();
    let retry = reply.headers().contains_key("Retry-After");
    let said = test::read_body(reply).await;
    let said = String::from_utf8_lossy(&said);
    assert_eq!((status, retry), (503, true), "{path}: {said}");
    assert!(said.contains("graph_loading"), "{path}: {said}");
    assert!(!said.contains("rivate"), "{path}: {said}");
}

#[actix_web::test]
async fn whole_graph_figures_go_only_to_those_who_see_the_whole_graph() {
    visionclaw_gpu::test_device::hide_unless_asked_for("whole_graph_figures_routes");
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
    let github = Arc::new(
        GitHubClient::new(GitHubConfig::disabled(), shared)
            .await
            .unwrap(),
    );
    let content = Arc::new(ContentAPI::new(github.clone()));
    let mut state = AppState::new(settings, github, content, None, None, None, "s".into())
        .await
        .expect("application state");
    // Read when the service starts.
    let power = Keys::generate();
    std::env::set_var("POWER_USER_PUBKEYS", power.public_key().to_hex());
    state.set_nostr_service(NostrService::new());

    let owner = Keys::generate();
    let pages = (0..PUBLIC + PRIVATE)
        .map(|id| {
            let mut page =
                visionclaw_domain::models::node::Node::new_with_id(format!("n{id}"), None);
            page.id = id + 1; // The store takes 0 for "no number yet".
            let public = id < PUBLIC;
            page.metadata.insert("public".into(), public.to_string());
            let text = format!("See [[n1]] and [[{NOTE}]].");
            page.metadata.insert("definition".into(), text);
            if !public {
                let owner = owner.public_key().to_hex();
                page.metadata.insert("owner_pubkey".into(), owner);
                page.owl_class_iri = Some(PRIVATE_CLASS.into());
            }
            page
        })
        .collect();
    state.graph_adapter.batch_add_nodes(pages).await.unwrap();
    let edges = EDGES.map(|(from, to)| Edge::new(from, to, 1.0)).to_vec();
    state.graph_adapter.batch_add_edges(edges).await.unwrap();
    // A note that nobody sees, not even who sees every page: the links to it go out of all text.
    let names = Arc::new(WithheldNames::complete([&WithheldPage {
        path: format!("working/{NOTE}.md"),
        ..WithheldPage::default()
    }]));
    set_withheld_names(names.clone(), names);
    let graph = state.graph_service_addr.clone();
    graph.send(ReloadGraphFromDatabase).await.unwrap().unwrap();

    let mut engine = None;
    for _ in 0..100 {
        engine = state.get_gpu_compute_addr().await;
        if engine.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let engine = engine.expect("the engine, with or without a card");

    let clusters = (0..CLUSTERS).map(|i| visionclaw_domain::analytics::Cluster {
        id: i.to_string(),
        label: String::new(),
        node_count: 1,
        coherence: 1.0,
        color: String::new(),
        keywords: Vec::new(),
        nodes: vec![i as u32],
        centroid: None,
    });
    let run = ClusteringTask {
        task_id: "run".into(),
        method: "kmeans".into(),
        status: "completed".into(),
        progress: 1.0,
        started_at: 0,
        numbering: 0,
        clusters: Some(clusters.collect()),
        error: None,
    };
    CLUSTERING_TASKS.lock().await.insert("run".into(), run);
    FEATURE_FLAGS.lock().await.ontology_validation = true;
    let validator = state.ontology_actor_addr.clone().expect("the validator");

    let class = OwlClass {
        iri: PRIVATE_CLASS.into(),
        label: Some("Privateclass".into()),
        preferred_term: Some("Privateclass".into()),
        ..OwlClass::default()
    };
    let store = state.ontology_repository.clone();
    let ontologies = store.clone();
    store.add_owl_class(&class).await.unwrap();
    let agents_reader = web::Data::new(Arc::new(OntologyQueryService::new(
        store,
        state.ontology_inference_engine.clone(),
        Arc::new(SchemaService::new()),
    )));
    let adapter = state.graph_adapter.clone();
    let state = web::Data::new(state);
    let app = move || {
        App::new()
            .app_data(state.clone())
            .app_data(web::Data::new(NostrService::new()))
            .app_data(web::Data::new(state.graph_service_addr.clone()))
            .app_data(agents_reader.clone())
            .route("/wss", web::get().to(socket_flow_handler))
            .service(
                web::scope("/api")
                    .configure(ontology_derived_handler::configure_routes)
                    .configure(ontology::config)
                    .configure(configure_ontology_agent_routes)
                    .configure(analytics::config)
                    .configure(ontology_physics::configure_routes)
                    .configure(consolidated_health_handler::configure_routes),
            )
    };
    let server = HttpServer::new(app.clone())
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let port = server.addrs()[0].port();
    actix_web::rt::spawn(server.run());
    let app = test::init_service(app()).await;
    let answer = async |path: &str, who: Option<&Keys>| {
        let mut request = test::TestRequest::get()
            .uri(path)
            .insert_header(("Host", "localhost"));
        if let Some(keys) = who {
            let token = token(keys, format!("http://localhost{path}"));
            request = request.insert_header(("Authorization", token));
        }
        test::call_service(&app, request.to_request()).await
    };
    let ask = async |path: &str, who: Option<&Keys>| -> Value {
        let reply = answer(path, who).await;
        assert!(reply.status().is_success(), "{path}: {}", reply.status());
        let body: Value = test::read_body_json(reply).await;
        body.get("data").cloned().unwrap_or(body)
    };

    let stranger = Keys::generate();

    // A finished validation. Everybody connected hears that it is done.
    let mut listening = Vec::new();
    for who in [&stranger, &owner] {
        listening.push(dial(port, "/wss", who).await);
    }
    let source = "Ontology(<urn:t:o>\nDeclaration(Class(<urn:t:Class>))\n)".to_string();
    let format = Some("functional".to_string());
    let load = validator.send(LoadOntologyAxioms { source, format }).await;
    let ontology = load.unwrap().expect("the ontology loads");
    let job = ValidateOntology {
        ontology_id: ontology.clone(),
        graph_data: PropertyGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            metadata: Default::default(),
        },
        mode: ValidationMode::Full,
        job_id: Some("job".into()),
    };
    validator.send(job).await.unwrap().expect("a job");
    for socket in &mut listening {
        let done = next(socket, |m| m["jobId"] == "job").await;
        assert_eq!(done["status"], "completed", "{done}");
        for count in ["violations", "inferredTriples", "constraints"] {
            assert_eq!(done.get(count), Some(&Value::Null), "{count}: {done}");
        }
    }
    for (name, who, sees) in [
        ("signed out", None, PUBLIC),
        ("a stranger", Some(&stranger), PUBLIC),
        ("the owner", Some(&owner), PUBLIC + PRIVATE),
    ] {
        let everything = sees == PUBLIC + PRIVATE;
        // Whoever sees everything is told what the engine says, whatever that is here.
        let by_engine = engine.send(GetPhysicsStats).await.unwrap().unwrap();
        assert_ne!(
            by_engine.nodes_count, PUBLIC,
            "the figures can be told apart"
        );
        // It counts an edge from both ends.
        let engine_edges = by_engine.num_edges / 2;
        assert_ne!(engine_edges, PUBLIC_EDGES);
        let (nodes, edges) = if everything {
            (by_engine.nodes_count, engine_edges)
        } else {
            (PUBLIC, PUBLIC_EDGES)
        };

        let stats = ask("/api/analytics/stats", who).await;
        for count in [
            &stats["physicsStats"]["nodes_count"],
            &stats["physicsStats"]["num_nodes"],
            &stats["systemMetrics"]["activeNodes"],
        ] {
            assert_eq!(*count, nodes, "{name}: {stats}");
        }
        for count in [
            &stats["physicsStats"]["edges_count"],
            &stats["physicsStats"]["num_edges"],
            &stats["systemMetrics"]["activeEdges"],
        ] {
            assert_eq!(*count, edges, "{name}: {stats}");
        }

        let system = &stats["systemMetrics"];
        for unmeasured in [
            "fps",
            "gpuUtilization",
            "networkLatencyMs",
            "totalNetworkCost",
        ] {
            let told = system.get(unmeasured);
            assert_eq!(told, Some(&Value::Null), "{name}, {unmeasured}: {stats}");
        }

        let engine = ask("/api/analytics/gpu-metrics", who).await;
        for unmeasured in ["gpu_utilization", "memory_usage_mb", "temperature_c"] {
            let told = engine["metrics"].get(unmeasured);
            assert_eq!(told, Some(&Value::Null), "{name}, {unmeasured}: {engine}");
        }

        let status = ask("/api/analytics/gpu-status", who).await;
        let told = status["performance"].get("temperature");
        assert_eq!(told, Some(&Value::Null), "{name}: {status}");
        assert_eq!(
            status["compute"]["nodes_processed"], nodes,
            "{name}: {status}"
        );
        assert_eq!(
            status["compute"]["edges_processed"], edges,
            "{name}: {status}"
        );

        let components = ask("/api/analytics/pathfinding/stats/components", who).await;
        assert_eq!(components["total_computations"], 0, "{name}: {components}");
        for key in ["avg_num_components", "last_num_components"] {
            assert_eq!(
                components.get(key).is_some(),
                everything,
                "{name}: {components}"
            );
        }

        let health = ask("/api/health/physics", who).await;
        let line = health["details"].as_str().expect("the diagnostics");
        assert!(
            line.contains(&format!("Graph: {sees} nodes")),
            "{name}: {line}"
        );
        assert!(line.contains("GPU compute: available"), "{name}: {line}");
        assert!(!line.contains("num_nodes"), "{name}: {line}");

        // Totals over the whole ontology store: a number, also when it is 0, or nothing at all.
        let constraints = ask("/api/ontology-physics/constraints", who).await;
        for total in [
            "activeConstraints",
            "totalConstraints",
            "userConstraintsOnDevice",
            "axiomsProcessed",
        ] {
            assert!(constraints.get(total).is_some(), "{name}: {constraints}");
            assert_eq!(
                constraints[total].is_u64(),
                everything,
                "{name}, {total}: {constraints}"
            );
        }
        for path in [
            "/api/ontology/report?jobId=job",
            "/api/ontology/reports/job",
        ] {
            let report = ask(path, who).await;
            assert_eq!(report["id"], "job", "{name}: {report}");
            for total in ["total_triples", "statistics", "constraint_summary"] {
                assert!(report.get(total).is_some(), "{name}, {total}: {report}");
                assert_eq!(
                    !report[total].is_null(),
                    everything,
                    "{name}, {path}, {total}: {report}"
                );
            }
        }
        let inferences = ask("/api/ontology/inferences?ontology_id=job", who).await;
        assert_eq!(inferences["report_id"], "job", "{name}: {inferences}");
        let depth = inferences.get("inference_depth");
        assert_eq!(depth, Some(&Value::Null), "{name}: {inferences}");
        let trust = ask("/api/ontology-physics/trust-status", who).await;
        assert!(trust["shacl"]["shapesLoaded"].is_u64(), "{name}: {trust}");
        assert_eq!(
            trust["provenance"]["triplesStored"].is_u64(),
            everything,
            "{name}: {trust}"
        );

        if let Some(keys) = who {
            let (metrics, progress) = told_by_the_socket(port, keys).await;
            assert_eq!(metrics["computeEdges"], edges, "{name}: {metrics}");
            assert_eq!(metrics["computeNodes"], nodes, "{name}: {metrics}");
            for unmeasured in [
                "gpuUtilization",
                "memoryUsagePercent",
                "temperature",
                "powerDraw",
            ] {
                let told = metrics.get(unmeasured);
                assert_eq!(told, Some(&Value::Null), "{name}, {unmeasured}: {metrics}");
            }
            let found = if everything {
                json!(CLUSTERS)
            } else {
                Value::Null
            };
            assert_eq!(progress["clustersFound"], found, "{name}: {progress}");
            assert_eq!(progress["taskId"], "run", "{name}: {progress}");

            let socket = &mut listening[usize::from(everything)];
            let told = validation_told(socket, &ontology).await;
            assert_eq!(told["status"], "completed", "{name}: {told}");
            assert_eq!(told["constraints"].is_u64(), everything, "{name}: {told}");
        }
    }

    // The class of the private pages is for their owner, until the pages are gone.
    let post = async |path: &str, who: &Keys, body: Value| {
        let token = token_for(who, "POST", format!("http://localhost{path}"));
        let request = test::TestRequest::post()
            .uri(path)
            .insert_header(("Host", "localhost"))
            .insert_header(("Authorization", token))
            .set_json(body);
        test::call_service(&app, request.to_request()).await
    };
    let discover = async |who: Option<&Keys>| {
        let path = "/api/ontology-agent/discover";
        let mut request = test::TestRequest::post()
            .uri(path)
            .insert_header(("Host", "localhost"))
            .set_json(json!({ "query": "Privateclass", "limit": 5 }));
        if let Some(keys) = who {
            let token = token_for(keys, "POST", format!("http://localhost{path}"));
            request = request.insert_header(("Authorization", token));
        }
        let reply = test::call_service(&app, request.to_request()).await;
        let status = reply.status().as_u16();
        let body = test::read_body(reply).await;
        (status, String::from_utf8_lossy(&body).into_owned())
    };
    for (who, sees) in [
        (None, false),
        (Some(&stranger), false),
        (Some(&owner), true),
    ] {
        let classes = ask("/api/ontology/classes", who).await;
        assert_eq!(classes.to_string().contains(PRIVATE_CLASS), sees);
        let (status, found) = discover(who).await;
        assert_eq!(
            (status, found.contains(PRIVATE_CLASS)),
            (200, sees),
            "{found}"
        );
    }

    // A public class names the note, so the store has an IRI made of the note's name. A report that
    // names it is told without that, to everybody: the note is nobody's to see. The class of the
    // private pages is told to their owner alone.
    let named = OwlClass {
        iri: "urn:t:Class".into(),
        parent_classes: vec![NOTE_CLASS.into()],
        ..OwlClass::default()
    };
    ontologies.add_owl_class(&named).await.unwrap();
    let employs = |target: &str| GraphEdge {
        id: format!("employs {target}"),
        source: "urn:t:Class".into(),
        target: target.into(),
        relationship_type: "http://example.org/employs".into(),
        properties: Default::default(),
    };
    let job = ValidateOntology {
        ontology_id: ontology.clone(),
        graph_data: PropertyGraph {
            nodes: Vec::new(),
            edges: [NOTE_CLASS, "urn:t:Other", PRIVATE_CLASS]
                .map(employs)
                .into(),
            metadata: Default::default(),
        },
        mode: ValidationMode::Full,
        job_id: Some("naming".into()),
    };
    validator.send(job).await.unwrap().expect("a job");
    for socket in &mut listening {
        next(socket, |m| m["jobId"] == "naming").await;
    }
    for path in [
        "/api/ontology/report?jobId=naming",
        "/api/ontology/reports/naming",
    ] {
        for (who, sees) in [
            (None, false),
            (Some(&stranger), false),
            (Some(&owner), true),
        ] {
            let report = ask(path, who).await;
            let inferred = report["inferred_triples"].as_array().unwrap();
            let about: BTreeSet<_> = inferred
                .iter()
                .filter_map(|t| t["subject"].as_str())
                .collect();
            let mut expected = BTreeSet::from(["urn:t:Other"]);
            expected.extend(sees.then_some(PRIVATE_CLASS));
            assert_eq!(
                (inferred.len(), about),
                (expected.len(), expected),
                "{path}"
            );
            // Nor the totals, which count it.
            assert!(report["statistics"].is_null(), "{path}: {report}");
            let report = report.to_string();
            assert!(!report.contains(NOTE_CLASS), "{path}: {report}");
            assert_eq!(report.contains(PRIVATE_CLASS), sees, "{path}: {report}");
        }
    }
    // The stranger and the owner. A visitor cannot ask: the socket does not open for them.
    for (socket, inferred) in listening.iter_mut().zip([1, 2]) {
        let told = validation_told(socket, "naming").await;
        assert_eq!(told["inferredTriples"], inferred, "{told}");
    }
    match try_dial(port, "/wss", None).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(refused)) => {
            assert_eq!(refused.status().as_u16(), 401)
        }
        other => panic!("a visitor's socket: {:?}", other.map(|_| "open")),
    }

    // Without a page nothing is hidden from anybody, as before the graph is loaded. Then nobody is
    // told anything.
    let pages = (1..=PUBLIC + PRIVATE).collect();
    adapter.batch_remove_nodes(pages).await.unwrap();
    graph.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
    // Every route that hides classes from its caller. One that is missing here can fail open unseen.
    for path in [
        "/graph",
        "/inferred",
        "/classes",
        "/classes/urn:t:PrivateClass",
        "/classes/urn:t:PrivateClass/axioms",
        "/properties",
        "/properties/urn:t:PrivateClass",
        "/inference",
        "/validate",
        "/metrics",
        "/inferences",
        "/hierarchy",
        "/report?jobId=job",
        "/reports/job",
        "/state-at?t=2026-12-25T00:00:00Z",
        "/provenance?entity=urn:t:PrivateClass",
    ] {
        let path = format!("/api/ontology{path}");
        for who in [None, Some(&stranger), Some(&owner)] {
            if who.is_none() && SIGNED_IN_ONLY.iter().any(|only| path.contains(only)) {
                continue;
            }
            refuses(&path, answer(&path, who).await).await;
        }
    }
    let path = "/api/ontology/derived/summary";
    refuses(path, answer(path, Some(&power)).await).await;
    let select = json!({ "query": "SELECT ?s WHERE { ?s ?p ?o } LIMIT 1" });
    for (path, body) in [
        ("/api/ontology/query", select.clone()),
        ("/api/ontology/sparql", select),
        (
            "/api/ontology-agent/discover",
            json!({ "query": "Privateclass" }),
        ),
        ("/api/ontology-agent/read", json!({ "iri": PRIVATE_CLASS })),
        (
            "/api/ontology-agent/query",
            json!({ "cypher": "MATCH (n) RETURN n" }),
        ),
        (
            "/api/ontology-agent/traverse",
            json!({ "startIri": PRIVATE_CLASS }),
        ),
        ("/api/ontology-agent/validate", json!({ "axioms": [] })),
        (
            "/api/ontology-agent/check",
            json!({ "subject": PRIVATE_CLASS, "class": PRIVATE_CLASS }),
        ),
    ] {
        refuses(path, post(path, &power, body).await).await;
    }
    let told = validation_told(&mut listening[0], &ontology).await;
    assert_eq!(told["status"], "error", "{told}");
    assert!(told.get("constraints").is_none(), "{told}");
}
