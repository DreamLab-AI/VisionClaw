//! Encrypted connections through the real pumps (ADR-2246), against a TLS server made here:
//! whom the headset trusts, whom it asks about, and whom it refuses.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair, PKCS_ED25519,
};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::{RootCertStore, ServerConfig};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;

use visionclaw_xr_gdext::binary_protocol::GraphInbound;
use visionclaw_xr_gdext::liveness::LivenessConfig;
use visionclaw_xr_gdext::presence::PresenceInbound;
use visionclaw_xr_gdext::runtime::runtime;
use visionclaw_xr_gdext::secure::{
    fingerprint_of, show_fingerprint, Dialler, Known, Problem, ProblemKind, Replacement, TrustStore,
};
use visionclaw_xr_gdext::transport::{spawn_graph_stream_via, spawn_presence_via};

/// rustls deprecates its ring provider only for want of post-quantum key exchange.
#[allow(deprecated)]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

const ROOM: &str = "urn:visionclaw:room:sha256-12-0123456789ab";

/// A certificate with its key.
struct Identity {
    chain: Vec<CertificateDer<'static>>,
    key: KeyPair,
}

impl Identity {
    fn fingerprint(&self) -> String {
        show_fingerprint(&fingerprint_of(&self.chain[0]))
    }
    fn pem(&self) -> String {
        let b64 = {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(&self.chain[0])
        };
        format!("-----BEGIN CERTIFICATE-----\n{b64}\n-----END CERTIFICATE-----\n")
    }
}

fn params(names: &[&str]) -> CertificateParams {
    let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    let mut p = CertificateParams::new(names).unwrap();
    p.distinguished_name.push(DnType::CommonName, "test server");
    p
}

fn self_signed(p: CertificateParams) -> Identity {
    let key = KeyPair::generate().unwrap();
    let cert = p.self_signed(&key).unwrap();
    Identity {
        chain: vec![cert.der().clone()],
        key,
    }
}

fn authority() -> CertifiedIssuer<'static, KeyPair> {
    authority_named("test authority")
}

fn authority_named(name: &str) -> CertifiedIssuer<'static, KeyPair> {
    let mut p = params(&[]);
    p.distinguished_name.push(DnType::CommonName, name);
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(p, KeyPair::generate().unwrap()).unwrap()
}

fn issued(ca: &CertifiedIssuer<'static, KeyPair>, p: CertificateParams) -> Identity {
    let key = KeyPair::generate().unwrap();
    let cert = p.signed_by(&key, ca).unwrap();
    Identity {
        chain: vec![cert.der().clone()],
        key,
    }
}

fn dialler(ca: &CertifiedIssuer<'static, KeyPair>) -> (Dialler, Arc<TrustStore>) {
    let mut roots = RootCertStore::empty();
    roots.add(ca.der().clone()).unwrap();
    let trust = Arc::new(TrustStore::default());
    (Dialler::new(roots, trust.clone()).unwrap(), trust)
}

fn acceptor(id: &Identity) -> TlsAcceptor {
    let provider = Arc::new(provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            id.chain.clone(),
            PrivatePkcs8KeyDer::from(id.key.serialize_der()).into(),
        )
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

/// Serves WebSockets over TLS with whatever `shown` holds, answering each message, and drops
/// a connection when `drop_after` says so. `upgrades` counts those that got as far as HTTP.
struct Server {
    at: SocketAddr,
    shown: Arc<Mutex<TlsAcceptor>>,
    upgrades: Arc<AtomicUsize>,
    cut: Arc<tokio::sync::Notify>,
}

fn serve(id: &Identity) -> Server {
    let listener = runtime()
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let server = Server {
        at: listener.local_addr().unwrap(),
        shown: Arc::new(Mutex::new(acceptor(id))),
        upgrades: Arc::default(),
        cut: Arc::default(),
    };
    let (shown, upgrades, cut) = (
        server.shown.clone(),
        server.upgrades.clone(),
        server.cut.clone(),
    );
    runtime().spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let tls = shown.lock().unwrap().clone();
            let (upgrades, cut) = (upgrades.clone(), cut.clone());
            tokio::spawn(async move {
                let Ok(stream) = tls.accept(tcp).await else {
                    return;
                };
                let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                upgrades.fetch_add(1, Ordering::SeqCst);
                let _ = ws
                    .send(Message::Text(r#"{"type":"hello"}"#.to_owned()))
                    .await;
                loop {
                    tokio::select! {
                        _ = cut.notified() => return,
                        m = ws.next() => if !matches!(m, Some(Ok(_))) { return },
                    }
                }
            });
        }
    });
    server
}

/// Dials and returns `Ok(())` once connected and heard from, or the reason it failed.
fn dial(d: &Dialler, url: &str) -> Result<(), Problem> {
    let inbox = Arc::new(Mutex::new(VecDeque::new()));
    let (handle, _tx) = spawn_graph_stream_via(
        d.clone(),
        url.to_owned(),
        String::new(),
        inbox.clone(),
        LivenessConfig::default(),
    );
    let t0 = Instant::now();
    let mut problem = None;
    let mut out = None;
    while out.is_none() && t0.elapsed() < Duration::from_secs(8) {
        for ev in inbox.lock().unwrap().drain(..) {
            match ev {
                GraphInbound::Text(_) => out = Some(Ok(())),
                GraphInbound::Failed(p) => problem = Some(p),
                GraphInbound::Disconnected => {
                    out = Some(Err(problem.take().expect("a reason comes first")));
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.abort();
    out.expect("connected or failed in time")
}

fn refused(d: &Dialler, server: &Server, host: &str) -> Problem {
    let before = server.upgrades.load(Ordering::SeqCst);
    let p = dial(d, &format!("wss://{host}:{}/wss", server.at.port())).unwrap_err();
    assert_eq!(
        server.upgrades.load(Ordering::SeqCst),
        before,
        "nothing was sent to a server that is not trusted"
    );
    p
}

#[test]
fn a_certificate_from_a_known_authority_needs_no_question() {
    let ca = authority();
    let (d, trust) = dialler(&ca);
    let server = serve(&issued(&ca, params(&["localhost", "127.0.0.1"])));
    let port = server.at.port();
    dial(&d, &format!("wss://localhost:{port}/wss")).unwrap();
    dial(&d, &format!("wss://127.0.0.1:{port}/wss")).unwrap();
    assert_eq!(trust.get(&format!("localhost:{port}")), Some(Known::Public));
}

#[test]
fn a_self_signed_server_is_asked_about_then_kept_to() {
    let (d, trust) = dialler(&authority());
    let id = self_signed(params(&["home.local"]));
    let server = serve(&id);
    let at = format!("localhost:{}", server.at.port());

    let first = refused(&d, &server, "localhost");
    assert_eq!(first.kind, ProblemKind::FirstUse);
    assert_eq!(first.authority, at);
    let seen = first.certificate.unwrap();
    assert_eq!(seen.fingerprint, id.fingerprint());
    assert_eq!(seen.names, ["home.local"]);
    assert_eq!(
        refused(&d, &server, "localhost").kind,
        ProblemKind::FirstUse,
        "asking is not agreeing"
    );

    trust.pin(&at, &seen.fingerprint, &seen.pem).unwrap();
    dial(&d, &format!("wss://{at}/wss")).unwrap();
    dial(&d, &format!("wss://{at}/wss")).unwrap();
    // The same machine by another name is another server.
    assert_eq!(
        refused(&d, &server, "127.0.0.1").kind,
        ProblemKind::FirstUse
    );
}

#[test]
fn a_changed_certificate_is_refused_whoever_signed_it() {
    let ca = authority();
    let (d, trust) = dialler(&ca);
    let id = self_signed(params(&["localhost"]));
    let server = serve(&id);
    let at = format!("localhost:{}", server.at.port());
    trust.pin(&at, &id.fingerprint(), &id.pem()).unwrap();
    dial(&d, &format!("wss://{at}/wss")).unwrap();

    for other in [
        self_signed(params(&["localhost"])),
        issued(&ca, params(&["localhost"])),
    ] {
        *server.shown.lock().unwrap() = acceptor(&other);
        let p = refused(&d, &server, "localhost");
        assert_eq!(p.kind, ProblemKind::Changed);
        assert_eq!(p.expected, Some(id.fingerprint()));
        assert_eq!(p.certificate.unwrap().fingerprint, other.fingerprint());
    }
    // It is the pin that stands, not the last one seen.
    *server.shown.lock().unwrap() = acceptor(&id);
    dial(&d, &format!("wss://{at}/wss")).unwrap();
}

/// The old pin stays until the wearer confirms the new certificate, so the refusal itself has
/// to say whether the new one could be confirmed, by the rules of a first use.
#[test]
fn a_changed_certificate_says_whether_it_may_replace_the_pin() {
    let ca = authority();
    let (d, trust) = dialler(&ca);
    let id = self_signed(params(&["localhost"]));
    let server = serve(&id);
    let at = format!("localhost:{}", server.at.port());
    trust.pin(&at, &id.fingerprint(), &id.pem()).unwrap();
    let mut old = params(&["localhost"]);
    old.not_before = rcgen::date_time_ymd(2020, 1, 1);
    old.not_after = rcgen::date_time_ymd(2021, 1, 1);
    for (shown, want) in [
        (
            self_signed(params(&["localhost"])),
            Some(Replacement::SelfSigned),
        ),
        (
            issued(&ca, params(&["localhost"])),
            Some(Replacement::Public),
        ),
        (self_signed(old), None),
        (
            issued(&authority_named("stranger"), params(&["localhost"])),
            None,
        ),
    ] {
        *server.shown.lock().unwrap() = acceptor(&shown);
        let p = refused(&d, &server, "localhost");
        assert_eq!(p.kind, ProblemKind::Changed);
        assert_eq!(p.replacement, want);
    }
    assert!(matches!(trust.get(&at), Some(Known::Pinned { .. })));
}

/// TLS 1.2 and 1.3 prove possession of the key in different messages, checked separately.
#[test]
fn a_copied_certificate_without_its_key_is_refused() {
    for version in [&rustls::version::TLS13, &rustls::version::TLS12] {
        copied_certificate_is_refused(version);
    }
}

fn copied_certificate_is_refused(version: &'static rustls::SupportedProtocolVersion) {
    let (d, trust) = dialler(&authority());
    let id = self_signed(params(&["localhost"]));
    let mut thief = self_signed(params(&["localhost"]));
    thief.chain = id.chain.clone();
    // rustls will not serve a mismatched pair unless told to, as a thief would.
    let provider = provider();
    let key = provider
        .key_provider
        .load_private_key(PrivatePkcs8KeyDer::from(thief.key.serialize_der()).into())
        .unwrap();
    #[derive(Debug)]
    struct Shows(Arc<rustls::sign::CertifiedKey>);
    impl rustls::server::ResolvesServerCert for Shows {
        fn resolve(
            &self,
            _: rustls::server::ClientHello<'_>,
        ) -> Option<Arc<rustls::sign::CertifiedKey>> {
            Some(self.0.clone())
        }
    }
    let config = ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[version])
        .unwrap()
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(Shows(Arc::new(rustls::sign::CertifiedKey::new(
            thief.chain.clone(),
            key,
        )))));
    let server = serve(&id);
    let at = format!("localhost:{}", server.at.port());
    trust.pin(&at, &id.fingerprint(), &id.pem()).unwrap();
    *server.shown.lock().unwrap() = TlsAcceptor::from(Arc::new(config));
    assert_eq!(
        refused(&d, &server, "localhost").kind,
        ProblemKind::TlsFailed
    );
}

#[test]
fn a_host_that_had_a_public_certificate_is_not_asked_about() {
    let ca = authority();
    let (d, _) = dialler(&ca);
    let server = serve(&issued(&ca, params(&["localhost"])));
    dial(&d, &format!("wss://localhost:{}/wss", server.at.port())).unwrap();
    *server.shown.lock().unwrap() = acceptor(&self_signed(params(&["localhost"])));
    let lost = refused(&d, &server, "localhost");
    assert_eq!(lost.kind, ProblemKind::PublicLost);
    assert_eq!(lost.replacement, Some(Replacement::SelfSigned));

    // Having had a public certificate does not excuse the next one its own faults.
    let mut old = params(&["localhost"]);
    old.not_before = rcgen::date_time_ymd(2020, 1, 1);
    old.not_after = rcgen::date_time_ymd(2021, 1, 1);
    *server.shown.lock().unwrap() = acceptor(&self_signed(old));
    let expired = refused(&d, &server, "localhost");
    assert_eq!(expired.kind, ProblemKind::Expired);
    assert_eq!(expired.replacement, None);
}

#[test]
fn an_expired_certificate_is_refused_even_when_confirmed() {
    let ca = authority();
    let (d, trust) = dialler(&ca);
    let old = || {
        let mut p = params(&["localhost"]);
        p.not_before = rcgen::date_time_ymd(2020, 1, 1);
        p.not_after = rcgen::date_time_ymd(2021, 1, 1);
        p
    };
    let id = self_signed(old());
    let server = serve(&id);
    let p = refused(&d, &server, "localhost");
    assert_eq!(p.kind, ProblemKind::Expired);
    assert_eq!(p.certificate.unwrap().not_after, "2021-01-01");
    let at = format!("localhost:{}", server.at.port());
    trust.pin(&at, &id.fingerprint(), &id.pem()).unwrap();
    assert_eq!(refused(&d, &server, "localhost").kind, ProblemKind::Expired);

    // By a day is out of date too.
    let mut lately = params(&["localhost"]);
    let yesterday = std::time::SystemTime::now() - Duration::from_secs(86_400);
    lately.not_after = yesterday.into();
    let id = self_signed(lately);
    let server = serve(&id);
    let at = format!("localhost:{}", server.at.port());
    trust.pin(&at, &id.fingerprint(), &id.pem()).unwrap();
    assert_eq!(refused(&d, &server, "localhost").kind, ProblemKind::Expired);

    let server = serve(&issued(&ca, old()));
    assert_eq!(refused(&d, &server, "localhost").kind, ProblemKind::Expired);
}

#[test]
fn a_certificate_not_valid_yet_is_refused() {
    let (d, _) = dialler(&authority());
    let mut p = params(&["localhost"]);
    p.not_before = rcgen::date_time_ymd(2090, 1, 1);
    p.not_after = rcgen::date_time_ymd(2091, 1, 1);
    let server = serve(&self_signed(p));
    assert_eq!(
        refused(&d, &server, "localhost").kind,
        ProblemKind::NotYetValid
    );
    // By a day is early too.
    let mut soon = params(&["localhost"]);
    soon.not_before = (std::time::SystemTime::now() + Duration::from_secs(86_400)).into();
    let server = serve(&self_signed(soon));
    assert_eq!(
        refused(&d, &server, "localhost").kind,
        ProblemKind::NotYetValid
    );
}

#[test]
fn the_wrong_host_and_an_unknown_authority_are_refused_not_asked_about() {
    let ca = authority();
    let (d, _) = dialler(&ca);
    let server = serve(&issued(&ca, params(&["elsewhere.example"])));
    assert_eq!(
        refused(&d, &server, "localhost").kind,
        ProblemKind::WrongHost
    );
    let server = serve(&issued(
        &authority_named("stranger"),
        params(&["localhost"]),
    ));
    assert_eq!(
        refused(&d, &server, "localhost").kind,
        ProblemKind::UnknownIssuer
    );
}

#[test]
fn a_key_only_half_the_client_could_check_is_not_offered() {
    let (d, _) = dialler(&authority());
    let key = KeyPair::generate_for(&PKCS_ED25519).unwrap();
    let cert = params(&["localhost"]).self_signed(&key).unwrap();
    let server = serve(&Identity {
        chain: vec![cert.der().clone()],
        key,
    });
    assert_eq!(
        refused(&d, &server, "localhost").kind,
        ProblemKind::BadCertificate
    );
}

/// A server without encryption that speaks `answer` (or WebSocket, given none).
fn plain(answer: Option<&'static str>) -> SocketAddr {
    let listener = runtime()
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let at = listener.local_addr().unwrap();
    runtime().spawn(async move {
        while let Ok((mut tcp, _)) = listener.accept().await {
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                if let Some(answer) = answer {
                    let _ = tcp.read(&mut [0u8; 4096]).await;
                    let _ = tcp.write_all(answer.as_bytes()).await;
                    let _ = tcp.shutdown().await;
                } else if let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await {
                    let _ = ws.send(Message::Text("{}".to_owned())).await;
                    while let Some(Ok(_)) = ws.next().await {}
                }
            });
        }
    });
    at
}

#[test]
fn a_plain_server_on_an_encrypted_address_is_named_as_such() {
    let (d, _) = dialler(&authority());
    for answer in [Some("HTTP/1.1 400 Bad Request\r\n\r\n"), None] {
        let at = plain(answer);
        let p = dial(&d, &format!("wss://{at}/wss")).unwrap_err();
        assert_eq!(p.kind, ProblemKind::NotTls, "{p}");
    }
}

#[test]
fn a_plain_address_to_an_encrypted_port_says_to_use_https() {
    let (d, _) = dialler(&authority());
    let at = plain(Some(
        "HTTP/1.1 400 Bad Request\r\nContent-Length: 54\r\n\r\nThe plain HTTP request was sent to HTTPS port\r\n        ",
    ));
    let p = dial(&d, &format!("ws://{at}/wss")).unwrap_err();
    assert_eq!(p.kind, ProblemKind::NeedsTls, "{p}");
    let server = serve(&self_signed(params(&["localhost"])));
    let p = dial(&d, &format!("ws://{}/wss", server.at)).unwrap_err();
    assert_eq!(p.kind, ProblemKind::NeedsTls, "{p}");
}

#[test]
fn plain_loopback_works_as_before() {
    let (d, _) = dialler(&authority());
    dial(&d, &format!("ws://{}/wss", plain(None))).unwrap();
}

#[test]
fn nobody_listening_and_no_such_host_are_told_apart() {
    let (d, _) = dialler(&authority());
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let at = free.local_addr().unwrap();
    drop(free);
    let p = dial(&d, &format!("wss://{at}/wss")).unwrap_err();
    assert_eq!(p.kind, ProblemKind::Refused);
    let p = dial(&d, "wss://no-such-host.invalid:1/wss").unwrap_err();
    assert_eq!(p.kind, ProblemKind::Unreachable);
}

#[test]
fn a_refusal_by_the_server_carries_its_status() {
    let (d, _) = dialler(&authority());
    let at = plain(Some(
        "HTTP/1.1 403 Forbidden\r\nContent-Length: 24\r\n\r\nInsufficient permissions",
    ));
    let p = dial(&d, &format!("ws://{at}/wss")).unwrap_err();
    assert_eq!((p.kind, p.status), (ProblemKind::Http, Some(403)));
}

#[test]
fn a_dropped_connection_is_judged_again_when_it_comes_back() {
    let (d, trust) = dialler(&authority());
    let id = self_signed(params(&["localhost"]));
    let server = serve(&id);
    let at = format!("localhost:{}", server.at.port());
    trust.pin(&at, &id.fingerprint(), &id.pem()).unwrap();
    let inbox = Arc::new(Mutex::new(VecDeque::new()));
    let (handle, _tx) = spawn_graph_stream_via(
        d.clone(),
        format!("wss://{at}/wss"),
        String::new(),
        inbox.clone(),
        LivenessConfig::default(),
    );
    let wait = |want: fn(&GraphInbound) -> bool| {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(8) {
            if inbox.lock().unwrap().drain(..).any(|e| want(&e)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("not seen in time");
    };
    wait(|e| matches!(e, GraphInbound::Text(_)));
    server.cut.notify_waiters();
    wait(|e| matches!(e, GraphInbound::Disconnected));
    handle.abort();
    dial(&d, &format!("wss://{at}/wss")).unwrap();
    assert_eq!(server.upgrades.load(Ordering::SeqCst), 2);
    *server.shown.lock().unwrap() = acceptor(&self_signed(params(&["localhost"])));
    assert_eq!(refused(&d, &server, "localhost").kind, ProblemKind::Changed);
}

#[test]
fn presence_is_held_to_the_same_rule() {
    let (d, _) = dialler(&authority());
    let server = serve(&self_signed(params(&["localhost"])));
    let inbox = Arc::new(Mutex::new(VecDeque::new()));
    let (handle, _tx) = spawn_presence_via(
        d,
        format!("wss://localhost:{}/ws/presence", server.at.port()),
        ROOM.to_owned(),
        "tester".to_owned(),
        "01".repeat(32),
        inbox.clone(),
        tokio::sync::watch::channel(Default::default()).1,
    );
    let t0 = Instant::now();
    let mut kinds = Vec::new();
    while kinds.len() < 2 && t0.elapsed() < Duration::from_secs(8) {
        for ev in inbox.lock().unwrap().drain(..) {
            kinds.push(match ev {
                PresenceInbound::Failed(p) => format!("{:?}", p.kind),
                PresenceInbound::Disconnected => "gone".to_owned(),
                _ => "other".to_owned(),
            });
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.abort();
    assert_eq!(kinds, ["FirstUse", "gone"]);
    assert_eq!(server.upgrades.load(Ordering::SeqCst), 0);
}

/// A server that reads the request, says `answer` whatever it was, and hangs up; over TLS
/// with `id`, or in clear.
fn says(id: Option<&Identity>, answer: String) -> SocketAddr {
    use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
    async fn answer_one(mut io: impl AsyncRead + AsyncWrite + Unpin, answer: String) {
        let _ = io.read(&mut [0u8; 4096]).await;
        let _ = io.write_all(answer.as_bytes()).await;
        let _ = io.shutdown().await;
    }
    let tls = id.map(acceptor);
    let listener = runtime()
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let at = listener.local_addr().unwrap();
    runtime().spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let (tls, answer) = (tls.clone(), answer.clone());
            tokio::spawn(async move {
                match tls {
                    Some(tls) => {
                        if let Ok(stream) = tls.accept(tcp).await {
                            answer_one(stream, answer).await;
                        }
                    }
                    None => answer_one(tcp, answer).await,
                }
            });
        }
    });
    at
}

fn http(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// What the wearer is told rests on what the server answered the upgrade with: "use https" is
/// said only to a plain address that an encrypted port turned away.
#[test]
fn an_answer_to_the_upgrade_is_named_for_what_it_is() {
    let ca = authority();
    let (d, _) = dialler(&ca);
    let id = issued(&ca, params(&["127.0.0.1"]));
    let turned_away = "The plain HTTP request was sent to HTTPS port";
    for (secure, answer, kind, status) in [
        (
            false,
            "\x15\x03\x03\x00\x02\x02\x46".to_owned(),
            ProblemKind::NeedsTls,
            None,
        ),
        (
            true,
            "\x15\x03\x03\x00\x02\x02\x46".to_owned(),
            ProblemKind::Protocol,
            None,
        ),
        (false, String::new(), ProblemKind::Protocol, None),
        (
            false,
            http("400 Bad Request", turned_away),
            ProblemKind::NeedsTls,
            Some(400),
        ),
        (
            true,
            http("400 Bad Request", turned_away),
            ProblemKind::Http,
            Some(400),
        ),
        (
            false,
            http("403 Forbidden", turned_away),
            ProblemKind::Http,
            Some(403),
        ),
        (
            false,
            http("400 Bad Request", "no such room"),
            ProblemKind::Http,
            Some(400),
        ),
    ] {
        let at = says(secure.then_some(&id), answer.clone());
        let scheme = if secure { "wss" } else { "ws" };
        let p = dial(&d, &format!("{scheme}://{at}/wss")).unwrap_err();
        assert_eq!((p.kind, p.status), (kind, status), "{scheme} {answer:?}");
        assert_eq!(p.authority, at.to_string(), "{scheme} {answer:?}");
    }
}

/// The server writes the body, and it reaches the panel.
#[test]
fn no_more_than_the_start_of_an_answer_is_kept() {
    let (d, _) = dialler(&authority());
    let at = says(None, http("500 Oh", &"x".repeat(3000)));
    let p = dial(&d, &format!("ws://{at}/wss")).unwrap_err();
    assert_eq!(p.detail, "x".repeat(400));
}
