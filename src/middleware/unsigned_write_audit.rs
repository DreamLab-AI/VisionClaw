//! Record every successful write to a shared fact made with no signed decision.
//!
//! The estate's rule is that a shared fact changes only when an applied change
//! cites a human-signed decision bound to an agent-signed proposal. These
//! surfaces in VisionClaw change shared facts without one:
//!
//! | Surface | Routes | Authorisation today |
//! |---|---|---|
//! | [`Surface::IngestWriteback`] | `POST /api/ingest/writeback` | Admin or Owner (checked in the handler) |
//! | [`Surface::DecisionsRecord`] | `POST /api/decisions/record` | Editor or above (the `/api` gate's mutation level) |
//! | [`Surface::Ontology`] | the `/api/ontology/*` routes that change stored facts: every mutating one except those in [`NOT_FACTS`] | power user (Admin or Owner) |
//! | [`Surface::OntologyDerived`] | `POST /api/ontology/derived`, `POST /api/ontology/derived/regenerate` | power user (Admin or Owner) |
//! | [`Surface::CorpusReload`] | `POST /api/admin/sync`, `/api/files/process`, `/api/files/update_graph`, `/api/graph/update` | Admin; power user for the last three |
//!
//! A corpus reload is recorded under its own label because it is not itself an
//! unsigned change: it stores what the corpus says, which `vault apply` may
//! have written from a signed decision. The record says who asked and when.
//!
//! The first two are off unless the operator enables them
//! ([`unsigned_write_switch`](super::unsigned_write_switch)).
//!
//! Whether they should require a signed decision is the owner's decision, not
//! made yet. Until it is, this middleware leaves a record of what was written:
//! after a mutating request returns a success status, it appends one
//! [`UnsignedWrite`] (who, which surface, method and path, the SHA-256 and size
//! of the body the handler read, and no signed decision) to the role store's
//! `unsigned_write_audit` table, the same store and scheme as the role-change
//! audit. Power users read it at `GET /api/broker/decisions/unsigned-writes`.
//! The record is written before the response is returned.
//!
//! Wrap it *inside* the authentication layer, so the caller's identity
//! ([`AuthenticatedUser`]) is in the request extensions when it records. The
//! body is hashed as the handler reads it, never buffered here. A failed
//! write, a refused request and a safe method (GET, HEAD, OPTIONS) record
//! nothing, except that a corpus reload ending in a server error is recorded
//! with that status: a reload is not one transaction, and may have cleared or
//! stored pages before it failed. If the store is missing or the insert fails, the write has already
//! happened, so the response is returned unchanged and the miss is logged at
//! error level.

use std::cell::RefCell;
use std::future::{ready, Ready};
use std::rc::Rc;
use std::sync::Arc;

use actix_web::dev::{forward_ready, Payload, Service, ServiceRequest, ServiceResponse, Transform};
use actix_web::{Error, HttpMessage};
use futures_util::future::LocalBoxFuture;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};

use crate::middleware::auth::AuthenticatedUser;
use crate::services::role_store::{global_role_store, RoleStore, UnsignedWrite};

/// actix-http's boxed request-body stream (not re-exported by actix-web).
type BoxedPayloadStream = std::pin::Pin<
    Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, actix_web::error::PayloadError>>>,
>;

/// One of the write surfaces that change shared facts with no signed decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// `POST /api/ingest/writeback`.
    IngestWriteback,
    /// `POST /api/decisions/record`.
    DecisionsRecord,
    /// The `/api/ontology/*` routes that change stored facts.
    Ontology,
    /// `/api/ontology/derived` and `/api/ontology/derived/regenerate`.
    OntologyDerived,
    /// The routes that sync the corpus into the store and reload the graph.
    CorpusReload,
}

/// The mutating `/api/ontology/<name>` routes that change no stored fact:
/// queries carried in a body, and operations on the validator's own cache,
/// configuration and reports. A new mutating route is recorded unless it is
/// added here.
pub const NOT_FACTS: [&str; 8] = [
    "query",
    "sparql",
    "load",
    "load-axioms",
    "validate",
    "mapping",
    "apply",
    "cache",
];

impl Surface {
    /// The label stored in the `surface` column.
    pub fn as_str(self) -> &'static str {
        match self {
            Surface::IngestWriteback => "ingest-writeback",
            Surface::DecisionsRecord => "decisions-record",
            Surface::Ontology => "ontology",
            Surface::OntologyDerived => "ontology-derived",
            Surface::CorpusReload => "corpus-reload",
        }
    }

    /// Whether a request with this method to this routed path is a write on
    /// this surface. Safe methods never are, nor are the [`NOT_FACTS`] routes
    /// of the ontology surface.
    pub fn is_write(self, method: &actix_web::http::Method, path: &str) -> bool {
        if method.is_safe() {
            return false;
        }
        match self {
            // The segment after `ontology` names the route. The last one may be
            // a class IRI, which could be any word.
            Surface::Ontology => !path
                .split('/')
                .skip_while(|s| *s != "ontology")
                .nth(1)
                .is_some_and(|route| NOT_FACTS.contains(&route)),
            _ => true,
        }
    }
}

/// The actor label stored when no identity reached the request.
pub const UNAUTHENTICATED_ACTOR: &str = "unauthenticated";

/// Middleware factory. See the module documentation.
pub struct UnsignedWriteAudit {
    surface: Surface,
    store: Option<Arc<RoleStore>>,
}

impl UnsignedWriteAudit {
    /// Record into the process-global role store, resolved at request time.
    pub fn new(surface: Surface) -> Self {
        Self {
            surface,
            store: None,
        }
    }

    /// Record into `store` (tests, and embedders with their own store).
    pub fn with_store(surface: Surface, store: Arc<RoleStore>) -> Self {
        Self {
            surface,
            store: Some(store),
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for UnsignedWriteAudit
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type InitError = ();
    type Transform = UnsignedWriteAuditMiddleware<S>;
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(UnsignedWriteAuditMiddleware {
            service: Rc::new(service),
            surface: self.surface,
            store: self.store.clone(),
        }))
    }
}

/// The running middleware; built by [`UnsignedWriteAudit`].
pub struct UnsignedWriteAuditMiddleware<S> {
    service: Rc<S>,
    surface: Surface,
    store: Option<Arc<RoleStore>>,
}

/// Running SHA-256 and byte count of the body as the handler reads it.
#[derive(Default)]
struct BodyTally {
    hasher: Sha256,
    bytes: u64,
}

impl<S, B> Service<ServiceRequest> for UnsignedWriteAuditMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, mut req: ServiceRequest) -> Self::Future {
        let svc = self.service.clone();
        let surface = self.surface;
        let routed = req.match_info().as_str().to_string();
        if !surface.is_write(req.method(), &routed) {
            return Box::pin(async move { svc.call(req).await });
        }

        let tally = Rc::new(RefCell::new(BodyTally::default()));
        let seen = tally.clone();
        let hashed = req.take_payload().map(move |chunk| {
            if let Ok(bytes) = &chunk {
                let mut t = seen.borrow_mut();
                t.hasher.update(bytes);
                t.bytes += bytes.len() as u64;
            }
            chunk
        });
        req.set_payload(Payload::from(Box::pin(hashed) as BoxedPayloadStream));
        let method = req.method().to_string();
        let path = match req.query_string() {
            "" => req.path().to_string(),
            q => format!("{}?{}", req.path(), q),
        };
        let store = self.store.clone();

        Box::pin(async move {
            let res = svc.call(req).await?;
            let status = res.status();
            let partial = surface == Surface::CorpusReload && status.is_server_error();
            if !status.is_success() && !partial {
                return Ok(res);
            }
            let actor = res
                .request()
                .extensions()
                .get::<AuthenticatedUser>()
                .map(|u| u.pubkey.clone())
                .unwrap_or_else(|| UNAUTHENTICATED_ACTOR.to_string());
            let (digest, bytes) = {
                let t = tally.borrow();
                (hex::encode(t.hasher.clone().finalize()), t.bytes)
            };
            let write = UnsignedWrite {
                actor,
                surface: surface.as_str().to_string(),
                method,
                path,
                status: status.as_u16(),
                body_sha256: digest,
                body_bytes: bytes,
                signed_decision: None,
            };
            match store.or_else(global_role_store) {
                Some(store) => {
                    if let Err(e) = store.record_unsigned_write(write.clone()).await {
                        log::error!(
                            "unsigned-write audit: could not record {} {} by {}: {e}",
                            write.method,
                            write.path,
                            write.actor
                        );
                    }
                }
                None => log::error!(
                    "unsigned-write audit: no role store, so {} {} by {} is not recorded",
                    write.method,
                    write.path,
                    write.actor
                ),
            }
            Ok(res)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::http::{Method, StatusCode};
    use actix_web::{test, web, App, HttpResponse};
    use tokio_rusqlite::Connection;

    const ACTOR: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    async fn store() -> Arc<RoleStore> {
        let conn = Connection::open_in_memory().await.expect("open db");
        Arc::new(RoleStore::new(Arc::new(conn)).await.expect("create store"))
    }

    /// Stands in for the authentication layer: puts the caller in the
    /// extensions, as `RequireAuth` and `RbacGate` do.
    async fn as_actor(
        req: ServiceRequest,
        next: actix_web::middleware::Next<impl actix_web::body::MessageBody + 'static>,
    ) -> Result<ServiceResponse<impl actix_web::body::MessageBody>, Error> {
        req.extensions_mut().insert(AuthenticatedUser {
            pubkey: ACTOR.to_string(),
        });
        next.call(req).await
    }

    async fn echo_len(body: web::Bytes) -> HttpResponse {
        HttpResponse::Ok().body(body.len().to_string())
    }

    async fn refuse(_body: web::Bytes) -> HttpResponse {
        HttpResponse::Conflict().finish()
    }

    #[actix_web::test]
    async fn a_successful_write_is_recorded_with_who_what_and_no_decision() {
        let store = store().await;
        let app = test::init_service(
            App::new().service(
                web::scope("/api/ontology")
                    .wrap(UnsignedWriteAudit::with_store(
                        Surface::Ontology,
                        store.clone(),
                    ))
                    .wrap(actix_web::middleware::from_fn(as_actor))
                    .route("/classes", web::post().to(echo_len))
                    .route("/axioms/{id}", web::delete().to(echo_len))
                    .route("/classes", web::get().to(echo_len))
                    .route("/query", web::post().to(echo_len))
                    .route("/sparql", web::post().to(echo_len))
                    .route("/mapping", web::post().to(refuse)),
            ),
        )
        .await;

        let body = br#"{"iri":"urn:x:Thing"}"#;
        let req = test::TestRequest::post()
            .uri("/api/ontology/classes?ontology_id=default")
            .set_payload(body.to_vec())
            .to_request();
        let res = test::call_service(&app, req).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(test::read_body(res).await, body.len().to_string());

        let req = test::TestRequest::delete()
            .uri("/api/ontology/axioms/42")
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), StatusCode::OK);

        // Reads, read-only POSTs and a refused write record nothing.
        for req in [
            test::TestRequest::get().uri("/api/ontology/classes"),
            test::TestRequest::post().uri("/api/ontology/query"),
            test::TestRequest::post().uri("/api/ontology/sparql"),
            test::TestRequest::post().uri("/api/ontology/mapping"),
        ] {
            test::call_service(&app, req.to_request()).await;
        }

        let records = store.unsigned_writes(None, 10).await.expect("read audit");
        assert_eq!(records.len(), 2, "{records:#?}");
        // Newest first.
        let first = &records[1].write;
        assert_eq!(
            first,
            &UnsignedWrite {
                actor: ACTOR.to_string(),
                surface: "ontology".to_string(),
                method: "POST".to_string(),
                path: "/api/ontology/classes?ontology_id=default".to_string(),
                status: 200,
                body_sha256: hex::encode(Sha256::digest(body)),
                body_bytes: body.len() as u64,
                signed_decision: None,
            }
        );
        assert_eq!(records[0].write.method, "DELETE");
        assert_eq!(records[0].write.path, "/api/ontology/axioms/42");
        assert_eq!(records[0].write.body_bytes, 0);
        assert_eq!(
            records[0].write.body_sha256,
            hex::encode(Sha256::digest(b"")),
            "an empty body is the SHA-256 of nothing"
        );
    }

    #[actix_web::test]
    async fn a_write_with_no_identity_is_recorded_as_unauthenticated() {
        let store = store().await;
        let app = test::init_service(
            App::new().service(
                web::resource("/api/ingest/writeback")
                    .wrap(UnsignedWriteAudit::with_store(
                        Surface::IngestWriteback,
                        store.clone(),
                    ))
                    .route(web::post().to(echo_len)),
            ),
        )
        .await;
        let req = test::TestRequest::post()
            .uri("/api/ingest/writeback")
            .set_payload("{}")
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), StatusCode::OK);
        let records = store.unsigned_writes(None, 10).await.unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].write.actor, UNAUTHENTICATED_ACTOR);
        assert_eq!(records[0].write.surface, "ingest-writeback");
    }

    #[actix_web::test]
    async fn what_counts_as_a_write() {
        let post = Method::POST;
        assert!(Surface::Ontology.is_write(&post, "/api/ontology/classes"));
        assert!(Surface::Ontology.is_write(&Method::PUT, "/api/ontology/classes/x"));
        for route in NOT_FACTS {
            let path = format!("/api/ontology/{route}");
            assert!(!Surface::Ontology.is_write(&post, &path), "{route}");
            // A class whose id is one of those words is still a class.
            let path = format!("/api/ontology/classes/{route}");
            assert!(
                Surface::Ontology.is_write(&Method::DELETE, &path),
                "{route}"
            );
        }
        for route in ["graph", "properties", "axioms", "inference", "new-route"] {
            let path = format!("/api/ontology/{route}");
            assert!(Surface::Ontology.is_write(&post, &path), "{route}");
        }
        assert!(Surface::CorpusReload.is_write(&post, "/api/admin/sync"));
        assert!(!Surface::Ontology.is_write(&post, "/api/ontology/query"));
        assert!(!Surface::Ontology.is_write(&post, "/api/ontology/sparql/"));
        assert!(!Surface::Ontology.is_write(&Method::GET, "/api/ontology/classes"));
        assert!(Surface::OntologyDerived.is_write(&post, "/api/ontology/derived/regenerate"));
        assert!(!Surface::OntologyDerived.is_write(&Method::GET, "/api/ontology/derived/summary"));
        assert!(Surface::DecisionsRecord.is_write(&post, "/api/decisions/record"));
        assert!(Surface::IngestWriteback.is_write(&post, "/api/ingest/writeback"));
    }
}
