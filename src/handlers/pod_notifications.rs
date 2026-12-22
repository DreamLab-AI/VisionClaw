//! `/api/solid/.notifications`: tells a client which pod resources changed.
//!
//! The protocol is `solid-0.1`, the Solid WebSockets API that preceded the
//! Solid Notifications Protocol, one line of text to a frame:
//!
//! ```text
//! server: protocol solid-0.1
//! client: sub <uri>             server: ack <uri>, or err <uri> forbidden
//! client: unsub <uri>
//!                               server: pub <uri>, when it changed
//! ```
//!
//! A change to anything inside a container is announced to the container's own
//! subscribers under the container's address. Reading is
//! decided by the pod's own rules, as for a `GET`, at the subscription and again
//! for each change; a change the caller may not read is passed over in silence.
//!
//! Pods act for an account's own signer (ADR-2205), so a caller who signed in
//! any other way is anonymous here.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use actix::prelude::*;
use actix_web::{web, HttpRequest, HttpResponse};
use actix_web_actors::ws;
use log::{debug, info, warn};
use solid_pod_rs::notifications::legacy::{
    LegacyFrame, LegacyNotificationChannel, MAX_SUBSCRIPTIONS_PER_CONNECTION, MAX_URL_LENGTH,
    PROTOCOL_GREETING,
};
use solid_pod_rs::wac::AccessMode;
use tokio::sync::broadcast::error::RecvError;

use super::socket_flow_handler::ws_auth::Proof;
use super::solid_proxy_handler::{pod_rules_allow, SolidPodState};
use crate::services::ontology_generation::PublishedStorage;
use crate::utils::public_origin::OwnOrigins;

/// Keeps the connection open through proxies that drop a silent one.
const PING_INTERVAL: Duration = Duration::from_secs(30);

/// Where the pod tree is mounted, as clients address it: directly, and through
/// the proxy, whose addresses the server gives out.
const MOUNTS: [&str; 2] = ["/api/solid", "/solid"];

/// The storage path `uri` names, or `None` if it is not an address of this
/// server's pods. `is_ours` answers for the origin of an absolute address.
fn storage_path(uri: &str, is_ours: impl Fn(&str) -> bool) -> Option<String> {
    let path = if uri.starts_with('/') {
        uri
    } else {
        let start = uri.find("://")? + 3;
        let end = start + uri[start..].find('/')?;
        if !is_ours(&uri[..end]) {
            return None;
        }
        &uri[end..]
    };
    if path.contains(['?', '#']) {
        return None;
    }
    let path = MOUNTS
        .iter()
        .find_map(|m| path.strip_prefix(m).filter(|rest| rest.starts_with('/')))
        .unwrap_or(path);
    let path = urlencoding::decode(path).ok()?.into_owned();
    let climbs = path.split('/').any(|s| s == "." || s == "..");
    (!climbs).then_some(path)
}

/// What one connection watches: each address as the client wrote it, and the
/// storage path it names.
#[derive(Default)]
struct Watched(BTreeMap<String, String>);

impl Watched {
    /// The addresses to announce when `changed` changes, in the client's terms.
    fn announce(&self, changed: &str) -> Vec<String> {
        self.0
            .iter()
            .filter(|(_, path)| {
                *path == changed || (path.ends_with('/') && changed.starts_with(path.as_str()))
            })
            .map(|(uri, _)| uri.clone())
            .collect()
    }
}

/// A storage path that changed.
#[derive(Message)]
#[rtype(result = "()")]
struct Changed(String);

struct PodNotifications {
    storage: Arc<PublishedStorage>,
    /// `did:nostr:<key>` of the account that signed the upgrade.
    agent: Option<String>,
    allow_anonymous: bool,
    is_ours: Box<dyn Fn(&str) -> bool>,
    watched: Watched,
}

impl PodNotifications {
    /// Who the connection is for, for the log. What it sends is never logged.
    fn user(&self) -> &str {
        self.agent.as_deref().unwrap_or("anonymous")
    }

    /// Whether the caller may `GET` the resource now.
    fn may_read(&self, path: String) -> impl std::future::Future<Output = bool> + 'static {
        let (storage, agent) = (self.storage.clone(), self.agent.clone());
        let known = agent.is_some() || self.allow_anonymous;
        async move {
            known && pod_rules_allow(&storage, agent.as_deref(), &path, AccessMode::Read).await
        }
    }

    fn say(ctx: &mut ws::WebsocketContext<Self>, frame: LegacyFrame) {
        ctx.text(frame.to_wire());
    }

    fn subscribe(&mut self, uri: String, ctx: &mut ws::WebsocketContext<Self>) {
        if uri.len() > MAX_URL_LENGTH {
            return Self::say(ctx, LegacyFrame::Err("uri too long".into()));
        }
        if !self.watched.0.contains_key(&uri)
            && self.watched.0.len() >= MAX_SUBSCRIPTIONS_PER_CONNECTION
        {
            warn!(
                "Pod notifications: {} reached the subscription limit",
                self.user()
            );
            return Self::say(ctx, LegacyFrame::Err("subscription limit reached".into()));
        }
        let Some(path) = storage_path(&uri, &self.is_ours) else {
            return Self::say(ctx, LegacyFrame::Err(format!("{uri} forbidden")));
        };
        // Later frames wait, so that answers keep the order of the questions.
        ctx.wait(
            self.may_read(path.clone())
                .into_actor(self)
                .map(move |allowed, act, ctx| {
                    if !allowed {
                        return Self::say(ctx, LegacyFrame::Err(format!("{uri} forbidden")));
                    }
                    act.watched.0.insert(uri.clone(), path);
                    info!(
                        "Pod notifications: {} subscribed, {} in all",
                        act.user(),
                        act.watched.0.len()
                    );
                    Self::say(ctx, LegacyFrame::Ack(uri));
                }),
        );
    }
}

impl Actor for PodNotifications {
    type Context = ws::WebsocketContext<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("Pod notifications: {} connected", self.user());
        ctx.text(PROTOCOL_GREETING);
        let changes = futures_util::stream::unfold(self.storage.changes(), |mut rx| async {
            loop {
                match rx.recv().await {
                    Ok(path) => return Some((Changed(path), rx)),
                    Err(RecvError::Lagged(n)) => {
                        warn!("Pod notifications: a connection missed {n} changes")
                    }
                    Err(RecvError::Closed) => return None,
                }
            }
        });
        ctx.add_message_stream(changes);
        ctx.run_interval(PING_INTERVAL, |_, ctx| ctx.ping(b""));
    }
}

impl Handler<Changed> for PodNotifications {
    type Result = ();

    fn handle(&mut self, Changed(path): Changed, ctx: &mut Self::Context) {
        let uris = self.watched.announce(&path);
        if uris.is_empty() {
            return;
        }
        ctx.spawn(
            self.may_read(path)
                .into_actor(self)
                .map(move |allowed, act, ctx| {
                    for uri in uris.into_iter().filter(|_| allowed) {
                        Self::say(ctx, LegacyFrame::Pub(uri));
                    }
                    if !allowed {
                        debug!("Pod notifications: a change {} may not read", act.user());
                    }
                }),
        );
    }
}

impl StreamHandler<Result<ws::Message, ws::ProtocolError>> for PodNotifications {
    fn handle(&mut self, msg: Result<ws::Message, ws::ProtocolError>, ctx: &mut Self::Context) {
        match msg {
            Ok(ws::Message::Text(line)) => {
                if let Some(uri) = LegacyNotificationChannel::parse_subscribe(&line) {
                    self.subscribe(uri, ctx);
                } else if let Some(uri) = LegacyNotificationChannel::parse_unsubscribe(&line) {
                    self.watched.0.remove(&uri);
                    info!(
                        "Pod notifications: {} unsubscribed, {} left",
                        self.user(),
                        self.watched.0.len()
                    );
                } else if !line.trim().is_empty() {
                    warn!("Pod notifications: unreadable line from {}", self.user());
                    Self::say(ctx, LegacyFrame::Err("unknown command".into()));
                }
            }
            Ok(ws::Message::Ping(msg)) => ctx.pong(&msg),
            Ok(ws::Message::Close(reason)) => {
                let code = reason.map(|r| u16::from(r.code));
                info!("Pod notifications: {} closed ({code:?})", self.user());
                ctx.stop();
            }
            Ok(_) => {}
            Err(e) => {
                warn!("Pod notifications: {} protocol error: {e}", self.user());
                ctx.stop();
            }
        }
    }
}

/// Handler of the route.
pub async fn pod_notifications_ws(
    req: HttpRequest,
    stream: web::Payload,
    state: web::Data<SolidPodState>,
) -> Result<HttpResponse, actix_web::Error> {
    let nostr = req.app_data::<web::Data<crate::services::nostr_service::NostrService>>();
    let admission = match crate::handlers::socket_flow_handler::ws_upgrade::admit(
        &req,
        nostr.map(|n| n.get_ref()),
    )
    .await
    {
        Ok(admission) => admission,
        Err(refused) => return Ok(refused),
    };
    let agent = admission
        .identity
        .as_ref()
        .filter(|i| i.proof == Proof::OwnKey)
        .map(|i| format!("did:nostr:{}", i.pubkey));
    let (own, request) = (OwnOrigins::from_env(), req.clone());
    let actor = PodNotifications {
        storage: state.storage.clone(),
        agent,
        allow_anonymous: state.allow_anonymous,
        is_ours: Box::new(move |origin| own.allows_page(origin, &request)),
        watched: Watched::default(),
    };
    admission.start(actor, &req, stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_names_a_storage_path_only_on_this_server() {
        let ours = |o: &str| o == "https://kg.example";
        for (uri, path) in [
            ("https://kg.example/solid/npub1a/x", Some("/npub1a/x")),
            ("https://kg.example/api/solid/npub1a/", Some("/npub1a/")),
            ("/api/solid/npub1a/a%20b", Some("/npub1a/a b")),
            ("/npub1a/x", Some("/npub1a/x")),
            ("/solidity/x", Some("/solidity/x")),
            ("https://pod.example/solid/npub1a/x", None),
            ("https://kg.example", None),
            ("npub1a/x", None),
            ("/solid/npub1a/%2e%2e/npub1b/x", None),
            ("/solid/npub1a/x?y", None),
        ] {
            assert_eq!(storage_path(uri, ours).as_deref(), path, "{uri}");
        }
    }

    #[test]
    fn a_change_is_announced_in_the_words_of_the_subscription() {
        let mut w = Watched::default();
        for (uri, path) in [
            ("https://kg.example/solid/p/notes/", "/p/notes/"),
            ("/solid/p/notes/a%20b", "/p/notes/a b"),
            ("/solid/p/no", "/p/no"),
        ] {
            w.0.insert(uri.into(), path.into());
        }
        assert_eq!(
            w.announce("/p/notes/a b"),
            ["/solid/p/notes/a%20b", "https://kg.example/solid/p/notes/"]
        );
        assert_eq!(
            w.announce("/p/notes/"),
            ["https://kg.example/solid/p/notes/"]
        );
        assert!(w.announce("/p/other").is_empty());
    }
}
