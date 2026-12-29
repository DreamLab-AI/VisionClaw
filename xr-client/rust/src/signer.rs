//! The headset's Nostr identity: a [`Signer`] of NIP-98 events and of the confirmations of
//! spoken tasks (ADR-2262), and of nothing else.
//!
//! Each names the server it is for, as this headset dialled it: HTTP requests, the graph socket,
//! and the sign-in to a presence room, which names the room and the server's challenge as well
//! (ADR-2264). A bare challenge is never signed, because a dishonest server could have it from
//! another one.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use nostr::{Event, EventId, Kind, PublicKey, Tag, Tags, Timestamp};
use secp256k1::schnorr::Signature;
use secp256k1::{Keypair, Message, Secp256k1, SecretKey};
use sha2::{Digest, Sha256};

use visionclaw_xr_presence::ports::{CHALLENGE_TAG, ROOM_TAG};
use visionclaw_xr_presence::{Did, RoomId};

use crate::ports::{Signer, SignerError};

#[cfg(not(test))]
use godot::prelude::*;

/// @ontology urn:ngm:class:bip-340
pub struct NostrSigner {
    secp: Secp256k1<secp256k1::All>,
    keypair: Keypair,
    pubkey_hex: String,
    did: Did,
}

impl NostrSigner {
    /// Build from a 32-byte secret key in lowercase hex (64 chars).
    pub fn from_secret_hex(secret_hex: &str) -> Result<Self, SignerError> {
        let secp = Secp256k1::new();
        // One fixed text: a decoder's own message quotes a character of the key and says where.
        let unreadable = || SignerError::Sign(NOT_A_KEY.into());
        let bytes = hex::decode(secret_hex.trim()).map_err(|_| unreadable())?;
        let sk = SecretKey::from_slice(&bytes).map_err(|_| unreadable())?;
        let keypair = Keypair::from_secret_key(&secp, &sk);
        let (xonly, _parity) = keypair.x_only_public_key();
        let pubkey_hex = hex::encode(xonly.serialize());
        let did = Did::parse(format!("did:nostr:{pubkey_hex}"))
            .map_err(|e| SignerError::Sign(format!("did parse: {e}")))?;
        Ok(Self {
            secp,
            keypair,
            pubkey_hex,
            did,
        })
    }

    /// Generate a fresh random keypair.
    pub fn generate() -> Self {
        let secp = Secp256k1::new();
        let (sk, _pk) = secp.generate_keypair(&mut secp256k1::rand::thread_rng());
        Self::from_secret_hex(&hex::encode(sk.secret_bytes()))
            .expect("freshly generated secret key is always valid")
    }

    /// 32-byte secret in lowercase hex — persist this to reuse the identity.
    pub fn secret_hex(&self) -> String {
        hex::encode(self.keypair.secret_bytes())
    }

    /// The secret kept in `path`, or a new one written there the first time. The file is
    /// readable by its owner only. A file that is there but holds no key is an error and is
    /// left alone, because replacing it would change who this device is.
    pub fn load_or_create(path: &std::path::Path) -> Result<Self, SignerError> {
        use std::io::Write;
        let failed = |e: std::io::Error| SignerError::Sign(format!("device key file: {e}"));
        match std::fs::read_to_string(path) {
            Ok(kept) => return Self::from_secret_hex(&kept),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(failed(e)),
        }
        let fresh = Self::generate();
        // Written beside and renamed, so an app killed here leaves no half-written key.
        let part = path.with_extension("part");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&part).map_err(failed)?;
        file.write_all(fresh.secret_hex().as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| std::fs::rename(&part, path))
            .map_err(failed)?;
        Ok(fresh)
    }

    /// Build a NIP-98 HTTP-auth event (kind 27235) for `url`/`method`, signed
    /// with this identity, and return its standard-alphabet base64 encoding.
    /// Both the WebSocket envelope and the HTTP `Authorization` header wrap this
    /// same signed event, so the two auth paths interop byte-for-byte with the
    /// server's `verify_nip98_auth` decoder.
    fn nip98_event_b64(&self, url: &str, method: &str, body: Option<&str>) -> String {
        // NIP-98 events are single use. Reconnects within one clock second
        // must not mint the same deterministic event id for the same URL.
        use secp256k1::rand::RngCore;
        let mut nonce = [0u8; 16];
        secp256k1::rand::thread_rng().fill_bytes(&mut nonce);
        let nonce = hex::encode(nonce);
        let payload = body.map(|body| hex::encode(Sha256::digest(body.as_bytes())));
        let mut more = vec![["nonce", nonce.as_str()]];
        more.extend(payload.iter().map(|hash| ["payload", hash.as_str()]));
        self.nip98_event_with(url, method, &more)
    }

    /// The event for `GET url` that answers `challenge`, which makes it good for one connection.
    pub fn nip98_answer(&self, url: &str, challenge: &[u8; 32]) -> String {
        self.nip98_event_with(url, "GET", &[[CHALLENGE_TAG, &hex::encode(challenge)]])
    }

    /// The event with `more` tags after the two that NIP-98 asks for.
    fn nip98_event_with(&self, url: &str, method: &str, more: &[[&str; 2]]) -> String {
        let tags = [&[["u", url], ["method", method]], more].concat();
        let event = self.event(NIP98_HTTP_AUTH_KIND, &tags);
        BASE64.encode(event.to_string())
    }

    /// Confirms a task for the server at `url`: `shown` is all that the card says. Of a kind
    /// of its own, so that it is no sign-in, and no sign-in is one.
    pub fn task_confirmation(&self, url: &str, shown: &[[&str; 2]]) -> serde_json::Value {
        self.event(TASK_CONFIRMATION_KIND, &[&[["u", url]], shown].concat())
    }

    /// A signed event without content.
    fn event(&self, kind: u32, tags: &[[&str; 2]]) -> serde_json::Value {
        let created_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.event_at(kind, tags, created_at)
    }

    // The event id (NIP-01's serialisation and its hash) and the event itself are the `nostr`
    // crate's, which the server verifies with. The signature takes no auxiliary randomness, and
    // the JSON is written through a `Value`, whose keys are in order of name.
    fn event_at(&self, kind: u32, tags: &[[&str; 2]], created_at: u64) -> serde_json::Value {
        let kind = Kind::from_u16(kind as u16);
        let created_at = Timestamp::from(created_at);
        let tags = Tags::from_list(
            tags.iter()
                .map(|tag| Tag::parse(*tag).expect("two words"))
                .collect(),
        );
        let pubkey = PublicKey::from_slice(&self.keypair.x_only_public_key().0.serialize())
            .expect("a key pair has a public key");
        let id = EventId::new(&pubkey, &created_at, &kind, &tags, "");
        let message = Message::from_digest(id.to_bytes());
        let sig: Signature = self.secp.sign_schnorr_no_aux_rand(&message, &self.keypair);
        let event = Event::new(id, pubkey, created_at, kind, tags, "", sig);
        serde_json::to_value(event).expect("an event is JSON")
    }

    /// Build a NIP-98 HTTP-auth event and wrap it in the server's WebSocket
    /// `{"type":"authenticate","event":"<base64(event)>"}` envelope. Unlocks
    /// mutating `/wss` messages (node drag/pin) for this session.
    pub fn nip98_authenticate_json(&self, url: &str, method: &str) -> String {
        let event_b64 = self.nip98_event_b64(url, method, None);
        serde_json::json!({ "type": "authenticate", "event": event_b64 }).to_string()
    }

    /// Build the `Authorization` header value for a NIP-98-authenticated HTTP
    /// request to `url` with `method`. The `Nostr ` scheme prefix is exactly
    /// what the server's `auth_extractor` matches (`auth_extractor.rs:109`), so
    /// the Godot intervention POST authenticates against the same power-user
    /// gate the desktop control centre uses. `method` must be upper-case
    /// (`POST`) and `url` the fully-qualified request URL the server will
    /// reconstruct, or the NIP-98 `u`/`method` tag check fails.
    ///
    /// Unless `method` only reads, the event names the SHA-256 of `body`, an empty one too, so
    /// that the server refuses another body under this signature (ADR-2002).
    pub fn nip98_http_authorization(&self, url: &str, method: &str, body: &str) -> String {
        let body = (!matches!(method, "GET" | "HEAD")).then_some(body);
        format!("Nostr {}", self.nip98_event_b64(url, method, body))
    }
}

/// All that is said of a key that cannot be read.
const NOT_A_KEY: &str = "the key is not a valid secret key";
/// NIP-98 HTTP-auth event kind.
const NIP98_HTTP_AUTH_KIND: u32 = 27_235;
/// The server's `KIND_TASK_CONFIRMATION`.
const TASK_CONFIRMATION_KIND: u32 = 27_262;

impl Signer for NostrSigner {
    fn pubkey_hex(&self) -> String {
        self.pubkey_hex.clone()
    }

    fn sign_room_entry(
        &self,
        address: &str,
        room: &RoomId,
        challenge: &[u8; 32],
    ) -> Result<String, SignerError> {
        let challenge = hex::encode(challenge);
        let names = [[ROOM_TAG, room.as_str()], [CHALLENGE_TAG, &challenge]];
        Ok(self.nip98_event_with(address, "GET", &names))
    }

    fn did(&self) -> Result<Did, SignerError> {
        Ok(self.did.clone())
    }
}

// --- Godot node --------------------------------------------------------------

/// GDScript-facing Nostr HTTP authenticator. Holds the session identity and
/// mints per-request NIP-98 `Authorization` headers so the in-headset
/// intervention panel can POST a signed broker decision to the same
/// power-user-gated `/api/broker/cases/{id}/decide` route the desktop control
/// centre uses (PRD-023 WP-9 M2 / COM-18). The secret key never crosses the
/// GDExtension boundary — only signed, single-use headers do.
#[cfg(not(test))]
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct NostrAuth {
    signer: NostrSigner,
    base: Base<RefCounted>,
}

#[cfg(not(test))]
#[godot_api]
impl NostrAuth {
    /// Build from a 32-byte secret in lowercase hex; `null` without a key that can be read.
    /// Nothing is ever signed with a key made up for the occasion. Reuse the secret the graph
    /// socket signs in with, so that a decision is attributed to one identity.
    #[func]
    fn create(secret_hex: GString) -> Option<Gd<Self>> {
        let signer = NostrSigner::from_secret_hex(&secret_hex.to_string()).ok()?;
        Some(Gd::from_init_fn(|base| Self { signer, base }))
    }

    /// Whether `secret_hex` is a key that signs.
    #[func]
    fn is_key(secret_hex: GString) -> bool {
        NostrSigner::from_secret_hex(&secret_hex.to_string()).is_ok()
    }

    /// This device's own secret, kept in the app's private file `path` and made there the
    /// first time ([`NostrSigner::load_or_create`]). Empty if it can be neither read nor made.
    #[func]
    fn device_secret(path: GString) -> GString {
        match NostrSigner::load_or_create(std::path::Path::new(&path.to_string())) {
            Ok(signer) => GString::from(signer.secret_hex()),
            Err(e) => {
                tracing::error!("no device key: {e}");
                GString::new()
            }
        }
    }

    /// The `Authorization` header value (`Nostr <base64(event)>`) for a NIP-98
    /// request to `url` with `method` (upper-case). `url` must be the
    /// fully-qualified request URL the server reconstructs, or the tag check
    /// fails server-side. `body` is the text sent with a write, exactly.
    #[func]
    fn nip98_header(&self, url: GString, method: GString, body: GString) -> GString {
        GString::from(self.signer.nip98_http_authorization(
            &url.to_string(),
            &method.to_string(),
            &body.to_string(),
        ))
    }

    /// This identity's x-only pubkey hex — the `broker_pubkey` attribution field
    /// on the decide body (HITL provenance, `enrichment_proposals_handler.rs`).
    #[func]
    fn pubkey_hex(&self) -> GString {
        GString::from(self.signer.pubkey_hex())
    }

    /// For the classes of this crate that send requests of their own.
    pub(crate) fn signer(&self) -> &NostrSigner {
        &self.signer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secp256k1::{XOnlyPublicKey, SECP256K1};

    #[test]
    fn an_unreadable_key_is_never_quoted() {
        let marker = "01".repeat(31) + "zq";
        for bad in [
            marker.as_str(),
            "abc",
            "",
            &"00".repeat(32),
            &"ff".repeat(32),
        ] {
            let said = NostrSigner::from_secret_hex(bad)
                .err()
                .expect("not a key")
                .to_string();
            assert!(said.ends_with(NOT_A_KEY), "{said}");
        }
    }

    #[test]
    fn a_device_key_is_made_once_and_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("device.key");
        let first = NostrSigner::load_or_create(&path).unwrap().secret_hex();
        assert_eq!(
            NostrSigner::load_or_create(&path).unwrap().secret_hex(),
            first
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::write(&path, "not a key").unwrap();
        assert!(NostrSigner::load_or_create(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not a key");
    }

    #[test]
    fn roundtrip_secret_hex_is_stable() {
        let s = NostrSigner::generate();
        let hex = s.secret_hex();
        let s2 = NostrSigner::from_secret_hex(&hex).unwrap();
        assert_eq!(s.pubkey_hex(), s2.pubkey_hex());
    }

    #[test]
    fn pubkey_is_64_hex_chars() {
        let s = NostrSigner::generate();
        assert_eq!(s.pubkey_hex().len(), 64);
        assert!(s.pubkey_hex().chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn did_matches_pubkey() {
        let s = NostrSigner::generate();
        let did = s.did().unwrap();
        assert_eq!(did.as_str(), format!("did:nostr:{}", s.pubkey_hex()));
    }

    #[test]
    fn a_task_confirmation_is_an_event_of_its_own_kind_over_the_card() {
        let signer = NostrSigner::generate();
        let at = "https://server.home:3001/ws/speech";
        let signed = signer.task_confirmation(at, &[["proposal", "p"], ["text", "say \"é\""]]);
        let event: nostr::Event = serde_json::from_value(signed).unwrap();
        event.verify().unwrap();
        assert_eq!(event.pubkey.to_hex(), signer.pubkey_hex());
        assert_eq!((event.kind.as_u16(), event.content.as_str()), (27_262, ""));
        let tags: Vec<_> = event.tags.iter().map(|t| t.as_slice().to_vec()).collect();
        assert_eq!(tags, [["u", at], ["proposal", "p"], ["text", "say \"é\""]]);
    }

    /// Under the crate the server verifies with: the event names the address, the room and the
    /// challenge it was given, and nothing else.
    #[test]
    fn a_room_entry_names_server_room_and_challenge() {
        use nostr::JsonUtil;

        let s = NostrSigner::generate();
        let address = "https://kg.example/ws/presence";
        let room = RoomId::parse("urn:visionclaw:room:sha256-12-deadbeefcafe").unwrap();
        let b64 = s.sign_room_entry(address, &room, &[7; 32]).unwrap();
        let event = nostr::Event::from_json(BASE64.decode(&b64).unwrap()).unwrap();
        event.verify().expect("id and Schnorr signature verify");
        assert_eq!(event.kind, nostr::Kind::HttpAuth);
        assert_eq!(event.pubkey.to_hex(), s.pubkey_hex());
        assert!(
            event
                .created_at
                .as_u64()
                .abs_diff(nostr::Timestamp::now().as_u64())
                < 5
        );
        let tags: Vec<Vec<String>> = event.tags.iter().map(|t| t.as_slice().to_vec()).collect();
        assert_eq!(
            tags,
            [
                ["u", address],
                ["method", "GET"],
                ["room", room.as_str()],
                ["challenge", &"07".repeat(32)],
            ]
        );
    }

    #[test]
    fn rejects_bad_secret_hex() {
        assert!(NostrSigner::from_secret_hex("nothex").is_err());
        assert!(NostrSigner::from_secret_hex("00").is_err());
    }

    fn base64_decode(s: &str) -> Vec<u8> {
        BASE64.decode(s).expect("standard base64")
    }

    #[test]
    fn nip98_event_is_well_formed_and_signature_verifies() {
        let s = NostrSigner::generate();
        let url = "ws://localhost:4000/wss?token=abc";
        let envelope = s.nip98_authenticate_json(url, "GET");

        let env: serde_json::Value = serde_json::from_str(&envelope).unwrap();
        assert_eq!(env["type"], "authenticate");
        let event_json = String::from_utf8(base64_decode(env["event"].as_str().unwrap())).unwrap();
        let event: serde_json::Value = serde_json::from_str(&event_json).unwrap();

        assert_eq!(event["kind"], 27235);
        assert_eq!(event["pubkey"].as_str().unwrap(), s.pubkey_hex());
        assert_eq!(event["tags"][0][0], "u");
        assert_eq!(event["tags"][0][1], url);
        assert_eq!(event["tags"][1][1], "GET");
        assert_eq!(event["content"], "");

        // Recompute the NIP-01 id preimage and confirm both the id and the
        // schnorr signature verify against the embedded pubkey.
        let preimage = serde_json::json!([
            0,
            event["pubkey"],
            event["created_at"],
            event["kind"],
            event["tags"],
            event["content"]
        ]);
        let id_bytes: [u8; 32] = Sha256::digest(preimage.to_string().as_bytes()).into();
        assert_eq!(hex::encode(id_bytes), event["id"].as_str().unwrap());

        let message = Message::from_digest(id_bytes);
        let xonly =
            XOnlyPublicKey::from_slice(&hex::decode(event["pubkey"].as_str().unwrap()).unwrap())
                .unwrap();
        let sig =
            Signature::from_slice(&hex::decode(event["sig"].as_str().unwrap()).unwrap()).unwrap();
        assert!(SECP256K1.verify_schnorr(&sig, &message, &xonly).is_ok());
    }

    #[test]
    fn repeated_upgrades_mint_distinct_single_use_events() {
        let signer = NostrSigner::generate();
        let first = signer.nip98_http_authorization("http://localhost/wss", "GET", "");
        let second = signer.nip98_http_authorization("http://localhost/wss", "GET", "");
        assert_ne!(
            first, second,
            "rapid reconnects must not replay an event id"
        );
    }

    #[test]
    fn http_authorization_carries_a_verifiable_nip98_event() {
        let s = NostrSigner::generate();
        let url = "http://localhost:4000/api/broker/cases/case-7/decide";
        let header = s.nip98_http_authorization(url, "POST", "{}");

        // The scheme prefix is exactly what auth_extractor.rs:109 matches.
        let b64 = header
            .strip_prefix("Nostr ")
            .expect("HTTP NIP-98 header must use the `Nostr ` scheme");

        let event_json = String::from_utf8(base64_decode(b64)).unwrap();
        let event: serde_json::Value = serde_json::from_str(&event_json).unwrap();
        assert_eq!(event["kind"], 27235);
        assert_eq!(event["pubkey"].as_str().unwrap(), s.pubkey_hex());
        assert_eq!(event["tags"][0][0], "u");
        assert_eq!(event["tags"][0][1], url);
        assert_eq!(event["tags"][1][1], "POST");

        // Same id + signature integrity the server enforces.
        let preimage = serde_json::json!([
            0,
            event["pubkey"],
            event["created_at"],
            event["kind"],
            event["tags"],
            event["content"]
        ]);
        let id_bytes: [u8; 32] = Sha256::digest(preimage.to_string().as_bytes()).into();
        assert_eq!(hex::encode(id_bytes), event["id"].as_str().unwrap());
        let message = Message::from_digest(id_bytes);
        let xonly =
            XOnlyPublicKey::from_slice(&hex::decode(event["pubkey"].as_str().unwrap()).unwrap())
                .unwrap();
        let sig =
            Signature::from_slice(&hex::decode(event["sig"].as_str().unwrap()).unwrap()).unwrap();
        assert!(SECP256K1.verify_schnorr(&sig, &message, &xonly).is_ok());
    }

    #[test]
    fn a_write_is_signed_for_its_body_and_a_read_for_none() {
        let s = NostrSigner::generate();
        let hash = |method: &str, body: &str| -> Vec<String> {
            let header = s.nip98_http_authorization("http://localhost/x", method, body);
            let json = base64_decode(header.strip_prefix("Nostr ").unwrap());
            let event: serde_json::Value = serde_json::from_slice(&json).unwrap();
            let tags = event["tags"].as_array().unwrap();
            let payloads = tags.iter().filter(|t| t[0] == "payload");
            payloads.map(|t| t[1].as_str().unwrap().into()).collect()
        };
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            // The published SHA-256 of "" and of "abc" (FIPS 180-4 examples).
            for (body, want) in [
                (
                    "",
                    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                ),
                (
                    "abc",
                    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                ),
            ] {
                assert_eq!(hash(method, body), [want], "{method} {body:?}");
            }
            assert_ne!(hash(method, "é"), hash(method, "e"));
            // All of a long one: NIST's million times "a".
            assert_eq!(
                hash(method, &"a".repeat(1_000_000)),
                ["cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"]
            );
        }
        assert!(hash("GET", "").is_empty());
        assert!(hash("HEAD", "").is_empty());
    }

    /// The server decodes the header with `nostr::Event::from_json` and checks
    /// it with `Event::verify` (`src/utils/nip98.rs`). Prove the headset's
    /// event passes that exact library, for the URL shapes the HUD signs: a
    /// LAN host with a non-default port and a query string with `&` and `,`.
    #[test]
    fn http_authorization_verifies_under_the_servers_nostr_crate() {
        use nostr::JsonUtil;

        let s = NostrSigner::generate();
        for (url, method) in [
            (
                "http://trust.lan:3001/api/settings/physics?graph=knowledge",
                "PUT",
            ),
            (
                "http://trust.lan:3001/api/graph/fold?level=2&pinned=a,b",
                "GET",
            ),
            ("https://visionclaw.example.org/api/layout/mode", "POST"),
        ] {
            let header = s.nip98_http_authorization(url, method, "");
            let b64 = header.strip_prefix("Nostr ").unwrap();
            let json = String::from_utf8(base64_decode(b64)).unwrap();
            let event = nostr::Event::from_json(&json).expect("server decoder parses the event");
            event.verify().expect("id and Schnorr signature verify");
            assert_eq!(event.kind, nostr::Kind::HttpAuth);
            assert_eq!(event.pubkey.to_hex(), s.pubkey_hex());
            let tags: Vec<Vec<String>> = event.tags.iter().map(|t| t.as_slice().to_vec()).collect();
            assert!(
                tags.contains(&vec!["u".to_string(), url.to_string()]),
                "{tags:?}"
            );
            assert!(
                tags.contains(&vec!["method".to_string(), method.to_string()]),
                "{tags:?}"
            );
        }
    }

    /// The bytes the headset puts on the wire for a fixed key and time: the JSON of the event,
    /// as serialised, and its base64. A change of library must not change one of them.
    #[test]
    fn a_fixed_key_and_time_give_these_bytes() {
        let s = NostrSigner::from_secret_hex(&"01".repeat(32)).unwrap();
        let tags = [
            ["u", "https://h.example/x?a=1&b=\"é\"\n"],
            ["method", "PUT"],
        ];
        let event = s.event_at(27_235, &tags, 1_700_000_000);
        let wire = concat!(
            r#"{"content":"","created_at":1700000000,"#,
            r#""id":"f75518fe422949a4ffa2678003060e333306da4bd26da14b0bbc8130dfc99311","#,
            r#""kind":27235,"#,
            r#""pubkey":"1b84c5567b126440995d3ed5aaba0565d71e1834604819ff9c17f5e9d5dd078f","#,
            r#""sig":"686846f32752d3877696ac357eec94bcf566324a29393408cfaf40ed8bc1e7c8"#,
            r#"70ec7f4477c585ffeb36b1bc63fecae0c42b2b8d4dfe8cc540524a7e638553cd","#,
            r#""tags":[["u","https://h.example/x?a=1&b=\"é\"\n"],["method","PUT"]]}"#
        );
        assert_eq!(event.to_string(), wire);
        assert_eq!(
            BASE64.encode(wire),
            concat!(
                "eyJjb250ZW50IjoiIiwiY3JlYXRlZF9hdCI6MTcwMDAwMDAwMCwiaWQiOiJmNzU1MThmZTQyMjk0",
                "OWE0ZmZhMjY3ODAwMzA2MGUzMzMzMDZkYTRiZDI2ZGExNGIwYmJjODEzMGRmYzk5MzExIiwia2lu",
                "ZCI6MjcyMzUsInB1YmtleSI6IjFiODRjNTU2N2IxMjY0NDA5OTVkM2VkNWFhYmEwNTY1ZDcxZTE4",
                "MzQ2MDQ4MTlmZjljMTdmNWU5ZDVkZDA3OGYiLCJzaWciOiI2ODY4NDZmMzI3NTJkMzg3NzY5NmFj",
                "MzU3ZWVjOTRiY2Y1NjYzMjRhMjkzOTM0MDhjZmFmNDBlZDhiYzFlN2M4NzBlYzdmNDQ3N2M1ODVm",
                "ZmViMzZiMWJjNjNmZWNhZTBjNDJiMmI4ZDRkZmU4Y2M1NDA1MjRhN2U2Mzg1NTNjZCIsInRhZ3Mi",
                "OltbInUiLCJodHRwczovL2guZXhhbXBsZS94P2E9MSZiPVwiw6lcIlxuIl0sWyJtZXRob2QiLCJQ",
                "VVQiXV19",
            )
        );
    }
}
