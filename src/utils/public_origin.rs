//! The addresses this server answers to.
//!
//! A signed request names the address it is for, and a browser names the page
//! that opened a socket. Both are compared with what the operator configured,
//! because the `Host` and `X-Forwarded-Host` a request arrives with are chosen
//! by whoever sent it.
//!
//! | setting | meaning |
//! |---|---|
//! | `VISIONCLAW_PUBLIC_ORIGINS` | addresses clients dial, comma separated, e.g. `https://kg.example,http://desk.lan:3001` |
//! | `CORS_ALLOWED_ORIGINS` | pages allowed to call this server; the web client is served from here, so its page is also its address |
//! | `VISIONCLAW_INTERNAL_URL` | the address other containers use (default `http://visionclaw_container:4000`) |
//!
//! A loopback address is also ours: it names this machine, so it cannot be
//! another site's. A headset's sign-in to a room is held to more
//! ([`OwnOrigins::signed_url_here`]).

use actix_web::HttpRequest;
use visionclaw_xr_presence::SignInError;

const DEFAULT_PAGE: &str = "http://localhost:3000";
const DEFAULT_INTERNAL_URL: &str = "http://visionclaw_container:4000";

/// `scheme://host[:port]`, lower case, without the scheme's default port.
pub(crate) fn canonical(origin: &str) -> Option<String> {
    let url = url::Url::parse(origin.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() {
        return None;
    }
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

fn is_loopback(origin: &str) -> bool {
    match url::Url::parse(origin).ok().as_ref().and_then(|u| u.host()) {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// The configured addresses, read from the environment on each use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnOrigins {
    /// Addresses clients dial, public first.
    addresses: Vec<String>,
    /// Those of them named in `VISIONCLAW_PUBLIC_ORIGINS`.
    listed: Vec<String>,
    /// Pages that may open a socket.
    pages: Vec<String>,
}

impl OwnOrigins {
    pub fn from_env() -> Self {
        Self::new(|name| std::env::var(name).ok())
    }

    pub(crate) fn new(get: impl Fn(&str) -> Option<String>) -> Self {
        let list = |value: Option<String>| -> Vec<String> {
            value
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .filter_map(|v| {
                    let origin = canonical(v);
                    if origin.is_none() {
                        log::warn!("ignoring {v:?}: not an http(s) origin");
                    }
                    origin
                })
                .collect()
        };
        let listed = list(get("VISIONCLAW_PUBLIC_ORIGINS"));
        let mut pages = listed.clone();
        pages.extend(list(Some(
            get("CORS_ALLOWED_ORIGINS").unwrap_or_else(|| DEFAULT_PAGE.to_string()),
        )));
        let mut addresses = pages.clone();
        addresses.extend(list(Some(
            get("VISIONCLAW_INTERNAL_URL").unwrap_or_else(|| DEFAULT_INTERNAL_URL.to_string()),
        )));
        Self {
            addresses,
            listed,
            pages,
        }
    }

    /// Which of our addresses `req` was sent to. The request's own headers only
    /// choose among them; for any other host this is `None`.
    fn dialled(&self, req: &HttpRequest) -> Option<String> {
        let header = |name: &str| {
            req.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .filter(|v| !v.is_empty())
        };
        let conn = req.connection_info();
        let host = header("X-Forwarded-Host").unwrap_or_else(|| conn.host());
        let candidates = ["https", "http"].map(|s| canonical(&format!("{s}://{host}")));
        if let Some(ours) = self
            .addresses
            .iter()
            .find(|a| candidates.iter().flatten().any(|c| c == *a))
        {
            return Some(ours.clone());
        }
        candidates[1].clone().filter(|c| is_loopback(c))
    }

    /// The absolute URL a signature on `req` must name.
    ///
    /// When the request names a host that is not ours, the first configured
    /// address stands in: a signature made for us still matches, and one made
    /// for the named host does not.
    pub fn signed_url(&self, req: &HttpRequest) -> String {
        let origin = self
            .dialled(req)
            .or_else(|| self.addresses.first().cloned())
            // Nothing usable is configured: a name nobody can sign for.
            .unwrap_or_else(|| "https://unconfigured.invalid".to_string());
        format!("{origin}{}", signed_path(req))
    }

    /// [`Self::signed_url`] for a sign-in that must be good for this server
    /// and no other, or why the address it was reached at cannot say so.
    ///
    /// Once `VISIONCLAW_PUBLIC_ORIGINS` names this server's addresses, only
    /// they count. A page that may call the server can be served from anywhere,
    /// and whoever serves it could pass a headset's sign-in on to here; so can
    /// whoever answers to the name containers use. With none listed, those
    /// stand, as they do for every other signed request.
    ///
    /// Every server answers to `localhost`, so a signature for that name is
    /// good only from the machine itself, and only at a port that is this
    /// server's: the one it listens on, or one it is configured with. Otherwise
    /// a server reached through a tunnel or a cable could pass on what was
    /// signed for it.
    pub fn signed_url_here(&self, req: &HttpRequest) -> Result<String, SignInError> {
        let mut server = self.clone();
        if !server.listed.is_empty() {
            server.addresses.clone_from(&server.listed);
        }
        let url = server.signed_url(req);
        if !is_loopback(&url) {
            return Ok(url);
        }
        let here = sent_from_here(req);
        // The dialled host is no name of ours, and a loopback address stands in
        // for it: what is missing is the listing, not the right machine.
        if !here && server.dialled(req).is_none() {
            // For the operator. The sender chose the host, so it is cut short and escaped.
            let host: String = req.connection_info().host().chars().take(200).collect();
            log::warn!(
                "a headset reached this server as {host:?}, which is none of its addresses; \
                 add the address headsets dial to VISIONCLAW_PUBLIC_ORIGINS"
            );
            return Err(SignInError::OtherAddress);
        }
        if !here {
            return Err(SignInError::NotThisMachine);
        }
        let origin = canonical(&url).ok_or(SignInError::OtherAddress)?;
        let port = url::Url::parse(&url)
            .ok()
            .and_then(|u| u.port_or_known_default());
        if self.addresses.contains(&origin) || port == Some(req.app_config().local_addr().port()) {
            Ok(url)
        } else {
            Err(SignInError::OtherLocalPort)
        }
    }

    /// May the page `origin` open a socket here? Compared exactly: scheme, host
    /// and port. The server's own address is allowed as well.
    pub fn allows_page(&self, origin: &str, req: &HttpRequest) -> bool {
        // An Origin header is already in canonical form; anything that is not
        // (a path, a user name, `null`) is no page of ours.
        let Some(page) = canonical(origin).filter(|p| p.eq_ignore_ascii_case(origin)) else {
            return false;
        };
        self.pages.contains(&page)
            || (is_loopback(&page) && self.dialled(req).as_deref() == Some(&page))
    }
}

/// Whether `req` began on this machine: its sender, and every address a proxy
/// says it was called from, is loopback. One that cannot be read is not.
fn sent_from_here(req: &HttpRequest) -> bool {
    let here = |ip: std::net::IpAddr| ip.to_canonical().is_loopback();
    req.peer_addr().is_some_and(|peer| here(peer.ip()))
        && ["X-Real-IP", "X-Forwarded-For"]
            .iter()
            .flat_map(|name| req.headers().get_all(*name))
            .all(|hops| {
                hops.to_str()
                    .is_ok_and(|hops| hops.split(',').all(|h| h.trim().parse().is_ok_and(here)))
            })
}

/// The path and query a signature on `req` must name.
///
/// nginx publishes `/api/solid/*` as `/solid/*` and `/pods/*`, and names the
/// path the client used in `X-Forwarded-URI`. It is believed only when it is the
/// public form of the path that was in fact requested.
fn signed_path(req: &HttpRequest) -> String {
    let requested = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");
    let public = req
        .headers()
        .get("X-Forwarded-URI")
        .and_then(|v| v.to_str().ok())
        .filter(|public| {
            let (solid, pods) = (format!("/api{public}"), format!("/api/solid{public}"));
            (public.starts_with("/solid/") && requested == solid)
                || (public.starts_with("/pods/") && requested == pods)
        });
    public.unwrap_or(requested).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::test::TestRequest;
    use visionclaw_xr_presence::SignInError;

    fn ours() -> OwnOrigins {
        OwnOrigins::new(|name| match name {
            "VISIONCLAW_PUBLIC_ORIGINS" => Some("https://kg.example, http://desk.lan:3001".into()),
            "CORS_ALLOWED_ORIGINS" => Some("https://pages.example".into()),
            _ => None,
        })
    }

    fn url(headers: &[(&'static str, &str)], uri: &str) -> String {
        let mut req = TestRequest::with_uri(uri);
        for (k, v) in headers {
            req = req.insert_header((*k, *v));
        }
        ours().signed_url(&req.to_http_request())
    }

    #[test]
    fn the_address_is_one_of_ours_whatever_host_the_request_names() {
        for (host, want) in [
            ("kg.example", "https://kg.example/wss?x=1"),
            ("KG.example:443", "https://kg.example/wss?x=1"),
            ("desk.lan:3001", "http://desk.lan:3001/wss?x=1"),
            (
                "visionclaw_container:4000",
                "http://visionclaw_container:4000/wss?x=1",
            ),
            ("127.0.0.1:4000", "http://127.0.0.1:4000/wss?x=1"),
            ("[::1]:4000", "http://[::1]:4000/wss?x=1"),
            // Not ours: the first configured address stands in.
            ("evil.example", "https://kg.example/wss?x=1"),
            ("desk.lan", "https://kg.example/wss?x=1"),
            ("localhost.evil.example", "https://kg.example/wss?x=1"),
        ] {
            assert_eq!(url(&[("Host", host)], "/wss?x=1"), want, "{host}");
            let forwarded = [("Host", "internal:1"), ("X-Forwarded-Host", host)];
            assert_eq!(url(&forwarded, "/wss?x=1"), want, "forwarded {host}");
        }
    }

    #[test]
    fn a_forwarded_path_must_be_the_public_form_of_the_requested_one() {
        let at = |uri: &str, public: &str| {
            url(&[("Host", "kg.example"), ("X-Forwarded-URI", public)], uri)
        };
        assert_eq!(
            at("/api/solid/pods/a", "/pods/a"),
            "https://kg.example/pods/a"
        );
        assert_eq!(
            at("/api/solid/x?q=1", "/solid/x?q=1"),
            "https://kg.example/solid/x?q=1"
        );
        for other in ["/solid/pods/b", "/a", "/api/graph/data"] {
            assert_eq!(
                at("/api/solid/pods/a", other),
                "https://kg.example/api/solid/pods/a"
            );
        }
        assert_eq!(
            at("/api/pods/a", "/pods/a"),
            "https://kg.example/api/pods/a"
        );
    }

    #[test]
    fn a_page_matches_by_scheme_host_and_port() {
        let allows = |origin: &str, host: &str| {
            let req = TestRequest::default()
                .insert_header(("Host", host))
                .to_http_request();
            ours().allows_page(origin, &req)
        };
        assert!(allows("https://kg.example", "kg.example"));
        assert!(allows("https://pages.example", "kg.example"));
        assert!(allows("http://127.0.0.1:4000", "127.0.0.1:4000"));
        for (origin, host) in [
            ("http://kg.example", "kg.example"),
            ("https://kg.example:8443", "kg.example"),
            ("https://evil.example", "evil.example"),
            ("http://[2001:db8::1]", "[2001:db8::2]"),
            ("http://127.0.0.1:9999", "127.0.0.1:4000"),
            ("https://kg.example/path", "kg.example"),
            ("null", "kg.example"),
            ("", "kg.example"),
        ] {
            assert!(!allows(origin, host), "{origin} at {host}");
        }
    }

    /// What a headset's sign-in is checked against, or why nothing would do.
    fn here(
        set: &[(&str, &str)],
        peer: &str,
        headers: &[(&'static str, &str)],
    ) -> Result<String, SignInError> {
        let origins = OwnOrigins::new(|name| {
            set.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.to_string())
        });
        let mut req = TestRequest::with_uri("/ws/presence").peer_addr(peer.parse().unwrap());
        for (k, v) in headers {
            req = req.insert_header((*k, *v));
        }
        origins.signed_url_here(&req.to_http_request())
    }

    const LAN_PEER: &str = "192.0.2.44:5000";
    const SELF_PEER: &str = "127.0.0.1:5000";

    #[test]
    fn a_lan_address_that_is_not_listed_is_called_that_and_not_localhost() {
        // A default install: CORS names development pages, the public origins nothing.
        let dev = [(
            "CORS_ALLOWED_ORIGINS",
            "http://localhost:3000,http://localhost:3001",
        )];
        for set in [&dev[..], &[]] {
            let lan = [
                ("Host", "192.0.2.10"),
                ("X-Forwarded-Host", "192.0.2.10:3001"),
            ];
            assert_eq!(here(set, LAN_PEER, &lan), Err(SignInError::OtherAddress));
        }
    }

    #[test]
    fn each_refusal_of_localhost_says_which_it_is() {
        let at = |host: &'static str| [("Host", host)];
        assert_eq!(
            here(&[], LAN_PEER, &at("localhost:3001")),
            Err(SignInError::NotThisMachine)
        );
        assert_eq!(
            here(&[], SELF_PEER, &at("localhost:3001")),
            Err(SignInError::OtherLocalPort)
        );
        let listed = [("VISIONCLAW_PUBLIC_ORIGINS", "http://localhost:3001")];
        assert_eq!(
            here(&listed, SELF_PEER, &at("localhost:3001")).unwrap(),
            "http://localhost:3001/ws/presence"
        );
    }

    #[test]
    fn listed_addresses_are_the_only_ones_a_headset_may_name() {
        let set = [
            ("VISIONCLAW_PUBLIC_ORIGINS", "https://kg.example"),
            ("CORS_ALLOWED_ORIGINS", "https://pages.example"),
        ];
        for host in ["pages.example", "visionclaw_container:4000", "kg.example"] {
            assert_eq!(
                here(&set, LAN_PEER, &[("Host", host)]).unwrap(),
                "https://kg.example/ws/presence",
                "{host}"
            );
        }
        // With none listed the pages stand, as `env.production.template` has a LAN server set up.
        let lan = [("CORS_ALLOWED_ORIGINS", "http://desk.lan:3001")];
        assert_eq!(
            here(&lan, LAN_PEER, &[("Host", "desk.lan:3001")]).unwrap(),
            "http://desk.lan:3001/ws/presence"
        );
    }

    #[test]
    fn nothing_usable_configured_admits_nobodys_signature() {
        let none = OwnOrigins::new(|_| Some("nonsense".into()));
        let req = TestRequest::default()
            .insert_header(("Host", "evil.example"))
            .to_http_request();
        assert_eq!(none.signed_url(&req), "https://unconfigured.invalid/");
    }
}
