//! A task is asked for once: a Management API that is slow, fails or hangs up may have started an
//! agent already. And a stop that could mean two tasks stops none. The stand-in is a real HTTP
//! server that counts what it is asked for.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use actix::Actor;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use visionclaw_server::actors::{
    CreateTask, CreateTaskError, InterruptAgentTask, InterruptError, TaskOrchestratorActor,
};
use visionclaw_server::handlers::bots_handler::{
    hand_to_settings_assistant, place_order, stop_by_id, SettingsCommandRequest,
};
use visionclaw_server::services::management_api_client::{ManagementApiClient, TaskResponse};
use visionclaw_server::settings::auth_extractor::AuthenticatedUser;

#[derive(Clone, Copy, Debug)]
enum Creation {
    Accepted,
    /// Each with an id of its own, after a while.
    Each,
    /// The status line of a refusal or a failure.
    Fails(&'static str),
    HangsUp,
    /// Longer than the client waits.
    Slow,
}

#[derive(Default)]
struct Seen {
    creations: AtomicUsize,
    stops: Mutex<Vec<String>>,
}

/// Serve `creation` for each `POST /v1/tasks`, `tasks` for the list, and [`stop_answer`].
fn serve(listener: TcpListener, creation: Creation, tasks: Value) -> Arc<Seen> {
    let seen = Arc::new(Seen::default());
    let shared = seen.clone();
    actix_rt::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (seen, tasks) = (shared.clone(), tasks.clone());
            actix_rt::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                // The bodies here are small JSON objects, and end with their brace.
                loop {
                    let read = stream.read(&mut buffer).await.unwrap_or(0);
                    request.extend_from_slice(&buffer[..read]);
                    let has_body = request.starts_with(b"POST");
                    let whole = match has_body {
                        true => request.ends_with(b"}"),
                        false => request.ends_with(b"\r\n\r\n"),
                    };
                    if read == 0 || whole {
                        break;
                    }
                }
                let request = String::from_utf8_lossy(&request).to_string();
                let mut words = request.split_whitespace();
                let (method, path) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
                let (status, body) = match method {
                    "POST" => {
                        let before = seen.creations.fetch_add(1, Ordering::SeqCst);
                        match creation {
                            Creation::Accepted => {
                                let id =
                                    json!({ "taskId": "t-1", "status": "accepted", "message": "" });
                                ("202 Accepted", id)
                            }
                            Creation::Each => {
                                tokio::time::sleep(Duration::from_millis(300)).await;
                                let id = format!("t-{}", before + 1);
                                let id =
                                    json!({ "taskId": id, "status": "accepted", "message": "" });
                                ("202 Accepted", id)
                            }
                            Creation::Fails(status) => (status, json!({ "error": "no" })),
                            Creation::HangsUp => return,
                            Creation::Slow => {
                                tokio::time::sleep(Duration::from_secs(60)).await;
                                return;
                            }
                        }
                    }
                    "DELETE" => {
                        seen.stops.lock().unwrap().push(path.to_string());
                        stop_answer(path.trim_start_matches("/v1/tasks/"))
                    }
                    _ => {
                        let count = tasks.as_array().map_or(0, Vec::len);
                        ("200 OK", json!({ "activeTasks": tasks, "count": count }))
                    }
                };
                let body = body.to_string();
                let length = body.len();
                let head = "Content-Type: application/json\r\nConnection: close";
                let answer = format!(
                    "HTTP/1.1 {status}\r\n{head}\r\nContent-Length: {length}\r\n\r\n{body}"
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    seen
}

/// What the Management API answers to a stop (`routes/tasks.js`, `server.js`), by the task's id.
fn stop_answer(id: &str) -> (&'static str, Value) {
    let conflict = |message: String| json!({ "error": "Conflict", "message": message });
    let at = |status: &str| {
        let mut body = conflict(format!("Task {id} cannot be stopped"));
        body["currentStatus"] = json!(status);
        ("409 Conflict", body)
    };
    let not_found = |message: String| {
        let body = json!({ "error": "Not Found", "message": message });
        ("404 Not Found", body)
    };
    match id {
        "stopped" | "completed" | "failed" | "running" => at(id),
        "no-status" => (
            "409 Conflict",
            conflict(format!("Task {id} cannot be stopped")),
        ),
        "forgotten" => not_found(format!("Task {id} not found")),
        "wrong-path" => not_found(format!("Route DELETE:/v1/tasks/{id} not found")),
        "another" => not_found("Task t-1 not found".into()),
        "broken" => (
            "500 Internal Server Error",
            json!({ "error": "Internal Server Error", "statusCode": 500 }),
        ),
        _ => (
            "200 OK",
            json!({ "taskId": id, "status": "stopped", "message": "Task stop signal sent successfully" }),
        ),
    }
}

fn orchestrator(port: u16) -> actix::Addr<TaskOrchestratorActor> {
    let key = uuid::Uuid::new_v4().to_string();
    TaskOrchestratorActor::new(ManagementApiClient::new("127.0.0.1".into(), port, key)).start()
}

fn a_task() -> CreateTask {
    CreateTask {
        agent: "researcher".into(),
        task: "sort the notes".into(),
        provider: "p".into(),
        claude_flow_agent_id: None,
    }
}

#[actix_rt::test]
async fn a_creation_that_may_have_arrived_is_not_sent_again() {
    let cases = [
        (Creation::Fails("500 Internal Server Error"), false),
        (Creation::Fails("503 Service Unavailable"), false),
        (Creation::Fails("504 Gateway Timeout"), false),
        (Creation::HangsUp, false),
        (Creation::Slow, false),
        // Refused, so there is none, and asking again changes nothing.
        (Creation::Fails("403 Forbidden"), true),
    ];
    let runs = cases.map(|(creation, certain)| async move {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = serve(listener, creation, json!([]));
        let answer = orchestrator(port).send(a_task()).await.unwrap();
        // The pause before a second attempt was 2 s.
        tokio::time::sleep(Duration::from_secs(3)).await;
        let count = seen.creations.load(Ordering::SeqCst);
        assert_eq!(count, 1, "{creation:?} was asked {count} times");
        match answer {
            Err(CreateTaskError::NotStarted(_)) => assert!(certain, "{creation:?}"),
            Err(CreateTaskError::Unknown(_)) => assert!(!certain, "{creation:?}"),
            Ok(_) => panic!("{creation:?} started a task"),
        }
    });
    futures::future::join_all(runs).await;
}

#[actix_rt::test]
async fn a_creation_is_tried_again_where_nobody_listened() {
    // A port that nobody has: taken once and given back.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let asked = orchestrator(address.port()).send(a_task());
    let served = async {
        tokio::time::sleep(Duration::from_millis(800)).await;
        let listener = TcpListener::bind(address).await.unwrap();
        serve(listener, Creation::Accepted, json!([]))
    };
    let (answer, seen) = futures::future::join(asked, served).await;
    assert_eq!(answer.unwrap().unwrap().task_id, "t-1");
    assert_eq!(seen.creations.load(Ordering::SeqCst), 1);
}

#[actix_rt::test]
async fn nobody_there_is_a_certain_no() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let answer = orchestrator(port).send(a_task()).await.unwrap();
    assert!(
        matches!(answer, Err(CreateTaskError::NotStarted(_))),
        "{answer:?}"
    );
}

#[actix_rt::test]
async fn an_agent_id_that_two_tasks_share_stops_neither() {
    let task = |id: &str, agent: &str| {
        json!({
            "taskId": id, "agent": "coder", "task": "t", "provider": "p", "status": "running",
            "startTime": 0, "duration": 0, "claudeFlowAgentId": agent,
        })
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let tasks = json!([
        task("t-1", "shared"),
        task("t-2", "shared"),
        task("t-3", "own")
    ]);
    let seen = serve(listener, Creation::Accepted, tasks);
    let addr = orchestrator(port);
    let stop = |id: &str| addr.send(InterruptAgentTask { id: id.into() });

    let answer = stop("shared").await.unwrap();
    assert!(
        matches!(answer, Err(InterruptError::Ambiguous(_))),
        "{answer:?}"
    );
    assert!(seen.stops.lock().unwrap().is_empty());
    // Each can still be stopped by its own id.
    assert_eq!(stop("t-2").await.unwrap(), Ok("t-2".into()));
    assert_eq!(stop("own").await.unwrap(), Ok("t-3".into()));
    let stops = seen.stops.lock().unwrap().clone();
    assert_eq!(stops, ["/v1/tasks/t-2", "/v1/tasks/t-3"]);
}

async fn told(answer: actix_web::HttpResponse) -> (u16, Value) {
    let status = answer.status().as_u16();
    let body = actix_web::body::to_bytes(answer.into_body()).await;
    (status, serde_json::from_slice(&body.unwrap()).unwrap())
}

/// The panel is told what the Management API knows of the task, and no more.
#[actix_rt::test]
async fn a_stop_that_was_refused_says_what_is_known_of_the_task() {
    let no = Some(false);
    let cases = [
        ("stopped", 410, no, Some("ended")),
        ("completed", 410, no, Some("ended")),
        ("failed", 410, no, Some("ended")),
        // Its process could not be ended.
        ("running", 500, no, Some("still_running")),
        ("no-status", 500, no, None),
        // The list does not outlive the API, and the agents do.
        ("forgotten", 404, no, Some("not_listed")),
        ("wrong-path", 500, no, None),
        ("another", 500, no, None),
        ("broken", 500, None, None),
    ];
    let listed = cases.map(|(id, ..)| {
        json!({
            "taskId": id, "agent": "coder", "task": "t", "provider": "p", "status": "running",
            "startTime": 0, "duration": 0,
        })
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = serve(listener, Creation::Accepted, json!(listed));
    let addr = orchestrator(port);
    for (id, status, stopped, resolution) in cases {
        let (code, body) = told(stop_by_id(&addr, id).await.unwrap_err()).await;
        assert_eq!(code, status, "{id}: {body}");
        assert_eq!(body["success"], json!(false), "{id}");
        let word = body.get("stopped").and_then(Value::as_bool);
        assert_eq!(word, stopped, "{id}: {body}");
        let word = body.get("resolution").and_then(Value::as_str);
        assert_eq!(word, resolution, "{id}: {body}");
    }
    assert_eq!(seen.stops.lock().unwrap().len(), cases.len());
}

/// The command box says "nothing was changed" on this word alone.
#[actix_rt::test]
async fn a_settings_command_says_that_none_was_started_only_where_that_is_certain() {
    let cases = [
        (Creation::Accepted, 202, None),
        (Creation::Fails("403 Forbidden"), 500, Some(false)),
        (Creation::Fails("500 Internal Server Error"), 500, None),
        (Creation::HangsUp, 500, None),
        (Creation::Slow, 500, None),
    ];
    let runs = cases.map(|(creation, status, started)| async move {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = serve(listener, creation, json!([]));
        let command = SettingsCommandRequest {
            command: "spread the graph out".into(),
            settings_context: None,
        };
        let answer = hand_to_settings_assistant(&orchestrator(port), &command).await;
        let (code, body) = told(answer.unwrap()).await;
        assert_eq!(code, status, "{creation:?}: {body}");
        let word = body.get("started").and_then(Value::as_bool);
        assert_eq!(word, started, "{creation:?}: {body}");
        let task = &body["data"]["taskId"];
        assert_eq!(task == "t-1", status == 202, "{creation:?}: {body}");
        assert_eq!(seen.creations.load(Ordering::SeqCst), 1, "{creation:?}");
    });
    futures::future::join_all(runs).await;
}

/// Order [`a_task`] with this text, as this person and with this id.
async fn order(
    addr: &actix::Addr<TaskOrchestratorActor>,
    by: &str,
    id: Option<&str>,
    text: &str,
) -> Result<String, CreateTaskError> {
    let person = AuthenticatedUser {
        pubkey: by.into(),
        is_power_user: false,
    };
    let task = CreateTask {
        task: text.into(),
        ..a_task()
    };
    let answer = place_order(addr, &person, id, task).await.unwrap();
    answer.map(|TaskResponse { task_id, .. }| task_id)
}

async fn served(creation: Creation) -> (actix::Addr<TaskOrchestratorActor>, Arc<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (orchestrator(port), serve(listener, creation, json!([])))
}

const ID: Option<&str> = Some("0123456789abcdef");

#[actix_rt::test]
async fn the_same_order_again_gets_the_same_task() {
    let (addr, seen) = served(Creation::Each).await;
    // The page that gave it is gone before the answer.
    let left = Duration::from_millis(100);
    let gone = tokio::time::timeout(left, order(&addr, "anne", ID, "sort")).await;
    assert!(gone.is_err());
    // Twice while it is out, and once afterwards.
    let again = || order(&addr, "anne", ID, "sort");
    let (one, two) = futures::future::join(again(), again()).await;
    assert_eq!((one, two), (Ok("t-1".into()), Ok("t-1".into())));
    assert_eq!(again().await, Ok("t-1".into()));
    assert_eq!(seen.creations.load(Ordering::SeqCst), 1);
}

#[actix_rt::test]
async fn an_order_id_is_worth_nothing_to_somebody_else() {
    let (addr, seen) = served(Creation::Each).await;
    assert_eq!(order(&addr, "anne", ID, "sort").await, Ok("t-1".into()));
    assert_eq!(order(&addr, "ben", ID, "sort").await, Ok("t-2".into()));
    assert_eq!(order(&addr, "anne", ID, "sort").await, Ok("t-1".into()));
    // Another id, or none, is another order.
    let other = Some("fedcba9876543210");
    assert_eq!(order(&addr, "anne", other, "sort").await, Ok("t-3".into()));
    assert_eq!(order(&addr, "anne", None, "sort").await, Ok("t-4".into()));
    assert_eq!(order(&addr, "anne", None, "sort").await, Ok("t-5".into()));
    // The id of one order names no other one.
    let mixed = order(&addr, "anne", ID, "count").await;
    assert!(
        matches!(mixed, Err(CreateTaskError::NotStarted(_))),
        "{mixed:?}"
    );
    assert_eq!(seen.creations.load(Ordering::SeqCst), 5);
}

#[actix_rt::test]
async fn an_order_is_tried_anew_only_where_it_certainly_started_nothing() {
    let (addr, seen) = served(Creation::HangsUp).await;
    for _ in 0..2 {
        let answer = order(&addr, "anne", ID, "sort").await;
        assert!(
            matches!(answer, Err(CreateTaskError::Unknown(_))),
            "{answer:?}"
        );
    }
    assert_eq!(seen.creations.load(Ordering::SeqCst), 1);

    let (addr, seen) = served(Creation::Fails("403 Forbidden")).await;
    for _ in 0..2 {
        let answer = order(&addr, "anne", ID, "sort").await;
        assert!(
            matches!(answer, Err(CreateTaskError::NotStarted(_))),
            "{answer:?}"
        );
    }
    assert_eq!(seen.creations.load(Ordering::SeqCst), 2);
}
