//! Pages and links: everything of a vault but its bodies.

use std::collections::{BTreeMap, HashSet};

use rand::seq::SliceRandom;
use rand::Rng;
use vault_core::slug::slugify;

use super::lexicon::{self, capital, Lexicon};
use super::{
    Cause, LinkTruth, Mention, PageTruth, Plant, Spec, Truth, DOMAINS, DOMAIN_SHARES,
    RELATION_SHARES, TOOL_SHARES,
};
use crate::seeds::{ChaCha20Rng, Seeds};

/// ChaCha streams under a vault's purpose.
pub(super) mod stream {
    pub(in crate::synth) const PAGES: u64 = 0;
    pub(in crate::synth) const LINKS: u64 = 1;
    pub(in crate::synth) const MENTIONS: u64 = 2;
    pub(in crate::synth) const FOLLOW_ON: u64 = 3;
    pub(in crate::synth) const TEMPLATES: u64 = 4;
    pub(in crate::synth) const PLANTS: u64 = 5;
    pub(in crate::synth) const WITHHELD: u64 = 6;
    /// Page `i` takes stream `BODY + i`.
    pub(in crate::synth) const BODY: u64 = 16;
}

/// Words of one topic; the first [`HEADS`] open titles.
const TOPIC_WORDS: usize = 40;
const HEADS: u32 = 8;
/// Words of a page's own, which a follow-on borrows.
const OWN_WORDS: usize = 5;
/// Words shared by all bodies.
const COMMON_WORDS: usize = 3000;

pub(super) struct Page {
    pub(super) truth: PageTruth,
    pub(super) head: String,
    pub(super) own: Vec<String>,
    /// The tool's class in [`TOOL_SHARES`].
    pub(super) tool_class: usize,
    pub(super) curated: bool,
    pub(super) degree: usize,
    /// Relation key to target pages, as authored.
    pub(super) relations: BTreeMap<&'static str, Vec<usize>>,
    /// The text of a planted page, in the place of a drawn one.
    pub(super) planted_text: Option<String>,
}

pub(super) struct Plan {
    pub(super) pages: Vec<Page>,
    pub(super) links: Vec<LinkTruth>,
    /// The ten domain values.
    pub(super) domains: Vec<String>,
    /// The `generated.via` value of each tool class.
    pub(super) tools: Vec<Option<String>>,
    pub(super) topics: Vec<Vec<String>>,
    pub(super) common: Vec<String>,
    /// For the templates' words.
    pub(super) lexicon: Lexicon,
}

impl Plan {
    pub(super) fn truth(
        self,
        mentions: Vec<Mention>,
        plants: Vec<Plant>,
        withheld: Vec<LinkTruth>,
        grouped: [bool; 2],
    ) -> Truth {
        Truth {
            pages: self.pages.into_iter().map(|p| p.truth).collect(),
            links: self.links,
            mentions,
            plants,
            withheld,
            grouped,
        }
    }
}

/// Class numbers for `n` items in the given shares, shuffled.
fn allot(rng: &mut ChaCha20Rng, n: usize, shares: &[f64]) -> Vec<usize> {
    let mut classes = Vec::with_capacity(n);
    let mut sum = 0.0;
    for (class, share) in shares.iter().enumerate() {
        sum += share;
        let upto = if class + 1 == shares.len() {
            n
        } else {
            ((sum * n as f64).round() as usize).min(n)
        };
        classes.resize(upto.max(classes.len()), class);
    }
    classes.shuffle(rng);
    classes
}

/// Split each domain into groups of about `size` pages; a group number per
/// page, unique over domains, and the number of groups.
fn grouped(rng: &mut ChaCha20Rng, domain: &[usize], size: usize) -> (Vec<usize>, usize) {
    let mut group = vec![0; domain.len()];
    let mut next = 0;
    for d in 0..DOMAINS {
        let mut members: Vec<usize> = (0..domain.len()).filter(|&p| domain[p] == d).collect();
        members.shuffle(rng);
        let groups = ((members.len() + size / 2) / size).max(1);
        for (i, p) in members.into_iter().enumerate() {
            group[p] = next + i % groups;
        }
        next += groups;
    }
    (group, next)
}

/// A log-normal popularity: median 11, spread 1.15, cut at `cut` (section 13).
fn popularity(rng: &mut ChaCha20Rng, cut: f64) -> f64 {
    let (u, v): (f64, f64) = (1.0 - rng.gen::<f64>(), rng.gen());
    let normal = (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos();
    (11.0 * (1.15 * normal).exp()).clamp(1.0, cut)
}

/// Pages that can be drawn by popularity.
#[derive(Default)]
struct Pool {
    members: Vec<usize>,
    cumulative: Vec<f64>,
}

impl Pool {
    fn push(&mut self, page: usize, weight: f64) {
        let total = self.cumulative.last().copied().unwrap_or(0.0);
        self.members.push(page);
        self.cumulative.push(total + weight);
    }

    fn draw(&self, rng: &mut ChaCha20Rng) -> usize {
        let total = self.cumulative.last().copied().unwrap_or(0.0);
        let x = rng.gen::<f64>() * total;
        let i = self.cumulative.partition_point(|&c| c <= x);
        self.members[i.min(self.members.len() - 1)]
    }
}

fn pools(group: &[usize], groups: usize, weight: &[f64]) -> Vec<Pool> {
    let mut pools: Vec<Pool> = (0..groups).map(|_| Pool::default()).collect();
    for (p, &g) in group.iter().enumerate() {
        pools[g].push(p, weight[p]);
    }
    pools
}

pub(super) fn plan(spec: &Spec, seeds: &Seeds, purpose: &str) -> Plan {
    let n = spec.size.pages();
    let rng = &mut seeds.indexed(purpose, stream::PAGES);
    let mut lexicon = Lexicon::default();
    let domains = lexicon.words(rng, DOMAINS);
    let tools: Vec<Option<String>> = (0..TOOL_SHARES.len())
        .map(|t| (t + 1 < TOOL_SHARES.len()).then(|| format!("agent:{}/1.0", lexicon.word(rng))))
        .collect();
    let common = lexicon.words(rng, COMMON_WORDS);

    // Page k < DOMAINS is the root of domain k until the final sort.
    let mut domain: Vec<usize> = (0..DOMAINS).collect();
    domain.extend(allot(rng, n - DOMAINS, &DOMAIN_SHARES));
    let tool = allot(rng, n, &TOOL_SHARES);
    let (topic, topic_count) = grouped(rng, &domain, spec.topic_size);
    let (community, community_count) = grouped(rng, &domain, spec.community_size);
    let topics: Vec<Vec<String>> = (0..topic_count)
        .map(|_| lexicon.words(rng, TOPIC_WORDS))
        .collect();

    let mut pages: Vec<Page> = (0..n)
        .map(|p| {
            let root = p < DOMAINS;
            let head = if root {
                domains[p].clone()
            } else {
                topics[topic[p]][rng.gen_range(0..HEADS) as usize].clone()
            };
            let mut title = capital(&head);
            if !root {
                let more = match rng.gen::<f64>() {
                    x if x < 0.70 => 1,
                    x if x < 0.95 => 2,
                    _ => 3,
                };
                for word in lexicon.words(rng, more) {
                    title.push(' ');
                    title.push_str(&capital(&word));
                }
            }
            let mut aliases = Vec::new();
            if !root && rng.gen::<f64>() < 0.15 {
                let word = capital(&lexicon.word(rng));
                aliases.push(if rng.gen::<bool>() {
                    word
                } else {
                    format!("{} {word}", capital(&head))
                });
            }
            let slug = if !root && rng.gen::<f64>() < 0.05 {
                format!("{head}-{}", lexicon.word(rng))
            } else {
                slugify(&title)
            };
            Page {
                truth: PageTruth {
                    title,
                    domain: domains[domain[p]].clone(),
                    tool: tools[tool[p]].clone(),
                    topic: topic[p],
                    community: community[p],
                    root,
                    aliases,
                    slug,
                    abbreviation: None,
                    ordinary_abbreviation: false,
                },
                head,
                own: lexicon.words(rng, OWN_WORDS),
                tool_class: tool[p],
                curated: rng.gen::<f64>() < 0.2,
                degree: 0,
                relations: BTreeMap::new(),
                planted_text: None,
            }
        })
        .collect();

    abbreviate(spec, rng, &mut pages);

    // The loader walks files in name order: put the pages in that order.
    let mut order: Vec<usize> = (0..n).collect();
    let file = |p: usize| format!("{}.md", pages[p].truth.title);
    order.sort_by_cached_key(|&p| file(p));
    let mut slots: Vec<Option<Page>> = pages.into_iter().map(Some).collect();
    let pages: Vec<Page> = order.iter().filter_map(|&p| slots[p].take()).collect();
    let permuted = |values: &[usize]| order.iter().map(|&p| values[p]).collect::<Vec<_>>();
    let (domain, tool, topic, community) = (
        permuted(&domain),
        permuted(&tool),
        permuted(&topic),
        permuted(&community),
    );

    let mut plan = Plan {
        pages,
        links: Vec::new(),
        domains,
        tools,
        topics,
        common,
        lexicon,
    };
    let cut = (900.0 * n as f64 / super::FULL_PAGES as f64).round();
    let rng = &mut seeds.indexed(purpose, stream::LINKS);
    let weight: Vec<f64> = plan
        .pages
        .iter()
        .map(|p| {
            let drawn = popularity(rng, cut);
            if p.truth.root {
                cut / 4.0
            } else {
                drawn
            }
        })
        .collect();

    let everyone = pools(&vec![0; n], 1, &weight);
    let by_community = pools(&community, community_count, &weight);
    let by_topic = pools(&topic, topic_count, &weight);
    let by_tool = pools(&tool, TOOL_SHARES.len(), &weight);
    let by_domain = pools(&domain, DOMAINS, &weight);
    let shares = spec.links;
    let target = (weight.iter().sum::<f64>() / 2.0).round() as usize;
    let mut seen: HashSet<(usize, usize)> = HashSet::with_capacity(target);
    let mut drawn: Vec<(usize, usize, Cause)> = Vec::with_capacity(target);
    for _ in 0..target {
        let a = everyone[0].draw(rng);
        let x = rng.gen::<f64>();
        let choices = [
            (
                shares.community,
                &by_community[community[a]],
                Cause::Community,
            ),
            (shares.topic, &by_topic[topic[a]], Cause::Topic),
            (shares.tool, &by_tool[tool[a]], Cause::Tool),
            (shares.domain, &by_domain[domain[a]], Cause::Domain),
        ];
        let mut upto = 0.0;
        let chosen = choices.iter().find(|(share, _, _)| {
            upto += share;
            x < upto
        });
        // A full group (a hub in a small one) falls back to all pages.
        let tries = chosen
            .iter()
            .flat_map(|&&(_, pool, cause)| std::iter::repeat_n((pool, cause), 4))
            .chain(std::iter::repeat_n((&everyone[0], Cause::Degree), 20));
        for (pool, cause) in tries {
            let b = pool.draw(rng);
            if a != b && seen.insert((a.min(b), a.max(b))) {
                drawn.push((a.min(b), a.max(b), cause));
                break;
            }
        }
    }
    drawn.sort_unstable();
    relate(rng, &mut plan, &drawn);
    plan
}

/// Give a share of pages a bracketed abbreviation.
fn abbreviate(spec: &Spec, rng: &mut ChaCha20Rng, pages: &mut [Page]) {
    let initials: HashSet<String> = pages
        .iter()
        .map(|p| {
            p.truth
                .title
                .split(' ')
                .filter_map(|w| w.chars().next())
                .collect()
        })
        .collect();
    let mut chosen: Vec<usize> = (DOMAINS..pages.len()).collect();
    chosen.shuffle(rng);
    let count = |share: f64| (share * pages.len() as f64).round() as usize;
    let ordinary = count(spec.abbreviations.ordinary).min(lexicon::ORDINARY.len());
    let invented = count(spec.abbreviations.invented).min(chosen.len() - ordinary);
    let mut words = lexicon::ORDINARY.to_vec();
    words.shuffle(rng);
    for (&p, word) in chosen.iter().zip(&words).take(ordinary) {
        pages[p].truth.abbreviation = Some(word.to_uppercase());
        pages[p].truth.ordinary_abbreviation = true;
    }
    let mut taken = HashSet::new();
    for &p in chosen.iter().skip(ordinary).take(invented) {
        let abbreviation = loop {
            let a = lexicon::abbreviation(rng);
            if !initials.contains(&a) && taken.insert(a.clone()) {
                break a;
            }
        };
        pages[p].truth.abbreviation = Some(abbreviation);
    }
}

fn inverse_of(key: &str) -> Option<&'static str> {
    Some(match key {
        "has-part" => "part-of",
        "part-of" => "has-part",
        "enables" => "enabled-by",
        "enabled-by" => "enables",
        "supports" => "supported-by",
        "supported-by" => "supports",
        _ => return None,
    })
}

/// Give every drawn pair its relation and write it on the authoring side.
fn relate(rng: &mut ChaCha20Rng, plan: &mut Plan, drawn: &[(usize, usize, Cause)]) {
    let n = plan.pages.len();
    let mut rank: Vec<usize> = (0..n).collect();
    rank.shuffle(rng);
    for (p, page) in plan.pages.iter().enumerate() {
        if page.truth.root {
            rank[p] = 0;
        }
    }
    plan.links.reserve(drawn.len());
    for &(a, b, cause) in drawn {
        let mut x = rng.gen::<f64>();
        let mut relation = RELATION_SHARES[RELATION_SHARES.len() - 1].0;
        for (key, share) in RELATION_SHARES {
            if x < share {
                relation = key;
                break;
            }
            x -= share;
        }
        let (high, low) = if (rank[a], a) > (rank[b], b) {
            (a, b)
        } else {
            (b, a)
        };
        let roots = [a, b].map(|p| plan.pages[p].truth.root);
        if roots[0] || roots[1] {
            relation = if roots[0] && roots[1] {
                "related-to"
            } else {
                "is-a"
            };
        }
        let (from, to) = match relation {
            "is-a" if roots[0] != roots[1] => {
                if roots[0] {
                    (b, a)
                } else {
                    (a, b)
                }
            }
            "is-a" | "requires" | "depends-on" | "part-of" => (high, low),
            "has-part" => (low, high),
            _ if rng.gen::<bool>() => (a, b),
            _ => (b, a),
        };
        let mut author = |from: usize, key: &'static str, to: usize| {
            plan.pages[from].relations.entry(key).or_default().push(to);
        };
        author(from, relation, to);
        if let Some(inverse) = inverse_of(relation) {
            if rng.gen::<f64>() < 0.15 {
                author(to, inverse, from);
            }
        }
        if relation != "same-as" && !roots[0] && !roots[1] && rng.gen::<f64>() < 0.04 {
            let second = if relation == "uses" {
                "related-to"
            } else {
                "uses"
            };
            author(from, second, to);
        }
        plan.pages[a].degree += 1;
        plan.pages[b].degree += 1;
        plan.links.push(LinkTruth {
            a,
            b,
            relation,
            cause,
        });
    }
}

/// Take `count` links out of the plan, drawn from those between two pages that are
/// no root and not declared the same. Returns them, sorted.
pub(super) fn withhold(
    count: usize,
    rng: &mut ChaCha20Rng,
    plan: &mut Plan,
) -> Result<Vec<LinkTruth>, String> {
    let mut fit: Vec<usize> = (0..plan.links.len())
        .filter(|&i| {
            let link = &plan.links[i];
            let root = |p: usize| plan.pages[p].truth.root;
            link.relation != "same-as" && !root(link.a) && !root(link.b)
        })
        .collect();
    if fit.len() < count {
        return Err("the vault has too few links to withhold so many".to_owned());
    }
    fit.shuffle(rng);
    let chosen: HashSet<usize> = fit.into_iter().take(count).collect();
    let mut withheld = Vec::with_capacity(count);
    let mut kept = Vec::with_capacity(plan.links.len() - count);
    for (i, link) in std::mem::take(&mut plan.links).into_iter().enumerate() {
        if chosen.contains(&i) {
            withheld.push(link);
        } else {
            kept.push(link);
        }
    }
    plan.links = kept;
    for link in &withheld {
        for (from, to) in [(link.a, link.b), (link.b, link.a)] {
            let page = &mut plan.pages[from];
            page.degree -= 1;
            page.relations.retain(|_, targets| {
                targets.retain(|&target| target != to);
                !targets.is_empty()
            });
        }
    }
    Ok(withheld)
}
