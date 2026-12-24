// src/services/canonical_iri.rs
//! Canonical IRI scheme, diacritic-preserving slugifier, and deterministic
//! node-ID hashing with collision detection.
//!
//! Implements ADR-100 (D1, D2) and PRD-018 WS-0. This module is the single
//! source of truth for:
//!
//! - **Slugs** (`slugify`): NFKD normalisation + combining-mark stripping
//!   (deterministic transliteration). `Café` → `cafe`, `Naïve` → `naive`,
//!   `Δelta` → `delta` where a Latin fold exists; non-foldable scripts keep
//!   their code points and are dash-segmented. Identical inputs always yield
//!   identical slugs across runs and machines. The original `rdfs:label` is
//!   retained verbatim by callers — slugs never replace labels.
//! - **Canonical IRIs** (`canonical_iri`): `vc:{domain}/{slug}` over the
//!   existing `https://narrativegoldmine.com/ns/v1#` base (ADR-100 D1),
//!   reusing the existing named-graph and content-addressed-axiom discipline.
//! - **Deterministic node IDs** (`NodeIdHasher`): a seeded SHA-256 derivation
//!   (replaces the non-deterministic `DefaultHasher`). Different pages
//!   that share an ID are reported by each sync (`identities_sharing_a_node`).
//!
//! ## Why SHA-256, not `DefaultHasher`
//!
//! `std::collections::hash_map::DefaultHasher` is SipHash with a
//! process-randomised seed in some std configurations and, regardless, is
//! explicitly documented as *not* stable across Rust releases. Persisted node
//! IDs MUST be stable across runs, machines, and toolchains, so we derive from
//! SHA-256 over a fixed seed + the canonical slug. This is the same content-
//! addressing discipline already used for axiom IRIs (`sha256-12`).

use std::collections::{BTreeMap, BTreeSet};

use unicode_normalization::UnicodeNormalization;

/// The `vc:` namespace base (ADR-100 D1; reuses the existing constant).
pub const VC_NS: &str = "https://narrativegoldmine.com/ns/v1#";

/// Fixed seed mixed into every node-ID hash so the derivation is stable and
/// namespaced (changing this constant would re-mint every ID — it never
/// changes without a migration). ADR-100 D2.
const NODE_ID_SEED: &str = "vc:node-id:v1:";

/// Diacritic-preserving deterministic slugifier (ADR-100 D2).
///
/// Algorithm:
/// 1. NFKD-decompose so each accented glyph splits into base + combining mark
///    (`é` → `e` + U+0301). This is the standards-grade, locale-independent
///    transliteration step the ADR mandates.
/// 2. Drop combining marks (Unicode category Mn) so the base character
///    survives — this preserves information (`Café`→`cafe`) rather than
///    dropping the whole character as the old ASCII-only slugifier did.
/// 3. Lowercase; keep alphanumerics (any script that survived NFKD);
///    collapse every other run to a single `-`; trim leading/trailing `-`.
/// 4. Empty result → `"unnamed"` sentinel.
///
/// Determinism: NFKD and the Mn-stripping table are fixed by the Unicode
/// version pinned in `unicode-normalization`; the same input always produces
/// the same output. The original label is never mutated by this function.
pub fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_dash = true; // suppress a leading dash

    for c in input.nfkd() {
        if is_combining_mark(c) {
            // Diacritic dropped after its base char was already emitted.
            continue;
        }
        if c.is_alphanumeric() {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("unnamed");
    }
    out
}

/// True for Unicode combining marks (general category Mn / Mc / Me). After
/// NFKD these are the decomposed diacritics we strip. We approximate the
/// category with the canonical combining-class table exposed by
/// `unicode-normalization` plus the well-known combining-mark ranges, which
/// is sufficient and deterministic for the Latin/Greek/Cyrillic corpus.
fn is_combining_mark(c: char) -> bool {
    // Combining Diacritical Marks and the common extension blocks. NFKD only
    // ever emits marks from these ranges for the scripts in our corpus.
    matches!(c as u32,
        0x0300..=0x036F | // Combining Diacritical Marks
        0x1AB0..=0x1AFF | // Combining Diacritical Marks Extended
        0x1DC0..=0x1DFF | // Combining Diacritical Marks Supplement
        0x20D0..=0x20FF | // Combining Diacritical Marks for Symbols
        0xFE20..=0xFE2F   // Combining Half Marks
    )
}

/// Mint the canonical entity IRI `vc:{domain}/{slug}` (ADR-100 D1).
///
/// `domain` is the node's registered `source_domain` (already a slug); `basis`
/// is the human label / page name that is slugified for the local part. Both
/// are slug-normalised so the IRI is stable and collision-resistant.
pub fn canonical_iri(domain: &str, basis: &str) -> String {
    let d = slugify(domain);
    let s = slugify(basis);
    format!("{VC_NS}{d}/{s}")
}

/// Deterministic node-ID derivation (ADR-100 D2).
pub struct NodeIdHasher;

impl NodeIdHasher {
    /// Pure, stateless derivation: seeded SHA-256 over the canonical slug,
    /// folded to the 31-bit `[1, 0x7FFF_FFFE]` range (0 reserved as sentinel;
    /// stays clear of the high flag bits the binary protocol reserves).
    pub fn derive_id(slug: &str) -> u32 {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(NODE_ID_SEED.as_bytes());
        hasher.update(slug.as_bytes());
        let digest = hasher.finalize();
        let mut bytes = [0u8; 4];
        bytes.copy_from_slice(&digest[..4]);
        // Mask to 31 bits, then map 0 → 1 so the sentinel is never produced.
        let raw = u32::from_be_bytes(bytes) & 0x7FFF_FFFF;
        if raw == 0 {
            1
        } else {
            raw
        }
    }
}

/// The page identities that end up on one node although they differ, a group for each such node:
/// their slugs are the same (`C` and `C++`), or the 31-bit hashes of their slugs are. Only one
/// page of a group gets into the graph.
pub fn identities_sharing_a_node(identities: impl IntoIterator<Item = String>) -> Vec<Vec<String>> {
    let mut by_id: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    for identity in identities {
        let id = NodeIdHasher::derive_id(&slugify(&identity));
        by_id.entry(id).or_default().insert(identity);
    }
    by_id
        .into_values()
        .filter(|identities| identities.len() > 1)
        .map(|identities| identities.into_iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- Slugifier: Latin fixture (ADR-100 verification) -----------------

    #[test]
    fn slugify_ascii_basic() {
        assert_eq!(
            slugify("Renaissance Architecture"),
            "renaissance-architecture"
        );
        assert_eq!(slugify("OWL 2 EL!"), "owl-2-el");
        assert_eq!(slugify("---weird---"), "weird");
        assert_eq!(slugify(""), "unnamed");
        assert_eq!(slugify("   "), "unnamed");
    }

    #[test]
    fn slugify_preserves_diacritics_by_folding() {
        // The OLD slugifier dropped these characters entirely, collapsing
        // distinct terms. NFKD + mark-strip folds them to their base letter
        // so information survives and `Café`/`Cafe` map to the SAME slug
        // (intended: they are the same concept) — not to empty/garbage.
        assert_eq!(slugify("Café"), "cafe");
        assert_eq!(slugify("Cafe"), "cafe");
        assert_eq!(slugify("Naïve Bayes"), "naive-bayes");
        assert_eq!(slugify("Gödel"), "godel");
        assert_eq!(slugify("Schrödinger"), "schrodinger");
        assert_eq!(slugify("Évariste Galois"), "evariste-galois");
    }

    #[test]
    fn slugify_non_latin_keeps_codepoints_deterministically() {
        // Non-Latin scripts have no Latin NFKD fold; they survive as their
        // own alphanumerics and segment on punctuation/space. The contract is
        // determinism + non-collapse, not transliteration to ASCII.
        let a = slugify("Δelta Function");
        let b = slugify("Δelta Function");
        assert_eq!(a, b, "must be deterministic");
        // 'Δ' lowercases to 'δ' and is alphanumeric, so it is retained.
        assert_eq!(a, "δelta-function");

        // Cyrillic: deterministic, segmented, not dropped.
        let c1 = slugify("Граф знаний");
        let c2 = slugify("Граф знаний");
        assert_eq!(c1, c2);
        assert!(c1.contains('-'));
        assert!(!c1.is_empty());
    }

    #[test]
    fn slugify_is_idempotent() {
        let once = slugify("Café del Mar");
        let twice = slugify(&once);
        assert_eq!(once, twice);
    }

    // --- Canonical IRI ---------------------------------------------------

    #[test]
    fn canonical_iri_shape() {
        assert_eq!(
            canonical_iri("artificial-intelligence", "Transformer Models"),
            "https://narrativegoldmine.com/ns/v1#artificial-intelligence/transformer-models"
        );
        // Domain is also slugified (defensive against unnormalised input).
        assert_eq!(
            canonical_iri("Spatial Computing", "AR Headset"),
            "https://narrativegoldmine.com/ns/v1#spatial-computing/ar-headset"
        );
    }

    // --- Deterministic node-ID hash + collision rejection ----------------

    #[test]
    fn node_id_is_stable_across_calls() {
        let a = NodeIdHasher::derive_id("transformer-models");
        let b = NodeIdHasher::derive_id("transformer-models");
        assert_eq!(a, b);
        assert_ne!(a, 0, "0 is the reserved sentinel");
        // Stays clear of the high flag bit the binary protocol reserves.
        assert_eq!(a & 0x8000_0000, 0);
    }

    #[test]
    fn node_id_same_slug_via_different_casing_collapses() {
        // page name vs IRI-local-name vs lowercased all resolve identically.
        let id = |name| NodeIdHasher::derive_id(&slugify(name));
        assert_eq!(id("Camera"), id("camera"));
    }

    #[test]
    fn different_pages_on_one_node_are_found() {
        let shared =
            |names: &[&str]| identities_sharing_a_node(names.iter().map(|n| n.to_string()));
        // Two different slugs with the same hash.
        let id = |name| NodeIdHasher::derive_id(&slugify(name));
        assert_eq!(id("Page 16092"), id("Page 44560"));
        assert_eq!(
            shared(&["Page 44560", "Camera", "Page 16092", "Lens"]),
            [["Page 16092", "Page 44560"]]
        );
        assert_eq!(shared(&["C++", "D", "C"]), [["C", "C++"]]);
        // One page listed twice, as a working twin of a knowledge page is.
        assert!(shared(&["Camera", "Lens", "Camera"]).is_empty());
    }
}
