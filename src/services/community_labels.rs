//! ADR-2206 — community labels, cores and stable identities.
//!
//! Pure, actor-free functions over a caller's view of the graph. The handler
//! (`GET /api/analytics/communities/labels`) passes the view
//! `graph_access::caller_view` produced, so every count, term and exemplar here
//! is computed only over nodes the caller may see (ADR-050/ADR-2003): the IDF
//! background corpus, `size`, `coreSize` and `hasHull` included.

use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Thresholds, defaulted to the values measured offline on the live layout
/// (ADR-2206 Context). Tests shrink them so tiny corpora still exercise a rule.
#[derive(Debug, Clone)]
pub struct LabelParams {
    /// Spatial neighbours consulted by the core rule.
    pub k: usize,
    /// A member is core when at least this share of its neighbours share its community.
    pub core_share: f32,
    /// A community has a hull only when its core has MORE than this many members.
    pub hull_min_core: usize,
    /// A term must occur at least this often across all communities to be scored.
    pub min_corpus_count: u32,
    /// ... and at least this often inside the community.
    pub min_community_count: u32,
    /// Terms in a label.
    pub top_terms: usize,
    /// Exemplar nodes per community.
    pub exemplars: usize,
    /// `crossDomain` when the top domain's share is below this.
    pub cross_domain_below: f32,
    /// Largest member count for which the O(n²) spatial kNN runs; above it the
    /// topology rule is used.
    pub max_spatial_nodes: usize,
}

impl Default for LabelParams {
    fn default() -> Self {
        Self {
            k: 15,
            core_share: 0.5,
            hull_min_core: 5,
            min_corpus_count: 5,
            min_community_count: 3,
            top_terms: 3,
            exemplars: 3,
            cross_domain_below: 0.5,
            max_spatial_nodes: 20_000,
        }
    }
}

/// One node of the caller's view, as the label service reads it.
#[derive(Debug, Clone, Default)]
pub struct MemberInput {
    /// Graph node id (masked, as in `node_analytics`).
    pub id: u32,
    /// Community id of the run the client holds (0 = unassigned).
    pub community: u32,
    pub label: String,
    pub definition: String,
    /// `domain` metadata, falling back to `source_domain`.
    pub domain: Option<String>,
    /// An ontology class (not a page, agent or domain root): the only nodes that
    /// feed terms, domain mix and exemplars.
    pub is_content: bool,
    /// A domain root: never an exemplar.
    pub is_domain_root: bool,
    /// Current layout position; the spatial core rule needs every member to have one.
    pub pos: Option<[f32; 3]>,
}

/// An edge of the view.
#[derive(Debug, Clone, Copy)]
pub struct EdgeInput {
    pub a: u32,
    pub b: u32,
    /// `provenance == asserted`; only asserted edges rank exemplars.
    pub asserted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DomainShare {
    pub domain: String,
    pub share: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exemplar {
    pub id: u32,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CommunityLabel {
    pub community_id: u32,
    /// Filled by the handler from [`StableRegistry`]; 0 here.
    pub stable_id: u64,
    pub size: usize,
    pub core_size: usize,
    pub core_ids: Vec<u32>,
    pub label: String,
    pub terms: Vec<String>,
    pub domain_mix: Vec<DomainShare>,
    pub cross_domain: bool,
    pub exemplars: Vec<Exemplar>,
    pub has_hull: bool,
}

/// Light English stemmer: merges plural and singular only ("agents" -> "agent").
pub fn stem(word: &str) -> String {
    let w = word.to_lowercase();
    if w.len() > 4 && w.ends_with("ies") {
        return format!("{}y", &w[..w.len() - 3]);
    }
    if w.len() > 4
        && (w.ends_with("sses") || w.ends_with("shes") || w.ends_with("ches") || w.ends_with("xes"))
    {
        return w[..w.len() - 2].to_string();
    }
    if w.len() > 3
        && w.ends_with('s')
        && !w.ends_with("ss")
        && !w.ends_with("us")
        && !w.ends_with("is")
    {
        return w[..w.len() - 1].to_string();
    }
    w
}

const STOPWORDS: &str = "a about above after again all also an and any are as at be because been before being between both but by can could did do does during each either etc for from further had has have having he her here his how however i if in into is it its itself may more most much must no nor not of off on once only or other our out over own per same should so some such than that the their them then there these they this those through to too under until up upon use used uses using very via was we were what when where which while who whom why will with within without would you your often particularly typically including include includes enabling enable enables across among based set sets one two new well towards toward rather like many make makes made provide provides providing allows allow allowing refers refer term terms known called concept approach approaches system systems different various key";

fn is_stop(w: &str) -> bool {
    STOPWORDS.split(' ').any(|s| s == w)
}

/// Lower-case alphanumeric tokens (`[a-z][a-z0-9-]+`), stop words and tokens of
/// two characters or fewer removed.
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        let t = cur.trim_matches('-').to_string();
        if t.len() > 2 && t.chars().next().is_some_and(|c| c.is_ascii_lowercase()) && !is_stop(&t) {
            out.push(t);
        }
        cur.clear();
    };
    for ch in text.chars().flat_map(|c| c.to_lowercase()) {
        if ch.is_ascii_alphanumeric() || (ch == '-' && !cur.is_empty()) {
            cur.push(ch);
        } else {
            flush(&mut cur, &mut out);
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// Unigrams then bigrams of one text, as (stemmed key, surface form).
fn terms_of(text: &str) -> Vec<(String, String)> {
    let toks = tokens(text);
    let mut out: Vec<(String, String)> = toks.iter().map(|t| (stem(t), t.clone())).collect();
    for w in toks.windows(2) {
        out.push((
            format!("{} {}", stem(&w[0]), stem(&w[1])),
            format!("{} {}", w[0], w[1]),
        ));
    }
    out
}

fn title_case(term: &str) -> String {
    term.split(' ')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Members of each community (id > 0) whose neighbourhood is at least
/// `core_share` the same community. Spatial kNN when every member has a finite,
/// non-degenerate position and the view is small enough; otherwise topology.
pub fn core_members(
    members: &[MemberInput],
    edges: &[EdgeInput],
    p: &LabelParams,
) -> HashMap<u32, Vec<u32>> {
    let n = members.len();
    let comm: Vec<u32> = members.iter().map(|m| m.community).collect();
    let neighbours: Vec<Vec<usize>> = match spatial_neighbours(members, p) {
        Some(nn) => nn,
        None => topology_neighbours(members, edges),
    };
    let mut core: HashMap<u32, Vec<u32>> = HashMap::new();
    for i in 0..n {
        let c = comm[i];
        if c == 0 {
            continue;
        }
        let nb = &neighbours[i];
        let same = nb.iter().filter(|&&j| comm[j] == c).count();
        if !nb.is_empty() && same as f32 >= p.core_share * nb.len() as f32 {
            core.entry(c).or_default().push(members[i].id);
        }
    }
    core
}

/// k nearest members by position, or `None` when positions cannot be trusted
/// (a member without one, non-finite, every point coincident, or too many nodes).
fn spatial_neighbours(members: &[MemberInput], p: &LabelParams) -> Option<Vec<Vec<usize>>> {
    let n = members.len();
    if n < 2 || n > p.max_spatial_nodes || p.k == 0 {
        return None;
    }
    let mut pts: Vec<[f32; 3]> = Vec::with_capacity(n);
    for m in members {
        let q = m.pos?;
        if !q.iter().all(|v| v.is_finite()) {
            return None;
        }
        pts.push(q);
    }
    if pts.iter().all(|q| *q == pts[0]) {
        return None;
    }
    let k = p.k.min(n - 1);
    let mut out = Vec::with_capacity(n);
    let mut dist: Vec<(f32, usize)> = Vec::with_capacity(n);
    for i in 0..n {
        dist.clear();
        for j in 0..n {
            if i != j {
                let d = (pts[i][0] - pts[j][0]).powi(2)
                    + (pts[i][1] - pts[j][1]).powi(2)
                    + (pts[i][2] - pts[j][2]).powi(2);
                dist.push((d, j));
            }
        }
        dist.select_nth_unstable_by(k - 1, |a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out.push(dist[..k].iter().map(|&(_, j)| j).collect());
    }
    Some(out)
}

/// Undirected, de-duplicated graph neighbours (the fallback core rule's neighbourhood).
fn topology_neighbours(members: &[MemberInput], edges: &[EdgeInput]) -> Vec<Vec<usize>> {
    let index: HashMap<u32, usize> = members.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
    let mut sets: Vec<HashSet<usize>> = vec![HashSet::new(); members.len()];
    for e in edges {
        if let (Some(&a), Some(&b)) = (index.get(&e.a), index.get(&e.b)) {
            if a != b {
                sets[a].insert(b);
                sets[b].insert(a);
            }
        }
    }
    sets.into_iter().map(|s| s.into_iter().collect()).collect()
}

/// Labels for every community (id > 0) present in `members`, ascending by id.
pub fn build_labels(
    members: &[MemberInput],
    edges: &[EdgeInput],
    p: &LabelParams,
) -> Vec<CommunityLabel> {
    let core = core_members(members, edges, p);
    let by_id: HashMap<u32, &MemberInput> = members.iter().map(|m| (m.id, m)).collect();

    // Per-community term counts over the view, plus the corpus-wide totals (IDF background).
    let mut per: HashMap<u32, HashMap<String, u32>> = HashMap::new();
    let mut all: HashMap<String, u32> = HashMap::new();
    let mut surface: HashMap<String, HashMap<String, u32>> = HashMap::new();
    let mut size: HashMap<u32, usize> = HashMap::new();
    let mut domains: HashMap<u32, HashMap<String, u32>> = HashMap::new();
    for m in members.iter().filter(|m| m.community > 0) {
        *size.entry(m.community).or_default() += 1;
        if !m.is_content || m.is_domain_root {
            continue;
        }
        if let Some(d) = m.domain.as_ref().filter(|d| !d.is_empty()) {
            *domains
                .entry(m.community)
                .or_default()
                .entry(d.clone())
                .or_default() += 1;
        }
        let counts = per.entry(m.community).or_default();
        for (key, surf) in terms_of(&format!("{}. {}", m.label, m.definition)) {
            *counts.entry(key.clone()).or_default() += 1;
            *all.entry(key.clone()).or_default() += 1;
            *surface.entry(key).or_default().entry(surf).or_default() += 1;
        }
    }
    let mean_total = if per.is_empty() {
        1.0
    } else {
        per.values()
            .map(|c| c.values().sum::<u32>() as f64)
            .sum::<f64>()
            / per.len() as f64
    };

    // Asserted in-community degree between content members, for exemplars.
    let mut degree: HashMap<u32, u32> = HashMap::new();
    for e in edges.iter().filter(|e| e.asserted && e.a != e.b) {
        if let (Some(a), Some(b)) = (by_id.get(&e.a), by_id.get(&e.b)) {
            if a.community > 0 && a.community == b.community && a.is_content && b.is_content {
                *degree.entry(a.id).or_default() += 1;
                *degree.entry(b.id).or_default() += 1;
            }
        }
    }

    let mut ranked: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for m in members.iter().filter(|m| m.is_content && !m.is_domain_root) {
        if let Some(&d) = degree.get(&m.id) {
            ranked.entry(m.community).or_default().push((m.id, d));
        }
    }

    let mut ids: Vec<u32> = size.keys().copied().collect();
    ids.sort_unstable();
    ids.into_iter()
        .map(|c| {
            let counts = per.get(&c);
            let total = counts.map(|m| m.values().sum::<u32>()).unwrap_or(0).max(1) as f64;
            let mut scored: Vec<(String, f64)> = counts
                .into_iter()
                .flatten()
                .filter(|(k, &f)| f >= p.min_community_count && all[*k] >= p.min_corpus_count)
                .map(|(k, &f)| {
                    (
                        k.clone(),
                        (f as f64 / total) * (1.0 + mean_total / all[k] as f64).ln(),
                    )
                })
                .collect();
            scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

            // Compact on stems: a term that is a sub- or super-set of a chosen one is skipped.
            let mut chosen: Vec<String> = Vec::new();
            for (key, _) in &scored {
                let kw: HashSet<&str> = key.split(' ').collect();
                let overlaps = chosen.iter().any(|o| {
                    let ow: HashSet<&str> = o.split(' ').collect();
                    kw.is_subset(&ow) || ow.is_subset(&kw)
                });
                if !overlaps {
                    chosen.push(key.clone());
                    if chosen.len() == p.top_terms {
                        break;
                    }
                }
            }
            let terms: Vec<String> = chosen
                .iter()
                .map(|k| {
                    let forms = &surface[k];
                    forms
                        .iter()
                        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
                        .map(|(f, _)| f.clone())
                        .unwrap_or_else(|| k.clone())
                })
                .collect();
            let label = terms
                .iter()
                .map(|t| title_case(t))
                .collect::<Vec<_>>()
                .join(" \u{b7} ");

            let mut mix: Vec<(String, u32)> = domains
                .get(&c)
                .map(|d| d.iter().map(|(k, v)| (k.clone(), *v)).collect())
                .unwrap_or_default();
            mix.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let dom_total: u32 = mix.iter().map(|(_, v)| v).sum();
            let domain_mix: Vec<DomainShare> = mix
                .iter()
                .take(3)
                .map(|(d, v)| DomainShare {
                    domain: d.clone(),
                    share: *v as f32 / dom_total.max(1) as f32,
                })
                .collect();
            let cross_domain = domain_mix
                .first()
                .is_some_and(|d| d.share < p.cross_domain_below);

            let mut ex = ranked.remove(&c).unwrap_or_default();
            ex.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let exemplars = ex
                .into_iter()
                .take(p.exemplars)
                .map(|(id, _)| Exemplar {
                    id,
                    label: by_id[&id].label.clone(),
                })
                .collect();

            let mut core_ids = core.get(&c).cloned().unwrap_or_default();
            core_ids.sort_unstable();
            CommunityLabel {
                community_id: c,
                stable_id: 0,
                size: size[&c],
                core_size: core_ids.len(),
                has_hull: core_ids.len() > p.hull_min_core,
                core_ids,
                label,
                terms,
                domain_mix,
                cross_domain,
                exemplars,
            }
        })
        .collect()
}

/// Minimum Jaccard overlap for a community to keep its predecessor's identity.
const JACCARD_MIN: f64 = 0.5;

/// Published runs an id stays unused after its community is gone, so that nobody takes the next
/// holder for the old community. After that it is given again: ids stay small, and small ids get
/// colours that differ.
const ID_REST_RUNS: u64 = 10;

/// What the latest community detection run was, for a reader who needs to know how the grouping
/// on screen came about. The shape is fixed: a figure that does not apply is `null`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityRun {
    /// `leiden`, `louvain` or `label_propagation`: what ran, not what was asked for.
    pub algorithm: &'static str,
    /// The requested resolution; `null` for label propagation, which has none.
    pub resolution: Option<f32>,
    /// Newman's modularity of the partition, at resolution 1 whatever was requested.
    pub modularity: Option<f32>,
    /// Whether the partition passed the modularity gate and was applied. When false the
    /// communities on the wire are those of an earlier run.
    pub accepted: bool,
    /// Communities this run found.
    pub community_count: Option<usize>,
    /// Nodes this run put in no community.
    pub unassigned_count: Option<usize>,
    /// RFC 3339, UTC.
    pub computed_at: String,
    /// `gpu` for label propagation, `cpu` for Leiden and Louvain, which run there by design.
    pub execution_path: crate::actors::gpu::analytics_telemetry::ExecutionPath,
}

/// Keeps a stable identity for each community across detection runs.
#[derive(Debug, Default)]
pub struct StableRegistry {
    generation: u64,
    /// Ids whose community is gone, with the generation that last had them.
    resting: HashMap<u64, u64>,
    prev: Vec<(u64, HashSet<u32>)>,
    by_community: HashMap<u32, u64>,
    runs: u64,
    last_run: Option<CommunityRun>,
}

/// The process-wide registry: written once per detection run by the clustering
/// actor (after the modularity gate), read by the labels endpoint.
pub fn registry() -> &'static std::sync::Mutex<StableRegistry> {
    static R: std::sync::OnceLock<std::sync::Mutex<StableRegistry>> = std::sync::OnceLock::new();
    R.get_or_init(|| std::sync::Mutex::new(StableRegistry::new()))
}

fn members_of(assignments: &[(u32, u32)]) -> HashMap<u32, HashSet<u32>> {
    let mut members: HashMap<u32, HashSet<u32>> = HashMap::new();
    for &(node, c) in assignments {
        if c > 0 {
            members.entry(c).or_default().insert(node);
        }
    }
    members
}

impl StableRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    /// The stable id of each community in `assignments` (`(node id, community id)`, community 0 is
    /// ignored): that of the community of the last published run it matches, or the
    /// lowest free one.
    pub fn assign(&self, assignments: &[(u32, u32)]) -> HashMap<u32, u64> {
        let now = members_of(assignments);
        // Every (old, new) pair with Jaccard >= 0.5, best first; each side is claimed once.
        let mut pairs = self.matches(&now);
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut by_community: HashMap<u32, u64> = HashMap::new();
        let mut used_old: HashSet<usize> = HashSet::new();
        for (_, pi, c) in pairs {
            if by_community.contains_key(&c) || used_old.contains(&pi) {
                continue;
            }
            used_old.insert(pi);
            by_community.insert(c, self.prev[pi].0);
        }
        let mut ids: Vec<u32> = now.keys().copied().collect();
        ids.sort_unstable();
        let taken: HashSet<u64> = self.prev.iter().map(|(id, _)| *id).collect();
        let mut free = (1..).filter(|id| !taken.contains(id) && !self.resting.contains_key(id));
        for c in ids {
            by_community
                .entry(c)
                .or_insert_with(|| free.next().expect("there is always a higher number"));
        }
        by_community
    }
    /// The communities in `now` that share enough with one of the last published run: overlap, place
    /// in `prev`, community. Only pairs with a node in common are looked at, as every node without a
    /// link is a community of its own and there can be as many as nodes.
    fn matches(&self, now: &HashMap<u32, HashSet<u32>>) -> Vec<(f64, usize, u32)> {
        let place: HashMap<u32, usize> = (0..)
            .zip(&self.prev)
            .flat_map(|(at, (_, members))| members.iter().map(move |&node| (node, at)))
            .collect();
        let mut pairs = Vec::new();
        let mut shared: HashMap<usize, usize> = HashMap::new();
        for (&c, members) in now {
            shared.clear();
            for at in members.iter().filter_map(|node| place.get(node)) {
                *shared.entry(*at).or_default() += 1;
            }
            for (&at, &inter) in &shared {
                let all = members.len() + self.prev[at].1.len() - inter;
                let overlap = inter as f64 / all as f64;
                if overlap >= JACCARD_MIN {
                    pairs.push((overlap, at, c));
                }
            }
        }
        pairs
    }
    /// Record a detection run that clients see now, with the ids they see and the stable id of
    /// each, and return its generation.
    pub fn publish(&mut self, assignments: &[(u32, u32)], by_community: HashMap<u32, u64>) -> u64 {
        for (id, _) in self.prev.drain(..) {
            self.resting.insert(id, self.generation);
        }
        self.prev = members_of(assignments)
            .into_iter()
            .filter_map(|(c, members)| Some((*by_community.get(&c)?, members)))
            .collect();
        // Equal matches go to the first, so to the lowest id, not to whichever the map gave first.
        self.prev.sort_unstable_by_key(|(id, _)| *id);
        self.by_community = by_community;
        self.generation += 1;
        for (id, _) in &self.prev {
            self.resting.remove(id);
        }
        let generation = self.generation;
        self.resting
            .retain(|_, last| generation - *last < ID_REST_RUNS);
        self.generation
    }
    /// The members of the last published communities under their numbers of now; removed ones go.
    pub fn renumber(&mut self, moved: &HashMap<u32, u32>) {
        for (_, members) in &mut self.prev {
            *members = members
                .iter()
                .filter_map(|n| moved.get(n).copied())
                .collect();
        }
    }
    /// The last published community of each of `node_ids`, or -1.
    pub fn last_groups_of(&self, node_ids: &[u32]) -> Vec<i32> {
        let of: HashMap<u32, i32> = self
            .prev
            .iter()
            .flat_map(|(id, members)| members.iter().map(move |&n| (n, *id as i32)))
            .collect();
        node_ids
            .iter()
            .map(|n| of.get(n).copied().unwrap_or(-1))
            .collect()
    }
    #[cfg(test)]
    pub fn observe(&mut self, assignments: &[(u32, u32)]) -> u64 {
        let by_community = self.assign(assignments);
        self.publish(assignments, by_community)
    }
    /// Remember what the latest detection run was. Kept beside the generation so a reader sees
    /// a run and the communities it left behind in one critical section.
    pub fn record_run(&mut self, run: CommunityRun) {
        self.runs += 1;
        self.last_run = Some(run);
    }
    /// The latest detection run, accepted or not, and how many have been recorded.
    pub fn last_run(&self) -> (u64, Option<CommunityRun>) {
        (self.runs, self.last_run.clone())
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    /// The run's `community_id -> stableId` map, copied so a caller can release the
    /// registry lock before doing any real work.
    pub fn stable_ids(&self) -> HashMap<u32, u64> {
        self.by_community.clone()
    }
    /// Stable id of the run's community `community_id`.
    pub fn stable_id(&self, community_id: u32) -> Option<u64> {
        self.by_community.get(&community_id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(id: u32, community: u32, label: &str, def: &str, domain: &str) -> MemberInput {
        MemberInput {
            id,
            community,
            label: label.into(),
            definition: def.into(),
            domain: Some(domain.into()),
            is_content: true,
            ..Default::default()
        }
    }

    /// Thresholds small enough for a hand-sized corpus.
    fn tiny() -> LabelParams {
        LabelParams {
            k: 3,
            hull_min_core: 2,
            min_corpus_count: 2,
            min_community_count: 2,
            ..Default::default()
        }
    }

    fn corpus() -> Vec<MemberInput> {
        vec![
            // community 1: agents (singular and plural must merge)
            content(1, 1, "Agent", "an agent acts", "ai"),
            content(2, 1, "Agents", "agents coordinate agent teams", "ai"),
            content(3, 1, "Agent Teams", "agent teams share goals", "ai"),
            // community 2: rendering
            content(4, 2, "Shader", "a shader renders pixels", "graphics"),
            content(5, 2, "Shaders", "shaders render pixels fast", "graphics"),
            content(6, 2, "Pixel Shader", "pixel shader stage", "graphics"),
        ]
    }

    #[test]
    fn stemmer_merges_plural_and_singular() {
        assert_eq!(stem("agents"), stem("agent"));
        assert_eq!(stem("agent"), "agent");
        assert_eq!(stem("policies"), stem("policy"));
        assert_eq!(stem("class"), "class", "-ss is not a plural");
        assert_eq!(stem("analysis"), "analysis", "-is is not a plural");
    }

    #[test]
    fn ctfidf_label_merges_agent_and_agents_and_picks_the_distinctive_term() {
        let labels = build_labels(&corpus(), &[], &tiny());
        let c1 = labels
            .iter()
            .find(|l| l.community_id == 1)
            .expect("community 1");
        assert_eq!(c1.terms[0].to_lowercase(), "agent", "terms: {:?}", c1.terms);
        let agentish = c1
            .terms
            .iter()
            .filter(|t| t.to_lowercase().contains("agent"))
            .count();
        assert!(
            agentish <= 2,
            "agent/agents must not fill every slot: {:?}",
            c1.terms
        );
        let c2 = labels.iter().find(|l| l.community_id == 2).unwrap();
        assert!(
            c2.terms.iter().any(|t| t.to_lowercase().contains("shader")),
            "{:?}",
            c2.terms
        );
        assert!(c2.label.to_lowercase().contains("shader"));
    }

    #[test]
    fn display_term_is_the_most_frequent_surface_form() {
        let labels = build_labels(&corpus(), &[], &tiny());
        let c1 = labels.iter().find(|l| l.community_id == 1).unwrap();
        // "agent" x6 vs "agents" x2 in the corpus above.
        assert_eq!(c1.terms[0], "agent");
    }

    #[test]
    fn domain_mix_reports_shares_and_flags_cross_domain() {
        let mut m = corpus();
        m[1].domain = Some("graphics".into()); // community 1: ai 2/3, graphics 1/3
        m[2].domain = Some("graphics".into()); // ai 1/3
        let labels = build_labels(&m, &[], &tiny());
        let c1 = labels.iter().find(|l| l.community_id == 1).unwrap();
        assert_eq!(c1.domain_mix[0].domain, "graphics");
        assert!((c1.domain_mix[0].share - 2.0 / 3.0).abs() < 1e-3);
        assert!(!c1.cross_domain);
        let mut m = corpus();
        m.push(content(7, 1, "Sensor", "sensor data", "robotics"));
        m.push(content(8, 1, "Planner", "planner steps", "robotics"));
        m.push(content(9, 1, "Servo", "servo motor", "robotics"));
        m.push(content(10, 1, "Link", "network link", "networks"));
        let labels = build_labels(&m, &[], &tiny());
        let c1 = labels.iter().find(|l| l.community_id == 1).unwrap();
        assert_eq!(c1.domain_mix.len(), 3);
        assert!(c1.cross_domain, "ai is 3 of 7 (< 0.5): {:?}", c1.domain_mix);
    }

    #[test]
    fn exemplars_rank_by_asserted_degree_and_skip_roots_and_non_content() {
        let mut m = corpus();
        m[0].is_domain_root = true;
        m.push(MemberInput {
            id: 10,
            community: 1,
            label: "Some Page".into(),
            is_content: false,
            ..Default::default()
        });
        let e = |a, b, asserted| EdgeInput { a, b, asserted };
        let edges = [
            e(1, 2, true),
            e(1, 3, true),
            e(1, 10, true),
            e(10, 2, true),
            e(10, 3, true),
            e(2, 3, true),
            e(3, 2, false), // inferred: does not count
            e(4, 5, true),  // other community
            e(2, 5, true),  // cross-community edge: does not count
        ];
        let labels = build_labels(&m, &edges, &tiny());
        let c1 = labels.iter().find(|l| l.community_id == 1).unwrap();
        let ids: Vec<u32> = c1.exemplars.iter().map(|x| x.id).collect();
        assert!(!ids.contains(&1), "domain root excluded: {ids:?}");
        assert!(!ids.contains(&10), "page node excluded: {ids:?}");
        assert_eq!(ids, vec![2, 3], "ranked by asserted in-community degree");
        assert_eq!(c1.exemplars[0].label, "Agents");
    }

    #[test]
    fn topology_core_is_members_with_half_their_neighbours_in_the_community() {
        // 1-2-3 triangle in community 1; 4 in community 1 hangs off 5,6 (community 2).
        let m = vec![
            content(1, 1, "a", "", "d"),
            content(2, 1, "b", "", "d"),
            content(3, 1, "c", "", "d"),
            content(4, 1, "bridge", "", "d"),
            content(5, 2, "e", "", "d"),
            content(6, 2, "f", "", "d"),
        ];
        let e = |a, b| EdgeInput {
            a,
            b,
            asserted: true,
        };
        let edges = [
            e(1, 2),
            e(2, 3),
            e(1, 3),
            e(4, 5),
            e(4, 6),
            e(4, 1),
            e(5, 6),
        ];
        let core = core_members(&m, &edges, &tiny());
        let mut c1 = core[&1].clone();
        c1.sort_unstable();
        assert_eq!(c1, vec![1, 2, 3], "4 has 1/3 same-community neighbours");
        let mut c2 = core[&2].clone();
        c2.sort_unstable();
        assert_eq!(c2, vec![5, 6]);
    }

    #[test]
    fn spatial_core_uses_positions_when_every_member_has_one() {
        // Two clusters on a line; node 3 (community 1) sits inside cluster B.
        let at = |id, c, x: f32| MemberInput {
            id,
            community: c,
            is_content: true,
            pos: Some([x, 0.0, 0.0]),
            ..Default::default()
        };
        let m = vec![
            at(1, 1, 0.0),
            at(2, 1, 1.0),
            at(3, 1, 101.0), // strays among community 2
            at(4, 2, 100.0),
            at(5, 2, 102.0),
            at(6, 2, 103.0),
        ];
        let p = LabelParams { k: 2, ..tiny() };
        let core = core_members(&m, &[], &p);
        let mut c1 = core[&1].clone();
        c1.sort_unstable();
        assert_eq!(c1, vec![1, 2], "positions, not topology (no edges), decide");
        assert!(!core[&1].contains(&3));
    }

    #[test]
    fn hull_needs_a_core_larger_than_the_threshold() {
        let at = |id, c, x: f32| MemberInput {
            id,
            community: c,
            is_content: true,
            pos: Some([x, 0.0, 0.0]),
            ..Default::default()
        };
        let m = vec![
            at(1, 1, 0.0),
            at(2, 1, 1.0),
            at(3, 1, 2.0),
            at(4, 2, 500.0),
            at(5, 2, 900.0),
        ];
        let p = LabelParams {
            k: 2,
            hull_min_core: 2,
            ..tiny()
        };
        let labels = build_labels(&m, &[], &p);
        assert!(
            labels
                .iter()
                .find(|l| l.community_id == 1)
                .unwrap()
                .has_hull
        );
        let c2 = labels.iter().find(|l| l.community_id == 2).unwrap();
        assert!(!c2.has_hull);
        assert_eq!(c2.size, 2);
    }

    #[test]
    fn a_hidden_term_never_reaches_a_visible_label_or_shifts_idf() {
        // The view handed in is what caller_view produced: the private node is absent.
        // Building with it present proves the term would otherwise top the ranking.
        let mut with_private = corpus();
        for i in 20..26 {
            with_private.push(content(i, 1, "Zebrafish", "zebrafish zebrafish", "ai"));
        }
        let leaked = build_labels(&with_private, &[], &tiny());
        assert!(
            leaked[0].terms[0].to_lowercase().contains("zebrafish"),
            "{:?}",
            leaked[0].terms
        );
        let public_only = build_labels(&corpus(), &[], &tiny());
        for l in &public_only {
            assert!(!l.label.to_lowercase().contains("zebrafish"));
            assert!(l
                .terms
                .iter()
                .all(|t| !t.to_lowercase().contains("zebrafish")));
            assert!(l.exemplars.iter().all(|x| x.id < 20));
        }
        assert_eq!(public_only[0].size, 3, "size counts the view only");
    }

    /// One community after the other is replaced by other nodes, over ten thousand runs.
    #[test]
    fn ids_rest_before_they_are_given_again_and_stay_small() {
        const GROUPS: u32 = 12;
        let mut r = StableRegistry::new();
        let mut first: Vec<u32> = (0..GROUPS).map(|g| g * 3).collect();
        let mut last_seen: HashMap<u64, u64> = HashMap::new();
        let mut highest = 0;
        for run in 0..10_000u64 {
            let replaced = (run * 7 % u64::from(GROUPS)) as usize;
            first[replaced] = (GROUPS + run as u32) * 3;
            let nodes: Vec<(u32, u32)> = (1..)
                .zip(&first)
                .flat_map(|(c, &at)| (at..at + 3).map(move |id| (id, c)))
                .collect();
            r.observe(&nodes);
            let ids: HashSet<u64> = r.stable_ids().into_values().collect();
            assert_eq!(ids.len(), GROUPS as usize, "no id twice");
            for id in ids {
                if let Some(last) = last_seen.insert(id, run) {
                    assert!(
                        run - last == 1 || run - last > ID_REST_RUNS,
                        "{id} at {run}"
                    );
                }
                highest = highest.max(id);
            }
        }
        assert!(highest <= u64::from(GROUPS) + ID_REST_RUNS + 1, "{highest}");
    }

    /// The numbers clients see are the stable ids: a community that is no longer the largest keeps
    /// its number, and a run that is not published leaves no trace in the next one's.
    #[test]
    fn a_community_keeps_its_number_when_the_order_by_size_changes() {
        let run = |sizes: [(u32, u32); 2]| -> Vec<(u32, u32)> {
            let of = |(base, size): (u32, u32), c| (base..base + size).map(move |id| (id, c));
            of(sizes[0], 1).chain(of(sizes[1], 2)).collect()
        };
        let mut r = StableRegistry::new();
        let publish = |r: &mut StableRegistry, run: &[(u32, u32)]| {
            let stable = r.assign(run);
            let seen: Vec<_> = run.iter().map(|&(id, c)| (id, stable[&c] as u32)).collect();
            r.publish(&seen, stable.values().map(|&s| (s as u32, s)).collect());
            stable
        };
        let first = publish(&mut r, &run([(0, 10), (100, 8)]));
        assert_eq!(first, HashMap::from([(1, 1), (2, 2)]));
        r.assign(&run([(500, 10), (700, 8)]));
        // Nodes from 100 are the larger community now, so the run numbers them 1.
        let second = publish(&mut r, &run([(100, 12), (0, 9)]));
        assert_eq!(second, HashMap::from([(1, 2), (2, 1)]));
        assert_eq!(r.stable_ids(), HashMap::from([(1, 1), (2, 2)]));
        assert_eq!(r.generation(), 2);
    }

    #[test]
    fn stable_ids_survive_a_renumbered_run_and_split_gets_a_new_one() {
        let mut r = StableRegistry::new();
        let run1: Vec<(u32, u32)> = (0..10)
            .map(|n| (n, 1))
            .chain((10..20).map(|n| (n, 2)))
            .collect();
        assert_eq!(r.observe(&run1), 1);
        let (a, b) = (r.stable_id(1).unwrap(), r.stable_id(2).unwrap());
        assert_ne!(a, b);
        // Renumbered: old 1 -> 7, old 2 -> 3, one member moved, a new community 9 appears.
        let mut run2: Vec<(u32, u32)> = (0..10)
            .map(|n| (n, 7))
            .chain((10..19).map(|n| (n, 3)))
            .collect();
        run2[0] = (0, 3);
        run2.push((19, 9));
        run2.extend((30..34).map(|n| (n, 9)));
        assert_eq!(r.observe(&run2), 2);
        assert_eq!(r.stable_id(7), Some(a));
        assert_eq!(r.stable_id(3), Some(b));
        let fresh = r.stable_id(9).unwrap();
        assert!(
            fresh != a && fresh != b,
            "no overlap >= 0.5 -> new identity"
        );
        // Wire id 0 (unassigned) never gets an identity.
        assert_eq!(r.stable_id(0), None);
    }

    #[test]
    fn two_new_communities_do_not_both_claim_one_old_identity() {
        let mut r = StableRegistry::new();
        let run1: Vec<(u32, u32)> = (0..10).map(|n| (n, 1)).collect();
        r.observe(&run1);
        let a = r.stable_id(1).unwrap();
        // Community 1 splits 6/4: only the 6-share (J=0.6) keeps the identity.
        let run2: Vec<(u32, u32)> = (0..6)
            .map(|n| (n, 5))
            .chain((6..10).map(|n| (n, 6)))
            .collect();
        r.observe(&run2);
        assert_eq!(r.stable_id(5), Some(a));
        assert_ne!(r.stable_id(6), Some(a));
    }

    /// Comparing every community with every old one gives the same pairs.
    #[test]
    fn matching_by_shared_nodes_finds_what_comparing_all_finds() {
        let mut state = 7u64;
        let mut random = |below: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        let mut matched = 0;
        for _ in 0..300 {
            let groups = 1 + random(40);
            let mut run: Vec<(u32, u32)> = (0..120).map(|n| (n, random(groups) as u32)).collect();
            let mut r = StableRegistry::new();
            for _ in 0..4 {
                let now = members_of(&run);
                let mut all = Vec::new();
                for (&c, members) in &now {
                    for (at, (_, old)) in r.prev.iter().enumerate() {
                        let inter = members.intersection(old).count();
                        let j = inter as f64 / (members.len() + old.len() - inter) as f64;
                        if j >= JACCARD_MIN {
                            all.push((j, at, c));
                        }
                    }
                }
                let mut found = r.matches(&now);
                for pairs in [&mut all, &mut found] {
                    pairs.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
                }
                assert_eq!(found, all);
                matched += found.len();
                r.observe(&run);
                for _ in 0..random(60) {
                    run[random(120) as usize].1 = random(groups) as u32;
                }
            }
        }
        assert!(matched > 1000, "{matched}");
    }

    /// Nodes without a link are a community each. Comparing all with all took minutes here.
    #[test]
    fn many_communities_of_one_node_are_matched_and_labelled_quickly() {
        const NODES: u32 = 50_000;
        let run: Vec<(u32, u32)> = (0..NODES).map(|n| (n, n + 1)).collect();
        let mut r = StableRegistry::new();
        let begun = std::time::Instant::now();
        r.observe(&run);
        let first = r.stable_ids();
        r.observe(&run);
        assert_eq!(r.stable_ids(), first);
        assert_eq!(first.len(), NODES as usize);
        let members: Vec<MemberInput> = run
            .iter()
            .map(|&(n, c)| content(n, c, "", "", "d"))
            .collect();
        assert_eq!(build_labels(&members, &[], &tiny()).len(), NODES as usize);
        assert!(begun.elapsed().as_secs() < 30, "{:?}", begun.elapsed());
    }

    /// Two equal communities merge, or one parts into equal halves: the same history always gives
    /// the same ids, the lowest first.
    #[test]
    fn equal_claims_on_an_id_are_settled_the_same_way_every_time() {
        let halves: Vec<(u32, u32)> = (0..20).map(|n| (n, 1 + n / 10)).collect();
        let whole: Vec<(u32, u32)> = (0..20).map(|n| (n, 1)).collect();
        for _ in 0..100 {
            let mut r = StableRegistry::new();
            r.observe(&halves);
            r.observe(&whole);
            assert_eq!(r.stable_ids(), HashMap::from([(1, 1)]), "merged");
            r.observe(&halves);
            let split = r.stable_ids();
            assert_eq!(split[&1], 1, "the first half keeps the id");
            assert_eq!(split[&2], 3, "2 rests");
        }
    }
}
