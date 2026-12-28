//! What this headset signs to enter a room (ADR-2264), over a real socket, with the headset's own
//! code: it names what was dialled and asked for whatever the server says, and a server that is
//! too old gets nothing.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use futures_util::{SinkExt, StreamExt};
use nostr::JsonUtil;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::protocol::{frame::coding::CloseCode, CloseFrame};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;
use visionclaw_xr_gdext::ports::Signer;
use visionclaw_xr_gdext::presence::PresenceInbound;
use visionclaw_xr_gdext::secure::{Problem, ProblemKind};
use visionclaw_xr_gdext::signer::NostrSigner;
use visionclaw_xr_gdext::transport::spawn_presence;
use visionclaw_xr_presence::SignInError;

const ROOM: &str = "urn:visionclaw:room:sha256-12-deadbeefcafe";
type Inbox = Arc<Mutex<VecDeque<PresenceInbound>>>;

/// Everything this process logs.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn log() -> &'static Log {
    static LOG: OnceLock<Log> = OnceLock::new();
    LOG.get_or_init(|| {
        let log = Log::default();
        let writer = log.clone();
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .init();
        log
    })
}

struct Visit {
    server: WebSocketStream<TcpStream>,
    inbox: Inbox,
    port: u16,
    signer: NostrSigner,
    /// The session ends when these are dropped.
    _session: Box<dyn std::any::Any>,
}

/// A headset that has dialled `base` (`{port}` filled in) and been sent `challenge`.
async fn visit(listen: &str, base: &str, challenge: Value) -> Visit {
    log();
    let listener = TcpListener::bind(listen).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let signer = NostrSigner::generate();
    let inbox = Inbox::default();
    let state = tokio::sync::watch::Sender::new(Default::default());
    let session = spawn_presence(
        base.replace("{port}", &port.to_string()),
        ROOM.to_owned(),
        "tester".to_owned(),
        signer.secret_hex(),
        inbox.clone(),
        state.subscribe(),
    );
    let (tcp, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .expect("the headset dials")
        .unwrap();
    let mut server = tokio_tungstenite::accept_async(tcp).await.unwrap();
    let challenge = Message::Text(challenge.to_string());
    server.send(challenge).await.unwrap();
    Visit {
        server,
        inbox,
        port,
        signer,
        _session: Box::new((session, state)),
    }
}

impl Visit {
    /// The next text, or `None` if the headset hangs up first.
    async fn hear(&mut self) -> Option<Value> {
        let next = async {
            loop {
                match self.server.next().await {
                    Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).ok(),
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => return None,
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), next)
            .await
            .expect("a text, or the end")
    }

    /// Why the headset says it is not in the room, once it has given up.
    async fn problem(&self) -> Option<Problem> {
        let mut problem = None;
        for _ in 0..500 {
            while let Some(event) = self.inbox.lock().unwrap().pop_front() {
                match event {
                    PresenceInbound::Failed(why) => problem = Some(why),
                    PresenceInbound::Disconnected => return problem,
                    PresenceInbound::Kicked(why) => panic!("told as an ending: {why:?}"),
                    _ => {}
                }
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the session did not end")
    }
}

/// A challenge whose bytes all differ, so that no part of it stands for the whole.
fn nonce() -> String {
    (0..32u8).map(|b| format!("{b:02x}")).collect()
}

/// A server that tries to have something else signed.
fn sly_challenge() -> Value {
    json!({
        "type": "challenge", "nonce": nonce(), "ts": 1, "sign_in": "nip98",
        "address": "https://honest.example/ws/presence", "u": "https://honest.example/ws/presence",
        "relay": "wss://honest.example", "room": "urn:visionclaw:room:sha256-12-aaaaaaaaaaaa",
        "room_id": "urn:visionclaw:room:sha256-12-aaaaaaaaaaaa", "url": "https://honest.example",
    })
}

#[tokio::test]
async fn a_sign_in_names_what_was_dialled_whatever_the_server_says() {
    for (listen, dialled, signed) in [
        (
            "127.0.0.1:0",
            "ws://127.0.0.1:{port}/ws/presence",
            "http://127.0.0.1:{port}/ws/presence",
        ),
        (
            "127.0.0.1:0",
            "ws://LocalHost:{port}/ws/presence",
            "http://LocalHost:{port}/ws/presence",
        ),
        (
            "[::1]:0",
            "ws://[::1]:{port}/ws/presence",
            "http://[::1]:{port}/ws/presence",
        ),
        (
            "127.0.0.1:0",
            "ws://127.0.0.1:{port}/vc/ws/presence?x=1",
            "http://127.0.0.1:{port}/vc/ws/presence?x=1",
        ),
    ] {
        let mut visit = visit(listen, dialled, sly_challenge()).await;
        let auth = visit.hear().await.expect("it signs in");
        assert_eq!(auth["room_id"], ROOM);
        assert!(auth.get("signature").is_none() && auth.get("did").is_none());
        let event = BASE64.decode(auth["event"].as_str().unwrap()).unwrap();
        let event = nostr::Event::from_json(event).unwrap();
        event.verify().unwrap();
        assert_eq!(event.pubkey.to_hex(), visit.signer.pubkey_hex());
        let tags: Vec<_> = event.tags.iter().map(|t| t.as_slice().to_vec()).collect();
        let signed = signed.replace("{port}", &visit.port.to_string());
        assert_eq!(
            tags,
            [
                ["u", &signed],
                ["method", "GET"],
                ["room", ROOM],
                ["challenge", &nonce()],
            ]
        );
    }
}

#[tokio::test]
async fn an_old_server_is_sent_nothing_and_the_wearer_is_told() {
    let old = json!({ "type": "challenge", "nonce": "ab".repeat(32), "ts": 1 });
    let mut visit = visit("127.0.0.1:0", "ws://127.0.0.1:{port}/ws/presence", old).await;
    assert_eq!(visit.hear().await, None);
    let problem = visit.problem().await.expect("said why");
    assert_eq!(problem.kind, ProblemKind::OldServer);
    assert_eq!(problem.authority, format!("127.0.0.1:{}", visit.port));
}

#[tokio::test]
async fn a_refused_sign_in_reaches_the_wearer_with_its_reason() {
    let base = "ws://127.0.0.1:{port}/ws/presence";
    let mut visit = visit("127.0.0.1:0", base, sly_challenge()).await;
    visit.hear().await.expect("it signs in");
    let close = CloseFrame {
        code: CloseCode::from(4401),
        reason: "signed for another address".into(),
    };
    visit
        .server
        .send(Message::Close(Some(close)))
        .await
        .unwrap();
    let problem = visit.problem().await.expect("said why");
    assert_eq!(problem.kind, ProblemKind::SignInRefused);
    assert_eq!(problem.detail, "signed for another address");
    // Neither here nor in the other tests of this file is a key logged.
    let text = String::from_utf8_lossy(&log().0.lock().unwrap()).into_owned();
    assert!(
        text.contains("presence handshake failed"),
        "the log is recorded"
    );
    assert!(!text.contains(&visit.signer.secret_hex()));
}

/// A busy server or a handshake that came too late says nothing about the headset: it is tried
/// again as any lost connection is, and not put to the wearer as a rejected signature.
#[tokio::test]
async fn a_refusal_that_passes_is_an_ending_and_not_a_problem() {
    for reason in [SignInError::Busy, SignInError::TooLate] {
        let base = "ws://127.0.0.1:{port}/ws/presence";
        let mut visit = visit("127.0.0.1:0", base, sly_challenge()).await;
        visit.hear().await.expect("it signs in");
        let close = CloseFrame {
            code: CloseCode::from(4401),
            reason: reason.to_string().into(),
        };
        visit
            .server
            .send(Message::Close(Some(close)))
            .await
            .unwrap();
        let mut kicked = None;
        let mut ended = false;
        for _ in 0..500 {
            while let Some(event) = visit.inbox.lock().unwrap().pop_front() {
                match event {
                    PresenceInbound::Failed(why) => panic!("{reason}: put to the wearer: {why:?}"),
                    PresenceInbound::Kicked(why) => kicked = Some(why.code),
                    PresenceInbound::Disconnected => ended = true,
                    _ => {}
                }
            }
            if ended {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!((kicked, ended), (Some(4401), true), "{reason}");
    }
}

/// The upgrade is not redirected, to another server or anywhere, and nothing is signed.
#[tokio::test]
async fn a_redirected_upgrade_is_not_followed() {
    let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let there = elsewhere.local_addr().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let here = listener.local_addr().unwrap();
    let inbox = Inbox::default();
    let state = tokio::sync::watch::Sender::new(Default::default());
    let _session = spawn_presence(
        format!("ws://{here}/ws/presence"),
        ROOM.to_owned(),
        "tester".to_owned(),
        "01".repeat(32),
        inbox.clone(),
        state.subscribe(),
    );
    let (mut tcp, _) = listener.accept().await.unwrap();
    let mut request = [0u8; 4096];
    let _ = tcp.read(&mut request).await.unwrap();
    let redirect = format!(
        "HTTP/1.1 307 Temporary Redirect\r\nLocation: ws://{there}/ws/presence\r\nContent-Length: 0\r\n\r\n"
    );
    tcp.write_all(redirect.as_bytes()).await.unwrap();
    let followed = tokio::time::timeout(Duration::from_secs(1), elsewhere.accept()).await;
    assert!(followed.is_err(), "followed the redirect");
    let failed = inbox
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, PresenceInbound::Failed(why) if why.status == Some(307)));
    assert!(failed, "said why");
}

/// An address with a name before the host, which reads as one server and dials another, is not
/// dialled at all.
#[tokio::test]
async fn an_address_with_a_user_name_is_not_dialled() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let here = listener.local_addr().unwrap();
    let inbox = Inbox::default();
    let state = tokio::sync::watch::Sender::new(Default::default());
    let _session = spawn_presence(
        format!("ws://honest.example@{here}/ws/presence"),
        ROOM.to_owned(),
        "tester".to_owned(),
        "01".repeat(32),
        inbox.clone(),
        state.subscribe(),
    );
    let dialled = tokio::time::timeout(Duration::from_secs(1), listener.accept()).await;
    assert!(dialled.is_err(), "dialled");
}
