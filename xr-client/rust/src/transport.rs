//! tokio-tungstenite transport: the only place real sockets are opened.
//!
//! Two pumps run on the shared [`crate::runtime`]: [`spawn_graph_stream`] for the
//! `/wss` V3 graph position stream (large topology frames parse on the blocking
//! pool, [`classify_text_off_runtime`]) and [`spawn_presence`] for the `/ws/presence`
//! avatar pose channel. Both push `Send`-safe events into a main-thread inbox
//! (`Arc<Mutex<VecDeque<_>>>`) because Godot objects are not `Send`; the gdext
//! classes drain that inbox in their per-frame `poll()`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::error::ProtocolError;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Error as WsError;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{client_async_with_config, WebSocketStream};

/// Websocket receive limits. The default tungstenite cap is 16 MiB, but a
/// full-graph initialGraphLoad (13k nodes / 145k edges) is ~28 MB as one text
/// frame — under the default it kills the socket ("Message too long") in a
/// permanent connect→sync→die loop. 256 MiB leaves ample headroom.
fn ws_config() -> WebSocketConfig {
    WebSocketConfig {
        max_message_size: Some(256 * 1024 * 1024),
        max_frame_size: Some(256 * 1024 * 1024),
        ..WebSocketConfig::default()
    }
}
use tracing::{error, warn};

use visionclaw_xr_presence::{ParticipantState, PoseFrame, RoomId, SignInError};

use crate::binary_protocol::GraphInbound;
use crate::liveness::{Liveness, LivenessAction, LivenessConfig, ReadClock, ReadProgress};
use crate::ports::{CloseReason, TransportError, WsMessage, WsTransport};
use crate::presence::{
    read_room_frame, PresenceClient, PresenceError, PresenceInbound, ServerMessage,
};
use crate::runtime::runtime;
use crate::secure::{Dialler, Io, Problem, ProblemKind};
use crate::signer::NostrSigner;

const GRAPH_REQUEST_INITIAL: &str = r#"{"type":"requestInitialData"}"#;

/// Build the same signed upgrade a browser uses. Credentials never enter a URL.
pub(crate) fn signed_upgrade_request(
    url: &str,
    secret: &str,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>, String> {
    let mut request = url.into_client_request().map_err(|e| e.to_string())?;
    let origin = http_origin(request.uri()).ok_or("graph socket requires ws or wss and a host")?;
    let signed_url = signed_url(&origin, request.uri());
    request
        .headers_mut()
        .insert("Origin", origin.parse().map_err(|_| "invalid Origin")?);
    // A key that cannot be read is no key: the upgrade goes unsigned.
    let protocols = if let Ok(signer) = build_signer(secret) {
        let header = signer.nip98_http_authorization(&signed_url, "GET", "");
        let carrier = header
            .strip_prefix("Nostr ")
            .ok_or("invalid signer header")?
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_");
        format!("visionclaw, nostr.{carrier}")
    } else {
        "visionclaw".to_string()
    };
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        protocols.parse().map_err(|_| "invalid signed protocol")?,
    );
    Ok(request)
}

/// What signs in on the open socket `url` by answering the server's `challenge`: the
/// `authenticate` frame, for this address and this connection alone.
pub(crate) fn signed_answer(
    url: &str,
    secret: &str,
    challenge: &[u8; 32],
) -> Result<String, String> {
    let dialled: Uri = url.parse().map_err(|_| "invalid address")?;
    let origin = http_origin(&dialled).ok_or("ws or wss and a host are needed")?;
    let signer = build_signer(secret).map_err(|e| e.to_string())?;
    let event = signer.nip98_answer(&signed_url(&origin, &dialled), challenge);
    Ok(serde_json::json!({"type": "authenticate", "event": event}).to_string())
}

/// The `http(s)` origin of a socket as it is dialled. Taken from the parts the connection is made
/// from, without a user name, so that a signature cannot name another host than was dialled.
fn http_origin(dialled: &Uri) -> Option<String> {
    let scheme = match dialled.scheme_str()? {
        "ws" => "http",
        "wss" => "https",
        _ => return None,
    };
    let host = dialled.host().filter(|host| !host.is_empty())?;
    let port = dialled.port().map_or(String::new(), |p| format!(":{p}"));
    Some(format!("{scheme}://{host}{port}"))
}

/// The address that a signature for the socket at `url` names.
pub(crate) fn address_to_sign(url: &str) -> Option<String> {
    let dialled: Uri = url.parse().ok()?;
    Some(signed_url(&http_origin(&dialled)?, &dialled))
}

/// What a NIP-98 event for the socket `dialled` names, given its [`http_origin`].
fn signed_url(origin: &str, dialled: &Uri) -> String {
    let path = dialled.path_and_query().map_or("/", |p| p.as_str());
    format!("{origin}{path}")
}

/// A message to the graph socket. Text carries the server-authoritative interactions (drag, pin,
/// topology refetch); Binary carries the position acknowledgement (ADR-2141), which the server
/// answers with this client's next chunk.
#[derive(Debug, Clone)]
pub enum Outbound {
    Text(String),
    Binary(Vec<u8>),
}

pub(crate) type WsConn = WebSocketStream<Box<dyn Io>>;

/// Open a WebSocket, encrypted if its address is `wss` ([`Dialler::open`] decides whom to
/// trust). A [`ReadClock`] sits on the TCP stream, under any encryption, so the graph pump's
/// read deadline counts bytes, not whole messages.
pub(crate) async fn connect_ws(
    dialler: &Dialler,
    request: tokio_tungstenite::tungstenite::http::Request<()>,
    progress: Arc<ReadProgress>,
) -> Result<
    (
        WsConn,
        tokio_tungstenite::tungstenite::handshake::client::Response,
    ),
    Problem,
> {
    let secure = request.uri().scheme_str() == Some("wss");
    let authority = request
        .uri()
        .authority()
        .map_or_else(String::new, ToString::to_string);
    let stream = dialler
        .open(request.uri(), |tcp| {
            progress.touch(std::time::Instant::now());
            ReadClock::new(tcp, progress)
        })
        .await?;
    let upgrade = client_async_with_config(request, stream, Some(ws_config()));
    match tokio::time::timeout(UPGRADE_TIMEOUT, upgrade).await {
        Ok(Ok(open)) => Ok(open),
        Ok(Err(e)) => Err(upgrade_problem(&authority, secure, &e)),
        Err(_) => Err(Problem::new(
            ProblemKind::Protocol,
            &authority,
            "no answer to the WebSocket request",
        )),
    }
}

/// How long the server may take to answer the upgrade.
const UPGRADE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

fn upgrade_problem(authority: &str, secure: bool, e: &WsError) -> Problem {
    let WsError::Http(response) = e else {
        // An encrypted port answers a plain request with an alert, which is not HTTP.
        let not_http = matches!(e, WsError::Protocol(ProtocolError::HttparseError(_)));
        let kind = if not_http && !secure {
            ProblemKind::NeedsTls
        } else {
            ProblemKind::Protocol
        };
        return Problem::new(kind, authority, e.to_string());
    };
    let status = response.status().as_u16();
    let body = response.body().as_deref().unwrap_or_default();
    // nginx's own words for a plain request to an encrypted port.
    let body = String::from_utf8_lossy(&body[..body.len().min(400)]).into_owned();
    let kind = if !secure && status == 400 && body.contains("HTTPS port") {
        ProblemKind::NeedsTls
    } else {
        ProblemKind::Http
    };
    let mut problem = Problem::new(kind, authority, body);
    problem.status = Some(status);
    problem
}

/// Owns a spawned pump task; dropping does not stop it — call [`Self::abort`].
pub struct ConnHandle {
    handle: tokio::task::JoinHandle<()>,
}

impl ConnHandle {
    pub fn abort(&self) {
        self.handle.abort();
    }
}

// --- graph stream (/wss V3) --------------------------------------------------

/// Connect to `/wss`, request the topology, and push every frame into `inbox` for
/// `BinaryProtocolClient::poll` to decode. There is no position subscription: the server streams
/// every registered session its positions and waits for this client's acknowledgements.
/// Returns the outbound channel used for server-authoritative interactions (node drag/pin) and
/// the position acknowledgements. A configured identity signs the HTTP upgrade;
/// release servers authenticate before opening the graph socket.
pub fn spawn_graph_stream(
    url: String,
    nostr_secret_hex: String,
    inbox: Arc<Mutex<VecDeque<GraphInbound>>>,
) -> (ConnHandle, mpsc::UnboundedSender<Outbound>) {
    spawn_graph_stream_with(url, nostr_secret_hex, inbox, LivenessConfig::default())
}

/// [`spawn_graph_stream`] with explicit liveness timings (tests inject short ones).
/// The pump pings every `liveness.ping_every` and, once nothing at all has been read
/// for `liveness.deadline`, closes the socket and reports `Disconnected`, so the
/// scene's backoff redials a half-open connection on its own (audit D2).
pub fn spawn_graph_stream_with(
    url: String,
    nostr_secret_hex: String,
    inbox: Arc<Mutex<VecDeque<GraphInbound>>>,
    liveness: LivenessConfig,
) -> (ConnHandle, mpsc::UnboundedSender<Outbound>) {
    spawn_graph_stream_via(
        Dialler::shared().clone(),
        url,
        nostr_secret_hex,
        inbox,
        liveness,
    )
}

/// [`spawn_graph_stream_with`] through a given [`Dialler`] (tests bring their own authorities).
pub fn spawn_graph_stream_via(
    dialler: Dialler,
    url: String,
    nostr_secret_hex: String,
    inbox: Arc<Mutex<VecDeque<GraphInbound>>>,
    liveness: LivenessConfig,
) -> (ConnHandle, mpsc::UnboundedSender<Outbound>) {
    let (tx, rx) = mpsc::unbounded_channel::<Outbound>();
    let handle = runtime().spawn(async move {
        graph_pump(dialler, url, nostr_secret_hex, inbox, rx, liveness).await;
    });
    (ConnHandle { handle }, tx)
}

async fn graph_pump(
    dialler: Dialler,
    url: String,
    nostr_secret_hex: String,
    inbox: Arc<Mutex<VecDeque<GraphInbound>>>,
    outbound: mpsc::UnboundedReceiver<Outbound>,
    liveness: LivenessConfig,
) {
    let request = match signed_upgrade_request(&url, &nostr_secret_hex) {
        Ok(request) => request,
        Err(error) => {
            error!("graph stream: invalid upgrade request: {error}");
            push_graph(&inbox, GraphInbound::Disconnected);
            return;
        }
    };
    let progress = ReadProgress::new(std::time::Instant::now());
    match connect_ws(&dialler, request, progress.clone()).await {
        Ok((ws, response)) => {
            let (mut sink, mut stream) = ws.split();
            if sink
                .send(Message::Text(GRAPH_REQUEST_INITIAL.to_owned()))
                .await
                .is_err()
            {
                error!("graph stream: failed to send the topology request");
            } else {
                // Only now, once the topology request is on the wire, is
                // the stream usable — surface Connected here (not on bare TCP
                // connect) so the scene's reconnect FSM never treats a half-open
                // socket as live (#3d).
                push_graph(&inbox, GraphInbound::Connected);
                // Codescape's first-message auth predates signed subprotocols.
                // A server selecting visionclaw has authenticated at upgrade;
                // otherwise retain the signed first-message consumer contract.
                if response.headers().get("Sec-WebSocket-Protocol").is_none() {
                    if let Ok(signer) = build_signer(&nostr_secret_hex) {
                        if sink
                            .send(Message::Text(signer.nip98_authenticate_json(&url, "GET")))
                            .await
                            .is_err()
                        {
                            warn!("graph stream: failed to send first-message authentication");
                        }
                    }
                }
                pump_graph_messages(
                    &mut sink,
                    &mut stream,
                    &inbox,
                    outbound,
                    &progress,
                    liveness,
                )
                .await;
            }
        }
        Err(e) => {
            error!(err = %e, url = %url, "graph stream connect failed");
            push_graph(&inbox, GraphInbound::Failed(e));
        }
    }
    push_graph(&inbox, GraphInbound::Disconnected);
}

async fn pump_graph_messages(
    sink: &mut SplitSink<WsConn, Message>,
    stream: &mut SplitStream<WsConn>,
    inbox: &Arc<Mutex<VecDeque<GraphInbound>>>,
    mut outbound: mpsc::UnboundedReceiver<Outbound>,
    progress: &ReadProgress,
    liveness: LivenessConfig,
) {
    let mut live = Liveness::new(liveness, std::time::Instant::now());
    loop {
        let wake = match live.next(std::time::Instant::now(), progress.last_read()) {
            LivenessAction::Expired => {
                warn!(
                    deadline_ms = liveness.deadline.as_millis() as u64,
                    "graph stream: nothing read within the deadline; closing"
                );
                break;
            }
            LivenessAction::Ping => {
                if let Err(e) = sink.send(Message::Ping(Vec::new())).await {
                    warn!(err = %e, "graph stream ping send failed");
                    break;
                }
                continue;
            }
            LivenessAction::Wait(at) => tokio::time::Instant::from_std(at),
        };
        tokio::select! {
            _ = tokio::time::sleep_until(wake) => {}
            msg = stream.next() => {
                match msg {
                    Some(Ok(Message::Binary(b))) => push_graph(inbox, GraphInbound::Frame(b)),
                    Some(Ok(Message::Text(t))) => {
                        // initialGraphLoad → Topology; every other JSON envelope
                        // (broker:new_case, broker:case_decided, …) is forwarded
                        // verbatim as Text for the scene layer to route by `type`.
                        push_graph(inbox, classify_text_off_runtime(t).await);
                        // A large parse keeps the pump from reading: that time is ours,
                        // not the peer's silence.
                        progress.touch(std::time::Instant::now());
                    }
                    Some(Ok(Message::Ping(p))) => {
                        let _ = sink.send(Message::Pong(p)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        warn!(err = %e, "graph stream recv error");
                        break;
                    }
                }
            }
            out = outbound.recv() => {
                match out {
                    Some(out) => {
                        let msg = match out {
                            Outbound::Text(t) => Message::Text(t),
                            Outbound::Binary(b) => Message::Binary(b),
                        };
                        if let Err(e) = sink.send(msg).await {
                            warn!(err = %e, "graph stream outbound send failed");
                            break;
                        }
                    }
                    None => break,
                }
            }
        }
    }
}

/// Text frames at least this large are classified on the blocking pool (see
/// [`classify_text_off_runtime`]). Envelopes below it (acks, broker events) parse in
/// microseconds and stay inline.
pub const PARSE_OFFLOAD_BYTES: usize = 64 * 1024;

/// Classify one `/wss` text frame without holding an async worker for long.
///
/// A full `initialGraphLoad` (14.6 MB at 13k nodes / 145k edges) takes ~0.4 s to parse. The
/// shared runtime has two async workers (`runtime.rs`), so two connections reloading at once
/// used to occupy both and stall every other socket on the runtime for the whole parse (measured
/// 378 ms on a third stream, `tests/two_clients.rs` scenario 2). Large frames now parse on
/// tokio's blocking pool. The pump awaits the result before reading its next message, so the
/// topology still lands in the inbox ahead of the position frames sent after it.
pub async fn classify_text_off_runtime(text: String) -> GraphInbound {
    if text.len() < PARSE_OFFLOAD_BYTES {
        return crate::binary_protocol::classify_graph_text(&text);
    }
    match tokio::task::spawn_blocking(move || crate::binary_protocol::classify_graph_text(&text))
        .await
    {
        Ok(ev) => ev,
        Err(e) => {
            // Only a panic inside the parser (or runtime shutdown) lands here. The frame is
            // lost either way; say so rather than forward a half-state.
            warn!(err = %e, "graph stream: text frame classification failed");
            GraphInbound::Text(String::new())
        }
    }
}

fn push_graph(inbox: &Arc<Mutex<VecDeque<GraphInbound>>>, ev: GraphInbound) {
    if let Ok(mut q) = inbox.lock() {
        q.push_back(ev);
    }
}

// --- presence stream (/ws/presence 0x43) -------------------------------------

/// The close code of a server that does not accept a sign-in to a room.
const SIGN_IN_REFUSED: u16 = 4401;

/// Connect to `/ws/presence`, run the challenge/auth/joined handshake with the
/// device's Nostr identity (without a readable `secret_hex` the session ends at once: nothing
/// signs in its place), then bridge inbound room
/// events / room pose frames into `inbox` and outbound local poses onto the
/// returned channel.
pub fn spawn_presence(
    url: String,
    room_urn: String,
    display_name: String,
    secret_hex: String,
    inbox: Arc<Mutex<VecDeque<PresenceInbound>>>,
    state: watch::Receiver<ParticipantState>,
) -> (ConnHandle, mpsc::UnboundedSender<PoseFrame>) {
    spawn_presence_via(
        Dialler::shared().clone(),
        url,
        room_urn,
        display_name,
        secret_hex,
        inbox,
        state,
    )
}

/// [`spawn_presence`] through a given [`Dialler`].
pub fn spawn_presence_via(
    dialler: Dialler,
    url: String,
    room_urn: String,
    display_name: String,
    secret_hex: String,
    inbox: Arc<Mutex<VecDeque<PresenceInbound>>>,
    state: watch::Receiver<ParticipantState>,
) -> (ConnHandle, mpsc::UnboundedSender<PoseFrame>) {
    let (tx, rx) = mpsc::unbounded_channel::<PoseFrame>();
    let handle = runtime().spawn(async move {
        presence_pump(
            dialler,
            url,
            room_urn,
            display_name,
            secret_hex,
            inbox,
            rx,
            state,
        )
        .await;
    });
    (ConnHandle { handle }, tx)
}

#[allow(clippy::too_many_arguments)]
async fn presence_pump(
    dialler: Dialler,
    url: String,
    room_urn: String,
    display_name: String,
    secret_hex: String,
    inbox: Arc<Mutex<VecDeque<PresenceInbound>>>,
    mut outbound: mpsc::UnboundedReceiver<PoseFrame>,
    mut state: watch::Receiver<ParticipantState>,
) {
    let room = match RoomId::parse(room_urn.clone()) {
        Ok(r) => r,
        Err(e) => {
            error!(err = %e, room = %room_urn, "presence: bad room urn");
            push_presence(&inbox, PresenceInbound::Disconnected);
            return;
        }
    };
    let signer = match build_signer(&secret_hex) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            error!(err = %e, "presence: signer init failed");
            push_presence(&inbox, PresenceInbound::Disconnected);
            return;
        }
    };

    let request = match url.as_str().into_client_request() {
        Ok(request) => request,
        Err(e) => {
            error!(err = %e, "presence: bad address");
            push_presence(&inbox, PresenceInbound::Disconnected);
            return;
        }
    };
    let Some(origin) = http_origin(request.uri()) else {
        error!("presence: the address is not ws or wss with a host");
        push_presence(&inbox, PresenceInbound::Disconnected);
        return;
    };
    let address = signed_url(&origin, request.uri());
    let progress = ReadProgress::new(std::time::Instant::now());
    match connect_ws(&dialler, request, progress).await {
        Ok((ws, _resp)) => {
            let transport = Arc::new(TungsteniteWsTransport::new(ws));
            let mut client = PresenceClient::new(transport.clone(), signer, room, address);
            match client.handshake(display_name, None).await {
                Ok(joined) => {
                    // Emit Connected only after the join handshake completes, so
                    // the reconnect FSM never counts a pre-join socket as live
                    // (#3d).
                    push_presence(&inbox, PresenceInbound::Connected);
                    push_presence(
                        &inbox,
                        PresenceInbound::Joined {
                            avatar_id: joined.avatar_id,
                            members: joined.members,
                        },
                    );
                    presence_event_loop(&transport, &client, &inbox, &mut outbound, &mut state)
                        .await;
                }
                Err(e) => {
                    error!(err = %e, "presence handshake failed");
                    let at = origin.split_once("://").map_or("", |(_, at)| at);
                    match e {
                        PresenceError::OldServer => {
                            let old = Problem::new(ProblemKind::OldServer, at, "");
                            push_presence(&inbox, PresenceInbound::Failed(old));
                        }
                        PresenceError::Closed(why)
                            if why.code == SIGN_IN_REFUSED && !SignInError::passes(&why.text) =>
                        {
                            let refused = Problem::new(ProblemKind::SignInRefused, at, why.text);
                            push_presence(&inbox, PresenceInbound::Failed(refused));
                        }
                        PresenceError::Closed(reason) => {
                            push_presence(&inbox, PresenceInbound::Kicked(reason));
                        }
                        _ => {}
                    }
                }
            }
        }
        Err(e) => {
            error!(err = %e, url = %url, "presence connect failed");
            push_presence(&inbox, PresenceInbound::Failed(e));
        }
    }
    push_presence(&inbox, PresenceInbound::Disconnected);
}

async fn presence_event_loop(
    transport: &Arc<TungsteniteWsTransport>,
    client: &PresenceClient<TungsteniteWsTransport, NostrSigner>,
    inbox: &Arc<Mutex<VecDeque<PresenceInbound>>>,
    outbound: &mut mpsc::UnboundedReceiver<PoseFrame>,
    state: &mut watch::Receiver<ParticipantState>,
) {
    // Whether this room has shown that it takes a participant state (see `send_state`).
    let mut asked = false;
    loop {
        tokio::select! {
            incoming = transport.recv() => {
                match incoming {
                    Ok(WsMessage::Binary(b)) => match read_room_frame(&b) {
                        Ok(batch) => push_presence(inbox, PresenceInbound::Pose(batch)),
                        Err(e) => warn!(err = %e, "room pose frame not decoded"),
                    },
                    Ok(WsMessage::Text(t)) => {
                        let listens = handle_room_event(&t, inbox);
                        if listens && !asked {
                            asked = true;
                            // Said even if it is empty: the answer is what the room waits for.
                            state.mark_changed();
                        }
                    }
                    Ok(WsMessage::Close(reason)) => {
                        if let Some(reason) = reason {
                            warn!(code = reason.code, reason = %reason.text, "presence closed");
                            push_presence(inbox, PresenceInbound::Kicked(reason));
                        }
                        break;
                    }
                    Err(e) => {
                        warn!(err = %e, "presence recv error");
                        break;
                    }
                }
            }
            changed = state.changed(), if asked => {
                if changed.is_err() {
                    asked = false;
                    continue;
                }
                let now = state.borrow_and_update().clone();
                if let Err(e) = client.send_state(&now).await {
                    warn!(err = %e, "presence send_state failed");
                }
            }
            pose = outbound.recv() => {
                match pose {
                    Some(mut frame) => {
                        // Where we were while the socket was held up is of no use to anyone.
                        while let Ok(newer) = outbound.try_recv() {
                            frame = newer;
                        }
                        if let Err(e) = client.send_pose(&frame).await {
                            warn!(err = %e, "presence send_pose failed");
                        }
                    }
                    None => break,
                }
            }
        }
    }
}

/// Pass a room's text on. True if it shows that the room takes a participant state.
fn handle_room_event(text: &str, inbox: &Arc<Mutex<VecDeque<PresenceInbound>>>) -> bool {
    match serde_json::from_str::<ServerMessage>(text) {
        Ok(ServerMessage::AvatarJoined {
            avatar_id,
            did,
            display_name,
            local_id,
        }) => push_presence(
            inbox,
            PresenceInbound::AvatarJoined {
                local_id,
                avatar_id,
                did,
                display_name,
            },
        ),
        Ok(ServerMessage::AvatarLeft { avatar_id, .. }) => {
            push_presence(inbox, PresenceInbound::AvatarLeft { avatar_id })
        }
        Ok(ServerMessage::Participants { participants }) => {
            push_presence(inbox, PresenceInbound::Participants(participants));
            return true;
        }
        Ok(_) => {} // stray challenge/joined after handshake — ignore
        Err(e) => warn!(err = %e, "presence room event decode failed"),
    }
    false
}

/// The device's own signer. Without a key that can be read there is none: no throwaway key
/// ever signs in its place.
fn build_signer(secret_hex: &str) -> Result<NostrSigner, String> {
    NostrSigner::from_secret_hex(secret_hex).map_err(|e| e.to_string())
}

fn push_presence(inbox: &Arc<Mutex<VecDeque<PresenceInbound>>>, ev: PresenceInbound) {
    if let Ok(mut q) = inbox.lock() {
        q.push_back(ev);
    }
}

// --- WsTransport over a tungstenite socket -----------------------------------

/// Real WebSocket transport. The read half holds an async mutex across `recv`
/// (only the pump calls it, never concurrently); the write half is a separate
/// async mutex so outbound poses and auto-pongs serialise without blocking reads.
pub struct TungsteniteWsTransport {
    sink: AsyncMutex<SplitSink<WsConn, Message>>,
    stream: AsyncMutex<SplitStream<WsConn>>,
}

impl TungsteniteWsTransport {
    pub fn new(ws: WsConn) -> Self {
        let (sink, stream) = ws.split();
        Self {
            sink: AsyncMutex::new(sink),
            stream: AsyncMutex::new(stream),
        }
    }
}

#[async_trait]
impl WsTransport for TungsteniteWsTransport {
    async fn send_binary(&self, payload: Bytes) -> Result<(), TransportError> {
        self.sink
            .lock()
            .await
            .send(Message::Binary(payload.to_vec()))
            .await
            .map_err(|e| TransportError::Send(e.to_string()))
    }

    async fn send_text(&self, payload: String) -> Result<(), TransportError> {
        self.sink
            .lock()
            .await
            .send(Message::Text(payload))
            .await
            .map_err(|e| TransportError::Send(e.to_string()))
    }

    async fn recv(&self) -> Result<WsMessage, TransportError> {
        let mut stream = self.stream.lock().await;
        loop {
            match stream.next().await {
                Some(Ok(Message::Text(t))) => return Ok(WsMessage::Text(t)),
                Some(Ok(Message::Binary(b))) => return Ok(WsMessage::Binary(b)),
                Some(Ok(Message::Ping(p))) => {
                    let _ = self.sink.lock().await.send(Message::Pong(p)).await;
                }
                Some(Ok(Message::Pong(_))) | Some(Ok(Message::Frame(_))) => continue,
                Some(Ok(Message::Close(frame))) => {
                    return Ok(WsMessage::Close(frame.map(|frame| CloseReason {
                        code: frame.code.into(),
                        text: frame.reason.into_owned(),
                    })))
                }
                None => return Ok(WsMessage::Close(None)),
                Some(Err(e)) => return Err(TransportError::Recv(e.to_string())),
            }
        }
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.sink
            .lock()
            .await
            .send(Message::Close(None))
            .await
            .map_err(|e| TransportError::Send(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::Signer;

    #[test]
    fn what_is_signed_is_the_address_as_dialled_and_nothing_before_the_host() {
        let signed = |url: &str| {
            let dialled: Uri = url.parse().unwrap();
            http_origin(&dialled).map(|origin| signed_url(&origin, &dialled))
        };
        for (url, want) in [
            (
                "ws://kg.lan:3001/ws/presence",
                "http://kg.lan:3001/ws/presence",
            ),
            (
                "wss://kg.example/ws/presence",
                "https://kg.example/ws/presence",
            ),
            (
                "wss://[2001:db8::7]:3001/a?b=1",
                "https://[2001:db8::7]:3001/a?b=1",
            ),
            (
                "ws://honest.example@evil.example/ws/presence",
                "http://evil.example/ws/presence",
            ),
        ] {
            assert_eq!(signed(url).as_deref(), Some(want), "{url}");
        }
        assert_eq!(signed("http://kg.lan/ws/presence"), None);
        assert_eq!(signed("/ws/presence"), None);
    }

    #[tokio::test]
    // The handshake callback's error type is tungstenite's, not ours.
    #[allow(clippy::result_large_err)]
    async fn graph_upgrade_supplies_origin_and_signed_http_url_before_connecting() {
        use base64::Engine;
        use nostr::JsonUtil;
        let signer = NostrSigner::generate();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap();
        let url = format!("ws://{host}/wss");
        let expected = format!("http://{host}/wss");
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio_tungstenite::accept_hdr_async(
                stream,
                move |request: &tokio_tungstenite::tungstenite::handshake::server::Request,
                      response| {
                    assert_eq!(request.headers()["Origin"], format!("http://{host}"));
                    let protocols = request.headers()["Sec-WebSocket-Protocol"]
                        .to_str()
                        .unwrap();
                    let carrier = protocols
                        .split(", ")
                        .find_map(|p| p.strip_prefix("nostr."))
                        .unwrap();
                    let json = base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .decode(carrier)
                        .unwrap();
                    let event = nostr::Event::from_json(json).unwrap();
                    event.verify().unwrap();
                    let tags = serde_json::to_value(&event).unwrap()["tags"].clone();
                    assert!(tags
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|tag| tag == &serde_json::json!(["u", expected])));
                    assert!(tags
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|tag| tag == &serde_json::json!(["method", "GET"])));
                    Ok(response)
                },
            )
            .await
            .unwrap();
        });
        let request = signed_upgrade_request(&url, &signer.secret_hex()).unwrap();
        let progress = ReadProgress::new(std::time::Instant::now());
        connect_ws(Dialler::shared(), request, progress)
            .await
            .unwrap();
        server.await.unwrap();
    }

    #[test]
    fn without_a_readable_key_nothing_is_signed() {
        for secret in ["", "  ", "malformed"] {
            let request = signed_upgrade_request("ws://localhost/wss", secret).unwrap();
            assert_eq!(request.headers()["Sec-WebSocket-Protocol"], "visionclaw");
            assert!(signed_answer("ws://localhost/ws/speech", secret, &[7; 32]).is_err());
            assert!(build_signer(secret).is_err());
        }
    }

    #[tokio::test]
    async fn small_and_large_text_frames_classify_the_same_way() {
        let small = r#"{"type":"broker:new_case","caseId":"c1"}"#.to_owned();
        match classify_text_off_runtime(small.clone()).await {
            GraphInbound::Text(t) => assert_eq!(t, small),
            _ => panic!("a broker envelope is forwarded as text"),
        }
        let nodes: Vec<String> = (0..4000)
            .map(|i| format!(r#"{{"id":{i},"label":"node {i}","node_type":"page"}}"#))
            .collect();
        let big = format!(
            r#"{{"type":"initialGraphLoad","nodes":[{}],"edges":[{{"source_id":1,"target_id":2}}]}}"#,
            nodes.join(",")
        );
        assert!(
            big.len() >= PARSE_OFFLOAD_BYTES,
            "exercises the blocking-pool path"
        );
        match classify_text_off_runtime(big).await {
            GraphInbound::Topology { edges, metas } => {
                assert_eq!(edges.len(), 1);
                assert_eq!(metas.len(), 4000);
            }
            _ => panic!("a large initialGraphLoad is still a topology"),
        }
    }

    #[test]
    fn build_signer_from_hex_is_stable() {
        let hex = "01".repeat(32);
        let s1 = build_signer(&hex).unwrap();
        let s2 = build_signer(&hex).unwrap();
        assert_eq!(s1.pubkey_hex(), s2.pubkey_hex());
    }

    #[test]
    fn build_signer_rejects_bad_hex() {
        assert!(build_signer("nothex").is_err());
    }
}
