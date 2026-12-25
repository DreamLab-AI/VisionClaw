//! Encrypted connections and whom to trust with them (ADR-2246).
//!
//! Every socket the client opens goes through [`Dialler::open`]. `ws://` is plain TCP, as it
//! always was. `wss://` is rustls with the `ring` provider, and the server's certificate must
//! pass one of two tests:
//!
//! - it chains to a public authority (the Mozilla set in `webpki-roots`) and names the host; or
//! - it is self-signed, and its SHA-256 fingerprint is the one the wearer confirmed for this
//!   host and port. The first time, the connection is refused with [`ProblemKind::FirstUse`]
//!   and the fingerprint, so that the headset can show it and ask. Only a server reached on a
//!   local address by a local name or number is asked about.
//!
//! A pin is for one host and port, holds until the wearer forgets it, and is not replaced by
//! anything a server presents, not even a certificate from a public authority. A host that once
//! had a public certificate is not offered for confirmation with a self-signed one. There is no
//! way to connect without one of the two tests, and none should be added.
//!
//! HTTP requests are Godot's own (`HTTPRequest`, mbedTLS). They get the confirmed certificate
//! as their only authority, which gives the same answer; see `scripts/net_trust.gd`.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use base64::Engine;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore,
    SignatureScheme,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::http::Uri;
use x509_parser::extensions::GeneralName;
use x509_parser::prelude::{FromDer, X509Certificate};

/// How long reaching a server, and then agreeing on encryption with it, may each take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A byte stream under a WebSocket, encrypted or not.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

// --- addresses ---------------------------------------------------------------

/// A server's address, as typed or as configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// `wss` rather than `ws`.
    pub secure: bool,
    /// Lower case, without the brackets of an IPv6 literal.
    pub host: String,
    pub port: u16,
    /// Empty, or begins with "/" and does not end with one.
    pub path: String,
}

/// Why some text is not a server's address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("Type the server's address first.")]
    Empty,
    #[error("The address must begin with https:// (or wss://), or with just the server's name.")]
    Scheme,
    #[error("Leave out everything that is not the address: no password, token, ? or #.")]
    Extra,
    #[error("That is not a server's name or number.")]
    Host,
    #[error("The port must be a number from 1 to 65535.")]
    Port,
}

impl Address {
    /// Reads `host`, `host:port` or a `ws`, `wss`, `http` or `https` address. With no scheme it
    /// is encrypted. Anything that could carry a credential is refused, so none can end up in
    /// the settings file or on the panel.
    pub fn parse(text: &str) -> Result<Self, AddressError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(AddressError::Empty);
        }
        let (secure, rest) = match text.split_once("://") {
            None => (true, text),
            Some((scheme, rest)) => match scheme.to_ascii_lowercase().as_str() {
                "wss" | "https" => (true, rest),
                "ws" | "http" => (false, rest),
                _ => return Err(AddressError::Scheme),
            },
        };
        if rest.contains(['@', '?', '#', '\\']) {
            return Err(AddressError::Extra);
        }
        let (authority, path) = match rest.find('/') {
            Some(at) => (&rest[..at], rest[at..].trim_end_matches('/')),
            None => (rest, ""),
        };
        if !path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/-._~".contains(c))
        {
            return Err(AddressError::Extra);
        }
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (host, after) = v6.split_once(']').ok_or(AddressError::Host)?;
            host.parse::<std::net::Ipv6Addr>()
                .map_err(|_| AddressError::Host)?;
            match after {
                "" => (host, None),
                _ => (
                    host,
                    Some(after.strip_prefix(':').ok_or(AddressError::Port)?),
                ),
            }
        } else {
            match authority.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        // What a certificate can name is what can be typed: a DNS name or an IP number.
        if host.is_empty() || ServerName::try_from(host.as_str()).is_err() {
            return Err(AddressError::Host);
        }
        let port = match port {
            None => {
                if secure {
                    443
                } else {
                    80
                }
            }
            Some(p) if p.chars().all(|c| c.is_ascii_digit()) => p
                .parse::<u16>()
                .ok()
                .filter(|p| *p > 0)
                .ok_or(AddressError::Port)?,
            Some(_) => return Err(AddressError::Port),
        };
        Ok(Self {
            secure,
            host,
            port,
            path: path.to_owned(),
        })
    }

    /// `host:port`, the name a pin is kept under.
    pub fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// The address as a WebSocket base. A port that goes without saying is left out, because
    /// servers compare the signed address with the one they see.
    pub fn base(&self) -> String {
        let (scheme, usual) = if self.secure {
            ("wss", 443)
        } else {
            ("ws", 80)
        };
        let authority = self.authority();
        let authority = if self.port == usual {
            authority.trim_end_matches(&format!(":{usual}"))
        } else {
            &authority
        };
        format!("{scheme}://{authority}{}", self.path)
    }

    /// Whether it is this same device, where nobody else can listen.
    pub fn is_loopback(&self) -> bool {
        self.host == "localhost" || self.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }

    /// Whether it is a number that is not on a home network. Of a name only the connection
    /// can tell.
    pub fn is_outside(&self) -> bool {
        self.host
            .parse::<IpAddr>()
            .is_ok_and(|ip| !is_home_network(ip))
    }
}

/// Whether an address belongs to a home or office network, a link or this device: the only
/// places where a self-signed certificate is offered for confirmation. Includes the shared
/// range that Tailscale uses.
pub fn is_local_network(ip: IpAddr) -> bool {
    let shared = match ip.to_canonical() {
        IpAddr::V4(v4) => v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]),
        IpAddr::V6(_) => false,
    };
    shared || is_home_network(ip)
}

/// [`is_local_network`] without the shared range 100.64.0.0/10: where unencrypted sound may
/// go. That range is Tailscale's, which encrypts by itself, but also that of providers who put
/// many customers behind one address (RFC 6598), and the number does not tell which. A
/// certificate from there is only asked about; sound that has gone out cannot be taken back.
pub fn is_home_network(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            let head = v6.segments()[0];
            v6.is_loopback() || head & 0xfe00 == 0xfc00 || head & 0xffc0 == 0xfe80
        }
    }
}

/// Whether a host is named in a way that only means something at home: a number, a single
/// word, or a name under a suffix kept for private networks. A DNS answer on the local network
/// can put any public name on a local address, so the address alone does not show that a
/// server is one's own.
fn is_local_name(name: &ServerName<'_>) -> bool {
    const HOME: [&str; 6] = [
        ".local",
        ".lan",
        ".home",
        ".home.arpa",
        ".internal",
        // Tailscale's names, which resolve only inside a tailnet.
        ".ts.net",
    ];
    match name {
        ServerName::DnsName(dns) => {
            let name = dns.as_ref().to_ascii_lowercase();
            !name.contains('.') || HOME.iter().any(|suffix| name.ends_with(suffix))
        }
        ServerName::IpAddress(_) => true,
        _ => false,
    }
}

// --- what is known of a server --------------------------------------------------

/// What this headset remembers of one server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    /// The wearer confirmed this certificate. Kept whole, since HTTP needs it.
    Pinned { fingerprint: [u8; 32], pem: String },
    /// It has shown a certificate from a public authority.
    Public,
}

/// Why a pin was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PinError {
    #[error("the certificate cannot be read")]
    Certificate,
    #[error("the fingerprint is not that certificate's")]
    Mismatch,
}

/// What is remembered of each server, by `host:port`.
#[derive(Debug, Default)]
pub struct TrustStore {
    known: RwLock<HashMap<String, Known>>,
}

impl TrustStore {
    pub fn get(&self, authority: &str) -> Option<Known> {
        self.known.read().ok()?.get(authority).cloned()
    }

    /// Trust the certificate `pem` for `authority`. `fingerprint` is the text the wearer was
    /// shown; a certificate that does not have it is refused, so a damaged or edited settings
    /// file cannot put another in its place unnoticed.
    pub fn pin(&self, authority: &str, fingerprint: &str, pem: &str) -> Result<(), PinError> {
        let der = der_of(pem).ok_or(PinError::Certificate)?;
        X509Certificate::from_der(&der).map_err(|_| PinError::Certificate)?;
        let actual = fingerprint_of(&der);
        if !show_fingerprint(&actual).eq_ignore_ascii_case(fingerprint.trim()) {
            return Err(PinError::Mismatch);
        }
        self.put(
            authority,
            Known::Pinned {
                fingerprint: actual,
                pem: pem_of(&der),
            },
        );
        Ok(())
    }

    pub fn mark_public(&self, authority: &str) {
        self.put(authority, Known::Public);
    }

    pub fn forget(&self, authority: &str) {
        if let Ok(mut known) = self.known.write() {
            known.remove(authority);
        }
    }

    fn put(&self, authority: &str, what: Known) {
        if let Ok(mut known) = self.known.write() {
            known.insert(authority.to_owned(), what);
        }
    }
}

/// SHA-256 of a certificate, as every browser and `openssl x509 -fingerprint -sha256` give it.
pub fn fingerprint_of(der: &[u8]) -> [u8; 32] {
    Sha256::digest(der).into()
}

/// `AB:CD:…`, upper case.
pub fn show_fingerprint(fingerprint: &[u8; 32]) -> String {
    let pairs: Vec<String> = fingerprint.iter().map(|b| format!("{b:02X}")).collect();
    pairs.join(":")
}

fn pem_of(der: &[u8]) -> String {
    let text = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in text.as_bytes().chunks(64) {
        out.extend(line.iter().map(|b| char::from(*b)));
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

fn der_of(pem: &str) -> Option<Vec<u8>> {
    use rustls::pki_types::pem::PemObject;
    CertificateDer::from_pem_slice(pem.as_bytes())
        .ok()
        .map(|c| c.to_vec())
}

// --- what can go wrong ------------------------------------------------------------

/// Why a connection failed, in kinds the panel has words for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// No answer: no such name, no route, or nothing in time.
    Unreachable,
    /// The machine is there and nothing listens on that port.
    Refused,
    /// `wss` to something that does not speak TLS.
    NotTls,
    /// `ws` to something that wants TLS.
    NeedsTls,
    /// Self-signed, on the local network, and never confirmed: ask.
    FirstUse,
    /// Not the certificate that was confirmed.
    Changed,
    /// Self-signed, where there used to be a public certificate.
    PublicLost,
    /// Self-signed, and not reached on the local network by a local name or number.
    SelfSigned,
    Expired,
    NotYetValid,
    WrongHost,
    UnknownIssuer,
    /// Any other fault in the certificate.
    BadCertificate,
    TlsFailed,
    /// Not encrypted, and the address reached is not on a home network
    /// ([`Dialler::plain_at_home_only`]).
    Exposed,
    /// The server answered the upgrade with an HTTP status.
    Http,
    /// The server is there and does not speak as expected.
    Protocol,
    /// The server wants the sign-in to a room that named no server (ADR-2264), which is not given.
    OldServer,
    /// The server did not accept the sign-in to a room; `detail` is its reason.
    SignInRefused,
}

/// What a certificate that replaced the confirmed one is, when it could be trusted in its
/// place by the same rules as one never seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Replacement {
    /// For the wearer to compare and confirm.
    SelfSigned,
    /// A public authority vouches for it and it names the host.
    Public,
}

/// A certificate as the wearer is shown it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeenCertificate {
    pub fingerprint: String,
    /// The names and numbers it is for.
    pub names: Vec<String>,
    /// `YYYY-MM-DD`.
    pub not_after: String,
    pub pem: String,
}

/// A failed connection. Holds nothing secret: addresses, a certificate and error text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub kind: ProblemKind,
    pub authority: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<Box<SeenCertificate>>,
    /// The fingerprint that was confirmed, when another came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// Set with [`ProblemKind::Changed`] and [`ProblemKind::PublicLost`] only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacement: Option<Replacement>,
}

impl Problem {
    pub fn new(kind: ProblemKind, authority: &str, detail: impl Into<String>) -> Self {
        Self {
            kind,
            authority: authority.to_owned(),
            detail: detail.into(),
            certificate: None,
            expected: None,
            status: None,
            replacement: None,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} at {}: {}", self.kind, self.authority, self.detail)
    }
}

// --- judging a certificate ---------------------------------------------------------

struct Parsed {
    self_signed: bool,
    names: Vec<String>,
    not_before: i64,
    not_after: i64,
    seen: SeenCertificate,
    /// RSA or elliptic curve: what the HTTP half (mbedTLS) can check too.
    usual_key: bool,
}

fn parse(der: &[u8]) -> Option<Parsed> {
    let (_, cert) = X509Certificate::from_der(der).ok()?;
    let mut names = Vec::new();
    if let Ok(Some(san)) = cert.subject_alternative_name() {
        for name in &san.value.general_names {
            match name {
                GeneralName::DNSName(dns) => names.push((*dns).to_owned()),
                GeneralName::IPAddress(raw) => {
                    if let Ok(v4) = <[u8; 4]>::try_from(*raw) {
                        names.push(IpAddr::from(v4).to_string());
                    } else if let Ok(v6) = <[u8; 16]>::try_from(*raw) {
                        names.push(IpAddr::from(v6).to_string());
                    }
                }
                _ => {}
            }
        }
    } else if let Some(cn) = cert
        .subject()
        .iter_common_name()
        .next()
        .and_then(|cn| cn.as_str().ok())
    {
        names.push(cn.to_owned());
    }
    // Shown to the wearer beside the fingerprint, so nothing that is not a name may be in it.
    names.retain(|name| {
        ServerName::try_from(name.strip_prefix("*.").unwrap_or(name.as_str())).is_ok()
    });
    let key = cert.public_key().algorithm.algorithm.to_id_string();
    let end = cert.validity().not_after.to_datetime();
    Some(Parsed {
        self_signed: cert.subject().as_raw() == cert.issuer().as_raw(),
        not_before: cert.validity().not_before.timestamp(),
        not_after: cert.validity().not_after.timestamp(),
        seen: SeenCertificate {
            fingerprint: show_fingerprint(&fingerprint_of(der)),
            names: names.clone(),
            not_after: format!(
                "{:04}-{:02}-{:02}",
                end.year(),
                u8::from(end.month()),
                end.day()
            ),
            pem: pem_of(der),
        },
        names,
        usual_key: matches!(key.as_str(), "1.2.840.113549.1.1.1" | "1.2.840.10045.2.1"),
    })
}

/// A name that a certificate is for, which is what mbedTLS must be told to look for when the
/// server is reached by another.
pub fn name_in(pem: &str) -> Option<String> {
    let names = parse(&der_of(pem)?)?.names;
    let dns = names.iter().find(|n| n.parse::<IpAddr>().is_err());
    Some(dns.or(names.first())?.replacen('*', "any", 1))
}

/// Checks one handshake's certificate, and says in `verdict` what was wrong with it.
#[derive(Debug)]
struct Judge {
    public: Arc<WebPkiServerVerifier>,
    authority: String,
    known: Option<Known>,
    local: bool,
    verdict: Arc<Mutex<Option<Problem>>>,
}

impl Judge {
    fn judge(
        &self,
        cert: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<(), Problem> {
        let Some(parsed) = parse(cert) else {
            return Err(self.problem(ProblemKind::BadCertificate, "it cannot be read", None));
        };
        let seen = &parsed.seen;
        if let Some(Known::Pinned { fingerprint, .. }) = &self.known {
            if fingerprint_of(cert) == *fingerprint {
                return self.in_date(&parsed, now);
            }
            let mut p = self.problem(ProblemKind::Changed, "not the one confirmed", Some(seen));
            p.expected = Some(show_fingerprint(fingerprint));
            p.replacement = match self.unpinned(&parsed, cert, intermediates, name, ocsp, now) {
                Ok(()) => Some(Replacement::Public),
                Err(other) => {
                    (other.kind == ProblemKind::FirstUse).then_some(Replacement::SelfSigned)
                }
            };
            return Err(p);
        }
        self.unpinned(&parsed, cert, intermediates, name, ocsp, now)
            .map_err(|mut p| {
                if p.kind == ProblemKind::FirstUse && self.known == Some(Known::Public) {
                    p.kind = ProblemKind::PublicLost;
                    p.replacement = Some(Replacement::SelfSigned);
                }
                p
            })
    }

    /// The verdict on a certificate where none was confirmed.
    fn unpinned(
        &self,
        parsed: &Parsed,
        cert: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<(), Problem> {
        let seen = &parsed.seen;
        let error = match self
            .public
            .verify_server_cert(cert, intermediates, name, ocsp, now)
        {
            Ok(_) => return Ok(()),
            Err(error) => error,
        };
        if !parsed.self_signed {
            let kind = match &error {
                TlsError::InvalidCertificate(e) => match e {
                    CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
                        ProblemKind::Expired
                    }
                    CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
                        ProblemKind::NotYetValid
                    }
                    CertificateError::NotValidForName
                    | CertificateError::NotValidForNameContext { .. } => ProblemKind::WrongHost,
                    CertificateError::UnknownIssuer => ProblemKind::UnknownIssuer,
                    _ => ProblemKind::BadCertificate,
                },
                _ => ProblemKind::BadCertificate,
            };
            return Err(self.problem(kind, &error.to_string(), Some(seen)));
        }
        if !self.local || !is_local_name(name) {
            return Err(self.problem(ProblemKind::SelfSigned, "self-signed", Some(seen)));
        }
        self.in_date(parsed, now)?;
        if parsed.names.is_empty() {
            return Err(self.problem(ProblemKind::BadCertificate, "it names nobody", Some(seen)));
        }
        if !parsed.usual_key {
            return Err(self.problem(
                ProblemKind::BadCertificate,
                "its key is neither RSA nor elliptic curve (ECDSA)",
                Some(seen),
            ));
        }
        Err(self.problem(ProblemKind::FirstUse, "self-signed", Some(seen)))
    }

    fn in_date(&self, parsed: &Parsed, now: UnixTime) -> Result<(), Problem> {
        let now = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
        let kind = if now > parsed.not_after {
            ProblemKind::Expired
        } else if now < parsed.not_before {
            ProblemKind::NotYetValid
        } else {
            return Ok(());
        };
        Err(self.problem(kind, "out of date", Some(&parsed.seen)))
    }

    fn problem(&self, kind: ProblemKind, detail: &str, seen: Option<&SeenCertificate>) -> Problem {
        let mut p = Problem::new(kind, &self.authority, detail);
        p.certificate = seen.cloned().map(Box::new);
        p
    }
}

impl ServerCertVerifier for Judge {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        self.judge(end_entity, intermediates, server_name, ocsp_response, now)
            .map(|()| ServerCertVerified::assertion())
            .map_err(|problem| {
                if let Ok(mut verdict) = self.verdict.lock() {
                    *verdict = Some(problem);
                }
                TlsError::InvalidCertificate(CertificateError::ApplicationVerificationFailure)
            })
    }

    // That the server holds the certificate's key is always checked, pinned or not.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.public.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        self.public.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.public.supported_verify_schemes()
    }
}

// --- opening a connection -----------------------------------------------------------

/// The estate's provider. rustls marks it deprecated only because it has no post-quantum key
/// exchange; the one that has (aws-lc-rs) needs a C toolchain of its own for Android.
#[allow(deprecated)]
fn provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Opens connections, with one set of public authorities and one memory of servers.
#[derive(Debug, Clone)]
pub struct Dialler {
    provider: Arc<CryptoProvider>,
    public: Arc<WebPkiServerVerifier>,
    trust: Arc<TrustStore>,
    plain_at_home_only: bool,
    /// What the socket is taken to have reached, `None` for an address that cannot be read:
    /// tests have only this machine to dial.
    #[cfg(test)]
    pub(crate) peer_as: Option<Option<std::net::SocketAddr>>,
}

impl Dialler {
    pub fn new(roots: RootCertStore, trust: Arc<TrustStore>) -> Result<Self, String> {
        let provider = Arc::new(provider());
        let public = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            provider,
            public,
            trust,
            plain_at_home_only: false,
            #[cfg(test)]
            peer_as: None,
        })
    }

    /// The one the headset uses.
    pub fn shared() -> &'static Self {
        static SHARED: OnceLock<Dialler> = OnceLock::new();
        SHARED.get_or_init(|| {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            Self::new(roots, Arc::default()).expect("the built-in authorities are not empty")
        })
    }

    /// The same, but an unencrypted connection is given up, before a byte goes out, unless the
    /// address it has reached is on a [home network](is_home_network), and is this device if
    /// `localhost` was dialled. The name that was dialled
    /// does not count, nor what it stood for a moment ago.
    pub fn plain_at_home_only(mut self) -> Self {
        self.plain_at_home_only = true;
        self
    }

    pub fn trust(&self) -> &TrustStore {
        &self.trust
    }

    /// Opens a connection to the host and port of a `ws` or `wss` address. `wrap` goes round the
    /// TCP stream, under any encryption.
    pub async fn open<S: Io + 'static>(
        &self,
        uri: &Uri,
        wrap: impl FnOnce(TcpStream) -> S,
    ) -> Result<Box<dyn Io>, Problem> {
        let address = Address::parse(&format!(
            "{}://{}",
            uri.scheme_str().unwrap_or_default(),
            uri.authority().map_or("", |a| a.as_str())
        ))
        .map_err(|e| Problem::new(ProblemKind::Unreachable, "", e.to_string()))?;
        let authority = address.authority();
        let fail = |kind, detail: String| Problem::new(kind, &authority, detail);
        let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(&authority))
            .await
            .map_err(|_| fail(ProblemKind::Unreachable, "no answer in time".into()))?
            .map_err(|e| {
                let kind = match e.kind() {
                    std::io::ErrorKind::ConnectionRefused => ProblemKind::Refused,
                    _ => ProblemKind::Unreachable,
                };
                fail(kind, e.to_string())
            })?;
        let peer = tcp.peer_addr().ok();
        #[cfg(test)]
        let peer = self.peer_as.unwrap_or(peer);
        if !address.secure {
            // A name for this device lets the caller sign as nobody can listen, so it must be so.
            let expected = |ip: IpAddr| match address.is_loopback() {
                true => ip.to_canonical().is_loopback(),
                false => is_home_network(ip),
            };
            if self.plain_at_home_only && !peer.is_some_and(|a| expected(a.ip())) {
                let at = peer.map_or("an unknown address".into(), |a| a.ip().to_string());
                return Err(fail(ProblemKind::Exposed, at));
            }
            return Ok(Box::new(wrap(tcp)));
        }
        let local = peer.is_some_and(|a| is_local_network(a.ip()));
        let verdict = Arc::new(Mutex::new(None));
        let judge = Judge {
            public: self.public.clone(),
            known: self.trust.get(&authority),
            authority: authority.clone(),
            local,
            verdict: verdict.clone(),
        };
        // Made anew each time: no session is resumed, so the certificate is judged every time.
        let config = ClientConfig::builder_with_provider(self.provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| fail(ProblemKind::TlsFailed, e.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(judge))
            .with_no_client_auth();
        let name = ServerName::try_from(address.host.clone())
            .map_err(|e| fail(ProblemKind::WrongHost, e.to_string()))?;
        let handshake = TlsConnector::from(Arc::new(config)).connect(name, wrap(tcp));
        match tokio::time::timeout(CONNECT_TIMEOUT, handshake).await {
            Ok(Ok(stream)) => {
                if self.trust.get(&authority).is_none() {
                    self.trust.mark_public(&authority);
                }
                Ok(Box::new(stream))
            }
            Ok(Err(e)) => Err(verdict
                .lock()
                .ok()
                .and_then(|mut v| v.take())
                .unwrap_or_else(|| fail(handshake_kind(&e), e.to_string()))),
            Err(_) => Err(fail(
                ProblemKind::NotTls,
                "no answer to the encryption handshake".into(),
            )),
        }
    }
}

fn handshake_kind(e: &std::io::Error) -> ProblemKind {
    let tls = e.get_ref().and_then(|e| e.downcast_ref::<TlsError>());
    match tls {
        Some(TlsError::InvalidMessage(_)) => ProblemKind::NotTls,
        Some(_) => ProblemKind::TlsFailed,
        // Hung up on the greeting, as a plain server does.
        None => ProblemKind::NotTls,
    }
}

// --- the key the owner approves --------------------------------------------------------

/// A public key as people exchange it (`npub1…`, NIP-19), or `None` if it is not one.
pub fn npub(pubkey_hex: &str) -> Option<String> {
    let key: [u8; 32] = hex::decode(pubkey_hex).ok()?.try_into().ok()?;
    bech32::encode::<bech32::Bech32>(bech32::Hrp::parse("npub").ok()?, &key).ok()
}

/// Its beginning and end, cut as the desktop's People and roles screen cuts them.
pub fn short_npub(pubkey_hex: &str) -> Option<String> {
    let npub = npub(pubkey_hex)?;
    Some(format!("{}…{}", &npub[..10], &npub[npub.len() - 6..]))
}

// --- Godot node -------------------------------------------------------------------------

/// GDScript's way to [`Address`], [`TrustStore`] and the public key's short form.
#[cfg(not(test))]
mod node {
    use super::*;
    use godot::prelude::*;

    #[derive(GodotClass)]
    #[class(no_init, base = RefCounted)]
    pub struct ServerTrust {}

    #[godot_api]
    impl ServerTrust {
        /// `{base, authority, secure, loopback, outside}`, or `{error}` in words.
        #[func]
        fn read_address(text: GString) -> Dictionary {
            let mut out = Dictionary::new();
            match Address::parse(&text.to_string()) {
                Ok(a) => {
                    out.set("base", a.base());
                    out.set("authority", a.authority());
                    out.set("secure", a.secure);
                    out.set("loopback", a.is_loopback());
                    out.set("outside", a.is_outside());
                }
                Err(e) => out.set("error", e.to_string()),
            }
            out
        }

        /// Trust this certificate for `authority`. False if it does not have the fingerprint.
        #[func]
        fn pin(authority: GString, fingerprint: GString, pem: GString) -> bool {
            let done = Dialler::shared().trust().pin(
                &authority.to_string(),
                &fingerprint.to_string(),
                &pem.to_string(),
            );
            if let Err(e) = &done {
                tracing::error!("certificate for {authority} not trusted: {e}");
            }
            done.is_ok()
        }

        #[func]
        fn mark_public(authority: GString) {
            Dialler::shared()
                .trust()
                .mark_public(&authority.to_string());
        }

        #[func]
        fn forget(authority: GString) {
            Dialler::shared().trust().forget(&authority.to_string());
        }

        /// `{}`, `{public: true}` or `{fingerprint, certificate, name}`, where `name` is one
        /// the certificate is for.
        #[func]
        fn known(authority: GString) -> Dictionary {
            let mut out = Dictionary::new();
            match Dialler::shared().trust().get(&authority.to_string()) {
                Some(Known::Pinned { fingerprint, pem }) => {
                    out.set("fingerprint", show_fingerprint(&fingerprint));
                    out.set("name", name_in(&pem).unwrap_or_default());
                    out.set("certificate", pem);
                }
                Some(Known::Public) => out.set("public", true),
                None => {}
            }
            out
        }

        #[func]
        fn npub(pubkey_hex: GString) -> GString {
            super::npub(&pubkey_hex.to_string())
                .unwrap_or_default()
                .into()
        }

        #[func]
        fn short_npub(pubkey_hex: GString) -> GString {
            super::short_npub(&pubkey_hex.to_string())
                .unwrap_or_default()
                .into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(text: &str) -> String {
        Address::parse(text).unwrap().base()
    }

    #[test]
    fn a_bare_name_is_encrypted_and_web_addresses_are_understood() {
        assert_eq!(base("Server.Local:3001"), "wss://server.local:3001");
        // One server, one pin, one judgement: a final dot is the same name.
        assert_eq!(base("Server.Local.:3001"), "wss://server.local:3001");
        assert_eq!(base("https://10.0.0.7:3001/"), "wss://10.0.0.7:3001");
        assert_eq!(base("http://localhost:4000"), "ws://localhost:4000");
        assert_eq!(base("wss://example.org:443"), "wss://example.org");
        assert_eq!(base("[fd00::1]:3001"), "wss://[fd00::1]:3001");
        assert_eq!(base("wss://h:1/codescape/"), "wss://h:1/codescape");
    }

    #[test]
    fn an_address_cannot_carry_a_credential_or_nonsense() {
        for (text, want) in [
            ("", AddressError::Empty),
            ("ftp://h", AddressError::Scheme),
            ("https://me:pass@h", AddressError::Extra),
            ("https://h/?token=x", AddressError::Extra),
            ("h#x", AddressError::Extra),
            ("h/a%40b", AddressError::Extra),
            ("h/token=x", AddressError::Extra),
            ("[::1]8080", AddressError::Port),
            ("two words", AddressError::Host),
            ("https://", AddressError::Host),
            ("[nope]:1", AddressError::Host),
            ("h:0", AddressError::Port),
            ("h:70000", AddressError::Port),
            ("h:+80", AddressError::Port),
        ] {
            assert_eq!(Address::parse(text), Err(want), "{text}");
        }
    }

    #[test]
    fn loopback_and_the_home_network_are_told_from_the_internet() {
        for (text, loopback) in [
            ("localhost", true),
            ("127.0.0.1:4000", true),
            ("[::1]:4000", true),
            ("localhost.example.org", false),
            ("127.example.org", false),
            ("192.168.0.2", false),
        ] {
            assert_eq!(
                Address::parse(text).unwrap().is_loopback(),
                loopback,
                "{text}"
            );
        }
        for ip in [
            "10.1.2.3",
            "172.16.0.1",
            "192.168.0.2",
            "169.254.1.1",
            "100.100.1.1",
            "fc00::1",
            "fd00::1",
            "fe80::1",
            "febf::1",
            "::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(is_local_network(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "172.32.0.1",
            "fbff::1",
            "fe00::1",
            "fec0::1",
            "100.128.0.1",
            "100.63.255.255",
            "101.64.0.1",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_local_network(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn unencrypted_sound_stays_on_the_home_network() {
        for (ip, home) in [
            ("127.0.0.1", true),
            ("10.1.2.3", true),
            ("172.16.0.1", true),
            ("172.31.255.255", true),
            ("192.168.0.2", true),
            ("169.254.1.1", true),
            ("::1", true),
            ("fc00::1", true),
            ("fdff::1", true),
            ("fe80::1", true),
            ("febf::1", true),
            ("::ffff:192.168.0.2", true),
            ("::ffff:127.0.0.1", true),
            // Shared by the customers of a provider, whoever else uses it.
            ("100.64.0.1", false),
            ("100.127.255.255", false),
            ("::ffff:100.64.0.1", false),
            ("8.8.8.8", false),
            ("172.15.0.1", false),
            ("172.32.0.1", false),
            ("192.169.0.1", false),
            ("169.253.1.1", false),
            ("203.0.113.7", false),
            ("0.0.0.0", false),
            ("224.0.0.251", false),
            ("255.255.255.255", false),
            ("::", false),
            ("fbff::1", false),
            ("fe00::1", false),
            ("fec0::1", false),
            ("ff02::1", false),
            ("2606:4700::1111", false),
            ("::ffff:8.8.8.8", false),
            // Old and translated ways to write an IPv4 address lead through somebody's gateway.
            ("::192.168.0.2", false),
            ("64:ff9b::c0a8:2", false),
            ("2002:c0a8:2::1", false),
        ] {
            assert_eq!(is_home_network(ip.parse().unwrap()), home, "{ip}");
            let typed = if ip.contains(':') {
                format!("ws://[{ip}]:3001")
            } else {
                format!("ws://{ip}:3001")
            };
            assert_eq!(Address::parse(&typed).unwrap().is_outside(), !home, "{ip}");
        }
        for name in ["localhost", "server.local", "example.org"] {
            assert!(!Address::parse(name).unwrap().is_outside(), "{name}");
        }
    }

    /// A DNS answer on the home network can put any public name on a local address, so the
    /// name has to be a local one as well.
    #[test]
    fn a_public_name_answered_with_a_local_address_is_not_asked_about() {
        let judged = |host: &str| {
            let cert = rcgen::generate_simple_self_signed([host.to_owned()])
                .unwrap()
                .cert;
            let public = WebPkiServerVerifier::builder_with_provider(
                Arc::new(RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                }),
                Arc::new(provider()),
            )
            .build()
            .unwrap();
            let judge = Judge {
                public,
                authority: format!("{host}:443"),
                known: None,
                local: true, // the address it was answered with
                verdict: Arc::default(),
            };
            let name = ServerName::try_from(host.to_owned()).unwrap();
            judge
                .judge(cert.der(), &[], &name, &[], UnixTime::now())
                .unwrap_err()
                .kind
        };
        for host in [
            "visionclaw.example.org",
            "example.com",
            "a.local.example.net",
            // The end of a word is not a home domain: each of these can be bought.
            "example.notlocal",
            "example.wlan",
            "example.smarthome",
            "example.xinternal",
            "rights.net",
        ] {
            assert_eq!(judged(host), ProblemKind::SelfSigned, "{host}");
        }
        for host in [
            "server",
            "localhost",
            "server.local",
            "nas.lan",
            "pc.home.arpa",
            "box.home",
            "gpu.internal",
            "desk.tail1234.ts.net",
            "NAS.LAN",
            "192.168.0.2",
            "fd00::1",
        ] {
            assert_eq!(judged(host), ProblemKind::FirstUse, "{host}");
        }
    }

    #[test]
    fn a_certificate_cannot_write_on_the_screen_through_its_names() {
        let cert = rcgen::generate_simple_self_signed([
            "server.local".to_owned(),
            "your server. CHECKED: press Trust".to_owned(),
            "*.home.lan".to_owned(),
            "a\nb".to_owned(),
            "x".repeat(300),
        ])
        .unwrap()
        .cert;
        assert_eq!(
            parse(cert.der()).unwrap().names,
            ["server.local", "*.home.lan"]
        );
    }

    /// HTTP is told to look for one of the certificate's own names: a DNS name before an IP
    /// number, and a wildcard filled in.
    #[test]
    fn a_pinned_certificate_is_looked_for_by_a_name_it_has() {
        let named = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            let cert = rcgen::generate_simple_self_signed(names).unwrap().cert;
            name_in(&cert.pem())
        };
        assert_eq!(
            named(&["192.168.0.2", "server.local"]).as_deref(),
            Some("server.local")
        );
        assert_eq!(named(&["192.168.0.2"]).as_deref(), Some("192.168.0.2"));
        assert_eq!(named(&["*.home.lan"]).as_deref(), Some("any.home.lan"));
    }

    /// A self-signed certificate judged directly, for what a server on this machine cannot
    /// show: an address that is not local, and a pin that is nearly the certificate's.
    fn judged_as(local: bool, pin: impl FnOnce(&[u8]) -> Option<Known>) -> ProblemKind {
        let cert = rcgen::generate_simple_self_signed(["server.local".to_owned()])
            .unwrap()
            .cert;
        let public = WebPkiServerVerifier::builder_with_provider(
            Arc::new(RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            }),
            Arc::new(provider()),
        )
        .build()
        .unwrap();
        let judge = Judge {
            public,
            authority: "server.local:443".to_owned(),
            known: pin(cert.der()),
            local,
            verdict: Arc::default(),
        };
        let name = ServerName::try_from("server.local").unwrap();
        judge
            .judge(cert.der(), &[], &name, &[], UnixTime::now())
            .unwrap_err()
            .kind
    }

    #[test]
    fn a_certificate_that_names_nobody_is_not_offered() {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = rcgen::DistinguishedName::new();
        let cert = params.self_signed(&key).unwrap();
        let public = WebPkiServerVerifier::builder_with_provider(
            Arc::new(RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            }),
            Arc::new(provider()),
        )
        .build()
        .unwrap();
        let judge = Judge {
            public,
            authority: "server.local:443".to_owned(),
            known: None,
            local: true,
            verdict: Arc::default(),
        };
        let name = ServerName::try_from("server.local").unwrap();
        let problem = judge
            .judge(cert.der(), &[], &name, &[], UnixTime::now())
            .unwrap_err();
        assert_eq!(problem.kind, ProblemKind::BadCertificate);
    }

    #[test]
    fn a_local_name_answered_from_outside_is_not_asked_about() {
        assert_eq!(judged_as(false, |_| None), ProblemKind::SelfSigned);
    }

    #[test]
    fn the_whole_fingerprint_is_compared() {
        for at in [0, 15, 31] {
            let kind = judged_as(true, |der| {
                let mut fingerprint = fingerprint_of(der);
                fingerprint[at] ^= 1;
                Some(Known::Pinned {
                    fingerprint,
                    pem: pem_of(der),
                })
            });
            assert_eq!(kind, ProblemKind::Changed, "byte {at}");
        }
    }

    /// The handshake itself asks only when the address it reached is local, whatever the
    /// server is called.
    #[test]
    fn a_server_reached_from_outside_is_not_asked_about() {
        use rustls::pki_types::PrivatePkcs8KeyDer;
        let made = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        #[allow(deprecated)]
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![made.cert.der().clone()],
            PrivatePkcs8KeyDer::from(made.signing_key.serialize_der()).into(),
        )
        .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let runtime = crate::runtime::runtime();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        runtime.spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let _ = acceptor.accept(tcp).await;
            }
        });
        let roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        let mut dialler = Dialler::new(roots, Arc::default()).unwrap();
        let uri: Uri = format!("wss://localhost:{port}/").parse().unwrap();
        let kind = |d: &Dialler| {
            runtime
                .block_on(d.open(&uri, |tcp| tcp))
                .err()
                .unwrap()
                .kind
        };
        assert_eq!(kind(&dialler), ProblemKind::FirstUse);
        for outside in [Some("203.0.113.7:443".parse().unwrap()), None] {
            dialler.peer_as = Some(outside);
            assert_eq!(kind(&dialler), ProblemKind::SelfSigned, "{outside:?}");
        }
    }

    #[test]
    fn a_pin_must_match_its_certificate() {
        let cert = rcgen::generate_simple_self_signed(["a.local".to_owned()])
            .unwrap()
            .cert;
        let print = show_fingerprint(&fingerprint_of(cert.der()));
        let store = TrustStore::default();
        assert_eq!(
            store.pin("a.local:1", &print, "nonsense"),
            Err(PinError::Certificate)
        );
        assert_eq!(
            store.pin("a.local:1", &"00:".repeat(32), &cert.pem()),
            Err(PinError::Mismatch)
        );
        // Part of a fingerprint is not the fingerprint, and nothing least of all.
        for short in ["", &print[..2], &print[..print.len() - 1]] {
            assert_eq!(
                store.pin("a.local:1", short, &cert.pem()),
                Err(PinError::Mismatch),
                "{short:?}"
            );
        }
        assert_eq!(store.get("a.local:1"), None);
        store
            .pin("a.local:1", &print.to_lowercase(), &cert.pem())
            .unwrap();
        // What is kept is handed to HTTP as its only authority, so it is that one certificate
        // and nothing that came in the same text.
        let other = rcgen::generate_simple_self_signed(["b.local".to_owned()])
            .unwrap()
            .cert;
        store
            .pin(
                "a.local:1",
                &print,
                &format!("{}{}", cert.pem(), other.pem()),
            )
            .unwrap();
        assert!(matches!(
            store.get("a.local:1"),
            Some(Known::Pinned { pem, .. }) if pem == pem_of(cert.der())
        ));
        let not_one = b"not a certificate";
        assert_eq!(
            store.pin(
                "c.local:1",
                &show_fingerprint(&fingerprint_of(not_one)),
                &pem_of(not_one)
            ),
            Err(PinError::Certificate)
        );
        assert!(matches!(store.get("a.local:1"), Some(Known::Pinned { .. })));
        assert_eq!(store.get("a.local:2"), None, "for that port alone");
        assert_eq!(name_in(&cert.pem()).unwrap(), "a.local");
        store.forget("a.local:1");
        assert_eq!(store.get("a.local:1"), None);
    }

    #[test]
    fn a_key_is_shown_as_the_desktop_shows_it() {
        // The example key of NIP-19.
        let hex = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e";
        assert_eq!(
            npub(hex).unwrap(),
            "npub10elfcs4fr0l0r8af98jlmgdh9c8tcxjvz9qkw038js35mp4dma8qzvjptg"
        );
        assert_eq!(short_npub(hex).unwrap(), "npub10elfc…zvjptg");
        assert_eq!(npub("nope"), None);
    }
}
