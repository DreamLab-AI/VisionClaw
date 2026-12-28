//! Links by origin, and counts per relation.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::{count_into, Private};
use crate::corpus::{Cause, Corpus, PageIx, Target};

/// A count of targets by cause.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Unresolved {
    /// Link entries.
    pub occurrences: usize,
    /// Distinct target strings.
    pub distinct_targets: usize,
}

/// Links of one origin.
#[derive(Debug, Clone, Default, Serialize)]
pub struct LinkOrigin {
    /// Link entries.
    pub entries: usize,
    /// Resolved entries by rule.
    pub resolved: BTreeMap<&'static str, usize>,
    /// Resolved entries where a second page matched the same rule.
    pub ambiguous: usize,
    /// Unresolved entries by cause.
    pub unresolved: BTreeMap<&'static str, Unresolved>,
}

/// Counts for one relation key.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RelationCounts {
    /// The declared inverse key, or empty.
    pub inverse: String,
    /// Authored link entries.
    pub authored: usize,
    /// Entries resolving to another public page.
    pub resolved: usize,
    /// Entries resolving to their own page.
    pub self_links: usize,
    /// Entries that resolve to no public page.
    pub unresolved: usize,
    /// Resolved entries the source page's body repeats.
    pub repeated_in_source_body: usize,
    /// Resolved entries either page's body repeats.
    pub repeated_in_either_body: usize,
}

#[derive(Default)]
struct Origin {
    counts: LinkOrigin,
    distinct: BTreeMap<Cause, BTreeSet<String>>,
}

impl Origin {
    fn add(&mut self, target: &Target, names: &mut Private) {
        self.counts.entries += 1;
        match target {
            Target::Page { via, ambiguous, .. } => {
                *self.counts.resolved.entry(via.label()).or_insert(0) += 1;
                self.counts.ambiguous += usize::from(*ambiguous);
            }
            Target::Unresolved { name, cause } => {
                self.counts
                    .unresolved
                    .entry(cause.label())
                    .or_default()
                    .occurrences += 1;
                self.distinct
                    .entry(*cause)
                    .or_default()
                    .insert(name.clone());
                count_into(names.unresolved.entry(cause.label()).or_default(), name);
            }
        }
    }

    fn finish(mut self) -> LinkOrigin {
        for (cause, set) in self.distinct {
            if let Some(u) = self.counts.unresolved.get_mut(cause.label()) {
                u.distinct_targets = set.len();
            }
        }
        self.counts
    }
}

/// What one pass over every link finds.
pub(super) struct Survey {
    /// The `links` section of the report.
    pub section: serde_json::Value,
    /// Authored counts per relation, in vocabulary order.
    pub relations: Vec<RelationCounts>,
    /// Pages each page's body links to.
    pub body_targets: Vec<BTreeSet<PageIx>>,
    /// Pairs joined by a curated, body or source wikilink.
    pub untyped_edges: BTreeSet<(usize, usize)>,
    /// Source entries by the kind of their `resource`.
    pub sources_by_kind: BTreeMap<String, usize>,
    /// Source entries.
    pub source_entries: usize,
}

/// Walk the typed, curated, body and source links, filling the private lists
/// of unresolved targets and source `rel` values.
pub(super) fn survey(corpus: &Corpus, names: &mut Private) -> Survey {
    let pages = &corpus.pages;
    let n = pages.len();
    // Links by origin, and relations.
    let mut typed = Origin::default();
    let mut curated = Origin::default();
    let mut body = Origin::default();
    let mut source_links = Origin::default();
    let mut body_targets: Vec<BTreeSet<PageIx>> = vec![BTreeSet::new(); n];
    let mut untyped_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut sources_by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut source_entries = 0;
    let resolve = |w: &vault_core::Wikilink| corpus.resolver.resolve(&w.target, w.alias.as_deref());
    for (i, page) in pages.iter().enumerate() {
        let mut add = |origin: &mut Origin, target: Target, names: &mut Private| {
            origin.add(&target, names);
            if let Some(j) = target.page().filter(|&j| j != i) {
                untyped_edges.insert((i.min(j), i.max(j)));
            }
        };
        for w in &page.curated_links {
            add(&mut curated, resolve(w), names);
        }
        for w in &page.body_links {
            let target = resolve(w);
            body_targets[i].extend(target.page());
            add(&mut body, target, names);
        }
        for source in &page.sources {
            source_entries += 1;
            let resource = source.resource.as_deref().unwrap_or("").trim();
            let kind = if let Some(w) = vault_core::Wikilink::parse(resource) {
                add(&mut source_links, resolve(&w), names);
                "wikilink"
            } else if resource.starts_with("http://") || resource.starts_with("https://") {
                "web_url"
            } else if resource.starts_with("urn:") || resource.starts_with("did:") {
                "urn_or_did"
            } else if resource.is_empty() {
                "no_resource"
            } else {
                "other_text"
            };
            count_into(&mut sources_by_kind, kind);
            count_into(&mut names.source_rels, source.rel.as_deref().unwrap_or(""));
        }
    }

    let mut relations: Vec<RelationCounts> = corpus
        .relations
        .iter()
        .map(|r| RelationCounts {
            inverse: r
                .inverse
                .map(|i| corpus.relations[i].key.clone())
                .unwrap_or_default(),
            ..RelationCounts::default()
        })
        .collect();
    let mut seen_links = BTreeSet::new();
    let mut duplicate_links = 0;
    for link in &corpus.links {
        typed.add(&link.target, names);
        let r = &mut relations[link.relation];
        r.authored += 1;
        match link.target.page() {
            None => r.unresolved += 1,
            Some(t) => {
                duplicate_links += usize::from(!seen_links.insert((link.source, link.relation, t)));
                if t == link.source {
                    r.self_links += 1;
                } else {
                    r.resolved += 1;
                    let in_source = body_targets[link.source].contains(&t);
                    r.repeated_in_source_body += usize::from(in_source);
                    r.repeated_in_either_body +=
                        usize::from(in_source || body_targets[t].contains(&link.source));
                }
            }
        }
    }

    let unresolved_distinct: BTreeMap<&str, usize> = names
        .unresolved
        .iter()
        .map(|(cause, targets)| (*cause, targets.len()))
        .collect();
    let all_unresolved: BTreeSet<&String> =
        names.unresolved.values().flat_map(BTreeMap::keys).collect();
    let section = serde_json::json!({
        "typed": typed.finish(),
        "curated_links_field": curated.finish(),
        "body_wikilinks_distinct_per_page": body.finish(),
        "source_wikilinks": source_links.finish(),
        "distinct_unresolved_targets_over_all_origins": all_unresolved.len(),
        "distinct_unresolved_by_cause_over_all_origins": unresolved_distinct,
        "relation_entries_that_are_not_wikilinks": corpus.non_wikilink_entries,
        "duplicate_typed_links": duplicate_links,
    });
    Survey {
        section,
        relations,
        body_targets,
        untyped_edges,
        sources_by_kind,
        source_entries,
    }
}
