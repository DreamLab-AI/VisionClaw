//! Headset decisions signed by the human's own remote signer (NIP-46).
//!
//! Owner ruling, 2026-12-20: "go with NIP-46 for the headset". The headset
//! holds only a device key (`XR_NOSTR_SECRET`), which authenticates its
//! requests and is never a human's. For the headset to make an attributed
//! decision, the HUMAN'S OWN signer must sign the kind-31403, with the human's
//! key never leaving that signer and never reaching the headset or this
//! server. This server is therefore the NIP-46 ("Nostr Connect") client on the
//! headset's behalf:
//!
//! * **Pairing.** A signed-in human (a control-centre session, NIP-98) gives a
//!   `bunker://` URI from their signer and names the headset's device key. The
//!   server generates a per-pairing client key with the library, connects to
//!   the signer (`connect`, with the URI's secret), asks it for the user's
//!   public key (`get_public_key`) and refuses the pairing unless that key is
//!   the signed-in human's. It stores only the signer's public key, the relay
//!   list, the human and device public keys and its own client key
//!   ([`PairingStore`]); never a user secret. Unpairing deletes the row and
//!   with it the client key.
//! * **Pairing by code (`nostrconnect://`).** The other NIP-46 direction: the
//!   control centre asks for a code ([`begin_nostrconnect`]), the server makes
//!   the per-pairing client key and a random one-time secret, and shows a
//!   `nostrconnect://` URI that the human's signer scans. The server is
//!   SUBSCRIBED on the relays before the URI is shown (kind 24133 is ephemeral
//!   and relays do not store it) and waits up to [`NOSTRCONNECT_WAIT`] for a
//!   `connect` RESPONSE addressed to the client key whose result equals the
//!   secret; the author of that event is the remote signer's key. From there it
//!   is the same as the `bunker://` path: [`confirm_and_build`] asks the signer
//!   for `get_public_key` and refuses unless it is the signed-in human's.
//!   A connect response with any other secret is ignored.
//! * **Deciding.** The headset sends a decision intent (case, action, the
//!   human's own reasoning) over its NIP-98 channel. The server looks up the
//!   pairing BY THE DEVICE KEY the request authenticated with (an unbound
//!   device is refused), builds the unsigned kind-31403 exactly as the
//!   control centre does ([`crate::services::signed_decision::decision_template`]),
//!   sends `sign_event` to the paired signer and waits with a timeout. The
//!   human approves on their signer. The returned event must be the one asked
//!   for (same pubkey, time, kind, tags and content) and verify; it then goes
//!   through the same signed-decision ingest as any other decision.
//!
//! No cryptography is written here: key generation, NIP-44 encryption of the
//! NIP-46 messages, the message types and event signing/verification are the
//! `nostr` crate's (0.43.1, features `nip44` and `nip46`, the version under the
//! `nostr-sdk` relay pool already in the tree). Its known properties are in
//! ADR-2233; among them, it refuses plaintexts over 65,408 bytes, and NIP-46
//! messages here are a few hundred bytes. None is worked around here.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use crate::utils::log_filter::{origin, origins_only};
use async_trait::async_trait;
use async_wsocket::futures_util::stream::SplitSink;
use async_wsocket::futures_util::{Sink, SinkExt, StreamExt, TryStreamExt};
use async_wsocket::{ConnectionMode, Message as WebSocketMessage, WebSocket};
use log::{debug, warn};
use nostr_sdk::pool::transport::error::TransportError as WebSocketError;
use nostr_sdk::pool::transport::websocket::{BoxSink, BoxStream, WebSocketTransport};
use nostr_sdk::prelude::*;
use serde::Serialize;
use tokio_rusqlite::Connection;

/// How long the server waits for the human to approve on their signer, in
/// seconds. Default [`DEFAULT_SIGNER_TIMEOUT_SECS`].
pub const SIGNER_TIMEOUT_ENV: &str = "VISIONCLAW_HEADSET_SIGNER_TIMEOUT_SECS";

/// Default wait for the human's signer.
pub const DEFAULT_SIGNER_TIMEOUT_SECS: u64 = 120;

/// Wait for each of the signer's answers to `connect` and `get_public_key` at
/// pairing. Two of these fit inside the route's 110 s request timeout
/// (`main.rs`), which fits inside nginx's 120 s `/api` read timeout.
pub const PAIRING_TIMEOUT: Duration = Duration::from_secs(50);

/// How long a `nostrconnect://` code stays valid: the server listens on the
/// relays for the signer's connect response for this long (five minutes), then
/// gives up and reports `timed_out`.
pub const NOSTRCONNECT_WAIT: Duration = Duration::from_secs(300);

/// The app name shown in the signer when it scans a `nostrconnect://` code.
pub const NOSTRCONNECT_APP_NAME: &str = "VisionClaw";

/// The most relays a `nostrconnect://` code may name.
pub const MAX_NOSTRCONNECT_RELAYS: usize = 8;

/// The configured signer timeout.
pub fn signer_timeout_from_env() -> Duration {
    std::env::var(SIGNER_TIMEOUT_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|s| *s > 0)
        .map(Duration::from_secs)
        .unwrap_or(Duration::from_secs(DEFAULT_SIGNER_TIMEOUT_SECS))
}

// ---------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------

/// Why a relay round trip failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// No matching answer arrived in time.
    TimedOut,
    /// The relays could not be reached or refused the request.
    Relay(String),
}

/// Carries NIP-46 events between this server (the client) and a remote
/// signer. The production implementation is [`RelayTransport`]; tests use an
/// in-process signer built from the same library at this boundary.
#[async_trait]
pub trait Nip46Transport: Send + Sync {
    /// Publish `request` (a kind-24133 event already signed by the client key)
    /// to `relays` and return the first kind-24133 event authored by `signer`
    /// and addressed to `client` for which `matches` holds, or
    /// [`TransportError::TimedOut`] after `timeout`.
    async fn round_trip(
        &self,
        relays: &[RelayUrl],
        request: &Event,
        signer: &PublicKey,
        client: &PublicKey,
        matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
        timeout: Duration,
    ) -> Result<Event, TransportError>;

    /// Subscribe on `relays` to kind-24133 events addressed to `client` (from
    /// any author) and return the first for which `matches` holds, or
    /// [`TransportError::TimedOut`] after `timeout`. Publishes nothing. The
    /// subscription is in place before this future first yields to the caller's
    /// wait, so an answer sent after the call starts is not missed.
    async fn listen(
        &self,
        relays: &[RelayUrl],
        client: &PublicKey,
        matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
        timeout: Duration,
    ) -> Result<Event, TransportError>;
}

/// The production transport: a short-lived `nostr-sdk` relay pool per round
/// trip, subscribed to the signer's answers before the request is sent.
///
/// The relays come from the caller (a `bunker://` URI, or the list for a
/// `nostrconnect://` code), so each is checked before a socket is opened: a
/// host with any address that is not public (loopback, private, link-local,
/// cloud metadata and the other reserved ranges) is refused. The relays the
/// operator configured for this server are exempt, so a private relay still
/// works once it is configured. The connection then goes to the addresses that
/// were checked ([`PinnedTransport`]), not to a second DNS answer.
#[derive(Debug, Clone)]
pub struct RelayTransport {
    operator_relays: Vec<RelayUrl>,
    resolve: Resolve,
}

/// Looks up the addresses of a host name and port. The system resolver, except
/// in tests.
type Resolve =
    fn(String, u16) -> futures::future::BoxFuture<'static, std::io::Result<Vec<SocketAddr>>>;

fn system_resolver(
    host: String,
    port: u16,
) -> futures::future::BoxFuture<'static, std::io::Result<Vec<SocketAddr>>> {
    Box::pin(async move { Ok(tokio::net::lookup_host((host, port)).await?.collect()) })
}

impl Default for RelayTransport {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl RelayTransport {
    /// A transport that may also reach `operator_relays`, wherever they are.
    pub fn new(operator_relays: Vec<RelayUrl>) -> Self {
        Self {
            operator_relays,
            resolve: system_resolver,
        }
    }

    /// The transport of a running server: `FORUM_RELAY_URL` and
    /// `NOSTR_RELAY_URL` are the operator's relays.
    pub fn from_env() -> Self {
        Self::new(
            ["FORUM_RELAY_URL", "NOSTR_RELAY_URL"]
                .iter()
                .filter_map(|name| std::env::var(name).ok())
                .filter_map(|url| RelayUrl::parse(url.trim()).ok())
                .collect(),
        )
    }

    /// The addresses a connection to `relay` may use, or a refusal: every
    /// address of a relay the operator did not configure must be public. The
    /// reason is the same for an internal address and for a name that does not
    /// resolve, so the answer does not map the internal network.
    async fn admit(&self, relay: &RelayUrl) -> Result<Vec<SocketAddr>, TransportError> {
        let addresses = self.addresses(relay).await;
        if self.operator_relays.contains(relay) {
            if addresses.is_empty() {
                return Err(TransportError::Relay(format!(
                    "relay {} could not be resolved",
                    origin(relay.as_str())
                )));
            }
            return Ok(addresses);
        }
        if !addresses.is_empty() && addresses.iter().all(|a| is_public(a.ip())) {
            return Ok(addresses);
        }
        Err(TransportError::Relay(format!(
            "relay {} is not at a public address; use a public relay, or one this server's operator configured",
            origin(relay.as_str())
        )))
    }

    /// Every address of `relay`'s host; empty when it has none.
    async fn addresses(&self, relay: &RelayUrl) -> Vec<SocketAddr> {
        let url: &Url = relay.into();
        let port = url.port_or_known_default().unwrap_or(443);
        match url.host() {
            Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(ip.into(), port)],
            Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(ip.into(), port)],
            Some(url::Host::Domain(name)) => {
                let lookup = (self.resolve)(name.to_owned(), port);
                match tokio::time::timeout(Duration::from_secs(5), lookup).await {
                    Ok(Ok(found)) => found,
                    _ => Vec::new(),
                }
            }
            None => Vec::new(),
        }
    }

    /// One short-lived relay pool: connect, subscribe with `filter`, publish
    /// `request` if there is one (after subscribing), and return the first
    /// kind-24133 event `accept` takes, or time out.
    async fn session(
        &self,
        relays: &[RelayUrl],
        filter: Filter,
        request: Option<&Event>,
        accept: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
        timeout: Duration,
    ) -> Result<Event, TransportError> {
        let mut pins = HashMap::new();
        for relay in relays {
            pins.insert(Url::from(relay.clone()), self.admit(relay).await?);
        }
        let deadline = tokio::time::Instant::now() + timeout;
        let pool = Client::builder()
            .websocket_transport(PinnedTransport { pins })
            .build();
        for relay in relays {
            pool.add_relay(relay.clone()).await.map_err(|e| {
                TransportError::Relay(format!(
                    "add relay {}: {}",
                    origin(relay.as_str()),
                    origins_only(&e.to_string())
                ))
            })?;
        }
        pool.connect().await;
        pool.wait_for_connection(timeout.min(Duration::from_secs(10)))
            .await;

        let result = async {
            let mut notifications = pool.notifications();
            pool.subscribe(filter, None).await.map_err(|e| {
                TransportError::Relay(format!("subscribe: {}", origins_only(&e.to_string())))
            })?;
            if let Some(request) = request {
                pool.send_event(request).await.map_err(|e| {
                    TransportError::Relay(format!("publish: {}", origins_only(&e.to_string())))
                })?;
            }
            loop {
                let next = tokio::time::timeout_at(deadline, notifications.recv())
                    .await
                    .map_err(|_| TransportError::TimedOut)?;
                match next {
                    Ok(RelayPoolNotification::Event { event, .. }) => {
                        let event = *event;
                        if event.kind == Kind::NostrConnect && accept(&event) {
                            return Ok(event);
                        }
                    }
                    Ok(RelayPoolNotification::Shutdown) => {
                        return Err(TransportError::Relay("relay pool shut down".into()))
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                        debug!("[headset-signer] notification stream lagged by {n}");
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        return Err(TransportError::Relay("relay pool closed".into()))
                    }
                }
            }
        }
        .await;
        pool.shutdown().await;
        result
    }
}

#[async_trait]
impl Nip46Transport for RelayTransport {
    async fn round_trip(
        &self,
        relays: &[RelayUrl],
        request: &Event,
        signer: &PublicKey,
        client: &PublicKey,
        matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
        timeout: Duration,
    ) -> Result<Event, TransportError> {
        let filter = Filter::new()
            .kind(Kind::NostrConnect)
            .author(*signer)
            .pubkey(*client)
            .since(Timestamp::from(
                request.created_at.as_u64().saturating_sub(10),
            ));
        let signer = *signer;
        let accept = move |e: &Event| e.pubkey == signer && matches(e);
        self.session(relays, filter, Some(request), &accept, timeout)
            .await
    }

    async fn listen(
        &self,
        relays: &[RelayUrl],
        client: &PublicKey,
        matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
        timeout: Duration,
    ) -> Result<Event, TransportError> {
        let filter = Filter::new()
            .kind(Kind::NostrConnect)
            .pubkey(*client)
            .since(Timestamp::from(
                Timestamp::now().as_u64().saturating_sub(10),
            ));
        self.session(relays, filter, None, matches, timeout).await
    }
}

// ---------------------------------------------------------------------------
// The NIP-46 client
// ---------------------------------------------------------------------------

/// A headset's binding to a human's remote signer.
#[derive(Clone)]
pub struct SignerPairing {
    /// The human who paired (their own public key; the signer must sign as it).
    pub human_pubkey: PublicKey,
    /// The headset's device key (hex), the identity its NIP-98 requests carry.
    pub device_pubkey: String,
    /// The remote signer's public key (from the `bunker://` URI).
    pub signer_pubkey: PublicKey,
    /// Relays the signer listens on.
    pub relays: Vec<RelayUrl>,
    /// This server's per-pairing client key. Never logged or serialised
    /// except into the pairing store.
    client_keys: Keys,
}

impl std::fmt::Debug for SignerPairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignerPairing")
            .field("human_pubkey", &self.human_pubkey.to_hex())
            .field("device_pubkey", &self.device_pubkey)
            .field("signer_pubkey", &self.signer_pubkey.to_hex())
            .field("relays", &self.relays)
            .field("client_pubkey", &self.client_keys.public_key().to_hex())
            .finish()
    }
}

/// The public view of a pairing, for the control centre.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PairingView {
    pub device_pubkey: String,
    pub human_pubkey: String,
    pub signer_pubkey: String,
    pub relays: Vec<String>,
    pub client_pubkey: String,
}

impl SignerPairing {
    /// The client key's public half.
    pub fn client_pubkey(&self) -> PublicKey {
        self.client_keys.public_key()
    }

    /// The public view (no secret).
    pub fn view(&self) -> PairingView {
        PairingView {
            device_pubkey: self.device_pubkey.clone(),
            human_pubkey: self.human_pubkey.to_hex(),
            signer_pubkey: self.signer_pubkey.to_hex(),
            relays: self.relays.iter().map(|r| r.to_string()).collect(),
            client_pubkey: self.client_pubkey().to_hex(),
        }
    }
}

/// Why pairing or signing failed. Each has a stable machine code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignerError {
    /// The URI is not a usable `bunker://` URI.
    BadUri(String),
    /// The device key is not a 64-character hex public key.
    BadDevice(String),
    /// The relay list for a `nostrconnect://` code is empty, too long or has an
    /// address that is not a websocket relay URL.
    BadRelays(String),
    /// The signer did not answer in time.
    TimedOut,
    /// The relays failed.
    Transport(String),
    /// The signer answered with an error (for example, the human declined).
    Refused(String),
    /// The signer's answer did not follow NIP-46.
    Protocol(String),
    /// The signer signs as a different user than the signed-in human.
    WrongUser { expected: String, got: String },
    /// The signer returned a different event than it was asked to sign.
    Altered(String),
}

impl SignerError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadUri(_) => "signer_uri_invalid",
            Self::BadDevice(_) => "device_key_invalid",
            Self::BadRelays(_) => "relays_invalid",
            Self::TimedOut => "signer_timed_out",
            Self::Transport(_) => "signer_unreachable",
            Self::Refused(_) => "signer_refused",
            Self::Protocol(_) => "signer_protocol_error",
            Self::WrongUser { .. } => "signer_user_mismatch",
            Self::Altered(_) => "signer_altered_event",
        }
    }

    /// Human-readable explanation.
    pub fn message(&self) -> String {
        match self {
            Self::BadUri(m)
            | Self::BadDevice(m)
            | Self::BadRelays(m)
            | Self::Transport(m)
            | Self::Protocol(m) => m.clone(),
            Self::TimedOut => "the signer did not answer in time".into(),
            Self::Refused(m) => format!("the signer refused: {m}"),
            Self::WrongUser { expected, got } => {
                format!("the signer signs as {got}, not as the signed-in human {expected}")
            }
            Self::Altered(m) => {
                format!("the signer returned a different event than it was asked to sign: {m}")
            }
        }
    }
}

impl std::fmt::Display for SignerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl From<TransportError> for SignerError {
    fn from(e: TransportError) -> Self {
        match e {
            TransportError::TimedOut => Self::TimedOut,
            TransportError::Relay(m) => Self::Transport(m),
        }
    }
}

/// Decrypt a kind-24133 event addressed to `client_keys` into a NIP-46
/// message (the library's NIP-44 and message parser).
fn open_message(client_keys: &Keys, event: &Event) -> Option<NostrConnectMessage> {
    let plain = nip44::decrypt(client_keys.secret_key(), &event.pubkey, &event.content).ok()?;
    NostrConnectMessage::from_json(plain).ok()
}

/// Send one NIP-46 request and return the raw `(result, error)` of its
/// response. An `auth_url` interim answer is skipped: the real answer follows
/// under the same id.
async fn call(
    transport: &dyn Nip46Transport,
    client_keys: &Keys,
    signer: &PublicKey,
    relays: &[RelayUrl],
    request: &NostrConnectRequest,
    timeout: Duration,
) -> Result<(Option<String>, Option<String>), SignerError> {
    let message = NostrConnectMessage::request(request);
    let id = message.id().to_string();
    let event = EventBuilder::nostr_connect(client_keys, *signer, message)
        .map_err(|e| SignerError::Protocol(format!("build request: {e}")))?
        .sign_with_keys(client_keys)
        .map_err(|e| SignerError::Protocol(format!("sign request: {e}")))?;
    let matcher_keys = client_keys.clone();
    let matcher_id = id.clone();
    let matches = move |e: &Event| {
        e.verify().is_ok()
            && matches!(
                open_message(&matcher_keys, e),
                Some(NostrConnectMessage::Response { ref id, ref result, .. })
                    if *id == matcher_id && result.as_deref() != Some("auth_url")
            )
    };
    let answer = transport
        .round_trip(
            relays,
            &event,
            signer,
            &client_keys.public_key(),
            &matches,
            timeout,
        )
        .await?;
    match open_message(client_keys, &answer) {
        Some(NostrConnectMessage::Response { result, error, .. }) => Ok((result, error)),
        _ => Err(SignerError::Protocol(
            "the signer's answer is not a NIP-46 response".into(),
        )),
    }
}

/// Turn a raw response into the typed result for `method`, mapping a signer
/// error to [`SignerError::Refused`].
fn typed(
    method: NostrConnectMethod,
    result: Option<String>,
    error: Option<String>,
) -> Result<ResponseResult, SignerError> {
    if let Some(error) = error.filter(|e| !e.trim().is_empty()) {
        return Err(SignerError::Refused(error));
    }
    let result = result.ok_or_else(|| SignerError::Protocol("empty response".into()))?;
    let parsed = ResponseResult::parse(method, result)
        .map_err(|e| SignerError::Protocol(format!("{method} response: {e}")))?;
    if parsed.is_error() {
        return Err(SignerError::Refused("the signer answered 'error'".into()));
    }
    Ok(parsed)
}

/// Whether `ip` is a public address, by the address classes of the embedded
/// pod (`solid_pod_rs`).
#[cfg(feature = "solid-pod-embed")]
fn is_public(ip: std::net::IpAddr) -> bool {
    use solid_pod_rs::security::ssrf::{IpClass, SsrfPolicy};
    SsrfPolicy::classify(ip) == IpClass::Public
}

/// Without the embedded pod there is no address classifier in this build, so
/// only the operator's relays are reachable.
#[cfg(not(feature = "solid-pod-embed"))]
fn is_public(_ip: std::net::IpAddr) -> bool {
    false
}

/// The relay pool's websocket connection, made to the addresses
/// [`RelayTransport::admit`] returned. It looks no name up, so a DNS answer
/// that changes after the check changes nothing, on a reconnection either. The
/// relay's own URL is still what TLS verifies and the `Host` header names.
#[derive(Debug)]
struct PinnedTransport {
    pins: HashMap<Url, Vec<SocketAddr>>,
}

impl WebSocketTransport for PinnedTransport {
    fn support_ping(&self) -> bool {
        true
    }

    fn connect<'a>(
        &'a self,
        url: &'a Url,
        _mode: &'a ConnectionMode,
        timeout: Duration,
    ) -> BoxedFuture<'a, Result<(BoxSink, BoxStream), WebSocketError>> {
        Box::pin(async move {
            let addresses = self.pins.get(url).ok_or_else(|| {
                WebSocketError::backend(std::io::Error::other("the relay was not checked"))
            })?;
            let open = async {
                let tcp = tokio::net::TcpStream::connect(&addresses[..])
                    .await
                    .map_err(WebSocketError::backend)?;
                tokio_tungstenite_026::client_async_tls(url.as_str(), tcp)
                    .await
                    .map_err(WebSocketError::backend)
            };
            let (stream, _) = tokio::time::timeout(timeout, open)
                .await
                .map_err(WebSocketError::backend)??;
            let (sink, stream) = WebSocket::Tokio(stream).split();
            Ok((
                Box::new(PinnedSink(sink)) as BoxSink,
                Box::new(stream.map_err(WebSocketError::backend)) as BoxStream,
            ))
        })
    }
}

/// The sending half with the pool's error type. `sink_map_err` would do, but it
/// panics when polled again after an error (rust-nostr issue 984).
struct PinnedSink(SplitSink<WebSocket, WebSocketMessage>);

impl Sink<WebSocketMessage> for PinnedSink {
    type Error = WebSocketError;

    fn poll_ready(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.0.poll_ready_unpin(cx).map_err(WebSocketError::backend)
    }

    fn start_send(mut self: Pin<&mut Self>, item: WebSocketMessage) -> Result<(), Self::Error> {
        self.0
            .start_send_unpin(item)
            .map_err(WebSocketError::backend)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.0.poll_flush_unpin(cx).map_err(WebSocketError::backend)
    }

    fn poll_close(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.0.poll_close_unpin(cx).map_err(WebSocketError::backend)
    }
}

/// Normalise and check the headset's device key (64-character hex).
fn normalise_device(device_pubkey: &str) -> Result<String, SignerError> {
    let device = device_pubkey.trim().to_ascii_lowercase();
    if !crate::uri::is_pubkey_hex(&device) {
        return Err(SignerError::BadDevice(
            "the headset's device key must be a 64-character hex public key".into(),
        ));
    }
    Ok(device)
}

/// The step both pairing paths end in: ask the (already connected) signer for
/// `get_public_key`, refuse unless it is `human`
/// ([`SignerError::WrongUser`]), and build the pairing around the client key.
async fn confirm_and_build(
    transport: &dyn Nip46Transport,
    client_keys: Keys,
    signer: PublicKey,
    relays: Vec<RelayUrl>,
    human: &PublicKey,
    device: String,
    timeout: Duration,
) -> Result<SignerPairing, SignerError> {
    let (result, error) = call(
        transport,
        &client_keys,
        &signer,
        &relays,
        &NostrConnectRequest::GetPublicKey,
        timeout,
    )
    .await?;
    let user = typed(NostrConnectMethod::GetPublicKey, result, error)?
        .to_get_public_key()
        .map_err(|e| SignerError::Protocol(format!("get_public_key: {e}")))?;
    if user != *human {
        return Err(SignerError::WrongUser {
            expected: human.to_hex(),
            got: user.to_hex(),
        });
    }
    Ok(SignerPairing {
        human_pubkey: *human,
        device_pubkey: device,
        signer_pubkey: signer,
        relays,
        client_keys,
    })
}

/// Pair a headset with the human's remote signer from a `bunker://` URI.
///
/// `human` is the signed-in human (their NIP-98 identity); `device_pubkey` is
/// the headset key they bind. The signer must accept `connect` and report
/// `human` as its user. Only a `bunker://` URI is accepted here; pairing by a
/// `nostrconnect://` code is [`begin_nostrconnect`] and [`complete_nostrconnect`].
pub async fn pair(
    transport: &dyn Nip46Transport,
    bunker_uri: &str,
    human: &PublicKey,
    device_pubkey: &str,
    timeout: Duration,
) -> Result<SignerPairing, SignerError> {
    let device = normalise_device(device_pubkey)?;
    let uri = NostrConnectURI::parse(bunker_uri.trim())
        .map_err(|e| SignerError::BadUri(format!("not a Nostr Connect URI: {e}")))?;
    let NostrConnectURI::Bunker {
        remote_signer_public_key,
        relays,
        secret,
    } = uri
    else {
        return Err(SignerError::BadUri(
            "give the bunker:// URI from your signer, or pair by code to use a nostrconnect:// link"
                .into(),
        ));
    };
    if relays.is_empty() {
        return Err(SignerError::BadUri(
            "the bunker:// URI names no relay".into(),
        ));
    }
    let client_keys = Keys::generate();

    let (result, error) = call(
        transport,
        &client_keys,
        &remote_signer_public_key,
        &relays,
        &NostrConnectRequest::Connect {
            public_key: remote_signer_public_key,
            secret: secret.clone(),
        },
        timeout,
    )
    .await?;
    // NIP-46: a signer answers `connect` with "ack", or with the secret the
    // URI carried. Anything else is not a connection.
    let echoed_secret = matches!((&result, &secret), (Some(r), Some(s)) if r == s);
    if !echoed_secret {
        typed(NostrConnectMethod::Connect, result, error)?
            .to_ack()
            .map_err(|e| SignerError::Protocol(format!("connect: {e}")))?;
    }

    confirm_and_build(
        transport,
        client_keys,
        remote_signer_public_key,
        relays,
        human,
        device,
        timeout,
    )
    .await
}

// ---------------------------------------------------------------------------
// Pairing by `nostrconnect://` code
// ---------------------------------------------------------------------------

/// A `nostrconnect://` code on offer: the per-pairing client key, the one-time
/// secret the signer must echo, and the URI that carries both the client's
/// public key and the secret. Holds the client key, so it is not `Debug`.
pub struct NostrConnectOffer {
    /// The URI to show (as text or a QR code) for the signer to scan.
    pub uri: String,
    human: PublicKey,
    device: String,
    relays: Vec<RelayUrl>,
    client_keys: Keys,
    secret: String,
}

/// Make a `nostrconnect://` code for `human` to pair the headset
/// `device_pubkey` over `relays`.
///
/// The client key is generated by the library; the secret is a random UUID (a
/// nonce, not a key). The URI is the library's [`NostrConnectURI::Client`]
/// (public key, relays, app metadata name [`NOSTRCONNECT_APP_NAME`]) with the
/// NIP-46 `secret` parameter appended, because the library's client variant has
/// no secret field. Nothing is sent: the caller starts [`complete_nostrconnect`]
/// before showing the URI.
pub fn begin_nostrconnect(
    human: &PublicKey,
    device_pubkey: &str,
    relays: &[String],
) -> Result<NostrConnectOffer, SignerError> {
    let device = normalise_device(device_pubkey)?;
    if relays.is_empty() {
        return Err(SignerError::BadRelays(
            "name at least one relay for the signer to answer on".into(),
        ));
    }
    if relays.len() > MAX_NOSTRCONNECT_RELAYS {
        return Err(SignerError::BadRelays(format!(
            "name at most {MAX_NOSTRCONNECT_RELAYS} relays"
        )));
    }
    let relays = relays
        .iter()
        .map(|r| {
            RelayUrl::parse(r.trim()).map_err(|e| {
                SignerError::BadRelays(format!("'{}' is not a relay URL: {e}", r.trim()))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let client_keys = Keys::generate();
    let secret = uuid::Uuid::new_v4().simple().to_string();
    let uri = format!(
        "{}&secret={secret}",
        NostrConnectURI::client(
            client_keys.public_key(),
            relays.iter().cloned(),
            NOSTRCONNECT_APP_NAME
        )
    );
    Ok(NostrConnectOffer {
        uri,
        human: *human,
        device,
        relays,
        client_keys,
        secret,
    })
}

/// Wait for the signer to scan `offer`, then finish exactly as the `bunker://`
/// path does.
///
/// Listens on the offer's relays (subscribing first) for up to `wait` for a
/// kind-24133 event addressed to the client key whose decrypted NIP-46 message
/// is a response with `result == secret`; its author is the remote signer. A
/// response with another secret is ignored. Then [`confirm_and_build`] asks that
/// signer for `get_public_key` (answer within `step_timeout`) and refuses
/// unless it is the signed-in human.
pub async fn complete_nostrconnect(
    transport: &dyn Nip46Transport,
    offer: NostrConnectOffer,
    wait: Duration,
    step_timeout: Duration,
) -> Result<SignerPairing, SignerError> {
    let NostrConnectOffer {
        human,
        device,
        relays,
        client_keys,
        secret,
        ..
    } = offer;
    let matcher_keys = client_keys.clone();
    let matches = move |e: &Event| {
        e.verify().is_ok()
            && matches!(
                open_message(&matcher_keys, e),
                Some(NostrConnectMessage::Response { ref result, .. })
                    if result.as_deref() == Some(secret.as_str())
            )
    };
    let connect = transport
        .listen(&relays, &client_keys.public_key(), &matches, wait)
        .await?;
    confirm_and_build(
        transport,
        client_keys,
        connect.pubkey,
        relays,
        &human,
        device,
        step_timeout,
    )
    .await
}

/// Where a `nostrconnect://` pairing stands. The control centre polls for it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum NostrConnectState {
    /// The code is shown and the server is listening for the signer.
    Waiting,
    /// The signer connected as the signed-in human and the pairing is saved.
    Paired { pairing: PairingView },
    /// Refused or failed, with the [`SignerError::code`] and message.
    Failed { code: String, error: String },
    /// Nobody scanned the code (or the signer did not answer) in time.
    TimedOut,
}

struct NostrConnectEntry {
    human: String,
    started: Instant,
    state: NostrConnectState,
}

/// In-memory table of `nostrconnect://` pairings in flight (lost on restart).
#[derive(Default)]
pub struct NostrConnectAttempts {
    inner: Mutex<HashMap<String, NostrConnectEntry>>,
}

impl NostrConnectAttempts {
    /// Start tracking a pairing for `human`; returns its id.
    pub fn start(&self, human: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        map.retain(|_, p| p.started.elapsed() < KEEP_FINISHED);
        map.insert(
            id.clone(),
            NostrConnectEntry {
                human: human.to_ascii_lowercase(),
                started: Instant::now(),
                state: NostrConnectState::Waiting,
            },
        );
        id
    }

    /// Record the outcome of pairing `id`.
    pub fn finish(&self, id: &str, state: NostrConnectState) {
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(p) = map.get_mut(id) {
            p.state = state;
        } else {
            warn!("[headset-signer] finished an unknown nostrconnect pairing {id}");
        }
    }

    /// The state of pairing `id`, only for the human who started it.
    pub fn state_for(&self, id: &str, human: &str) -> Option<NostrConnectState> {
        let map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        map.get(id)
            .filter(|p| p.human == human.to_ascii_lowercase())
            .map(|p| p.state.clone())
    }
}

/// Run one `nostrconnect://` pairing to its end and record it: wait for the
/// scan, confirm the user, save through [`PairingStore::save`] and set the
/// final state of `id` in `attempts`. Nothing is stored unless every check
/// passed.
pub async fn run_nostrconnect(
    hs: &HeadsetSigner,
    id: &str,
    offer: NostrConnectOffer,
    wait: Duration,
    step_timeout: Duration,
) -> NostrConnectState {
    let state = match complete_nostrconnect(hs.transport.as_ref(), offer, wait, step_timeout).await
    {
        Ok(pairing) => match hs.store.save(&pairing).await {
            Ok(()) => NostrConnectState::Paired {
                pairing: pairing.view(),
            },
            Err(e) => {
                warn!("[headset-signer] nostrconnect pairing save failed: {e}");
                NostrConnectState::Failed {
                    code: e.code().into(),
                    error: e.to_string(),
                }
            }
        },
        Err(SignerError::TimedOut) => NostrConnectState::TimedOut,
        Err(e) => NostrConnectState::Failed {
            code: e.code().into(),
            error: e.message(),
        },
    };
    hs.attempts.finish(id, state.clone());
    state
}

/// Ask the paired signer to sign `unsigned` (whose pubkey is the paired
/// human) and return the signed event, refusing any answer that is not that
/// exact event, correctly signed.
pub async fn request_signature(
    transport: &dyn Nip46Transport,
    pairing: &SignerPairing,
    unsigned: UnsignedEvent,
    timeout: Duration,
) -> Result<Event, SignerError> {
    let (result, error) = call(
        transport,
        &pairing.client_keys,
        &pairing.signer_pubkey,
        &pairing.relays,
        &NostrConnectRequest::SignEvent(unsigned.clone()),
        timeout,
    )
    .await?;
    let signed = typed(NostrConnectMethod::SignEvent, result, error)?
        .to_sign_event()
        .map_err(|e| SignerError::Protocol(format!("sign_event: {e}")))?;
    same_event(&unsigned, &signed)?;
    signed
        .verify()
        .map_err(|e| SignerError::Altered(format!("the signature does not verify: {e}")))?;
    Ok(signed)
}

/// The signed event must be the unsigned one asked for, field by field.
fn same_event(asked: &UnsignedEvent, got: &Event) -> Result<(), SignerError> {
    if got.pubkey != asked.pubkey {
        return Err(SignerError::Altered(format!(
            "signed by {} instead of {}",
            got.pubkey.to_hex(),
            asked.pubkey.to_hex()
        )));
    }
    if got.kind != asked.kind {
        return Err(SignerError::Altered(format!(
            "kind {} instead of {}",
            got.kind, asked.kind
        )));
    }
    if got.created_at != asked.created_at {
        return Err(SignerError::Altered("a different created_at".into()));
    }
    if got.content != asked.content {
        return Err(SignerError::Altered("different content".into()));
    }
    let tags = |t: &Tags| -> Vec<Vec<String>> { t.iter().map(|t| t.as_slice().to_vec()).collect() };
    if tags(&got.tags) != tags(&asked.tags) {
        return Err(SignerError::Altered("different tags".into()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Pairing store
// ---------------------------------------------------------------------------

/// Why [`PairingStore::save`] stored nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingSaveError {
    /// The device is paired to a different human, who must unpair it first.
    PairedToOther,
    /// The store failed.
    Store(String),
}

impl PairingSaveError {
    /// Stable machine-readable code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::PairedToOther => "device_paired_to_other",
            Self::Store(_) => "headset_signer_store",
        }
    }
}

impl std::fmt::Display for PairingSaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PairedToOther => {
                f.write_str("this headset is paired to someone else; they must unpair it first")
            }
            Self::Store(e) => f.write_str(e),
        }
    }
}

// ---------------------------------------------------------------------------
// Device possession: one-time pairing codes
// ---------------------------------------------------------------------------

/// How long a device pairing code stays valid.
pub const DEVICE_CODE_TTL: Duration = Duration::from_secs(300);
/// Characters of a device pairing code: no `0`/`O`, `1`/`I`/`L` look-alikes.
pub const DEVICE_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
/// Length of a device pairing code (about 40 bits).
pub const DEVICE_CODE_LEN: usize = 8;
/// Wrong guesses one human may make against a device's code; after that the
/// code no longer works for THAT human (it stays live for everyone else).
pub const DEVICE_CODE_MAX_FAILURES: u32 = 5;

/// One-time pairing codes that prove the device holds its key.
///
/// The headset asks for a code with a request signed by its device key
/// (NIP-98, verified by the same gate as every other device-signed request,
/// such as its decision intents), and shows the code. The human types it into
/// the pairing form; pairing is refused unless the code was issued to that
/// device key, is unexpired and unused. The device key is public; the code
/// can only be obtained by a request signed with the device's secret key, so a
/// pairing proves the device took part. No cryptography is written here: the
/// signature check is the existing NIP-98 verification, and the code is drawn
/// from the operating system's generator ([`rand::rngs::OsRng`]).
#[derive(Default)]
pub struct DeviceChallenges {
    inner: Mutex<HashMap<String, DeviceCode>>,
}

struct DeviceCode {
    code: String,
    issued: Instant,
    /// Wrong guesses per human (lowercase hex). Until the independent review
    /// of 2026-12-21 (second, finding 7) one shared counter withdrew the
    /// device's code after five wrong guesses by anyone, so any power user
    /// could deny a headset its pairing by guessing against its public key.
    failures: HashMap<String, u32>,
}

/// A code as the human typed it: spaces and hyphens dropped, upper case.
pub fn normalise_device_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_ascii_uppercase()
}

impl DeviceChallenges {
    /// Issue a fresh code to `device_pubkey` (lowercase hex), replacing any
    /// earlier one for that device.
    pub fn issue(&self, device_pubkey: &str) -> String {
        use rand::Rng;
        let mut rng = rand::rngs::OsRng;
        let code: String = (0..DEVICE_CODE_LEN)
            .map(|_| DEVICE_CODE_ALPHABET[rng.gen_range(0..DEVICE_CODE_ALPHABET.len())] as char)
            .collect();
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        map.retain(|_, c| c.issued.elapsed() < DEVICE_CODE_TTL);
        map.insert(
            device_pubkey.trim().to_ascii_lowercase(),
            DeviceCode {
                code: code.clone(),
                issued: Instant::now(),
                failures: HashMap::new(),
            },
        );
        code
    }

    /// Use up `code` for `device_pubkey` on behalf of `human` (the
    /// authenticated human pairing it). True only when it is the live code
    /// issued to that device and `human` has not used up their guesses; a
    /// correct code is removed (single use). Wrong guesses are counted per
    /// human: after [`DEVICE_CODE_MAX_FAILURES`] of them the code no longer
    /// works for that human, and stays live for everyone else.
    pub fn consume(&self, device_pubkey: &str, human: &str, code: &str) -> bool {
        use subtle::ConstantTimeEq;
        let device = device_pubkey.trim().to_ascii_lowercase();
        let human = human.trim().to_ascii_lowercase();
        let given = normalise_device_code(code);
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        let Some(entry) = map.get_mut(&device) else {
            return false;
        };
        if entry.issued.elapsed() >= DEVICE_CODE_TTL {
            map.remove(&device);
            return false;
        }
        let failures = entry.failures.entry(human).or_insert(0);
        if *failures >= DEVICE_CODE_MAX_FAILURES {
            return false;
        }
        let matches = given.len() == entry.code.len()
            && bool::from(given.as_bytes().ct_eq(entry.code.as_bytes()));
        if matches {
            map.remove(&device);
            return true;
        }
        *failures += 1;
        false
    }
}

/// Schema of the pairing store (its own file, `data/headset-signer.sqlite3`).
pub const PAIRING_SCHEMA: &str = r#"
PRAGMA secure_delete = ON;
CREATE TABLE IF NOT EXISTS headset_signer_pairings (
    device_pubkey      TEXT    PRIMARY KEY,
    human_pubkey       TEXT    NOT NULL,
    signer_pubkey      TEXT    NOT NULL,
    relays_json        TEXT    NOT NULL,
    client_secret_hex  TEXT    NOT NULL,
    created_at         INTEGER NOT NULL DEFAULT (unixepoch())
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS headset_signer_human_idx
    ON headset_signer_pairings(human_pubkey);
"#;

/// Durable pairings. Holds this server's per-pairing client secret keys, so
/// the file is created and kept at mode 0600 (owner read/write only), the same
/// protection the server's own panel key file has
/// ([`crate::services::acsp::key_file`]); it is not encrypted at rest.
/// `secure_delete` is on, so an unpaired client key is overwritten in the
/// file, not merely unlinked from the b-tree.
pub struct PairingStore {
    conn: Connection,
    path: PathBuf,
}

fn store_err<E: std::fmt::Display>(e: E) -> String {
    format!("headset signer store: {e}")
}

impl PairingStore {
    /// Close the database and wait until it is closed, so a test that reads
    /// the file does not race the close that a drop only starts.
    #[cfg(test)]
    pub(crate) async fn close(self) {
        self.conn.close().await.expect("close the store");
    }

    /// Open (or create) the store at `path` with owner-only permissions.
    pub async fn open(path: &Path) -> Result<Self, String> {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(store_err)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(store_err)?;
        // Re-assert: a file that already existed keeps its old mode otherwise.
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(store_err)?;
        drop(file);
        let conn = Connection::open(path).await.map_err(store_err)?;
        conn.call(|c| -> rusqlite::Result<()> { c.execute_batch(PAIRING_SCHEMA) })
            .await
            .map_err(store_err)?;
        Ok(Self {
            conn,
            path: path.to_path_buf(),
        })
    }

    /// The store's file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Save `pairing`. A device already paired to the SAME human is re-paired
    /// (its signer and client key replaced); a device paired to a different
    /// human is refused with [`PairingSaveError::PairedToOther`]: that human
    /// must unpair it first. The check and the write are one statement, so two
    /// concurrent pairings cannot both take the device.
    ///
    /// Until the independent review of 2026-12-21 the conflict clause replaced
    /// any pairing of the device, so anyone who knew the (public) device key
    /// could re-bind another person's headset to their own signer.
    pub async fn save(&self, pairing: &SignerPairing) -> Result<(), PairingSaveError> {
        let device = pairing.device_pubkey.clone();
        let human = pairing.human_pubkey.to_hex();
        let signer = pairing.signer_pubkey.to_hex();
        let relays = serde_json::to_string(
            &pairing
                .relays
                .iter()
                .map(|r| r.to_string())
                .collect::<Vec<_>>(),
        )
        .map_err(|e| PairingSaveError::Store(store_err(e)))?;
        let secret = pairing.client_keys.secret_key().to_secret_hex();
        self.conn
            .call(move |c| -> rusqlite::Result<usize> {
                c.execute(
                    "INSERT INTO headset_signer_pairings
                         (device_pubkey, human_pubkey, signer_pubkey, relays_json, client_secret_hex)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(device_pubkey) DO UPDATE SET
                         signer_pubkey = excluded.signer_pubkey,
                         relays_json = excluded.relays_json,
                         client_secret_hex = excluded.client_secret_hex,
                         created_at = unixepoch()
                     WHERE headset_signer_pairings.human_pubkey = excluded.human_pubkey",
                    rusqlite::params![device, human, signer, relays, secret],
                )
            })
            .await
            .map_err(|e| PairingSaveError::Store(store_err(e)))
            .and_then(|changed| {
                if changed == 1 {
                    Ok(())
                } else {
                    Err(PairingSaveError::PairedToOther)
                }
            })
    }

    /// The human a device is paired to (lowercase hex), if any.
    pub async fn human_of(&self, device_pubkey: &str) -> Result<Option<String>, String> {
        let device = device_pubkey.trim().to_ascii_lowercase();
        self.conn
            .call(move |c| -> rusqlite::Result<_> {
                use rusqlite::OptionalExtension;
                c.query_row(
                    "SELECT human_pubkey FROM headset_signer_pairings WHERE device_pubkey = ?1",
                    [&device],
                    |r| r.get::<_, String>(0),
                )
                .optional()
            })
            .await
            .map_err(store_err)
    }

    /// The pairing of `device_pubkey`, if the device is bound.
    pub async fn for_device(&self, device_pubkey: &str) -> Result<Option<SignerPairing>, String> {
        let device = device_pubkey.to_ascii_lowercase();
        let row = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                use rusqlite::OptionalExtension;
                c.query_row(
                    "SELECT device_pubkey, human_pubkey, signer_pubkey, relays_json,
                            client_secret_hex
                     FROM headset_signer_pairings WHERE device_pubkey = ?1",
                    [&device],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, String>(4)?,
                        ))
                    },
                )
                .optional()
            })
            .await
            .map_err(store_err)?;
        row.map(|(device, human, signer, relays, secret)| {
            let relays: Vec<String> = serde_json::from_str(&relays).map_err(store_err)?;
            Ok(SignerPairing {
                human_pubkey: PublicKey::from_hex(&human).map_err(store_err)?,
                device_pubkey: device,
                signer_pubkey: PublicKey::from_hex(&signer).map_err(store_err)?,
                relays: relays
                    .iter()
                    .map(|r| RelayUrl::parse(r).map_err(store_err))
                    .collect::<Result<_, _>>()?,
                client_keys: Keys::parse(&secret).map_err(store_err)?,
            })
        })
        .transpose()
    }

    /// The pairings `human_pubkey` made, public view only.
    pub async fn for_human(&self, human_pubkey: &str) -> Result<Vec<PairingView>, String> {
        let human = human_pubkey.to_ascii_lowercase();
        let devices: Vec<String> = self
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare(
                    "SELECT device_pubkey FROM headset_signer_pairings
                     WHERE human_pubkey = ?1 ORDER BY created_at DESC, device_pubkey",
                )?;
                let rows = stmt.query_map([&human], |r| r.get::<_, String>(0))?;
                rows.collect()
            })
            .await
            .map_err(store_err)?;
        let mut out = Vec::with_capacity(devices.len());
        for d in devices {
            if let Some(p) = self.for_device(&d).await? {
                out.push(p.view());
            }
        }
        Ok(out)
    }

    /// Unpair `device_pubkey`, if `human_pubkey` paired it. Deletes the row and
    /// so the client key. Returns whether a pairing was removed.
    pub async fn remove(&self, human_pubkey: &str, device_pubkey: &str) -> Result<bool, String> {
        let human = human_pubkey.to_ascii_lowercase();
        let device = device_pubkey.to_ascii_lowercase();
        self.conn
            .call(move |c| -> rusqlite::Result<bool> {
                let n = c.execute(
                    "DELETE FROM headset_signer_pairings
                     WHERE device_pubkey = ?1 AND human_pubkey = ?2",
                    rusqlite::params![device, human],
                )?;
                Ok(n > 0)
            })
            .await
            .map_err(store_err)
    }
}

// ---------------------------------------------------------------------------
// Pending headset decisions
// ---------------------------------------------------------------------------

/// Where a headset decision stands. The headset polls for it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SignerDecisionState {
    /// Sent to the human's signer; waiting for them to approve there.
    AwaitingSigner,
    /// Signed, verified and admitted; `attributed` and `writeback_committed`
    /// say what the decide core did.
    Applied {
        decision_event_id: String,
        attributed: bool,
        approver_label: Option<String>,
        no_human_signer: bool,
        writeback_committed: bool,
    },
    /// Refused, with the reason (by the signer, or by the ingest).
    Refused { code: String, error: String },
    /// The signer did not answer in time. Nothing was recorded; the case
    /// stays open.
    TimedOut,
    /// On a result in the forum: signed by the human, and the forum's relay has accepted
    /// it. `outcome` is `approved` or `rejected`.
    Recorded {
        decision_event_id: String,
        outcome: String,
    },
    /// The same, signed but not accepted. The same decision again sends the same event.
    Kept { code: String, error: String },
    /// Somebody decided in the forum first, and that stands.
    DecidedInForum { outcome: String },
}

struct Pending {
    device: String,
    case_id: String,
    started: Instant,
    state: SignerDecisionState,
}

/// In-memory table of headset decisions in flight (lost on restart: a signer
/// answer that arrives after a restart is not received, and the case simply
/// stays open).
#[derive(Default)]
pub struct SignerRequests {
    inner: Mutex<HashMap<String, Pending>>,
}

/// Finished entries are kept this long for the headset to read.
const KEEP_FINISHED: Duration = Duration::from_secs(3600);

impl SignerRequests {
    /// Start tracking a request for `device` on `case_id`; returns its id.
    pub fn start(&self, device: &str, case_id: &str) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        map.retain(|_, p| p.started.elapsed() < KEEP_FINISHED);
        map.insert(
            id.clone(),
            Pending {
                device: device.to_ascii_lowercase(),
                case_id: case_id.to_string(),
                started: Instant::now(),
                state: SignerDecisionState::AwaitingSigner,
            },
        );
        id
    }

    /// Record the outcome of request `id`.
    pub fn finish(&self, id: &str, state: SignerDecisionState) {
        let mut map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(p) = map.get_mut(id) {
            p.state = state;
        } else {
            warn!("[headset-signer] finished an unknown request {id}");
        }
    }

    /// The state of request `id`, only for the device that made it.
    pub fn state_for(&self, id: &str, device: &str) -> Option<(String, SignerDecisionState)> {
        let map = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        map.get(id)
            .filter(|p| p.device == device.to_ascii_lowercase())
            .map(|p| (p.case_id.clone(), p.state.clone()))
    }
}

/// The live service: the pairing store, the transport, the timeout and the
/// table of decisions in flight.
pub struct HeadsetSigner {
    pub store: PairingStore,
    pub transport: Arc<dyn Nip46Transport>,
    pub timeout: Duration,
    pub requests: SignerRequests,
    /// `nostrconnect://` pairings in flight.
    pub attempts: NostrConnectAttempts,
    /// One-time device pairing codes.
    pub device_codes: DeviceChallenges,
}

impl HeadsetSigner {
    /// Open the store under `data_dir` with the relay transport and the
    /// configured timeout.
    pub async fn open(data_dir: &Path) -> Result<Self, String> {
        Ok(Self {
            store: PairingStore::open(&data_dir.join("headset-signer.sqlite3")).await?,
            transport: Arc::new(RelayTransport::from_env()),
            timeout: signer_timeout_from_env(),
            requests: SignerRequests::default(),
            attempts: NostrConnectAttempts::default(),
            device_codes: DeviceChallenges::default(),
        })
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    //! An in-process remote signer built from the same library: real keys,
    //! real NIP-46 messages, real NIP-44 encryption, at the transport
    //! boundary (no relay process is available to the tests).
    use super::*;

    /// How the fake signer behaves on `sign_event`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Behaviour {
        /// Signs exactly what it was asked to.
        Honest,
        /// Signs with altered content.
        AlterContent,
        /// Signs with a different kind.
        AlterKind,
        /// Signs with an extra tag.
        AlterTags,
        /// Signs with a different key than the user's.
        OtherKey,
        /// Never answers.
        Silent,
        /// Answers with an error (the human declined).
        Decline,
    }

    /// A remote signer holding `user` (its NIP-46 key is the user key, which
    /// NIP-46 allows). Accepts `connect` with `secret`.
    pub struct FakeSigner {
        pub user: Keys,
        pub secret: Option<String>,
        pub behaviour: Mutex<Behaviour>,
        /// Every request the signer received, decrypted.
        pub seen: Mutex<Vec<NostrConnectRequest>>,
        /// Connect responses "sent" by [`FakeSigner::scan`], waiting for a
        /// listener (the in-process counterpart of a relay's delivery).
        inbox: Mutex<Vec<Event>>,
        inbox_ready: tokio::sync::Notify,
    }

    /// What a signer sends when it scans a `nostrconnect://` code.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Scan {
        /// Echoes the code's secret, as NIP-46 requires.
        Honest,
        /// Answers with a different secret (an impostor, or a stale code).
        WrongSecret,
    }

    impl FakeSigner {
        pub fn new(user: Keys, secret: Option<&str>) -> Self {
            Self {
                user,
                secret: secret.map(String::from),
                behaviour: Mutex::new(Behaviour::Honest),
                seen: Mutex::new(Vec::new()),
                inbox: Mutex::new(Vec::new()),
                inbox_ready: tokio::sync::Notify::new(),
            }
        }

        /// The connect response this signer sends when it scans `uri` (a
        /// `nostrconnect://` code): a kind-24133 event from the signer's key,
        /// NIP-44 encrypted to the code's client key, whose response result is
        /// the code's secret (or a wrong one).
        pub fn scan_event(&self, uri: &str, how: Scan) -> Event {
            let parsed = NostrConnectURI::parse(uri).expect("a nostrconnect:// code");
            let NostrConnectURI::Client { public_key, .. } = parsed else {
                panic!("not a nostrconnect:// code: {uri}");
            };
            let (_, secret) = uri
                .rsplit_once("&secret=")
                .expect("the code carries a secret");
            let result = match how {
                Scan::Honest => secret.to_string(),
                Scan::WrongSecret => format!("not-{secret}"),
            };
            let message = NostrConnectMessage::Response {
                id: "scan".into(),
                result: Some(result),
                error: None,
            };
            EventBuilder::nostr_connect(&self.user, public_key, message)
                .unwrap()
                .sign_with_keys(&self.user)
                .unwrap()
        }

        /// Scan `uri` in-process: queue the connect response for whoever is
        /// listening through [`Nip46Transport::listen`] on this signer.
        pub fn scan(&self, uri: &str, how: Scan) {
            let event = self.scan_event(uri, how);
            self.inbox.lock().unwrap().push(event);
            self.inbox_ready.notify_one();
        }

        pub fn set(&self, b: Behaviour) {
            *self.behaviour.lock().unwrap() = b;
        }

        /// A `bunker://` URI for this signer.
        pub fn bunker_uri(&self) -> String {
            NostrConnectURI::Bunker {
                remote_signer_public_key: self.user.public_key(),
                relays: vec![RelayUrl::parse("wss://relay.example.test").unwrap()],
                secret: self.secret.clone(),
            }
            .to_string()
        }

        fn answer(&self, req: &NostrConnectRequest) -> Option<NostrConnectResponse> {
            let behaviour = *self.behaviour.lock().unwrap();
            match req {
                NostrConnectRequest::Connect { public_key, secret } => {
                    if *public_key != self.user.public_key() || *secret != self.secret {
                        return Some(NostrConnectResponse::with_error("bad connect"));
                    }
                    Some(NostrConnectResponse::with_result(ResponseResult::Ack))
                }
                NostrConnectRequest::GetPublicKey => Some(NostrConnectResponse::with_result(
                    ResponseResult::GetPublicKey(self.user.public_key()),
                )),
                NostrConnectRequest::SignEvent(unsigned) => {
                    let mut u = unsigned.clone();
                    u.id = None;
                    let keys = match behaviour {
                        Behaviour::Silent => return None,
                        Behaviour::Decline => {
                            return Some(NostrConnectResponse::with_error("user declined"))
                        }
                        Behaviour::AlterContent => {
                            u.content = u.content.replace("approve", "reject");
                            self.user.clone()
                        }
                        Behaviour::AlterKind => {
                            u.kind = Kind::Custom(1);
                            self.user.clone()
                        }
                        Behaviour::AlterTags => {
                            let mut tags: Vec<Tag> = u.tags.to_vec();
                            tags.push(Tag::parse(["t", "extra"]).unwrap());
                            u.tags = Tags::from_list(tags);
                            self.user.clone()
                        }
                        Behaviour::OtherKey => {
                            let other = Keys::generate();
                            u.pubkey = other.public_key();
                            other
                        }
                        Behaviour::Honest => self.user.clone(),
                    };
                    let signed = u.sign_with_keys(&keys).expect("sign");
                    Some(NostrConnectResponse::with_result(
                        ResponseResult::SignEvent(Box::new(signed)),
                    ))
                }
                _ => Some(NostrConnectResponse::with_error("unsupported")),
            }
        }
    }

    impl FakeSigner {
        /// Answer one kind-24133 request event as a remote signer would:
        /// decrypt, record, answer, encrypt back to the sender. `None` when
        /// the signer stays silent.
        pub fn respond(&self, request: &Event) -> Result<Option<Event>, TransportError> {
            request
                .verify()
                .map_err(|e| TransportError::Relay(e.to_string()))?;
            let plain = nip44::decrypt(self.user.secret_key(), &request.pubkey, &request.content)
                .map_err(|e| TransportError::Relay(e.to_string()))?;
            let msg = NostrConnectMessage::from_json(plain)
                .map_err(|e| TransportError::Relay(e.to_string()))?;
            let id = msg.id().to_string();
            let req = msg
                .to_request()
                .map_err(|e| TransportError::Relay(e.to_string()))?;
            self.seen.lock().unwrap().push(req.clone());
            Ok(self.answer(&req).map(|res| {
                EventBuilder::nostr_connect(
                    &self.user,
                    request.pubkey,
                    NostrConnectMessage::response(id, res),
                )
                .unwrap()
                .sign_with_keys(&self.user)
                .unwrap()
            }))
        }
    }

    /// A minimal NIP-01 relay on a loopback port that hosts `signer`: it
    /// accepts `REQ`/`EVENT`/`CLOSE`, answers `OK` and `EOSE`, and delivers the
    /// signer's answer to every subscription whose filter matches (the
    /// library's `Filter::match_event`). Lets the production
    /// [`RelayTransport`] run end to end over real websockets.
    pub async fn loopback_relay(signer: Arc<FakeSigner>) -> RelayUrl {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = RelayUrl::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
        // Every published event goes to every connection's matching
        // subscriptions, as a real relay does.
        let (bus, _) = tokio::sync::broadcast::channel::<Event>(64);
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let signer = signer.clone();
                let bus = bus.clone();
                let mut bus_rx = bus.subscribe();
                tokio::spawn(async move {
                    let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else {
                        return;
                    };
                    let (mut tx, mut rx) = ws.split();
                    let mut subs: Vec<(String, Vec<Filter>)> = Vec::new();
                    loop {
                        let msg = tokio::select! {
                            incoming = rx.next() => match incoming {
                                Some(Ok(msg)) => msg,
                                _ => break,
                            },
                            broadcast = bus_rx.recv() => {
                                if let Ok(event) = broadcast {
                                    for (sub, filters) in &subs {
                                        if filters.iter().any(|f| {
                                            f.match_event(&event, MatchEventOptions::default())
                                        }) {
                                            let frame = serde_json::json!([
                                                "EVENT",
                                                sub,
                                                serde_json::from_str::<serde_json::Value>(
                                                    &event.as_json()
                                                )
                                                .unwrap()
                                            ]);
                                            if tx.send(Message::Text(frame.to_string())).await.is_err() {
                                                return;
                                            }
                                        }
                                    }
                                }
                                continue;
                            }
                        };
                        let Message::Text(text) = msg else { continue };
                        let Ok(serde_json::Value::Array(parts)) =
                            serde_json::from_str::<serde_json::Value>(&text)
                        else {
                            continue;
                        };
                        let mut out: Vec<serde_json::Value> = Vec::new();
                        match parts.first().and_then(|v| v.as_str()) {
                            Some("REQ") => {
                                let sub = parts[1].as_str().unwrap_or_default().to_string();
                                let filters = parts[2..]
                                    .iter()
                                    .filter_map(|f| Filter::from_json(f.to_string()).ok())
                                    .collect();
                                subs.push((sub.clone(), filters));
                                out.push(serde_json::json!(["EOSE", sub]));
                            }
                            Some("CLOSE") => {
                                let sub = parts[1].as_str().unwrap_or_default();
                                subs.retain(|(s, _)| s != sub);
                            }
                            Some("EVENT") => {
                                let Ok(event) = Event::from_json(parts[1].to_string()) else {
                                    continue;
                                };
                                out.push(serde_json::json!(["OK", event.id.to_hex(), true, ""]));
                                let _ = bus.send(event.clone());
                                if event.kind == Kind::NostrConnect {
                                    if let Ok(Some(answer)) = signer.respond(&event) {
                                        for (sub, filters) in &subs {
                                            if filters.iter().any(|f| {
                                                f.match_event(&answer, MatchEventOptions::default())
                                            }) {
                                                out.push(serde_json::json!([
                                                    "EVENT",
                                                    sub,
                                                    serde_json::from_str::<serde_json::Value>(
                                                        &answer.as_json()
                                                    )
                                                    .unwrap()
                                                ]));
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                        for m in out {
                            if tx.send(Message::Text(m.to_string())).await.is_err() {
                                return;
                            }
                        }
                    }
                });
            }
        });
        url
    }

    /// Publish `event` to the loopback relay at `relay` from a fresh
    /// connection (a signer's phone, say) and wait for the relay's `OK`.
    pub async fn publish_to(relay: &RelayUrl, event: &Event) {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        let (mut ws, _) = tokio_tungstenite::connect_async(relay.as_str())
            .await
            .expect("connect to the loopback relay");
        ws.send(Message::Text(
            serde_json::json!([
                "EVENT",
                serde_json::from_str::<serde_json::Value>(&event.as_json()).unwrap()
            ])
            .to_string(),
        ))
        .await
        .unwrap();
        let _ = ws.next().await;
        let _ = ws.close(None).await;
    }

    #[async_trait]
    impl Nip46Transport for FakeSigner {
        async fn round_trip(
            &self,
            _relays: &[RelayUrl],
            request: &Event,
            signer: &PublicKey,
            client: &PublicKey,
            matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
            timeout: Duration,
        ) -> Result<Event, TransportError> {
            assert_eq!(*signer, self.user.public_key(), "addressed to this signer");
            assert_eq!(request.pubkey, *client, "sent by the client key");
            let Some(answer) = self.respond(request)? else {
                tokio::time::sleep(timeout).await;
                return Err(TransportError::TimedOut);
            };
            if matches(&answer) {
                Ok(answer)
            } else {
                tokio::time::sleep(timeout).await;
                Err(TransportError::TimedOut)
            }
        }

        async fn listen(
            &self,
            _relays: &[RelayUrl],
            client: &PublicKey,
            matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
            timeout: Duration,
        ) -> Result<Event, TransportError> {
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                let found = {
                    let mut inbox = self.inbox.lock().unwrap();
                    let at = inbox
                        .iter()
                        .position(|e| e.tags.public_keys().any(|p| p == client) && matches(e));
                    at.map(|i| inbox.remove(i))
                };
                if let Some(event) = found {
                    return Ok(event);
                }
                tokio::time::timeout_at(deadline, self.inbox_ready.notified())
                    .await
                    .map_err(|_| TransportError::TimedOut)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    /// Finding 7: another power user's
    /// wrong guesses against a headset's (public) device key used to withdraw
    /// its live code, so pairing could be denied indefinitely. Failures now
    /// count per human: the guesser is locked out, the owner still pairs.
    #[test]
    fn attack_another_users_wrong_guesses_withdraw_the_devices_pairing_code() {
        let codes = DeviceChallenges::default();
        let device = "d".repeat(64);
        let (attacker, owner) = ("a".repeat(64), "b".repeat(64));
        let real = codes.issue(&device);
        for _ in 0..DEVICE_CODE_MAX_FAILURES {
            assert!(!codes.consume(&device, &attacker, "WRONGWRO"));
        }
        // The guesser is out of guesses, even with the right code.
        assert!(!codes.consume(&device, &attacker, &real));
        // The owner, typing the code off the headset, still pairs.
        assert!(
            codes.consume(&device, &owner, &real),
            "another user's wrong guesses withdrew the device's code"
        );
        // Single use: gone for everyone after it was used.
        assert!(!codes.consume(&device, &owner, &real));
        // A human's own wrong guesses lock only them out; case-insensitive keys.
        let again = codes.issue(&device);
        for _ in 0..DEVICE_CODE_MAX_FAILURES {
            assert!(!codes.consume(&device, &owner.to_ascii_uppercase(), "WRONGWRO"));
        }
        assert!(!codes.consume(&device, &owner, &again));
        assert!(codes.consume(&device, &"c".repeat(64), &again));
    }

    const T: Duration = Duration::from_millis(200);

    #[tokio::test]
    async fn pairing_connects_and_binds_the_device_to_the_human() {
        let human = Keys::generate();
        let signer = FakeSigner::new(human.clone(), Some("s3cret"));
        let device = Keys::generate().public_key().to_hex();
        let p = pair(
            &signer,
            &signer.bunker_uri(),
            &human.public_key(),
            &device,
            T,
        )
        .await
        .unwrap();
        assert_eq!(p.human_pubkey, human.public_key());
        assert_eq!(p.device_pubkey, device);
        assert_eq!(p.signer_pubkey, human.public_key());
        let seen = signer.seen.lock().unwrap().clone();
        assert!(matches!(seen[0], NostrConnectRequest::Connect { .. }));
        assert_eq!(seen[1], NostrConnectRequest::GetPublicKey);
    }

    #[tokio::test]
    async fn pairing_refuses_a_signer_for_another_user_and_bad_input() {
        let (human, other) = (Keys::generate(), Keys::generate());
        let signer = FakeSigner::new(other, None);
        let device = Keys::generate().public_key().to_hex();
        let err = pair(
            &signer,
            &signer.bunker_uri(),
            &human.public_key(),
            &device,
            T,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code(), "signer_user_mismatch");

        let err = pair(
            &signer,
            &signer.bunker_uri(),
            &human.public_key(),
            "nope",
            T,
        )
        .await
        .unwrap_err();
        assert_eq!(err.code(), "device_key_invalid");

        let client_uri = NostrConnectURI::client(
            Keys::generate().public_key(),
            [RelayUrl::parse("wss://relay.example.test").unwrap()],
            "VisionClaw",
        )
        .to_string();
        let err = pair(&signer, &client_uri, &human.public_key(), &device, T)
            .await
            .unwrap_err();
        assert_eq!(err.code(), "signer_uri_invalid");

        // The secret must match.
        let strict = FakeSigner::new(human.clone(), Some("right"));
        let wrong_secret = strict.bunker_uri().replace("right", "wrong");
        let err = pair(&strict, &wrong_secret, &human.public_key(), &device, T)
            .await
            .unwrap_err();
        assert_eq!(err.code(), "signer_refused");
    }

    #[tokio::test]
    async fn the_store_keeps_public_data_and_the_client_key_at_0600_and_unpair_deletes_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let human = Keys::generate();
        let signer = FakeSigner::new(human.clone(), None);
        let device = Keys::generate().public_key().to_hex();
        let p = pair(
            &signer,
            &signer.bunker_uri(),
            &human.public_key(),
            &device,
            T,
        )
        .await
        .unwrap();
        let store = PairingStore::open(&dir.path().join("hs.sqlite3"))
            .await
            .unwrap();
        store.save(&p).await.unwrap();
        let mode = std::fs::metadata(store.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "mode {mode:o}");

        let back = store.for_device(&device).await.unwrap().unwrap();
        assert_eq!(back.view(), p.view());
        assert_eq!(back.client_pubkey(), p.client_pubkey());
        let listed = store.for_human(&human.public_key().to_hex()).await.unwrap();
        assert_eq!(listed, vec![p.view()]);
        // The public view carries no secret.
        let json = serde_json::to_string(&listed).unwrap();
        assert!(!json.contains(&p.client_keys.secret_key().to_secret_hex()));
        assert!(!format!("{p:?}").contains(&p.client_keys.secret_key().to_secret_hex()));

        // Only the human who paired may unpair.
        let stranger = Keys::generate().public_key().to_hex();
        assert!(!store.remove(&stranger, &device).await.unwrap());
        assert!(store
            .remove(&human.public_key().to_hex(), &device)
            .await
            .unwrap());
        assert!(store.for_device(&device).await.unwrap().is_none());
        // secure_delete: the client secret is not left in the file.
        store.close().await;
        let bytes = std::fs::read(dir.path().join("hs.sqlite3")).unwrap();
        let secret = p.client_keys.secret_key().to_secret_hex();
        assert!(
            !bytes.windows(secret.len()).any(|w| w == secret.as_bytes()),
            "the unpaired client key is still in the file"
        );
    }

    /// The production transport end to end over websockets: pair, then sign,
    /// through a loopback relay hosting the in-process signer.
    #[tokio::test]
    async fn the_relay_transport_pairs_and_signs_over_a_loopback_relay() {
        let human = Keys::generate();
        let signer = Arc::new(FakeSigner::new(human.clone(), Some("loop")));
        let relay = loopback_relay(signer.clone()).await;
        let uri = NostrConnectURI::Bunker {
            remote_signer_public_key: human.public_key(),
            relays: vec![relay.clone()],
            secret: Some("loop".into()),
        }
        .to_string();
        let device = Keys::generate().public_key().to_hex();
        let wait = Duration::from_secs(10);
        let transport = RelayTransport::new(vec![relay]);
        let pairing = pair(&transport, &uri, &human.public_key(), &device, wait)
            .await
            .unwrap();
        let unsigned = EventBuilder::new(Kind::Custom(31403), r#"{"action":"approve"}"#)
            .tags([Tag::parse(["d", "vc-elev-loop"]).unwrap()])
            .build(human.public_key());
        let signed = request_signature(&transport, &pairing, unsigned, wait)
            .await
            .unwrap();
        assert_eq!(signed.pubkey, human.public_key());
        assert!(signed.verify().is_ok());

        // A silent signer times out over the relay too.
        signer.set(Behaviour::Silent);
        let unsigned = EventBuilder::new(Kind::Custom(31403), "{}").build(human.public_key());
        let err = request_signature(&transport, &pairing, unsigned, Duration::from_millis(800))
            .await
            .unwrap_err();
        assert_eq!(err, SignerError::TimedOut);
    }

    /// The address that was checked is the address connected to: the name is
    /// looked up once, by the check, and no DNS answer after it matters. The
    /// system resolver does not know this name at all, so a second lookup
    /// anywhere below would fail the pairing.
    #[tokio::test]
    async fn the_connection_goes_to_the_address_that_was_checked() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static LOOKUPS: AtomicUsize = AtomicUsize::new(0);
        fn resolver(
            host: String,
            port: u16,
        ) -> futures::future::BoxFuture<'static, std::io::Result<Vec<SocketAddr>>> {
            assert_eq!(host, "signer-relay.invalid");
            LOOKUPS.fetch_add(1, Ordering::SeqCst);
            Box::pin(async move { Ok(vec![SocketAddr::from(([127, 0, 0, 1], port))]) })
        }
        let human = Keys::generate();
        let signer = Arc::new(FakeSigner::new(human.clone(), Some("loop")));
        let loopback = loopback_relay(signer).await;
        let port = reqwest::Url::parse(loopback.as_str())
            .unwrap()
            .port()
            .unwrap();
        let relay = RelayUrl::parse(&format!("ws://signer-relay.invalid:{port}")).unwrap();
        let transport = RelayTransport {
            operator_relays: vec![relay.clone()],
            resolve: resolver,
        };
        let uri = NostrConnectURI::Bunker {
            remote_signer_public_key: human.public_key(),
            relays: vec![relay],
            secret: Some("loop".into()),
        }
        .to_string();
        let device = Keys::generate().public_key().to_hex();
        let wait = Duration::from_secs(12);
        let paired = pair(&transport, &uri, &human.public_key(), &device, wait).await;
        assert!(paired.is_ok(), "{paired:?}");
        // Pairing is two round trips (`connect`, `get_public_key`), each with
        // its own connection and so its own check.
        assert_eq!(LOOKUPS.load(Ordering::SeqCst), 2);
    }

    /// Over TLS the pinned connection still asks for the relay by its name, so
    /// the certificate is checked against the relay and not the address.
    #[tokio::test]
    async fn a_pinned_tls_connection_names_the_relay() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse("wss://signer-relay.invalid/").unwrap();
        let transport = PinnedTransport {
            pins: HashMap::from([(url.clone(), vec![listener.local_addr().unwrap()])]),
        };
        let hello = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap();
            buf.truncate(n);
            buf
        });
        let wait = Duration::from_secs(10);
        let opened = transport.connect(&url, &ConnectionMode::Direct, wait);
        assert!(opened.await.is_err(), "no TLS server answered");
        let hello = hello.await.unwrap();
        assert_eq!(hello[0], 0x16, "not a TLS handshake");
        let name = b"signer-relay.invalid";
        assert!(hello.windows(name.len()).any(|w| w == name));

        // An address nothing was checked for is not looked up instead.
        let other = Url::parse("wss://localhost/").unwrap();
        let refused = transport.connect(&other, &ConnectionMode::Direct, wait);
        assert!(refused.await.is_err());
    }

    /// A signed-in caller names the relays, so an address inside the
    /// server's network must be refused before any connection is opened.
    #[tokio::test]
    async fn a_relay_at_an_internal_address_is_refused_before_connecting() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let human = Keys::generate();
        let device = Keys::generate().public_key().to_hex();
        for host in [
            "127.0.0.1",
            "localhost",
            "[::1]",
            "[::ffff:127.0.0.1]",
            "10.0.0.5",
            "172.16.0.5",
            "192.168.1.5",
            "169.254.169.254",
            "100.64.0.1",
            "[fd00::1]",
            "0.0.0.0",
        ] {
            let uri = NostrConnectURI::Bunker {
                remote_signer_public_key: human.public_key(),
                relays: vec![RelayUrl::parse(&format!("ws://{host}:{port}")).unwrap()],
                secret: None,
            }
            .to_string();
            let refused = pair(
                &RelayTransport::default(),
                &uri,
                &human.public_key(),
                &device,
                Duration::from_secs(8),
            )
            .await
            .unwrap_err();
            assert!(
                matches!(&refused, SignerError::Transport(m) if m.contains("not at a public address")),
                "{host}: {refused:?}"
            );
        }
        let connected = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(connected.is_err(), "a refused relay was connected to");
        // The answer names the relay by its origin only.
        for (transport, host) in [
            (RelayTransport::default(), "127.0.0.1"),
            (
                RelayTransport {
                    operator_relays: vec![RelayUrl::parse(
                        "ws://made-up-user:made-up-pass@relay.invalid/?key=made-up",
                    )
                    .unwrap()],
                    resolve: |_, _| Box::pin(async { Ok(Vec::new()) }),
                },
                "relay.invalid",
            ),
        ] {
            let relay = format!("ws://made-up-user:made-up-pass@{host}/?key=made-up");
            let refused = transport.admit(&RelayUrl::parse(&relay).unwrap()).await;
            let said = format!("{refused:?}");
            assert!(said.contains(&format!("relay ws://{host} ")), "{said}");
            assert!(!said.contains("made-up"), "{said}");
        }
        // A public address is admitted; nothing is sent here.
        let public = RelayUrl::parse("wss://1.1.1.1").unwrap();
        assert_eq!(
            RelayTransport::default().admit(&public).await,
            Ok(vec![SocketAddr::from(([1, 1, 1, 1], 443))])
        );
    }

    // -- pairing by nostrconnect:// code ------------------------------------

    const RELAY: &str = "wss://relay.example.test";

    async fn signer_service(dir: &tempfile::TempDir, signer: Arc<FakeSigner>) -> HeadsetSigner {
        HeadsetSigner {
            store: PairingStore::open(&dir.path().join("hs.sqlite3"))
                .await
                .unwrap(),
            transport: signer,
            timeout: T,
            requests: SignerRequests::default(),
            attempts: NostrConnectAttempts::default(),
            device_codes: DeviceChallenges::default(),
        }
    }

    #[test]
    fn a_nostrconnect_code_carries_the_client_key_relays_name_and_secret() {
        let human = Keys::generate().public_key();
        let device = Keys::generate().public_key().to_hex();
        let offer =
            begin_nostrconnect(&human, &device.to_ascii_uppercase(), &[RELAY.into()]).unwrap();
        assert!(offer.uri.starts_with("nostrconnect://"));
        let parsed = NostrConnectURI::parse(&offer.uri).unwrap();
        let NostrConnectURI::Client {
            public_key,
            relays,
            metadata,
        } = parsed
        else {
            panic!("not a client URI")
        };
        assert_eq!(public_key, offer.client_keys.public_key());
        assert_eq!(relays, vec![RelayUrl::parse(RELAY).unwrap()]);
        assert_eq!(metadata.name, "VisionClaw");
        assert!(offer.uri.ends_with(&format!("&secret={}", offer.secret)));
        assert!(!offer.secret.is_empty());
        assert_eq!(offer.device, device);
        // Two codes never share a key or a secret.
        let other = begin_nostrconnect(&human, &device, &[RELAY.into()]).unwrap();
        assert_ne!(other.secret, offer.secret);
        assert_ne!(
            other.client_keys.public_key(),
            offer.client_keys.public_key()
        );
    }

    #[test]
    fn a_nostrconnect_code_is_refused_for_a_bad_device_or_relays() {
        let human = Keys::generate().public_key();
        let device = Keys::generate().public_key().to_hex();
        let code = |r: Result<NostrConnectOffer, SignerError>| r.err().map(|e| e.code());
        assert_eq!(
            code(begin_nostrconnect(&human, "nope", &[RELAY.into()])),
            Some("device_key_invalid")
        );
        assert_eq!(
            code(begin_nostrconnect(&human, &device, &[])),
            Some("relays_invalid")
        );
        assert_eq!(
            code(begin_nostrconnect(
                &human,
                &device,
                &["https://not-a-relay.example".into()]
            )),
            Some("relays_invalid")
        );
        assert_eq!(
            code(begin_nostrconnect(&human, &device, &["junk".into()])),
            Some("relays_invalid")
        );
        let many: Vec<String> = (0..=MAX_NOSTRCONNECT_RELAYS)
            .map(|i| format!("wss://r{i}.example"))
            .collect();
        assert_eq!(
            code(begin_nostrconnect(&human, &device, &many)),
            Some("relays_invalid")
        );
    }

    #[tokio::test]
    async fn scanning_a_nostrconnect_code_pairs_and_stores_for_the_right_human_and_device() {
        let dir = tempfile::tempdir().unwrap();
        let human = Keys::generate();
        let signer = Arc::new(FakeSigner::new(human.clone(), None));
        let hs = signer_service(&dir, signer.clone()).await;
        let device = Keys::generate().public_key().to_hex();
        let offer = begin_nostrconnect(&human.public_key(), &device, &[RELAY.into()]).unwrap();
        let client_pubkey = offer.client_keys.public_key().to_hex();
        let id = hs.attempts.start(&human.public_key().to_hex());
        assert_eq!(
            hs.attempts.state_for(&id, &human.public_key().to_hex()),
            Some(NostrConnectState::Waiting)
        );

        signer.scan(&offer.uri, Scan::Honest);
        let state = run_nostrconnect(&hs, &id, offer, Duration::from_secs(5), T).await;
        let NostrConnectState::Paired { pairing } = &state else {
            panic!("{state:?}")
        };
        assert_eq!(pairing.human_pubkey, human.public_key().to_hex());
        assert_eq!(pairing.device_pubkey, device);
        assert_eq!(pairing.signer_pubkey, human.public_key().to_hex());
        assert_eq!(pairing.client_pubkey, client_pubkey);
        assert_eq!(
            hs.attempts.state_for(&id, &human.public_key().to_hex()),
            Some(state.clone())
        );
        // The same check as the bunker path: get_public_key was asked.
        assert_eq!(
            signer.seen.lock().unwrap().as_slice(),
            &[NostrConnectRequest::GetPublicKey]
        );
        let stored = hs.store.for_device(&device).await.unwrap().unwrap();
        assert_eq!(stored.human_pubkey, human.public_key());
        assert_eq!(stored.view(), *pairing);
    }

    #[tokio::test]
    async fn a_connect_response_with_the_wrong_secret_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let human = Keys::generate();
        let signer = Arc::new(FakeSigner::new(human.clone(), None));
        let hs = signer_service(&dir, signer.clone()).await;
        let device = Keys::generate().public_key().to_hex();
        let offer = begin_nostrconnect(&human.public_key(), &device, &[RELAY.into()]).unwrap();
        let id = hs.attempts.start(&human.public_key().to_hex());
        signer.scan(&offer.uri, Scan::WrongSecret);
        let state = run_nostrconnect(&hs, &id, offer, Duration::from_millis(300), T).await;
        assert_eq!(state, NostrConnectState::TimedOut);
        assert!(
            signer.seen.lock().unwrap().is_empty(),
            "no get_public_key was sent to an impostor"
        );
        assert!(hs.store.for_device(&device).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_signer_for_another_user_is_refused_and_nothing_is_stored() {
        let dir = tempfile::tempdir().unwrap();
        let (human, other) = (Keys::generate(), Keys::generate());
        let signer = Arc::new(FakeSigner::new(other.clone(), None));
        let hs = signer_service(&dir, signer.clone()).await;
        let device = Keys::generate().public_key().to_hex();
        let offer = begin_nostrconnect(&human.public_key(), &device, &[RELAY.into()]).unwrap();
        let id = hs.attempts.start(&human.public_key().to_hex());
        signer.scan(&offer.uri, Scan::Honest);
        let state = run_nostrconnect(&hs, &id, offer, Duration::from_secs(5), T).await;
        let NostrConnectState::Failed { code, error } = state else {
            panic!("{state:?}")
        };
        assert_eq!(code, "signer_user_mismatch");
        assert!(error.contains(&other.public_key().to_hex()));
        assert!(hs.store.for_device(&device).await.unwrap().is_none());
        assert!(hs
            .store
            .for_human(&human.public_key().to_hex())
            .await
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_nostrconnect_status_is_invisible_to_another_human() {
        let attempts = NostrConnectAttempts::default();
        let human = Keys::generate().public_key().to_hex();
        let stranger = Keys::generate().public_key().to_hex();
        let id = attempts.start(&human);
        assert_eq!(
            attempts.state_for(&id, &human.to_ascii_uppercase()),
            Some(NostrConnectState::Waiting)
        );
        assert_eq!(attempts.state_for(&id, &stranger), None);
        assert_eq!(attempts.state_for("unknown", &human), None);
    }

    /// The production transport end to end: the server subscribes through
    /// `RelayTransport` on a loopback relay, a signer on its own connection
    /// publishes the connect response, then answers `get_public_key` over the
    /// same relay.
    #[tokio::test]
    async fn the_relay_transport_pairs_by_nostrconnect_over_a_loopback_relay() {
        let dir = tempfile::tempdir().unwrap();
        let human = Keys::generate();
        let signer = Arc::new(FakeSigner::new(human.clone(), None));
        let relay = loopback_relay(signer.clone()).await;
        let mut hs = signer_service(&dir, signer.clone()).await;
        hs.transport = Arc::new(RelayTransport::new(vec![relay.clone()]));
        let hs = Arc::new(hs);
        let device = Keys::generate().public_key().to_hex();
        let offer = begin_nostrconnect(&human.public_key(), &device, &[relay.to_string()]).unwrap();
        let uri = offer.uri.clone();
        let id = hs.attempts.start(&human.public_key().to_hex());
        let task = {
            let (hs, id) = (hs.clone(), id.clone());
            tokio::spawn(async move {
                run_nostrconnect(
                    &hs,
                    &id,
                    offer,
                    Duration::from_secs(20),
                    Duration::from_secs(10),
                )
                .await
            })
        };
        // The signer scans; publish until the server (which may still be
        // connecting) has taken it. A real relay drops ephemeral events with
        // no subscriber, so a scan before the server listens is lost.
        let connect = signer.scan_event(&uri, Scan::Honest);
        let state = loop {
            publish_to(&relay, &connect).await;
            tokio::time::sleep(Duration::from_millis(150)).await;
            if task.is_finished() {
                break task.await.unwrap();
            }
        };
        assert!(
            matches!(state, NostrConnectState::Paired { .. }),
            "{state:?}"
        );
        let stored = hs.store.for_device(&device).await.unwrap().unwrap();
        assert_eq!(stored.human_pubkey, human.public_key());
        assert_eq!(stored.relays, vec![relay]);
    }

    #[test]
    fn the_request_table_answers_only_the_device_that_asked() {
        let reqs = SignerRequests::default();
        let dev = "a".repeat(64);
        let id = reqs.start(&dev, "case-1");
        assert_eq!(
            reqs.state_for(&id, &dev),
            Some(("case-1".into(), SignerDecisionState::AwaitingSigner))
        );
        assert_eq!(reqs.state_for(&id, &"b".repeat(64)), None);
        reqs.finish(&id, SignerDecisionState::TimedOut);
        assert_eq!(
            reqs.state_for(&id, &dev.to_ascii_uppercase()),
            Some(("case-1".into(), SignerDecisionState::TimedOut))
        );
    }

    #[test]
    fn a_device_code_is_used_up_for_every_spelling_of_the_device_key() {
        let device = Keys::generate().public_key().to_hex();
        let human = Keys::generate().public_key().to_hex();
        let spellings = [device.clone(), device.to_ascii_uppercase()];
        for issued_to in &spellings {
            for used_by in &spellings {
                let codes = DeviceChallenges::default();
                let code = codes.issue(issued_to);
                assert!(codes.consume(used_by, &human, &code));
                for again in &spellings {
                    assert!(!codes.consume(again, &human, &code));
                }
            }
        }
    }

    #[test]
    fn wrong_guesses_count_against_one_human_however_they_are_spelled() {
        let device = Keys::generate().public_key().to_hex();
        let human = Keys::generate().public_key().to_hex();
        let codes = DeviceChallenges::default();
        let code = codes.issue(&device);
        for n in 0..DEVICE_CODE_MAX_FAILURES {
            let as_spelled = if n % 2 == 0 {
                human.clone()
            } else {
                human.to_ascii_uppercase()
            };
            assert!(!codes.consume(&device, &as_spelled, "wrong"));
        }
        assert!(!codes.consume(&device, &human, &code));
        assert!(!codes.consume(&device, &human.to_ascii_uppercase(), &code));
    }
}
