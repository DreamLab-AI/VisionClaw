//! `/ws/speech` and its sibling sockets, driven over real connections against
//! the real handlers, with local stand-ins for speech-to-text, speech
//! synthesis, the agent runtime and the voice-intent receiver.
//!
//! The rules under test:
//!
//! * only a signed-in connection may send audio or commands, or be sent
//!   transcripts or speech; the sign-in is the one `/wss` uses;
//! * the upgrade is refused for a foreign Origin;
//! * a user is sent their own transcripts and speech and nobody else's;
//! * a spoken action needs the role its HTTP route needs, read when it is
//!   spoken;
//! * every socket route (`ROUTES`) refuses an upgrade by the same rules;
//! * held speech is answered to the socket that sent it and acts on nothing;
//! * a task for an agent is sent only when its own proposal is confirmed, once;
//! * a signature counts only for this server's own address, and a login only
//!   for a fresh event made for it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use actix_web::introspection::IntrospectionTree;
use actix_web::{web, App, HttpRequest, HttpResponse, HttpServer};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use nostr_sdk::prelude::*;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::{
    client::IntoClientRequest,
    http::{HeaderName, HeaderValue},
    protocol::CloseFrame,
    Error as WsError, Message as M,
};

use visionclaw_server::actors::agent_roster_feed::RosterSource;
use visionclaw_server::actors::messages::{GetBotsGraphData, UpdateBotsGraph};
use visionclaw_server::actors::GraphServiceSupervisor;
use visionclaw_server::api_routes;
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers;
use visionclaw_server::handlers::presence_handler::{
    new_room_registry, new_seen_nonce_cache, PresenceHandlerState,
};
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::role_store::{set_global_role_store, RoleStore};
use visionclaw_server::services::room_admission::{ConfiguredRoomAdmission, PresenceRoomSettings};
use visionclaw_server::services::speech_service::SpeechService;
use visionclaw_server::services::voice_task::{
    Confirmed, Destination, NotSent, Task, TaskReceiver, TaskStanding,
};
use visionclaw_server::utils::client_message_extractor::ClientMessage;

mod small_graph;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// How long to listen before concluding that nothing arrives.
const QUIET: Duration = Duration::from_secs(4);
/// How long to wait for something that must arrive (a loaded machine is slow).
const PATIENT: Duration = Duration::from_secs(45);

const AGENT_DID: &str =
    "did:nostr:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// What the server logged, and the test output it is also written to.
struct Log;
static LOGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

impl log::Log for Log {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        meta.target().starts_with("visionclaw_server")
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let line = format!("{} {} {}", record.level(), record.target(), record.args());
            println!("{line}");
            LOGGED.lock().unwrap().push(line);
        }
    }

    fn flush(&self) {}
}

/// The tests share process-wide settings (environment, role store), so they
/// run one at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static ROLES: tokio::sync::OnceCell<Arc<RoleStore>> = tokio::sync::OnceCell::const_new();

#[derive(Default)]
struct Seen {
    /// Uploads the speech-to-text stand-in received.
    stt_posts: AtomicUsize,
    /// The words of each upload, by position.
    spoken: Mutex<Vec<String>>,
    /// Texts the speech synthesis stand-in was asked to speak.
    tts_inputs: Mutex<Vec<String>>,
    /// Bodies the voice-intent receiver got.
    intents: Mutex<Vec<Value>>,
    /// `tools/call` parameters the agent runtime got.
    tool_calls: Mutex<Vec<Value>>,
    /// Runs that the agent runtime was asked to start.
    runs: Mutex<Vec<String>>,
    /// What the agent runtime says its one agent is called, if not agent-one.
    agent: Mutex<Option<String>>,
    /// Text the MCP relay passed on.
    relayed: Mutex<Vec<String>>,
}

impl Seen {
    /// The tools called, without `agent_list`, which the server's own monitor
    /// calls at intervals.
    fn tools(&self) -> Vec<String> {
        self.tool_calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap_or("").to_string())
            .filter(|name| name != "agent_list")
            .collect()
    }
}

struct World {
    port: u16,
    seen: Arc<Seen>,
    /// Sends what `/ws/client-messages` hands over.
    messages: tokio::sync::mpsc::UnboundedSender<ClientMessage>,
    roles: Arc<RoleStore>,
    viewer: Keys,
    editor: Keys,
    other_editor: Keys,
    admin: Keys,
    /// Where spoken tasks go.
    tasks: Arc<Passed>,
    graph: actix::Addr<GraphServiceSupervisor>,
    _data: tempfile::TempDir,
}

/// An audio frame whose "speech" the stand-in transcribes as `words`.
fn audio(words: &str) -> M {
    let mut b = vec![0x1A, 0x45, 0xDF, 0xA3];
    b.extend_from_slice(format!("SAY:{words}:YAS").as_bytes());
    M::Binary(b)
}

/// Half a minute of sound.
const LONG_REPLY: usize = 1_500_000;

async fn backend(seen: Arc<Seen>, req: HttpRequest, body: web::Bytes) -> HttpResponse {
    let path = req.path().to_string();
    if path.contains("/transcription") {
        seen.stt_posts.fetch_add(1, Ordering::SeqCst);
        let text = String::from_utf8_lossy(&body).into_owned();
        let words = text
            .split("SAY:")
            .nth(1)
            .and_then(|t| t.split(":YAS").next())
            .unwrap_or("")
            .to_string();
        if words.contains("refuse") {
            // As a provider does that repeats its input in the error.
            return HttpResponse::BadRequest().body(format!("cannot read {words}"));
        }
        let mut all = seen.spoken.lock().unwrap();
        all.push(words);
        return HttpResponse::Ok().json(json!({"identifier": format!("{}", all.len() - 1)}));
    }
    if let Some(id) = path.split("/task/").nth(1) {
        let words = seen.spoken.lock().unwrap()[id.parse::<usize>().unwrap()].clone();
        if words.contains("slow") {
            tokio::time::sleep(Duration::from_secs(8)).await;
        }
        return HttpResponse::Ok()
            .json(json!({"status": "completed", "result": [{"text": words}]}));
    }
    if path.contains("/voice-intent") {
        seen.intents
            .lock()
            .unwrap()
            .push(serde_json::from_slice(&body).unwrap());
        return HttpResponse::Ok().json(json!({"success": true, "event_id": 1}));
    }
    // Speech synthesis.
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let input = v["input"].as_str().unwrap_or("").to_string();
    seen.tts_inputs.lock().unwrap().push(input.clone());
    if input.contains("refuse") {
        return HttpResponse::BadRequest().body(format!("cannot say {input}"));
    }
    if input.contains("in two parts") {
        let parts = futures_util::stream::unfold(0u8, |n| async move {
            match n {
                0 => Some((Ok::<_, actix_web::Error>(web::Bytes::from("part-one")), 1)),
                1 => {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    Some((Ok(web::Bytes::from("part-two")), 2))
                }
                _ => None,
            }
        });
        return HttpResponse::Ok()
            .content_type("audio/pcm")
            .streaming(parts);
    }
    if input.contains("at length") {
        return HttpResponse::Ok()
            .content_type("audio/pcm")
            .body(vec![b'a'; LONG_REPLY]);
    }
    let kind = match input.as_str() {
        "a web page" => "text/html; charset=utf-8",
        "an error in JSON" => "application/json",
        "big endian samples" => "audio/L16; rate=24000",
        _ => "audio/pcm",
    };
    HttpResponse::Ok()
        .content_type(kind)
        .body(format!("audio of: {input}"))
}

/// An address nobody else in the tests has.
fn own_address() -> String {
    std::net::Ipv6Addr::from(uuid::Uuid::new_v4().into_bytes()).to_string()
}

async fn list_routes(tree: web::Data<IntrospectionTree>) -> HttpResponse {
    HttpResponse::Ok()
        .content_type("application/json")
        .body(tree.report_as_json())
}

impl World {
    async fn start() -> World {
        Self::start_with("1").await
    }

    /// `public_reads` is `RBAC_PUBLIC_READS`, whether `/api` answers a read
    /// from someone who has not signed in.
    async fn start_with(public_reads: &str) -> World {
        let _ = log::set_logger(&Log);
        log::set_max_level(log::LevelFilter::Debug);
        LOGGED.lock().unwrap().clear();
        let data = tempfile::tempdir().unwrap();
        let seen = Arc::new(Seen::default());

        // Speech-to-text, speech synthesis and the voice-intent receiver.
        let s = seen.clone();
        let stub = HttpServer::new(move || {
            let s = s.clone();
            App::new().default_service(web::to(move |r: HttpRequest, b: web::Bytes| {
                backend(s.clone(), r, b)
            }))
        })
        .workers(1)
        .bind("127.0.0.1:0")
        .unwrap();
        let stub_url = format!("http://127.0.0.1:{}", stub.addrs()[0].port());
        actix_web::rt::spawn(stub.run());

        // Where the agent runtime starts a run.
        let s = seen.clone();
        let tasks = HttpServer::new(move || {
            let s = s.clone();
            App::new().default_service(web::to(move |r: HttpRequest, b: web::Bytes| {
                if r.method() == "POST" {
                    let run = format!("{} {}", r.path(), String::from_utf8_lossy(&b));
                    s.runs.lock().unwrap().push(run);
                }
                async { HttpResponse::NotFound().finish() }
            }))
        })
        .workers(1)
        .bind("127.0.0.1:0")
        .unwrap();
        let tasks_port = tasks.addrs()[0].port();
        actix_web::rt::spawn(tasks.run());

        // The agent runtime: newline-delimited JSON-RPC.
        let mcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mcp_port = mcp.local_addr().unwrap().port();
        let s = seen.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = mcp.accept().await {
                let s = s.clone();
                tokio::spawn(async move {
                    let (r, mut w) = sock.into_split();
                    let mut lines = tokio::io::BufReader::new(r).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let v: Value = serde_json::from_str(&line).unwrap_or_default();
                        if v["method"] == "tools/call" {
                            s.tool_calls.lock().unwrap().push(v["params"].clone());
                        }
                        let name = s.agent.lock().unwrap().clone();
                        let name = name.unwrap_or_else(|| "agent-one".into());
                        let agents = json!({"agents": [{"name": name}]}).to_string();
                        let reply = json!({"jsonrpc": "2.0", "id": v["id"], "result": {
                            "swarmId": "stub-swarm", "taskId": "stub-task",
                            "content": [{"text": agents}]}});
                        let _ = w.write_all(format!("{reply}\n").as_bytes()).await;
                    }
                });
            }
        });

        // The orchestrator behind the MCP relay.
        let orch = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let orch_port = orch.local_addr().unwrap().port();
        let s = seen.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = orch.accept().await {
                let s = s.clone();
                tokio::spawn(async move {
                    if let Ok(mut w) = tokio_tungstenite::accept_async(sock).await {
                        while let Some(Ok(m)) = w.next().await {
                            if let M::Text(t) = m {
                                s.relayed.lock().unwrap().push(t);
                            }
                        }
                    }
                });
            }
        });

        for (k, v) in [
            ("DATA_DIR", data.path().display().to_string()),
            ("RBAC_PUBLIC_READS", public_reads.into()),
            ("MCP_HOST", "127.0.0.1".into()),
            ("MCP_TCP_PORT", mcp_port.to_string()),
            // Left over in an older deployment: the server starts all the same and calls nobody.
            ("VOICE_INTENT_URL", format!("{stub_url}/v1/voice-intent")),
            (
                "AGENTBOX_VOICE_INTENT_URL",
                format!("{stub_url}/v1/voice-intent"),
            ),
            ("VISIONCLAW_VOICE_CONFIDENCE_THRESHOLD", "0.55".into()),
            ("VISIONCLAW_JEV_VOICE_INTENT", "1".into()),
            (
                "ACSP_PANEL_NOSTR_PRIVKEY",
                Keys::generate().secret_key().to_secret_hex(),
            ),
            ("MANAGEMENT_API_HOST", "127.0.0.1".into()),
            ("MANAGEMENT_API_PORT", tasks_port.to_string()),
            ("MANAGEMENT_API_KEY", uuid::Uuid::new_v4().to_string()),
            ("ELEVATION_ACTOR_ENABLED", "0".into()),
            (
                "ORCHESTRATOR_WS_URL",
                format!("ws://127.0.0.1:{orch_port}/ws"),
            ),
            ("VISIONCLAW_LEGACY_SESSIONS", "1".into()),
            // An empty local corpus, so that nothing is fetched.
            ("CORPUS_SOURCE", "local".into()),
            ("VAULT_ROOT", data.path().display().to_string()),
            (
                "SOLID_DATA_ROOT",
                data.path().join("solid").display().to_string(),
            ),
        ] {
            std::env::set_var(k, v);
        }

        let mut settings = AppFullSettings::default();
        settings.whisper = Some(serde_json::from_value(json!({"apiUrl": stub_url})).unwrap());
        settings.pocket_tts = Some(serde_json::from_value(json!({"apiUrl": stub_url})).unwrap());
        let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
        let github = Arc::new(
            GitHubClient::new(GitHubConfig::disabled(), shared.clone())
                .await
                .unwrap(),
        );
        let content = Arc::new(ContentAPI::new(github.clone()));
        let speech = Arc::new(SpeechService::new(shared));
        visionclaw_gpu::test_device::hide_unless_asked_for("speech_socket_auth");
        let mut state = AppState::new(
            settings,
            github,
            content,
            None,
            None,
            Some(speech),
            "session".into(),
        )
        .await
        .expect("application state");
        small_graph::load(&state).await;
        let tasks = Arc::new(Passed::default());
        state.task_receiver = tasks.clone();
        let graph = state.graph_service_addr.clone();

        let roles = ROLES
            .get_or_init(|| async {
                let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
                let store = Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap());
                let _ = set_global_role_store(store.clone());
                store
            })
            .await
            .clone();
        let [viewer, editor, other_editor, admin] = std::array::from_fn(|_| Keys::generate());
        for (k, r) in [
            (&viewer, UserRole::Viewer),
            (&editor, UserRole::Editor),
            (&other_editor, UserRole::Editor),
            (&admin, UserRole::Admin),
        ] {
            roles.set(&k.public_key().to_hex(), r, None).await.unwrap();
        }

        let nostr_data = web::Data::new(NostrService::new());
        state.nostr_service = Some(nostr_data.clone());
        let features = state.feature_access.clone();
        let rooms = PresenceRoomSettings::from_values(None, None, None);
        let presence = web::Data::new(PresenceHandlerState {
            registry: new_room_registry(),
            identity_verifier: Arc::new(
                visionclaw_server::services::nostr_identity_verifier::NostrIdentityVerifier::new(),
            ),
            seen_nonces: new_seen_nonce_cache(),
            max_members_per_room: rooms.max_members_per_room,
            admission: Arc::new(ConfiguredRoomAdmission::new(rooms, Some(roles.clone()))),
            node_sight: Arc::new(visionclaw_server::services::node_sight::GraphNodeSight(
                state.graph_service_addr.clone(),
            )),
        });
        let solid = handlers::init_solid_state().await;
        let graph_export = web::Data::new(handlers::graph_export_handler::GraphExportHandler::new(
            state.data_dir.clone(),
            state.share_repository.clone(),
        ));
        let limit = handlers::memory_cloud_query_rate_limit(60);
        let messages = state.client_message_tx.clone();
        let state = web::Data::new(state);
        let server = HttpServer::new(move || {
            App::new()
                .app_data(state.clone())
                .app_data(nostr_data.clone())
                .app_data(features.clone())
                .app_data(presence.clone())
                .app_data(solid.clone())
                .route("/routes", web::get().to(list_routes))
                .configure(|cfg| api_routes::mount(cfg, graph_export.clone(), limit.clone()))
        })
        .workers(1)
        .on_connect(handlers::socket_flow_handler::transport::capture_transport)
        .bind("127.0.0.1:0")
        .unwrap();
        let port = server.addrs()[0].port();
        actix_web::rt::spawn(server.run());

        World {
            port,
            seen,
            messages,
            roles,
            viewer,
            editor,
            other_editor,
            admin,
            tasks,
            graph,
            _data: data,
        }
    }

    fn own_origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// A signed request for `method url`, made `age` seconds ago.
    fn event(keys: &Keys, kind: Kind, method: &str, url: &str, age: u64) -> String {
        EventBuilder::new(kind, "")
            .tags([
                Tag::custom(TagKind::Custom("u".into()), [url]),
                Tag::custom(TagKind::Custom("method".into()), [method]),
                Tag::custom(
                    TagKind::Custom("nonce".into()),
                    [uuid::Uuid::new_v4().to_string()],
                ),
            ])
            .custom_created_at(Timestamp::from(Timestamp::now().as_u64() - age))
            .sign_with_keys(keys)
            .unwrap()
            .as_json()
    }

    fn signed_event(&self, keys: &Keys, path: &str) -> String {
        let url = format!("{}{path}", self.own_origin());
        Self::event(keys, Kind::HttpAuth, "GET", &url, 0)
    }

    /// The signed subprotocol the web client puts on an upgrade.
    fn signed_protocol(&self, keys: &Keys, path: &str) -> (&'static str, String) {
        Self::as_protocol(&self.signed_event(keys, path))
    }

    fn as_protocol(event: &str) -> (&'static str, String) {
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(event);
        ("Sec-WebSocket-Protocol", format!("visionclaw, nostr.{b64}"))
    }

    /// Dial with these headers, as a caller with an address of its own (so that
    /// the upgrade rate limit is not shared between dials) unless one is given.
    /// `Err` is the refusal's HTTP status.
    async fn dial(&self, path: &str, headers: &[(&str, String)]) -> Result<Ws, u16> {
        let mut req = format!("ws://127.0.0.1:{}{path}", self.port)
            .into_client_request()
            .unwrap();
        let own = ("X-Real-IP", own_address());
        for (k, v) in std::iter::once(&own).chain(headers) {
            req.headers_mut().insert(
                HeaderName::from_bytes(k.as_bytes()).unwrap(),
                HeaderValue::from_str(v).unwrap(),
            );
        }
        match tokio_tungstenite::connect_async(req).await {
            Ok((ws, _)) => Ok(ws),
            Err(WsError::Http(resp)) => Err(resp.status().as_u16()),
            Err(e) => panic!("dial {path}: {e}"),
        }
    }

    /// The status with which `path` answers a plain HTTP request to upgrade,
    /// signed by `keys` if given, and why if it is not 101. `None` when it does
    /// not answer.
    async fn upgrade(&self, path: &str, keys: Option<&Keys>) -> Option<(u16, String)> {
        let mut request = reqwest::Client::new()
            .get(format!("{}{path}", self.own_origin()))
            // The first ones wait for the actors, which start on the same thread.
            .timeout(Duration::from_secs(120))
            .header("X-Real-IP", own_address())
            .header("Origin", self.own_origin())
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==");
        if let Some(keys) = keys {
            request = request.header("Authorization", as_header(&self.signed_event(keys, path)));
        }
        let reply = request.send().await.ok()?;
        match reply.status().as_u16() {
            101 => Some((101, String::new())),
            code => Some((code, reply.text().await.ok()?)),
        }
    }

    async fn status(&self, path: &str, headers: &[(&str, String)]) -> u16 {
        match self.dial(path, headers).await {
            Ok(_) => 101,
            Err(code) => code,
        }
    }

    /// An open speech socket that has not signed in.
    async fn unsigned_speech(&self) -> Ws {
        self.dial("/ws/speech", &[("Origin", self.own_origin())])
            .await
            .expect("an upgrade from our own origin opens")
    }

    /// Sign in on an open speech socket with the `authenticate` frame.
    async fn sign_in(&self, ws: &mut Ws, keys: &Keys) {
        let event =
            base64::engine::general_purpose::STANDARD.encode(self.signed_event(keys, "/ws/speech"));
        ws.send(M::Text(
            json!({"type": "authenticate", "event": event}).to_string(),
        ))
        .await
        .unwrap();
        wait_text(ws, "authenticate_success").await;
    }

    /// The signed answer to a socket's challenge, as JSON.
    fn answer(&self, keys: &Keys, challenge: &str) -> String {
        let url = format!("{}/ws/speech", self.own_origin());
        EventBuilder::new(Kind::HttpAuth, "")
            .tags([
                Tag::custom(TagKind::Custom("u".into()), [url.as_str()]),
                Tag::custom(TagKind::Custom("method".into()), ["GET"]),
                Tag::custom(TagKind::Custom("challenge".into()), [challenge]),
            ])
            .sign_with_keys(keys)
            .unwrap()
            .as_json()
    }

    /// Signed in as a headset without encryption does, or whoever passes the challenge on to one.
    async fn speech_by_answer(&self, keys: &Keys) -> Ws {
        let mut ws = self.unsigned_speech().await;
        let given = challenge(&mut ws).await;
        ws.send(authenticate(&self.answer(keys, &given)))
            .await
            .unwrap();
        wait_text(&mut ws, "authenticate_success").await;
        ws
    }

    async fn speech_as(&self, keys: &Keys) -> Ws {
        let mut ws = self.unsigned_speech().await;
        self.sign_in(&mut ws, keys).await;
        ws
    }

    /// Say `words` as `keys` and return the server's `Response:` line, if any.
    async fn say(&self, keys: &Keys, words: &str) -> Option<String> {
        let mut ws = self.speech_as(keys).await;
        ws.send(audio(words)).await.unwrap();
        response_line(&mut ws).await
    }

    /// Log in with `event`; the token issued, if any.
    async fn login(&self, event: &str) -> Option<String> {
        let reply = reqwest::Client::new()
            .post(format!("{}/api/auth/nostr", self.own_origin()))
            .header("Content-Type", "application/json")
            .body(event.to_string())
            .send()
            .await
            .unwrap();
        if !reply.status().is_success() {
            return None;
        }
        let body = reply.text().await.unwrap();
        let v: Value = serde_json::from_str(&body).unwrap();
        let token = v["token"].as_str().or_else(|| v["data"]["token"].as_str());
        Some(
            token
                .unwrap_or_else(|| panic!("no token in {body}"))
                .to_string(),
        )
    }

    fn login_event(&self, keys: &Keys) -> String {
        let url = format!("{}/api/auth/nostr", self.own_origin());
        Self::event(keys, Kind::HttpAuth, "POST", &url, 0)
    }

    async fn session_token(&self, keys: &Keys) -> String {
        self.login(&self.login_event(keys))
            .await
            .expect("a session")
    }
}

impl World {
    /// `method path` signed by the bound key `session`, for `principal`.
    fn signed_by_session_key(
        &self,
        session: &Keys,
        principal: &Keys,
        method: &str,
        path: &str,
    ) -> String {
        let tag = |name: &str, value: String| Tag::custom(TagKind::Custom(name.into()), [value]);
        EventBuilder::new(Kind::HttpAuth, "")
            .tags([
                tag("u", format!("{}{path}", self.own_origin())),
                tag("method", method.into()),
                tag("nonce", uuid::Uuid::new_v4().to_string()),
                tag("session", principal.public_key().to_hex()),
            ])
            .sign_with_keys(session)
            .unwrap()
            .as_json()
    }

    /// Bind a new browser session key to `principal` for `seconds`.
    async fn bind_session_key(&self, principal: &Keys, seconds: u64) -> Keys {
        use sha2::Digest;
        let session = Keys::generate();
        let url = format!("{}{SESSION_KEY}", self.own_origin());
        let tag = |name: &str, value: String| Tag::custom(TagKind::Custom(name.into()), [value]);
        let nonce = || tag("nonce", uuid::Uuid::new_v4().to_string());
        let proof = EventBuilder::new(Kind::Custom(27236), "")
            .tags([
                tag("principal", principal.public_key().to_hex()),
                tag("u", url.clone()),
                tag("expires", seconds.to_string()),
                nonce(),
            ])
            .sign_with_keys(&session)
            .unwrap()
            .as_json();
        let body = json!({
            "sessionPubkey": session.public_key().to_hex(),
            "expiresIn": seconds,
            "proof": proof,
        })
        .to_string();
        let event = EventBuilder::new(Kind::HttpAuth, "")
            .tags([
                tag("u", url.clone()),
                tag("method", "POST".into()),
                tag(
                    "payload",
                    hex::encode(sha2::Sha256::digest(body.as_bytes())),
                ),
                nonce(),
            ])
            .sign_with_keys(principal)
            .unwrap()
            .as_json();
        let reply = reqwest::Client::new()
            .post(&url)
            .header("Authorization", as_header(&event))
            .header("Content-Type", "application/json")
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status().as_u16(), 200, "bind");
        session
    }

    async fn log_out(&self, keys: &Keys, token: &str) {
        let reply = reqwest::Client::new()
            .delete(format!("{}/api/auth/nostr", self.own_origin()))
            .json(&json!({"pubkey": keys.public_key().to_hex(), "token": token}))
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status().as_u16(), 200, "logout");
    }

    /// Open `path` from our own page with one more header.
    async fn open(&self, path: &str, credential: (&'static str, String)) -> Result<Ws, u16> {
        self.dial(path, &[("Origin", self.own_origin()), credential])
            .await
    }
}

const SESSION_KEY: &str = "/api/auth/nostr/session-key";

fn authenticate(event: &str) -> M {
    let event = base64::engine::general_purpose::STANDARD.encode(event);
    M::Text(json!({"type": "authenticate", "event": event}).to_string())
}

/// Ask the socket for a challenge.
async fn challenge(ws: &mut Ws) -> String {
    ws.send(M::Text(json!({"type": "challenge"}).to_string()))
        .await
        .unwrap();
    let told: Value = serde_json::from_str(&wait_text(ws, "\"challenge\"").await).unwrap();
    told["challenge"].as_str().unwrap().to_string()
}

fn as_header(event: &str) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(event);
    format!("Nostr {b64}")
}

/// Whether the server ends this connection within `wait`.
async fn ends(ws: &mut Ws, wait: Duration) -> bool {
    let end = tokio::time::Instant::now() + wait;
    loop {
        match tokio::time::timeout_at(end, ws.next()).await {
            Ok(Some(Ok(_))) => {}
            Ok(_) => return true,
            Err(_) => return false,
        }
    }
}

async fn next_frame(ws: &mut Ws, end: tokio::time::Instant) -> Option<M> {
    match tokio::time::timeout_at(end, ws.next()).await {
        Ok(Some(Ok(m))) => Some(m),
        _ => None,
    }
}

async fn wait_text(ws: &mut Ws, want: &str) -> String {
    let end = tokio::time::Instant::now() + PATIENT;
    while let Some(m) = next_frame(ws, end).await {
        if let M::Text(t) = m {
            if t.contains(want) {
                return t;
            }
        }
    }
    panic!("no frame containing {want:?} arrived");
}

async fn response_line(ws: &mut Ws) -> Option<String> {
    let end = tokio::time::Instant::now() + PATIENT;
    while let Some(m) = next_frame(ws, end).await {
        if let M::Text(t) = m {
            let v: Value = serde_json::from_str(&t).unwrap_or_default();
            if let Some(line) = v["data"]["text"].as_str() {
                if line.starts_with("Response:") {
                    return Some(line.to_string());
                }
            }
        }
    }
    None
}

/// Everything of substance the socket is sent within `wait`: transcripts and
/// other data-bearing text, and binary audio as text.
async fn overheard(ws: &mut Ws, wait: Duration) -> Vec<String> {
    let end = tokio::time::Instant::now() + wait;
    let mut got = Vec::new();
    while let Some(m) = next_frame(ws, end).await {
        match m {
            M::Text(t) if t.contains("transcription") => got.push(t),
            M::Binary(b) => got.push(String::from_utf8_lossy(&b).into_owned()),
            _ => {}
        }
    }
    got
}

async fn closed_with(ws: &mut Ws, within: Duration) -> Option<CloseFrame<'static>> {
    let end = tokio::time::Instant::now() + within;
    while let Some(m) = next_frame(ws, end).await {
        if let M::Close(frame) = m {
            return frame;
        }
    }
    None
}

async fn eventually(what: &str, mut ready: impl FnMut() -> bool) {
    let end = tokio::time::Instant::now() + PATIENT;
    while !ready() {
        assert!(tokio::time::Instant::now() < end, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

// ---- 1. Nothing before sign-in ---------------------------------------------

#[actix_web::test]
async fn audio_sent_before_sign_in_is_discarded_for_good() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.unsigned_speech().await;
    ws.send(audio("list agents")).await.unwrap();
    tokio::time::sleep(QUIET).await;
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0, "before sign-in");
    // Signing in afterwards does not bring it back.
    w.sign_in(&mut ws, &w.editor).await;
    tokio::time::sleep(QUIET).await;
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0, "after sign-in");
    assert!(w.seen.tools().is_empty());
}

#[actix_web::test]
async fn an_unsigned_socket_is_sent_no_transcript_and_no_speech() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut speaker = w.speech_as(&w.editor).await;
    let mut unsigned = w.unsigned_speech().await;
    speaker.send(audio("good morning")).await.unwrap();
    speaker
        .send(M::Text(
            json!({"type": "tts", "text": "a reply"}).to_string(),
        ))
        .await
        .unwrap();
    wait_text(&mut speaker, "good morning").await;
    assert_eq!(overheard(&mut unsigned, QUIET).await, Vec::<String>::new());
}

#[actix_web::test]
async fn a_command_before_sign_in_is_refused() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.unsigned_speech().await;
    for frame in [
        json!({"type": "tts", "text": "hello"}),
        json!({"type": "voice_command", "text": "spawn a coder agent"}),
    ] {
        ws.send(M::Text(frame.to_string())).await.unwrap();
        wait_text(&mut ws, "authentication required").await;
    }
    assert!(w.seen.tts_inputs.lock().unwrap().is_empty());
    assert!(w.seen.tools().is_empty());
}

#[actix_web::test]
async fn a_socket_that_does_not_sign_in_is_closed_with_a_reason() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.unsigned_speech().await;
    let frame = closed_with(&mut ws, Duration::from_secs(20))
        .await
        .expect("closed with a close frame inside the wait");
    assert_eq!(u16::from(frame.code), 1008);
    assert!(frame.reason.contains("sign in"), "{}", frame.reason);
}

#[actix_web::test]
async fn a_signed_upgrade_signs_the_socket_in() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let origin = ("Origin", w.own_origin());
    let signed = w.signed_protocol(&w.editor, "/ws/speech");
    let mut ws = w
        .dial("/ws/speech", &[origin.clone(), signed.clone()])
        .await
        .unwrap();
    wait_text(&mut ws, "authenticate_success").await;
    // The same event again, and one signed for another address, are refused.
    assert_eq!(w.status("/ws/speech", &[origin.clone(), signed]).await, 401);
    let elsewhere = w.signed_protocol(&w.editor, "/wss");
    assert_eq!(w.status("/ws/speech", &[origin, elsewhere]).await, 401);
}

// ---- 2. Origin -------------------------------------------------------------

#[actix_web::test]
async fn the_upgrade_needs_an_allowed_origin() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let signed = || w.signed_protocol(&w.editor, "/ws/speech");
    let foreign = ("Origin", "https://elsewhere.example".to_string());
    assert_eq!(w.status("/ws/speech", &[foreign.clone()]).await, 403);
    assert_eq!(w.status("/ws/speech", &[foreign, signed()]).await, 403);
    assert_eq!(w.status("/ws/speech", &[signed()]).await, 400);
}

// ---- 3. Each user hears only their own ------------------------------------

#[actix_web::test]
async fn transcripts_and_speech_reach_only_the_user_they_belong_to() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut a = w.speech_as(&w.editor).await;
    let mut a_second_window = w.speech_as(&w.editor).await;
    let mut b = w.speech_as(&w.other_editor).await;
    a.send(audio("good morning")).await.unwrap();
    a.send(M::Text(
        json!({"type": "tts", "text": "for one user"}).to_string(),
    ))
    .await
    .unwrap();
    wait_text(&mut a, "good morning").await;
    let same_user = overheard(&mut a_second_window, QUIET).await;
    assert!(same_user.iter().any(|t| t.contains("good morning")));
    assert!(same_user
        .iter()
        .any(|t| t.contains("audio of: for one user")));
    assert_eq!(overheard(&mut b, QUIET).await, Vec::<String>::new());
}

#[actix_web::test]
async fn one_user_cannot_stop_anothers_speech() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut a = w.speech_as(&w.editor).await;
    let mut b = w.speech_as(&w.other_editor).await;
    a.send(M::Text(
        json!({"type": "tts", "text": "said in two parts"}).to_string(),
    ))
    .await
    .unwrap();
    let end = tokio::time::Instant::now() + PATIENT;
    let mut heard = String::new();
    while let Some(m) = next_frame(&mut a, end).await {
        if let M::Binary(chunk) = m {
            heard.push_str(&String::from_utf8_lossy(&chunk));
            if heard == "part-one" {
                b.send(M::Text(json!({"type": "cancel_tts"}).to_string()))
                    .await
                    .unwrap();
                b.send(M::Text(json!({"type": "tts", "text": "other"}).to_string()))
                    .await
                    .unwrap();
            }
            if heard.ends_with("part-two") {
                break;
            }
        }
    }
    assert_eq!(heard, "part-onepart-two");
}

// ---- 4. A spoken action has the speaker's authority ------------------------

#[actix_web::test]
async fn speech_needs_a_role_that_may_write() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    // A Viewer, and a key nobody has given a role.
    for keys in [&w.viewer, &Keys::generate()] {
        let headers = [
            ("Origin", w.own_origin()),
            w.signed_protocol(keys, "/ws/speech"),
        ];
        assert_eq!(w.status("/ws/speech", &headers).await, 403);
        let mut ws = w.unsigned_speech().await;
        let event =
            base64::engine::general_purpose::STANDARD.encode(w.signed_event(keys, "/ws/speech"));
        let frame = json!({"type": "authenticate", "event": event}).to_string();
        ws.send(M::Text(frame)).await.unwrap();
        wait_text(&mut ws, "authenticate_error").await;
        ws.send(audio("list agents")).await.unwrap();
        wait_text(&mut ws, "authentication required").await;
    }
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    assert_eq!(w.seen.tools(), Vec::<String>::new());
}

/// An `authenticate` frame that does not verify leaves the socket as it was.
#[actix_web::test]
async fn a_failed_authenticate_frame_does_not_sign_in() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let url = format!("{}/ws/speech", w.own_origin());
    for (case, event) in [
        ("another route", w.signed_event(&w.editor, "/wss")),
        (
            "an old event",
            World::event(&w.editor, Kind::HttpAuth, "GET", &url, 600),
        ),
        ("no event", "{}".to_string()),
    ] {
        let mut ws = w.unsigned_speech().await;
        let event = base64::engine::general_purpose::STANDARD.encode(event);
        let frame = json!({"type": "authenticate", "event": event}).to_string();
        ws.send(M::Text(frame)).await.unwrap();
        let reply = wait_text(&mut ws, "authenticate_").await;
        assert!(reply.contains("authenticate_error"), "{case}: {reply}");
        ws.send(audio("list agents")).await.unwrap();
        wait_text(&mut ws, "authentication required").await;
    }
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    assert_eq!(w.seen.tools(), Vec::<String>::new());
}

#[actix_web::test]
async fn a_recording_reads_and_gives_no_agent_work() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    for words in ["spawn a researcher agent", "run the weekly report"] {
        let reply = w.say(&w.admin, words).await.unwrap();
        assert!(reply.contains("needs a confirmation"), "{words}: {reply}");
    }
    let listed = w.say(&w.editor, "list agents").await.unwrap();
    assert!(listed.contains("agent-one"), "{listed}");
    assert_eq!(w.seen.tools(), Vec::<String>::new());
}

#[actix_web::test]
async fn the_role_is_read_when_the_words_are_spoken() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    w.roles
        .set(&w.editor.public_key().to_hex(), UserRole::Viewer, None)
        .await
        .unwrap();
    for frame in [
        audio("spawn a researcher agent"),
        M::Text(json!({"type": "tts", "text": "hello"}).to_string()),
        M::Text(json!({"type": "cancel_tts"}).to_string()),
        M::Text(json!({"type": "stt", "action": "start"}).to_string()),
        M::Text(json!({"type": "stt", "action": "stop"}).to_string()),
        M::Text(json!({"type": "set_ptt", "active": true, "actorDid": AGENT_DID}).to_string()),
        M::Text(
            json!({"type": "voice_command", "text": "run it", "actorDid": AGENT_DID}).to_string(),
        ),
    ] {
        ws.send(frame).await.unwrap();
        wait_text(&mut ws, "not permitted").await;
    }
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    assert!(w.seen.tts_inputs.lock().unwrap().is_empty());
    assert!(w.seen.intents.lock().unwrap().is_empty());
}

/// The settings assistant is an agent, and a recording that sounds like a change of the
/// interface used to set it to work.
#[actix_web::test]
async fn a_spoken_settings_change_starts_no_agent() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    for (keys, answer) in [
        (&w.editor, "not permitted for your account"),
        (&w.admin, "needs a confirmation"),
    ] {
        let mut ws = w.speech_as(keys).await;
        ws.send(audio("dim the hologram")).await.unwrap();
        eventually(answer, || {
            let said = w.seen.tts_inputs.lock().unwrap();
            said.iter().any(|t| t.contains(answer))
        })
        .await;
    }
    tokio::time::sleep(QUIET).await;
    let runs = w.seen.runs.lock().unwrap().clone();
    assert!(runs.is_empty(), "an agent was started: {runs:?}");
    // Asked for on the panel, the same does start one.
    let asked = json!({"command": "dim the hologram"}).to_string();
    let _ = pod(&w, &w.admin, "POST", "/api/bots/settings-command", &asked).await;
    eventually("a run from the panel", || {
        let runs = w.seen.runs.lock().unwrap();
        runs.iter().any(|run| run.contains("dim the hologram"))
    })
    .await;
}

/// The server's own replies are on the stream the user's words are on. One
/// that reads like a request, here because of an agent's name, is not one.
#[actix_web::test]
async fn the_servers_reply_is_not_a_spoken_request() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    *w.seen.agent.lock().unwrap() = Some("hide the nodes".into());
    let reply = w.say(&w.admin, "list agents").await.unwrap();
    assert!(reply.contains("hide the nodes"), "{reply}");
    tokio::time::sleep(QUIET).await;
    let said = w.seen.tts_inputs.lock().unwrap().clone();
    assert!(said.is_empty(), "{said:?}");
}

#[actix_web::test]
async fn a_command_to_an_agent_is_answered_and_not_sent() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.admin).await;
    for more in [json!({}), json!({"confidence": 1.0, "sessionId": "s"})] {
        let mut frame = json!({"type": "voice_command", "actorDid": AGENT_DID,
                               "text": "summarise the ontology for me"});
        frame
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        ws.send(M::Text(frame.to_string())).await.unwrap();
        let reply = wait_text(&mut ws, "voice_").await;
        let reply: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["type"], "voice_intent_error", "{reply}");
        assert_eq!(reply["code"], "needs_confirmation", "{reply}");
        assert_eq!(reply["actorDid"], AGENT_DID, "{reply}");
    }
    tokio::time::sleep(QUIET).await;
    assert!(w.seen.intents.lock().unwrap().is_empty());
    assert_eq!(w.seen.tools(), Vec::<String>::new());
}

/// Nothing acts on a typed command that names no agent, or names one badly, so
/// the answer is an error that says why. It is never reported as processed.
#[actix_web::test]
async fn a_command_that_names_no_agent_is_refused_plainly() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    for (frame, said) in [
        (
            json!({"type": "voice_command", "text": "spawn a coder agent"}),
            "names no agent",
        ),
        (
            json!({"type": "voice_command", "text": "stop the swarm"}),
            "names no agent",
        ),
        (
            json!({"type": "voice_command", "text": "status", "actorDid": "did:nostr:nonsense"}),
            "not a valid did:nostr",
        ),
    ] {
        ws.send(M::Text(frame.to_string())).await.unwrap();
        let reply = wait_text(&mut ws, said).await;
        let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["type"], "error", "{reply}");
    }
    assert!(w.seen.intents.lock().unwrap().is_empty());
    assert!(w.seen.tts_inputs.lock().unwrap().is_empty());
}

// ---- 5. Every socket route -------------------------------------------------

struct Route {
    path: &'static str,
    /// Refuses an upgrade that names no Origin.
    needs_origin: bool,
    /// The least role that opens it.
    role: UserRole,
    /// Opens without a credential; the handler then waits for one.
    signs_in_later: bool,
    /// Whether a legacy session token opens it.
    sessions: bool,
}

const fn route(path: &'static str, needs_origin: bool, role: UserRole) -> Route {
    Route {
        path,
        needs_origin,
        role,
        signs_in_later: false,
        sessions: true,
    }
}

const fn signed_only(path: &'static str, role: UserRole) -> Route {
    Route {
        sessions: false,
        ..route(path, false, role)
    }
}

/// All of them. `ws_upgrade::tests` fails if the server has one more.
const ROUTES: [Route; 11] = [
    route("/wss", true, UserRole::Viewer),
    Route {
        signs_in_later: true,
        ..route("/ws/speech", true, UserRole::Editor)
    },
    signed_only("/wss/agent-events", UserRole::Editor),
    signed_only("/ws/mcp-relay", UserRole::Editor),
    signed_only("/ws/client-messages", UserRole::Editor),
    // Signs a challenge instead: see the presence test below.
    Route {
        signs_in_later: true,
        ..route("/ws/presence", false, UserRole::Viewer)
    },
    signed_only("/api/multi-mcp/ws", UserRole::Viewer),
    route("/api/analytics/ws", true, UserRole::Viewer),
    route("/api/ontology/ws", true, UserRole::Viewer),
    route("/api/visualization/agents/ws", true, UserRole::Viewer),
    route("/api/solid/.notifications", false, UserRole::Viewer),
];

/// Collects every wrong answer, so one run shows them all.
#[derive(Default)]
struct Verdicts(Vec<String>);

impl Verdicts {
    fn expect(&mut self, path: &str, case: &str, got: u16, want: u16) {
        // 503 is the ontology feature flag, answered after the sign-in.
        if got != want && !(want == 101 && got == 503) {
            self.0.push(format!("{path}: {case}: {got}, not {want}"));
        }
    }

    fn done(self) {
        assert!(self.0.is_empty(), "\n{}", self.0.join("\n"));
    }
}

#[actix_web::test]
async fn every_socket_refuses_a_foreign_or_missing_origin() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut v = Verdicts::default();
    for r in &ROUTES {
        let signed = || w.signed_protocol(&w.editor, r.path);
        for foreign in ["https://elsewhere.example", "http://127.0.0.1:1", "null"] {
            let headers = [("Origin", foreign.to_string()), signed()];
            let got = w.status(r.path, &headers).await;
            v.expect(r.path, &format!("origin {foreign}"), got, 403);
        }
        let want = if r.needs_origin { 400 } else { 101 };
        let got = w.status(r.path, &[signed()]).await;
        v.expect(r.path, "no origin", got, want);
    }
    v.done();
}

/// Whatever a handler is called and however it opens its socket: every route
/// the running server lists is asked for an upgrade. A socket of `ROUTES` opens,
/// though not to a caller who proves nothing, and everything else gives the one
/// refusal that is made before any handler runs.
#[actix_web::test]
async fn no_other_route_opens_a_socket() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let list = reqwest::get(format!("{}/routes", w.own_origin()));
    let list: Vec<Value> =
        serde_json::from_str(&list.await.unwrap().text().await.unwrap()).unwrap();
    let parameter = regex::Regex::new(r"\{[^}]*\}").unwrap();
    let mut paths = std::collections::BTreeSet::new();
    for item in list.iter().filter(|i| i["resource_type"] == "resource") {
        let methods = item["methods"].as_array().unwrap();
        if item["full_path"] == "/routes" {
            continue; // this test's own, outside `mount`
        }
        if methods.is_empty() || methods.iter().any(|m| m == "GET") {
            paths.insert(item["full_path"].as_str().unwrap().to_string());
        }
    }
    assert!(paths.len() > 80, "only {} routes listed", paths.len());

    let answers = paths.iter().map(|path| {
        let (w, dialled) = (&w, parameter.replace_all(path, "1").into_owned());
        async move {
            let unsigned = w.upgrade(&dialled, None).await;
            // As a caller who may do anything, to see which routes are sockets.
            let signed = w.upgrade(&dialled, Some(&w.admin)).await;
            (path.as_str(), unsigned, signed)
        }
    });
    let answers: Vec<_> = futures_util::stream::iter(answers)
        .buffer_unordered(16)
        .collect()
        .await;
    let (mut wrong, mut opened) = (Vec::new(), Vec::new());
    for (path, unsigned, signed) in answers {
        let known = ROUTES.iter().find(|r| r.path == path);
        let refused = |answer: &Option<(u16, String)>| {
            let Some((400, why)) = answer else {
                return false;
            };
            why.contains("not_a_socket_route")
        };
        let opens = |answer: &Option<(u16, String)>| matches!(answer, Some((101, _)));
        match known {
            None if !refused(&unsigned) || !refused(&signed) => {
                wrong.push(format!("{path} is not refused: {unsigned:?}, {signed:?}"))
            }
            Some(r) if opens(&unsigned) && !r.signs_in_later => {
                wrong.push(format!("{path} opens to a caller who proves nothing"))
            }
            Some(_) if opens(&signed) => opened.push(path),
            _ => {}
        }
    }
    // Behind its feature flag, which is off.
    let flagged = "/api/ontology/ws";
    for r in ROUTES.iter().filter(|r| r.path != flagged) {
        if !opened.contains(&r.path) {
            wrong.push(format!("{} did not open", r.path));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Without `ORCHESTRATOR_WS_URL` the relay connects nowhere and says so, after
/// the sign-in, which still comes first.
#[actix_web::test]
async fn the_relay_without_a_target_answers_503() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    std::env::remove_var("ORCHESTRATOR_WS_URL");
    let path = "/ws/mcp-relay";
    let own = ("Origin", w.own_origin());
    assert_eq!(w.status(path, &[own.clone()]).await, 401);
    let signed = w.signed_protocol(&w.editor, path);
    assert_eq!(w.status(path, &[own, signed]).await, 503);
}

#[actix_web::test]
async fn every_socket_refuses_a_caller_who_proves_nothing() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let live = w.session_token(&w.editor).await;
    let mut v = Verdicts::default();
    for r in &ROUTES {
        let own = ("Origin", w.own_origin());
        let unsigned = if r.signs_in_later { 101 } else { 401 };
        let got = w.status(r.path, &[own.clone()]).await;
        v.expect(r.path, "no credential", got, unsigned);
        // A token in the address is not read, live or not.
        let with_token = format!("{}?token={live}", r.path);
        let got = w.status(&with_token, &[own.clone()]).await;
        v.expect(r.path, "a live token in the address", got, unsigned);
        if r.path == "/ws/presence" {
            continue;
        }
        let junk = ("Authorization", "Bearer junk".to_string());
        let got = w.status(r.path, &[own.clone(), junk]).await;
        v.expect(r.path, "an unknown token", got, 401);
        let url = format!("{}{}", w.own_origin(), r.path);
        for (case, event) in [
            (
                "another kind of event",
                World::event(&w.editor, Kind::TextNote, "GET", &url, 0),
            ),
            (
                "a stale signature",
                World::event(&w.editor, Kind::HttpAuth, "GET", &url, 600),
            ),
            (
                "another method",
                World::event(&w.editor, Kind::HttpAuth, "POST", &url, 0),
            ),
            (
                "another route",
                World::event(&w.editor, Kind::HttpAuth, "GET", &format!("{url}x"), 0),
            ),
            (
                "an address without a host",
                World::event(&w.editor, Kind::HttpAuth, "GET", r.path, 0),
            ),
        ] {
            let got = w
                .status(r.path, &[own.clone(), World::as_protocol(&event)])
                .await;
            v.expect(r.path, case, got, 401);
        }
    }
    v.done();
}

#[actix_web::test]
async fn every_socket_opens_to_its_role_and_a_signature_opens_one() {
    let _one = SERIAL.lock().await;
    // The rules are the same where every read needs a sign-in.
    for public_reads in ["1", "0"] {
        opens_to_its_role(World::start_with(public_reads).await).await;
    }
}

async fn opens_to_its_role(w: World) {
    let (viewer, editor) = (
        w.session_token(&w.viewer).await,
        w.session_token(&w.editor).await,
    );
    let mut v = Verdicts::default();
    for r in ROUTES.iter().filter(|r| r.path != "/ws/presence") {
        let own = ("Origin", w.own_origin());
        let bearer = |t: &str| ("Authorization", format!("Bearer {t}"));
        let as_viewer = if r.role == UserRole::Viewer { 101 } else { 403 };
        let got = w
            .status(r.path, &[own.clone(), w.signed_protocol(&w.viewer, r.path)])
            .await;
        v.expect(r.path, "a Viewer's signature", got, as_viewer);
        let got = w.status(r.path, &[own.clone(), bearer(&viewer)]).await;
        let want = if r.sessions { as_viewer } else { 401 };
        v.expect(r.path, "a Viewer's session", got, want);
        let got = w.status(r.path, &[own.clone(), bearer(&editor)]).await;
        let want = if r.sessions { 101 } else { 401 };
        v.expect(r.path, "an Editor's session", got, want);
        let once = w.signed_protocol(&w.editor, r.path);
        let got = w.status(r.path, &[own.clone(), once.clone()]).await;
        v.expect(r.path, "an Editor's signature", got, 101);
        let got = w.status(r.path, &[own.clone(), once]).await;
        v.expect(r.path, "the same signature again", got, 401);
        let b64 =
            base64::engine::general_purpose::STANDARD.encode(w.signed_event(&w.editor, r.path));
        let header = ("Authorization", format!("Nostr {b64}"));
        let got = w.status(r.path, &[own, header]).await;
        v.expect(r.path, "an Editor's signed header", got, 101);
    }
    v.done();
}

#[actix_web::test]
async fn a_signature_for_another_site_opens_nothing_whatever_host_is_named() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut v = Verdicts::default();
    for r in ROUTES.iter().filter(|r| r.path != "/ws/presence") {
        let url = format!("https://elsewhere.example{}", r.path);
        for name in ["Host", "X-Forwarded-Host"] {
            let event = World::event(&w.editor, Kind::HttpAuth, "GET", &url, 0);
            let headers = [
                // The default page, allowed whatever the Host.
                ("Origin", "http://localhost:3000".to_string()),
                (name, "elsewhere.example".to_string()),
                World::as_protocol(&event),
            ];
            let got = w.status(r.path, &headers).await;
            v.expect(r.path, &format!("signed for the named {name}"), got, 401);
        }
    }
    // The same over HTTP.
    let event = World::event(
        &w.editor,
        Kind::HttpAuth,
        "GET",
        "https://elsewhere.example/api/auth/nostr/features",
        0,
    );
    let b64 = base64::engine::general_purpose::STANDARD.encode(event);
    let reply = reqwest::Client::new()
        .get(format!("{}/api/auth/nostr/features", w.own_origin()))
        .header("X-Forwarded-Host", "elsewhere.example")
        .header("Authorization", format!("Nostr {b64}"))
        .send()
        .await
        .unwrap();
    v.expect(
        "/api/auth/nostr/features",
        "HTTP",
        reply.status().as_u16(),
        401,
    );
    v.done();
}

#[actix_web::test]
async fn upgrades_are_limited_per_caller() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    for path in ["/wss", "/ws/speech"] {
        let one = std::net::Ipv6Addr::from(uuid::Uuid::new_v4().into_bytes()).to_string();
        let mut limited = false;
        for _ in 0..200 {
            let headers = [("Origin", w.own_origin()), ("X-Real-IP", one.clone())];
            limited |= w.status(path, &headers).await == 429;
        }
        assert!(limited, "{path}");
    }
}

#[actix_web::test]
async fn a_failed_authenticate_frame_on_the_graph_socket_proves_nothing() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let headers = [
        ("Origin", w.own_origin()),
        w.signed_protocol(&w.viewer, "/wss"),
    ];
    let mut ws = w.dial("/wss", &headers).await.unwrap();
    let elsewhere =
        base64::engine::general_purpose::STANDARD.encode(w.signed_event(&w.editor, "/ws/speech"));
    ws.send(M::Text(
        json!({"type": "authenticate", "event": elsewhere}).to_string(),
    ))
    .await
    .unwrap();
    let reply = wait_text(&mut ws, "uthenticat").await;
    assert!(reply.contains("authentication failed"), "{reply}");
}

#[actix_web::test]
async fn the_graph_socket_moves_and_pins_nodes_only_for_those_who_may() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut accepted = Vec::new();
    // Moving and pinning both need the Editor role (ADR-2245).
    for (name, keys, kind) in [
        ("viewer", &w.viewer, "nodeDragStart"),
        ("viewer", &w.viewer, "nodePin"),
        ("editor", &w.editor, "nodeDragStart"),
        ("editor", &w.editor, "nodePin"),
    ] {
        let headers = [("Origin", w.own_origin()), w.signed_protocol(keys, "/wss")];
        let mut ws = w.dial("/wss", &headers).await.unwrap();
        let data = json!({"nodeId": 1, "position": {"x": 1.0, "y": 2.0, "z": 3.0}});
        ws.send(M::Text(json!({"type": kind, "data": data}).to_string()))
            .await
            .unwrap();
        let ack = format!("{kind}Ack");
        let until = tokio::time::Instant::now() + QUIET;
        while let Some(frame) = next_frame(&mut ws, until).await {
            if matches!(&frame, M::Text(t) if t.contains(&ack)) {
                accepted.push((name, kind));
                break;
            }
        }
    }
    assert_eq!(
        accepted,
        [("editor", "nodeDragStart"), ("editor", "nodePin")]
    );
}

/// The room frames (ADR-2260) that `ws` is sent within `wait`, as (type, data).
async fn room_frames(ws: &mut Ws, wait: Duration) -> Vec<(String, Value)> {
    let end = tokio::time::Instant::now() + wait;
    let mut heard = Vec::new();
    while let Some(frame) = next_frame(ws, end).await {
        let M::Text(text) = frame else { continue };
        let Ok(frame) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        match frame["type"].as_str() {
            Some(kind) if kind.starts_with("room") => {
                heard.push((kind.to_owned(), frame["data"].clone()))
            }
            _ => {}
        }
    }
    heard
}

/// The key a room seats is the one that signed the graph socket's upgrade. Somebody without a
/// role may open that socket, and hears only that the room refuses them.
#[actix_web::test]
async fn the_graph_socket_seats_whom_the_room_admits() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let graph = async |keys: &Keys| {
        let headers = [("Origin", w.own_origin()), w.signed_protocol(keys, "/wss")];
        w.dial("/wss", &headers).await.expect("the graph opens")
    };
    let ask = |kind: &str, data: Value| M::Text(json!({"type": kind, "data": data}).to_string());
    let room = "urn:visionclaw:room:sha256-12-deadbeefcafe";
    let short = Duration::from_millis(1500);
    let member = format!("did:nostr:{}", w.viewer.public_key().to_hex());

    let mut editor = graph(&w.editor).await;
    let mut viewer = graph(&w.viewer).await;
    editor
        .send(ask("roomJoin", json!({"room": room})))
        .await
        .unwrap();
    viewer
        .send(ask("roomJoin", json!({"room": room, "name": "Ada"})))
        .await
        .unwrap();
    assert_eq!(room_frames(&mut viewer, short).await[0].0, "roomJoined");
    // Nobody is told of a page that is not in the graph, or that is hidden.
    for page in [99, small_graph::HIDDEN] {
        viewer
            .send(ask("roomState", json!({"selected": page})))
            .await
            .unwrap();
    }

    let mut stranger = graph(&Keys::generate()).await;
    stranger
        .send(ask("roomJoin", json!({"room": room, "did": member})))
        .await
        .unwrap();
    assert_eq!(
        room_frames(&mut stranger, short).await,
        [("roomRefused".into(), json!({"reason": "not_admitted"}))]
    );

    let heard = room_frames(&mut editor, short).await;
    let ada = |selected: Option<u32>| {
        let mut ada = json!({"did": member, "name": "Ada", "surface": "desk"});
        if let Some(page) = selected {
            ada["selected"] = page.into();
        }
        (
            "roomParticipants".to_string(),
            json!({"participants": [ada]}),
        )
    };
    assert_eq!(heard.last(), Some(&ada(None)));
    assert!(!format!("{heard:?}").contains("selected"), "{heard:?}");
    viewer
        .send(ask("roomState", json!({"selected": 1})))
        .await
        .unwrap();
    let heard = room_frames(&mut editor, short).await;
    assert_eq!(heard.last(), Some(&ada(Some(1))));
    drop(viewer);
    let heard = room_frames(&mut editor, short).await;
    assert_eq!(
        heard,
        [("roomParticipants".into(), json!({"participants": []}))]
    );
}

/// The development sign-in only asserts a key. Once a connection has used it, the connection is no
/// longer the person who signed its upgrade, and neither identity is seated.
#[cfg(any(debug_assertions, feature = "dev-auth"))]
#[actix_web::test]
async fn an_asserted_identity_takes_no_seat() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    std::env::set_var("DEV_AUTH_LOOPBACK", "1");
    // In place of the client address `dial` gives, which the development sign-in refuses.
    let headers = [
        ("Origin", w.own_origin()),
        ("X-Real-IP", "127.0.0.1".into()),
        w.signed_protocol(&w.viewer, "/wss"),
    ];
    let socket = w.dial("/wss", &headers).await;
    std::env::remove_var("DEV_AUTH_LOOPBACK");
    let mut socket = socket.expect("the graph opens");

    let asserted = w.editor.public_key().to_hex();
    let frames = [
        json!({"type": "authenticate", "token": "dev-session-token", "pubkey": asserted}),
        json!({"type": "roomJoin", "data": {"room": "urn:visionclaw:room:sha256-12-deadbeefcafe"}}),
    ];
    for frame in frames {
        socket.send(M::Text(frame.to_string())).await.unwrap();
    }
    assert_eq!(
        room_frames(&mut socket, Duration::from_millis(1500)).await,
        [("roomRefused".into(), json!({"reason": "not_admitted"}))]
    );
}

/// A development token proves no key: both sockets sign it in as the same user REST does,
/// whatever key the frame names.
#[cfg(any(debug_assertions, feature = "dev-auth"))]
#[actix_web::test]
async fn the_development_sign_in_is_the_same_user_on_both_sockets() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let named = w.editor.public_key().to_hex();
    for path in ["/wss", "/ws/speech"] {
        std::env::set_var("DEV_AUTH_LOOPBACK", "1");
        let mut headers = vec![
            ("Origin", w.own_origin()),
            ("X-Real-IP", "127.0.0.1".into()),
        ];
        if path == "/wss" {
            headers.push(w.signed_protocol(&w.viewer, path));
        }
        let socket = w.dial(path, &headers).await;
        std::env::remove_var("DEV_AUTH_LOOPBACK");
        let mut socket = socket.expect("the socket opens");
        let frame = json!({"type": "authenticate", "token": "dev-session-token", "pubkey": named});
        socket.send(M::Text(frame.to_string())).await.unwrap();
        let said = wait_text(&mut socket, "authenticate_success").await;
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["pubkey"], "dev-user", "{path}: {said}");
    }
}

#[actix_web::test]
async fn a_login_needs_a_fresh_event_made_for_it() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let url = format!("{}/api/auth/nostr", w.own_origin());
    let elsewhere = "https://elsewhere.example/api/auth/nostr";
    let mut accepted = Vec::new();
    for (case, event) in [
        (
            "a public note",
            World::event(&w.editor, Kind::TextNote, "POST", &url, 0),
        ),
        (
            "an old event",
            World::event(&w.editor, Kind::HttpAuth, "POST", &url, 600),
        ),
        (
            "another site's",
            World::event(&w.editor, Kind::HttpAuth, "POST", elsewhere, 0),
        ),
        (
            "another method's",
            World::event(&w.editor, Kind::HttpAuth, "GET", &url, 0),
        ),
    ] {
        if w.login(&event).await.is_some() {
            accepted.push(case);
        }
    }
    let once = w.login_event(&w.editor);
    assert!(w.login(&once).await.is_some(), "a fresh login event works");
    if w.login(&once).await.is_some() {
        accepted.push("a used event");
    }
    assert!(accepted.is_empty(), "accepted: {accepted:?}");
}

/// `event` respelled three ways that decode to the same bytes: its `id`,
/// `pubkey` or `sig` in upper-case hex.
fn respelled(event: &str) -> Vec<(&'static str, String)> {
    ["id", "pubkey", "sig"]
        .into_iter()
        .map(|field| {
            let mut v: Value = serde_json::from_str(event).unwrap();
            v[field] = v[field].as_str().unwrap().to_ascii_uppercase().into();
            (field, v.to_string())
        })
        .collect()
}

#[actix_web::test]
async fn a_used_event_stays_used_however_it_is_spelled() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut v = Verdicts::default();
    let b64 = |event: &str| base64::engine::general_purpose::STANDARD.encode(event);

    // Every socket, by both carriers.
    for r in ROUTES.iter().filter(|r| r.path != "/ws/presence") {
        let own = ("Origin", w.own_origin());
        let event = w.signed_event(&w.editor, r.path);
        let got = w
            .status(r.path, &[own.clone(), World::as_protocol(&event)])
            .await;
        v.expect(r.path, "first use", got, 101);
        for (field, again) in respelled(&event) {
            let header = ("Authorization", format!("Nostr {}", b64(&again)));
            for (carrier, credential) in
                [("protocol", World::as_protocol(&again)), ("header", header)]
            {
                let got = w.status(r.path, &[own.clone(), credential]).await;
                v.expect(r.path, &format!("{field} respelled, {carrier}"), got, 401);
            }
        }
    }

    // The sign-in frame.
    let event = w.signed_event(&w.editor, "/ws/speech");
    let frame =
        |event: &str| M::Text(json!({"type": "authenticate", "event": b64(event)}).to_string());
    let mut ws = w.unsigned_speech().await;
    ws.send(frame(&event)).await.unwrap();
    wait_text(&mut ws, "authenticate_success").await;
    for (field, again) in respelled(&event) {
        let mut ws = w.unsigned_speech().await;
        ws.send(frame(&again)).await.unwrap();
        let heard = overheard(&mut ws, QUIET).await;
        if heard.iter().any(|t| t.contains("authenticate_success")) {
            v.0.push(format!("/ws/speech: {field} respelled, frame: signed in"));
        }
    }

    // A read and a write over HTTP.
    for (method, path) in [
        ("GET", "/api/auth/nostr/features"),
        ("POST", "/api/auth/nostr/api-keys"),
    ] {
        let url = format!("{}{path}", w.own_origin());
        let send = |event: String| {
            reqwest::Client::new()
                .request(method.parse().unwrap(), &url)
                .header("Authorization", format!("Nostr {}", b64(&event)))
                .header("Content-Type", "application/json")
                .body(if method == "POST" { "{}" } else { "" })
                .send()
        };
        let event = World::event(&w.editor, Kind::HttpAuth, method, &url, 0);
        for (field, fresh) in respelled(&World::event(&w.editor, Kind::HttpAuth, method, &url, 0)) {
            let got = send(fresh).await.unwrap().status().as_u16();
            v.expect(
                path,
                &format!("{method}, {field} respelled, unused"),
                got,
                401,
            );
        }
        let first = send(event.clone()).await.unwrap().status().as_u16();
        if first == 401 || first == 404 {
            v.0.push(format!("{method} {path}: first use: {first}"));
        }
        for (field, again) in respelled(&event) {
            let got = send(again).await.unwrap().status().as_u16();
            v.expect(path, &format!("{method}, {field} respelled"), got, 401);
        }
    }

    // The login.
    let event = w.login_event(&w.editor);
    assert!(w.login(&event).await.is_some(), "a fresh login event works");
    for (field, again) in respelled(&event) {
        if w.login(&again).await.is_some() {
            v.0.push(format!("login: {field} respelled: a session"));
        }
    }
    v.done();
}

/// Without encryption anybody on the network can see a sign-in. The answer to a socket's own
/// challenge is worth nothing to them, even when it never reached the server.
#[actix_web::test]
async fn an_answer_to_a_challenge_signs_in_on_its_own_connection_alone() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut v = Verdicts::default();
    let b64 = |event: &str| base64::engine::general_purpose::STANDARD.encode(event);
    let frame = authenticate;
    let answer = |challenge: &str| w.answer(&w.editor, challenge);

    let mut ws = w.unsigned_speech().await;
    let given = challenge(&mut ws).await;
    assert_eq!(given.len(), 64);
    // Seen on the way, and not yet used.
    let seen = answer(&given);
    let own = ("Origin", w.own_origin());
    let header = ("Authorization", format!("Nostr {}", b64(&seen)));
    for (carrier, credential) in [("protocol", World::as_protocol(&seen)), ("header", header)] {
        let got = w.status("/ws/speech", &[own.clone(), credential]).await;
        v.expect(
            "/ws/speech",
            &format!("the answer as a {carrier}"),
            got,
            401,
        );
    }
    let mut asked_nothing = w.unsigned_speech().await;
    asked_nothing.send(frame(&seen)).await.unwrap();
    wait_text(&mut asked_nothing, "authenticate_error").await;
    let mut asked_too = w.unsigned_speech().await;
    assert_ne!(challenge(&mut asked_too).await, given);
    asked_too.send(frame(&seen)).await.unwrap();
    wait_text(&mut asked_too, "authenticate_error").await;

    // None of which spoils it where it belongs.
    ws.send(frame(&seen)).await.unwrap();
    wait_text(&mut ws, "authenticate_success").await;
    ws.send(frame(&seen)).await.unwrap();
    wait_text(&mut ws, "authenticate_error").await;

    // Whoever asked must answer, and has one try.
    let mut ws = w.unsigned_speech().await;
    let given = challenge(&mut ws).await;
    ws.send(frame(&w.signed_event(&w.editor, "/ws/speech")))
        .await
        .unwrap();
    wait_text(&mut ws, "authenticate_error").await;
    ws.send(frame(&answer(&given))).await.unwrap();
    wait_text(&mut ws, "authenticate_error").await;
    v.done();
}

/// Somebody between a headset without encryption and the server can pass the challenge on and
/// hold the socket themselves. What they hold is good for held speech and nothing else.
#[actix_web::test]
async fn an_answer_to_a_challenge_is_good_for_held_speech_only() {
    let _one = SERIAL.lock().await;
    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    let refused = "held speech only";
    // Every kind the socket knows that is not held speech, and what shows it was taken.
    let kinds = [
        (json!({"type": "tts", "text": "to be said"}), ""),
        (json!({"type": "cancel_tts"}), ""),
        (json!({"type": "stt", "action": "start"}), "stt_started"),
        (json!({"type": "stt", "action": "stop"}), "stt_stopped"),
        (
            json!({"type": "set_ptt", "active": true, "actorDid": AGENT_DID}),
            "",
        ),
        (
            json!({"type": "voice_command", "text": "summarise", "actorDid": AGENT_DID}),
            "needs_confirmation",
        ),
        (
            json!({"type": "task_propose", "id": 7, "agent": u32::MAX, "text": TASK}),
            "agent_gone",
        ),
        (
            json!({"type": "task_confirm", "proposal": "p", "signed": {}}),
            "\"type\":",
        ),
        (
            json!({"type": "task_again", "id": 8, "proposal": "p"}),
            "\"type\":",
        ),
        (json!({"type": "task_cancel", "proposal": "p"}), "\"type\":"),
        (json!({"type": "task_last"}), ""),
        (
            json!({"type": "voice_command", "text": "stop"}),
            "names no agent",
        ),
        (json!({"type": "added_later"}), "Unknown message type"),
        (json!({"type": ["utterance_start"]}), "Unknown message type"),
        (json!({"text": "summarise"}), "Unknown message type"),
    ];

    // An administrator, for whom the most could be done.
    let mut ws = w.speech_by_answer(&w.admin).await;
    ws.send(audio("spawn a coder agent")).await.unwrap();
    for (kind, _) in &kinds {
        ws.send(M::Text(kind.to_string())).await.unwrap();
        let end = tokio::time::Instant::now() + PATIENT;
        let Some(M::Text(said)) = next_frame(&mut ws, end).await else {
            panic!("no answer to {kind}");
        };
        assert!(said.contains(refused), "{kind}: {said}");
    }
    assert_eq!(overheard(&mut ws, QUIET).await, Vec::<String>::new());
    assert!(w.seen.intents.lock().unwrap().is_empty());
    assert!(w.seen.tts_inputs.lock().unwrap().is_empty());
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    assert_eq!(w.seen.tools(), Vec::<String>::new());

    // Held speech works.
    ws.send(M::Text(json!({"type": "utterance_status"}).to_string()))
        .await
        .unwrap();
    // A headset that is offered tasks asks for the last one, and gives voice up when refused.
    wait_text(&mut ws, "\"tasks\":false").await;
    hold(&mut ws, 1, 1, 5).await;
    ws.send(utterance("end", 1)).await.unwrap();
    assert_eq!(settled(&mut ws, 1).await["text"], PHRASES[1]);
    hold(&mut ws, 2, 1, 5).await;
    ws.send(utterance("cancel", 2)).await.unwrap();
    assert_eq!(settled(&mut ws, 2).await["state"], "cancelled");
    assert_eq!(ear.streams.load(Ordering::SeqCst), 1);

    // The same frames on a signed upgrade, as over an encrypted connection. What they set off
    // there is not told to the other socket of the same user.
    let signed = w.signed_protocol(&w.admin, "/ws/speech");
    let mut full = w.open("/ws/speech", signed).await.unwrap();
    wait_text(&mut full, "authenticate_success").await;
    full.send(M::Text(json!({"type": "utterance_status"}).to_string()))
        .await
        .unwrap();
    wait_text(&mut full, "\"tasks\":true").await;
    for (kind, taken) in &kinds {
        full.send(M::Text(kind.to_string())).await.unwrap();
        if !taken.is_empty() {
            wait_text(&mut full, taken).await;
        }
    }
    full.send(M::Text(
        json!({"type": "tts", "text": "for the desk"}).to_string(),
    ))
    .await
    .unwrap();
    full.send(audio("dictated at the desk")).await.unwrap();
    wait_text(&mut full, "dictated at the desk").await;
    let end = tokio::time::Instant::now() + PATIENT;
    while w.seen.tts_inputs.lock().unwrap().is_empty() {
        assert!(tokio::time::Instant::now() < end, "nothing was spoken");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Not even there does a typed command reach its agent, or a task go without a card.
    assert!(w.seen.intents.lock().unwrap().is_empty());
    assert!(w.passed().is_empty());
    let rest = overheard(&mut full, QUIET).await;
    assert!(!rest.iter().any(|t| t.contains(refused)), "{rest:?}");
    assert_eq!(overheard(&mut ws, QUIET).await, Vec::<String>::new());
}

/// A browser session key signs requests for its owner; it may not trade itself
/// for a session, neither the owner's nor one of its own.
#[actix_web::test]
async fn a_session_key_cannot_log_in() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let key = w.bind_session_key(&w.editor, 600).await;
    let marked = w.signed_by_session_key(&key, &w.editor, "POST", "/api/auth/nostr");
    assert_eq!(w.login(&marked).await, None, "for its owner");
    assert_eq!(w.login(&w.login_event(&key)).await, None, "for itself");
    assert!(w.login(&w.login_event(&w.editor)).await.is_some());
}

/// A pod request signed by `keys`, and its answer.
async fn pod(w: &World, keys: &Keys, method: &str, path: &str, body: &str) -> (u16, String) {
    let url = format!("{}{path}", w.own_origin());
    let event = World::event(keys, Kind::HttpAuth, method, &url, 0);
    pod_with(w, &event, method, path, body).await
}

async fn pod_with(w: &World, event: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    let reply = reqwest::Client::new()
        .request(method.parse().unwrap(), format!("{}{path}", w.own_origin()))
        .header("Authorization", as_header(event))
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .unwrap();
    (reply.status().as_u16(), reply.text().await.unwrap())
}

/// The path of the pod of `keys`, made if it is not there.
async fn own_pod(w: &World, keys: &Keys) -> String {
    let (code, said) = pod(w, keys, "POST", "/api/solid/pods/init-nip98", "").await;
    assert!(matches!(code, 200 | 201), "{code}: {said}");
    format!("/api/solid/{}", keys.public_key().to_bech32().unwrap())
}

/// The gate in front of `/api` uses the signature up; the pod acts for whoever
/// the gate found, and a signature still counts once.
#[actix_web::test]
async fn a_signed_pod_request_acts_for_its_signer_once() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    for path in ["/api/solid/pods", "/api/solid/pods/init"] {
        let (code, said) = pod(&w, &w.editor, "POST", path, "{}").await;
        assert!(matches!(code, 200 | 201), "{path}: {code}: {said}");
    }
    let home = own_pod(&w, &w.editor).await;
    let note = format!("{home}/preferences/note.json");
    let (code, said) = pod(&w, &w.editor, "PUT", &note, r#"{"a":1}"#).await;
    assert!(matches!(code, 200 | 201 | 204), "{code}: {said}");
    let (code, said) = pod(&w, &w.editor, "GET", &note, "").await;
    assert_eq!((code, said.as_str()), (200, r#"{"a":1}"#));

    // Used once, on a request that changes something.
    let url = format!("{}{note}", w.own_origin());
    let once = World::event(&w.editor, Kind::HttpAuth, "PUT", &url, 0);
    let (code, _) = pod_with(&w, &once, "PUT", &note, "2").await;
    assert!(matches!(code, 200 | 201 | 204), "{code}");
    let (code, _) = pod_with(&w, &once, "PUT", &note, "3").await;
    assert_eq!(code, 401, "the same signature again");

    // Somebody else, and a session key even for its owner.
    let (code, _) = pod(&w, &w.other_editor, "PUT", &note, "4").await;
    assert_eq!(code, 403, "another account");
    let session = w.bind_session_key(&w.editor, 600).await;
    let event = w.signed_by_session_key(&session, &w.editor, "PUT", &note);
    let (code, _) = pod_with(&w, &event, "PUT", &note, "5").await;
    assert!(matches!(code, 401 | 403), "a session key: {code}");
    assert_eq!(pod(&w, &w.editor, "GET", &note, "").await.1, "2");
}

/// `method path` on a pod, with these headers besides the signature.
async fn pod_ask(w: &World, keys: &Keys, method: &str, path: &str, more: &[(&str, &str)]) -> u16 {
    let url = format!("{}{path}", w.own_origin());
    let event = World::event(keys, Kind::HttpAuth, method, &url, 0);
    let mut ask = reqwest::Client::new()
        .request(method.parse().unwrap(), url)
        .header("Authorization", as_header(&event))
        .body("written by the caller");
    for (name, value) in more {
        ask = ask.header(*name, *value);
    }
    ask.send().await.unwrap().status().as_u16()
}

/// Every file and folder in the pod store, by its path from the root.
fn stored(w: &World) -> Vec<String> {
    fn walk(root: &std::path::Path, dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            found.push(name);
            if path.is_dir() {
                walk(root, &path, found);
            }
        }
    }
    let (root, mut found) = (w._data.path().join("solid"), Vec::new());
    walk(&root, &root, &mut found);
    found.sort();
    found
}

#[actix_web::test]
async fn making_a_pod_writes_nothing_outside_it() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let before = stored(&w);
    own_pod(&w, &w.editor).await;
    let npub = w.editor.public_key().to_bech32().unwrap();
    let made: Vec<_> = stored(&w)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    let (own, outside): (Vec<_>, Vec<_>) = made
        .iter()
        .partition(|p| **p == npub || p.starts_with(&format!("{npub}/")));
    assert!(outside.is_empty(), "{outside:?}");
    for part in [
        ".acl",
        "profile/card",
        "ontology/contributions",
        "ontology/proposals",
        "ontology/annotations",
        "preferences",
        "inbox",
    ] {
        assert!(own.contains(&&format!("{npub}/{part}")), "{part}: {own:?}");
    }
}

/// Having a pod gives no say over the rest of the store: not over what the
/// operator keeps there, nor over the name of a pod still to be made.
#[actix_web::test]
async fn a_pods_owner_rules_that_pod_alone() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let own = own_pod(&w, &w.editor).await;
    let store = w._data.path().join("solid");
    std::fs::create_dir_all(store.join("public")).unwrap();
    std::fs::write(store.join("public/notice"), "the operator's").unwrap();

    let theirs = format!(
        "/api/solid/{}",
        w.other_editor.public_key().to_bech32().unwrap()
    );
    for path in [
        "/api/solid/.acl".to_string(),
        "/api/solid/notice".into(),
        "/api/solid/public/notice".into(),
        "/api/solid/public/.acl".into(),
        format!("{theirs}/.acl"),
        format!("{theirs}/profile/card"),
    ] {
        for method in ["GET", "PUT", "PATCH", "DELETE"] {
            let more = [("Content-Type", "text/n3")];
            let code = pod_ask(&w, &w.editor, method, &path, &more).await;
            assert_eq!(code, 403, "{method} {path}");
        }
    }
    let code = pod_ask(&w, &w.editor, "POST", "/api/solid/", &[("Slug", "x")]).await;
    assert_eq!(code, 403, "POST to the root");
    let notice = std::fs::read_to_string(store.join("public/notice")).unwrap();
    assert_eq!(notice, "the operator's");

    // The name is still there for the one it belongs to, and only for them.
    assert_eq!(own_pod(&w, &w.other_editor).await, theirs);
    for (keys, home, want) in [
        (&w.other_editor, &theirs, 201),
        (&w.editor, &theirs, 403),
        (&w.editor, &own, 201),
        (&w.other_editor, &own, 403),
    ] {
        let code = pod_ask(&w, keys, "PUT", &format!("{home}/preferences/a"), &[]).await;
        assert_eq!(code, want, "{home}");
    }
}

/// An earlier release wrote a rule at the root each time a pod was made.
#[actix_web::test]
async fn a_rule_at_the_root_is_reported_at_every_start() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let complaints = || {
        let log = LOGGED.lock().unwrap();
        let about = |l: &&String| l.starts_with("ERROR") && l.contains("root-access-rule");
        log.iter().filter(about).cloned().collect::<Vec<_>>()
    };
    own_pod(&w, &w.editor).await;
    handlers::init_solid_state().await;
    assert_eq!(
        complaints(),
        Vec::<String>::new(),
        "a store of this release"
    );
    let rule = json!({"@graph": [grant(&w.editor, &["Read", "Write", "Control"])]});
    let at = w._data.path().join("solid/.acl");
    std::fs::write(&at, rule.to_string()).unwrap();
    for _ in 0..2 {
        LOGGED.lock().unwrap().clear();
        handlers::init_solid_state().await;
        let said = complaints();
        assert_eq!(said.len(), 1, "{said:?}");
        let who = format!("{}: Read, Write, Control", w.editor.public_key().to_hex());
        assert!(said[0].contains(&who), "{said:?}");
    }
    assert!(at.exists(), "the server leaves it to the operator");
}

/// The `Link` header that asks for a folder.
const CONTAINER: &str = "<http://www.w3.org/ns/ldp#BasicContainer>; rel=\"type\"";

/// One rule of an access document: `modes` on a folder and what is in it.
fn grant(keys: &Keys, modes: &[&str]) -> Value {
    let modes: Vec<_> = modes
        .iter()
        .map(|m| json!({"@id": format!("acl:{m}")}))
        .collect();
    json!({
        "@id": format!("#{}", uuid::Uuid::new_v4()),
        "@type": "acl:Authorization",
        "acl:agent": {"@id": format!("did:nostr:{}", keys.public_key().to_hex())},
        "acl:accessTo": {"@id": "./"},
        "acl:default": {"@id": "./"},
        "acl:mode": modes,
    })
}

/// Reading or writing the document that says who may do what takes Control of
/// what it speaks for (WAC), however the request spells its name.
#[actix_web::test]
async fn an_access_document_needs_control() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let home = own_pod(&w, &w.editor).await;
    let shared = format!("{home}/shared");
    let rules = json!({"@graph": [
        grant(&w.editor, &["Read", "Write", "Control"]),
        grant(&w.other_editor, &["Write"]),
        grant(&w.admin, &["Read", "Write"]),
    ]})
    .to_string();
    let rule = format!("{shared}/.acl");
    let (code, said) = pod(&w, &w.editor, "PUT", &rule, &rules).await;
    assert_eq!(code, 201, "{said}");
    let before = stored(&w);

    let names = [
        ".acl",
        ".ACL",
        ".Acl",
        "%2Eacl",
        ".%61cl",
        "%2e%41%43%4c",
        "/.acl",
        ".acl/",
        "note.acl",
        "note.aCl",
        ".meta",
        "note.meta",
        "note.META",
    ];
    for guest in [&w.other_editor, &w.admin] {
        for name in names {
            for method in ["GET", "HEAD", "PUT", "PATCH", "DELETE"] {
                let more = [("Content-Type", "text/n3")];
                let path = format!("{shared}/{name}");
                let code = pod_ask(&w, guest, method, &path, &more).await;
                assert_eq!(code, 403, "{method} {name}");
            }
        }
        for slug in [".acl", ".ACL", "note.acl", ".meta", "note.Meta"] {
            let code = pod_ask(&w, guest, "POST", &format!("{shared}/"), &[("Slug", slug)]).await;
            assert_eq!(code, 403, "POST {slug}");
        }
        let there = [("Destination", rule.as_str())];
        for method in ["COPY", "MOVE"] {
            let code = pod_ask(&w, guest, method, &format!("{shared}/x"), &there).await;
            assert!(code >= 400, "{method}: {code}");
        }
    }
    assert_eq!(stored(&w), before);
    assert_eq!(
        pod(&w, &w.editor, "GET", &rule, "").await,
        (200, rules.clone())
    );

    // What they were given still works, as does everything for the owner.
    let note = format!("{shared}/note");
    assert_eq!(pod_ask(&w, &w.other_editor, "PUT", &note, &[]).await, 201);
    assert_eq!(pod_ask(&w, &w.other_editor, "GET", &note, &[]).await, 403);
    assert_eq!(pod_ask(&w, &w.admin, "GET", &note, &[]).await, 200);
    let own = format!("{note}.acl");
    for (method, body, want) in [
        ("PUT", "no rules", 422),
        ("PUT", "{}", 422),
        ("PUT", rules.as_str(), 201),
        ("HEAD", "", 200),
        ("GET", "", 200),
        ("PUT", rules.as_str(), 201),
        ("DELETE", "", 204),
    ] {
        let (code, said) = pod(&w, &w.editor, method, &own, body).await;
        assert_eq!(code, want, "the owner: {method} {body}: {said}");
    }
    let slug = [("Slug", "note.meta")];
    let code = pod_ask(&w, &w.editor, "POST", &format!("{shared}/"), &slug).await;
    assert_eq!(code, 201, "the owner: POST");
    let slug = [("Slug", "note.acl")];
    let code = pod_ask(&w, &w.editor, "POST", &format!("{shared}/"), &slug).await;
    assert_eq!(code, 422, "the owner: POST of what holds no rules");
    let patch = [("Content-Type", "application/sparql-update")];
    let code = pod_ask(&w, &w.editor, "PATCH", &rule, &patch).await;
    assert_eq!(code, 409, "the owner: PATCH of what is not N-Triples");
    let (code, _) = pod(&w, &w.editor, "GET", &rule, "").await;
    assert_eq!(code, 200, "the owner still controls the folder");
}

/// Append adds: a name already taken is a hint the server does not follow.
#[actix_web::test]
async fn adding_to_a_folder_replaces_nothing_without_write() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let inbox = format!("{}/inbox/", own_pod(&w, &w.editor).await);
    let rules = json!({"@graph": [
        grant(&w.editor, &["Read", "Write", "Control"]),
        grant(&w.other_editor, &["Append"]),
    ]});
    let rule = format!("{inbox}.acl");
    let (code, _) = pod(&w, &w.editor, "PUT", &rule, &rules.to_string()).await;
    assert_eq!(code, 201);
    let first = format!("{inbox}first");
    assert_eq!(pod(&w, &w.editor, "PUT", &first, "kept").await.0, 201);
    for slug in ["first", "second"] {
        let code = pod_ask(&w, &w.other_editor, "POST", &inbox, &[("Slug", slug)]).await;
        assert_eq!(code, 201, "{slug}");
    }
    assert_eq!(pod(&w, &w.editor, "GET", &first, "").await.1, "kept");
    let second = pod(&w, &w.editor, "GET", &format!("{inbox}second"), "").await;
    assert_eq!(second, (200, "written by the caller".into()));
}

/// A folder's own rule holds however the request names the folder: with its
/// trailing slash, without it, or in another spelling.
#[actix_web::test]
async fn a_folders_own_rule_holds_however_it_is_named() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let (owner, guest) = (&w.editor, &w.other_editor);
    let shared = format!("{}/box", own_pod(&w, owner).await);
    let own = || grant(owner, &["Read", "Write", "Control"]);
    let closed = json!({"@graph": [own()]}).to_string();
    let open = json!({"@graph": [own(), grant(guest, &["Read", "Write"])]}).to_string();
    for (name, body) in [
        (".acl", &open),
        ("inner/.acl", &closed),
        ("inner/kept", &closed),
        ("plain/kept", &closed),
        ("file", &closed),
        ("file.acl", &closed),
        ("note", &closed),
    ] {
        let (code, said) = pod(&w, owner, "PUT", &format!("{shared}/{name}"), body).await;
        assert_eq!(code, 201, "{name}: {said}");
    }
    let before = stored(&w);
    let slug = [("Slug", "added"), ("Content-Type", "text/n3")];
    for name in [
        "inner", "inner/", "/inner", "inner//", "%69nner", "inn%65r/", "inner%2F", "%2Finner",
        "file", "file/", "/file", "%66ile",
    ] {
        for method in ["POST", "GET", "HEAD", "PUT", "PATCH", "DELETE"] {
            let code = pod_ask(&w, guest, method, &format!("{shared}/{name}"), &slug).await;
            assert_eq!(code, 403, "{method} {name}");
        }
        let folder = [("Slug", "added"), ("Link", CONTAINER)];
        for method in ["POST", "PUT"] {
            let code = pod_ask(&w, guest, method, &format!("{shared}/{name}"), &folder).await;
            assert_eq!(code, 403, "{method} a folder: {name}");
        }
    }
    assert_eq!(stored(&w), before);

    // Another case is another name on this disk, or the same closed folder.
    for name in ["INNER", "Inner/", "FILE"] {
        for method in ["POST", "GET", "HEAD", "PUT", "PATCH", "DELETE"] {
            pod_ask(&w, guest, method, &format!("{shared}/{name}"), &slug).await;
        }
    }
    for (name, holds) in [("inner/", vec![".acl", "kept"]), ("plain/", vec!["kept"])] {
        let (code, listing) = pod(&w, owner, "GET", &format!("{shared}/{name}"), "").await;
        assert_eq!(code, 200, "{name}");
        assert!(!listing.contains("added"), "{name}: {listing}");
        assert!(holds.iter().all(|h| listing.contains(h)), "{listing}");
    }

    // A file takes no additions, and is judged by its own rule, not as a folder.
    for (keys, name) in [(owner, "file"), (owner, "file/"), (guest, "note")] {
        let code = pod_ask(&w, keys, "POST", &format!("{shared}/{name}"), &slug).await;
        assert_eq!(code, 405, "POST {name}");
        let (_, kept) = pod(
            &w,
            owner,
            "GET",
            &format!("{shared}/{}", name.trim_end_matches('/')),
            "",
        )
        .await;
        assert_eq!(kept, closed, "{name}");
    }
    // Whoever may add still can, with or without the slash.
    for (keys, name) in [
        (owner, "inner"),
        (owner, "inner/"),
        (guest, "plain"),
        (guest, "new"),
    ] {
        let code = pod_ask(&w, keys, "POST", &format!("{shared}/{name}"), &slug).await;
        assert_eq!(code, 201, "POST {name}");
        let added = format!("{shared}/{}/added", name.trim_end_matches('/'));
        let said = pod(&w, owner, "GET", &added, "").await;
        assert_eq!(said, (200, "written by the caller".into()), "{added}");
    }
}

/// An earlier release's rule at the root reaches no pod that has a rule.
#[actix_web::test]
async fn a_rule_at_the_root_adds_nothing_to_a_pod() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let home = own_pod(&w, &w.editor).await;
    let rule = json!({"@graph": [grant(&w.other_editor, &["Read", "Write", "Control"])]});
    std::fs::write(w._data.path().join("solid/.acl"), rule.to_string()).unwrap();
    let before = stored(&w);
    for path in [
        home.clone(),
        format!("{home}/"),
        home.replace("npub1", "%6Epub1"),
    ] {
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            let more = [("Slug", "added"), ("Content-Type", "text/n3")];
            let code = pod_ask(&w, &w.other_editor, method, &path, &more).await;
            assert_eq!(code, 403, "{method} {path}");
        }
    }
    assert_eq!(stored(&w), before);
}

/// Being told that a folder changed takes the right to read that folder.
#[actix_web::test]
async fn a_folder_is_watched_under_its_own_rule() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let shared = format!("{}/box", own_pod(&w, &w.editor).await);
    let own = || grant(&w.editor, &["Read", "Write", "Control"]);
    for (name, rules) in [
        (".acl", vec![own(), grant(&w.other_editor, &["Read"])]),
        ("inner/.acl", vec![own()]),
    ] {
        let rules = json!({"@graph": rules}).to_string();
        let (code, _) = pod(&w, &w.editor, "PUT", &format!("{shared}/{name}"), &rules).await;
        assert_eq!(code, 201);
    }
    let path = "/api/solid/.notifications";
    let signed = w.signed_protocol(&w.other_editor, path);
    let mut guest = w.open(path, signed).await.unwrap();
    assert!(line(&mut guest).await.is_some(), "the greeting");
    for name in ["inner/", "inner", "%69nner", "/inner"] {
        let uri = format!("{shared}/{name}");
        guest.send(M::Text(format!("sub {uri}"))).await.unwrap();
        assert_eq!(line(&mut guest).await, Some(format!("err {uri} forbidden")));
    }
}

/// A rule that is there and cannot be read lets nobody in: the one above it
/// does not take its place.
#[actix_web::test]
async fn a_rule_that_cannot_be_read_is_not_an_absent_one() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let shared = format!("{}/box", own_pod(&w, &w.editor).await);
    let rules = json!({"@graph": [
        grant(&w.editor, &["Read", "Write", "Control"]),
        grant(&w.other_editor, &["Read", "Write"]),
    ]});
    for (name, body) in [(".acl", rules.to_string()), ("inner/note", "kept".into())] {
        let (code, _) = pod(&w, &w.editor, "PUT", &format!("{shared}/{name}"), &body).await;
        assert_eq!(code, 201);
    }
    // A link out of the store is not followed, so reading it fails.
    let npub = w.editor.public_key().to_bech32().unwrap();
    let outside = w._data.path().join("outside");
    std::fs::write(&outside, "elsewhere").unwrap();
    let at = w
        ._data
        .path()
        .join("solid")
        .join(npub)
        .join("box/inner/.acl");
    std::os::unix::fs::symlink(&outside, at).unwrap();
    for method in ["GET", "PUT", "PATCH", "DELETE"] {
        let path = format!("{shared}/inner/note");
        let more = [("Content-Type", "text/n3")];
        let code = pod_ask(&w, &w.other_editor, method, &path, &more).await;
        assert_eq!(code, 403, "{method}");
    }
}

/// `PATCH` as SPARQL, and its answer.
async fn patch(w: &World, keys: &Keys, path: &str, update: &str) -> (u16, String) {
    let url = format!("{}{path}", w.own_origin());
    let event = World::event(keys, Kind::HttpAuth, "PATCH", &url, 0);
    let reply = reqwest::Client::new()
        .patch(url)
        .header("Authorization", as_header(&event))
        .header("Content-Type", "application/sparql-update")
        .body(update.to_string())
        .send()
        .await
        .unwrap();
    (reply.status().as_u16(), reply.text().await.unwrap())
}

/// A patch changes what a document says; one the server cannot read stays as it
/// is, and nothing is stored.
#[actix_web::test]
async fn a_patch_never_replaces_what_it_cannot_read() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let home = own_pod(&w, &w.editor).await;
    let add = r#"INSERT DATA { <http://e/s> <http://e/p> "new" . }"#;
    let acl = "http://www.w3.org/ns/auth/acl#";
    let a_reader = format!(
        "INSERT DATA {{ <http://e/#r> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <{acl}Authorization> . \
         <http://e/#r> <{acl}agent> <did:nostr:{}> . <http://e/#r> <{acl}accessTo> <http://e/> . \
         <http://e/#r> <{acl}default> <http://e/> . <http://e/#r> <{acl}mode> <{acl}Read> . }}",
        w.other_editor.public_key().to_hex()
    );
    // The rule the server itself wrote, and the owner still rules.
    let rule = format!("{home}/.acl");
    let (_, rules) = pod(&w, &w.editor, "GET", &rule, "").await;
    let (code, said) = patch(&w, &w.editor, &rule, &a_reader).await;
    assert_eq!(code, 409, "{said}");
    assert_eq!(
        pod(&w, &w.editor, "GET", &rule, "").await,
        (200, rules.clone())
    );
    assert_eq!(pod(&w, &w.editor, "PUT", &rule, &rules).await.0, 201);

    let root = w._data.path().join("solid");
    let npub = w.editor.public_key().to_bech32().unwrap();
    let triple = "<http://e/s> <http://e/p> \"";
    for (name, body) in [
        ("json", br#"{"a": 1}"#.to_vec()),
        (
            "turtle",
            b"@prefix e: <http://e/> .\ne:s e:p 1 ; e:q 2 .".to_vec(),
        ),
        ("text", b"plain words".to_vec()),
        (
            "part",
            format!("{triple}old\" .\nnot a triple\n").into_bytes(),
        ),
        ("latin1", [triple.as_bytes(), b"caf\xe9\" .\n"].concat()),
    ] {
        let at = root.join(&npub).join("preferences").join(name);
        std::fs::write(&at, &body).unwrap();
        let path = format!("{home}/preferences/{name}");
        let (code, said) = patch(&w, &w.editor, &path, add).await;
        assert_eq!(code, 409, "{name}: {said}");
        assert_eq!(std::fs::read(&at).unwrap(), body, "{name}");
    }

    // One it can read keeps what it said, and one that is not there is made.
    let path = format!("{home}/preferences/triples");
    let old = format!("{triple}old\" .\n");
    assert_eq!(pod(&w, &w.editor, "PUT", &path, &old).await.0, 201);
    assert_eq!(patch(&w, &w.editor, &path, add).await.0, 200);
    let (_, now) = pod(&w, &w.editor, "GET", &path, "").await;
    assert!(now.contains("\"old\"") && now.contains("\"new\""), "{now}");
    let absent = format!("{home}/preferences/absent");
    assert_eq!(patch(&w, &w.editor, &absent, add).await.0, 201);

    // A rule kept as triples can be patched, but not until none is left.
    let rule = format!("{home}/inbox/note.acl");
    let owned: String = [
        (
            &"http://www.w3.org/1999/02/22-rdf-syntax-ns#type".to_string(),
            format!("{acl}Authorization"),
        ),
        (
            &format!("{acl}agent"),
            format!("did:nostr:{}", w.editor.public_key().to_hex()),
        ),
        (&format!("{acl}accessTo"), "./".to_string()),
        (&format!("{acl}default"), "./".to_string()),
        (&format!("{acl}mode"), format!("{acl}Control")),
        (&format!("{acl}mode"), format!("{acl}Read")),
    ]
    .map(|(what, value)| format!("<http://e/#own> <{what}> <{value}> .\n"))
    .concat();
    let (code, said) = pod(&w, &w.editor, "PUT", &rule, &owned).await;
    assert_eq!(code, 201, "{said}");
    let (code, said) = patch(&w, &w.editor, &rule, "DELETE WHERE { ?s ?p ?o }").await;
    assert_eq!(code, 422, "{said}");
    assert_eq!(pod(&w, &w.editor, "GET", &rule, "").await, (200, owned));
    let (code, said) = patch(&w, &w.editor, &rule, &a_reader).await;
    assert_eq!(code, 200, "{said}");
    let (code, now) = pod(&w, &w.editor, "GET", &rule, "").await;
    assert_eq!(code, 200, "the owner still controls it");
    let guest = w.other_editor.public_key().to_hex();
    assert!(now.contains("#own>") && now.contains(&guest), "{now}");
}

/// `If-None-Match: *` means "only if there is none"; a document that is there
/// and cannot be read is not none.
#[actix_web::test]
async fn a_document_that_cannot_be_read_is_not_an_absent_one() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let home = own_pod(&w, &w.editor).await;
    let npub = w.editor.public_key().to_bech32().unwrap();
    let outside = w._data.path().join("outside");
    std::fs::write(&outside, "elsewhere").unwrap();
    let at = w._data.path().join("solid").join(npub).join("inbox/link");
    std::os::unix::fs::symlink(&outside, &at).unwrap();
    let there = || {
        std::fs::symlink_metadata(&at)
            .unwrap()
            .file_type()
            .is_symlink()
    };
    let path = format!("{home}/inbox/link");
    let code = pod_ask(&w, &w.editor, "PUT", &path, &[("If-None-Match", "*")]).await;
    assert_eq!((code, there()), (500, true), "PUT");
    let (code, _) = patch(
        &w,
        &w.editor,
        &path,
        "INSERT DATA { <http://e/s> <http://e/p> 1 . }",
    )
    .await;
    assert_eq!((code, there()), (500, true), "PATCH");
}

/// `solid-0.1`: one line of text to a frame.
async fn line(ws: &mut Ws) -> Option<String> {
    let end = tokio::time::Instant::now() + QUIET;
    loop {
        if let M::Text(t) = next_frame(ws, end).await? {
            return Some(t);
        }
    }
}

#[actix_web::test]
async fn pod_notifications_name_what_changed_to_those_who_may_read_it() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let home = own_pod(&w, &w.editor).await;
    let (note, folder) = (
        format!("{home}/preferences/n%20ote.json"),
        format!("{}{home}/preferences/", w.own_origin()),
    );
    let path = "/api/solid/.notifications";
    let mut own = w
        .open(path, w.signed_protocol(&w.editor, path))
        .await
        .unwrap();
    let mut other = w
        .open(path, w.signed_protocol(&w.other_editor, path))
        .await
        .unwrap();
    for ws in [&mut own, &mut other] {
        assert_eq!(line(ws).await.as_deref(), Some("protocol solid-0.1"));
        for uri in [&note, &folder] {
            ws.send(M::Text(format!("sub {uri}"))).await.unwrap();
        }
    }
    for uri in [&note, &folder] {
        assert_eq!(line(&mut own).await, Some(format!("ack {uri}")));
        assert_eq!(line(&mut other).await, Some(format!("err {uri} forbidden")));
    }

    for method in ["PUT", "DELETE"] {
        let (code, said) = pod(&w, &w.editor, method, &note, "1").await;
        assert!(code < 300, "{method}: {code}: {said}");
        let mut heard = [line(&mut own).await, line(&mut own).await];
        heard.sort();
        let mut want = [Some(format!("pub {note}")), Some(format!("pub {folder}"))];
        want.sort();
        assert_eq!(heard, want, "{method}");
    }
    own.send(M::Text(format!("unsub {folder}"))).await.unwrap();
    own.send(M::Text(format!("unsub {note}"))).await.unwrap();
    // An answer to this shows that both were read.
    own.send(M::Text("sub https://pod.example/x".into()))
        .await
        .unwrap();
    let elsewhere = "err https://pod.example/x forbidden";
    assert_eq!(line(&mut own).await.as_deref(), Some(elsewhere));
    pod(&w, &w.editor, "PUT", &note, "2").await;
    assert_eq!(line(&mut own).await, None, "after unsub");
    assert_eq!(line(&mut other).await, None, "another account");
}

#[actix_web::test]
async fn a_pod_socket_watches_a_hundred_addresses_and_no_endless_one() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let home = own_pod(&w, &w.editor).await;
    let path = "/api/solid/.notifications";
    let signed = w.signed_protocol(&w.editor, path);
    let mut ws = w.open(path, signed).await.unwrap();
    assert!(line(&mut ws).await.is_some(), "the greeting");
    let long = format!("sub {home}/{}", "x".repeat(2048));
    ws.send(M::Text(long)).await.unwrap();
    assert_eq!(line(&mut ws).await.as_deref(), Some("err uri too long"));
    for n in 0..100 {
        ws.send(M::Text(format!("sub {home}/{n}"))).await.unwrap();
        assert_eq!(line(&mut ws).await, Some(format!("ack {home}/{n}")));
    }
    let full = "err subscription limit reached";
    for (uri, answer) in [
        (format!("{home}/100"), full.to_string()),
        (format!("{home}/99"), format!("ack {home}/99")),
    ] {
        ws.send(M::Text(format!("sub {uri}"))).await.unwrap();
        assert_eq!(line(&mut ws).await, Some(answer), "{uri}");
    }
}

/// A subscription gives no right to later changes: the rules are read again for
/// each.
#[actix_web::test]
async fn a_guest_taken_off_a_folder_hears_no_more_of_it() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let shared = format!("{}/shared/", own_pod(&w, &w.editor).await);
    let (rule, note) = (format!("{shared}.acl"), format!("{shared}note"));
    let own = || grant(&w.editor, &["Read", "Write", "Control"]);
    let with_guest = json!({"@graph": [own(), grant(&w.other_editor, &["Read"])]});
    let (code, _) = pod(&w, &w.editor, "PUT", &rule, &with_guest.to_string()).await;
    assert_eq!(code, 201);

    let path = "/api/solid/.notifications";
    let signed = w.signed_protocol(&w.other_editor, path);
    let mut guest = w.open(path, signed).await.unwrap();
    assert!(line(&mut guest).await.is_some(), "the greeting");
    guest.send(M::Text(format!("sub {shared}"))).await.unwrap();
    assert_eq!(line(&mut guest).await, Some(format!("ack {shared}")));
    assert_eq!(pod(&w, &w.editor, "PUT", &note, "1").await.0, 201);
    assert_eq!(line(&mut guest).await, Some(format!("pub {shared}")));

    let alone = json!({"@graph": [own()]}).to_string();
    let (code, _) = pod(&w, &w.editor, "PUT", &rule, &alone).await;
    assert_eq!(code, 201);
    for body in ["2", "3"] {
        assert_eq!(pod(&w, &w.editor, "PUT", &note, body).await.0, 201);
    }
    assert_eq!(line(&mut guest).await, None);
}

/// A pod acts for an account's own signer. Whoever signs in with a session key
/// is nobody in particular there, and nobody is let in unless
/// `SOLID_ALLOW_ANONYMOUS` says so, and then only to what is public.
#[actix_web::test]
async fn a_session_key_subscribes_as_nobody_in_particular() {
    let _one = SERIAL.lock().await;
    for allowed in [false, true] {
        std::env::set_var("SOLID_ALLOW_ANONYMOUS", allowed.to_string());
        let w = World::start().await;
        std::env::remove_var("SOLID_ALLOW_ANONYMOUS");
        // Everyone may read the folder of a pod itself, but nothing in it.
        let home = own_pod(&w, &w.editor).await;
        let (public, private) = (format!("{home}/"), format!("{home}/preferences/"));
        let path = "/api/solid/.notifications";
        let key = w.bind_session_key(&w.editor, 600).await;
        let event = w.signed_by_session_key(&key, &w.editor, "GET", path);
        let mut ws = w.open(path, World::as_protocol(&event)).await.unwrap();
        assert!(line(&mut ws).await.is_some(), "the greeting");
        for uri in [&private, &public] {
            ws.send(M::Text(format!("sub {uri}"))).await.unwrap();
        }
        assert_eq!(
            line(&mut ws).await,
            Some(format!("err {private} forbidden"))
        );
        let answer = if allowed {
            format!("ack {public}")
        } else {
            format!("err {public} forbidden")
        };
        assert_eq!(line(&mut ws).await, Some(answer), "anonymous: {allowed}");
    }
}

#[actix_web::test]
async fn pod_subscriptions_leave_no_client_text_in_the_log() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let path = "/api/solid/.notifications";
    let mut ws = w
        .open(path, w.signed_protocol(&w.editor, path))
        .await
        .unwrap();
    let home = own_pod(&w, &w.editor).await;
    let own = format!("sub {home}/marked-by-the-client");
    ws.send(M::Text(own)).await.unwrap();
    wait_text(&mut ws, "ack").await;
    let text = "https://pod.example/x\n[ERROR] marked-by-the-client";
    for kind in ["sub", "unsub", "ack", "marked-by-the-client"] {
        ws.send(M::Text(format!("{kind} {text}"))).await.unwrap();
    }
    ws.send(M::Text("marked-by-the-client".into()))
        .await
        .unwrap();
    ws.send(M::Close(Some(CloseFrame {
        code: 1000.into(),
        reason: "marked-by-the-client".into(),
    })))
    .await
    .unwrap();
    assert!(ends(&mut ws, PATIENT).await);
    let log = LOGGED.lock().unwrap().clone();
    let marked: Vec<_> = log.iter().filter(|l| l.contains("marked-by")).collect();
    assert!(marked.is_empty(), "{marked:#?}");
    let user = w.editor.public_key().to_hex();
    let named = log
        .iter()
        .filter(|l| l.contains("subscri") && l.contains(&user));
    assert!(named.count() >= 2, "the log says who subscribed");
}

// ---- 6. An open socket follows its caller's standing ------------------------

/// How soon an idle socket must notice: the server looks every five seconds.
const NOTICED: Duration = Duration::from_secs(15);
/// How soon a socket ends after a change that is announced, on a busy machine.
/// Less than the five seconds after which the server looks anyway.
const AT_ONCE: Duration = Duration::from_secs(3);
/// Long enough for it to have looked twice.
const LOOKED_TWICE: Duration = Duration::from_secs(12);

#[actix_web::test]
async fn a_socket_closes_when_its_caller_loses_the_role_it_needs() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let hex = w.editor.public_key().to_hex();
    let mut wrong = Vec::new();
    for path in ["/ws/mcp-relay", "/wss/agent-events", "/ws/client-messages"] {
        for speaks in [true, false] {
            w.roles.set(&hex, UserRole::Editor, None).await.unwrap();
            let signed = w.signed_protocol(&w.editor, path);
            let mut ws = w.open(path, signed).await.expect("an Editor may open it");
            let relay = path == "/ws/mcp-relay";
            if relay && speaks {
                // Text sent before the orchestrator answers is not passed on.
                let end = tokio::time::Instant::now() + PATIENT;
                while w.seen.relayed.lock().unwrap().is_empty() {
                    assert!(tokio::time::Instant::now() < end, "nothing is relayed");
                    ws.send(M::Text("while an Editor".into())).await.unwrap();
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
            w.roles.set(&hex, UserRole::Viewer, None).await.unwrap();
            if speaks {
                let _ = ws.send(M::Text("after the demotion".into())).await;
            }
            if !ends(&mut ws, AT_ONCE).await {
                wrong.push(format!("{path} stays open, speaks: {speaks}"));
            }
        }
    }
    let relayed = w.seen.relayed.lock().unwrap().clone();
    if relayed.iter().any(|t| t.contains("after the demotion")) {
        wrong.push("text from a Viewer was relayed".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// `/wss` is open to every role, but sends restricted data only to those who
/// may read it, which it decides at the sign-in. Whoever could, and no longer
/// can, needs a new socket.
#[actix_web::test]
async fn the_graph_socket_closes_when_its_caller_may_no_longer_read_restricted_data() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let hex = w.admin.public_key().to_hex();
    for now in [UserRole::Editor, UserRole::Viewer] {
        w.roles.set(&hex, UserRole::Admin, None).await.unwrap();
        let signed = w.signed_protocol(&w.admin, "/wss");
        let mut ws = w.open("/wss", signed).await.unwrap();
        w.roles.set(&hex, now, None).await.unwrap();
        assert!(ends(&mut ws, AT_ONCE).await, "an Admin's, now {now:?}");
        let signed = w.signed_protocol(&w.admin, "/wss");
        assert!(w.open("/wss", signed).await.is_ok(), "{now:?} may open one");
    }
}

/// An Editor who becomes a Viewer keeps the graph socket, and can do on it what
/// a Viewer can: look, and be told why a node does not move.
#[actix_web::test]
async fn a_demoted_editor_keeps_the_graph_socket_as_a_viewer() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let signed = w.signed_protocol(&w.editor, "/wss");
    let mut ws = w.open("/wss", signed).await.unwrap();
    let write = |kind: &str| {
        let data = json!({"nodeId": 1, "position": {"x": 1.0, "y": 2.0, "z": 3.0}});
        M::Text(json!({"type": kind, "data": data}).to_string())
    };
    for kind in ["nodeDragStart", "nodeDragEnd"] {
        ws.send(write(kind)).await.unwrap();
        wait_text(&mut ws, &format!("{kind}Ack")).await;
    }

    let hex = w.editor.public_key().to_hex();
    w.roles.set(&hex, UserRole::Viewer, None).await.unwrap();
    assert!(
        !ends(&mut ws, LOOKED_TWICE).await,
        "a Viewer may have this socket"
    );

    for kind in ["nodeDragStart", "nodePin", "nodeUnpin"] {
        ws.send(write(kind)).await.unwrap();
        let said = wait_text(&mut ws, "layoutWriteRefused").await;
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["type"], "layoutWriteRefused", "{said}");
        assert_eq!(said["data"]["action"], kind, "{said}");
        assert_eq!(said["data"]["role"], "viewer", "{said}");
        let message = said["data"]["message"].as_str().unwrap();
        assert!(message.contains("Your role is Viewer"), "{message}");
    }
    // The rest of a refused drag is refused without a word.
    for kind in ["nodeDragUpdate", "nodeDragEnd"] {
        ws.send(write(kind)).await.unwrap();
    }
    let until = tokio::time::Instant::now() + QUIET;
    while let Some(frame) = next_frame(&mut ws, until).await {
        if let M::Text(t) = frame {
            assert!(!t.contains("nodeDrag"), "{t}");
        }
    }
    ws.send(M::Text("ping".into())).await.unwrap();
    wait_text(&mut ws, "pong").await;
}

/// The event an agent reports is shown to everyone, so it is a write.
#[actix_web::test]
async fn a_demoted_editor_publishes_no_agent_event() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut hub = visionclaw_server::agent_events::hub::subscribe();
    let path = "/wss/agent-events";
    let signed = w.signed_protocol(&w.editor, path);
    let mut ws = w.open(path, signed).await.unwrap();
    let event = || M::Text(include_str!("fixtures/agent_event_ingest_frame.json").into());
    ws.send(event()).await.unwrap();
    tokio::time::timeout(PATIENT, hub.recv())
        .await
        .expect("an Editor's event is published")
        .unwrap();

    let hex = w.editor.public_key().to_hex();
    w.roles.set(&hex, UserRole::Viewer, None).await.unwrap();
    let _ = ws.send(event()).await;
    assert!(ends(&mut ws, PATIENT).await, "a Viewer may not have it");
    assert!(hub.try_recv().is_err(), "a Viewer's event was published");
}

/// Nothing is handed to a reader who has just lost the role, silent or not: it
/// waits for one who has it.
#[actix_web::test]
async fn a_demoted_reader_takes_no_more_messages() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let path = "/ws/client-messages";
    let say = |words: &str| {
        let message = ClientMessage {
            content: words.into(),
            timestamp: chrono::Utc::now(),
            session_id: None,
            agent_id: None,
        };
        w.messages.send(message).unwrap();
    };
    let mut ws = w
        .open(path, w.signed_protocol(&w.editor, path))
        .await
        .unwrap();
    say("before");
    wait_text(&mut ws, "before").await;
    let hex = w.editor.public_key().to_hex();
    w.roles.set(&hex, UserRole::Viewer, None).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    say("afterwards");
    let end = tokio::time::Instant::now() + AT_ONCE;
    while let Some(m) = next_frame(&mut ws, end).await {
        assert!(!m.to_string().contains("afterwards"), "{m}");
    }
    let mut ws = w
        .open(path, w.signed_protocol(&w.other_editor, path))
        .await
        .unwrap();
    wait_text(&mut ws, "afterwards").await;
}

/// Nor to one who does not read what is sent, whose connection the server cannot
/// write to and whose handler therefore does not run.
#[actix_web::test]
async fn a_demoted_reader_who_stopped_reading_is_sent_nothing_more() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let path = "/ws/client-messages";
    let say = |words: String| {
        let message = ClientMessage {
            content: words,
            timestamp: chrono::Utc::now(),
            session_id: None,
            agent_id: None,
        };
        w.messages.send(message).unwrap();
    };
    let mut ws = w
        .open(path, w.signed_protocol(&w.editor, path))
        .await
        .unwrap();
    // More than the connection holds.
    for _ in 0..15 {
        say("x".repeat(1024 * 1024));
    }
    tokio::time::sleep(QUIET).await;
    let hex = w.editor.public_key().to_hex();
    w.roles.set(&hex, UserRole::Viewer, None).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    for n in 0..40 {
        say(format!("afterwards {n}"));
    }
    let mut unread = 0;
    let end = tokio::time::Instant::now() + PATIENT;
    while let Some(m) = next_frame(&mut ws, end).await {
        assert!(!m.to_string().contains("afterwards"), "a later message");
        unread += m.len();
    }
    assert!(tokio::time::Instant::now() < end, "the connection ended");
    // What was on its way is dropped too, but for what had left the server.
    assert!(unread < 14 * 1024 * 1024, "{unread} bytes");

    let mut ws = w
        .open(path, w.signed_protocol(&w.other_editor, path))
        .await
        .unwrap();
    for n in 0..40 {
        let said = wait_text(&mut ws, "afterwards").await;
        assert!(said.contains(&format!("afterwards {n}\"")), "{said}");
    }
}

#[actix_web::test]
async fn sockets_close_when_the_session_key_that_opened_them_is_revoked_or_expires() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut wrong = Vec::new();
    for revoked in [true, false] {
        let seconds = if revoked { 600 } else { 20 };
        let key = w.bind_session_key(&w.editor, seconds).await;
        let mut open = Vec::new();
        for r in ROUTES.iter().filter(|r| r.path != "/ws/presence") {
            let event = w.signed_by_session_key(&key, &w.editor, "GET", r.path);
            match w.open(r.path, World::as_protocol(&event)).await {
                Ok(ws) => open.push((r.path, ws)),
                // The ontology feature flag.
                Err(503) => {}
                Err(code) => wrong.push(format!("{} answers {code}", r.path)),
            }
        }
        // Signed by the user's own key, which nothing here ends.
        let own = w.signed_protocol(&w.editor, "/wss");
        let mut own = w.open("/wss", own).await.unwrap();
        if revoked {
            let event = w.signed_by_session_key(&key, &w.editor, "DELETE", SESSION_KEY);
            let reply = reqwest::Client::new()
                .delete(format!("{}{SESSION_KEY}", w.own_origin()))
                .header("Authorization", as_header(&event))
                .send()
                .await
                .unwrap();
            assert_eq!(reply.status().as_u16(), 200, "revoke");
        }
        let wait = if revoked {
            AT_ONCE
        } else {
            NOTICED + Duration::from_secs(seconds)
        };
        let ended = open
            .iter_mut()
            .map(|(path, ws)| async move { (*path, ends(ws, wait).await) });
        for (path, ended) in futures_util::future::join_all(ended).await {
            if !ended {
                wrong.push(format!("{path} stays open, revoked: {revoked}"));
            }
        }
        if ends(&mut own, Duration::from_secs(1)).await {
            wrong.push("the socket of the user's own key closed".into());
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[actix_web::test]
async fn sockets_close_when_the_session_that_opened_them_logs_out() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let token = w.session_token(&w.editor).await;
    let hex = w.editor.public_key().to_hex();
    let frame = json!({"type": "authenticate", "token": token, "pubkey": hex}).to_string();
    let mut wrong = Vec::new();
    let mut open = Vec::new();
    for r in ROUTES
        .iter()
        .filter(|r| r.sessions && r.path != "/ws/presence")
    {
        let bearer = ("Authorization", format!("Bearer {token}"));
        match w.open(r.path, bearer).await {
            Ok(ws) => open.push((r.path.to_string(), ws)),
            Err(503) => {}
            Err(code) => wrong.push(format!("{} answers {code}", r.path)),
        }
    }
    // Signed in by a frame: speech for the first time, the graph socket in
    // place of the signature that opened it.
    let mut speech = w.unsigned_speech().await;
    speech.send(M::Text(frame.clone())).await.unwrap();
    wait_text(&mut speech, "authenticate_success").await;
    open.push(("/ws/speech by frame".into(), speech));
    let mut graph = w
        .open("/wss", w.signed_protocol(&w.editor, "/wss"))
        .await
        .unwrap();
    graph.send(M::Text(frame)).await.unwrap();
    wait_text(&mut graph, "authenticate_success").await;
    open.push(("/wss by frame".into(), graph));

    // The session is live, so they stay.
    for (path, ws) in &mut open {
        if ends(ws, Duration::from_secs(1)).await {
            wrong.push(format!("{path} closed early"));
        }
    }
    w.log_out(&w.editor, &token).await;
    let ended = open
        .iter_mut()
        .map(|(path, ws)| async move { (path.clone(), ends(ws, AT_ONCE).await) });
    for (path, ended) in futures_util::future::join_all(ended).await {
        if !ended {
            wrong.push(format!("{path} stays open"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The changes above are made in the store itself. These are the ways an
/// administrator and a user make them.
#[actix_web::test]
async fn sockets_close_at_every_change_an_administrator_or_the_user_makes() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let hex = w.editor.public_key().to_hex();
    let role = format!("/api/admin/rbac/users/{hex}/role");
    let path = "/ws/client-messages";
    let mut wrong = Vec::new();
    for (method, body) in [("PUT", r#"{"role":"viewer"}"#), ("DELETE", "")] {
        w.roles.set(&hex, UserRole::Editor, None).await.unwrap();
        let signed = w.signed_protocol(&w.editor, path);
        let mut ws = w.open(path, signed).await.unwrap();
        let (code, said) = pod(&w, &w.admin, method, &role, body).await;
        assert_eq!(code, 200, "{method}: {said}");
        if !ends(&mut ws, AT_ONCE).await {
            wrong.push(format!("open after {method} of the role: {said}"));
        }
    }

    // All of a person's session keys, ended with their own.
    let keys = [
        w.bind_session_key(&w.other_editor, 600).await,
        w.bind_session_key(&w.other_editor, 600).await,
    ];
    let mut open = Vec::new();
    for key in &keys {
        let event = w.signed_by_session_key(key, &w.other_editor, "GET", path);
        open.push(w.open(path, World::as_protocol(&event)).await.unwrap());
    }
    let (code, said) = pod(&w, &w.other_editor, "DELETE", SESSION_KEY, "").await;
    assert_eq!(code, 200, "{said}");
    let ended = open.iter_mut().map(|ws| ends(ws, AT_ONCE));
    if futures_util::future::join_all(ended).await != [true, true] {
        wrong.push("open after all session keys were revoked".into());
    }

    // A person has eight; the ninth takes the place of the oldest.
    let first = w.bind_session_key(&w.admin, 600).await;
    for _ in 0..7 {
        w.bind_session_key(&w.admin, 600).await;
    }
    let event = w.signed_by_session_key(&first, &w.admin, "GET", path);
    let mut ws = w.open(path, World::as_protocol(&event)).await.unwrap();
    w.bind_session_key(&w.admin, 600).await;
    if !ends(&mut ws, AT_ONCE).await {
        wrong.push("open after its key was pushed out".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---- 7. Limits -------------------------------------------------------------

#[actix_web::test]
async fn a_flood_of_frames_closes_the_socket() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    for _ in 0..400 {
        // An unknown type: answered, and otherwise without effect.
        if ws.send(M::Text(r#"{"type":"noop"}"#.into())).await.is_err() {
            break;
        }
    }
    let frame = closed_with(&mut ws, PATIENT).await.expect("a close frame");
    assert_eq!(u16::from(frame.code), 1008);
}

#[actix_web::test]
async fn an_oversized_frame_closes_the_socket() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    let _ = ws.send(M::Binary(vec![0; 2 * 1024 * 1024])).await;
    let frame = closed_with(&mut ws, PATIENT).await.expect("a close frame");
    assert_eq!(u16::from(frame.code), 1009);
}

// ---- 8. Held speech (ADR-2262) ----------------------------------------------

/// What the stand-in recogniser hears, by the loudness of the samples.
const PHRASES: [&str; 4] = [
    "",
    "go to violet gate",
    "spawn a researcher agent",
    "dim the hologram",
];

#[derive(Default)]
struct Ear {
    streams: AtomicUsize,
    /// Answers only once this is set, if it is.
    held: std::sync::atomic::AtomicBool,
}

/// A recogniser on loopback that takes one stream at a time, as the real one does.
async fn recogniser() -> (String, Arc<Ear>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/api/asr-streaming", listener.local_addr().unwrap());
    let ear = Arc::new(Ear::default());
    let heard = ear.clone();
    let one = Arc::new(tokio::sync::Mutex::new(()));
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let (ear, one) = (heard.clone(), one.clone());
            tokio::spawn(async move {
                ear.streams.fetch_add(1, Ordering::SeqCst);
                let mut ws = tokio_tungstenite::accept_async(sock).await.unwrap();
                let pack = |v: Value| M::Binary(rmp_serde::to_vec_named(&v).unwrap());
                let _ = ws.send(pack(json!({"type": "Ready"}))).await;
                let Ok(_mine) = one.try_lock() else {
                    let no = json!({"type": "Error", "message": "ASR is serving another stream"});
                    let _ = ws.send(pack(no)).await;
                    while let Some(Ok(_)) = ws.next().await {}
                    return;
                };
                let mut phrase = 0;
                while let Some(Ok(M::Binary(b))) = ws.next().await {
                    let v: Value = rmp_serde::from_slice(&b).unwrap();
                    if v["type"] == "Marker" {
                        while ear.held.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                        for w in PHRASES[phrase].split_whitespace() {
                            let _ = ws.send(pack(json!({"type": "Word", "text": w}))).await;
                        }
                        let _ = ws
                            .send(pack(json!({"type": "Marker", "id": v["id"]})))
                            .await;
                        while let Some(Ok(_)) = ws.next().await {}
                        return;
                    }
                    phrase = (v["pcm"][0].as_f64().unwrap() * 32768.0 / 4000.0).round() as usize;
                }
            });
        }
    });
    (url, ear)
}

/// A world whose operator configured `url` as the recogniser. Take `SERIAL` first.
async fn hearing(url: Option<&str>) -> World {
    match url {
        Some(url) => std::env::set_var("VISIONCLAW_ASR_URL", url),
        None => std::env::remove_var("VISIONCLAW_ASR_URL"),
    }
    let w = World::start().await;
    std::env::remove_var("VISIONCLAW_ASR_URL");
    w
}

fn utterance(kind: &str, id: u64) -> M {
    M::Text(
        json!({"type": format!("utterance_{kind}"), "id": id,
               "format": "pcm_s16le", "sampleRate": 24000})
        .to_string(),
    )
}

/// A tenth of a second in which `PHRASES[phrase]` is being said.
fn tenth(phrase: usize) -> M {
    M::Binary((phrase as i16 * 4000).to_le_bytes().repeat(2400))
}

async fn hold(ws: &mut Ws, id: u64, phrase: usize, tenths: usize) {
    ws.send(utterance("start", id)).await.unwrap();
    for _ in 0..tenths {
        ws.send(tenth(phrase)).await.unwrap();
    }
}

/// The next answer about utterance `id` that settles it.
async fn settled(ws: &mut Ws, id: u64) -> Value {
    let end = tokio::time::Instant::now() + PATIENT;
    while let Some(m) = next_frame(ws, end).await {
        let M::Text(t) = m else { continue };
        let v: Value = serde_json::from_str(&t).unwrap_or_default();
        if v["type"] == "utterance"
            && v["id"] == id
            && !matches!(v["state"].as_str(), Some("listening" | "recognising"))
        {
            return v;
        }
    }
    panic!("utterance {id} was never settled");
}

#[actix_web::test]
async fn held_speech_is_answered_to_the_socket_that_sent_it_and_does_nothing_else() {
    let _one = SERIAL.lock().await;
    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    // An administrator, whose spoken words could do the most by the older ways.
    let mut ws = w.speech_as(&w.admin).await;
    let mut same_user = w.speech_as(&w.admin).await;
    ws.send(M::Text(r#"{"type":"utterance_status"}"#.into()))
        .await
        .unwrap();
    let status = wait_text(&mut ws, "utterance_status").await;
    assert!(status.contains("\"configured\":true"), "{status}");
    for (id, phrase) in [(1, 1), (2, 2), (3, 3)] {
        hold(&mut ws, id, phrase, 5).await;
        let before = ear.streams.load(Ordering::SeqCst);
        assert_eq!(before, id as usize - 1, "sent on before its end");
        ws.send(utterance("end", id)).await.unwrap();
        let v = settled(&mut ws, id).await;
        assert_eq!(v["state"], "heard");
        assert_eq!(v["text"], PHRASES[phrase]);
    }
    assert_eq!(overheard(&mut same_user, QUIET).await, Vec::<String>::new());
    assert_eq!(w.seen.tools(), Vec::<String>::new());
    assert!(w.seen.tts_inputs.lock().unwrap().is_empty());
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    let logged = LOGGED.lock().unwrap().join("\n").to_lowercase();
    for said in ["violet", "researcher", "hologram"] {
        assert!(!logged.contains(said), "logged: {said}");
    }
}

#[actix_web::test]
async fn a_cancelled_utterance_and_late_audio_reach_nobody() {
    let _one = SERIAL.lock().await;
    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    let mut ws = w.speech_as(&w.editor).await;
    hold(&mut ws, 1, 2, 5).await;
    ws.send(utterance("cancel", 1)).await.unwrap();
    assert_eq!(settled(&mut ws, 1).await["state"], "cancelled");
    // Late audio, an end that comes too late, and audio in the older form.
    ws.send(tenth(2)).await.unwrap();
    ws.send(utterance("end", 1)).await.unwrap();
    ws.send(audio("spawn a researcher agent")).await.unwrap();
    tokio::time::sleep(QUIET).await;
    assert_eq!(ear.streams.load(Ordering::SeqCst), 0);
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    // A closed socket takes its utterance with it, and its user may begin again.
    hold(&mut ws, 2, 1, 5).await;
    drop(ws);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut ws = w.speech_as(&w.editor).await;
    hold(&mut ws, 3, 1, 5).await;
    ws.send(utterance("end", 3)).await.unwrap();
    assert_eq!(settled(&mut ws, 3).await["text"], PHRASES[1]);
    assert_eq!(ear.streams.load(Ordering::SeqCst), 1);
}

#[actix_web::test]
async fn two_users_at_once_each_hear_their_own_words() {
    let _one = SERIAL.lock().await;
    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    let mut a = w.speech_as(&w.editor).await;
    let mut b = w.speech_as(&w.other_editor).await;
    hold(&mut a, 7, 1, 5).await;
    hold(&mut b, 7, 3, 5).await;
    ear.held.store(true, Ordering::SeqCst);
    a.send(utterance("end", 7)).await.unwrap();
    eventually("the first is with the recogniser", || {
        ear.streams.load(Ordering::SeqCst) == 1
    })
    .await;
    b.send(utterance("end", 7)).await.unwrap();
    eventually("the second was turned away", || {
        ear.streams.load(Ordering::SeqCst) >= 2
    })
    .await;
    // The first user, from another window, may not begin a second one meanwhile.
    let mut a2 = w.speech_as(&w.editor).await;
    a2.send(utterance("start", 8)).await.unwrap();
    assert_eq!(settled(&mut a2, 8).await["code"], "still_working");
    ear.held.store(false, Ordering::SeqCst);
    assert_eq!(settled(&mut a, 7).await["text"], PHRASES[1]);
    assert_eq!(settled(&mut b, 7).await["text"], PHRASES[3]);
}

#[actix_web::test]
async fn held_speech_that_cannot_be_used_says_why() {
    let _one = SERIAL.lock().await;
    // Nothing configured, and nothing there.
    let w = hearing(None).await;
    let mut ws = w.speech_as(&w.editor).await;
    ws.send(M::Text(r#"{"type":"utterance_status"}"#.into()))
        .await
        .unwrap();
    let status = wait_text(&mut ws, "utterance_status").await;
    assert!(status.contains("\"configured\":false"), "{status}");
    hold(&mut ws, 1, 1, 5).await;
    assert_eq!(settled(&mut ws, 1).await["code"], "not_configured");
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    let w = hearing(Some("ws://127.0.0.1:1/api/asr-streaming")).await;
    let mut ws = w.speech_as(&w.editor).await;
    hold(&mut ws, 1, 1, 5).await;
    ws.send(utterance("end", 1)).await.unwrap();
    assert_eq!(settled(&mut ws, 1).await["code"], "unreachable");

    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    let mut ws = w.speech_as(&w.editor).await;
    // Too long: over at once, whether or not the end comes.
    let begun = std::time::Instant::now();
    hold(&mut ws, 1, 1, 121).await;
    assert_eq!(settled(&mut ws, 1).await["code"], "too_long");
    // Refused for its size, not when the time for its end ran out.
    assert!(
        begun.elapsed() < Duration::from_secs(10),
        "{:?}",
        begun.elapsed()
    );
    // Another kind of audio, and a number in place of nothing.
    let other = json!({"type": "utterance_start", "id": 2, "format": "opus", "sampleRate": 48000});
    ws.send(M::Text(other.to_string())).await.unwrap();
    assert_eq!(settled(&mut ws, 2).await["code"], "bad_format");
    ws.send(M::Text(r#"{"type":"utterance_start"}"#.into()))
        .await
        .unwrap();
    wait_text(&mut ws, "Invalid utterance format").await;
    // A role that is taken away while the control is held.
    hold(&mut ws, 3, 1, 5).await;
    w.roles
        .set(&w.editor.public_key().to_hex(), UserRole::Viewer, None)
        .await
        .unwrap();
    ws.send(utterance("end", 3)).await.unwrap();
    wait_text(&mut ws, "not permitted").await;
    assert_eq!(ear.streams.load(Ordering::SeqCst), 0);
}

#[actix_web::test]
async fn a_user_who_never_stops_asking_is_told_to_wait_on_any_socket() {
    let _one = SERIAL.lock().await;
    let (url, _) = recogniser().await;
    let w = hearing(Some(&url)).await;
    let mut ws = w.speech_as(&w.editor).await;
    for id in 0..20 {
        ws.send(utterance("start", id)).await.unwrap();
        ws.send(utterance("cancel", id)).await.unwrap();
        assert_eq!(settled(&mut ws, id).await["state"], "cancelled");
    }
    let mut again = w.speech_as(&w.editor).await;
    again.send(utterance("start", 50)).await.unwrap();
    assert_eq!(settled(&mut again, 50).await["code"], "too_many");
    let mut other = w.speech_as(&w.other_editor).await;
    hold(&mut other, 1, 1, 5).await;
    other.send(utterance("end", 1)).await.unwrap();
    assert_eq!(settled(&mut other, 1).await["state"], "heard");
}

/// Audio meant for held speech never becomes a recording, which may command an agent:
/// not even when the frame that should have opened it could not be read.
#[actix_web::test]
async fn audio_after_a_malformed_start_is_not_taken_for_a_recording() {
    let _one = SERIAL.lock().await;
    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    for start in [
        r#"{"type":"utterance_start"}"#,
        r#"{"type":"utterance_start","id":-1,"format":"pcm_s16le","sampleRate":24000}"#,
        r#"{"type":"utterance_start","id":"1","format":"pcm_s16le","sampleRate":24000}"#,
        r#"{"type":"utterance_start","id":1,"sampleRate":"24000"}"#,
    ] {
        let mut ws = w.speech_as(&w.editor).await;
        ws.send(M::Text(start.into())).await.unwrap();
        wait_text(&mut ws, "Invalid utterance format").await;
        ws.send(audio("spawn a researcher agent")).await.unwrap();
        assert_eq!(
            overheard(&mut ws, QUIET).await,
            Vec::<String>::new(),
            "{start}"
        );
    }
    assert_eq!(w.seen.stt_posts.load(Ordering::SeqCst), 0);
    assert_eq!(w.seen.tools(), Vec::<String>::new());
    assert_eq!(ear.streams.load(Ordering::SeqCst), 0);
}

/// Giving an utterance up, or going away, while it is being recognised frees its user.
#[actix_web::test]
async fn a_recognition_that_is_given_up_frees_its_user_at_once() {
    let _one = SERIAL.lock().await;
    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    let mut ws = w.speech_as(&w.editor).await;
    ear.held.store(true, Ordering::SeqCst);
    hold(&mut ws, 1, 1, 5).await;
    ws.send(utterance("end", 1)).await.unwrap();
    eventually("it is with the recogniser", || {
        ear.streams.load(Ordering::SeqCst) == 1
    })
    .await;
    // As the headset does when the control is pressed again.
    ws.send(utterance("cancel", 1)).await.unwrap();
    ws.send(utterance("start", 2)).await.unwrap();
    wait_text(&mut ws, r#""state":"cancelled""#).await;
    let next = wait_text(&mut ws, r#""id":2"#).await;
    assert!(next.contains("listening"), "{next}");
    ws.send(utterance("cancel", 2)).await.unwrap();
    // And a socket that drops in mid-recognition.
    hold(&mut ws, 3, 1, 5).await;
    ws.send(utterance("end", 3)).await.unwrap();
    wait_text(&mut ws, "recognising").await;
    drop(ws);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut ws = w.speech_as(&w.editor).await;
    ws.send(utterance("start", 4)).await.unwrap();
    let next = wait_text(&mut ws, r#""id":4"#).await;
    assert!(next.contains("listening"), "{next}");
    ear.held.store(false, Ordering::SeqCst);
}

/// A control that is never let go is given up, and frees its user.
#[actix_web::test]
async fn held_speech_that_never_ends_is_given_up() {
    let _one = SERIAL.lock().await;
    let (url, ear) = recogniser().await;
    let w = hearing(Some(&url)).await;
    let mut ws = w.speech_as(&w.editor).await;
    hold(&mut ws, 1, 1, 5).await;
    let begun = std::time::Instant::now();
    assert_eq!(settled(&mut ws, 1).await["code"], "too_long");
    assert!(
        begun.elapsed() >= Duration::from_secs(10),
        "{:?}",
        begun.elapsed()
    );
    hold(&mut ws, 2, 1, 5).await;
    ws.send(utterance("end", 2)).await.unwrap();
    assert_eq!(settled(&mut ws, 2).await["text"], PHRASES[1]);
    assert_eq!(ear.streams.load(Ordering::SeqCst), 1);
}

// ---- 9. The speech loop -----------------------------------------------------

/// A slow transcription is its speaker's wait, and nobody else's.
#[actix_web::test]
async fn a_slow_transcription_holds_nobody_else_up() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut a = w.speech_as(&w.editor).await;
    let mut b = w.speech_as(&w.other_editor).await;
    a.send(audio("this one is slow")).await.unwrap();
    eventually("the slow one is under way", || {
        w.seen.stt_posts.load(Ordering::SeqCst) == 1
    })
    .await;
    a.send(audio("and then this")).await.unwrap();
    b.send(audio("quick")).await.unwrap();
    b.send(M::Text(json!({"type": "tts", "text": "aloud"}).to_string()))
        .await
        .unwrap();
    let begun = std::time::Instant::now();
    wait_text(&mut b, "quick").await;
    assert!(begun.elapsed() < Duration::from_secs(4));
    assert!(!w.seen.tts_inputs.lock().unwrap().is_empty());
    // Their own come in the order they were said.
    let first = wait_text(&mut a, "\"transcription\"").await;
    assert!(first.contains("this one is slow"), "{first}");
    wait_text(&mut a, "and then this").await;
}

/// One user's recordings may not pile up without end.
#[actix_web::test]
async fn a_user_may_have_only_so_many_recordings_waiting() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    ws.send(audio("this one is slow")).await.unwrap();
    for n in 0..4 {
        ws.send(audio(&format!("waiting {n}"))).await.unwrap();
    }
    let notice = wait_text(&mut ws, "Too many recordings").await;
    assert!(notice.contains("speech_notice"), "{notice}");
}

/// What the service says is not sent as the user's words, and a failure is said.
#[actix_web::test]
async fn failures_are_told_to_the_speaker_as_notices_and_quote_nothing() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    ws.send(audio("refuse this secret")).await.unwrap();
    let notice = wait_text(&mut ws, "could not be transcribed").await;
    let notice: Value = serde_json::from_str(&notice).unwrap();
    assert_eq!(notice["type"], "speech_notice");
    ws.send(M::Text(
        json!({"type": "tts", "text": "refuse this secret"}).to_string(),
    ))
    .await
    .unwrap();
    wait_text(&mut ws, "could not be spoken").await;
    ws.send(M::Text(
        json!({"type": "stt", "action": "start"}).to_string(),
    ))
    .await
    .unwrap();
    let ready = wait_text(&mut ws, "Whisper STT ready").await;
    assert!(ready.contains("speech_notice"), "{ready}");
    let logged = LOGGED.lock().unwrap().join("\n");
    assert!(!logged.contains("secret"), "{logged}");
}

// ---- 9. Spoken replies (ADR-2262) -------------------------------------------

fn speak(id: u64, text: &str) -> M {
    M::Text(json!({"type": "speak", "id": id, "text": text}).to_string())
}

/// What reply `id` sounded like, and how it ended. Fails on a piece of any other.
async fn spoken(ws: &mut Ws, id: u64) -> (String, Value) {
    let end = tokio::time::Instant::now() + PATIENT;
    let mut sound = Vec::new();
    while let Some(m) = next_frame(ws, end).await {
        let M::Text(t) = m else { continue };
        let v: Value = serde_json::from_str(&t).unwrap_or_default();
        if v["type"] != "spoken" {
            continue;
        }
        assert_eq!(v["id"], id, "a piece of another reply");
        match v["audio"].as_str() {
            Some(b64) => sound.extend(
                base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .unwrap(),
            ),
            None => return (String::from_utf8(sound).unwrap(), v),
        }
    }
    panic!("reply {id} never ended");
}

#[actix_web::test]
async fn a_reply_is_spoken_to_the_socket_that_asked_and_to_no_other() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    let mut same_user = w.speech_as(&w.editor).await;
    ws.send(M::Text(r#"{"type":"utterance_status"}"#.into()))
        .await
        .unwrap();
    let status = wait_text(&mut ws, "utterance_status").await;
    assert!(status.contains("\"speaks\":true"), "{status}");
    ws.send(speak(1, "Going to the violet gate."))
        .await
        .unwrap();
    let (sound, end) = spoken(&mut ws, 1).await;
    assert_eq!(sound, "audio of: Going to the violet gate");
    assert_eq!(end["state"], "end");
    let end = tokio::time::Instant::now() + QUIET;
    while let Some(m) = next_frame(&mut same_user, end).await {
        assert!(!m.to_string().contains("spoken"), "{m}");
        assert!(!matches!(m, M::Binary(_)));
    }
    // The service repeats the sentence in its refusal, and nobody hears of that.
    ws.send(speak(2, "refuse the violet gate")).await.unwrap();
    let (sound, end) = spoken(&mut ws, 2).await;
    assert_eq!((sound.as_str(), &end["state"]), ("", &json!("failed")));
    assert_eq!(end["code"], "unusable");
    let logged = LOGGED.lock().unwrap().join("\n").to_lowercase();
    assert!(!logged.contains("violet"), "the sentence was logged");
}

/// As a headset without encryption asks for it. Another such socket of the same user hears nothing,
/// and neither does one signed in at the upgrade.
#[actix_web::test]
async fn a_socket_signed_in_by_an_answer_is_spoken_to_and_no_other_hears_it() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_by_answer(&w.editor).await;
    let mut others = [
        w.speech_by_answer(&w.editor).await,
        w.speech_as(&w.editor).await,
    ];
    ws.send(speak(1, "Going to the violet gate."))
        .await
        .unwrap();
    let (sound, end) = spoken(&mut ws, 1).await;
    assert_eq!(sound, "audio of: Going to the violet gate");
    assert_eq!(end["state"], "end");
    for other in &mut others {
        let end = tokio::time::Instant::now() + QUIET;
        while let Some(m) = next_frame(other, end).await {
            assert!(!m.to_string().contains("spoken"), "{m}");
            assert!(!matches!(m, M::Binary(_)));
        }
    }
}

#[actix_web::test]
async fn what_is_not_sound_is_not_played() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    let not_sound = ["a web page", "an error in JSON", "big endian samples"];
    for (id, text) in (1..).zip(not_sound) {
        ws.send(speak(id, text)).await.unwrap();
        let (sound, end) = spoken(&mut ws, id).await;
        assert_eq!(sound, "", "{text}");
        assert_eq!(end["code"], "unusable", "{text}");
    }
    // The older way, whose sound is a binary frame and whose failure is a sentence.
    for text in not_sound {
        ws.send(M::Text(json!({"type": "tts", "text": text}).to_string()))
            .await
            .unwrap();
        let end = tokio::time::Instant::now() + PATIENT;
        loop {
            let m = next_frame(&mut ws, end)
                .await
                .expect("nothing is said of it");
            assert!(!matches!(m, M::Binary(_)), "{text} is played");
            if m.to_string().contains("could not be spoken") {
                break;
            }
        }
    }
}

/// The older way cannot wait, so it leaves out what has no room. The stream is read below the
/// WebSocket, where nothing answers the server's pings.
#[actix_web::test]
async fn older_speech_stops_at_a_client_that_answers_no_ping() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    let mut came = 0;
    let mut some = vec![0; 64 * 1024];
    // One after another: the next would end the one before.
    for _ in 0..4 {
        ws.send(M::Text(
            json!({"type": "tts", "text": "at length"}).to_string(),
        ))
        .await
        .unwrap();
        while let Ok(n) = tokio::time::timeout(QUIET, ws.get_mut().read(&mut some)).await {
            let n = n.unwrap();
            assert_ne!(n, 0, "closed after {came} bytes");
            came += n;
        }
    }
    // Two replies whole and most of a third.
    let most = 4 * 1024 * 1024;
    assert!((most - 200_000..=most).contains(&came), "{came} bytes");
}

/// A client that asks and asks and never reads costs the server a few seconds of sound, and
/// one that reads has all of it.
#[actix_web::test]
async fn sound_is_not_piled_up_for_a_socket_that_is_not_read() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    for id in 1..=4 {
        ws.send(speak(id, "at length")).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    ws.send(M::Text(r#"{"type":"speak_stop","id":4}"#.into()))
        .await
        .unwrap();
    // Until the stop has arrived; nothing is made after it.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut kept = 0;
    let end = tokio::time::Instant::now() + QUIET;
    while let Some(m) = next_frame(&mut ws, end).await {
        if m.to_string().contains("\"spoken\"") {
            kept += m.len();
        }
    }
    assert!((100_000..=256 * 1024).contains(&kept), "{kept} bytes");
    ws.send(speak(5, "at length")).await.unwrap();
    let (sound, end) = spoken(&mut ws, 5).await;
    assert_eq!((sound.len(), &end["state"]), (LONG_REPLY, &json!("end")));
}

#[actix_web::test]
async fn another_reply_or_a_stop_ends_the_one_before() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    ws.send(speak(1, "in two parts")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    ws.send(speak(2, "brief.")).await.unwrap();
    // `spoken` fails on any piece of the first; its second part would come in 4 s.
    assert_eq!(spoken(&mut ws, 2).await.0, "audio of: brief.");
    ws.send(speak(3, "in two parts")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    ws.send(M::Text(r#"{"type":"speak_stop","id":3}"#.into()))
        .await
        .unwrap();
    let end = tokio::time::Instant::now() + Duration::from_secs(6);
    while let Some(m) = next_frame(&mut ws, end).await {
        assert!(!m.to_string().contains("spoken"), "{m}");
    }
}

#[actix_web::test]
async fn a_reply_ends_when_its_listener_loses_the_role() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    ws.send(speak(1, "in two parts")).await.unwrap();
    eventually("the sentence is asked for", || {
        !w.seen.tts_inputs.lock().unwrap().is_empty()
    })
    .await;
    let hex = w.editor.public_key().to_hex();
    w.roles.set(&hex, UserRole::Viewer, None).await.unwrap();
    assert_eq!(spoken(&mut ws, 1).await.0, "");
}

#[actix_web::test]
async fn a_reader_has_nothing_spoken() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let mut ws = w.speech_as(&w.editor).await;
    w.roles
        .set(&w.editor.public_key().to_hex(), UserRole::Viewer, None)
        .await
        .unwrap();
    let _ = ws.send(speak(1, "Hello.")).await;
    let end = tokio::time::Instant::now() + QUIET;
    while let Some(m) = next_frame(&mut ws, end).await {
        assert!(!m.to_string().contains("spoken"), "{m}");
    }
    assert!(w.seen.tts_inputs.lock().unwrap().is_empty());
}

// ---- 10. Tasks for agents (ADR-2262, decision 11) ---------------------------

/// Stands in for the forum: takes every task, unless told not to.
#[derive(Default)]
struct Passed {
    sent: Mutex<Vec<Task>>,
    refuses: std::sync::atomic::AtomicBool,
    /// Has the forum refuse the first try of every task.
    keeps: std::sync::atomic::AtomicBool,
    /// What was handed over again: the task's id, and whether that was confirmed.
    again: Mutex<Vec<(String, bool)>>,
}

#[async_trait::async_trait(?Send)]
impl TaskReceiver for Passed {
    async fn destination(&self, _: &Task) -> Result<Destination, NotSent> {
        if self.refuses.load(Ordering::SeqCst) {
            return Err(NotSent::new("nobody_there", "Nobody takes tasks here."));
        }
        Ok(Destination {
            board: "Work".into(),
            column: "Mira".into(),
            binding: vec![],
        })
    }

    async fn send(&self, task: Task, _: Destination) -> TaskStanding {
        let event = task.id.clone();
        self.sent.lock().unwrap().push(task);
        if self.keeps.load(Ordering::SeqCst) {
            return TaskStanding::Kept(NotSent::new("forum_unknown", "No answer."));
        }
        TaskStanding::Sent { event }
    }

    fn last(&self, _: &str) -> Option<Confirmed> {
        None
    }

    fn kept(&self, _: &str, id: &str) -> Option<(Task, Destination)> {
        let sent = self.sent.lock().unwrap();
        let task = sent.iter().find(|t| t.id == id)?.clone();
        let to = Destination {
            board: "Work".into(),
            column: "Mira".into(),
            binding: vec![],
        };
        Some((task, to))
    }

    async fn again(&self, _: &str, id: &str, confirmed: bool) -> TaskStanding {
        self.again.lock().unwrap().push((id.into(), confirmed));
        TaskStanding::Sent { event: id.into() }
    }

    async fn give_up(&self, _: &str, _: &str) -> TaskStanding {
        TaskStanding::NotSent(NotSent::new("never_confirmed", "Nothing was sent."))
    }
}

const TASK: &str = "summarise the violet notes";

impl World {
    /// Puts Mira, who has an identity, and Nemo, who has none, on the roster. Their wire ids.
    async fn two_agents(&self) -> [u64; 2] {
        let agent = |name: &str, did: Option<&str>| {
            serde_json::from_value(json!({
                "id": name, "name": name, "type": "coder", "status": "active", "did_nostr": did
            }))
            .unwrap()
        };
        self.graph.do_send(UpdateBotsGraph {
            source: RosterSource::Rest,
            agents: vec![agent("Mira", Some(AGENT_DID)), agent("Nemo", None)],
            targets: Vec::new(),
        });
        let roster = self.graph.send(GetBotsGraphData).await.unwrap().unwrap();
        ["Mira", "Nemo"].map(|name| {
            let node = roster.nodes.iter().find(|n| n.label == name);
            u64::from(node.expect("on the roster").id)
        })
    }

    fn passed(&self) -> Vec<Task> {
        self.tasks.sent.lock().unwrap().clone()
    }
}

/// The next answer about a task, or an outright refusal.
async fn about_task(ws: &mut Ws) -> Value {
    let end = tokio::time::Instant::now() + PATIENT;
    while let Some(m) = next_frame(ws, end).await {
        let v: Value = serde_json::from_str(&m.to_string()).unwrap_or_default();
        if v["type"] == "task" || v["type"] == "error" {
            return v;
        }
    }
    panic!("no answer about the task");
}

async fn propose(ws: &mut Ws, agent: u64, text: &str) -> Value {
    let frame = json!({"type": "task_propose", "id": 7, "agent": agent, "text": text});
    ws.send(M::Text(frame.to_string())).await.unwrap();
    about_task(ws).await
}

async fn proposed(ws: &mut Ws, agent: u64, text: &str) -> Value {
    let v = propose(ws, agent, text).await;
    assert_eq!(v["state"], "proposed", "{v}");
    v
}

/// What a headset with `keys` sends for the card `shown`, on which it asked for `node`.
fn confirm(w: &World, keys: &Keys, node: u64, shown: &Value) -> M {
    let of = |v: &Value| v.as_str().unwrap().to_string();
    let tags = [
        ["u".into(), format!("{}/ws/speech", w.own_origin())],
        ["proposal".into(), of(&shown["proposal"])],
        ["node".into(), node.to_string()],
        ["agent".into(), of(&shown["key"])],
        ["agent-name".into(), of(&shown["agent"])],
        ["text".into(), of(&shown["text"])],
        ["board".into(), of(&shown["to"]["board"])],
        ["column".into(), of(&shown["to"]["column"])],
    ];
    let signed = EventBuilder::new(Kind::Custom(27262), "")
        .tags(tags.map(|t: [String; 2]| Tag::parse(t).unwrap()))
        .sign_with_keys(keys)
        .unwrap();
    let signed: Value = serde_json::from_str(&signed.as_json()).unwrap();
    let frame = json!({"type": "task_confirm", "proposal": shown["proposal"], "signed": signed});
    M::Text(frame.to_string())
}

/// `shown` with something else in it, as somebody between might show it.
fn altered(shown: &Value, key: &str, value: Value) -> Value {
    let mut other = shown.clone();
    other[key] = value;
    other
}

fn about(kind: &str, proposal: &str) -> M {
    M::Text(json!({"type": kind, "proposal": proposal}).to_string())
}

#[actix_web::test]
async fn a_task_is_sent_once_and_only_when_it_is_confirmed() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let [mira, _] = w.two_agents().await;
    let mut ws = w.speech_as(&w.editor).await;
    let shown = propose(&mut ws, mira, &format!("  {TASK} ")).await;
    assert_eq!((&shown["id"], &shown["seconds"]), (&json!(7), &json!(60)));
    assert_eq!(
        (&shown["agent"], &shown["text"]),
        (&json!("Mira"), &json!(TASK))
    );
    assert_eq!(shown["to"], json!({"board": "Work", "column": "Mira"}));
    tokio::time::sleep(QUIET).await;
    assert!(w.passed().is_empty(), "sent without a confirmation");

    // The same confirmation twice, and once more later.
    let id = shown["proposal"].as_str().unwrap();
    let pressed = confirm(&w, &w.editor, mira, &shown);
    for _ in 0..2 {
        ws.send(pressed.clone()).await.unwrap();
    }
    let mut states = Vec::new();
    for _ in 0..3 {
        let v = about_task(&mut ws).await;
        assert_eq!(v["proposal"], id);
        states.push(v["state"].as_str().unwrap().to_string());
    }
    states.sort();
    assert_eq!(states, ["awaiting_signer", "not_sent", "sent"]);
    ws.send(pressed).await.unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "proposal_unknown");

    let passed = w.passed();
    assert_eq!(passed.len(), 1);
    assert_eq!((passed[0].id.as_str(), passed[0].text.as_str()), (id, TASK));
    assert_eq!(passed[0].asker, w.editor.public_key().to_hex());
    assert_eq!(
        Some(passed[0].agent.as_str()),
        AGENT_DID.strip_prefix("did:nostr:")
    );
    let logged = LOGGED.lock().unwrap().join("\n");
    assert!(!logged.contains("violet"), "the task was logged");
    // Neither of the older ways to an agent was taken.
    assert!(w.seen.intents.lock().unwrap().is_empty());
    assert!(w.seen.tools().is_empty());
}

#[actix_web::test]
async fn an_agent_whose_name_passes_for_anothers_is_marked() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let [mira, _] = w.two_agents().await;
    let mut ws = w.speech_as(&w.editor).await;
    let shown = proposed(&mut ws, mira, TASK).await;
    assert_eq!(shown["warning"], "");
    let agent = |id: &str, name: &str, did: &str| {
        serde_json::from_value(json!({
            "id": id, "name": name, "type": "coder", "status": "active", "did_nostr": did
        }))
        .unwrap()
    };
    let other = format!("did:nostr:{}", w.other_editor.public_key().to_hex());
    // The second letter is Cyrillic.
    let name = "M\u{456}ra";
    w.graph.do_send(UpdateBotsGraph {
        source: RosterSource::Rest,
        agents: vec![agent("Mira", "Mira", AGENT_DID), agent("two", name, &other)],
        targets: Vec::new(),
    });
    let roster = w.graph.send(GetBotsGraphData).await.unwrap().unwrap();
    // Nemo stays on the roster for a while.
    let both = roster.nodes.iter().filter(|n| n.label != "Nemo");
    assert_eq!(both.clone().count(), 2);
    for node in both {
        let shown = proposed(&mut ws, u64::from(node.id), TASK).await;
        let warning = shown["warning"].as_str().unwrap();
        assert!(warning.contains("looks the same"), "{shown}");
        assert_eq!(warning.contains("different scripts"), node.label == name);
    }
}

#[actix_web::test]
async fn only_the_open_proposal_of_this_socket_can_be_confirmed() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let [mira, _] = w.two_agents().await;
    let mut ws = w.speech_as(&w.editor).await;
    let mut same_user = w.speech_as(&w.editor).await;
    let mut other_user = w.speech_as(&w.other_editor).await;
    let mine = |node: u64, shown: &Value| confirm(&w, &w.editor, node, shown);
    let shown = proposed(&mut ws, mira, TASK).await;
    ws.send(mine(mira, &altered(&shown, "proposal", json!("made up"))))
        .await
        .unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "proposal_unknown");
    for (other, keys) in [
        (&mut same_user, &w.editor),
        (&mut other_user, &w.other_editor),
    ] {
        other.send(confirm(&w, keys, mira, &shown)).await.unwrap();
        assert_eq!(about_task(other).await["code"], "proposal_unknown");
    }
    let second = proposed(&mut ws, mira, "something else").await;
    ws.send(mine(mira, &shown)).await.unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "proposal_unknown");
    ws.send(about("task_cancel", second["proposal"].as_str().unwrap()))
        .await
        .unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "task_given_up");
    ws.send(mine(mira, &second)).await.unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "proposal_unknown");
    // A socket that another user signs in on is not theirs to confirm on.
    let third = proposed(&mut ws, mira, TASK).await;
    w.sign_in(&mut ws, &w.other_editor).await;
    ws.send(confirm(&w, &w.other_editor, mira, &third))
        .await
        .unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "proposal_of_another");
    // And with the connection the proposal goes.
    let mut lost = w.speech_as(&w.editor).await;
    let fourth = proposed(&mut lost, mira, TASK).await;
    drop(lost);
    let mut back = w.speech_as(&w.editor).await;
    back.send(mine(mira, &fourth)).await.unwrap();
    assert_eq!(about_task(&mut back).await["code"], "proposal_unknown");
    assert!(w.passed().is_empty());
}

/// Whoever passes the traffic on holds the socket, and has the key of neither end.
#[actix_web::test]
async fn whoever_holds_the_socket_sends_no_task_and_changes_none() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let [mira, _] = w.two_agents().await;
    let mut ws = w.speech_as(&w.editor).await;
    let work = |board: &str, column: &str| json!({"board": board, "column": column});
    for n in 0..7 {
        let shown = proposed(&mut ws, mira, TASK).await;
        let mine =
            |key: &str, value: Value| confirm(&w, &w.editor, mira, &altered(&shown, key, value));
        let (frame, code) = match n {
            // The bare message, as it was before.
            0 => (
                about("task_confirm", shown["proposal"].as_str().unwrap()),
                Value::Null,
            ),
            // Their own key.
            1 => (
                confirm(&w, &w.other_editor, mira, &shown),
                json!("not_confirmed"),
            ),
            // The wearer's, on a card that was made to show something else.
            2 => (
                confirm(&w, &w.editor, mira + 1, &shown),
                json!("not_confirmed"),
            ),
            3 => (mine("text", json!("tidy up")), json!("not_confirmed")),
            4 => (mine("agent", json!("Nemo")), json!("not_confirmed")),
            5 => (mine("to", work("Home", "Mira")), json!("not_confirmed")),
            _ => (mine("to", work("Work", "Nemo")), json!("not_confirmed")),
        };
        ws.send(frame).await.unwrap();
        let v = about_task(&mut ws).await;
        assert_eq!(v["code"], code, "{n}: {v}");
        assert_ne!(v["state"], "awaiting_signer", "{n}");
    }
    assert!(w.passed().is_empty());
}

#[actix_web::test]
async fn after_a_restart_an_old_confirmation_finds_no_proposal() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let [mira, _] = w.two_agents().await;
    let mut ws = w.speech_as(&w.editor).await;
    let shown = proposed(&mut ws, mira, TASK).await;
    drop(ws);
    let after = World::start().await;
    after.two_agents().await;
    let wearer = w.editor.public_key().to_hex();
    after
        .roles
        .set(&wearer, UserRole::Editor, None)
        .await
        .unwrap();
    let mut ws = after.speech_as(&w.editor).await;
    // Even signed for the address that the server has now.
    for at in [&w, &after] {
        ws.send(confirm(at, &w.editor, mira, &shown)).await.unwrap();
        assert_eq!(about_task(&mut ws).await["code"], "proposal_unknown");
    }
    assert!(w.passed().is_empty() && after.passed().is_empty());
}

#[actix_web::test]
async fn a_kept_task_is_sent_again_only_from_a_new_card() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let [mira, _] = w.two_agents().await;
    w.tasks.keeps.store(true, Ordering::SeqCst);
    let mut ws = w.speech_as(&w.editor).await;
    let shown = proposed(&mut ws, mira, TASK).await;
    let first = confirm(&w, &w.editor, mira, &shown);
    ws.send(first.clone()).await.unwrap();
    assert_eq!(about_task(&mut ws).await["state"], "awaiting_signer");
    assert_eq!(about_task(&mut ws).await["state"], "kept");
    let id = shown["proposal"].as_str().unwrap();
    let again = json!({"type": "task_again", "id": 8, "proposal": id});
    ws.send(M::Text(again.to_string())).await.unwrap();
    let card = about_task(&mut ws).await;
    assert_eq!(
        (&card["state"], &card["id"], &card["again"], &card["text"]),
        (&json!("proposed"), &json!(8), &json!(id), &json!(TASK))
    );
    assert_ne!(card["proposal"], shown["proposal"]);
    // The first confirmation is not one of this card.
    ws.send(first).await.unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "proposal_unknown");
    tokio::time::sleep(QUIET).await;
    assert!(w.tasks.again.lock().unwrap().is_empty());
    ws.send(confirm(&w, &w.editor, 0, &card)).await.unwrap();
    let sent = about_task(&mut ws).await;
    assert_eq!(
        (&sent["state"], &sent["proposal"]),
        (&json!("sent"), &json!(id))
    );
    assert_eq!(*w.tasks.again.lock().unwrap(), [(id.to_string(), true)]);
    assert_eq!(w.passed().len(), 1);
}

#[actix_web::test]
async fn what_cannot_be_sent_is_said_before_it_is_confirmed() {
    let _one = SERIAL.lock().await;
    let w = World::start().await;
    let [mira, nemo] = w.two_agents().await;
    let mut ws = w.speech_as(&w.editor).await;
    for (agent, text, why) in [
        (nemo, TASK, "agent_without_identity"),
        (u64::from(u32::MAX), TASK, "agent_gone"),
        (mira, "  ", "task_unreadable"),
        (mira, "tidy\u{202e}up", "task_unreadable"),
        (mira, "a".repeat(401).as_str(), "task_too_long"),
    ] {
        let v = propose(&mut ws, agent, text).await;
        assert_eq!((&v["state"], &v["code"]), (&json!("not_sent"), &json!(why)));
        assert!(!v["message"].as_str().unwrap().is_empty());
    }
    w.tasks.refuses.store(true, Ordering::SeqCst);
    assert_eq!(propose(&mut ws, mira, TASK).await["code"], "nobody_there");
    w.tasks.refuses.store(false, Ordering::SeqCst);

    // The role is asked again at the confirmation, and its loss ends the proposal.
    let shown = proposed(&mut ws, mira, TASK).await;
    let editor = w.editor.public_key().to_hex();
    w.roles.set(&editor, UserRole::Viewer, None).await.unwrap();
    ws.send(confirm(&w, &w.editor, mira, &shown)).await.unwrap();
    assert_eq!(about_task(&mut ws).await["type"], "error");
    assert_eq!(propose(&mut ws, mira, TASK).await["type"], "error");
    w.roles.set(&editor, UserRole::Editor, None).await.unwrap();
    ws.send(confirm(&w, &w.editor, mira, &shown)).await.unwrap();
    assert_eq!(about_task(&mut ws).await["code"], "proposal_unknown");
    assert!(w.passed().is_empty());
}
