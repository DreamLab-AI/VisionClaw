//! One credential check for every `/wss` carrier (estate register VCX-01).
//!
//! A `/wss` client can present its identity four ways:
//!
//! | carrier | where | who uses it |
//! |---|---|---|
//! | signed subprotocol (`Sec-WebSocket-Protocol: nostr.<base64url event>`) | HTTP upgrade | the web client and the Godot headset (release) |
//! | signed header (`Authorization: Nostr <base64 event>`) | HTTP upgrade | programs, which can set headers |
//! | session token (`Authorization: Bearer <token>`) | HTTP upgrade | legacy session clients |
//! | `authenticate` frame (`event` = NIP-98, or `token` + `pubkey`) | after the upgrade | the web client re-authenticating, Codescape-style first-message clients |
//!
//! Every carrier only *extracts* a [`WsCredential`] from its transport and then
//! calls [`verify`], so all of them apply the same rules:
//!
//! * a NIP-98 event is checked by the REST validator (`NostrService::verify_nip98_auth`:
//!   signature, 60 s age, URL and method, single use, session-key binding);
//! * a session token must be live inside `AUTH_TOKEN_EXPIRY`
//!   (`NostrService::get_session`) and, when the carrier names a pubkey, belong
//!   to it;
//! * the caller's access level is resolved from the RBAC role store exactly as
//!   REST resolves it (`utils::auth::effective_access_level`). Before this
//!   module the socket took only the static `POWER_USER_PUBKEYS` flag, so a
//!   Viewer (the default role of an unknown signer) could move and pin shared
//!   layout over the socket that REST refuses to it, and a demoted power user
//!   kept power on the socket.
//!
//! Deliberate differences between carriers, kept:
//!
//! * The upgrade carriers decide whether the socket opens (release builds
//!   refuse an upgrade with no valid credential); the `authenticate` frame can
//!   only replace the identity of an already-open socket, and a failed frame
//!   leaves the existing identity in place.
//! * A session token on the upgrade names no pubkey (the token alone is the
//!   credential, as on REST); the frame carries `pubkey` and must match.
//! * The identity is established once, but it does not outlive what it rests on:
//!   [`super::ws_upgrade`] closes a socket whose session key, session or role
//!   is gone. A message that changes the shared layout also reads the role again
//!   (`position_updates::handle_layout_write`), as REST does per request.
//! * No carrier reads the URL: addresses end up in access logs.
//! * Development-only carriers (`dev-session-token`,
//!   `VISIONCLAW_DEV_MODE`, `ALLOW_INSECURE_DEFAULTS`) stay behind
//!   `#[cfg(any(debug_assertions, feature = "dev-auth"))]` in the carriers and
//!   are absent from a release binary.

use actix_web::HttpRequest;

use crate::actors::messages::SessionReadAccess;
use crate::models::protected_settings::NostrUser;
use crate::services::nostr_service::{NostrError, NostrService, VerifiedNip98};
use crate::utils::auth::AccessLevel;

/// A credential as a carrier extracted it, before verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WsCredential {
    /// A NIP-98 event, as the full `Nostr <base64>` authorisation value.
    Nip98(String),
    /// The same, for an event that answers the `challenge` this connection was given.
    Answer { signed: String, challenge: String },
    /// A legacy session token, optionally naming the pubkey it must belong to.
    Session {
        token: String,
        claimed_pubkey: Option<String>,
    },
}

/// Which carrier a credential came from (for logs and the carrier tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WsCarrier {
    SignedSubprotocol,
    BearerHeader,
    SignedHeader,
    AuthenticateEvent,
    AuthenticateToken,
}

/// What an identity rests on, and so what the server can end.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Proof {
    /// A signature by the user's own key. The server issued nothing it could
    /// take back; only the user's role can change.
    OwnKey,
    /// A bound browser session key (ADR-2205), by its public key.
    SessionKey(String),
    /// A legacy session token.
    SessionToken(String),
}

impl std::fmt::Debug for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::OwnKey => "OwnKey",
            Self::SessionKey(_) => "SessionKey",
            Self::SessionToken(_) => "SessionToken",
        })
    }
}

impl Proof {
    /// Whether this still proves `pubkey`: not revoked, logged out or expired.
    pub(crate) async fn still_proves(&self, pubkey: &str, nostr: &NostrService) -> bool {
        match self {
            Self::OwnKey => true,
            Self::SessionKey(key) => nostr.session_key_principal(key).as_deref() == Some(pubkey),
            Self::SessionToken(token) => nostr
                .get_session(token)
                .await
                .is_some_and(|user| user.pubkey == pubkey),
        }
    }
}

/// A verified `/wss` identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WsIdentity {
    pub pubkey: String,
    /// The static power-user flag, as REST's `AuthenticatedUser` carries it.
    pub is_power_user: bool,
    /// The caller's role-store access level, resolved as REST resolves it.
    pub access: AccessLevel,
    pub proof: Proof,
}

/// Why a credential was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WsAuthError {
    /// The authentication service is not configured, so nothing can be verified.
    Unavailable,
    /// The credential is malformed, expired, replayed, wrongly signed or
    /// names another key.
    Rejected(String),
}

impl std::fmt::Display for WsAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => f.write_str("authentication service unavailable"),
            Self::Rejected(why) => write!(f, "credential refused: {why}"),
        }
    }
}

/// The shared check. Every carrier calls this and nothing else.
pub(crate) async fn verify(
    nostr: Option<&NostrService>,
    credential: &WsCredential,
    connection_url: &str,
) -> Result<WsIdentity, WsAuthError> {
    let roles = crate::services::role_store::global_role_store();
    verify_with_roles(nostr, credential, connection_url, roles.as_deref()).await
}

/// [`verify`] against an explicit role store, so tests need not install the
/// process-global one (which would change every other test's fallback).
pub(crate) async fn verify_with_roles(
    nostr: Option<&NostrService>,
    credential: &WsCredential,
    connection_url: &str,
    roles: Option<&crate::services::role_store::RoleStore>,
) -> Result<WsIdentity, WsAuthError> {
    let nostr = nostr.ok_or(WsAuthError::Unavailable)?;
    let (user, proof) = match credential {
        WsCredential::Nip98(header) => {
            let verified = nostr
                .verify_nip98_identity(header, connection_url, "GET", None)
                .await;
            signer(verified)?
        }
        WsCredential::Answer { signed, challenge } => {
            let verified = nostr
                .verify_nip98_answer(signed, connection_url, challenge)
                .await;
            signer(verified)?
        }
        WsCredential::Session {
            token,
            claimed_pubkey,
        } => {
            let user = nostr
                .get_session(token)
                .await
                .ok_or_else(|| WsAuthError::Rejected("unknown or expired session".into()))?;
            if let Some(claimed) = claimed_pubkey {
                if !user.pubkey.eq_ignore_ascii_case(claimed) {
                    return Err(WsAuthError::Rejected(
                        "session belongs to another pubkey".into(),
                    ));
                }
            }
            (user, Proof::SessionToken(token.clone()))
        }
    };
    // REST's rule (`utils::auth::effective_access_level`): the stored role,
    // else Admin for a configured power user, else the store's default role.
    let is_power = nostr.is_power_user(&user.pubkey).await;
    let access = crate::utils::auth::access_level_from(roles, &user.pubkey, is_power).await;
    Ok(WsIdentity {
        pubkey: user.pubkey,
        is_power_user: user.is_power_user,
        access,
        proof,
    })
}

fn signer(verified: Result<VerifiedNip98, NostrError>) -> Result<(NostrUser, Proof), WsAuthError> {
    let verified = verified.map_err(|e| WsAuthError::Rejected(e.to_string()))?;
    let proof = verified
        .via_session_key
        .map_or(Proof::OwnKey, Proof::SessionKey);
    Ok((verified.user, proof))
}

/// The credential an HTTP upgrade carries, if any: the signed subprotocol
/// first, then `Authorization` (`Nostr` or `Bearer`). A malformed signed
/// subprotocol is an error, never ignored.
pub(crate) fn upgrade_credential(
    req: &HttpRequest,
) -> Result<Option<(WsCarrier, WsCredential)>, WsAuthError> {
    let protocols = req
        .headers()
        .get("Sec-WebSocket-Protocol")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    match crate::utils::nip98::websocket_auth_header(protocols) {
        Ok(Some(header)) => {
            return Ok(Some((
                WsCarrier::SignedSubprotocol,
                WsCredential::Nip98(header),
            )))
        }
        Ok(None) => {}
        Err(_) => {
            return Err(WsAuthError::Rejected(
                "invalid signed WebSocket protocol".into(),
            ))
        }
    }
    let authorization = req
        .headers()
        .get("Authorization")
        .and_then(|h| h.to_str().ok());
    if let Some(signed) = authorization.filter(|h| h.starts_with("Nostr ")) {
        return Ok(Some((
            WsCarrier::SignedHeader,
            WsCredential::Nip98(signed.to_string()),
        )));
    }
    let bearer = authorization
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty());
    if let Some(token) = bearer {
        return Ok(Some((
            WsCarrier::BearerHeader,
            WsCredential::Session {
                token: token.to_string(),
                claimed_pubkey: None,
            },
        )));
    }
    Ok(None)
}

/// The credential an `authenticate` frame carries: `event` (NIP-98, base64) or
/// `token` with `pubkey`. `None` when it carries neither.
pub(crate) fn frame_credential(msg: &serde_json::Value) -> Option<(WsCarrier, WsCredential)> {
    if let Some(event) = msg.get("event").and_then(|e| e.as_str()) {
        return Some((
            WsCarrier::AuthenticateEvent,
            WsCredential::Nip98(format!("Nostr {event}")),
        ));
    }
    let token = msg.get("token").and_then(|t| t.as_str())?;
    let pubkey = msg.get("pubkey").and_then(|p| p.as_str())?;
    Some((
        WsCarrier::AuthenticateToken,
        WsCredential::Session {
            token: token.to_string(),
            claimed_pubkey: Some(pubkey.to_string()),
        },
    ))
}

/// What a refused layout message is answered with: the role the caller has,
/// what the message needs, and a sentence to show the user.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LayoutRefusal {
    /// `none` (not signed in), `viewer`, `editor` or `admin`.
    pub role: &'static str,
    /// `editor`; `writable_server` on a read-only public demo, where no role is enough; or
    /// `page_in_graph` when the page the message names is not there for the caller, or cannot be
    /// looked up just now; or `free_node` when somebody else has the node in hand.
    pub requires: &'static str,
    pub message: String,
}

/// The refusal of a write to a page that is not in the graph, or that the caller may not see: the
/// two are not told apart.
pub(crate) fn page_not_in_graph(access: &AccessLevel) -> LayoutRefusal {
    let message = "This page is no longer in the graph. Reload to see the current one.";
    page_refusal(access, message)
}

/// The refusal of a grab of a node that is in another's hand (ADR-2169 item 15). It may be the
/// caller's own, in a headset or another window, so it does not say whose.
pub(crate) fn node_in_a_hand(access: &AccessLevel) -> LayoutRefusal {
    LayoutRefusal {
        requires: "free_node",
        ..page_refusal(
            access,
            "Someone is already holding this node. You can move it once they let go.",
        )
    }
}

/// The refusal of a write that names a page while the graph cannot be read, as during a long load.
pub(crate) fn graph_not_readable(access: &AccessLevel) -> LayoutRefusal {
    page_refusal(
        access,
        "The server is busy with the graph. Try again in a moment.",
    )
}

fn page_refusal(access: &AccessLevel, message: &str) -> LayoutRefusal {
    let admin = access.has_permission(&AccessLevel::PowerUser);
    LayoutRefusal {
        role: if admin { "admin" } else { "editor" },
        requires: "page_in_graph",
        message: message.to_string(),
    }
}

/// The refusal due to a caller who may not move nodes, or, when `pin`, may not
/// pin them; `None` when they may. Both need the Editor role, and a server that
/// is not held read-only (`PUBLIC_DEMO`), as every write under `/api` does.
pub(crate) fn layout_refusal(
    pubkey: Option<&str>,
    access: &AccessLevel,
    pin: bool,
    read_only_demo: bool,
) -> Option<LayoutRefusal> {
    let allowed = may_write_graph(pubkey, access);
    if allowed && !read_only_demo {
        return None;
    }
    let (role, have) = if pubkey.is_none() {
        ("none", "You are not signed in.")
    } else if allowed {
        let admin = access.has_permission(&AccessLevel::PowerUser);
        (if admin { "admin" } else { "editor" }, "")
    } else {
        ("viewer", "Your role is Viewer.")
    };
    let need = if pin { "Pinning" } else { "Moving" };
    if read_only_demo {
        return Some(LayoutRefusal {
            role,
            requires: "writable_server",
            message: format!("This is a read-only demo. {need} nodes is switched off."),
        });
    }
    Some(LayoutRefusal {
        role,
        requires: "editor",
        message: format!(
            "{have} {need} nodes needs the Editor role. An administrator can grant it."
        ),
    })
}

/// May this socket identity change shared layout (drag, pin or unpin)? The REST rule for
/// any mutation under `/api` (`RbacGate`: `WriteGraph`, so Editor or above).
pub(crate) fn may_write_graph(pubkey: Option<&str>, access: &AccessLevel) -> bool {
    pubkey.is_some() && access.has_permission(&AccessLevel::WriteGraph)
}

/// What this socket identity may be sent of a restricted broadcast. The rule
/// is the REST one (`PowerUser` or above), read from the server-side level.
pub(crate) fn read_access(access: &AccessLevel, dev_asserted: bool) -> SessionReadAccess {
    if !access.has_permission(&AccessLevel::PowerUser) {
        SessionReadAccess::General
    } else if dev_asserted {
        SessionReadAccess::DevAsserted
    } else {
        SessionReadAccess::PowerUser
    }
}

#[cfg(test)]
mod tests {
    //! Every carrier against the same table of cases: no credential, expired,
    //! wrong key, replayed, a valid Viewer and a valid power user.
    use super::*;
    use crate::models::rbac::UserRole;
    use crate::utils::nip98::{generate_nip98_token, Nip98Config};
    use base64::Engine as _;
    use nostr_sdk::prelude::{EventBuilder, Keys, Kind, Tag, TagKind, Timestamp};

    const URL: &str = "http://vc.test/wss";

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Case {
        NoCredential,
        Expired,
        WrongKey,
        Replayed,
        ValidViewer,
        ValidPowerUser,
    }

    #[derive(Debug, PartialEq, Eq)]
    enum Outcome {
        /// No credential on this carrier: the upgrade refuses (release), the
        /// frame is answered with an error and changes nothing.
        Absent,
        Refused,
        Admitted {
            power: bool,
            may_write: bool,
        },
    }

    const CASES: [(Case, Outcome); 6] = [
        (Case::NoCredential, Outcome::Absent),
        (Case::Expired, Outcome::Refused),
        (Case::WrongKey, Outcome::Refused),
        (Case::Replayed, Outcome::Refused),
        (
            Case::ValidViewer,
            Outcome::Admitted {
                power: false,
                may_write: false,
            },
        ),
        (
            Case::ValidPowerUser,
            Outcome::Admitted {
                power: true,
                may_write: true,
            },
        ),
    ];

    /// A NIP-98 `Nostr <base64>` value signed by `keys` for `GET URL`.
    fn nip98(keys: &Keys) -> String {
        let token = generate_nip98_token(
            keys,
            &Nip98Config {
                url: URL.into(),
                method: "GET".into(),
                body: None,
            },
        )
        .unwrap();
        format!("Nostr {token}")
    }

    /// A NIP-98 event for `GET URL` signed 10 minutes ago.
    fn nip98_expired(keys: &Keys) -> String {
        let event = EventBuilder::new(Kind::HttpAuth, "")
            .tags([
                Tag::custom(TagKind::Custom("u".into()), [URL]),
                Tag::custom(TagKind::Custom("method".into()), ["GET"]),
            ])
            .custom_created_at(Timestamp::from(Timestamp::now().as_u64() - 600))
            .sign_with_keys(keys)
            .unwrap();
        let b64 = base64::engine::general_purpose::STANDARD
            .encode(serde_json::to_string(&event).unwrap());
        format!("Nostr {b64}")
    }

    /// A NIP-98 event whose `pubkey` claims `claimed` but is signed by `signer`.
    fn nip98_wrong_key(signer: &Keys, claimed: &Keys) -> String {
        let good = nip98(signer);
        let b64 = good.strip_prefix("Nostr ").unwrap();
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap();
        let mut v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        v["pubkey"] = serde_json::json!(claimed.public_key().to_hex());
        format!(
            "Nostr {}",
            base64::engine::general_purpose::STANDARD.encode(v.to_string())
        )
    }

    /// The carrier's transport form of a NIP-98 value: the base64url
    /// subprotocol for the upgrade, the base64 `event` field for the frame.
    fn as_subprotocol(header: &str) -> String {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(header.strip_prefix("Nostr ").unwrap())
            .unwrap();
        format!(
            "nostr.{}, visionclaw",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw)
        )
    }

    struct World {
        nostr: NostrService,
        roles: crate::services::role_store::RoleStore,
        viewer: Keys,
        power: Keys,
        viewer_token: String,
        power_token: String,
    }

    /// A NostrService with one power user and one Viewer, both with live
    /// legacy sessions, and the process role store holding their roles.
    async fn world() -> World {
        let viewer = Keys::generate();
        let power = Keys::generate();
        let nostr = NostrService::new()
            .with_power_users(vec![power.public_key().to_hex()])
            .with_legacy_sessions(true);
        let mut tokens = Vec::new();
        for k in [&viewer, &power] {
            let user = nostr
                .create_user_for_test(&k.public_key().to_hex())
                .await
                .unwrap();
            tokens.push(user.session_token.expect("legacy sessions are on"));
        }
        let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
        let roles = crate::services::role_store::RoleStore::new(std::sync::Arc::new(conn))
            .await
            .unwrap();
        roles
            .set(&viewer.public_key().to_hex(), UserRole::Viewer, None)
            .await
            .unwrap();
        World {
            nostr,
            roles,
            viewer,
            power,
            viewer_token: tokens.remove(0),
            power_token: tokens.remove(0),
        }
    }

    /// Build the credential `case` presents on `carrier`, run the carrier's
    /// extraction and the shared check, and report the outcome.
    async fn run(w: &World, carrier: WsCarrier, case: Case) -> Outcome {
        let pk = |k: &Keys| k.public_key().to_hex();
        // The NIP-98 value and the session token each case presents.
        let (nip98_value, token, claimed) = match case {
            Case::NoCredential => (None, None, None),
            Case::Expired => {
                // A real session token, aged past AUTH_TOKEN_EXPIRY.
                let lifetime = w.nostr.token_expiry_for_test();
                w.nostr
                    .age_session_for_test(&pk(&w.power), lifetime + 60)
                    .await;
                (
                    Some(nip98_expired(&w.power)),
                    Some(w.power_token.clone()),
                    Some(pk(&w.power)),
                )
            }
            // NIP-98: an event claiming the power user's key, signed by the
            // Viewer's. A bare session token names no key, so on the upgrade
            // its wrong-key case is a token this server never issued; on the
            // frame it is the Viewer's real token claiming the power user.
            Case::WrongKey => (
                Some(nip98_wrong_key(&w.viewer, &w.power)),
                Some(match carrier {
                    WsCarrier::AuthenticateToken => w.viewer_token.clone(),
                    _ => "a-token-this-server-never-issued".to_string(),
                }),
                Some(pk(&w.power)),
            ),
            Case::Replayed => {
                let once = nip98(&w.power);
                verify_with_roles(
                    Some(&w.nostr),
                    &WsCredential::Nip98(once.clone()),
                    URL,
                    Some(&w.roles),
                )
                .await
                .expect("first use is admitted");
                // A session token is a bearer credential with no nonce: the
                // replay case for it is the token presented after logout.
                w.nostr.logout(&pk(&w.power)).await.unwrap();
                (Some(once), Some(w.power_token.clone()), Some(pk(&w.power)))
            }
            Case::ValidViewer => (
                Some(nip98(&w.viewer)),
                Some(w.viewer_token.clone()),
                Some(pk(&w.viewer)),
            ),
            Case::ValidPowerUser => (
                Some(nip98(&w.power)),
                Some(w.power_token.clone()),
                Some(pk(&w.power)),
            ),
        };

        let extracted = match carrier {
            WsCarrier::SignedSubprotocol | WsCarrier::BearerHeader | WsCarrier::SignedHeader => {
                let mut req = actix_web::test::TestRequest::get().uri("/wss");
                match (carrier, &nip98_value, &token) {
                    (WsCarrier::SignedSubprotocol, Some(h), _) => {
                        req = req.insert_header(("Sec-WebSocket-Protocol", as_subprotocol(h)));
                    }
                    (WsCarrier::BearerHeader, _, Some(t)) => {
                        req = req.insert_header(("Authorization", format!("Bearer {t}")));
                    }
                    (WsCarrier::SignedHeader, Some(h), _) => {
                        req = req.insert_header(("Authorization", h.clone()));
                    }
                    _ => {}
                }
                upgrade_credential(&req.to_http_request()).expect("well-formed")
            }
            WsCarrier::AuthenticateEvent => frame_credential(&match &nip98_value {
                Some(h) => {
                    serde_json::json!({"type": "authenticate", "event": h.strip_prefix("Nostr ").unwrap()})
                }
                None => serde_json::json!({"type": "authenticate"}),
            }),
            WsCarrier::AuthenticateToken => frame_credential(&match (&token, &claimed) {
                (Some(t), Some(p)) => {
                    serde_json::json!({"type": "authenticate", "token": t, "pubkey": p})
                }
                _ => serde_json::json!({"type": "authenticate"}),
            }),
        };
        let Some((found, credential)) = extracted else {
            return Outcome::Absent;
        };
        assert_eq!(found, carrier, "{case:?} was read from the wrong carrier");
        match verify_with_roles(Some(&w.nostr), &credential, URL, Some(&w.roles)).await {
            Ok(id) => Outcome::Admitted {
                power: id.is_power_user,
                may_write: may_write_graph(Some(&id.pubkey), &id.access),
            },
            Err(_) => Outcome::Refused,
        }
    }

    async fn check_carrier(carrier: WsCarrier) {
        for (case, expected) in CASES {
            // A fresh world per case: the replay and logout cases spend state.
            let w = world().await;
            assert_eq!(
                run(&w, carrier, case).await,
                expected,
                "{carrier:?} / {case:?}"
            );
        }
    }

    #[actix_web::test]
    async fn signed_subprotocol_carrier_follows_the_table() {
        check_carrier(WsCarrier::SignedSubprotocol).await;
    }

    #[actix_web::test]
    async fn bearer_header_carrier_follows_the_table() {
        check_carrier(WsCarrier::BearerHeader).await;
    }

    #[actix_web::test]
    async fn signed_header_carrier_follows_the_table() {
        check_carrier(WsCarrier::SignedHeader).await;
    }

    #[actix_web::test]
    async fn authenticate_event_frame_follows_the_table() {
        check_carrier(WsCarrier::AuthenticateEvent).await;
    }

    #[actix_web::test]
    async fn authenticate_token_frame_follows_the_table() {
        check_carrier(WsCarrier::AuthenticateToken).await;
    }

    /// The role store, not the static flag, decides what the socket may do:
    /// a configured power user demoted to Viewer may no longer drag or pin, and
    /// an Editor on no list may do both (as on REST).
    #[actix_web::test]
    async fn the_role_store_decides_socket_writes() {
        let w = world().await;
        let store = &w.roles;
        store
            .set(&w.power.public_key().to_hex(), UserRole::Viewer, None)
            .await
            .unwrap();
        let id = verify_with_roles(
            Some(&w.nostr),
            &WsCredential::Nip98(nip98(&w.power)),
            URL,
            Some(store),
        )
        .await
        .unwrap();
        assert!(id.is_power_user, "the static flag is unchanged");
        assert!(!may_write_graph(Some(&id.pubkey), &id.access));

        let editor = Keys::generate();
        w.nostr
            .create_user_for_test(&editor.public_key().to_hex())
            .await
            .unwrap();
        store
            .set(&editor.public_key().to_hex(), UserRole::Editor, None)
            .await
            .unwrap();
        let id = verify_with_roles(
            Some(&w.nostr),
            &WsCredential::Nip98(nip98(&editor)),
            URL,
            Some(store),
        )
        .await
        .unwrap();
        assert!(may_write_graph(Some(&id.pubkey), &id.access));
    }

    /// A refusal names the role the caller has and the one thing to ask for.
    #[test]
    fn a_layout_refusal_names_the_role_and_what_is_missing() {
        use AccessLevel::{Admin, Authenticated, ReadOnly};
        let key = Some("key");
        for (who, level, want) in [
            (None, ReadOnly, Some(("none", "editor"))),
            // An anonymous socket has no right to a level it may carry.
            (None, Admin, Some(("none", "editor"))),
            (key, ReadOnly, Some(("viewer", "editor"))),
            (key, Authenticated, None),
            (key, Admin, None),
        ] {
            for (pin, verb) in [(false, "Moving nodes"), (true, "Pinning nodes")] {
                let got = layout_refusal(who, &level, pin, false);
                let named = got.as_ref().map(|r| (r.role, r.requires));
                assert_eq!(named, want, "{who:?} {level:?} pin={pin}");
                assert!(got.is_none_or(|r| r.message.contains(verb)));
                // A read-only demo refuses every role.
                let demo = layout_refusal(who, &level, pin, true).expect("refused");
                assert_eq!(demo.requires, "writable_server", "{who:?} {level:?}");
                assert!(demo.message.contains(verb), "{}", demo.message);
            }
        }
    }

    #[actix_web::test]
    async fn no_service_means_no_identity() {
        let keys = Keys::generate();
        assert_eq!(
            verify(None, &WsCredential::Nip98(nip98(&keys)), URL).await,
            Err(WsAuthError::Unavailable)
        );
    }

    #[test]
    fn a_malformed_signed_subprotocol_is_refused_not_ignored() {
        let req = actix_web::test::TestRequest::get()
            .insert_header(("Sec-WebSocket-Protocol", "nostr.!!!, visionclaw"))
            .to_http_request();
        assert!(upgrade_credential(&req).is_err());
    }

    #[test]
    fn the_signed_subprotocol_wins_over_a_bearer_token() {
        let keys = Keys::generate();
        let req = actix_web::test::TestRequest::get()
            .insert_header(("Sec-WebSocket-Protocol", as_subprotocol(&nip98(&keys))))
            .insert_header(("Authorization", "Bearer some-token"))
            .to_http_request();
        let (carrier, _) = upgrade_credential(&req).unwrap().unwrap();
        assert_eq!(carrier, WsCarrier::SignedSubprotocol);
    }

    /// Restricted broadcasts follow the server-side level, and the development
    /// token is told apart from a proven identity.
    #[test]
    fn read_access_follows_the_server_side_level() {
        use SessionReadAccess::{DevAsserted, General, PowerUser};
        for (level, dev, want) in [
            (AccessLevel::ReadOnly, false, General),
            (AccessLevel::Authenticated, false, General),
            (AccessLevel::WriteGraph, false, General),
            (AccessLevel::WriteSettings, false, General),
            (AccessLevel::PowerUser, false, PowerUser),
            (AccessLevel::Admin, false, PowerUser),
            (AccessLevel::Admin, true, DevAsserted),
            (AccessLevel::ReadOnly, true, General),
        ] {
            assert_eq!(read_access(&level, dev), want, "{level:?} dev={dev}");
        }
    }
}
