//! `GET /api/bots/data` while the Management API answers, and after it has gone: the roster stays,
//! and says that it is old. With the roster itself gone, an error.

use std::sync::Arc;
use std::time::Duration;

use actix::AsyncContext;
use actix_web::{http::StatusCode, test, web, App, HttpResponse, HttpServer};
use serde_json::{json, Value};
use visionclaw_server::actors::agent_beam_actor::AgentBeamActor;
use visionclaw_server::actors::graph_service_supervisor::SetAgentBeamAddr;
use visionclaw_server::actors::messages::TaskStatusChanged;
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::bots_handler::get_bots_data;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};

async fn tasks() -> HttpResponse {
    HttpResponse::Ok().json(json!({ "count": 1, "activeTasks": [{
        "taskId": "task-0001", "agent": "coder", "task": "t", "provider": "p",
        "status": "running", "startTime": 1_796_083_200_000u64, "duration": 0,
    }]}))
}

#[actix_web::test]
async fn a_roster_whose_source_has_gone_says_when_it_last_answered() {
    let api = HttpServer::new(|| App::new().route("/v1/tasks", web::get().to(tasks)))
        .workers(1)
        .bind(("127.0.0.1", 0))
        .unwrap();
    let port = api.addrs()[0].port();
    let api = api.run();
    let handle = api.handle();
    actix_web::rt::spawn(api);

    let data = tempfile::tempdir().unwrap();
    let vault = data.path().join("vault");
    std::fs::create_dir_all(vault.join("knowledge/pages")).unwrap();
    for var in [
        "ORCHESTRATOR_WS_URL",
        "VAULT_BASE_PATHS",
        "MCP_HOST",
        "CLAUDE_FLOW_HOST",
    ] {
        std::env::remove_var(var);
    }
    visionclaw_gpu::test_device::hide_unless_asked_for("agent_source_silent_route");
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    std::env::set_var("CORPUS_SOURCE", "local");
    std::env::set_var("VAULT_ROOT", &vault);
    std::env::set_var("MANAGEMENT_API_HOST", "127.0.0.1");
    std::env::set_var("MANAGEMENT_API_PORT", port.to_string());
    std::env::set_var("MANAGEMENT_API_KEY", uuid::Uuid::new_v4().to_string());
    let shared = Arc::new(tokio::sync::RwLock::new(AppFullSettings::default()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared).await;
    let github = Arc::new(github.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let settings = AppFullSettings::default();
    let state = AppState::new(
        settings,
        github,
        content,
        None,
        None,
        None,
        "session".into(),
    )
    .await
    .expect("application state");
    let monitor = state.agent_monitor_addr.clone();
    let supervisor = state.graph_service_addr.clone();
    let app = App::new()
        .app_data(web::Data::new(state))
        .route("/bots/data", web::get().to(get_bots_data));
    let app = test::init_service(app).await;

    macro_rules! roster_when {
        ($wanted:expr) => {{
            let wanted: fn(&Value) -> bool = $wanted;
            let ask = async {
                loop {
                    let request = test::TestRequest::get().uri("/bots/data").to_request();
                    let body: Value = test::call_and_read_body_json(&app, request).await;
                    let told = body.get("data").unwrap_or(&body).clone();
                    if wanted(&told) {
                        return told;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            };
            let told = tokio::time::timeout(Duration::from_secs(30), ask).await;
            told.expect("the roster comes to say so")
        }};
    }

    let told = roster_when!(|told| told["nodes"].as_array().is_some_and(|n| n.len() == 1));
    assert_eq!(told.get("sourceSilent"), Some(&Value::Null));

    handle.stop(false).await;
    // Ask again at once, not after the pause between two polls. It takes two failures.
    for _ in 0..2 {
        monitor.do_send(TaskStatusChanged {
            agent_type: "coder".into(),
            running_task_count: 1,
        });
    }
    let told = roster_when!(|told| !told["sourceSilent"].is_null());
    assert_eq!(told["sourceSilent"]["everySource"], true);
    assert!(told["sourceSilent"]["lastAnswer"].is_string(), "{told}");
    assert_eq!(
        told["nodes"].as_array().unwrap().len(),
        1,
        "the last agents stay"
    );

    // The producer that holds the roster is gone: that is an error, not a roster without agents.
    let gone = actix::Context::<AgentBeamActor>::new().address();
    supervisor
        .send(SetAgentBeamAddr { addr: gone })
        .await
        .unwrap();
    let request = test::TestRequest::get().uri("/bots/data").to_request();
    let reply = test::call_service(&app, request).await;
    assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body: Value = test::read_body_json(reply).await;
    assert_eq!(body["success"], false);
    assert!(
        body.get("nodes").is_none() && body["data"].is_null(),
        "{body}"
    );
}
