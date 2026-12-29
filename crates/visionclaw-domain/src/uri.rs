//! Shared legacy `urn:ngm:*` identifier constructors.
//!
//! The converged `urn:visionclaw:*` minter lives in the server crate
//! (`src/uri/mod.rs`), which re-exports everything here under `uri::ngm` so
//! there is exactly one definition of each legacy scheme. It lives in the
//! domain crate because the *adapters* crate also mints class IRIs, and the
//! server crate is downstream of adapters — a typed mint that only the server
//! could reach would have left the adapter minting by hand, which is precisely
//! the drift ADR-2095 closes.
//!
//! **These constructors mint legacy identifiers on purpose. Nothing new should
//! use them.** New durable identifiers go through the converged
//! `urn:visionclaw:*` kinds.

/// URN namespace prefix for all converged VisionClaw identifiers.
pub const NS: &str = "urn:visionclaw";
/// Content-address prefix (`sha256-12-<12 hex>`).
pub const CONTENT_ADDR_PREFIX: &str = "sha256-12-";
/// Lowercase hex characters after the prefix: the first 6 digest bytes.
pub const CONTENT_ADDR_HEX_LEN: usize = 12;

/// `sha256-12-<12 lowercase hex>` content address over `input` bytes: the first
/// 6 bytes of the SHA-256 digest. Matches the agentbox `sha12()` helper
/// byte-for-byte. The server crate's `uri` module re-exports this, so there is
/// one definition.
pub fn content_address(input: impl AsRef<[u8]>) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(input.as_ref());
    format!("{CONTENT_ADDR_PREFIX}{}", hex::encode(&digest[..6]))
}

/// Is `s` a well-formed content address, `^sha256-12-[0-9a-f]{12}$`: the prefix,
/// exactly [`CONTENT_ADDR_HEX_LEN`] lowercase hex characters and nothing else?
///
/// Emitting a correct address and admitting an incoming one are separate
/// guarantees (ADR-2023). A prefix check alone would admit `sha256-12-`, an
/// upper-case digest and a longer body.
pub fn is_content_address(s: &str) -> bool {
    s.strip_prefix(CONTENT_ADDR_PREFIX).is_some_and(|body| {
        body.len() == CONTENT_ADDR_HEX_LEN
            && body
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Mint `urn:visionclaw:execution:<sha256-12>` (unscoped; owner in `owner_did`).
pub fn execution(content: impl AsRef<[u8]>) -> String {
    format!("{NS}:execution:{}", content_address(content))
}

/// Mint `urn:visionclaw:candidate:<sha256-12>` (unscoped): a question about
/// public pages, which is never a graph node (ADR-2280).
///
/// `content` is `Question::canonical_bytes()` of the `visionclaw-candidate`
/// crate and nothing else: kind, pages and subject, never the generation or the
/// method. Only the server mints, when it loads a run. 12 hex digits are 48
/// bits, so the store also keeps the full SHA-256 and refuses two questions
/// under one identifier.
pub fn candidate(content: impl AsRef<[u8]>) -> String {
    format!("{NS}:candidate:{}", content_address(content))
}

/// The agent identifier the Whelk reasoner records its activities under. A
/// recorded exception to the grammar `parse` reads (it has no agent kind); the
/// bytes are stored in provenance, so they do not change.
pub const WHELK_REASONER_AGENT: &str = "urn:visionclaw:agent:whelk-reasoner";

/// The prefix of a store-content generation id (ADR-2128). Deliberately not the
/// `owl:versionIRI` namespace.
pub const STORE_GENERATION_PREFIX: &str = "urn:visionclaw:generation:store:";

/// `urn:visionclaw:linked:<slug>`: the node of a wikilink target that the
/// JSON-LD ingest has not seen a page for (ADR-100 D2).
pub fn linked_page(slug: &str) -> String {
    format!("urn:visionclaw:linked:{slug}")
}

/// Legacy `urn:ngm:*` identifier constructors and parsers.
pub mod ngm {
    /// `urn:ngm:class:<slug>` — the canonical legacy OWL class IRI prefix.
    ///
    /// The `<slug>` component is the lowercase, dash-separated local name
    /// produced by the callers' slugifiers (`slug()` in the Oxigraph ontology
    /// repository, `slugify()` in the elevation actor).
    pub const CLASS_PREFIX: &str = vault_core::vocabulary::DEFAULT_CLASS_NAMESPACE;

    /// Mint the canonical legacy class IRI from an already-slugified local
    /// name.
    ///
    /// Infallible by design, mirroring `ngm::node_iri`: the constructor never
    /// rewrites what it is handed, so every existing emitted IRI is reproduced
    /// byte-for-byte. Callers slugify first; [`parse_class_iri`] is the paired
    /// validator and rejects the degenerate empty slug.
    pub fn class_iri(slug: &str) -> String {
        format!("{CLASS_PREFIX}{slug}")
    }

    /// Parse a legacy class IRI back into its slug.
    ///
    /// Paired with [`class_iri`]: `parse_class_iri(&class_iri(s)) == Some(s)`
    /// for every non-empty `s`. An empty slug is rejected — `urn:ngm:class:`
    /// on its own names nothing.
    pub fn parse_class_iri(iri: &str) -> Option<&str> {
        match iri.strip_prefix(CLASS_PREFIX) {
            Some(slug) if !slug.is_empty() => Some(slug),
            _ => None,
        }
    }

    /// Is `s` already a legacy class IRI?
    ///
    /// Used by mint sites that prefer an explicit stored IRI over a
    /// label-derived one, so they can tell the two apart.
    pub fn is_class_iri(s: &str) -> bool {
        parse_class_iri(s).is_some()
    }

    /// `urn:ngm:domain:<slug>` — the legacy IRI of a domain-root node's
    /// `owl_class_iri` (ADR-2021: the corpus sync's domain roots).
    pub const DOMAIN_PREFIX: &str = "urn:ngm:domain:";

    /// Mint the legacy domain IRI from an already-slugified domain name.
    ///
    /// Infallible and non-rewriting, like [`class_iri`]: the persisted form
    /// is frozen, so the bytes are exactly `urn:ngm:domain:<slug>`.
    pub fn domain_iri(slug: &str) -> String {
        format!("{DOMAIN_PREFIX}{slug}")
    }

    /// Parse a legacy domain IRI back into its slug; the empty slug is
    /// rejected. Paired with [`domain_iri`].
    pub fn parse_domain_iri(iri: &str) -> Option<&str> {
        match iri.strip_prefix(DOMAIN_PREFIX) {
            Some(slug) if !slug.is_empty() => Some(slug),
            _ => None,
        }
    }

    /// The IRI of a property that declares none, from its slugified label.
    pub fn property_iri(slug: &str) -> String {
        format!("urn:ngm:property:{slug}")
    }

    /// The IRI an axiom record is stored under, from its content hash.
    pub fn axiom_iri(hash_hex: &str) -> String {
        format!("urn:ngm:axiom:{hash_hex}")
    }

    /// The IRI of an inference run in the store.
    pub fn inference_run_iri(run_id: impl std::fmt::Display) -> String {
        format!("urn:ngm:inference:run:{run_id}")
    }

    /// The IRI a cached single-source shortest-path result is stored under.
    pub fn sssp_cache_iri(source_node_id: u32) -> String {
        format!("urn:ngm:pathcache:sssp:{source_node_id}")
    }

    /// The subject of an enrichment decision whose proposal carries no URN.
    pub fn enrichment_proposal_iri(case_id: &str) -> String {
        format!("urn:ngm:enrichment-proposal:{case_id}")
    }

    /// Is `s` a legacy domain IRI?
    pub fn is_domain_iri(s: &str) -> bool {
        parse_domain_iri(s).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{candidate, content_address, is_content_address, ngm};

    /// The five `sha12` golden vectors of the cross-repo identifier contract,
    /// ported from agentbox `tests/fixtures/federation-identity.v1.json`
    /// (`content_address`, frozen 2026-09-05, agentbox ADR-2025). Inputs are
    /// UTF-8 bytes with no Unicode normalisation: the composed and decomposed
    /// spellings of one grapheme have different addresses by contract.
    const SHA12_GOLDENS: [(&str, &str, &str); 5] = [
        ("empty", "", "sha256-12-e3b0c44298fc"),
        ("ascii", "hello", "sha256-12-2cf24dba5fb0"),
        (
            "json-text",
            r#"{"a":1,"b":[2,3]}"#,
            "sha256-12-efbd0040190f",
        ),
        ("unicode-nfc", "caf\u{e9}", "sha256-12-850f7dc43910"),
        ("unicode-nfd", "cafe\u{301}", "sha256-12-81ef060bcd98"),
    ];

    /// If this test changes, every stored content address, and every join with
    /// an address another repository computed, has been invalidated.
    #[test]
    fn content_address_reproduces_the_sha12_goldens() {
        for (name, input, expected) in SHA12_GOLDENS {
            assert_eq!(content_address(input), expected, "{name}");
        }
    }

    /// The contract's grammar, `^sha256-12-[0-9a-f]{12}$`, checked against the
    /// pattern itself. The rows are the fixture's `precomputed_address_admission`
    /// table plus the shapes a prefix or length check alone would admit.
    #[test]
    fn is_content_address_is_exactly_the_contract_grammar() {
        let grammar = regex::Regex::new("^sha256-12-[0-9a-f]{12}$").expect("pattern");
        let rows = [
            ("sha256-12-0123456789ab", true),
            ("sha256-12-ffffffffffff", true),
            ("sha256-12-", false),
            ("sha256-12-zzzzzzzzzzzz", false),
            ("sha256-12-0123456789AB", false),
            ("sha256-12-0123456789abcdef", false),
            ("sha256-12-0123456789a", false),
            ("sha256-16-0123456789ab", false),
            ("SHA256-12-0123456789ab", false),
            ("sha256-12-0123456789ab\n", false),
            (" sha256-12-0123456789ab", false),
            ("sha256-12-01234567\u{e9}ab", false),
            ("0123456789ab", false),
            ("", false),
        ];
        for (address, accept) in rows {
            assert_eq!(grammar.is_match(address), accept, "pattern: {address:?}");
            assert_eq!(is_content_address(address), accept, "{address:?}");
        }
        for (name, input, _) in SHA12_GOLDENS {
            let address = content_address(input);
            assert!(grammar.is_match(&address), "{name}: {address}");
            assert!(is_content_address(&address), "{name}: {address}");
        }
    }

    /// T4: the fixed identifiers of `tests/candidate-vectors.json`, minted from
    /// their hashed bytes. `visionclaw-candidate` makes the same bytes from the
    /// questions. If this test changes, every stored candidate is orphaned.
    #[test]
    fn candidate_reproduces_the_fixed_vectors() {
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../../tests/candidate-vectors.json"))
                .expect("vectors");
        let vectors = file["vectors"].as_array().expect("a list");
        assert!(!vectors.is_empty());
        for vector in vectors {
            let text = |key: &str| vector[key].as_str().expect("text");
            let bytes = hex::decode(text("canonicalHex")).expect("hex");
            let id = candidate(bytes);
            assert_eq!(id, text("id"), "{}", text("name"));
            let address = id
                .strip_prefix("urn:visionclaw:candidate:")
                .expect("the candidate prefix");
            assert!(is_content_address(address), "{address}");
            assert!(address.ends_with(text("short")), "{address}");
            assert!(text("sha256").starts_with(text("short")));
        }
    }

    /// The frozen wire form. If this test changes, every persisted class IRI
    /// in every Oxigraph store and every elevated corpus page has been
    /// invalidated — that is a migration, not an edit.
    #[test]
    fn class_iri_reproduces_the_pre_typed_literal() {
        assert_eq!(
            ngm::class_iri("finality-mechanism"),
            "urn:ngm:class:finality-mechanism"
        );
        // Byte-identical to the raw `format!("urn:ngm:class:{}", slug)` the
        // elevation actor and the ontology repository used before ADR-2095.
        for slug in ["camera", "built-environment", "transformer-models", "x"] {
            assert_eq!(ngm::class_iri(slug), format!("urn:ngm:class:{}", slug));
        }
    }

    #[test]
    fn class_iri_round_trips() {
        for slug in ["camera", "built-environment", "a-b-c-d", "0", "unnamed"] {
            let iri = ngm::class_iri(slug);
            assert!(iri.starts_with(ngm::CLASS_PREFIX));
            assert_eq!(ngm::parse_class_iri(&iri), Some(slug));
            assert!(ngm::is_class_iri(&iri));
        }
    }

    /// These bytes are stored; a constructor that changes them orphans data.
    #[test]
    fn stored_identifiers_keep_their_bytes() {
        assert_eq!(ngm::property_iri("has-part"), "urn:ngm:property:has-part");
        assert_eq!(ngm::axiom_iri("0123456789ab"), "urn:ngm:axiom:0123456789ab");
        assert_eq!(ngm::inference_run_iri("r1"), "urn:ngm:inference:run:r1");
        assert_eq!(ngm::sssp_cache_iri(7), "urn:ngm:pathcache:sssp:7");
        assert_eq!(
            ngm::enrichment_proposal_iri("c1"),
            "urn:ngm:enrichment-proposal:c1"
        );
        assert_eq!(super::linked_page("a-b"), "urn:visionclaw:linked:a-b");
        assert_eq!(ngm::CLASS_PREFIX, "urn:ngm:class:");
    }

    #[test]
    fn parse_class_iri_rejects_non_class_iris() {
        // Empty slug — `slugify()` can return "" for an all-punctuation label.
        assert_eq!(ngm::parse_class_iri(&ngm::class_iri("")), None);
        assert_eq!(ngm::parse_class_iri("urn:ngm:class:"), None);
        assert_eq!(ngm::parse_class_iri("urn:ngm:node:5"), None);
        assert_eq!(ngm::parse_class_iri("urn:ngm:property:has-part"), None);
        assert_eq!(
            ngm::parse_class_iri("urn:visionclaw:concept:xr:camera"),
            None
        );
        assert_eq!(ngm::parse_class_iri(""), None);
        assert!(!ngm::is_class_iri("urn:ngm:class:"));
    }

    /// A slug containing `:` still round-trips — the tail is opaque, so the
    /// parser must not split it.
    #[test]
    fn parse_class_iri_treats_the_tail_as_opaque() {
        assert_eq!(ngm::parse_class_iri("urn:ngm:class:a:b"), Some("a:b"));
    }

    /// Frozen wire form of a domain-root `owl_class_iri` (ADR-2021): the typed
    /// mint must reproduce the pre-typed `format!("urn:ngm:domain:{}", slug)`.
    #[test]
    fn domain_iri_reproduces_the_pre_typed_literal() {
        for slug in [
            "infrastructure",
            "knowledge",
            "built-environment",
            "a:b",
            "",
        ] {
            assert_eq!(ngm::domain_iri(slug), format!("urn:ngm:domain:{}", slug));
        }
        assert_eq!(
            ngm::domain_iri("infrastructure"),
            "urn:ngm:domain:infrastructure"
        );
    }

    #[test]
    fn domain_iri_round_trips_and_rejects_foreign_input() {
        for slug in ["infrastructure", "a-b", "0"] {
            assert_eq!(ngm::parse_domain_iri(&ngm::domain_iri(slug)), Some(slug));
        }
        assert_eq!(ngm::parse_domain_iri("urn:ngm:domain:"), None);
        assert_eq!(ngm::parse_domain_iri("urn:ngm:class:camera"), None);
        assert_eq!(ngm::parse_domain_iri(""), None);
        assert!(ngm::is_domain_iri("urn:ngm:domain:infrastructure"));
        assert!(!ngm::is_domain_iri("urn:ngm:domain:"));
        assert!(!ngm::is_domain_iri("urn:ngm:class:camera"));
    }
}
