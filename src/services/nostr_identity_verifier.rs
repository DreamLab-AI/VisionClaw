//! Nostr-backed [`IdentityVerifier`]: who signs in to a presence room (ADR-2264).
//!
//! The proof is a NIP-98 event, checked by the validator every other signed request goes through
//! ([`crate::utils::nip98`]: kind, age, address, method, id, signature, single use). On top of
//! that its tags must name the room and the challenge this connection was given.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use nostr_sdk::{Event, JsonUtil};
use tracing::warn;

use visionclaw_xr_presence::{
    error::SignInError,
    ports::{IdentityVerifier, RoomSignIn, CHALLENGE_TAG, ROOM_TAG},
    types::{Did, RoomId},
};

use crate::utils::nip98::{validate_nip98_token_bound, BodyBinding, Nip98ValidationError};

#[derive(Debug, Default, Clone)]
pub struct NostrIdentityVerifier;

impl NostrIdentityVerifier {
    pub fn new() -> Self {
        Self
    }
}

impl IdentityVerifier for NostrIdentityVerifier {
    fn verify_sign_in(&self, sign_in: &RoomSignIn<'_>) -> Result<Did, SignInError> {
        let checked = validate_nip98_token_bound(
            sign_in.event,
            sign_in.address,
            "GET",
            None,
            BodyBinding::NoBody,
        )
        .map_err(refusal)?;
        // A browser session key (ADR-2205) speaks for somebody else, and is not looked up here.
        if checked.session_principal.is_some() {
            return Err(SignInError::Malformed);
        }
        // The validator verified the signature over exactly these tags.
        let event = BASE64
            .decode(sign_in.event)
            .ok()
            .and_then(|json| Event::from_json(json).ok())
            .ok_or(SignInError::Malformed)?;
        // The validator reads the last of each; a signer or a proxy might read the first.
        only_tag(&event, "u")?;
        only_tag(&event, "method")?;
        if only_tag(&event, CHALLENGE_TAG)? != sign_in.challenge {
            return Err(SignInError::OtherChallenge);
        }
        if RoomId::parse(only_tag(&event, ROOM_TAG)?).as_ref() != Ok(sign_in.room) {
            return Err(SignInError::OtherRoom);
        }
        Did::parse(format!("did:nostr:{}", checked.pubkey)).map_err(|_| SignInError::Malformed)
    }
}

/// The value of the tag `name`, of which there must be one and no more: two would let signer and
/// server read different ones.
fn only_tag<'a>(event: &'a Event, name: &str) -> Result<&'a str, SignInError> {
    let mut found = event
        .tags
        .iter()
        .map(|tag| tag.as_slice())
        .filter(|tag| tag.first().is_some_and(|first| first == name));
    match (found.next(), found.next()) {
        (Some([_, value]), None) => Ok(value),
        _ => Err(SignInError::Malformed),
    }
}

fn refusal(why: Nip98ValidationError) -> SignInError {
    use Nip98ValidationError as E;
    match why {
        E::UrlMismatch { expected, actual } => {
            // For the operator. The sender chose `actual`, so it is cut short and escaped.
            let actual: String = actual.chars().take(200).collect();
            warn!(
                "a room sign-in is for {actual:?}, and is checked here against {expected:?}; \
                 if the first is this server too, add its origin to VISIONCLAW_PUBLIC_ORIGINS"
            );
            SignInError::OtherAddress
        }
        E::TokenExpired(_) | E::TokenFromFuture(_) => SignInError::NotNow,
        E::TokenReplayed => SignInError::Used,
        E::InvalidSignature | E::VerificationFailed(_) => SignInError::BadSignature,
        E::ReplayCacheFull | E::PubkeyAdmissionExceeded => SignInError::Busy,
        E::InvalidBase64
        | E::InvalidUtf8
        | E::InvalidJson(_)
        | E::InvalidKind(_)
        | E::MissingTag(_)
        | E::MethodMismatch { .. }
        | E::PayloadHashMismatch
        | E::PayloadHashMissing
        | E::UnexpectedPayloadHash => SignInError::Malformed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr_sdk::{EventBuilder, Keys, Kind, Tag, Timestamp};

    const ADDRESS: &str = "https://kg.example/ws/presence";
    const ROOM: &str = "urn:visionclaw:room:sha256-12-deadbeefcafe";
    const CHALLENGE: &str = "0707070707070707070707070707070707070707070707070707070707070707";

    fn good() -> Vec<Vec<&'static str>> {
        vec![
            vec!["u", ADDRESS],
            vec!["method", "GET"],
            vec!["room", ROOM],
            vec!["challenge", CHALLENGE],
        ]
    }

    fn signed(keys: &Keys, kind: u16, tags: Vec<Vec<&str>>, age: i64) -> String {
        let at = Timestamp::now().as_u64() as i64 - age;
        let event = EventBuilder::new(Kind::Custom(kind), "")
            .tags(tags.into_iter().map(|t| Tag::parse(t).unwrap()))
            .custom_created_at(Timestamp::from(at as u64))
            .sign_with_keys(keys)
            .unwrap();
        BASE64.encode(event.as_json())
    }

    fn verdict(event: &str) -> Result<Did, SignInError> {
        NostrIdentityVerifier::new().verify_sign_in(&RoomSignIn {
            event,
            address: ADDRESS,
            room: &RoomId::parse(ROOM).unwrap(),
            challenge: CHALLENGE,
        })
    }

    /// The good tags with one replaced, or left out.
    fn but(name: &'static str, value: Option<&'static str>) -> Vec<Vec<&'static str>> {
        let mut tags = good();
        tags.retain(|t| t[0] != name);
        tags.extend(value.map(|v| vec![name, v]));
        tags
    }

    #[test]
    fn a_sign_in_made_for_here_and_now_proves_its_signer_once() {
        let keys = Keys::generate();
        let event = signed(&keys, 27235, good(), 0);
        let who = verdict(&event).unwrap();
        assert_eq!(who.pubkey_hex(), keys.public_key().to_hex());
        assert_eq!(verdict(&event), Err(SignInError::Used));
    }

    #[test]
    fn a_sign_in_for_anything_else_is_refused_and_says_why() {
        use SignInError::*;
        const ELSEWHERE: &str = "https://evil.example/ws/presence";
        const OTHER_ROOM: &str = "urn:visionclaw:room:sha256-12-aaaaaaaaaaaa";
        let twice = |name, value| [good(), vec![vec![name, value]]].concat();
        for (what, kind, tags, age, why) in [
            ("address", 27235, but("u", Some(ELSEWHERE)), 0, OtherAddress),
            (
                "route",
                27235,
                but("u", Some("https://kg.example/wss")),
                0,
                OtherAddress,
            ),
            (
                "plain",
                27235,
                but("u", Some("http://kg.example/ws/presence")),
                0,
                OtherAddress,
            ),
            ("no address", 27235, but("u", None), 0, Malformed),
            ("room", 27235, but("room", Some(OTHER_ROOM)), 0, OtherRoom),
            ("no room", 27235, but("room", None), 0, Malformed),
            (
                "two addresses",
                27235,
                [vec![vec!["u", ELSEWHERE]], good()].concat(),
                0,
                Malformed,
            ),
            (
                "two methods",
                27235,
                [vec![vec!["method", "POST"]], good()].concat(),
                0,
                Malformed,
            ),
            // Signed for a request with a body, which a sign-in is not.
            ("body", 27235, twice("payload", "ab"), 0, Malformed),
            ("two rooms", 27235, twice("room", OTHER_ROOM), 0, Malformed),
            (
                "challenge",
                27235,
                but("challenge", Some("00")),
                0,
                OtherChallenge,
            ),
            ("no challenge", 27235, but("challenge", None), 0, Malformed),
            (
                "two challenges",
                27235,
                twice("challenge", "00"),
                0,
                Malformed,
            ),
            ("method", 27235, but("method", Some("POST")), 0, Malformed),
            ("kind", 22242, good(), 0, Malformed),
            ("old", 27235, good(), 120, NotNow),
            ("early", 27235, good(), -120, NotNow),
            ("session key", 27235, twice("session", "ab"), 0, Malformed),
        ] {
            let event = signed(&Keys::generate(), kind, tags, age);
            assert_eq!(verdict(&event), Err(why), "{what}");
        }
        assert_eq!(verdict("nonsense"), Err(Malformed));
    }

    #[test]
    fn nobody_signs_in_as_somebody_else() {
        let event = signed(&Keys::generate(), 27235, good(), 0);
        let mut forged: serde_json::Value =
            serde_json::from_slice(&BASE64.decode(event).unwrap()).unwrap();
        forged["pubkey"] = Keys::generate().public_key().to_hex().into();
        assert_eq!(
            verdict(&BASE64.encode(forged.to_string())),
            Err(SignInError::BadSignature)
        );
    }

    /// A close frame carries at most 123 bytes of reason.
    #[test]
    fn every_reason_fits_a_close_frame() {
        use SignInError::*;
        for why in [
            OtherAddress,
            OtherRoom,
            OtherChallenge,
            NotNow,
            Used,
            BadSignature,
            Malformed,
            Busy,
            TooLate,
            NotThisMachine,
            OtherLocalPort,
        ] {
            assert!(why.to_string().len() <= 123, "{why}");
        }
    }
}
