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
use visionclaw_server::services::management_api_client::ManagementApiClient;

#[derive(Clone, Copy, Debug)]
enum Creation {
    Accepted,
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

/// Serve `creation` for each `POST /v1/tasks`, `tasks` for the list, and 200 for each stop. A task
/// called `ended-<status>` is not at work any more, and its stop gets that status.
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
                        seen.creations.fetch_add(1, Ordering::SeqCst);
                        match creation {
                            Creation::Accepted => {
                                let id =
                                    json!({ "taskId": "t-1", "status": "accepted", "message": "" });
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
                        match path.rsplit_once("ended-") {
                            Some((_, "404")) => ("404 Not Found", json!({ "error": "no" })),
                            Some(_) => ("409 Conflict", json!({ "error": "no" })),
                            None => ("200 OK", json!({})),
                        }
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

/// The first stop did it and its answer was lost: the second finds a task that has ended, which is
/// not the same as one that could not be stopped.
#[actix_rt::test]
async fn a_task_that_is_not_at_work_any_more_is_not_one_that_was_not_stopped() {
    let task = |id: &str| {
        json!({
            "taskId": id, "agent": "coder", "task": "t", "provider": "p", "status": "running",
            "startTime": 0, "duration": 0,
        })
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let tasks = json!([task("ended-404"), task("ended-409")]);
    serve(listener, Creation::Accepted, tasks);
    let addr = orchestrator(port);
    for id in ["ended-404", "ended-409"] {
        let answer = addr.send(InterruptAgentTask { id: id.into() }).await;
        let answer = answer.unwrap();
        assert!(
            matches!(answer, Err(InterruptError::Ended(_))),
            "{answer:?}"
        );
    }
}
