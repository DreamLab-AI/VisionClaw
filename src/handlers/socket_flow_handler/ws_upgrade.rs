//! The one way a WebSocket opens on this server.
//!
//! [`SOCKET_ROUTES`] says, for every socket route, which Origin it needs, how
//! its callers sign in and the least access level they need. [`admit`] applies
//! that, using the credential rules of [`super::ws_auth`], and only its result,
//! an [`Admission`], can start a socket. A handler for a route missing from the
//! table is refused, and the tests below fail if a socket is started anywhere
//! else.
//!
//! A socket does not outlive the standing it was opened with. A task of its own
//! ([`watch`]) looks at the [`Standing`] at every change and every
//! [`STANDING_CHECK`], and it is looked at before every piece of data the client
//! sends. When the caller has lost it, nothing more is taken from the handler
//! for sending, and the connection ends, whether or not the client reads.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use actix::{Actor, StreamHandler};
use actix_web::body::{BodySize, BoxBody, MessageBody};
use actix_web::error::PayloadError;
use actix_web::web::Bytes;
use actix_web::{web, HttpRequest, HttpResponse};
use actix_web_actors::ws;
use futures_util::{Stream, StreamExt};
use log::{debug, info, warn};

use super::http_handler::is_insecure_defaults_allowed;
use super::transport::{ConnHold, ConnTransport};
use super::types::WEBSOCKET_RATE_LIMITER;
use super::ws_auth::{self, WsCredential, WsIdentity};
use crate::services::nostr_service::NostrService;
use crate::utils::auth::{effective_access_level, nip98_request_url, AccessLevel};
use crate::utils::public_origin::OwnOrigins;
use crate::utils::validation::rate_limit::{create_rate_limit_response, extract_client_id};

/// Which `Origin` an upgrade needs. A browser always sends one and a page
/// cannot change it; a program may send none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OriginRule {
    /// One of ours, always.
    Required,
    /// One of ours when there is one: programs use this route too.
    IfSent,
}

/// When a caller proves who they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    /// On the upgrade, or it is refused.
    OnUpgrade,
    /// On the upgrade, or with an `authenticate` frame soon after. Until then
    /// the handler accepts and sends nothing.
    OnUpgradeOrFrame,
    /// By signing a challenge the handler sends (`/ws/presence`).
    Challenge,
}

/// One socket route.
#[derive(Debug)]
pub struct SocketRoute {
    /// The full route pattern, as registered.
    pub path: &'static str,
    pub origin: OriginRule,
    pub sign_in: SignIn,
    /// Whether a legacy session token signs in here, as it does on `/wss` while
    /// `VISIONCLAW_LEGACY_SESSIONS` is on. Where not, only a signed event does.
    pub sessions: bool,
    /// The level a caller needs, which is what the HTTP request that does the
    /// same thing needs.
    pub level: AccessLevel,
    /// Subprotocols the server may select. Never a credential.
    protocols: &'static [&'static str],
    /// The largest frame, if not the library's 64 KiB.
    max_frame: Option<usize>,
}

impl SocketRoute {
    /// Whether a read-only public demo keeps this route shut. A socket that needs
    /// a writer's role is a write, which `PublicDemoGuard` cannot see: an upgrade
    /// is a GET. `/ws/speech` stays open, because it checks each command itself.
    fn shut_in_a_demo(&self) -> bool {
        self.level != AccessLevel::ReadOnly && self.path != "/ws/speech"
    }
}

const fn signed_in(path: &'static str, origin: OriginRule, level: AccessLevel) -> SocketRoute {
    SocketRoute {
        path,
        origin,
        sign_in: SignIn::OnUpgrade,
        sessions: true,
        level,
        protocols: &["visionclaw"],
        max_frame: None,
    }
}

const fn signed_only(path: &'static str, origin: OriginRule, level: AccessLevel) -> SocketRoute {
    SocketRoute {
        sessions: false,
        ..signed_in(path, origin, level)
    }
}

/// Every socket route of the server.
pub const SOCKET_ROUTES: &[SocketRoute] = &[
    SocketRoute {
        // Echoing `permessage-deflate`, an extension and not a subprotocol,
        // keeps connections through cloudflared and nginx working.
        protocols: &["visionclaw", "permessage-deflate"],
        ..signed_in("/wss", OriginRule::Required, AccessLevel::ReadOnly)
    },
    SocketRoute {
        // Speech uses the transcription and synthesis services and can command
        // agents: over HTTP, a write.
        sign_in: SignIn::OnUpgradeOrFrame,
        max_frame: Some(crate::handlers::speech_socket_handler::MAX_FRAME_BYTES),
        ..signed_in("/ws/speech", OriginRule::Required, AccessLevel::WriteGraph)
    },
    SocketRoute {
        protocols: &[crate::agent_events::ingest::SUBPROTOCOL],
        ..signed_only(
            "/wss/agent-events",
            OriginRule::IfSent,
            AccessLevel::WriteGraph,
        )
    },
    // Passes text to the orchestrator, as submitting a task does.
    signed_only("/ws/mcp-relay", OriginRule::IfSent, AccessLevel::WriteGraph),
    // Hands over messages agents wrote for the operator, whole.
    signed_only(
        "/ws/client-messages",
        OriginRule::IfSent,
        AccessLevel::WriteGraph,
    ),
    SocketRoute {
        sign_in: SignIn::Challenge,
        ..signed_in("/ws/presence", OriginRule::IfSent, AccessLevel::ReadOnly)
    },
    signed_only(
        "/api/multi-mcp/ws",
        OriginRule::IfSent,
        AccessLevel::ReadOnly,
    ),
    signed_in(
        "/api/analytics/ws",
        OriginRule::Required,
        AccessLevel::ReadOnly,
    ),
    signed_in(
        "/api/ontology/ws",
        OriginRule::Required,
        AccessLevel::ReadOnly,
    ),
    signed_in(
        "/api/visualization/agents/ws",
        OriginRule::Required,
        AccessLevel::ReadOnly,
    ),
    signed_in(
        "/api/solid/.notifications",
        OriginRule::IfSent,
        AccessLevel::ReadOnly,
    ),
];

/// How often an open socket looks at its caller's standing anyway. A change of
/// role, a revocation and a logout are seen at once (`services::standing`);
/// this is for a session key or a session that expires.
const STANDING_CHECK: Duration = Duration::from_secs(5);

/// Who an open socket acts for. A handler that lets its caller sign in with a
/// frame records the new identity here.
#[derive(Clone, Default)]
pub(crate) struct Standing(Arc<Mutex<Option<WsIdentity>>>);

impl Standing {
    /// From now on the socket acts for `identity`; `None` is a development
    /// build's user, who has nothing to lose.
    pub fn set(&self, identity: Option<WsIdentity>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = identity;
    }

    /// Whether the caller could still open this socket.
    async fn holds(&self, route: &SocketRoute, nostr: &NostrService) -> bool {
        let identity = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(identity) = identity else {
            return true;
        };
        let pubkey = &identity.pubkey;
        if !identity.proof.still_proves(pubkey, nostr).await {
            info!(
                "{}: the {:?} of {pubkey} has ended",
                route.path, identity.proof
            );
            return false;
        }
        // Some handlers send more to a power user, as decided at the sign-in,
        // so whoever had that level must keep it.
        let needed = if route.sign_in == SignIn::OnUpgradeOrFrame {
            // Speech reads the role for each frame, and says so when it refuses.
            return true;
        } else if identity.access.has_permission(&AccessLevel::PowerUser) {
            AccessLevel::PowerUser
        } else {
            route.level.clone()
        };
        if needed == AccessLevel::ReadOnly {
            return true;
        }
        let access = effective_access_level(pubkey, nostr).await;
        let holds = access.has_permission(&needed);
        if !holds {
            info!(
                "{}: {pubkey} now has {access:?}, not {needed:?}",
                route.path
            );
        }
        holds
    }
}

/// How long the server may take to let go of a socket whose caller's standing is
/// lost. One it cannot write to is not let go of at all, and is cut then.
const LET_GO: Duration = Duration::from_millis(100);
/// How long the connection then has to end by itself before it is cut too.
const CUT_AFTER: Duration = Duration::from_secs(1);

/// Whether an open socket's caller still has the standing it needs.
#[derive(Clone)]
struct Check {
    standing: Standing,
    route: &'static SocketRoute,
    nostr: Option<NostrService>,
}

impl Check {
    async fn holds(&self) -> bool {
        match &self.nostr {
            Some(nostr) => self.standing.holds(self.route, nostr).await,
            None => true,
        }
    }
}

/// Watch one socket until its `body` is dropped; when `check` fails, end it.
///
/// This is not left to the handler, nor to anything it is polled with: while a
/// client does not read, the server cannot write to it and polls neither. The
/// bytes already handed to the operating system are discarded with the
/// connection, if the server was given a hold on it ([`ConnTransport`]).
async fn watch(
    check: Check,
    mut changes: tokio::sync::watch::Receiver<()>,
    lost: tokio::sync::watch::Sender<bool>,
    connection: Option<ConnHold>,
) {
    let mut tick = tokio::time::interval(STANDING_CHECK);
    loop {
        tokio::select! {
            _ = lost.closed() => return,
            Ok(()) = changes.changed() => {}
            _ = tick.tick() => {}
        }
        if !check.holds().await {
            break;
        }
    }
    lost.send_replace(true);
    if tokio::time::timeout(LET_GO, lost.closed()).await.is_ok() {
        tokio::time::sleep(CUT_AFTER).await;
    }
    if let Some(connection) = connection {
        connection.cut();
    }
}

/// Resolves when the watching task says the standing is lost.
async fn standing_lost(mut lost: tokio::sync::watch::Receiver<bool>) {
    if lost.wait_for(|lost| *lost).await.is_err() {
        // The task has ended without saying so: the runtime is stopping.
        std::future::pending().await
    }
}

/// What the client sends, for as long as the standing holds. Its end stops the
/// socket's actor.
fn while_standing(
    stream: web::Payload,
    check: Check,
    lost: tokio::sync::watch::Receiver<bool>,
) -> impl Stream<Item = Result<Bytes, PayloadError>> {
    stream
        .then(move |data| {
            let check = check.clone();
            async move { check.holds().await.then_some(data) }
        })
        .take_while(|data| std::future::ready(data.is_some()))
        .filter_map(std::future::ready)
        .take_until(Box::pin(standing_lost(lost)))
}

/// What the handler sends, for as long as the standing holds.
struct WhileStanding {
    body: BoxBody,
    lost: std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>,
}

impl MessageBody for WhileStanding {
    type Error = Box<dyn std::error::Error>;

    fn size(&self) -> BodySize {
        self.body.size()
    }

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Bytes, Self::Error>>> {
        if self.lost.as_mut().poll(cx).is_ready() {
            // Not polled again: the end of the body ends the response.
            return std::task::Poll::Ready(None);
        }
        std::pin::Pin::new(&mut self.body).poll_next(cx)
    }
}

/// An upgrade that passed its route's checks.
pub(crate) struct Admission {
    route: &'static SocketRoute,
    /// Who the upgrade proved the caller to be. `None` only where the route
    /// lets them sign in afterwards, or in a development build with
    /// `ALLOW_INSECURE_DEFAULTS`.
    pub identity: Option<WsIdentity>,
    standing: Standing,
    nostr: Option<NostrService>,
}

impl Admission {
    /// Where a handler records a later sign-in on this socket.
    pub fn standing(&self) -> Standing {
        self.standing.clone()
    }

    /// Open the socket.
    pub fn start<A>(
        self,
        actor: A,
        req: &HttpRequest,
        stream: web::Payload,
    ) -> Result<HttpResponse, actix_web::Error>
    where
        A: Actor<Context = ws::WebsocketContext<A>>
            + StreamHandler<Result<ws::Message, ws::ProtocolError>>,
    {
        let check = Check {
            standing: self.standing,
            route: self.route,
            nostr: self.nostr,
        };
        let (says_lost, lost) = tokio::sync::watch::channel(false);
        let stream = while_standing(stream, check.clone(), lost.clone());
        let builder =
            ws::WsResponseBuilder::new(actor, req, stream).protocols(self.route.protocols);
        let response = match self.route.max_frame {
            Some(bytes) => builder.frame_size(bytes).start(),
            None => builder.start(),
        }?;
        // Changes from here on: one made since the upgrade was admitted is seen
        // by the first look, which is at once.
        let changes = crate::services::standing::subscribe();
        let connection = req.conn_data::<ConnTransport>().map(ConnTransport::hold);
        actix_web::rt::spawn(watch(check, changes, says_lost, connection));
        Ok(response.map_body(|_, body| {
            let lost = Box::pin(standing_lost(lost));
            BoxBody::new(WhileStanding { body, lost })
        }))
    }
}

/// Apply the route's rules to an upgrade. `Err` is the response to send.
pub(crate) async fn admit(
    req: &HttpRequest,
    nostr: Option<&NostrService>,
) -> Result<Admission, HttpResponse> {
    let pattern = req.match_pattern().unwrap_or_default();
    let Some(route) = SOCKET_ROUTES.iter().find(|r| r.path == pattern) else {
        log::error!("socket route {pattern:?} is not in SOCKET_ROUTES, so it stays closed");
        return Err(HttpResponse::NotFound().finish());
    };
    let client = extract_client_id(req);
    if !WEBSOCKET_RATE_LIMITER.is_allowed(&client) {
        warn!("WebSocket rate limit exceeded on {pattern} for client: {client}");
        return Err(create_rate_limit_response(&client, &WEBSOCKET_RATE_LIMITER)
            .unwrap_or_else(|_| HttpResponse::TooManyRequests().finish()));
    }
    check_origin(req, route.origin)?;
    if route.shut_in_a_demo() && crate::middleware::public_demo::public_demo_read_only() {
        warn!("PUBLIC_DEMO: refused an upgrade on {pattern} (read-only mode)");
        return Err(HttpResponse::Forbidden().json(serde_json::json!({
            "error": "read_only_demo",
            "message": "This is a public read-only demo; this connection is disabled.",
        })));
    }

    let identity = match route.sign_in {
        SignIn::Challenge => None,
        when => {
            let found = upgrade_identity(req, route, nostr).await?;
            if found.is_none() && when == SignIn::OnUpgrade && !is_insecure_defaults_allowed() {
                warn!("SECURITY: unsigned WebSocket upgrade on {pattern} from {client} refused");
                return Err(HttpResponse::Unauthorized()
                    .json(serde_json::json!({"error": "Authentication required"})));
            }
            found
        }
    };
    if let Some(identity) = &identity {
        if !identity.access.has_permission(&route.level) {
            warn!(
                "WebSocket upgrade on {pattern} by {} refused: {:?} lacks {:?}",
                identity.pubkey, identity.access, route.level
            );
            return Err(
                HttpResponse::Forbidden().body("Insufficient permissions for this operation")
            );
        }
        info!("WebSocket {pattern} opened by {}", identity.pubkey);
    }
    let standing = Standing::default();
    standing.set(identity.clone());
    Ok(Admission {
        route,
        identity,
        standing,
        nostr: nostr.cloned(),
    })
}

/// Refuse an upgrade whose Origin is not ours, or that names none where one is
/// required.
fn check_origin(req: &HttpRequest, rule: OriginRule) -> Result<(), HttpResponse> {
    let insecure = is_insecure_defaults_allowed();
    let Some(header) = req.headers().get("Origin") else {
        if rule == OriginRule::IfSent || insecure {
            return Ok(());
        }
        warn!("WebSocket upgrade on {} refused: no Origin", req.path());
        return Err(
            HttpResponse::BadRequest().body("Origin header required for WebSocket connections")
        );
    };
    let origin = header.to_str().unwrap_or("");
    // Development builds with ALLOW_INSECURE_DEFAULTS also accept the usual
    // local development servers.
    const DEV_PAGES: [&str; 7] = [
        "http://localhost:3000",
        "http://localhost:3001",
        "https://localhost:3001",
        "http://127.0.0.1:3000",
        "https://127.0.0.1:3001",
        "http://localhost:5173",
        "https://localhost:5173",
    ];
    if OwnOrigins::from_env().allows_page(origin, req) || (insecure && DEV_PAGES.contains(&origin))
    {
        return Ok(());
    }
    warn!(
        "WebSocket upgrade on {} refused: origin {origin:?} is not in \
         CORS_ALLOWED_ORIGINS or VISIONCLAW_PUBLIC_ORIGINS",
        req.path()
    );
    Err(HttpResponse::Forbidden().body("Origin not allowed for WebSocket connections"))
}

/// The identity an upgrade proves: `Ok(None)` when it carries no credential, a
/// refusal when it carries one that does not verify.
async fn upgrade_identity(
    req: &HttpRequest,
    route: &SocketRoute,
    nostr: Option<&NostrService>,
) -> Result<Option<WsIdentity>, HttpResponse> {
    let refused = |why: String| {
        warn!(
            "SECURITY: WebSocket upgrade on {} refused: {why}",
            req.path()
        );
        HttpResponse::Unauthorized().body("Invalid or expired WebSocket credential")
    };
    let credential = ws_auth::upgrade_credential(req).map_err(|e| refused(e.to_string()))?;
    if !route.sessions {
        match credential {
            Some((_, WsCredential::Nip98(_))) => {}
            Some(_) => return Err(refused("this route takes a signed event only".into())),
            None => return Ok(None),
        }
    }
    let Some((carrier, credential)) = credential else {
        return Ok(None);
    };
    match ws_auth::verify(nostr, &credential, &nip98_request_url(req)).await {
        Ok(identity) => {
            debug!("WebSocket {carrier:?} credential verified");
            Ok(Some(identity))
        }
        // A failed session token may fall back to an anonymous socket only in a
        // development build with ALLOW_INSECURE_DEFAULTS; a failed signature
        // never does.
        Err(e)
            if matches!(credential, WsCredential::Session { .. })
                && is_insecure_defaults_allowed() =>
        {
            warn!("SECURITY: {carrier:?} {e}, allowed as anonymous (dev build)");
            Ok(None)
        }
        Err(e) => Err(refused(format!("{carrier:?} {e}"))),
    }
}

#[cfg(test)]
mod tests {
    //! No socket outside the table. What each route then refuses is tested over
    //! real connections in `tests/speech_socket_auth.rs`.
    use super::*;
    use std::path::{Path, PathBuf};

    /// What the handler still has to send is not taken once the standing is lost.
    #[tokio::test]
    async fn a_body_ends_when_the_standing_is_lost() {
        let (says_lost, lost) = tokio::sync::watch::channel(false);
        let more = futures_util::stream::repeat_with(|| {
            Ok::<_, std::convert::Infallible>(Bytes::from_static(b"more"))
        });
        let mut body = WhileStanding {
            body: BoxBody::new(actix_web::body::BodyStream::new(more)),
            lost: Box::pin(standing_lost(lost)),
        };
        assert!(matches!(body.size(), BodySize::Stream));
        let mut next =
            async || std::future::poll_fn(|cx| std::pin::Pin::new(&mut body).poll_next(cx)).await;
        assert_eq!(next().await.unwrap().unwrap(), "more");
        says_lost.send_replace(true);
        assert!(next().await.is_none());
    }

    #[test]
    fn a_read_only_demo_shuts_the_sockets_that_write() {
        let shut: Vec<_> = SOCKET_ROUTES
            .iter()
            .filter(|r| r.shut_in_a_demo())
            .map(|r| r.path)
            .collect();
        assert_eq!(
            shut,
            ["/wss/agent-events", "/ws/mcp-relay", "/ws/client-messages"]
        );
    }

    fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }

    /// Each source file of the server with its test module cut off.
    fn code() -> Vec<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        sources(&root.join("src"), &mut files);
        files
            .into_iter()
            .map(|p| {
                let text = std::fs::read_to_string(&p).unwrap();
                let code = text.split("#[cfg(test)]\nmod ").next().unwrap().to_string();
                (p.strip_prefix(root).unwrap().display().to_string(), code)
            })
            .collect()
    }

    #[test]
    fn a_socket_starts_only_from_an_admission() {
        // Every call that answers an upgrade.
        let starts = [
            "ws::start",
            "WsResponseBuilder",
            "ws::handshake",
            "handshake_with_protocols",
            "WebsocketContext::create",
            "WebsocketContext::with",
            "actix_ws::",
            "SWITCHING_PROTOCOLS",
            "SwitchingProtocols",
        ];
        for (file, code) in code() {
            if file.ends_with("socket_flow_handler/ws_upgrade.rs") {
                continue;
            }
            for (n, line) in code.lines().enumerate() {
                let line = line.split("//").next().unwrap();
                for call in starts {
                    assert!(!line.contains(call), "{file}:{}: {call}", n + 1);
                }
            }
        }
    }

    /// Which routes are mounted is tested in `api_routes`; here, that each row of
    /// the table has its own handler and that the handler asks for admission.
    #[test]
    fn as_many_handlers_ask_for_admission_as_there_are_routes() {
        let handler = regex::Regex::new(r"(?s)pub async fn (\w+)\([^{]*\{(.*?)\n\}").unwrap();
        let handlers: Vec<String> = code()
            .iter()
            .flat_map(|(_, c)| handler.captures_iter(c))
            .filter(|c| c[2].contains("ws_upgrade::admit("))
            .map(|c| c[1].to_string())
            .collect();
        assert_eq!(handlers.len(), SOCKET_ROUTES.len(), "{handlers:?}");
    }

    /// Who a caller is comes from a signature or a live session, so no source
    /// file reads the header in which a caller can name anyone.
    #[test]
    fn no_code_reads_an_identity_from_a_header() {
        for (file, code) in code() {
            for (n, line) in code.lines().enumerate() {
                let line = line.split("//").next().unwrap().to_ascii_lowercase();
                assert!(!line.contains("x-nostr-pubkey"), "{file}:{}", n + 1);
            }
        }
    }

    #[test]
    fn every_route_is_tried_over_real_connections() {
        let tests = include_str!("../../../tests/speech_socket_auth.rs");
        let tried = tests.split("const ROUTES").nth(1).unwrap();
        let tried = tried.split("];").next().unwrap();
        for route in SOCKET_ROUTES {
            assert!(tried.contains(&format!("\"{}\"", route.path)), "{route:?}");
        }
    }

    #[test]
    fn the_program_sockets_take_no_session_token() {
        let signed: Vec<_> = SOCKET_ROUTES
            .iter()
            .filter(|r| !r.sessions)
            .map(|r| r.path)
            .collect();
        assert_eq!(
            signed,
            [
                "/wss/agent-events",
                "/ws/mcp-relay",
                "/ws/client-messages",
                "/api/multi-mcp/ws"
            ]
        );
    }

    #[test]
    fn only_a_challenge_or_a_frame_replaces_signing_the_upgrade() {
        let later: Vec<_> = SOCKET_ROUTES
            .iter()
            .filter(|r| r.sign_in != SignIn::OnUpgrade)
            .map(|r| r.path)
            .collect();
        assert_eq!(later, ["/ws/speech", "/ws/presence"]);
    }
}
