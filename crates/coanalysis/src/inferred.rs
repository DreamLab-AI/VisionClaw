//! Inferred links, from `crates/vault`'s structural subclass closure.
//!
//! This is the only module that uses `crates/vault`, so a change there is
//! rechecked here. The items called are `vault::model::Corpus::build`,
//! `vault::closure::compute`, and the fields `direct_parents`,
//! `inferred_superclasses` and `inherited_relations` of
//! `vault::closure::Closure`; and, for the candidate bundle alone,
//! `vault::conflicts::analyse` with the kind and subjects of what it finds.
//!
//! The closure is the plain transitive `subClassOf` walk, with relations
//! inherited from ancestors and capped per relation by `vault`. It is **not**
//! the Whelk EL++ closure. `vault` resolves links by its own rule and keys
//! classes by slug, so these counts are not on the same footing as the
//! asserted figures of [`crate::census`].

use std::collections::BTreeSet;

use serde::Serialize;
use vault_core::{Vault, Vocabulary};

/// SHA-256 over `crates/vault/src/closure.rs` and `model.rs` at build time.
pub const CLOSURE_DIGEST: &str = env!("COANALYSIS_CLOSURE_DIGEST");

/// Counts from the structural closure over the public pages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Inferred {
    /// What produced the figures.
    pub method: &'static str,
    /// Commit of `crates/vault` given on the command line.
    pub vault_source_commit: String,
    /// Digest of the two `vault` source files used.
    pub closure_source_digest: String,
    /// Classes, keyed by slug, that the closure holds.
    pub classes: usize,
    /// Direct (asserted) parent entries.
    pub direct_parent_links: usize,
    /// Ancestors that are not direct parents.
    pub inferred_superclass_links: usize,
    /// Of those, the ones whose ancestor is itself a class of the closure.
    pub inferred_superclass_links_to_a_page: usize,
    /// Relation targets inherited from ancestors (capped by `vault`).
    pub inherited_relation_links: usize,
}

fn public_pages(vault: &Vault, vocabulary: &Vocabulary) -> Vault {
    Vault {
        root: vault.root.clone(),
        kind: vault.kind,
        pages: vault.public(Some(vocabulary)).cloned().collect(),
        journals: Vec::new(),
        skipped: Vec::new(),
    }
}

/// What `vault conflicts` finds among the public pages of `vault` in the names of
/// relations: for each contradiction and each circle of `is-a`, the ids of the
/// pages that it names.
#[must_use]
pub fn conflicts(vault: &Vault, vocabulary: &Vocabulary) -> Vec<BTreeSet<String>> {
    let corpus = vault::model::Corpus::build(&public_pages(vault, vocabulary), vocabulary);
    let report = vault::conflicts::analyse(&corpus, "low");
    let of_relations = ["RELATION_CONTRADICTION", "SUBCLASS_CYCLE"];
    let found = report.conflicts.into_iter();
    found
        .filter(|conflict| of_relations.contains(&conflict.kind.as_str()))
        .map(|conflict| {
            let named = corpus.records.iter();
            named
                .filter(|record| conflict.subjects.contains(&record.iri))
                .map(|record| record.page_id.clone())
                .collect()
        })
        .collect()
}

/// Run the closure over the public pages of `vault` only.
#[must_use]
pub fn count(vault: &Vault, vocabulary: &Vocabulary, vault_source_commit: &str) -> Inferred {
    let public = public_pages(vault, vocabulary);
    let closure = vault::closure::compute(&vault::model::Corpus::build(&public, vocabulary));
    let classes: BTreeSet<&String> = closure.direct_parents.keys().collect();
    Inferred {
        method: "crates/vault structural subclass closure with inherited relations; not Whelk EL++",
        vault_source_commit: vault_source_commit.to_owned(),
        closure_source_digest: CLOSURE_DIGEST.to_owned(),
        classes: classes.len(),
        direct_parent_links: closure.direct_parents.values().map(Vec::len).sum(),
        inferred_superclass_links: closure.inferred_superclasses.values().map(Vec::len).sum(),
        inferred_superclass_links_to_a_page: closure
            .inferred_superclasses
            .values()
            .flatten()
            .filter(|a| classes.contains(a))
            .count(),
        inherited_relation_links: closure
            .inherited_relations
            .values()
            .flat_map(|r| r.values())
            .map(Vec::len)
            .sum(),
    }
}
