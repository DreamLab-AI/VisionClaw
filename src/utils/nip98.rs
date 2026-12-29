//! NIP-98 HTTP Authentication for Solid Server Integration
//!
//! Generates Nostr events for HTTP authentication as defined in:
//! - NIP-98: https://nips.nostr.com/98
//! - JIP-0001: https://github.com/JavaScriptSolidServer/jips/blob/main/jip-0001.md
//!
//! Authorization header format: "Nostr <base64-encoded-event>"

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use log::debug;
use nostr_sdk::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use thiserror::Error;

use crate::utils::log_path::for_log;

/// NIP-98 HTTP Auth event kind (references RFC 7235)
const HTTP_AUTH_KIND: u16 = 27235;

/// Errors from NIP-98 operations
#[derive(Debug, Error)]
pub enum Nip98Error {
    #[error("Failed to create Nostr keys: {0}")]
    KeyCreation(String),
    #[error("Failed to build event: {0}")]
    EventBuild(String),
    #[error("Failed to sign event: {0}")]
    EventSign(String),
    #[error("Failed to serialize event: {0}")]
    Serialization(#[from] serde_json::Error),
}

/// Hex as NIP-01 writes it: exactly `LEN` characters, lower case. Hex decoders
/// accept both cases, so any other spelling is refused before it is decoded.
fn lower_hex<'de, const LEN: usize, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let text = String::deserialize(deserializer)?;
    if text.len() == LEN && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(text)
    } else {
        Err(serde::de::Error::custom(format!(
            "expected {LEN} lower-case hex characters"
        )))
    }
}

/// NIP-98 event structure for serialization
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Nip98Event {
    #[serde(deserialize_with = "lower_hex::<64, _>")]
    pub id: String,
    #[serde(deserialize_with = "lower_hex::<64, _>")]
    pub pubkey: String,
    pub created_at: i64,
    pub kind: u16,
    pub tags: Vec<Vec<String>>,
    pub content: String,
    #[serde(deserialize_with = "lower_hex::<128, _>")]
    pub sig: String,
}

/// Configuration for generating NIP-98 tokens
#[derive(Debug, Clone)]
pub struct Nip98Config {
    /// Target URL for the request
    pub url: String,
    /// HTTP method (GET, POST, PUT, DELETE, PATCH, HEAD)
    pub method: String,
    /// Optional request body for payload hash
    pub body: Option<String>,
}

/// Generate a NIP-98 authentication token for a request
/// Returns a base64-encoded Nostr event that can be used in the
/// Authorization header as: `Authorization: Nostr <token>`
/// # Arguments
/// * `keys` - The Nostr Keys (secret key) to sign with
/// * `config` - Configuration for the NIP-98 request
/// # Returns
/// Base64-encoded event string
pub fn generate_nip98_token(keys: &Keys, config: &Nip98Config) -> Result<String, Nip98Error> {
    // Build tags
    let mut tags: Vec<Tag> = vec![
        Tag::custom(TagKind::Custom("u".into()), vec![config.url.clone()]),
        Tag::custom(
            TagKind::Custom("method".into()),
            vec![config.method.to_uppercase()],
        ),
    ];

    // Add payload hash if body is provided
    if let Some(body) = &config.body {
        let hash = compute_payload_hash(body);
        tags.push(Tag::custom(TagKind::Custom("payload".into()), vec![hash]));
    }

    // Build the event
    let event = EventBuilder::new(Kind::Custom(HTTP_AUTH_KIND), "")
        .tags(tags)
        .sign_with_keys(keys)
        .map_err(|e| Nip98Error::EventSign(e.to_string()))?;

    // Convert to our serialization format
    let nip98_event = Nip98Event {
        id: event.id.to_hex(),
        pubkey: event.pubkey.to_hex(),
        created_at: event.created_at.as_u64() as i64,
        kind: HTTP_AUTH_KIND,
        tags: event
            .tags
            .iter()
            .map(|t| t.as_slice().iter().map(|s| s.to_string()).collect())
            .collect(),
        content: event.content.clone(),
        sig: event.sig.to_string(),
    };

    // Serialize to JSON and base64 encode
    let json = serde_json::to_string(&nip98_event)?;
    let token = BASE64.encode(json.as_bytes());

    debug!(
        "Generated NIP-98 token for {} {} (pubkey: {}...)",
        config.method,
        for_log(&config.url),
        &nip98_event.pubkey[..16]
    );

    Ok(token)
}

/// Generate NIP-98 token from hex secret key
/// # Arguments
/// * `secret_key_hex` - 64-character hex secret key
/// * `config` - Configuration for the NIP-98 request
pub fn generate_nip98_token_from_hex(
    secret_key_hex: &str,
    config: &Nip98Config,
) -> Result<String, Nip98Error> {
    let secret_key =
        SecretKey::from_hex(secret_key_hex).map_err(|e| Nip98Error::KeyCreation(e.to_string()))?;
    let keys = Keys::new(secret_key);
    generate_nip98_token(&keys, config)
}

/// Compute SHA256 hash of payload for the 'payload' tag
fn compute_payload_hash(body: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(body.as_bytes());
    let result = hasher.finalize();
    hex::encode(result)
}

/// Build the Authorization header value
/// # Arguments
/// * `token` - The base64-encoded NIP-98 token
/// # Returns
/// Full header value: "Nostr <token>"
pub fn build_auth_header(token: &str) -> String {
    format!("Nostr {}", token)
}

/// Extract pubkey from a NIP-98 token (for validation/logging)
pub fn extract_pubkey_from_token(token: &str) -> Option<String> {
    let decoded = BASE64.decode(token).ok()?;
    let json_str = String::from_utf8(decoded).ok()?;
    let event: Nip98Event = serde_json::from_str(&json_str).ok()?;
    Some(event.pubkey)
}

/// Maximum age for NIP-98 tokens (60 seconds).
///
/// Replay resistance is a two-layer scheme, not the window alone:
///  1. **Freshness window** — the token's `created_at` must fall within
///     ±`TOKEN_MAX_AGE_SECONDS` of the server clock (see the symmetric check in
///     [`validate_nip98_token`]). This bounds how long a captured token is worth
///     replaying at all. Clients with clock skew beyond this threshold receive
///     401s and must re-authenticate.
///  2. **Single-use cache** — after full validation succeeds, the event id is
///     atomically recorded in a process-wide cache (see [`REPLAY_CACHE`]); a
///     second presentation of the same id within its validity window is rejected
///     with [`Nip98ValidationError::TokenReplayed`]. Layer 1 alone cannot stop a
///     replay inside the 60s window — this layer closes that gap.
const TOKEN_MAX_AGE_SECONDS: i64 = 60;

/// Time-to-live for a spent event id in the replay cache.
///
/// Set to `2 × TOKEN_MAX_AGE_SECONDS` so an entry outlives the entire window in
/// which its token could still pass the freshness check (a token created at
/// `now + TOKEN_MAX_AGE_SECONDS` remains valid until `now + 2×`). Once an id is
/// older than this it can no longer be replayed successfully anyway (the
/// freshness check would reject it), so the entry is safe to prune.
const REPLAY_CACHE_TTL: Duration = Duration::from_secs(2 * TOKEN_MAX_AGE_SECONDS as u64);

/// Soft cap on cache size that triggers an opportunistic prune on insert.
/// The map is small in practice (bounded by request rate × TTL), so an O(n)
/// sweep is cheap; this only guards against pathological growth.
const REPLAY_CACHE_PRUNE_THRESHOLD: usize = 4096;

/// Hard capacity ceiling. Even after pruning every expired entry, if the live
/// set still sits at this many ids we refuse to record more and fail the claim
/// with [`Nip98ValidationError::ReplayCacheFull`].
///
/// Rationale (fail-closed under flood): an attacker who can mint cheap, valid
/// signatures would otherwise grow the map at `request-rate × TTL` unbounded.
/// Rejecting new auth when full is safe — today every `Nip98ValidationError`
/// surfaces through the callers' generic auth-failure path (401); the distinct
/// variant exists so a future caller can map capacity exhaustion to 503
/// without disturbing the replay semantics. We must **not** evict the oldest
/// live entry to make room: that would let a flooder purge a genuine,
/// still-valid id from the cache and re-enable the very replay this layer
/// exists to prevent. Bounded memory beats availability here.
const REPLAY_CACHE_MAX_ENTRIES: usize = 100_000;

/// Process-wide single-use cache mapping a spent NIP-98 event id to the
/// **monotonic** [`Instant`] at which it was first accepted. Guarded by a
/// `Mutex` so the check-and-insert in [`validate_nip98_token`] is atomic (no
/// TOCTOU).
///
/// `Instant` (not wall-clock) is deliberate: a backward system-clock step must
/// never extend an entry's lifetime or stall pruning. Wall-clock Unix time is
/// used only for the event-freshness window, which legitimately tracks the
/// signer's declared `created_at`.
///
/// **Single-process deployment invariant:** this cache is process-local by
/// design. Replay protection does **not** span replicas — horizontal scaling
/// requires shared storage (e.g. Redis) or sticky routing so every presentation
/// of a given token lands on the same process. See
/// `docs/SECURITY-profiles.md` invariant 4.
const REPLAY_CACHE_MAX_PER_PUBKEY: usize = 1_000;
#[derive(Default)]
struct ReplayState {
    events: HashMap<String, Instant>,
    signers: HashMap<String, VecDeque<Instant>>,
}
static REPLAY_CACHE: OnceLock<Mutex<ReplayState>> = OnceLock::new();
fn replay_cache() -> &'static Mutex<ReplayState> {
    REPLAY_CACHE.get_or_init(|| Mutex::new(ReplayState::default()))
}

// Called only after signature, freshness and request binding verification.
fn claim_signed_id(event_id: &str, pubkey: &str, now: Instant) -> Result<(), Nip98ValidationError> {
    let mut state = replay_cache().lock().unwrap_or_else(|p| p.into_inner());
    admit_signed_in(
        &mut state,
        event_id,
        pubkey,
        now,
        REPLAY_CACHE_MAX_PER_PUBKEY,
    )
}
fn admit_signed_in(
    state: &mut ReplayState,
    event_id: &str,
    pubkey: &str,
    now: Instant,
    limit: usize,
) -> Result<(), Nip98ValidationError> {
    // Expired signers must not accumulate indefinitely. Entries are created
    // only after a successful global-cache claim, bounding this map as well.
    state.signers.retain(|_, times| {
        times
            .back()
            .is_some_and(|t| now.saturating_duration_since(*t) < REPLAY_CACHE_TTL)
    });
    if let Some(times) = state.signers.get_mut(pubkey) {
        while times
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) >= REPLAY_CACHE_TTL)
        {
            times.pop_front();
        }
        if times.len() >= limit {
            return Err(Nip98ValidationError::PubkeyAdmissionExceeded);
        }
    }
    claim_in(&mut state.events, event_id, now, REPLAY_CACHE_MAX_ENTRIES)?;
    state
        .signers
        .entry(pubkey.to_string())
        .or_default()
        .push_back(now);
    Ok(())
}

/// Atomically claim an event id as spent.
///
/// Returns:
///  - `Ok(())` if the id had not been seen (or its prior entry has expired) and
///    is now recorded;
///  - `Err(TokenReplayed)` if a still-live entry already exists;
///  - `Err(ReplayCacheFull)` if the cache is at its hard capacity even after
///    pruning expired entries.
///
/// The whole check-prune-cap-insert sequence runs under the cache lock, so two
/// concurrent validations of the same token cannot both win. `now` is a
/// monotonic reference instant (injected for testability); production passes
/// `Instant::now()`.
#[cfg(test)]
fn claim_event_id(event_id: &str, now: Instant) -> Result<(), Nip98ValidationError> {
    let mut cache = replay_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    claim_in(&mut cache.events, event_id, now, REPLAY_CACHE_MAX_ENTRIES)
}

/// Lock-free inner claim logic operating on an explicit map and capacity so the
/// cap boundary is unit-testable without flooding the process-global cache.
/// Callers must hold whatever lock guards `cache` for the whole call.
fn claim_in(
    cache: &mut HashMap<String, Instant>,
    event_id: &str,
    now: Instant,
    max_entries: usize,
) -> Result<(), Nip98ValidationError> {
    // A prior entry only counts as a replay while it is still within its TTL.
    // An expired entry is treated as absent and overwritten below.
    // `saturating_duration_since` clamps to zero if `now` precedes `seen_at`
    // (belt-and-braces; monotonic instants should never go backwards).
    if let Some(&seen_at) = cache.get(event_id) {
        if now.saturating_duration_since(seen_at) < REPLAY_CACHE_TTL {
            return Err(Nip98ValidationError::TokenReplayed);
        }
    }

    // Opportunistic O(n) prune of expired entries once the map grows large.
    // Clamped to the capacity so the cap check below never fires while expired
    // entries could have been reclaimed (matters when `max_entries` is small,
    // e.g. under test; in production the threshold is well below the cap).
    if cache.len() >= REPLAY_CACHE_PRUNE_THRESHOLD.min(max_entries) {
        cache.retain(|_, &mut seen_at| now.saturating_duration_since(seen_at) < REPLAY_CACHE_TTL);
    }

    // Hard capacity guard, checked AFTER pruning expired entries so a transient
    // burst that has since aged out does not wedge the cache. If we are still at
    // the ceiling every remaining entry is live — fail closed rather than evict.
    if cache.len() >= max_entries {
        return Err(Nip98ValidationError::ReplayCacheFull);
    }

    cache.insert(event_id.to_string(), now);
    Ok(())
}

/// Result of NIP-98 token validation
#[derive(Debug, Clone)]
pub struct Nip98ValidationResult {
    pub pubkey: String,
    pub url: String,
    pub method: String,
    pub created_at: i64,
    pub payload_hash: Option<String>,
    /// Principal named by a signed `session` tag (ADR-2205): present when the
    /// event was signed by a bound browser session key on that user's behalf.
    pub session_principal: Option<String>,
}

/// Errors specific to token validation
#[derive(Debug, Error)]
pub enum Nip98ValidationError {
    #[error("Invalid base64 encoding")]
    InvalidBase64,
    #[error("Invalid UTF-8 in token")]
    InvalidUtf8,
    #[error("Invalid JSON structure: {0}")]
    InvalidJson(String),
    #[error("Invalid event kind: expected {HTTP_AUTH_KIND}, got {0}")]
    InvalidKind(u16),
    #[error("Token expired: created {0}s ago (max {TOKEN_MAX_AGE_SECONDS}s). Please check your system clock is synchronized.")]
    TokenExpired(i64),
    #[error("Token from the future: created {0}s ahead (tolerance {TOKEN_MAX_AGE_SECONDS}s). Please check your system clock is synchronized.")]
    TokenFromFuture(i64),
    #[error("Missing required tag: {0}")]
    MissingTag(String),
    #[error("URL mismatch: expected {expected}, got {actual}")]
    UrlMismatch { expected: String, actual: String },
    #[error("Method mismatch: expected {expected}, got {actual}")]
    MethodMismatch { expected: String, actual: String },
    #[error("Payload hash mismatch")]
    PayloadHashMismatch,
    #[error(
        "Token carries no payload tag but the route requires the body to be bound to the token"
    )]
    PayloadHashMissing,
    #[error("Token carries a payload tag but the route accepts no request body")]
    UnexpectedPayloadHash,
    /// The event answers a challenge that was not set here. Without this, an answer that never
    /// arrived could be used as an ordinary sign-in by whoever saw it on the way.
    #[error("Token answers another challenge, or none was set")]
    OtherChallenge,
    #[error("Invalid signature")]
    InvalidSignature,
    #[error("Failed to verify event: {0}")]
    VerificationFailed(String),
    #[error("Token replayed: this NIP-98 event id has already been used")]
    TokenReplayed,
    #[error("Replay cache at capacity: refusing new authentication (retry shortly)")]
    ReplayCacheFull,
    #[error("NIP-98 per-pubkey admission limit exceeded; retry after the replay window")]
    PubkeyAdmissionExceeded,
}

/// Validate a NIP-98 token from an Authorization header
/// # Arguments
/// * `token` - The base64-encoded token (without "Nostr " prefix)
/// * `expected_url` - The URL the request was made to
/// * `expected_method` - The HTTP method used
/// * `request_body` - Optional request body for payload verification
/// # Returns
/// Validation result with pubkey and metadata, or validation error
/// How a route binds its request body to the NIP-98 token (ADR-2002).
///
/// The original validator compared the payload hash **only when both a body and
/// a `payload` tag were present**, so a token minted without the tag
/// authenticated any body at all — the signature covered the URL and method but
/// not what was being sent. Whether that is acceptable is a property of the
/// route, not of the validator, so the route now declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BodyBinding {
    /// The route takes no request body. A token carrying a `payload` tag is
    /// rejected: it was minted for a different request.
    NoBody,
    /// The route takes a body and the token **must** bind it. A body with no
    /// `payload` tag is rejected. This is the default, and the right choice for
    /// every mutating route.
    #[default]
    Required,
    /// For a shared helper that cannot say whether the route takes a body. A
    /// body the caller supplies must be bound, exactly as under
    /// [`BodyBinding::Required`]. With no body supplied, a `payload` tag is not
    /// checked: the caller may not have read the body yet, so its absence here
    /// proves nothing. New routes must not choose this.
    RequiredWhenSupplied,
}

/// Validate a NIP-98 token with the route's declared body binding (ADR-2002).
///
/// [`validate_nip98_token`] delegates here with
/// [`BodyBinding::RequiredWhenSupplied`]; a route that mutates state should call
/// this directly with [`BodyBinding::Required`].
pub fn validate_nip98_token_bound(
    token: &str,
    expected_url: &str,
    expected_method: &str,
    request_body: Option<&str>,
    binding: BodyBinding,
) -> Result<Nip98ValidationResult, Nip98ValidationError> {
    validate_now(
        token,
        expected_url,
        expected_method,
        request_body,
        binding,
        None,
    )
}

/// Validate the answer to `challenge`: a token for `GET expected_url` without a body whose
/// `challenge` tag repeats it. Every other validator refuses a token with that tag.
pub fn validate_nip98_answer(
    token: &str,
    expected_url: &str,
    challenge: &str,
) -> Result<Nip98ValidationResult, Nip98ValidationError> {
    let none = BodyBinding::NoBody;
    validate_now(token, expected_url, "GET", None, none, Some(challenge))
}

fn validate_now(
    token: &str,
    expected_url: &str,
    expected_method: &str,
    request_body: Option<&str>,
    binding: BodyBinding,
    challenge: Option<&str>,
) -> Result<Nip98ValidationResult, Nip98ValidationError> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock is before UNIX epoch")
        .as_secs() as i64;
    validate_nip98_token_at(
        token,
        expected_url,
        expected_method,
        request_body,
        binding,
        challenge,
        now,
        // Keyed on a monotonic `Instant`, not the wall-clock `now` of the
        // freshness window, so a backward clock step cannot extend an entry's
        // life. The check-and-insert is atomic under the cache lock.
        |id, pubkey| claim_signed_id(id, pubkey, Instant::now()),
    )
}

/// The binding [`validate_nip98_token`] applies for callers that do not declare
/// one.
const SHARED_BINDING: BodyBinding = BodyBinding::RequiredWhenSupplied;

pub fn validate_nip98_token(
    token: &str,
    expected_url: &str,
    expected_method: &str,
    request_body: Option<&str>,
) -> Result<Nip98ValidationResult, Nip98ValidationError> {
    validate_nip98_token_bound(
        token,
        expected_url,
        expected_method,
        request_body,
        SHARED_BINDING,
    )
}

/// The verifier every entry point ends in. `now` is the server clock in Unix
/// seconds. `claim` records the event id as used, given the id and the signing
/// pubkey, and refuses one already used; it is called last, so a refused token
/// is never recorded. `challenge` is the one the token must answer; without one
/// it must answer none.
#[allow(clippy::too_many_arguments)]
fn validate_nip98_token_at(
    token: &str,
    expected_url: &str,
    expected_method: &str,
    request_body: Option<&str>,
    binding: BodyBinding,
    challenge: Option<&str>,
    now: i64,
    claim: impl FnOnce(&str, &str) -> Result<(), Nip98ValidationError>,
) -> Result<Nip98ValidationResult, Nip98ValidationError> {
    // Decode base64
    let decoded = BASE64
        .decode(token)
        .map_err(|_| Nip98ValidationError::InvalidBase64)?;

    let json_str = String::from_utf8(decoded).map_err(|_| Nip98ValidationError::InvalidUtf8)?;

    // Parse the event
    let nip98_event: Nip98Event = serde_json::from_str(&json_str)
        .map_err(|e| Nip98ValidationError::InvalidJson(e.to_string()))?;

    // Verify event kind
    if nip98_event.kind != HTTP_AUTH_KIND {
        return Err(Nip98ValidationError::InvalidKind(nip98_event.kind));
    }

    // Check timestamp against a symmetric tolerance window. The token's
    // `created_at` must fall within ±TOKEN_MAX_AGE_SECONDS of the server clock:
    // too far in the past is a stale/replayed token, too far in the future is a
    // forged or clock-skewed token. Matching the forum verifier's abs_diff gate.
    let age = now - nip98_event.created_at;

    if age > TOKEN_MAX_AGE_SECONDS {
        // created_at is too far in the past — stale or replayed.
        return Err(Nip98ValidationError::TokenExpired(age));
    }

    if age < -TOKEN_MAX_AGE_SECONDS {
        // created_at is too far in the future — forged or badly skewed clock.
        return Err(Nip98ValidationError::TokenFromFuture(-age));
    }

    // Extract and validate tags
    let mut url: Option<String> = None;
    let mut method: Option<String> = None;
    let mut payload_hash: Option<String> = None;
    let mut session_principal: Option<String> = None;
    let mut answered: Option<&str> = None;

    for tag in &nip98_event.tags {
        if tag.len() >= 2 {
            match tag[0].as_str() {
                "u" => url = Some(tag[1].clone()),
                "method" => method = Some(tag[1].clone()),
                "payload" => payload_hash = Some(tag[1].clone()),
                "challenge" => answered = Some(&tag[1]),
                "session" => session_principal = Some(tag[1].to_ascii_lowercase()),
                _ => {}
            }
        }
    }

    let url = url.ok_or_else(|| Nip98ValidationError::MissingTag("u".to_string()))?;
    let method = method.ok_or_else(|| Nip98ValidationError::MissingTag("method".to_string()))?;

    // Validate URL matches (normalize for comparison)
    // The client signs the address it dialled, which must be absolute; nginx
    // rewrites /solid/ → /api/solid/, so the /api prefix may differ.
    if !urls_match(expected_url, &url) {
        return Err(Nip98ValidationError::UrlMismatch {
            expected: expected_url.to_string(),
            actual: url,
        });
    }

    // Validate method matches
    if method.to_uppercase() != expected_method.to_uppercase() {
        return Err(Nip98ValidationError::MethodMismatch {
            expected: expected_method.to_string(),
            actual: method,
        });
    }

    match (challenge, answered) {
        (Some(_), None) => {
            return Err(Nip98ValidationError::MissingTag("challenge".to_string()));
        }
        (expected, answered) if expected != answered => {
            return Err(Nip98ValidationError::OtherChallenge);
        }
        _ => {}
    }

    // ADR-2002 — body binding, per the route's declared policy.
    match (binding, request_body, payload_hash.as_deref()) {
        // No body expected: a payload tag means the token was minted for some
        // other request, so it is not evidence of intent for this one.
        (BodyBinding::NoBody, _, Some(_)) => {
            return Err(Nip98ValidationError::UnexpectedPayloadHash)
        }
        (BodyBinding::NoBody, _, None) => {}

        // A supplied body must be bound: an absent tag leaves it unauthenticated.
        (BodyBinding::Required | BodyBinding::RequiredWhenSupplied, Some(body), Some(hash)) => {
            if compute_payload_hash(body) != hash {
                return Err(Nip98ValidationError::PayloadHashMismatch);
            }
        }
        (BodyBinding::Required | BodyBinding::RequiredWhenSupplied, Some(_), None) => {
            return Err(Nip98ValidationError::PayloadHashMissing)
        }
        // No body supplied on a body-binding route: the tag, if present, has
        // nothing to match, which means the token belongs to another request.
        (BodyBinding::Required, None, Some(_)) => {
            return Err(Nip98ValidationError::PayloadHashMismatch)
        }
        (BodyBinding::Required, None, None) => {}
        // The caller has not said there is no body, so the tag proves nothing.
        (BodyBinding::RequiredWhenSupplied, None, _) => {}
    }

    // Verify the Nostr event signature, over the id computed from the event's
    // own fields; the id the token carries is only compared with it.
    let nostr_event = Event::from_json(&json_str)
        .map_err(|e| Nip98ValidationError::VerificationFailed(e.to_string()))?;
    let computed_id = EventId::new(
        &nostr_event.pubkey,
        &nostr_event.created_at,
        &nostr_event.kind,
        &nostr_event.tags,
        &nostr_event.content,
    );
    if nostr_event.id != computed_id || !nostr_event.verify_signature() {
        return Err(Nip98ValidationError::InvalidSignature);
    }
    // From here on the event is known by what was verified, not by the token's
    // text.
    let event_id = computed_id.to_hex();
    let pubkey = nostr_event.pubkey.to_hex();

    // Single-use enforcement (layer 2 of replay resistance). Only claim the id
    // once every other check has passed, so a malformed/forged token can never
    // burn a legitimate id.
    claim(&event_id, &pubkey)?;

    debug!(
        "Validated NIP-98 token for {} {} (pubkey: {}...)",
        method,
        for_log(&url),
        &pubkey[..16]
    );

    Ok(Nip98ValidationResult {
        pubkey,
        url,
        method,
        created_at: nip98_event.created_at,
        payload_hash,
        session_principal,
    })
}

/// Parse Authorization header and extract NIP-98 token
/// # Arguments
/// * `auth_header` - Full Authorization header value (e.g., "Nostr <base64>")
/// # Returns
/// The base64 token portion if valid Nostr auth, None otherwise
pub fn parse_auth_header(auth_header: &str) -> Option<&str> {
    let trimmed = auth_header.trim();
    if trimmed.starts_with("Nostr ") {
        Some(trimmed.strip_prefix("Nostr ")?.trim())
    } else {
        None
    }
}

/// Browser WebSocket upgrades cannot set Authorization. Carry the signed event
/// as an unpadded URL-safe subprotocol token; only the neutral `visionclaw`
/// protocol is selected in the response. Never put credentials in the URL.
pub fn websocket_auth_header(protocols: &str) -> Result<Option<String>, Nip98ValidationError> {
    let tokens: Vec<&str> = protocols
        .split(',')
        .map(str::trim)
        .filter_map(|p| p.strip_prefix("nostr."))
        .collect();
    if tokens.is_empty() {
        return Ok(None);
    }
    if tokens.len() != 1 || tokens[0].len() > 16_384 {
        return Err(Nip98ValidationError::InvalidBase64);
    }
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(tokens[0])
        .map_err(|_| Nip98ValidationError::InvalidBase64)?;
    Ok(Some(format!("Nostr {}", BASE64.encode(bytes))))
}

/// Does the address a client signed (`actual`) name the request the server
/// received (`expected`)?
///
/// Exactly: scheme, host, port, path and query. Only spellings that mean the
/// same origin are folded together (letter case, the scheme's default port, an
/// empty path for `/`). An address without a host names no server, so it matches
/// nothing. A proxy that publishes a route under another path says so to
/// [`crate::utils::public_origin`], which builds `expected`.
pub(crate) fn urls_match(expected: &str, actual: &str) -> bool {
    fn split(url: &str) -> Option<(String, &str)> {
        let after_scheme = url.find("://")? + 3;
        let path = url[after_scheme..]
            .find(['/', '?', '#'])
            .map_or(url.len(), |i| after_scheme + i);
        let origin = crate::utils::public_origin::canonical(&url[..path])?;
        Some((origin, if path == url.len() { "/" } else { &url[path..] }))
    }
    match (split(expected), split(actual)) {
        (Some(expected), Some(actual)) => expected == actual,
        _ => false,
    }
}

/// The body hash an `Authorization: Nostr` header claims, if it claims one.
///
/// Nothing about the header is verified here: comparing the body with the claim
/// binds the two, and the validator then decides whether the claim is genuine.
/// `None` also for a header that cannot be read, which the validator refuses.
pub fn claimed_payload_hash(auth_header: &str) -> Option<String> {
    let json = BASE64.decode(parse_auth_header(auth_header)?).ok()?;
    let event: Nip98Event = serde_json::from_slice(&json).ok()?;
    // The last tag, as the validator reads it.
    let tag = event
        .tags
        .into_iter()
        .rfind(|tag| tag.len() >= 2 && tag[0] == "payload")?;
    tag.into_iter().nth(1)
}

#[cfg(test)]
mod conformance;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn websocket_signed_carrier_is_single_use_and_url_bound() {
        let keys = Keys::generate();
        let token = generate_nip98_token(
            &keys,
            &Nip98Config {
                url: "https://example.test/wss".into(),
                method: "GET".into(),
                body: None,
            },
        )
        .unwrap();
        let carrier = token
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_");
        let header = websocket_auth_header(&format!("visionclaw, nostr.{carrier}"))
            .unwrap()
            .unwrap();
        let raw = parse_auth_header(&header).unwrap();
        assert!(validate_nip98_token(raw, "https://other.test/wss", "GET", None).is_err());
        assert!(validate_nip98_token(raw, "https://example.test/wss", "GET", None).is_ok());
        assert!(matches!(
            validate_nip98_token(raw, "https://example.test/wss", "GET", None),
            Err(Nip98ValidationError::TokenReplayed)
        ));
        assert!(websocket_auth_header(&format!("nostr.{carrier},nostr.{carrier}")).is_err());
    }

    /// `token` with one top-level string field put through `edit`.
    fn with_field(token: &str, field: &str, edit: impl Fn(&str) -> String) -> String {
        let mut event: serde_json::Value =
            serde_json::from_slice(&BASE64.decode(token).unwrap()).unwrap();
        event[field] = edit(event[field].as_str().unwrap()).into();
        BASE64.encode(event.to_string())
    }

    /// Lower-case hex with its first letter in upper case.
    fn one_letter_up(hex: &str) -> String {
        let at = hex
            .find(|c: char| c.is_ascii_lowercase())
            .expect("a letter");
        format!(
            "{}{}{}",
            &hex[..at],
            hex[at..=at].to_ascii_uppercase(),
            &hex[at + 1..]
        )
    }

    #[test]
    fn an_answer_counts_only_for_its_challenge_and_a_refusal_does_not_use_it_up() {
        let url = "https://example.test/answer";
        let signed = |challenges: &[&str]| {
            let mut tags = vec![
                Tag::parse(["u", url]).unwrap(),
                Tag::parse(["method", "GET"]).unwrap(),
            ];
            for challenge in challenges {
                tags.push(Tag::parse(["challenge", *challenge]).unwrap());
            }
            let event = EventBuilder::new(Kind::Custom(HTTP_AUTH_KIND), "")
                .tags(tags)
                .sign_with_keys(&Keys::generate())
                .unwrap();
            BASE64.encode(event.as_json())
        };
        let answer = signed(&["ab"]);
        for refused in [
            validate_nip98_token(&answer, url, "GET", None),
            validate_nip98_token_bound(&answer, url, "GET", None, BodyBinding::NoBody),
            validate_nip98_answer(&answer, url, "cd"),
            validate_nip98_answer(&answer, url, ""),
        ] {
            assert!(matches!(refused, Err(Nip98ValidationError::OtherChallenge)));
        }
        assert!(validate_nip98_answer(&answer, url, "ab").is_ok());
        assert!(matches!(
            validate_nip98_answer(&answer, url, "ab"),
            Err(Nip98ValidationError::TokenReplayed)
        ));
        assert!(matches!(
            validate_nip98_answer(&signed(&[]), url, "ab"),
            Err(Nip98ValidationError::MissingTag(_))
        ));
    }

    #[test]
    fn an_event_has_one_spelling_and_one_use() {
        let url = "https://example.test/one-spelling";
        for field in ["id", "pubkey", "sig"] {
            let token = token_for(&Keys::generate(), url, "GET", None);
            let spellings: [(&str, String); 4] = [
                ("one letter up", with_field(&token, field, one_letter_up)),
                (
                    "upper case",
                    with_field(&token, field, |v| v.to_ascii_uppercase()),
                ),
                ("a space", with_field(&token, field, |v| format!("{v} "))),
                ("too short", with_field(&token, field, |v| v[2..].into())),
            ];
            for (what, other) in &spellings {
                assert!(
                    matches!(
                        validate_nip98_token(other, url, "GET", None),
                        Err(Nip98ValidationError::InvalidJson(_))
                    ),
                    "{field}, {what}, before use"
                );
            }
            // A refused spelling has not used the event up.
            validate_nip98_token(&token, url, "GET", None).expect(field);
            for (what, other) in std::iter::once(&("as sent", token.clone())).chain(&spellings) {
                assert!(
                    validate_nip98_token(other, url, "GET", None).is_err(),
                    "{field}, {what}, after use"
                );
            }
        }
    }

    #[test]
    fn one_key_has_one_quota_however_it_is_spelled() {
        let keys = Keys::generate();
        let mut state = ReplayState::default();
        let mut present = |path: &str, respell: bool| {
            let url = format!("https://example.test/{path}");
            let mut token = token_for(&keys, &url, "GET", None);
            if respell {
                token = with_field(&token, "pubkey", |v| v.to_ascii_uppercase());
            }
            let now = Timestamp::now().as_u64() as i64;
            let claim =
                |id: &str, pubkey: &str| admit_signed_in(&mut state, id, pubkey, Instant::now(), 2);
            validate_nip98_token_at(
                &token,
                &url,
                "GET",
                None,
                BodyBinding::NoBody,
                None,
                now,
                claim,
            )
            .is_ok()
        };
        assert!(present("first", false) && present("second", false));
        assert!(!present("third", false), "the quota is spent");
        assert!(!present("fourth", true), "and not renewed by a respelling");
        assert_eq!(state.signers.len(), 1);
    }

    #[test]
    fn single_use_and_identity_rest_on_computed_values() {
        let keys = Keys::generate();
        let url = "https://example.test/computed";
        let token = token_for(&keys, url, "GET", None);
        let event = Event::from_json(BASE64.decode(&token).unwrap()).unwrap();
        let computed = EventId::new(
            &keys.public_key(),
            &event.created_at,
            &event.kind,
            &event.tags,
            &event.content,
        );
        let mut claimed = None;
        let checked = validate_nip98_token_at(
            &token,
            url,
            "GET",
            None,
            BodyBinding::NoBody,
            None,
            event.created_at.as_u64() as i64,
            |id, pubkey| {
                claimed = Some((id.to_string(), pubkey.to_string()));
                Ok(())
            },
        )
        .unwrap();
        let signer = keys.public_key().to_hex();
        assert_eq!(claimed, Some((computed.to_hex(), signer.clone())));
        assert_eq!(checked.pubkey, signer);
    }

    #[test]
    fn signer_admission_preserves_other_signers_and_replay_entries() {
        let mut state = ReplayState::default();
        let now = Instant::now();
        admit_signed_in(&mut state, "a1", "a", now, 2).unwrap();
        admit_signed_in(&mut state, "a2", "a", now, 2).unwrap();
        assert!(matches!(
            admit_signed_in(&mut state, "a3", "a", now, 2),
            Err(Nip98ValidationError::PubkeyAdmissionExceeded)
        ));
        admit_signed_in(&mut state, "b1", "b", now, 2).unwrap();
        assert_eq!(state.events.len(), 3);
        assert!(state.events.contains_key("a1"));
        admit_signed_in(&mut state, "a3", "a", now + REPLAY_CACHE_TTL, 2).unwrap();
    }

    #[test]
    fn test_generate_nip98_token() {
        let keys = Keys::generate();
        let config = Nip98Config {
            url: "http://localhost:3030/pods/test/".to_string(),
            method: "GET".to_string(),
            body: None,
        };

        let token = generate_nip98_token(&keys, &config).expect("Failed to generate token");
        assert!(!token.is_empty());

        // Verify we can extract the pubkey
        let pubkey = extract_pubkey_from_token(&token).expect("Failed to extract pubkey");
        assert_eq!(pubkey, keys.public_key().to_hex());
    }

    #[test]
    fn test_generate_nip98_token_with_body() {
        let keys = Keys::generate();
        let config = Nip98Config {
            url: "http://localhost:3030/pods/test/data.jsonld".to_string(),
            method: "PUT".to_string(),
            body: Some(r#"{"@context": "https://schema.org"}"#.to_string()),
        };

        let token = generate_nip98_token(&keys, &config).expect("Failed to generate token");
        assert!(!token.is_empty());
    }

    #[test]
    fn test_payload_hash() {
        let body = r#"{"test": "data"}"#;
        let hash = compute_payload_hash(body);
        assert_eq!(hash.len(), 64); // SHA256 hex is 64 chars
    }

    #[test]
    fn test_build_auth_header() {
        let token = "dGVzdA==";
        let header = build_auth_header(token);
        assert_eq!(header, "Nostr dGVzdA==");
    }

    #[test]
    fn test_parse_auth_header() {
        assert_eq!(parse_auth_header("Nostr abc123"), Some("abc123"));
        assert_eq!(parse_auth_header("  Nostr xyz  "), Some("xyz"));
        assert_eq!(parse_auth_header("Bearer abc123"), None);
        assert_eq!(parse_auth_header("nostr abc123"), None); // case sensitive
    }

    #[test]
    fn a_signed_address_matches_only_itself() {
        let ours = "https://kg.example/api/solid/pods/init?a=1";
        for same in [
            ours,
            "https://KG.Example/api/solid/pods/init?a=1",
            "HTTPS://kg.example:443/api/solid/pods/init?a=1",
        ] {
            assert!(urls_match(ours, same), "{same}");
        }
        for (why, other) in [
            ("scheme", "http://kg.example/api/solid/pods/init?a=1"),
            ("host", "https://evil.example/api/solid/pods/init?a=1"),
            ("port", "https://kg.example:8443/api/solid/pods/init?a=1"),
            ("no /api", "https://kg.example/solid/pods/init?a=1"),
            (
                "more /api",
                "https://kg.example/api/api/solid/pods/init?a=1",
            ),
            (
                "trailing slash",
                "https://kg.example/api/solid/pods/init/?a=1",
            ),
            ("path case", "https://kg.example/api/solid/pods/Init?a=1"),
            ("query", "https://kg.example/api/solid/pods/init?a=2"),
            ("no query", "https://kg.example/api/solid/pods/init"),
            ("fragment", "https://kg.example/api/solid/pods/init?a=1#x"),
            ("user", "https://u@kg.example/api/solid/pods/init?a=1"),
            ("relative", "/api/solid/pods/init?a=1"),
            ("no scheme", "kg.example/api/solid/pods/init?a=1"),
            ("empty", ""),
        ] {
            assert!(!urls_match(ours, other), "{why}: {other}");
        }
        assert!(!urls_match("/wss", "/wss"));
        assert!(urls_match("https://kg.example/", "https://kg.example"));
        assert!(!urls_match("https://kg.example/", "https://kg.example?a"));
    }

    #[test]
    fn test_validate_nip98_token_valid() {
        let keys = Keys::generate();
        let url = "http://localhost:3030/pods/test/";
        let method = "GET";
        let config = Nip98Config {
            url: url.to_string(),
            method: method.to_string(),
            body: None,
        };

        let token = generate_nip98_token(&keys, &config).expect("Failed to generate token");
        let result = validate_nip98_token(&token, url, method, None);

        assert!(result.is_ok(), "Validation failed: {:?}", result.err());
        let validation = result.unwrap();
        assert_eq!(validation.pubkey, keys.public_key().to_hex());
        assert_eq!(validation.method.to_uppercase(), method);
    }

    #[test]
    fn test_validate_nip98_token_with_payload() {
        let keys = Keys::generate();
        let url = "http://localhost:3030/pods/test/data.jsonld";
        let method = "PUT";
        let body = r#"{"@context": "https://schema.org"}"#;
        let config = Nip98Config {
            url: url.to_string(),
            method: method.to_string(),
            body: Some(body.to_string()),
        };

        let token = generate_nip98_token(&keys, &config).expect("Failed to generate token");
        let result = validate_nip98_token(&token, url, method, Some(body));

        assert!(result.is_ok(), "Validation failed: {:?}", result.err());
        let validation = result.unwrap();
        assert!(validation.payload_hash.is_some());
    }

    #[test]
    fn test_validate_nip98_token_url_mismatch() {
        let keys = Keys::generate();
        let config = Nip98Config {
            url: "http://localhost:3030/pods/alice/".to_string(),
            method: "GET".to_string(),
            body: None,
        };

        let token = generate_nip98_token(&keys, &config).expect("Failed to generate token");
        let result = validate_nip98_token(&token, "http://localhost:3030/pods/bob/", "GET", None);

        assert!(matches!(
            result,
            Err(Nip98ValidationError::UrlMismatch { .. })
        ));
    }

    #[test]
    fn test_validate_nip98_token_method_mismatch() {
        let keys = Keys::generate();
        let config = Nip98Config {
            url: "http://localhost:3030/pods/test/".to_string(),
            method: "GET".to_string(),
            body: None,
        };

        let token = generate_nip98_token(&keys, &config).expect("Failed to generate token");
        let result = validate_nip98_token(&token, "http://localhost:3030/pods/test/", "POST", None);

        assert!(matches!(
            result,
            Err(Nip98ValidationError::MethodMismatch { .. })
        ));
    }

    #[test]
    fn test_validate_nip98_token_invalid_base64() {
        let result = validate_nip98_token("not-valid-base64!!!", "http://test.com", "GET", None);
        assert!(matches!(result, Err(Nip98ValidationError::InvalidBase64)));
    }

    /// Build a base64-encoded NIP-98 token whose `created_at` is offset from the
    /// current clock by `offset_secs` (negative = past, positive = future).  The
    /// event is genuinely signed so it passes signature verification, letting us
    /// exercise the timestamp window in isolation.
    fn signed_token_with_offset(keys: &Keys, url: &str, method: &str, offset_secs: i64) -> String {
        let created_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock is before UNIX epoch")
            .as_secs() as i64
            + offset_secs;

        let tags: Vec<Tag> = vec![
            Tag::custom(TagKind::Custom("u".into()), vec![url.to_string()]),
            Tag::custom(
                TagKind::Custom("method".into()),
                vec![method.to_uppercase()],
            ),
        ];

        let event = EventBuilder::new(Kind::Custom(HTTP_AUTH_KIND), "")
            .tags(tags)
            .custom_created_at(Timestamp::from(created_at as u64))
            .sign_with_keys(keys)
            .expect("failed to sign event");

        let nip98_event = Nip98Event {
            id: event.id.to_hex(),
            pubkey: event.pubkey.to_hex(),
            created_at: event.created_at.as_u64() as i64,
            kind: HTTP_AUTH_KIND,
            tags: event
                .tags
                .iter()
                .map(|t| t.as_slice().iter().map(|s| s.to_string()).collect())
                .collect(),
            content: event.content.clone(),
            sig: event.sig.to_string(),
        };

        let json = serde_json::to_string(&nip98_event).expect("serialize");
        BASE64.encode(json.as_bytes())
    }

    #[test]
    fn test_validate_nip98_token_future_dated_rejected() {
        // A token created well beyond the future tolerance window must be
        // rejected. This guards against forged or clock-skewed tokens that an
        // earlier one-sided age check would have silently accepted.
        let keys = Keys::generate();
        let url = "http://localhost:3030/pods/test/";
        let method = "GET";

        let token = signed_token_with_offset(&keys, url, method, TOKEN_MAX_AGE_SECONDS + 120);
        let result = validate_nip98_token(&token, url, method, None);

        assert!(
            matches!(result, Err(Nip98ValidationError::TokenFromFuture(_))),
            "expected TokenFromFuture, got {:?}",
            result
        );
    }

    #[test]
    fn test_validate_nip98_token_within_future_tolerance_accepted() {
        // A token a few seconds in the future (within tolerance) is legitimate
        // clock skew and must still validate, confirming the window is symmetric
        // rather than simply rejecting all future timestamps.
        let keys = Keys::generate();
        let url = "http://localhost:3030/pods/test/";
        let method = "GET";

        let token = signed_token_with_offset(&keys, url, method, TOKEN_MAX_AGE_SECONDS / 2);
        let result = validate_nip98_token(&token, url, method, None);

        assert!(result.is_ok(), "validation failed: {:?}", result.err());
    }

    #[test]
    fn test_replay_same_token_rejected() {
        // A fully-valid token must succeed exactly once. Presenting the identical
        // event a second time within its validity window is a replay and must be
        // rejected by the single-use cache, even though every other check (fresh
        // timestamp, matching URL/method, valid signature) still passes.
        let keys = Keys::generate();
        let url = "http://localhost:3030/pods/replay/";
        let method = "GET";
        let config = Nip98Config {
            url: url.to_string(),
            method: method.to_string(),
            body: None,
        };

        let token = generate_nip98_token(&keys, &config).expect("failed to generate token");

        let first = validate_nip98_token(&token, url, method, None);
        assert!(first.is_ok(), "first use should succeed: {:?}", first.err());

        let second = validate_nip98_token(&token, url, method, None);
        assert!(
            matches!(second, Err(Nip98ValidationError::TokenReplayed)),
            "second use must be rejected as replay, got {second:?}"
        );
    }

    #[test]
    fn test_claim_event_id_distinct_ids_unaffected() {
        // Distinct event ids never collide: claiming one must not block another.
        let now = Instant::now();
        let id_a = "distinct-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let id_b = "distinct-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

        assert!(claim_event_id(id_a, now).is_ok(), "first id should be free");
        assert!(
            claim_event_id(id_b, now).is_ok(),
            "a different id must be unaffected by the first"
        );
        // Re-claiming the first within its TTL is still a replay.
        assert!(matches!(
            claim_event_id(id_a, now + Duration::from_secs(1)),
            Err(Nip98ValidationError::TokenReplayed)
        ));
    }

    #[test]
    fn test_claim_event_id_expires_after_window() {
        // An entry older than the cache TTL is treated as absent: the id becomes
        // claimable again. (In practice the freshness window would already reject
        // such a stale token, but the cache must not leak entries forever.)
        // Uses monotonic `Instant` offsets — a backward wall-clock step cannot
        // perturb this.
        let now = Instant::now();
        let id = "expiring-cccccccccccccccccccccccccccccccccccccccccccccccccc";

        assert!(
            claim_event_id(id, now).is_ok(),
            "initial claim should succeed"
        );

        // Within the TTL → still a replay.
        assert!(matches!(
            claim_event_id(id, now + REPLAY_CACHE_TTL - Duration::from_secs(1)),
            Err(Nip98ValidationError::TokenReplayed)
        ));

        // At/after the TTL boundary → the old entry has expired, so it is
        // accepted again (and re-recorded at the new timestamp).
        assert!(
            claim_event_id(id, now + REPLAY_CACHE_TTL).is_ok(),
            "expired entry must be reclaimable"
        );
    }

    #[test]
    fn test_claim_in_cap_boundary_fails_closed() {
        // Pin the hard-cap semantics on an ISOLATED map (not the process-global
        // cache) so this test neither floods other tests nor needs 100k inserts.
        let now = Instant::now();
        let mut cache: HashMap<String, Instant> = HashMap::new();
        let cap = 2;

        assert!(claim_in(&mut cache, "cap-id-1", now, cap).is_ok());
        assert!(claim_in(&mut cache, "cap-id-2", now, cap).is_ok());

        // At capacity with only LIVE entries: a fresh id must be rejected
        // (fail closed), never admitted by evicting a live entry.
        assert!(matches!(
            claim_in(&mut cache, "cap-id-3", now, cap),
            Err(Nip98ValidationError::ReplayCacheFull)
        ));
        assert_eq!(cache.len(), cap, "rejected claim must not grow the map");
        assert!(
            cache.contains_key("cap-id-1") && cache.contains_key("cap-id-2"),
            "live entries must never be evicted to admit a new claim"
        );

        // A replay of an already-cached id still reports TokenReplayed (the
        // replay check precedes the capacity check).
        assert!(matches!(
            claim_in(&mut cache, "cap-id-1", now + Duration::from_secs(1), cap),
            Err(Nip98ValidationError::TokenReplayed)
        ));

        // Once the resident entries expire, pruning frees capacity and new
        // claims are admitted again.
        let after_ttl = now + REPLAY_CACHE_TTL;
        assert!(
            claim_in(&mut cache, "cap-id-3", after_ttl, cap).is_ok(),
            "expired entries must free capacity for new claims"
        );
    }

    #[test]
    fn test_claim_event_id_atomic_under_concurrency() {
        // Race N threads claiming the SAME id through a barrier so they collide
        // as tightly as the scheduler allows. Exactly one must win; the rest must
        // see TokenReplayed. Proves the check-and-insert is atomic (no TOCTOU).
        use std::sync::{Arc, Barrier};

        const THREADS: usize = 16;
        let id = "concurrent-dddddddddddddddddddddddddddddddddddddddddddddddd";
        let now = Instant::now();
        let barrier = Arc::new(Barrier::new(THREADS));

        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    claim_event_id(id, now)
                })
            })
            .collect();

        let mut ok = 0usize;
        let mut replayed = 0usize;
        for h in handles {
            match h.join().expect("thread panicked") {
                Ok(()) => ok += 1,
                Err(Nip98ValidationError::TokenReplayed) => replayed += 1,
                Err(other) => panic!("unexpected error: {other:?}"),
            }
        }

        assert_eq!(ok, 1, "exactly one claim must win, got {ok}");
        assert_eq!(
            replayed,
            THREADS - 1,
            "all other claims must be rejected as replays, got {replayed}"
        );
    }

    /// Corrupt the `sig` field of a signed token while preserving its event id
    /// (the Nostr id is the hash of the *unsigned* fields, so flipping the
    /// signature does not change it). Lets us prove a signature failure carrying
    /// id X does not consume X.
    fn token_with_broken_signature(keys: &Keys, url: &str, method: &str) -> (String, String) {
        let config = Nip98Config {
            url: url.to_string(),
            method: method.to_string(),
            body: None,
        };
        let token = generate_nip98_token(keys, &config).expect("generate");
        let decoded = BASE64.decode(&token).expect("decode");
        let mut event: Nip98Event =
            serde_json::from_str(&String::from_utf8(decoded).expect("utf8")).expect("parse");
        let id = event.id.clone();

        // Flip the leading hex nibble of the signature — still valid hex, but no
        // longer a signature over this event, so `verify()` fails.
        let mut sig_chars: Vec<char> = event.sig.chars().collect();
        sig_chars[0] = if sig_chars[0] == '0' { '1' } else { '0' };
        event.sig = sig_chars.into_iter().collect();

        let json = serde_json::to_string(&event).expect("serialize");
        (BASE64.encode(json.as_bytes()), id)
    }

    #[test]
    fn test_invalid_signature_does_not_burn_id() {
        // A tampered signature must fail with InvalidSignature AND leave the id
        // unclaimed, so the legitimate holder can still use their token.
        let keys = Keys::generate();
        let url = "http://localhost:3030/pods/burn-sig/";
        let method = "GET";

        let (bad_token, id) = token_with_broken_signature(&keys, url, method);
        let bad = validate_nip98_token(&bad_token, url, method, None);
        assert!(
            matches!(bad, Err(Nip98ValidationError::InvalidSignature)),
            "tampered token must fail signature check, got {bad:?}"
        );

        // The id must still be free — prove it via a direct claim.
        assert!(
            claim_event_id(&id, Instant::now()).is_ok(),
            "a failed-signature validation must not consume the event id"
        );
    }

    #[test]
    fn test_failed_checks_do_not_burn_id() {
        // URL-, method-, and freshness-failures all short-circuit before the
        // single-use claim, so none of them may consume the token's id. Each
        // sub-case uses a FRESH keypair: two NIP-98 events with identical content
        // signed in the same wall-clock second hash to the same event id, which
        // would otherwise cross-contaminate the cases.
        let url = "http://localhost:3030/pods/burn-checks/";
        let method = "GET";
        let config = Nip98Config {
            url: url.to_string(),
            method: method.to_string(),
            body: None,
        };

        // URL mismatch: fails before the claim, so the correct-URL retry succeeds
        // and only then is the id consumed (a subsequent replay is rejected).
        let keys_url = Keys::generate();
        let token = generate_nip98_token(&keys_url, &config).expect("generate");
        assert!(matches!(
            validate_nip98_token(&token, "http://localhost:3030/pods/other/", method, None),
            Err(Nip98ValidationError::UrlMismatch { .. })
        ));
        assert!(
            validate_nip98_token(&token, url, method, None).is_ok(),
            "url-mismatch failure must not consume the id"
        );
        assert!(
            matches!(
                validate_nip98_token(&token, url, method, None),
                Err(Nip98ValidationError::TokenReplayed)
            ),
            "the id must be consumed only by the successful validation"
        );

        // Method mismatch on a fresh keypair.
        let keys_method = Keys::generate();
        let token2 = generate_nip98_token(&keys_method, &config).expect("generate");
        let id2 = extract_id(&token2);
        assert!(matches!(
            validate_nip98_token(&token2, url, "POST", None),
            Err(Nip98ValidationError::MethodMismatch { .. })
        ));
        assert!(
            claim_event_id(&id2, Instant::now()).is_ok(),
            "method-mismatch failure must not consume the id"
        );

        // Stale timestamp — a token far in the past fails freshness before the
        // claim, so its id stays free.
        let keys_stale = Keys::generate();
        let stale =
            signed_token_with_offset(&keys_stale, url, method, -(TOKEN_MAX_AGE_SECONDS + 120));
        let id_stale = extract_id(&stale);
        assert!(matches!(
            validate_nip98_token(&stale, url, method, None),
            Err(Nip98ValidationError::TokenExpired(_))
        ));
        assert!(
            claim_event_id(&id_stale, Instant::now()).is_ok(),
            "stale-timestamp failure must not consume the id"
        );
    }

    /// Decode a token and return its event id (test helper).
    fn extract_id(token: &str) -> String {
        let decoded = BASE64.decode(token).expect("decode");
        let event: Nip98Event =
            serde_json::from_str(&String::from_utf8(decoded).expect("utf8")).expect("parse");
        event.id
    }

    // ---- ADR-2002: exact freshness / TTL boundaries ------------------------

    /// A fresh map for the boundary tests, so the process-global cache is never
    /// touched and the tests can run in any order.
    fn fresh_cache() -> HashMap<String, Instant> {
        HashMap::new()
    }

    /// The TTL boundary is exact and half-open: an entry is a replay for
    /// strictly less than `REPLAY_CACHE_TTL`, and free at exactly the TTL.
    #[test]
    fn ttl_boundary_is_exact_and_half_open() {
        let base = Instant::now();
        let mut cache = fresh_cache();
        claim_in(&mut cache, "id", base, REPLAY_CACHE_MAX_ENTRIES).expect("first claim");

        // One nanosecond before the TTL: still a replay.
        let just_inside = base + REPLAY_CACHE_TTL - Duration::from_nanos(1);
        assert!(
            matches!(
                claim_in(&mut cache, "id", just_inside, REPLAY_CACHE_MAX_ENTRIES),
                Err(Nip98ValidationError::TokenReplayed)
            ),
            "an entry one nanosecond short of the TTL is still live"
        );

        // Exactly at the TTL: expired, so the id is claimable again.
        let at_ttl = base + REPLAY_CACHE_TTL;
        assert!(
            claim_in(&mut cache, "id", at_ttl, REPLAY_CACHE_MAX_ENTRIES).is_ok(),
            "an entry at exactly the TTL has expired"
        );
    }

    /// Re-claiming refreshes the entry, so the TTL runs from the latest claim
    /// rather than the first.
    #[test]
    fn a_reclaim_restarts_the_ttl() {
        let base = Instant::now();
        let mut cache = fresh_cache();
        claim_in(&mut cache, "id", base, REPLAY_CACHE_MAX_ENTRIES).unwrap();
        let expired = base + REPLAY_CACHE_TTL;
        claim_in(&mut cache, "id", expired, REPLAY_CACHE_MAX_ENTRIES).unwrap();

        // The TTL now runs from `expired`, not from `base`.
        assert!(matches!(
            claim_in(
                &mut cache,
                "id",
                expired + REPLAY_CACHE_TTL - Duration::from_nanos(1),
                REPLAY_CACHE_MAX_ENTRIES
            ),
            Err(Nip98ValidationError::TokenReplayed)
        ));
    }

    /// A backward monotonic step (which should be impossible, but the code
    /// guards for it) must never shorten an entry's life.
    #[test]
    fn a_backward_clock_step_does_not_expire_an_entry() {
        let base = Instant::now() + REPLAY_CACHE_TTL * 2;
        let mut cache = fresh_cache();
        claim_in(&mut cache, "id", base, REPLAY_CACHE_MAX_ENTRIES).unwrap();

        // `now` before `seen_at`: saturating_duration_since clamps to zero, so
        // the entry is still live and the claim is refused.
        let stepped_back = base - REPLAY_CACHE_TTL;
        assert!(matches!(
            claim_in(&mut cache, "id", stepped_back, REPLAY_CACHE_MAX_ENTRIES),
            Err(Nip98ValidationError::TokenReplayed)
        ));
    }

    /// The TTL is exactly twice the freshness window, so an id stays claimed for
    /// the whole period in which its token could still pass the freshness check.
    #[test]
    fn ttl_covers_the_entire_freshness_window() {
        assert_eq!(
            REPLAY_CACHE_TTL,
            Duration::from_secs(2 * TOKEN_MAX_AGE_SECONDS as u64),
            "the TTL must outlive the widest window a token can be fresh in"
        );
    }

    /// The capacity ceiling is exact: the last slot is usable, the next is not,
    /// and a full cache fails closed rather than evicting a live entry.
    #[test]
    fn capacity_boundary_is_exact_and_fails_closed() {
        let base = Instant::now();
        let mut cache = fresh_cache();
        for i in 0..3 {
            claim_in(&mut cache, &format!("id-{i}"), base, 3).expect("within capacity");
        }
        assert_eq!(cache.len(), 3);

        // The next distinct id has nowhere to go.
        assert!(matches!(
            claim_in(&mut cache, "id-overflow", base, 3),
            Err(Nip98ValidationError::ReplayCacheFull)
        ));

        // A full cache still recognises a replay — capacity exhaustion must not
        // open a hole in the single-use guarantee.
        assert!(matches!(
            claim_in(&mut cache, "id-0", base, 3),
            Err(Nip98ValidationError::TokenReplayed)
        ));

        // And it must not have evicted the live entry to make room.
        assert_eq!(cache.len(), 3);
        assert!(cache.contains_key("id-0"));
    }

    /// Once entries expire, the space they occupied becomes usable again.
    #[test]
    fn expired_entries_free_capacity() {
        let base = Instant::now();
        let mut cache = fresh_cache();
        for i in 0..3 {
            claim_in(&mut cache, &format!("id-{i}"), base, 3).unwrap();
        }
        assert!(matches!(
            claim_in(&mut cache, "new", base, 3),
            Err(Nip98ValidationError::ReplayCacheFull)
        ));

        let later = base + REPLAY_CACHE_TTL;
        assert!(
            claim_in(&mut cache, "new", later, 3).is_ok(),
            "expired entries must be pruned to make room"
        );
    }

    // ---- ADR-2002: route-specific body binding -----------------------------

    /// Build a signed token, optionally binding a body.
    fn token_for(keys: &Keys, url: &str, method: &str, body: Option<&str>) -> String {
        generate_nip98_token(
            keys,
            &Nip98Config {
                url: url.to_string(),
                method: method.to_string(),
                body: body.map(str::to_string),
            },
        )
        .expect("token")
    }

    /// The reproduced gap: a token with no `payload` tag authenticated ANY
    /// body, because the comparison only ran when both halves were present.
    /// `BodyBinding::Required` closes it.
    #[test]
    fn required_binding_rejects_an_unbound_body() {
        let keys = Keys::generate();
        let url = "https://example.org/api/mutate";
        let unbound = token_for(&keys, url, "POST", None);

        // Refused through the shared entry point, which accepted it until the
        // conformance corpus was run (ADR-2002, 2026-12-21).
        assert!(matches!(
            validate_nip98_token(&unbound, url, "POST", Some("{\"drop\":\"everything\"}")),
            Err(Nip98ValidationError::PayloadHashMissing)
        ));

        // The route-declared policy refuses it too.
        assert!(matches!(
            validate_nip98_token_bound(
                &unbound,
                url,
                "POST",
                Some("{\"drop\":\"everything\"}"),
                BodyBinding::Required,
            ),
            Err(Nip98ValidationError::PayloadHashMissing)
        ));
    }

    /// A correctly bound body passes under the strict policy.
    #[test]
    fn required_binding_accepts_a_matching_body() {
        let keys = Keys::generate();
        let url = "https://example.org/api/mutate";
        let body = "{\"value\":1}";
        let bound = token_for(&keys, url, "POST", Some(body));

        assert!(
            validate_nip98_token_bound(&bound, url, "POST", Some(body), BodyBinding::Required)
                .is_ok()
        );
    }

    /// A substituted body is refused even though the token itself is valid.
    #[test]
    fn required_binding_rejects_a_substituted_body() {
        let keys = Keys::generate();
        let url = "https://example.org/api/mutate";
        let bound = token_for(&keys, url, "POST", Some("{\"value\":1}"));

        assert!(matches!(
            validate_nip98_token_bound(
                &bound,
                url,
                "POST",
                Some("{\"value\":999}"),
                BodyBinding::Required
            ),
            Err(Nip98ValidationError::PayloadHashMismatch)
        ));
    }

    /// A body-binding route handed a token whose tag has no body to match is
    /// refused: the token belongs to a different request.
    #[test]
    fn required_binding_rejects_a_tag_without_a_body() {
        let keys = Keys::generate();
        let url = "https://example.org/api/mutate";
        let bound = token_for(&keys, url, "POST", Some("{\"value\":1}"));

        assert!(matches!(
            validate_nip98_token_bound(&bound, url, "POST", None, BodyBinding::Required),
            Err(Nip98ValidationError::PayloadHashMismatch)
        ));
    }

    /// A no-body route refuses a token that carries a payload tag.
    #[test]
    fn no_body_binding_rejects_a_payload_tag() {
        let keys = Keys::generate();
        let url = "https://example.org/api/read";
        let bound = token_for(&keys, url, "GET", Some("{\"value\":1}"));

        assert!(matches!(
            validate_nip98_token_bound(&bound, url, "GET", None, BodyBinding::NoBody),
            Err(Nip98ValidationError::UnexpectedPayloadHash)
        ));

        // A tagless token is exactly what a no-body route expects.
        let plain = token_for(&keys, url, "GET", None);
        assert!(validate_nip98_token_bound(&plain, url, "GET", None, BodyBinding::NoBody).is_ok());
    }

    /// A caller that has not read the body still authenticates a token that
    /// carries a payload tag; one that supplies a body has it checked.
    #[test]
    fn the_default_policy_is_strict_and_the_shared_one_checks_a_supplied_body() {
        // The DEFAULT for a newly written route is the strict one...
        assert_eq!(BodyBinding::default(), BodyBinding::Required);

        let keys = Keys::generate();
        let url = "https://example.org/api/mutate";
        let bound = token_for(&keys, url, "POST", Some("{\"a\":1}"));
        // A substituted body is refused by the shared entry point...
        assert!(matches!(
            validate_nip98_token(&bound, url, "POST", Some("{\"a\":2}")),
            Err(Nip98ValidationError::PayloadHashMismatch)
        ));
        // ...and a caller with no body in hand is not refused for the tag.
        assert!(validate_nip98_token(&bound, url, "POST", None).is_ok());
    }

    /// Every binding policy claims the event id exactly once, so declaring a
    /// stricter policy does not weaken the single-use guarantee.
    #[test]
    fn a_rejected_binding_does_not_burn_the_event_id() {
        let keys = Keys::generate();
        let url = "https://example.org/api/mutate";
        let unbound = token_for(&keys, url, "POST", None);

        // Rejected on the binding policy, before the claim.
        assert!(validate_nip98_token_bound(
            &unbound,
            url,
            "POST",
            Some("body"),
            BodyBinding::Required
        )
        .is_err());

        // The id was never spent, so a correctly bound use still succeeds.
        assert!(
            validate_nip98_token_bound(&unbound, url, "POST", None, BodyBinding::Required).is_ok(),
            "a binding rejection must not consume the token"
        );
    }
}
