//! The estate's NIP-98 conformance corpus, run through this server's verifier.
//!
//! `tests/fixtures/nip98/v1/` is a verbatim copy of the forum's
//! `contracts/nip98/v1/`; `tests/fixtures/UPSTREAM_PINS.md` records the commit
//! it came from. The copy is never edited:
//! [`the_vendored_corpus_matches_its_pinned_hashes`] fails if it drifts.
//!
//! Each vector is presented to [`validate_nip98_token_at`], the function every
//! public entry point ends in, with the vector's clock and an empty replay
//! state filled by the production admission code. The corpus is run once per
//! way a caller can present a request body ([`Caller`]). Where a caller's
//! answer differs from the corpus, the vector is listed in that caller's known
//! differences with the reason; an expectation is never changed.

use super::*;
use std::collections::BTreeMap;

const VECTORS: &[u8] = include_bytes!("../../../tests/fixtures/nip98/v1/vectors.json");
const README: &[u8] = include_bytes!("../../../tests/fixtures/nip98/v1/README.md");
const MANIFEST: &str = include_str!("../../../tests/fixtures/nip98/v1/MANIFEST.sha256");

/// SHA-256 of the vendored manifest, which in turn pins the other two files, so
/// a corpus edited together with its manifest is still caught.
const MANIFEST_SHA256: &str = "d56f8759ef1528b77cf769329aa43e6896ecb7ae7118823fd8500eb06564b79a";

/// Vectors in version 1. Read a re-vendored corpus before changing this.
const VECTOR_COUNT: usize = 17;

#[derive(Deserialize)]
struct Corpus {
    contract: String,
    version: u32,
    outcomes: Vec<String>,
    vectors: Vec<Vector>,
}

#[derive(Deserialize)]
struct Vector {
    case: String,
    authorization_header: String,
    request: Request,
    now: i64,
    max_age_secs: i64,
    expect: Vec<String>,
}

#[derive(Deserialize)]
struct Request {
    method: String,
    url: String,
    body_utf8: Option<String>,
}

/// The ways this server's callers hand a request to the verifier.
#[derive(Clone, Copy, Debug)]
enum Caller {
    /// A route that declares its binding, as `/pay` and the session-key bind do:
    /// [`validate_nip98_token_bound`].
    DeclaresItsBinding,
    /// A caller of [`validate_nip98_token`] that supplies the body.
    SuppliesTheBody,
    /// A caller of [`validate_nip98_token`] that has not read the body and
    /// passes `None`: the REST gate and the header extractors. The
    /// [`SignedBody`](crate::middleware::SignedBody) middleware has compared the
    /// body with the hash the header claims before they run.
    HasNotReadTheBody,
}

impl Caller {
    fn present(self, body: Option<&str>) -> (Option<&str>, BodyBinding) {
        match self {
            Caller::DeclaresItsBinding if body.is_some() => (body, BodyBinding::Required),
            Caller::DeclaresItsBinding => (None, BodyBinding::NoBody),
            Caller::SuppliesTheBody => (body, SHARED_BINDING),
            Caller::HasNotReadTheBody => (None, SHARED_BINDING),
        }
    }

    /// Vectors this caller knowingly answers differently, with what it answers
    /// and why.
    fn known_differences(self) -> &'static [(&'static str, &'static str, &'static str)] {
        match self {
            Caller::DeclaresItsBinding => &[],
            Caller::SuppliesTheBody => &[],
            Caller::HasNotReadTheBody => &[(
                "payload-tag-missing",
                "ok",
                "a body no tag covers is still accepted; refusing it is the owner's choice (ADR-2002)",
            )],
        }
    }
}

fn corpus() -> Corpus {
    serde_json::from_slice(VECTORS).expect("the vendored vectors.json parses")
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// The corpus's outcome code for a result. An error the corpus has no code for
/// comes back as its own text, which matches no expectation.
fn outcome(result: Result<Nip98ValidationResult, Nip98ValidationError>) -> String {
    let code = match result {
        Ok(_) => "ok",
        Err(Nip98ValidationError::UrlMismatch { .. }) => "url_mismatch",
        Err(Nip98ValidationError::MethodMismatch { .. }) => "method_mismatch",
        Err(Nip98ValidationError::PayloadHashMismatch) => "payload_mismatch",
        Err(Nip98ValidationError::PayloadHashMissing) => "missing_payload_tag",
        Err(Nip98ValidationError::TokenExpired(_) | Nip98ValidationError::TokenFromFuture(_)) => {
            "timestamp_expired"
        }
        Err(Nip98ValidationError::InvalidSignature) => "invalid_signature",
        Err(Nip98ValidationError::InvalidKind(_)) => "wrong_kind",
        Err(Nip98ValidationError::TokenReplayed) => "replayed",
        Err(other) => return format!("no corpus code: {other}"),
    };
    code.to_owned()
}

/// Presents a vector's header once per expected outcome, from an empty replay
/// state, and returns the outcome codes in order.
fn present(vector: &Vector, caller: Caller) -> Vec<String> {
    let token = parse_auth_header(&vector.authorization_header).expect("a Nostr header");
    let (body, binding) = caller.present(vector.request.body_utf8.as_deref());
    let mut replay = ReplayState::default();
    vector
        .expect
        .iter()
        .map(|_| {
            if matches!(caller, Caller::HasNotReadTheBody) {
                let body = vector.request.body_utf8.as_deref().unwrap_or("");
                if !crate::middleware::signed_body::body_matches(
                    &vector.authorization_header,
                    body.as_bytes(),
                ) {
                    return "payload_mismatch".to_string();
                }
            }
            outcome(validate_nip98_token_at(
                token,
                &vector.request.url,
                &vector.request.method,
                body,
                binding,
                None,
                vector.now,
                |id, pubkey| {
                    admit_signed_in(
                        &mut replay,
                        id,
                        pubkey,
                        Instant::now(),
                        REPLAY_CACHE_MAX_PER_PUBKEY,
                    )
                },
            ))
        })
        .collect()
}

#[test]
fn the_vendored_corpus_matches_its_pinned_hashes() {
    assert_eq!(
        sha256_hex(MANIFEST.as_bytes()),
        MANIFEST_SHA256,
        "MANIFEST.sha256 is not the pinned one: re-vendor, do not edit"
    );
    let files = BTreeMap::from([("README.md", README), ("vectors.json", VECTORS)]);
    let mut named = Vec::new();
    for line in MANIFEST.lines().filter(|line| !line.trim().is_empty()) {
        let (digest, name) = line.split_once("  ").expect("`<sha256>  <file>`");
        let bytes = files.get(name).expect("a vendored file");
        assert_eq!(
            sha256_hex(bytes),
            digest,
            "{name} differs from the manifest: re-vendor, do not edit"
        );
        named.push(name);
    }
    named.sort_unstable();
    assert!(
        named.iter().eq(files.keys()),
        "the manifest names {named:?}"
    );
}

#[test]
fn every_vector_gives_the_expected_outcome_for_every_caller() {
    let corpus = corpus();
    assert_eq!(corpus.contract, "nip98-conformance");
    assert_eq!(corpus.version, 1);
    assert_eq!(corpus.vectors.len(), VECTOR_COUNT, "vector count");

    let mut failures = Vec::new();
    for caller in [
        Caller::DeclaresItsBinding,
        Caller::SuppliesTheBody,
        Caller::HasNotReadTheBody,
    ] {
        let known = caller.known_differences();
        for (case, _, _) in known {
            assert!(
                corpus.vectors.iter().any(|v| v.case == *case),
                "{caller:?}: the known difference {case} names no vector"
            );
        }
        for vector in &corpus.vectors {
            // The window is a constant here, so a vector with another limit
            // would be judged against the wrong one.
            assert_eq!(
                vector.max_age_secs, TOKEN_MAX_AGE_SECONDS,
                "{}",
                vector.case
            );
            for code in &vector.expect {
                assert!(corpus.outcomes.contains(code), "{}: {code}", vector.case);
            }
            let got = present(vector, caller);
            match known.iter().find(|(case, _, _)| *case == vector.case) {
                None if got == vector.expect => {}
                None => failures.push(format!(
                    "{caller:?} {}: expected {:?}, got {got:?}",
                    vector.case, vector.expect
                )),
                Some(_) if got == vector.expect => failures.push(format!(
                    "{caller:?} {}: now conforms; remove it from the known differences",
                    vector.case
                )),
                Some((_, answer, _)) if got.iter().all(|code| code == answer) => {}
                Some((_, answer, _)) => failures.push(format!(
                    "{caller:?} {}: the known difference is {answer:?}, got {got:?}",
                    vector.case
                )),
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
