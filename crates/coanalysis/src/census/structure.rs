//! Pairs, components, communities, and what linked pages share.

use std::collections::BTreeMap;

use regex::Regex;
use serde::Serialize;

use super::links::Survey;
use super::{count_into, descending, percent, words, Private};
use crate::communities::louvain;
use crate::corpus::Corpus;

/// Size summary of a partition into groups.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Groups {
    /// Number of groups.
    pub count: usize,
    /// Groups of one page.
    pub singletons: usize,
    /// Largest sizes, at most ten.
    pub largest: Vec<usize>,
}

fn summarise(membership: &[usize]) -> Groups {
    let mut sizes: BTreeMap<usize, usize> = BTreeMap::new();
    for &m in membership {
        *sizes.entry(m).or_insert(0) += 1;
    }
    let mut largest: Vec<usize> = sizes.into_values().collect();
    largest.sort_unstable_by(|a, b| b.cmp(a));
    Groups {
        count: largest.len(),
        singletons: largest.iter().filter(|&&s| s == 1).count(),
        largest: largest.into_iter().take(10).collect(),
    }
}

/// Connected components of `n` nodes under `edges`.
fn components(n: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut parent: Vec<usize> = (0..n).collect();
    for &(a, b) in edges {
        let (a, b) = (find(&mut parent, a), find(&mut parent, b));
        parent[a.max(b)] = a.min(b);
    }
    (0..n).map(|i| find(&mut parent, i)).collect()
}

/// Unlinked pairs of `n` nodes with a common neighbour: the size of that set,
/// not a ranking of it.
fn pairs_at_distance_two(n: usize, edges: &[(usize, usize)]) -> usize {
    let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b) in edges {
        neighbours[a].push(b);
        neighbours[b].push(a);
    }
    let mut mark = vec![usize::MAX; n];
    let mut count = 0;
    for i in 0..n {
        mark[i] = i;
        for &j in &neighbours[i] {
            mark[j] = i;
        }
        for &j in &neighbours[i] {
            for &k in &neighbours[j] {
                if k > i && mark[k] != i {
                    mark[k] = i;
                    count += 1;
                }
            }
        }
    }
    count
}

/// The report's sections about the graph's shape.
pub(super) struct Structure {
    pub pairs: serde_json::Value,
    pub components_typed: Groups,
    pub components_all_wikilinks: Groups,
    pub communities: serde_json::Value,
    pub repetition: serde_json::Value,
    pub domains: serde_json::Value,
    pub stamped_tools: serde_json::Value,
}

/// Measure the merged pairs.
pub(super) fn survey_structure(
    corpus: &Corpus,
    survey: &Survey,
    seed: u64,
    names: &mut Private,
) -> Structure {
    let pages = &corpus.pages;
    let n = pages.len();
    // Pairs, degrees, groups.
    let edges: Vec<(usize, usize)> = corpus.pairs.iter().map(|p| (p.a, p.b)).collect();
    let mut neighbours: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(a, b) in &edges {
        neighbours[a].push(b);
        neighbours[b].push(a);
    }
    let mut degrees: Vec<usize> = neighbours.iter().map(Vec::len).collect();
    degrees.sort_unstable();
    let partition = louvain(n, &edges, seed);
    let mut members: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for (i, &c) in partition.membership.iter().enumerate() {
        members.entry(c).or_default().push(pages[i].title.clone());
    }
    names.communities = members.into_values().filter(|m| m.len() > 1).collect();
    let mut all_edges = survey.untyped_edges.clone();
    all_edges.extend(edges.iter().copied());
    let all_edges: Vec<(usize, usize)> = all_edges.into_iter().collect();

    // Body repetition and naming, per linked pair.
    let wikilink = Regex::new(r"\[\[[^\]]*\]\]").expect("fixed pattern compiles");
    let texts: Vec<String> = pages
        .iter()
        .map(|p| words(&wikilink.replace_all(&p.body, " . ")))
        .collect();
    let forms: Vec<Vec<String>> = pages
        .iter()
        .map(|p| {
            std::iter::once(&p.title)
                .chain(&p.aliases)
                .filter(|name| name.chars().count() >= 3)
                .map(|name| words(name))
                .filter(|w| w.len() > 1)
                .collect()
        })
        .collect();
    let names_in = |text: usize, other: usize| {
        forms[other]
            .iter()
            .any(|f| texts[text].contains(f.as_str()))
    };
    let titles_only: Vec<String> = pages
        .iter()
        .map(|p| {
            let long = p.title.chars().count() >= 3;
            if long {
                words(&p.title)
            } else {
                String::new()
            }
        })
        .collect();
    let title_in = |text: usize, other: usize| {
        titles_only[other].len() > 1 && texts[text].contains(titles_only[other].as_str())
    };
    let (mut repeated, mut named, mut titled, mut same_via) = (0, 0, 0, 0);
    let (mut same_tool, mut both_stamped, mut same_domain, mut both_domains) = (0, 0, 0, 0);
    let mut pair_relation_counts: BTreeMap<usize, usize> = BTreeMap::new();
    for pair in &corpus.pairs {
        let (a, b) = (pair.a, pair.b);
        repeated +=
            usize::from(survey.body_targets[a].contains(&b) || survey.body_targets[b].contains(&a));
        named += usize::from(names_in(a, b) || names_in(b, a));
        titled += usize::from(title_in(a, b) || title_in(b, a));
        if let (Some(x), Some(y)) = (&pages[a].tool, &pages[b].tool) {
            both_stamped += 1;
            same_tool += usize::from(x.name == y.name);
            same_via += usize::from(x.via == y.via);
        }
        if let (Some(x), Some(y)) = (&pages[a].domain, &pages[b].domain) {
            both_domains += 1;
            same_domain += usize::from(x == y);
        }
        *pair_relation_counts
            .entry(pair.relations.len())
            .or_insert(0) += 1;
    }

    // Pages: sources, domains, tools.
    for page in pages {
        if let Some(domain) = &page.domain {
            count_into(&mut names.domains, domain);
        }
        if let Some(tool) = &page.tool {
            count_into(&mut names.tools, &tool.name);
            count_into(&mut names.tools_via, &tool.via);
        }
    }

    let resolved_links: usize = survey.relations.iter().map(|r| r.resolved).sum();
    let repeated_links: usize = survey
        .relations
        .iter()
        .map(|r| r.repeated_in_either_body)
        .sum();
    Structure {
        pairs: serde_json::json!({
            "linked_pairs": corpus.pairs.len(),
            "pairs_by_number_of_relations": pair_relation_counts
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect::<BTreeMap<_, _>>(),
            "degree_median": degrees.get(n / 2).copied().unwrap_or(0),
            "degree_max": degrees.last().copied().unwrap_or(0),
            "pages_with_no_typed_neighbour": degrees.iter().filter(|&&d| d == 0).count(),
            "unlinked_pairs_with_a_shared_neighbour": pairs_at_distance_two(n, &edges),
            "linked_pairs_all_wikilinks": all_edges.len(),
            "unlinked_pairs_with_a_shared_neighbour_all_wikilinks":
                pairs_at_distance_two(n, &all_edges),
        }),
        components_typed: summarise(&components(n, &edges)),
        components_all_wikilinks: summarise(&components(n, &all_edges)),
        communities: serde_json::json!({
            "groups": summarise(&partition.membership),
            "modularity": (partition.modularity * 1e6).round() / 1e6,
        }),
        repetition: serde_json::json!({
            "typed_links_resolved": resolved_links,
            "typed_links_repeated_in_either_body": repeated_links,
            "typed_links_repeated_percent": percent(repeated_links, resolved_links),
            "linked_pairs_with_a_body_wikilink": repeated,
            "linked_pairs_with_a_body_wikilink_percent": percent(repeated, corpus.pairs.len()),
            "linked_pairs_where_text_has_the_others_title": titled,
            "linked_pairs_where_text_has_the_others_title_percent": percent(titled, corpus.pairs.len()),
            "linked_pairs_where_text_names_the_other": named,
            "linked_pairs_where_text_names_the_other_percent": percent(named, corpus.pairs.len()),
        }),
        domains: serde_json::json!({
            "distinct": names.domains.len(),
            "pages_without": pages.iter().filter(|p| p.domain.is_none()).count(),
            "pages_per_domain_descending": descending(&names.domains),
            "linked_pairs_with_two_domains": both_domains,
            "linked_pairs_same_domain_percent": percent(same_domain, both_domains),
        }),
        stamped_tools: serde_json::json!({
            "distinct_names": names.tools.len(),
            "distinct_via_values": names.tools_via.len(),
            "pages_without": pages.iter().filter(|p| p.tool.is_none()).count(),
            "pages_per_tool_descending": descending(&names.tools),
            "linked_pairs_both_stamped": both_stamped,
            "linked_pairs_same_tool": same_tool,
            "linked_pairs_same_tool_percent": percent(same_tool, both_stamped),
            "linked_pairs_same_via": same_via,
            "linked_pairs_same_via_percent": percent(same_via, both_stamped),
        }),
    }
}
