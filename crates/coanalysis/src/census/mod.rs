//! The census of one snapshot: [`Census::public`] holds counts only and
//! [`Census::private`] the named lists.
//!
//! It describes what the snapshot holds. It computes no link-prediction score,
//! no shared-neighbour ranking and no shuffle.
//!
//! # Rules used
//!
//! * **Degree, components, communities** use the merged typed pairs of
//!   [`crate::corpus`]. A second component count adds the curated `links`,
//!   body wikilinks and source wikilinks.
//! * **Body repeats a link**: the source (or either) page's body holds a
//!   wikilink that resolves to the other page.
//! * **Text names the other page**: after every `[[...]]` is removed from a
//!   body, it holds the other page's title or an alias (three characters or
//!   more) as whole words, apart from case.
//! * **Likely synonyms**, among public pages that do not already share a
//!   folded name and are not a reviewed homonym pair:
//!   1. *qualified form*: a title `X (Y)` whose `X`, or whose `Y` when `Y` is
//!      the initials of `X`, folds to another page's name;
//!   2. *word order*: two titles of two or more words with the same words
//!      (each folded) in another order, or with `of`, `the`, `for` or `and`
//!      added;
//!   3. *same opening*: two pages whose first paragraph is the same, apart from
//!      case and punctuation, and has eight words or more.

mod links;
mod names;
mod structure;

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

pub use names::likely_synonyms;

pub use links::{LinkOrigin, RelationCounts, Unresolved};
pub use structure::Groups;

use crate::corpus::{digest, Snapshot};
use crate::names::{load_allow, load_decisions};

/// Parameters recorded in the report.
#[derive(Debug, Clone, Serialize)]
pub struct Parameters {
    /// The corpus commit, as given.
    pub corpus_commit: String,
    /// Seed of the community method.
    pub community_seed: u64,
}

/// The named lists, for the private output.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Private {
    /// Public pages per `domain` value.
    pub domains: BTreeMap<String, usize>,
    /// Public pages per stamped `via` value.
    pub tools_via: BTreeMap<String, usize>,
    /// Public pages per stamped tool name.
    pub tools: BTreeMap<String, usize>,
    /// Source entries per `rel` value.
    pub source_rels: BTreeMap<String, usize>,
    /// Unresolved targets by cause, then target, with entry counts.
    pub unresolved: BTreeMap<&'static str, BTreeMap<String, usize>>,
    /// Groups of public titles sharing a folded key.
    pub title_collisions: Vec<BTreeSet<String>>,
    /// Folded key to the public titles sharing it through titles and aliases.
    pub shared_names: BTreeMap<String, BTreeSet<String>>,
    /// The same over all knowledge pages, public or not.
    pub shared_names_all_pages: BTreeMap<String, BTreeSet<String>>,
    /// Likely synonym pairs by rule.
    pub likely_synonyms: BTreeMap<&'static str, BTreeSet<(String, String)>>,
    /// Members of each community of two or more pages.
    pub communities: Vec<Vec<String>>,
}

/// The census: counts, and the lists behind them.
#[derive(Debug)]
pub struct Census {
    /// Counts only, safe to publish.
    pub public: serde_json::Value,
    /// Named lists. Never publish.
    pub private: Private,
}

fn count_into(map: &mut BTreeMap<String, usize>, key: &str) {
    *map.entry(key.to_owned()).or_insert(0) += 1;
}

fn descending(map: &BTreeMap<String, usize>) -> Vec<usize> {
    let mut v: Vec<usize> = map.values().copied().collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    v
}

/// Words of `text`, lowercased, each between single spaces.
fn words(text: &str) -> String {
    let mut out = String::from(" ");
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        out.push_str(&word.to_lowercase());
        out.push(' ');
    }
    out
}

/// Share as a percentage with one decimal place.
fn percent(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 * 1000.0 / whole as f64).round() / 10.0
    }
}

impl Census {
    /// Describe `snapshot`.
    ///
    /// # Errors
    /// When `ontology/collision-decisions.yaml` does not parse.
    pub fn take(snapshot: &Snapshot, parameters: &Parameters) -> Result<Self, serde_yaml::Error> {
        let corpus = &snapshot.corpus;
        let pages = &corpus.pages;
        let n = pages.len();
        let allow = load_allow(&snapshot.allow_list);
        let decisions = load_decisions(&snapshot.decisions)?;
        let mut lists = Private::default();

        let mut survey = links::survey(corpus, &mut lists);
        let shape =
            structure::survey_structure(corpus, &survey, parameters.community_seed, &mut lists);
        let name_counts = names::survey_names(snapshot, &allow, &decisions, &mut lists);
        survey.section["distinct_unresolved_by_number_of_entries"] =
            names::unresolved_references(&decisions, &lists);
        let comparison = names::all_pages_comparison(snapshot, &allow, &mut lists);

        let relation_map: BTreeMap<&str, &RelationCounts> = corpus
            .relations
            .iter()
            .map(|r| r.key.as_str())
            .zip(&survey.relations)
            .filter(|(_, c)| c.authored > 0)
            .collect();
        let with_sources = pages.iter().filter(|p| !p.sources.is_empty()).count();
        let with_web = pages
            .iter()
            .filter(|p| {
                p.sources.iter().any(|s| {
                    s.resource
                        .as_deref()
                        .is_some_and(|r| r.trim().starts_with("http"))
                })
            })
            .count();

        let public = serde_json::json!({
            "report": {
                "corpus_commit": parameters.corpus_commit,
                "input_content_digest": snapshot.input_digest,
                "vocabulary_version": snapshot.vocabulary_version,
                "code_version": env!("CARGO_PKG_VERSION"),
                "code_source_digest": crate::SOURCE_DIGEST,
                "community_method": "Louvain modularity, SplitMix64 node order",
                "community_seed": parameters.community_seed,
                "discovery_claims": "none",
            },
            "size": {
                "knowledge_pages": snapshot.vault.pages.len(),
                "public_pages": n,
                "non_public_pages": corpus.non_public_pages,
                "unordered_public_page_pairs": n * n.saturating_sub(1) / 2,
                "public_body_bytes": pages.iter().map(|p| p.body.len()).sum::<usize>(),
                "pages_with_aliases": pages.iter().filter(|p| !p.aliases.is_empty()).count(),
                "aliases": pages.iter().map(|p| p.aliases.len()).sum::<usize>(),
            },
            "links": survey.section,
            "pairs": shape.pairs,
            "components_typed": shape.components_typed,
            "components_all_wikilinks": shape.components_all_wikilinks,
            "communities": shape.communities,
            "relations_declared": corpus.relations.len(),
            "relations_used": relation_map.len(),
            "relations": relation_map,
            "repetition": shape.repetition,
            "sources": {
                "pages_with_a_source": with_sources,
                "pages_with_a_source_percent": percent(with_sources, n),
                "pages_with_a_web_source": with_web,
                "entries": survey.source_entries,
                "entries_by_resource_kind": survey.sources_by_kind,
                "distinct_rel_values": lists.source_rels.len(),
            },
            "domains": shape.domains,
            "stamped_tools": shape.stamped_tools,
            "names": name_counts,
            "all_pages_comparison": comparison,
        });
        Ok(Self {
            public,
            private: lists,
        })
    }
}

/// Digest of one serialised output, for comparing two runs.
#[must_use]
pub fn output_digest(name: &str, bytes: &[u8]) -> String {
    digest(vec![(name.to_owned(), bytes.to_vec())])
}
