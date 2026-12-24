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
//! another site's.

use actix_web::HttpRequest;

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
        let mut pages = list(get("VISIONCLAW_PUBLIC_ORIGINS"));
        pages.extend(list(Some(
            get("CORS_ALLOWED_ORIGINS").unwrap_or_else(|| DEFAULT_PAGE.to_string()),
        )));
        let mut addresses = pages.clone();
        addresses.extend(list(Some(
            get("VISIONCLAW_INTERNAL_URL").unwrap_or_else(|| DEFAULT_INTERNAL_URL.to_string()),
        )));
        Self { addresses, pages }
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

    /// [`Self::signed_url`] for a signature that must be good for this server
    /// and no other, or `None` if the address it was reached at cannot say so.
    ///
    /// Every server answers to `localhost`, so a signature for that name is
    /// good only from the machine itself, and only at a port that is this
    /// server's: the one it listens on, or one it is configured with. Otherwise
    /// a server reached through a tunnel or a cable could pass on what was
    /// signed for it.
    pub fn signed_url_here(&self, req: &HttpRequest) -> Option<String> {
        let url = self.signed_url(req);
        if !is_loopback(&url) {
            return Some(url);
        }
        let origin = canonical(&url)?;
        let port = url::Url::parse(&url).ok()?.port_or_known_default();
        let ours =
            self.addresses.contains(&origin) || port == Some(req.app_config().local_addr().port());
        (ours && sent_from_here(req)).then_some(url)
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

    #[test]
    fn nothing_usable_configured_admits_nobodys_signature() {
        let none = OwnOrigins::new(|_| Some("nonsense".into()));
        let req = TestRequest::default()
            .insert_header(("Host", "evil.example"))
            .to_http_request();
        assert_eq!(none.signed_url(&req), "https://unconfigured.invalid/");
    }
}
