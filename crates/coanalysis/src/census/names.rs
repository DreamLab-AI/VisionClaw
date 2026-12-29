//! Name collisions, likely synonyms, reviewed files and the all-pages counts.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use regex::Regex;
use vault_core::Page;

use super::{count_into, words, Private};
use crate::corpus::{link_name, Corpus, PageIx, Snapshot};
use crate::names::{any_allowed, lint_verdict, norm, title_pair, Decision, TitlePair};

/// Folded name to the titles that carry it as title or alias.
fn folded_owners<'a>(
    pages: impl Iterator<Item = (&'a str, &'a str, &'a [String])>,
) -> BTreeMap<String, BTreeMap<&'a str, &'a str>> {
    let mut owners: BTreeMap<String, BTreeMap<&str, &str>> = BTreeMap::new();
    for (id, title, aliases) in pages {
        for name in std::iter::once(title).chain(aliases.iter().map(String::as_str)) {
            let key = norm(name);
            if !key.is_empty() {
                owners.entry(key).or_default().insert(id, title);
            }
        }
    }
    owners.retain(|_, pages| pages.len() > 1);
    owners
}

/// The likely synonyms of [`crate::census`] by rule, as pairs of pages, lower
/// index first.
#[must_use]
pub fn likely_synonyms(
    corpus: &Corpus,
    allow: &BTreeSet<TitlePair>,
) -> BTreeMap<&'static str, BTreeSet<(PageIx, PageIx)>> {
    let mut found: BTreeMap<&'static str, BTreeSet<(PageIx, PageIx)>> = BTreeMap::new();
    let pages = &corpus.pages;
    let mut by_name: BTreeMap<String, BTreeSet<PageIx>> = BTreeMap::new();
    let keys: Vec<BTreeSet<String>> = pages
        .iter()
        .map(|p| {
            std::iter::once(&p.title)
                .chain(&p.aliases)
                .map(|n| norm(n))
                .filter(|k| !k.is_empty())
                .collect()
        })
        .collect();
    for (i, set) in keys.iter().enumerate() {
        for key in set {
            by_name.entry(key.clone()).or_default().insert(i);
        }
    }
    let mut add = |rule: &'static str, i: PageIx, j: PageIx| {
        let pair = title_pair(&pages[i].title, &pages[j].title);
        if i != j && keys[i].is_disjoint(&keys[j]) && !allow.contains(&pair) {
            found.entry(rule).or_default().insert((i.min(j), i.max(j)));
        }
    };
    let mut orders: BTreeMap<Vec<String>, Vec<PageIx>> = BTreeMap::new();
    let mut openings: BTreeMap<String, Vec<PageIx>> = BTreeMap::new();
    for (i, page) in pages.iter().enumerate() {
        if let Some((base, qualifier)) = page
            .title
            .strip_suffix(')')
            .and_then(|t| t.rsplit_once(" ("))
        {
            let initials: String = base
                .split(|c: char| !c.is_alphanumeric())
                .filter_map(|w| w.chars().next())
                .collect();
            let acronym = initials.eq_ignore_ascii_case(qualifier);
            for form in std::iter::once(base).chain(acronym.then_some(qualifier)) {
                for &j in by_name.get(&norm(form)).into_iter().flatten() {
                    add("qualified_form", i, j);
                }
            }
        }
        let mut tokens: Vec<String> = words(&page.title)
            .split_whitespace()
            .filter(|w| !matches!(*w, "of" | "the" | "for" | "and"))
            .map(norm)
            .collect();
        if tokens.len() > 1 {
            tokens.sort();
            orders.entry(tokens).or_default().push(i);
        }
        let opening = words(&leading_paragraph(&page.body));
        if opening.split_whitespace().count() >= 8 {
            openings.entry(opening).or_default().push(i);
        }
    }
    for (rule, groups) in [
        ("word_order", orders.into_values().collect::<Vec<_>>()),
        ("same_opening", openings.into_values().collect()),
    ] {
        for group in groups {
            for (k, &i) in group.iter().enumerate() {
                for &j in &group[k + 1..] {
                    add(rule, i, j);
                }
            }
        }
    }
    found
}

/// `vault-core`'s leading paragraph of a body.
fn leading_paragraph(body: &str) -> String {
    Page::parse("p.md", "p.md", "p", body)
        .map(|p| p.leading_paragraph())
        .unwrap_or_default()
}

/// The counts the corpus repository's lint and the ADRs took over **all**
/// knowledge pages, so that they can be compared.
pub(super) fn all_pages_comparison(
    snapshot: &Snapshot,
    allow: &BTreeSet<TitlePair>,
    names: &mut Private,
) -> serde_json::Value {
    let link = Regex::new(r"\[\[([^\]|#]+)").expect("fixed pattern compiles");
    let pages = &snapshot.vault.pages;
    let aliases: Vec<Vec<String>> = pages
        .iter()
        .map(|p| p.frontmatter.strings("aliases"))
        .collect();
    let stems = || pages.iter().map(|p| p.id.as_str()).zip(&aliases);
    let mut known = HashSet::new();
    for (stem, aliases) in stems() {
        known.insert(stem.to_lowercase());
        known.extend(aliases.iter().map(|a| a.to_lowercase()));
    }
    let targets: BTreeSet<&str> = pages
        .iter()
        .flat_map(|p| link.captures_iter(&p.source))
        .map(|c| c.get(1).map_or("", |m| m.as_str()).trim())
        .collect();
    let dangling: Vec<&str> = targets
        .iter()
        .copied()
        .filter(|t| !t.contains('/') && !known.contains(&t.to_lowercase()))
        .collect();
    let mut slugs = HashSet::new();
    for page in pages {
        slugs.insert(page.slug().to_lowercase());
        slugs.insert(vault_core::slug::ref_slug(&page.resource("urn:ngm:class:")).to_lowercase());
    }
    let folded: HashSet<String> = stems()
        .flat_map(|(stem, aliases)| {
            std::iter::once(norm(stem)).chain(aliases.iter().map(|a| norm(a)))
        })
        .collect();
    let slug = dangling
        .iter()
        .filter(|t| slugs.contains(&t.to_lowercase()))
        .count();
    let variant = dangling
        .iter()
        .filter(|t| !slugs.contains(&t.to_lowercase()) && folded.contains(&norm(t)))
        .count();
    let verdict = lint_verdict(stems().map(|(s, a)| (s, a.as_slice())), allow);
    let shared = folded_owners(
        pages
            .iter()
            .zip(&aliases)
            .map(|(p, a)| (p.id.as_str(), p.id.as_str(), a.as_slice())),
    );
    names.shared_names_all_pages = shared
        .iter()
        .map(|(k, v)| (k.clone(), v.values().map(|t| (*t).to_owned()).collect()))
        .collect();
    let reviewed = names
        .shared_names_all_pages
        .values()
        .filter(|titles| any_allowed(allow, &titles.iter().map(String::as_str).collect()))
        .count();
    serde_json::json!({
        "scope": "every knowledge page, public or not; file stems as titles, as the lint does",
        "pages": pages.len(),
        "lint_title_variants": verdict.title_variants.len(),
        "lint_alias_collisions": verdict.alias_collisions.len(),
        "lint_dangling_targets": dangling.len(),
        "dangling_that_are_a_page_slug": slug,
        "dangling_that_are_a_variant_of_a_name": variant,
        "dangling_other": dangling.len() - slug - variant,
        "shared_folded_names": shared.len(),
        "shared_folded_names_with_a_reviewed_homonym_pair": reviewed,
    })
}

/// The `names` section: collisions among public pages and the reviewed files.
pub(super) fn survey_names(
    snapshot: &Snapshot,
    allow: &BTreeSet<TitlePair>,
    decisions: &[Decision],
    names: &mut Private,
) -> serde_json::Value {
    let corpus = &snapshot.corpus;
    let pages = &corpus.pages;
    // Names over public pages.
    let mut titles: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for page in pages {
        titles
            .entry(norm(&page.title))
            .or_default()
            .push(&page.title);
    }
    titles.retain(|key, group| !key.is_empty() && group.len() > 1);
    names.title_collisions = titles
        .values()
        .map(|g| g.iter().map(|t| (*t).to_owned()).collect())
        .collect();
    let reviewed_titles = titles
        .values()
        .filter(|g| any_allowed(allow, &g.iter().copied().collect()))
        .count();
    let shared = folded_owners(
        pages
            .iter()
            .map(|p| (p.id.as_str(), p.title.as_str(), p.aliases.as_slice())),
    );
    names.shared_names = shared
        .iter()
        .map(|(k, v)| (k.clone(), v.values().map(|t| (*t).to_owned()).collect()))
        .collect();
    let reviewed_shared = names
        .shared_names
        .values()
        .filter(|t| any_allowed(allow, &t.iter().map(String::as_str).collect()))
        .count();
    names.likely_synonyms = likely_synonyms(corpus, allow)
        .into_iter()
        .map(|(rule, pairs)| {
            let titles = |(i, j): (PageIx, PageIx)| title_pair(&pages[i].title, &pages[j].title);
            (rule, pairs.into_iter().map(titles).collect())
        })
        .collect();
    let mut synonym_counts: BTreeMap<&str, usize> =
        ["qualified_form", "word_order", "same_opening"]
            .into_iter()
            .map(|k| (k, 0))
            .collect();
    for (rule, set) in &names.likely_synonyms {
        synonym_counts.insert(rule, set.len());
    }
    let distinct_synonyms = names
        .likely_synonyms
        .values()
        .flatten()
        .collect::<BTreeSet<_>>()
        .len();

    // Reviewed homonyms and merges.
    let public_titles: HashSet<&str> = pages
        .iter()
        .flat_map(|p| [p.title.as_str(), p.id.as_str()])
        .collect();
    let homonyms_present = allow
        .iter()
        .filter(|(a, b)| public_titles.contains(a.as_str()) && public_titles.contains(b.as_str()))
        .count();
    let mut actions = BTreeMap::new();
    let mut modes = BTreeMap::new();
    let stems: HashSet<&str> = snapshot.vault.pages.iter().map(|p| p.id.as_str()).collect();
    let (mut loser_present, mut loser_is_name) = (0, 0);
    for d in decisions {
        count_into(&mut actions, &d.action);
        if let Some(mode) = &d.mode {
            count_into(&mut modes, mode);
        }
        if d.action == "merge" {
            if let Some(loser) = &d.loser {
                let loser = link_name(loser);
                if stems.contains(loser) {
                    loser_present += 1;
                } else {
                    loser_is_name +=
                        usize::from(corpus.resolver.resolve(loser, None).page().is_some());
                }
            }
        }
    }

    serde_json::json!({
        "title_collision_groups": titles.len(),
        "title_collision_groups_with_a_reviewed_homonym_pair": reviewed_titles,
        "shared_folded_names_with_aliases": shared.len(),
        "shared_folded_names_with_a_reviewed_homonym_pair": reviewed_shared,
        "likely_synonym_pairs_by_rule": synonym_counts,
        "likely_synonym_pairs_distinct": distinct_synonyms,
        "reviewed_homonym_pairs": allow.len(),
        "reviewed_homonym_pairs_both_public_pages": homonyms_present,
        "reviewed_decisions_by_action": actions,
        "reviewed_merge_modes": modes,
        "merged_names_still_a_page": loser_present,
        "merged_names_gone_but_still_resolving": loser_is_name,
    })
}

/// How often each unresolved target is referred to, and how many are names a
/// reviewed merge or rename retired.
pub(super) fn unresolved_references(decisions: &[Decision], names: &Private) -> serde_json::Value {
    let mut entries_per_target: BTreeMap<&str, usize> = BTreeMap::new();
    for targets in names.unresolved.values() {
        for (target, count) in targets {
            *entries_per_target.entry(target).or_insert(0) += count;
        }
    }
    let referenced = |range: std::ops::RangeInclusive<usize>| {
        entries_per_target
            .values()
            .filter(|c| range.contains(c))
            .count()
    };
    let retired: HashSet<String> = decisions
        .iter()
        .filter(|d| d.action == "merge" || d.action == "rename")
        .filter_map(|d| d.loser.as_deref())
        .map(norm)
        .collect();
    serde_json::json!({
        "one": referenced(1..=1),
        "two_to_four": referenced(2..=4),
        "five_or_more": referenced(5..=usize::MAX),
        "folding_to_a_reviewed_merge_loser": entries_per_target
            .keys()
            .filter(|t| retired.contains(&norm(t)))
            .count(),
    })
}
