//! Solid Pod Handler — embedded solid-pod-rs backend
//!
//! Serves Solid Protocol resources directly via `solid_pod_rs::storage::fs::FsBackend`
//! instead of HTTP-proxying to an external JavaScript Solid Server (JSS).
//!
//! Routes:
//!   /solid/health           — storage readiness check
//!   /solid/.notifications   — WebSocket upgrade (solid-0.1 protocol)
//!   /solid/pods             — pod creation
//!   /solid/pods/check       — check pod existence
//!   /solid/pods/init        — pod auto-provisioning (Bearer auth)
//!   /solid/pods/init-nip98  — pod auto-provisioning (NIP-98 auth)
//!   /solid/{tail:.*}        — LDP CRUD (GET, PUT, POST, DELETE, PATCH, HEAD)
//!   /.well-known/did.json   — DID document (did:web)
//!   /did/{tail:.*}          — DID resolution (did:nostr)
//!
//! Features:
//! - NIP-98 authentication (BIP-340 Schnorr) via solid_pod_rs::auth::nip98
//! - WAC ACL enforcement via solid_pod_rs::wac::evaluate_access
//! - Pod auto-provisioning, always inside `/<npub>/`
//! - WebSocket notifications (solid-0.1 protocol)
//! - DID resolution via solid_pod_rs::interop::did_nostr
//! - Content negotiation (JSON-LD, Turtle)

#[cfg(feature = "solid-pod-embed")]
use actix_web::http::Method;
use actix_web::{web, HttpRequest, HttpResponse};
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
#[cfg(feature = "solid-pod-embed")]
use std::sync::Arc;

// ADR-2067: `NostrUser`/`NostrService` are only reached by the
// `solid-pod-embed` handlers below (`handle_solid_proxy`, `create_pod`,
// `check_pod_exists`, `init_pod`, `get_user_from_request`) — the feature-off
// `configure_routes` registers nothing, so these are otherwise unused there.
#[cfg(feature = "solid-pod-embed")]
use crate::models::protected_settings::NostrUser;
#[cfg(feature = "solid-pod-embed")]
use crate::services::nostr_service::NostrService;
use crate::utils::nip98::validate_nip98_token;
use nostr_sdk::Keys;
#[cfg(feature = "solid-pod-embed")]
use nostr_sdk::{PublicKey, ToBech32};

#[cfg(feature = "solid-pod-embed")]
use crate::services::ontology_generation::PublishedStorage as FsBackend;
#[cfg(feature = "solid-pod-embed")]
use bytes::Bytes;
#[cfg(feature = "solid-pod-embed")]
use solid_pod_rs::error::PodError;
#[cfg(feature = "solid-pod-embed")]
use solid_pod_rs::ldp::{
    self, apply_n3_patch, apply_patch_to_absent, apply_sparql_patch, cache_control_for,
    evaluate_preconditions, is_container, link_headers, negotiate_format, not_found_headers,
    patch_dialect_from_mime, render_container_jsonld, render_container_turtle, resolve_slug,
    vary_header, ConditionalOutcome, PatchDialect, PreferHeader, ACCEPT_PATCH, ACCEPT_POST,
};
#[cfg(feature = "solid-pod-embed")]
use solid_pod_rs::wac::{effective_acl_target, evaluate_access, method_to_mode, AccessMode};
#[cfg(feature = "solid-pod-embed")]
use solid_pod_rs::Storage;

/// Response from pod creation
#[derive(Debug, Serialize, Deserialize)]
pub struct PodCreationResponse {
    pub pod_url: String,
    pub webid: String,
    pub created: bool,
    pub structure: PodStructure,
}

/// Pod directory structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PodStructure {
    /// User's WebID profile card
    pub profile: String,
    /// Ontology contributions directory
    pub ontology_contributions: String,
    /// Ontology proposals directory
    pub ontology_proposals: String,
    /// Ontology annotations directory
    pub ontology_annotations: String,
    /// User preferences
    pub preferences: String,
    /// Notifications inbox
    pub inbox: String,
}

/// Error response structure
#[derive(Debug, Serialize)]
pub struct SolidProxyError {
    pub error: String,
    pub details: Option<String>,
}

/// Who signed a request.
#[derive(Debug, Clone)]
pub struct UserIdentity {
    /// User's Nostr public key (hex)
    pub pubkey: String,
}

/// What the gate in front of `/api` found out about a signed request.
enum GateSigner {
    /// The account whose own key signed it.
    Account(String),
    /// It was signed by a browser session key, which may not act on a pod.
    SessionKey,
    /// The gate did not look: the route needs no role here.
    Unknown,
}

/// Who the gate says signed `req`. It leaves its finding in the request's
/// extensions, which nothing a caller sends can reach.
fn signer_known_to_the_gate(req: &HttpRequest) -> GateSigner {
    use crate::middleware::auth::{get_authenticated_user, via_session_key};
    match get_authenticated_user(req) {
        _ if via_session_key(req) => {
            warn!("Pods refuse a session-key signature (they need the account's own signer)");
            GateSigner::SessionKey
        }
        // The development bypass admits a caller without reading the signature.
        Some(user) if user.pubkey != crate::utils::auth::DEV_MODE_PUBKEY => {
            GateSigner::Account(user.pubkey)
        }
        _ => GateSigner::Unknown,
    }
}

/// Where the pods are kept: `SOLID_DATA_ROOT`.
pub fn data_root() -> PathBuf {
    std::env::var_os("SOLID_DATA_ROOT").map_or_else(|| "/data/solid".into(), PathBuf::from)
}

/// Shared state for the embedded Solid pod backend
pub struct SolidPodState {
    /// Filesystem-backed Solid storage
    #[cfg(feature = "solid-pod-embed")]
    pub storage: Arc<FsBackend>,
    /// Pod data root directory
    pub data_root: PathBuf,
    /// Server-side signing key for anonymous requests
    pub server_keys: Option<Keys>,
    /// Whether anonymous requests are allowed
    pub allow_anonymous: bool,
}

impl SolidPodState {
    /// Create a new SolidPodState. Must be called from an async context
    /// because FsBackend::new is async.
    #[cfg(feature = "solid-pod-embed")]
    pub async fn new_async() -> Self {
        let data_root = data_root();

        let server_keys = std::env::var("SOLID_PROXY_SECRET_KEY")
            .ok()
            .and_then(|hex| nostr_sdk::SecretKey::from_hex(&hex).ok().map(Keys::new));

        let allow_anonymous = std::env::var("SOLID_ALLOW_ANONYMOUS")
            .map(|v| v == "true" || v == "1")
            .unwrap_or(false);

        let storage = match FsBackend::new(&data_root).await {
            Ok(fs) => Arc::new(fs),
            Err(e) => {
                error!(
                    "Failed to create FsBackend at {}: {}. Falling back to temp dir.",
                    data_root.display(),
                    e
                );
                let fallback = std::env::temp_dir().join("solid-pod-fallback");
                Arc::new(
                    FsBackend::new(&fallback)
                        .await
                        .expect("fallback FsBackend creation must succeed"),
                )
            }
        };

        if server_keys.is_some() {
            info!("Solid pod backend initialized with server-side signing key (for anonymous fallback)");
        } else {
            info!("Solid pod backend initialized without server-side signing");
        }

        if allow_anonymous {
            info!("Anonymous Solid requests enabled (will use server identity)");
        } else {
            info!("Anonymous Solid requests disabled (user auth required)");
        }

        info!("Solid storage root: {}", data_root.display());

        Self {
            storage,
            data_root,
            server_keys,
            allow_anonymous,
        }
    }

    // ADR-2067: the synchronous `SolidPodState::new()` stub constructor for
    // feature-off builds used to live here. Its only caller was the
    // feature-off `configure_routes`, which no longer constructs a
    // `SolidPodState` at all (it registers no routes and no app_data).
    // Removed as dead code.

    /// The user whose signature the request carries in `Authorization`.
    ///
    /// A signature is used once. Where the gate has already used it, who signed
    /// is what the gate found ([`signer_known_to_the_gate`]); otherwise it is
    /// verified here: signature, time, address and method.
    pub fn extract_user_identity(&self, req: &HttpRequest) -> Option<UserIdentity> {
        let auth_header = req.headers().get("Authorization")?;
        let auth_str = auth_header.to_str().ok()?;

        if !auth_str.starts_with("Nostr ") {
            debug!("Authorization header is not NIP-98 format");
            return None;
        }

        match signer_known_to_the_gate(req) {
            GateSigner::Account(pubkey) => return Some(UserIdentity { pubkey }),
            GateSigner::SessionKey => return None,
            GateSigner::Unknown => {}
        }

        let token = &auth_str[6..]; // Skip "Nostr "

        let expected_url = crate::utils::auth::nip98_request_url(req);
        let expected_method = req.method().as_str();

        match validate_nip98_token(token, &expected_url, expected_method, None) {
            // ADR-2205: a pod acts for the account's own signer, so a session
            // key fails closed here; the browser signs these requests for real.
            Ok(validation) if validation.session_principal.is_some() => {
                warn!("Solid proxy refuses a session-key NIP-98 token (needs the account's own signer)");
                None
            }
            Ok(validation) => {
                debug!(
                    "Verified NIP-98 user identity: pubkey={}...",
                    &validation.pubkey[..16.min(validation.pubkey.len())]
                );
                Some(UserIdentity {
                    pubkey: validation.pubkey,
                })
            }
            Err(e) => {
                warn!("NIP-98 token validation failed: {}", e);
                None
            }
        }
    }

    /// Authenticate a request and return the agent WebID (did:nostr:<pubkey>)
    /// or None for anonymous. Returns Err for auth-required-but-missing.
    fn authenticate_request(&self, req: &HttpRequest) -> Result<Option<String>, HttpResponse> {
        if let Some(identity) = self.extract_user_identity(req) {
            Ok(Some(format!("did:nostr:{}", identity.pubkey)))
        } else if self.allow_anonymous {
            Ok(None)
        } else {
            Err(HttpResponse::Unauthorized().json(SolidProxyError {
                error: "Authentication required".to_string(),
                details: Some("NIP-98 Authorization header required for Solid access".to_string()),
            }))
        }
    }

    /// Resolve the storage path for a given request path within a pod.
    /// Converts /solid/<npub>/rest/of/path to /<npub>/rest/of/path for storage.
    fn storage_path(target_path: &str) -> String {
        let normalized = if target_path.starts_with('/') {
            target_path.to_string()
        } else {
            format!("/{}", target_path)
        };
        normalized
    }

    /// Build pod base URL from request info
    fn pod_base_url(req: &HttpRequest) -> String {
        let conn_info = req.connection_info();
        let scheme = req
            .headers()
            .get("X-Forwarded-Proto")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_else(|| conn_info.scheme());
        let host = req
            .headers()
            .get("X-Forwarded-Host")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_else(|| conn_info.host());
        format!("{}://{}/solid", scheme, host)
    }

    /// Build a PodStructure for a given npub
    fn pod_structure(pod_base_url: &str, npub: &str) -> PodStructure {
        let pod = format!("{}/{}", pod_base_url, npub);
        PodStructure {
            profile: format!("{}/profile/card#me", pod),
            ontology_contributions: format!("{}/ontology/contributions/", pod),
            ontology_proposals: format!("{}/ontology/proposals/", pod),
            ontology_annotations: format!("{}/ontology/annotations/", pod),
            preferences: format!("{}/preferences/", pod),
            inbox: format!("{}/inbox/", pod),
        }
    }
}

// ============================================================================
// LDP CRUD Handler
// ============================================================================

/// Main handler for all /solid/* LDP routes.
///
/// Authentication flow:
/// 1. If user has NIP-98 Authorization header -> extract identity, enforce WAC
/// 2. If no user auth AND anonymous allowed -> proceed with public ACL check
/// 3. If no user auth AND anonymous NOT allowed -> Return 401
#[cfg(feature = "solid-pod-embed")]
pub async fn handle_solid_proxy(
    req: HttpRequest,
    body: web::Bytes,
    path: web::Path<String>,
    state: web::Data<SolidPodState>,
    _nostr_service: web::Data<NostrService>,
) -> HttpResponse {
    let target_path = path.into_inner();
    let method = req.method().clone();
    let storage_path = SolidPodState::storage_path(&target_path);

    debug!("Solid LDP: {} /solid/{}", method, target_path);

    // Authenticate
    let agent = match state.authenticate_request(&req) {
        Ok(agent) => agent,
        Err(resp) => return resp,
    };

    if let Some(ref a) = agent {
        debug!("Authenticated agent: {}...", &a[..20.min(a.len())]);
    }

    // Determine the required WAC access mode
    let access_mode = method_to_mode(method.as_str());

    // A POST adds to a folder, so its target is one, even if it is not there yet.
    let storage_path = if method == Method::POST && !storage_path.ends_with('/') {
        format!("{storage_path}/")
    } else {
        storage_path
    };
    let allowed =
        pod_rules_allow(&state.storage, agent.as_deref(), &storage_path, access_mode).await;

    if !allowed {
        if agent.is_none() {
            return HttpResponse::Unauthorized().json(SolidProxyError {
                error: "Authentication required".to_string(),
                details: Some("Resource requires authentication".to_string()),
            });
        }
        return HttpResponse::Forbidden().json(SolidProxyError {
            error: "Access denied".to_string(),
            details: Some(format!(
                "WAC denies {:?} access to {}",
                access_mode, storage_path
            )),
        });
    }

    // Dispatch by HTTP method
    match method.as_str() {
        "GET" => handle_get(&state.storage, &req, &storage_path).await,
        "HEAD" => handle_head(&state.storage, &storage_path).await,
        "PUT" => handle_put(&state.storage, &req, &storage_path, body).await,
        "POST" => handle_post(&state.storage, &req, &storage_path, agent.as_deref(), body).await,
        "DELETE" => handle_delete(&state.storage, &storage_path).await,
        "PATCH" => handle_patch(&state.storage, &req, &storage_path, body).await,
        _ => HttpResponse::MethodNotAllowed().json(SolidProxyError {
            error: "Method not allowed".to_string(),
            details: Some(format!("Unsupported method: {}", method)),
        }),
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `handle_solid_proxy` used to live here. Now that `configure_routes` registers
// no `/solid` routes at all when the feature is off (see the bottom of this
// file), nothing can ever dispatch to it, so it has been removed.

// ============================================================================
// LDP Method Implementations
// ============================================================================

#[cfg(feature = "solid-pod-embed")]
async fn handle_get(storage: &Arc<FsBackend>, req: &HttpRequest, path: &str) -> HttpResponse {
    // Check if this is a container listing
    if is_container(path) {
        return handle_get_container(storage, req, path).await;
    }

    match storage.get(path).await {
        Ok((body, meta)) => {
            // Evaluate preconditions (If-Match, If-None-Match)
            let if_match = req.headers().get("if-match").and_then(|v| v.to_str().ok());
            let if_none_match = req
                .headers()
                .get("if-none-match")
                .and_then(|v| v.to_str().ok());

            match evaluate_preconditions("GET", Some(&meta.etag), if_match, if_none_match) {
                ConditionalOutcome::Proceed => {}
                ConditionalOutcome::NotModified => {
                    return HttpResponse::NotModified()
                        .insert_header(("ETag", format!("\"{}\"", meta.etag)))
                        .finish();
                }
                ConditionalOutcome::PreconditionFailed => {
                    return HttpResponse::PreconditionFailed().finish();
                }
            }

            let mut resp = HttpResponse::Ok();
            resp.insert_header(("Content-Type", meta.content_type.as_str()));
            resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
            resp.insert_header((
                "Last-Modified",
                meta.modified
                    .format("%a, %d %b %Y %H:%M:%S GMT")
                    .to_string(),
            ));

            // LDP Link headers
            for link in link_headers(path) {
                resp.insert_header(("Link", link));
            }

            // WAC-Allow (simplified: advertise full modes for now)
            resp.insert_header((
                "WAC-Allow",
                "user=\"read write append control\",public=\"read\"",
            ));
            resp.insert_header(("Accept-Patch", ACCEPT_PATCH));
            resp.insert_header(("Accept-Post", ACCEPT_POST));

            if let Some(cc) = cache_control_for(&meta.content_type) {
                resp.insert_header(("Cache-Control", cc));
            }
            resp.insert_header(("Vary", vary_header(true)));

            resp.body(body)
        }
        Err(PodError::NotFound(_)) => {
            let mut resp = HttpResponse::NotFound();
            for (k, v) in not_found_headers(path, true) {
                resp.insert_header((k, v));
            }
            resp.json(SolidProxyError {
                error: "Not found".to_string(),
                details: Some(format!("Resource not found: {}", path)),
            })
        }
        Err(e) => {
            error!("Storage GET error for {}: {}", path, e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Storage error".to_string(),
                details: Some(e.to_string()),
            })
        }
    }
}

#[cfg(feature = "solid-pod-embed")]
async fn handle_get_container(
    storage: &Arc<FsBackend>,
    req: &HttpRequest,
    path: &str,
) -> HttpResponse {
    // List container children
    match storage.list(path).await {
        Ok(members) => {
            let accept = req.headers().get("accept").and_then(|v| v.to_str().ok());
            let format = negotiate_format(accept);
            let prefer = req
                .headers()
                .get("prefer")
                .and_then(|v| v.to_str().ok())
                .map(PreferHeader::parse)
                .unwrap_or_default();

            let (content_type, body_str) = match format {
                ldp::RdfFormat::Turtle => {
                    let turtle = render_container_turtle(path, &members, prefer);
                    ("text/turtle", turtle)
                }
                _ => {
                    let json = render_container_jsonld(path, &members, prefer);
                    (
                        "application/ld+json",
                        serde_json::to_string_pretty(&json).unwrap_or_default(),
                    )
                }
            };

            let mut resp = HttpResponse::Ok();
            resp.insert_header(("Content-Type", content_type));
            for link in link_headers(path) {
                resp.insert_header(("Link", link));
            }
            resp.insert_header((
                "WAC-Allow",
                "user=\"read write append control\",public=\"read\"",
            ));
            resp.insert_header(("Accept-Post", ACCEPT_POST));
            resp.insert_header(("Vary", vary_header(true)));

            resp.body(body_str)
        }
        Err(PodError::NotFound(_)) => HttpResponse::NotFound().json(SolidProxyError {
            error: "Container not found".to_string(),
            details: Some(format!("Container not found: {}", path)),
        }),
        Err(e) => {
            error!("Storage LIST error for {}: {}", path, e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Storage error".to_string(),
                details: Some(e.to_string()),
            })
        }
    }
}

#[cfg(feature = "solid-pod-embed")]
async fn handle_head(storage: &Arc<FsBackend>, path: &str) -> HttpResponse {
    match storage.head(path).await {
        Ok(meta) => {
            let mut resp = HttpResponse::Ok();
            resp.insert_header(("Content-Type", meta.content_type.as_str()));
            resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
            resp.insert_header((
                "Last-Modified",
                meta.modified
                    .format("%a, %d %b %Y %H:%M:%S GMT")
                    .to_string(),
            ));
            resp.insert_header(("Content-Length", meta.size.to_string()));
            for link in link_headers(path) {
                resp.insert_header(("Link", link));
            }
            resp.insert_header(("Accept-Patch", ACCEPT_PATCH));
            resp.insert_header(("Vary", vary_header(true)));
            resp.finish()
        }
        Err(PodError::NotFound(_)) => HttpResponse::NotFound().finish(),
        Err(e) => {
            error!("Storage HEAD error for {}: {}", path, e);
            HttpResponse::InternalServerError().finish()
        }
    }
}

#[cfg(feature = "solid-pod-embed")]
async fn handle_put(
    storage: &Arc<FsBackend>,
    req: &HttpRequest,
    path: &str,
    body: web::Bytes,
) -> HttpResponse {
    let content_type = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream");

    // Check if this is a container creation (Link: <ldp:BasicContainer>)
    let is_container_create = req
        .headers()
        .get("link")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.contains("ldp#Container") || v.contains("ldp#BasicContainer"))
        .unwrap_or(false);

    if is_container_create {
        match storage.create_container(path).await {
            Ok(meta) => {
                let mut resp = HttpResponse::Created();
                resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
                for link in link_headers(path) {
                    resp.insert_header(("Link", link));
                }
                resp.finish()
            }
            Err(PodError::AlreadyExists(_)) => HttpResponse::Conflict().json(SolidProxyError {
                error: "Container already exists".to_string(),
                details: None,
            }),
            Err(e @ PodError::Forbidden) => put_failed(path, &e),
            Err(e) => {
                error!("Storage create_container error for {}: {}", path, e);
                HttpResponse::InternalServerError().json(SolidProxyError {
                    error: "Storage error".to_string(),
                    details: Some(e.to_string()),
                })
            }
        }
    } else {
        if let Some(refused) = refuse_over_folder(storage, path).await {
            return refused;
        }
        // Check preconditions
        let existing_etag = match storage.head(path).await {
            Ok(meta) => Some(meta.etag),
            Err(PodError::NotFound(_)) => None,
            // It is there and closed to the server: `If-None-Match: *` must not take it for
            // absent.
            Err(PodError::Io(e)) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                error!("Storage HEAD for PUT error on {}: {}", path, e);
                return conflict("The stored document cannot be opened");
            }
            Err(e) => return put_failed(path, &e),
        };
        let if_match = req.headers().get("if-match").and_then(|v| v.to_str().ok());
        let if_none_match = req
            .headers()
            .get("if-none-match")
            .and_then(|v| v.to_str().ok());

        match evaluate_preconditions("PUT", existing_etag.as_deref(), if_match, if_none_match) {
            ConditionalOutcome::Proceed => {}
            ConditionalOutcome::NotModified => {
                return HttpResponse::NotModified().finish();
            }
            ConditionalOutcome::PreconditionFailed => {
                return HttpResponse::PreconditionFailed().finish();
            }
        }

        if let Some(refused) = refuse_no_rules(path, &body) {
            return refused;
        }
        match storage
            .put(path, Bytes::from(body.to_vec()), content_type)
            .await
        {
            Ok(meta) => {
                let mut resp = HttpResponse::Created();
                resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
                resp.insert_header(("Content-Type", meta.content_type.as_str()));
                for link in link_headers(path) {
                    resp.insert_header(("Link", link));
                }
                resp.finish()
            }
            Err(e) => put_failed(path, &e),
        }
    }
}

#[cfg(feature = "solid-pod-embed")]
async fn handle_post(
    storage: &Arc<FsBackend>,
    req: &HttpRequest,
    container_path: &str,
    agent: Option<&str>,
    body: web::Bytes,
) -> HttpResponse {
    let content_type = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream");
    let slug = req.headers().get("slug").and_then(|v| v.to_str().ok());

    if !as_stored(storage, container_path).await.ends_with('/') {
        return HttpResponse::MethodNotAllowed()
            .insert_header(("Allow", "GET, HEAD, PUT, PATCH, DELETE"))
            .json(SolidProxyError {
                error: "Not a container".to_string(),
                details: Some(format!("Nothing can be added to a file: {container_path}")),
            });
    }

    // Resolve the child path from the Slug header
    let child_path = match resolve_slug(container_path, slug) {
        Ok(p) => p,
        Err(e) => {
            return HttpResponse::BadRequest().json(SolidProxyError {
                error: "Invalid Slug".to_string(),
                details: Some(e.to_string()),
            });
        }
    };

    // The caller may add to the container. The name they ask for may need more:
    // Control for an access document, Write for one that is taken.
    let (_, needed) = governed(&child_path, AccessMode::Append);
    let child_path = if needed == AccessMode::Control {
        if !pod_rules_allow(storage, agent, &child_path, needed).await {
            return HttpResponse::Forbidden().json(SolidProxyError {
                error: "Access denied".to_string(),
                details: Some(format!("WAC denies {needed:?} access to {child_path}")),
            });
        }
        child_path
    } else if !matches!(storage.head(&child_path).await, Err(PodError::NotFound(_)))
        && !pod_rules_allow(storage, agent, &child_path, AccessMode::Write).await
    {
        // A Slug is a hint: the server picks a free name instead.
        match resolve_slug(container_path, None) {
            Ok(free) => free,
            Err(e) => {
                return HttpResponse::BadRequest().json(SolidProxyError {
                    error: "Invalid container".to_string(),
                    details: Some(e.to_string()),
                });
            }
        }
    } else {
        child_path
    };

    // Check if this is a container creation
    let is_container_create = req
        .headers()
        .get("link")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.contains("ldp#Container") || v.contains("ldp#BasicContainer"))
        .unwrap_or(false);

    if is_container_create {
        match storage.create_container(&child_path).await {
            Ok(meta) => {
                let mut resp = HttpResponse::Created();
                resp.insert_header(("Location", child_path.as_str()));
                resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
                for link in link_headers(&child_path) {
                    resp.insert_header(("Link", link));
                }
                resp.finish()
            }
            Err(PodError::AlreadyExists(_)) => HttpResponse::Conflict().json(SolidProxyError {
                error: "Resource already exists".to_string(),
                details: None,
            }),
            Err(e) => {
                error!("Storage POST container error for {}: {}", child_path, e);
                HttpResponse::InternalServerError().json(SolidProxyError {
                    error: "Storage error".to_string(),
                    details: Some(e.to_string()),
                })
            }
        }
    } else {
        if let Some(refused) = refuse_over_folder(storage, &child_path).await {
            return refused;
        }
        if let Some(refused) = refuse_no_rules(&child_path, &body) {
            return refused;
        }
        match storage
            .put(&child_path, Bytes::from(body.to_vec()), content_type)
            .await
        {
            Ok(meta) => {
                let mut resp = HttpResponse::Created();
                resp.insert_header(("Location", child_path.as_str()));
                resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
                for link in link_headers(&child_path) {
                    resp.insert_header(("Link", link));
                }
                resp.finish()
            }
            Err(e) => {
                error!("Storage POST error for {}: {}", child_path, e);
                HttpResponse::InternalServerError().json(SolidProxyError {
                    error: "Storage error".to_string(),
                    details: Some(e.to_string()),
                })
            }
        }
    }
}

#[cfg(feature = "solid-pod-embed")]
async fn handle_delete(storage: &Arc<FsBackend>, path: &str) -> HttpResponse {
    match storage.delete(path).await {
        Ok(()) => HttpResponse::NoContent().finish(),
        Err(PodError::NotFound(_)) => HttpResponse::NotFound().json(SolidProxyError {
            error: "Not found".to_string(),
            details: Some(format!("Resource not found: {}", path)),
        }),
        Err(e) => {
            error!("Storage DELETE error for {}: {}", path, e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Storage error".to_string(),
                details: Some(e.to_string()),
            })
        }
    }
}

#[cfg(feature = "solid-pod-embed")]
async fn handle_patch(
    storage: &Arc<FsBackend>,
    req: &HttpRequest,
    path: &str,
    body: web::Bytes,
) -> HttpResponse {
    let content_type = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let dialect = match patch_dialect_from_mime(content_type) {
        Some(d) => d,
        None => {
            return HttpResponse::UnsupportedMediaType().json(SolidProxyError {
                error: "Unsupported patch format".to_string(),
                details: Some(format!(
                    "Content-Type '{}' is not a supported patch format. Use: {}",
                    content_type, ACCEPT_PATCH
                )),
            });
        }
    };

    let patch_str = match std::str::from_utf8(&body) {
        Ok(s) => s.to_string(),
        Err(e) => {
            return HttpResponse::BadRequest().json(SolidProxyError {
                error: "Invalid patch body".to_string(),
                details: Some(format!("Body is not valid UTF-8: {}", e)),
            });
        }
    };

    // Fetch current resource (may not exist for insert-only patches)
    let current = storage.get(path).await;

    match current {
        Ok((current_body, _meta)) => {
            // What the patch does not mention has to survive it, so a document
            // that cannot be read whole is not patched.
            let read = std::str::from_utf8(&current_body)
                .map_err(|e| e.to_string())
                .and_then(|text| ldp::Graph::parse_ntriples(text).map_err(|e| e.to_string()));
            let graph = match read {
                Ok(graph) => graph,
                Err(why) => {
                    return HttpResponse::Conflict().json(SolidProxyError {
                        error: "The stored document cannot be patched".to_string(),
                        details: Some(format!(
                            "It is not N-Triples, and was left as it is ({why}). \
                             Read it, change it and store it with PUT"
                        )),
                    });
                }
            };

            let outcome = match dialect {
                PatchDialect::N3 => apply_n3_patch(graph, &patch_str),
                PatchDialect::SparqlUpdate => apply_sparql_patch(graph, &patch_str),
                PatchDialect::JsonPatch => {
                    // JSON Patch on RDF resources not supported via this path
                    return HttpResponse::UnsupportedMediaType().json(SolidProxyError {
                        error: "JSON Patch not supported for RDF resources".to_string(),
                        details: None,
                    });
                }
            };

            match outcome {
                Ok(patch_out) => {
                    let new_body = patch_out.graph.to_ntriples();
                    if let Some(refused) = refuse_no_rules(path, new_body.as_bytes()) {
                        return refused;
                    }
                    match storage
                        .put(
                            path,
                            Bytes::from(new_body.into_bytes()),
                            "application/n-triples",
                        )
                        .await
                    {
                        Ok(meta) => {
                            let mut resp = HttpResponse::Ok();
                            resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
                            resp.finish()
                        }
                        Err(e) => {
                            error!("Storage PUT after PATCH error for {}: {}", path, e);
                            HttpResponse::InternalServerError().json(SolidProxyError {
                                error: "Storage error".to_string(),
                                details: Some(e.to_string()),
                            })
                        }
                    }
                }
                Err(e) => HttpResponse::UnprocessableEntity().json(SolidProxyError {
                    error: "Patch failed".to_string(),
                    details: Some(e.to_string()),
                }),
            }
        }
        Err(PodError::NotFound(_)) => {
            // Resource does not exist — apply patch to absent resource
            match apply_patch_to_absent(dialect, &patch_str) {
                Ok(create_outcome) => {
                    let new_graph = match create_outcome {
                        ldp::PatchCreateOutcome::Created { graph, .. } => graph,
                        ldp::PatchCreateOutcome::Applied { graph, .. } => graph,
                    };
                    let new_body = new_graph.to_ntriples();
                    if let Some(refused) = refuse_no_rules(path, new_body.as_bytes()) {
                        return refused;
                    }
                    let ct = "application/n-triples";
                    match storage
                        .put(path, Bytes::from(new_body.into_bytes()), ct)
                        .await
                    {
                        Ok(meta) => {
                            let mut resp = HttpResponse::Created();
                            resp.insert_header(("ETag", format!("\"{}\"", meta.etag)));
                            resp.finish()
                        }
                        Err(e) => {
                            error!("Storage PUT after PATCH-create error for {}: {}", path, e);
                            HttpResponse::InternalServerError().json(SolidProxyError {
                                error: "Storage error".to_string(),
                                details: Some(e.to_string()),
                            })
                        }
                    }
                }
                Err(e) => HttpResponse::UnprocessableEntity().json(SolidProxyError {
                    error: "Patch-to-absent failed".to_string(),
                    details: Some(e.to_string()),
                }),
            }
        }
        Err(e) => {
            error!("Storage GET for PATCH error on {}: {}", path, e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Storage error".to_string(),
                details: Some(e.to_string()),
            })
        }
    }
}

/// The answer to a request that the pod's contents stand in the way of.
#[cfg(feature = "solid-pod-embed")]
fn conflict(why: &str) -> HttpResponse {
    HttpResponse::Conflict().json(SolidProxyError {
        error: why.to_string(),
        details: None,
    })
}

/// The answer to a `PUT` of a document that the store refused. What the request or the pod's
/// contents caused says so; everything else is the server's fault.
#[cfg(feature = "solid-pod-embed")]
fn put_failed(path: &str, e: &PodError) -> HttpResponse {
    use std::io::ErrorKind;
    let refused = |why: &str| {
        HttpResponse::BadRequest().json(SolidProxyError {
            error: why.to_string(),
            details: None,
        })
    };
    match e {
        PodError::Io(e) if e.kind() == ErrorKind::NotADirectory => {
            conflict("A document is where a folder would have to be")
        }
        PodError::Io(e) if e.kind() == ErrorKind::InvalidFilename => {
            refused("The name is too long")
        }
        // A name the server keeps for itself, or a path the store does not follow.
        PodError::Forbidden => HttpResponse::Forbidden().json(SolidProxyError {
            error: "Nothing may be stored under this name".to_string(),
            details: None,
        }),
        PodError::InvalidPath(_) | PodError::BadRequest(_) => {
            refused("The store does not take this name")
        }
        e => {
            error!("Storage PUT error for {}: {}", path, e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Storage error".to_string(),
                details: Some(e.to_string()),
            })
        }
    }
}

/// The answer to storing a document at `path` if a folder has that name.
#[cfg(feature = "solid-pod-embed")]
async fn refuse_over_folder(storage: &Arc<FsBackend>, path: &str) -> Option<HttpResponse> {
    storage
        .is_directory(path.trim_end_matches('/'))
        .await
        .then(|| conflict("A folder has this name"))
}

/// What a request for `mode` on `path` has to be allowed: for an access or
/// metadata document, Control of what it describes, whether it is read or
/// written (`effective_acl_target`); for anything else, the request itself.
///
/// The storage takes `//` and a trailing `/` as the plain name, and a disk may
/// ignore the case of letters, so a name that differs only in these counts too.
#[cfg(feature = "solid-pod-embed")]
fn governed(path: &str, mode: AccessMode) -> (String, AccessMode) {
    let names: Vec<_> = path.split('/').filter(|n| !n.is_empty()).collect();
    let plain = format!("/{}", names.join("/"));
    for suffix in [".acl", ".meta"] {
        let stem = plain.len().saturating_sub(suffix.len());
        if plain
            .get(stem..)
            .is_some_and(|end| end.eq_ignore_ascii_case(suffix))
        {
            return effective_acl_target(&format!("{}{suffix}", &plain[..stem]), mode);
        }
    }
    (path.to_string(), mode)
}

/// The answer to storing `body` at `path` if that is an access document and
/// `body` holds no rules. Such a document lets nobody in, so whoever stored it
/// could not correct it.
#[cfg(feature = "solid-pod-embed")]
fn refuse_no_rules(path: &str, body: &[u8]) -> Option<HttpResponse> {
    let name = path.trim_end_matches('/').to_ascii_lowercase();
    (name.ends_with(".acl") && rules_in(body).is_none()).then(|| {
        HttpResponse::UnprocessableEntity().json(SolidProxyError {
            error: "Not an access document".to_string(),
            details: Some("It must hold access rules, as JSON-LD or Turtle".to_string()),
        })
    })
}

/// `path` as its rules know it: a folder's ends in `/` and a file's does not,
/// whatever the request wrote. What is not there is what the request makes of it.
#[cfg(feature = "solid-pod-embed")]
async fn as_stored(storage: &Arc<FsBackend>, path: &str) -> String {
    let names: Vec<_> = path.split('/').filter(|n| !n.is_empty()).collect();
    if names.is_empty() {
        return "/".to_string();
    }
    let plain = format!("/{}", names.join("/"));
    let folder = storage.is_directory(&plain).await
        || (path.ends_with('/') && !storage.exists(&plain).await.unwrap_or(false));
    if folder {
        plain + "/"
    } else {
        plain
    }
}

/// Whether the pod's rules allow `agent` this access to the resource at `path`:
/// its own rule if it has one, else the nearest container's.
#[cfg(feature = "solid-pod-embed")]
pub(crate) async fn pod_rules_allow(
    storage: &Arc<FsBackend>,
    agent: Option<&str>,
    path: &str,
    mode: AccessMode,
) -> bool {
    let (path, mode) = governed(&FsBackend::authorization_path(path), mode);
    let path = as_stored(storage, &path).await;
    let rules = load_acl_for_path(storage, &path).await;
    evaluate_access(rules.as_ref(), agent, &path, mode, None)
}

// ============================================================================
// WAC ACL Resolution
// ============================================================================

/// The rule at `at`: `None` if there is none, and `Some(None)` if there is one
/// that cannot be read. That one lets nobody in; it is not passed over for a
/// rule further up.
#[cfg(feature = "solid-pod-embed")]
async fn rule_at(
    storage: &Arc<FsBackend>,
    at: &str,
) -> Option<Option<solid_pod_rs::wac::AclDocument>> {
    use std::io::ErrorKind::{IsADirectory, NotADirectory};
    match storage.get(at).await {
        Ok((body, _)) => Some(parse_acl_body(&body)),
        // `InvalidPath`: the store holds nothing under such a name.
        Err(PodError::NotFound(_) | PodError::InvalidPath(_)) => None,
        // A folder of that name, or a file where a folder would be: no rule.
        Err(PodError::Io(e)) if matches!(e.kind(), IsADirectory | NotADirectory) => None,
        Err(e) => {
            error!("The access rule {at} cannot be read, so it lets nobody in: {e}");
            Some(None)
        }
    }
}

/// Walk up the path hierarchy to find the nearest .acl sidecar.
/// Returns the parsed ACL document, or None if no ACL is found.
///
/// A document found at an ancestor container is marked `inherited`, so the
/// evaluator honours only its `acl:default` rules and ignores its `accessTo`
/// (WAC §4.2, as solid-pod-rs's own resolver does). A pod root granting public
/// read through `accessTo ./` alone therefore covers the root, not its
/// children.
#[cfg(feature = "solid-pod-embed")]
async fn load_acl_for_path(
    storage: &Arc<FsBackend>,
    path: &str,
) -> Option<solid_pod_rs::wac::AclDocument> {
    // Resource-specific ACL: for containers use /<container>/.acl,
    // for non-containers use /<resource>.acl (WAC spec §4.1).
    let trimmed = path.trim_end_matches('/');
    let resource_acl = if is_container(path) {
        format!("{}/.acl", trimmed)
    } else {
        format!("{}.acl", trimmed)
    };
    if let Some(rule) = rule_at(storage, &resource_acl).await {
        return rule;
    }

    // Walk up parent containers: each parent's ACL is at /<parent>/.acl, and
    // the root's at /.acl.
    let mut current = trimmed;
    while let Some(pos) = current.rfind('/') {
        current = &current[..pos];
        if let Some(rule) = rule_at(storage, &format!("{current}/.acl")).await {
            return rule.map(inherited_from_ancestor);
        }
    }

    None
}

/// Mark a document as found by walking up rather than at the resource itself.
#[cfg(feature = "solid-pod-embed")]
fn inherited_from_ancestor(
    mut doc: solid_pod_rs::wac::AclDocument,
) -> solid_pod_rs::wac::AclDocument {
    doc.inherited = true;
    doc
}

/// The rules in an access document, if there are any that can be read. Without
/// one it lets nobody in.
#[cfg(feature = "solid-pod-embed")]
pub(crate) fn rules_in(body: &[u8]) -> Option<Vec<solid_pod_rs::wac::AclAuthorization>> {
    parse_acl_body(body)?
        .graph
        .filter(|rules| !rules.is_empty())
}

#[cfg(feature = "solid-pod-embed")]
fn parse_acl_body(body: &[u8]) -> Option<solid_pod_rs::wac::AclDocument> {
    // Try JSON-LD first, then Turtle
    if let Ok(doc) = serde_json::from_slice::<solid_pod_rs::wac::AclDocument>(body) {
        return Some(doc);
    }
    if let Ok(text) = std::str::from_utf8(body) {
        if let Ok(doc) = solid_pod_rs::wac::parse_turtle_acl(text) {
            return Some(doc);
        }
    }
    None
}

// ============================================================================
// Pod Management Endpoints
// ============================================================================

/// Check if a pod exists for the given npub
#[cfg(feature = "solid-pod-embed")]
async fn pod_exists(storage: &Arc<FsBackend>, npub: &str) -> bool {
    let pod_path = format!("/{}/", npub);
    storage.exists(&pod_path).await.unwrap_or(false)
}

/// Make the pod `/<npub>/`: its folders, profile card and access rule.
///
/// The library's `provision_pod` is not used: it writes from the storage root,
/// where every pod lives, and so would set the rules for all of them.
#[cfg(feature = "solid-pod-embed")]
async fn create_pod_with_structure(
    storage: &Arc<FsBackend>,
    npub: &str,
    pubkey: &str,
    pod_base_url: &str,
) -> Result<PodStructure, String> {
    let pod_base = format!("{}/{}", pod_base_url, npub);

    // Write Nostr-specific WebID profile card with pod-relative paths
    let profile_path = format!("/{}/profile/card", npub);
    let profile_content = format!(
        r#"@prefix foaf: <http://xmlns.com/foaf/0.1/> .
@prefix solid: <http://www.w3.org/ns/solid/terms#> .
@prefix vcard: <http://www.w3.org/2006/vcard/ns#> .
@prefix nostr: <https://github.com/nostr-protocol/nostr#> .

<#me>
    a foaf:Person ;
    solid:oidcIssuer <https://visionclaw.info> ;
    nostr:pubkey "{pubkey}" ;
    nostr:npub "{npub}" ;
    vcard:hasUID <did:nostr:{pubkey}> .
"#,
        pubkey = pubkey,
        npub = npub
    );

    if let Err(e) = storage
        .put(
            &profile_path,
            Bytes::from(profile_content.into_bytes()),
            "text/turtle",
        )
        .await
    {
        warn!("Failed to write WebID profile for {}: {}", npub, e);
    } else {
        info!("Created WebID profile for {}", npub);
    }

    // Ensure all custom directories exist
    let directories = [
        format!("/{}/", npub),
        format!("/{}/profile/", npub),
        format!("/{}/ontology/", npub),
        format!("/{}/ontology/contributions/", npub),
        format!("/{}/ontology/proposals/", npub),
        format!("/{}/ontology/annotations/", npub),
        format!("/{}/preferences/", npub),
        format!("/{}/inbox/", npub),
    ];

    for dir in &directories {
        match storage.create_container(dir).await {
            Ok(_) => debug!("Created/confirmed directory: {}", dir),
            Err(PodError::AlreadyExists(_)) => debug!("Directory already exists: {}", dir),
            Err(e) => warn!("Failed to create directory {}: {}", dir, e),
        }
    }

    // Write WAC ACL for the pod root
    let acl_path = format!("/{}/.acl", npub);
    let acl_doc = build_pod_root_acl(pubkey, &pod_base);
    let acl_body = match serde_json::to_vec(&acl_doc) {
        Ok(b) => b,
        Err(e) => {
            warn!("Failed to serialize ACL: {}", e);
            Vec::new()
        }
    };

    if !acl_body.is_empty() {
        match storage
            .put(&acl_path, Bytes::from(acl_body), "application/ld+json")
            .await
        {
            Ok(_) => info!("Created ACL for pod {}", npub),
            Err(e) => warn!("Failed to create ACL for {}: {}", npub, e),
        }
    }

    Ok(SolidPodState::pod_structure(&pod_base, npub))
}

/// Build the WAC ACL document for a pod root
#[cfg(feature = "solid-pod-embed")]
fn build_pod_root_acl(pubkey: &str, _pod_base: &str) -> solid_pod_rs::wac::AclDocument {
    use solid_pod_rs::wac::{AclAuthorization, AclDocument, IdOrIds, IdRef};

    let owner = AclAuthorization {
        id: Some("#owner".into()),
        r#type: Some("acl:Authorization".into()),
        agent: Some(IdOrIds::Single(IdRef {
            // Rules are matched by exact text against the caller's canonical DID.
            id: format!(
                "did:nostr:{}",
                crate::services::role_store::canonicalise_pubkey(pubkey)
            ),
        })),
        agent_class: None,
        agent_group: None,
        origin: None,
        access_to: Some(IdOrIds::Single(IdRef { id: "./".into() })),
        default: Some(IdOrIds::Single(IdRef { id: "./".into() })),
        mode: Some(IdOrIds::Multiple(vec![
            IdRef {
                id: "acl:Read".into(),
            },
            IdRef {
                id: "acl:Write".into(),
            },
            IdRef {
                id: "acl:Control".into(),
            },
        ])),
        condition: None,
    };

    let public = AclAuthorization {
        id: Some("#public".into()),
        r#type: Some("acl:Authorization".into()),
        agent: None,
        agent_class: Some(IdOrIds::Single(IdRef {
            id: "foaf:Agent".into(),
        })),
        agent_group: None,
        origin: None,
        access_to: Some(IdOrIds::Single(IdRef { id: "./".into() })),
        default: None,
        mode: Some(IdOrIds::Single(IdRef {
            id: "acl:Read".into(),
        })),
        condition: None,
    };

    AclDocument {
        context: None,
        graph: Some(vec![owner, public]),
        // The pod root's own sidecar, not one found by walking up.
        inherited: false,
    }
}

/// Ensure a pod exists, auto-provisioning if needed
#[cfg(feature = "solid-pod-embed")]
pub async fn ensure_pod_exists(
    state: &SolidPodState,
    npub: &str,
    pubkey: &str,
    pod_base_url: &str,
) -> Result<(bool, PodStructure), String> {
    if pod_exists(&state.storage, npub).await {
        let pod_base = format!("{}/{}", pod_base_url, npub);

        // Backfill missing ACL for existing pods
        let acl_path = format!("/{}/.acl", npub);
        if !state.storage.exists(&acl_path).await.unwrap_or(true) {
            info!("Backfilling missing ACL for existing pod: {}", npub);
            let acl_doc = build_pod_root_acl(pubkey, &pod_base);
            if let Ok(acl_body) = serde_json::to_vec(&acl_doc) {
                match state
                    .storage
                    .put(&acl_path, Bytes::from(acl_body), "application/ld+json")
                    .await
                {
                    Ok(_) => info!("Backfilled ACL for pod {}", npub),
                    Err(e) => warn!("ACL backfill for {} failed: {}", npub, e),
                }
            }
        }

        return Ok((false, SolidPodState::pod_structure(&pod_base, npub)));
    }

    info!("Auto-provisioning pod for user: {}", npub);

    let structure = create_pod_with_structure(&state.storage, npub, pubkey, pod_base_url).await?;

    Ok((true, structure))
}

/// Create a new pod for a user based on their Nostr identity
#[cfg(feature = "solid-pod-embed")]
pub async fn create_pod(
    req: HttpRequest,
    _body: web::Json<CreatePodRequest>,
    state: web::Data<SolidPodState>,
    nostr_service: web::Data<NostrService>,
) -> HttpResponse {
    let user = match get_user_from_request(&req, &nostr_service).await {
        Some(u) => u,
        None => {
            return HttpResponse::Unauthorized().json(SolidProxyError {
                error: "Authentication required".to_string(),
                details: Some("Valid Nostr session required to create pod".to_string()),
            });
        }
    };

    let npub = &user.npub;
    let pubkey = &user.pubkey;
    let pod_base_url = SolidPodState::pod_base_url(&req);
    info!("Creating pod for user: {}", npub);

    match ensure_pod_exists(&state, npub, pubkey, &pod_base_url).await {
        Ok((created, structure)) => {
            let pod_url = format!("{}/{}/", pod_base_url, npub);
            let status = if created {
                actix_web::http::StatusCode::CREATED
            } else {
                actix_web::http::StatusCode::OK
            };
            HttpResponse::build(status).json(PodCreationResponse {
                pod_url,
                webid: structure.profile.clone(),
                created,
                structure,
            })
        }
        Err(e) => {
            error!("Pod creation failed: {}", e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Pod creation failed".to_string(),
                details: Some(e),
            })
        }
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `create_pod` used to live here; removed now that no route reaches it in the
// feature-off build.

#[derive(Debug, Deserialize)]
pub struct CreatePodRequest {
    /// Optional custom pod name (defaults to npub)
    pub name: Option<String>,
}

/// Check if a pod exists for the current user
#[cfg(feature = "solid-pod-embed")]
pub async fn check_pod_exists(
    req: HttpRequest,
    state: web::Data<SolidPodState>,
    nostr_service: web::Data<NostrService>,
) -> HttpResponse {
    let user = match get_user_from_request(&req, &nostr_service).await {
        Some(u) => u,
        None => {
            return HttpResponse::Unauthorized().json(SolidProxyError {
                error: "Authentication required".to_string(),
                details: None,
            });
        }
    };

    let pod_base_url = SolidPodState::pod_base_url(&req);
    let exists = pod_exists(&state.storage, &user.npub).await;

    if exists {
        let pod_url = format!("{}/{}/", pod_base_url, user.npub);
        let structure = SolidPodState::pod_structure(&pod_base_url, &user.npub);
        HttpResponse::Ok().json(serde_json::json!({
            "exists": true,
            "pod_url": pod_url,
            "webid": structure.profile,
            "structure": structure
        }))
    } else {
        let pod_url = format!("{}/{}/", pod_base_url, user.npub);
        HttpResponse::Ok().json(serde_json::json!({
            "exists": false,
            "suggested_url": pod_url
        }))
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `check_pod_exists` used to live here; removed for the same reason.

/// Initialize pod for current user (auto-provision if needed)
#[cfg(feature = "solid-pod-embed")]
pub async fn init_pod(
    req: HttpRequest,
    state: web::Data<SolidPodState>,
    nostr_service: web::Data<NostrService>,
) -> HttpResponse {
    let user = match get_user_from_request(&req, &nostr_service).await {
        Some(u) => u,
        None => {
            return HttpResponse::Unauthorized().json(SolidProxyError {
                error: "Authentication required".to_string(),
                details: Some("Valid Nostr session required to initialize pod".to_string()),
            });
        }
    };

    let npub = &user.npub;
    let pubkey = &user.pubkey;
    let pod_base_url = SolidPodState::pod_base_url(&req);

    debug!("Initializing pod for user: {}", npub);

    match ensure_pod_exists(&state, npub, pubkey, &pod_base_url).await {
        Ok((created, structure)) => {
            let pod_url = format!("{}/{}/", pod_base_url, npub);
            HttpResponse::Ok().json(serde_json::json!({
                "pod_url": pod_url,
                "webid": structure.profile,
                "created": created,
                "structure": structure
            }))
        }
        Err(e) => {
            error!("Pod initialization failed: {}", e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Pod initialization failed".to_string(),
                details: Some(e),
            })
        }
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `init_pod` used to live here; removed for the same reason.

/// Initialize pod from NIP-98 auth (for Solid-first requests)
#[cfg(feature = "solid-pod-embed")]
pub async fn init_pod_nip98(req: HttpRequest, state: web::Data<SolidPodState>) -> HttpResponse {
    let identity = match state.extract_user_identity(&req) {
        Some(id) => id,
        None => {
            return HttpResponse::Unauthorized().json(SolidProxyError {
                error: "NIP-98 authentication required".to_string(),
                details: Some("Valid NIP-98 Authorization header required".to_string()),
            });
        }
    };

    // Convert hex pubkey to npub (bech32)
    let npub = match PublicKey::from_hex(&identity.pubkey) {
        Ok(pk) => match pk.to_bech32() {
            Ok(n) => n,
            Err(e) => {
                error!("Failed to convert pubkey to npub: {}", e);
                return HttpResponse::InternalServerError().json(SolidProxyError {
                    error: "Failed to process public key".to_string(),
                    details: Some(e.to_string()),
                });
            }
        },
        Err(e) => {
            error!("Invalid pubkey in NIP-98 token: {}", e);
            return HttpResponse::BadRequest().json(SolidProxyError {
                error: "Invalid public key".to_string(),
                details: Some(e.to_string()),
            });
        }
    };

    let pod_base_url = SolidPodState::pod_base_url(&req);
    debug!("Initializing pod for NIP-98 user: {}", npub);

    match ensure_pod_exists(&state, &npub, &identity.pubkey, &pod_base_url).await {
        Ok((created, structure)) => {
            let pod_url = format!("{}/{}/", pod_base_url, npub);
            HttpResponse::Ok().json(serde_json::json!({
                "pod_url": pod_url,
                "webid": structure.profile,
                "created": created,
                "structure": structure,
                "npub": npub
            }))
        }
        Err(e) => {
            error!("Pod initialization failed: {}", e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "Pod initialization failed".to_string(),
                details: Some(e),
            })
        }
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `init_pod_nip98` used to live here; removed for the same reason.

/// Get user from request using NIP-98 auth (primary) or session token (fallback)
#[cfg(feature = "solid-pod-embed")]
async fn get_user_from_request(
    req: &HttpRequest,
    nostr_service: &web::Data<NostrService>,
) -> Option<NostrUser> {
    let auth_header = req.headers().get("Authorization")?;
    let auth_str = auth_header.to_str().ok()?;

    // Try NIP-98 first (primary authentication path)
    if auth_str.starts_with("Nostr ") {
        match signer_known_to_the_gate(req) {
            GateSigner::Account(pubkey) => return nostr_service.get_user(&pubkey).await,
            GateSigner::SessionKey => return None,
            GateSigner::Unknown => {}
        }
        let request_url = crate::utils::auth::nip98_request_url(req);
        let request_method = req.method().as_str();

        // ADR-2205: pod management acts for the account's own signer, so a
        // session key fails closed here as it does in the proxy above.
        match nostr_service
            .verify_nip98_identity(auth_str, &request_url, request_method, None)
            .await
        {
            Ok(verified) if verified.via_session_key.is_some() => {
                warn!("Pod management refuses a session-key NIP-98 token");
                return None;
            }
            Ok(verified) => return Some(verified.user),
            Err(e) => {
                warn!("NIP-98 auth failed in pod management: {}", e);
                return None;
            }
        }
    }

    // Fall back to Bearer session token (legacy path)
    if let Some(token) = auth_str.strip_prefix("Bearer ") {
        nostr_service.get_session(token).await
    } else {
        None
    }
}

// ============================================================================
// Health Check
// ============================================================================

/// Health check — verifies the storage backend is operational.
#[cfg(feature = "solid-pod-embed")]
pub async fn solid_health_check(state: web::Data<SolidPodState>) -> HttpResponse {
    // Probe the storage by checking if the root exists
    match state.storage.exists("/").await {
        Ok(_) => HttpResponse::Ok().json(serde_json::json!({
            "status": "healthy",
            "backend": "solid-pod-rs",
            "data_root": state.data_root.display().to_string()
        })),
        Err(e) => HttpResponse::ServiceUnavailable().json(serde_json::json!({
            "status": "unhealthy",
            "backend": "solid-pod-rs",
            "error": e.to_string()
        })),
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `solid_health_check` used to live here; removed for the same reason.

// ============================================================================
// DID Resolution
// ============================================================================

/// GET /.well-known/did.json — DID document (did:web method)
#[cfg(feature = "solid-pod-embed")]
async fn handle_did_wellknown(req: HttpRequest, state: web::Data<SolidPodState>) -> HttpResponse {
    // Try to read a stored DID document first
    let did_path = "/.well-known/did.json";
    match state.storage.get(did_path).await {
        Ok((body, meta)) => HttpResponse::Ok()
            .content_type(meta.content_type)
            .body(body),
        Err(PodError::NotFound(_)) => {
            // Generate a minimal did:web document from the server origin
            let pod_base = SolidPodState::pod_base_url(&req);
            let doc = serde_json::json!({
                "@context": ["https://www.w3.org/ns/did/v1"],
                "id": format!("did:web:{}", extract_did_web_host(&req)),
                "service": [{
                    "id": "#solid",
                    "type": "SolidStorage",
                    "serviceEndpoint": pod_base
                }]
            });
            HttpResponse::Ok()
                .content_type("application/did+ld+json")
                .json(doc)
        }
        Err(e) => {
            error!("DID well-known fetch error: {}", e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "DID resolution failed".to_string(),
                details: Some(e.to_string()),
            })
        }
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `handle_did_wellknown` used to live here; removed for the same reason.

/// GET /did/{tail:.*} — DID resolution (e.g. /did/nostr:<npub>)
#[cfg(feature = "solid-pod-embed")]
async fn handle_did_proxy(
    path: web::Path<String>,
    _req: HttpRequest,
    state: web::Data<SolidPodState>,
) -> HttpResponse {
    let tail = path.into_inner();

    // Parse did:nostr:<pubkey> style paths
    if let Some(pubkey) = tail.strip_prefix("nostr:") {
        // Use solid_pod_rs interop to generate a DID document
        let also_known_as: Vec<String> = Vec::new();
        let doc = solid_pod_rs::interop::did_nostr::did_nostr_document(pubkey, &also_known_as);

        return HttpResponse::Ok()
            .content_type("application/did+ld+json")
            .json(doc);
    }

    // For other DID methods, try to read from storage
    let did_path = format!("/did/{}", tail);
    match state.storage.get(&did_path).await {
        Ok((body, meta)) => HttpResponse::Ok()
            .content_type(meta.content_type)
            .body(body),
        Err(PodError::NotFound(_)) => HttpResponse::NotFound().json(SolidProxyError {
            error: "DID not found".to_string(),
            details: Some(format!("No DID document at /did/{}", tail)),
        }),
        Err(e) => {
            error!("DID resolution error for {}: {}", tail, e);
            HttpResponse::InternalServerError().json(SolidProxyError {
                error: "DID resolution failed".to_string(),
                details: Some(e.to_string()),
            })
        }
    }
}

// ADR-2067: the `#[cfg(not(feature = "solid-pod-embed"))]` 503 stub twin of
// `handle_did_proxy` used to live here; removed for the same reason.

/// Extract the host for did:web from the request
#[cfg(feature = "solid-pod-embed")]
fn extract_did_web_host(req: &HttpRequest) -> String {
    let conn_info = req.connection_info();
    let host = req
        .headers()
        .get("X-Forwarded-Host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_else(|| conn_info.host());
    // did:web encodes : as %3A and / as :
    host.replace(':', "%3A")
}

// ============================================================================
// Global Storage Accessor
// ============================================================================

/// Global singleton for the storage backend, set during configure_routes.
/// Used by other handlers (e.g. image_gen_handler) to store resources in pods.
#[cfg(feature = "solid-pod-embed")]
static GLOBAL_STORAGE: std::sync::OnceLock<Arc<FsBackend>> = std::sync::OnceLock::new();

/// Get a reference to the global Solid storage backend.
/// Returns None if solid-pod-embed is disabled or not yet initialized.
#[cfg(feature = "solid-pod-embed")]
pub fn get_global_storage() -> Option<Arc<FsBackend>> {
    GLOBAL_STORAGE.get().cloned()
}

/// Stub when feature is disabled.
#[cfg(not(feature = "solid-pod-embed"))]
pub fn get_global_storage() -> Option<()> {
    None
}

// ============================================================================
// Route Configuration
// ============================================================================

/// Initialise Solid pod state asynchronously. Call from main (async context)
/// before `HttpServer::new`, then pass the returned `web::Data` into
/// `configure_routes_with_state`.
#[cfg(feature = "solid-pod-embed")]
pub async fn init_solid_state() -> web::Data<SolidPodState> {
    let state = SolidPodState::new_async().await;
    crate::services::root_access_rule::report(&state.storage).await;
    let _ = GLOBAL_STORAGE.set(Arc::clone(&state.storage));
    web::Data::new(state)
}

/// Configure Solid routes — all routes use in-process solid-pod-rs storage.
///
/// On `solid-pod-embed`: registers the full route tree with FsBackend.
/// Without the feature (ADR-2067): registers nothing at all — see the
/// `#[cfg(not(feature = "solid-pod-embed"))]` twin of this function below.
#[cfg(feature = "solid-pod-embed")]
pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    info!("=== REGISTERING SOLID POD ROUTES (embedded solid-pod-rs) ===");

    // State is pre-initialized via init_solid_state() in main.rs and
    // injected via .app_data() on the HttpServer. The configure function
    // only wires up the route tree — no async init needed here.

    cfg.service(
        web::scope("/solid")
            // Health check endpoint
            .route("/health", web::get().to(solid_health_check))
            // WebSocket endpoint for notifications (solid-0.1 protocol)
            .route(
                "/.notifications",
                web::get().to(super::pod_notifications::pod_notifications_ws),
            )
            // Pod management endpoints
            .route("/pods", web::post().to(create_pod))
            .route("/pods/check", web::get().to(check_pod_exists))
            .route("/pods/init", web::post().to(init_pod))
            .route("/pods/init-nip98", web::post().to(init_pod_nip98))
            // LDP CRUD for all other paths
            .route("/{tail:.*}", web::get().to(handle_solid_proxy))
            .route("/{tail:.*}", web::put().to(handle_solid_proxy))
            .route("/{tail:.*}", web::post().to(handle_solid_proxy))
            .route("/{tail:.*}", web::delete().to(handle_solid_proxy))
            .route("/{tail:.*}", web::head().to(handle_solid_proxy))
            .route(
                "/{tail:.*}",
                web::method(Method::PATCH).to(handle_solid_proxy),
            ),
    )
    // DID document resolution — public endpoints at canonical spec paths.
    .service(web::resource("/.well-known/did.json").route(web::get().to(handle_did_wellknown)))
    .service(web::scope("/did").route("/{tail:.*}", web::get().to(handle_did_proxy)));
}

/// Configure Solid routes when the `solid-pod-embed` feature is disabled.
///
/// ADR-2067: this used to register the entire `/solid` + DID route tree
/// pointed at 503 stub handlers, meaning the feature-off build advertised a
/// full API surface that always failed. It now registers nothing at all —
/// `/solid/*`, `/.well-known/did.json` and `/did/*` all 404 in a feature-off
/// build, matching the actual (absent) capability. `src/main.rs` calls this
/// function unconditionally regardless of the feature flag, so the name and
/// `fn(&mut web::ServiceConfig)` signature are kept identical to the
/// `solid-pod-embed` variant above.
#[cfg(not(feature = "solid-pod-embed"))]
pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    let _ = cfg;
    info!("=== SOLID POD ROUTES DISABLED (no solid-pod-embed feature): registering none ===");
}

#[cfg(all(test, feature = "solid-pod-embed"))]
mod wac_inheritance_tests {
    use super::*;
    use bytes::Bytes;
    use solid_pod_rs::wac::{IdOrIds, IdRef};

    /// The pod root ACL the host writes, except that the public rule names
    /// the pod container absolutely (`/pod/`), so `accessTo` would cover the
    /// container's direct children if an ancestor ACL were treated as direct.
    async fn pod() -> (tempfile::TempDir, Arc<FsBackend>) {
        let dir = tempfile::tempdir().unwrap();
        let storage = Arc::new(FsBackend::new(dir.path()).await.unwrap());
        let mut acl = build_pod_root_acl("owner", "/pod");
        for rule in acl.graph.iter_mut().flatten() {
            if rule.id.as_deref() == Some("#public") {
                rule.access_to = Some(IdOrIds::Single(IdRef { id: "/pod/".into() }));
            }
        }
        let body = serde_json::to_vec(&acl).unwrap();
        storage
            .put("/pod/.acl", Bytes::from(body), "application/ld+json")
            .await
            .unwrap();
        (dir, storage)
    }

    #[tokio::test]
    async fn own_acl_is_direct_and_ancestor_acl_is_inherited() {
        let (_d, storage) = pod().await;
        let own = load_acl_for_path(&storage, "/pod/").await.unwrap();
        assert!(!own.inherited, "a container's own .acl is not inherited");
        let up = load_acl_for_path(&storage, "/pod/a.ttl").await.unwrap();
        assert!(up.inherited, "an ACL found by walking up is inherited");
    }

    #[tokio::test]
    async fn ancestor_access_to_no_longer_reaches_children() {
        let (_d, storage) = pod().await;
        let root = load_acl_for_path(&storage, "/pod/").await;
        assert!(
            evaluate_access(root.as_ref(), None, "/pod/", AccessMode::Read, None),
            "public read still applies to the container its own ACL names"
        );
        let mut child = load_acl_for_path(&storage, "/pod/a.ttl").await.unwrap();
        assert!(
            !evaluate_access(Some(&child), None, "/pod/a.ttl", AccessMode::Read, None),
            "an ancestor's accessTo-only public read must not reach a child (WAC §4.2)"
        );
        // The inherited flag is what stops it: read as a direct ACL, the
        // same document would grant the child.
        child.inherited = false;
        assert!(evaluate_access(
            Some(&child),
            None,
            "/pod/a.ttl",
            AccessMode::Read,
            None
        ));
    }

    /// The development bypass admits a caller under a name of its own, which is
    /// nobody's pod.
    #[test]
    fn the_development_bypass_signs_for_nobody() {
        use crate::middleware::auth::AuthenticatedUser;
        use actix_web::HttpMessage;
        let signer = |pubkey: &str| {
            let req = actix_web::test::TestRequest::default().to_http_request();
            req.extensions_mut().insert(AuthenticatedUser {
                pubkey: pubkey.into(),
            });
            signer_known_to_the_gate(&req)
        };
        let bypass = signer(crate::utils::auth::DEV_MODE_PUBKEY);
        assert!(matches!(bypass, GateSigner::Unknown));
        assert!(matches!(signer("ab"), GateSigner::Account(key) if key == "ab"));
    }

    #[test]
    fn the_pod_rule_names_the_owner_as_requests_do() {
        let key = "ab".repeat(32);
        let acl = build_pod_root_acl(&key.to_ascii_uppercase(), "/pod");
        let owner = format!("did:nostr:{key}");
        assert!(evaluate_access(
            Some(&acl),
            Some(&owner),
            "/",
            AccessMode::Write,
            None
        ));
    }

    #[tokio::test]
    async fn owner_default_still_reaches_descendants() {
        let (_d, storage) = pod().await;
        let child = load_acl_for_path(&storage, "/pod/notes/a.ttl").await;
        assert!(evaluate_access(
            child.as_ref(),
            Some("did:nostr:owner"),
            "/pod/notes/a.ttl",
            AccessMode::Read,
            None
        ));
    }

    async fn put_at(storage: &Arc<FsBackend>, path: &str) -> (u16, String) {
        let req = actix_web::test::TestRequest::put()
            .insert_header(("content-type", "text/plain"))
            .to_http_request();
        let res = handle_put(storage, &req, path, web::Bytes::from_static(b"new")).await;
        let status = res.status().as_u16();
        let body = actix_web::body::to_bytes(res.into_body()).await.unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    /// Makes the stored document `name` one the server cannot open; `false` if this user can.
    fn close(dir: &std::path::Path, name: &str) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let at = dir.join(name);
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o000)).unwrap();
        std::fs::read(&at).is_err()
    }

    /// Neither is a fault of the server's: the answer says what is in the way.
    #[tokio::test]
    async fn a_put_that_cannot_be_done_answers_409_not_500() {
        let (dir, storage) = pod().await;
        storage.create_container("/pod/notes/").await.unwrap();
        for path in ["/pod/notes", "/pod/notes/"] {
            let (status, body) = put_at(&storage, path).await;
            assert_eq!(status, 409, "{path}: {body}");
            assert!(body.contains("folder"), "{body}");
        }
        storage
            .put("/pod/a.txt", Bytes::from_static(b"old"), "text/plain")
            .await
            .unwrap();
        let (status, body) = put_at(&storage, "/pod/a.txt/under").await;
        assert_eq!(status, 409, "{body}");
        if close(dir.path(), "pod/a.txt") {
            let (status, body) = put_at(&storage, "/pod/a.txt").await;
            assert_eq!(status, 409, "{body}");
            assert!(!body.contains("os error"), "{body}");
        }
    }

    /// A fault of the store's is the server's, and says so.
    #[tokio::test]
    async fn a_put_the_store_fails_is_a_500() {
        let (dir, storage) = pod().await;
        std::os::unix::fs::symlink("loop", dir.path().join("pod/loop")).unwrap();
        let (status, body) = put_at(&storage, "/pod/loop").await;
        assert_eq!(status, 500, "{body}");
    }

    /// A name the store cannot hold is the request's fault, and nothing stands in its way.
    #[tokio::test]
    async fn a_put_under_a_name_that_is_too_long_is_a_400() {
        let (_dir, storage) = pod().await;
        // Too long to look up, and long enough only once the store adds its suffix.
        for length in [300, 250] {
            let (status, body) = put_at(&storage, &format!("/pod/{}", "a".repeat(length))).await;
            assert_eq!(status, 400, "{length}: {body}");
            assert!(body.contains("too long"), "{length}: {body}");
        }
    }

    /// A name the server keeps for itself is refused, not failed at.
    #[tokio::test]
    async fn a_put_to_a_reserved_name_is_a_403() {
        let (_dir, storage) = pod().await;
        for path in ["/pod/.ontology-generation", "/public/ontology/index.jsonld"] {
            let (status, body) = put_at(&storage, path).await;
            assert_eq!(status, 403, "{path}: {body}");
        }
        let req = actix_web::test::TestRequest::put()
            .insert_header((
                "link",
                "<http://www.w3.org/ns/ldp#BasicContainer>; rel=\"type\"",
            ))
            .to_http_request();
        let res = handle_put(&storage, &req, "/pod/.ontology-box/", web::Bytes::new()).await;
        assert_eq!(res.status(), 403, "a folder");
    }

    /// A folder with the name of a rule file holds no rules: the folder above still decides.
    #[tokio::test]
    async fn a_folder_named_like_a_rule_file_is_not_a_rule() {
        let (dir, storage) = pod().await;
        // The store itself makes no such folder; one may have been put there by hand.
        std::fs::create_dir_all(dir.path().join("pod/box/.acl")).unwrap();
        let owner = Some("did:nostr:owner");
        assert!(pod_rules_allow(&storage, owner, "/pod/box/a.ttl", AccessMode::Write).await);
        assert!(!pod_rules_allow(&storage, None, "/pod/box/a.ttl", AccessMode::Read).await);
    }

    /// A `Slug` naming a document that cannot be opened does not let a caller who may only add
    /// replace it: the server picks another name.
    #[tokio::test]
    async fn a_slug_naming_a_document_that_cannot_be_opened_takes_another_name() {
        let (dir, storage) = pod().await;
        let drop_box = serde_json::json!({"@graph": [{
            "@id": "#add",
            "acl:agent": {"@id": "did:nostr:guest"},
            "acl:accessTo": {"@id": "./"},
            "acl:default": {"@id": "./"},
            "acl:mode": {"@id": "acl:Append"},
        }]});
        storage
            .put(
                "/pod/in/.acl",
                Bytes::from(drop_box.to_string()),
                "application/ld+json",
            )
            .await
            .unwrap();
        storage
            .put(
                "/pod/in/taken.txt",
                Bytes::from_static(b"old"),
                "text/plain",
            )
            .await
            .unwrap();
        if !close(dir.path(), "pod/in/taken.txt") {
            return; // run by a user whom no permission stops
        }
        let req = actix_web::test::TestRequest::post()
            .insert_header(("content-type", "text/plain"))
            .insert_header(("slug", "taken.txt"))
            .to_http_request();
        let body = web::Bytes::from_static(b"new");
        let res = handle_post(&storage, &req, "/pod/in/", Some("did:nostr:guest"), body).await;
        assert_eq!(res.status().as_u16(), 201);
        let to = res.headers().get("Location").unwrap().to_str().unwrap();
        assert_ne!(to, "/pod/in/taken.txt");
    }
}
