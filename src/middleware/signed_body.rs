//! Compares a request's body with the hash its signature claims.
//!
//! A NIP-98 event may carry a `payload` tag, the SHA-256 of the body it was
//! signed for. The gates and extractors that verify the event run before the
//! body is read, so they cannot compare it. This middleware does, for every
//! route: when the `Authorization: Nostr` header claims a hash, it reads the
//! body, refuses the request with 401 if the two differ, and hands the body on
//! unchanged. The verifier that runs next decides whether the event, and so the
//! claim, is genuine.
//!
//! A signed request whose event has no `payload` tag passes: its body is not
//! covered. Whether to refuse those is the owner's decision (ADR-2002).
//!
//! The body is held in memory up to [`MAX_SIGNED_BODY`]; a larger one is
//! refused with 413. No route accepts a larger body.

use std::future::{ready, Ready};
use std::rc::Rc;

use actix_web::body::EitherBody;
use actix_web::dev::{forward_ready, Payload, Service, ServiceRequest, ServiceResponse, Transform};
use actix_web::http::header::AUTHORIZATION;
use actix_web::{Error, HttpMessage, HttpResponse};
use bytes::{Bytes, BytesMut};
use futures_util::future::LocalBoxFuture;
use futures_util::StreamExt;
use log::warn;
use sha2::{Digest, Sha256};

use crate::utils::log_path::for_log;
use crate::utils::nip98::claimed_payload_hash;

/// The largest body read for the comparison: 2 MiB, the most any route accepts
/// (actix's JSON limit, and the limit `/pay` sets).
pub const MAX_SIGNED_BODY: usize = 2 * 1024 * 1024;

/// actix-http's boxed request-body stream (not re-exported by actix-web).
type BoxedPayloadStream = std::pin::Pin<
    Box<dyn futures_util::Stream<Item = Result<Bytes, actix_web::error::PayloadError>>>,
>;

/// Is `body` the one `auth_header` was signed for? True when it claims no hash.
pub(crate) fn body_matches(auth_header: &str, body: &[u8]) -> bool {
    claimed_payload_hash(auth_header)
        .is_none_or(|claimed| hex::encode(Sha256::digest(body)) == claimed)
}

/// The middleware. Wrap the whole application in it.
pub struct SignedBody;

impl<S, B> Transform<S, ServiceRequest> for SignedBody
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type InitError = ();
    type Transform = SignedBodyService<S>;
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(SignedBodyService {
            service: Rc::new(service),
        }))
    }
}

pub struct SignedBodyService<S> {
    service: Rc<S>,
}

impl<S, B> Service<ServiceRequest> for SignedBodyService<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<EitherBody<B>>;
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, mut req: ServiceRequest) -> Self::Future {
        let signed = req
            .headers()
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .filter(|header| claimed_payload_hash(header).is_some())
            .map(str::to_string);
        let service = self.service.clone();
        Box::pin(async move {
            if let Some(header) = signed {
                let refusal = match read(req.take_payload()).await {
                    Ok(body) if body_matches(&header, &body) => {
                        let again: BoxedPayloadStream =
                            Box::pin(futures_util::stream::once(ready(Ok(body))));
                        req.set_payload(Payload::from(again));
                        None
                    }
                    Ok(_) => {
                        warn!(
                            "{} {}: body differs from its signature",
                            req.method(),
                            for_log(req.path())
                        );
                        Some(HttpResponse::Unauthorized().json(serde_json::json!({
                            "error": "The request body is not the one that was signed"
                        })))
                    }
                    Err(refusal) => Some(refusal),
                };
                if let Some(refusal) = refusal {
                    return Ok(req.into_response(refusal).map_into_right_body());
                }
            }
            Ok(service.call(req).await?.map_into_left_body())
        })
    }
}

/// The whole body, or the refusal to send.
async fn read(mut payload: Payload) -> Result<Bytes, HttpResponse> {
    let mut body = BytesMut::new();
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|_| HttpResponse::BadRequest().finish())?;
        if body.len() + chunk.len() > MAX_SIGNED_BODY {
            return Err(HttpResponse::PayloadTooLarge().finish());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};
    use actix_web::{test, web, App};
    use nostr_sdk::Keys;

    const URL: &str = "http://localhost/echo";

    fn signed_for(body: Option<&str>) -> String {
        let config = Nip98Config {
            url: URL.to_string(),
            method: "POST".to_string(),
            body: body.map(str::to_string),
        };
        build_auth_header(&generate_nip98_token(&Keys::generate(), &config).unwrap())
    }

    /// The status, and the body the handler was given.
    async fn send(auth: Option<String>, body: Vec<u8>) -> (u16, Vec<u8>) {
        let app = test::init_service(
            App::new()
                .wrap(SignedBody)
                .app_data(web::PayloadConfig::new(2 * MAX_SIGNED_BODY))
                .route("/echo", web::post().to(|body: web::Bytes| async { body })),
        )
        .await;
        let mut req = test::TestRequest::post().uri("/echo").set_payload(body);
        if let Some(auth) = auth {
            req = req.insert_header(("Authorization", auth));
        }
        let reply = test::call_service(&app, req.to_request()).await;
        let status = reply.status().as_u16();
        (status, test::read_body(reply).await.to_vec())
    }

    #[actix_web::test]
    async fn the_handler_gets_the_body_that_was_signed_and_no_other() {
        let signed = r#"{"a":1}"#;
        let same = send(Some(signed_for(Some(signed))), signed.into()).await;
        assert_eq!(same, (200, signed.as_bytes().to_vec()));
        for other in [r#"{"a":2}"#, ""] {
            let (status, _) = send(Some(signed_for(Some(signed))), other.into()).await;
            assert_eq!(status, 401, "{other:?}");
        }
    }

    #[actix_web::test]
    async fn a_request_that_claims_no_hash_is_passed_on() {
        let body = b"\xff\x00 any bytes".to_vec();
        for auth in [
            None,
            Some(signed_for(None)),
            Some("Bearer token".to_string()),
            Some("Nostr not-base64".to_string()),
        ] {
            assert_eq!(send(auth, body.clone()).await, (200, body.clone()));
        }
    }

    #[actix_web::test]
    async fn the_body_held_is_bounded() {
        let at = |len: usize| "x".repeat(len);
        let most = at(MAX_SIGNED_BODY);
        let (status, got) = send(Some(signed_for(Some(&most))), most.clone().into()).await;
        assert_eq!((status, got.len()), (200, MAX_SIGNED_BODY));
        let more = at(MAX_SIGNED_BODY + 1);
        let (status, _) = send(Some(signed_for(Some(&more))), more.into()).await;
        assert_eq!(status, 413);
    }

    #[::core::prelude::v1::test]
    fn the_server_reads_signed_bodies_before_its_gates() {
        let main = include_str!("../main.rs");
        let app = main.split("App::new()").nth(1).unwrap();
        let first = app.split(".wrap(").nth(1).unwrap();
        assert!(first.contains("SignedBody"), "{first}");
    }
}
