//! The synthetic vaults of `PROTOCOL.md` section 14, read back by the real
//! loader and checked for the property each row names. Nothing here scores as
//! the registered code will: see `synth_support`.

mod synth_support;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use coanalysis::corpus::{Corpus, Snapshot, Target};
use coanalysis::seeds::Seeds;
use coanalysis::synth::{self, Kind, Placement, Size, Spec, Truth, DOMAINS, SMALL_PAGES};
use synth_support::{build, units, Level, Names, Reading, Vault};

fn small() -> [Spec; 8] {
    let size = Size::Small;
    [
        Spec::no_signal(size),
        Spec::planted(size),
        Spec::below_delta(size),
        Spec::wording_only(size),
        Spec::wording_follow_on(size),
        Spec::tool_trace_links(size),
        Spec::tool_trace_text(size),
        Spec::ordinary_abbreviation(size),
    ]
}

fn median(mut values: Vec<usize>) -> usize {
    values.sort_unstable();
    values[values.len() / 2]
}

/// Every truth link is a loaded pair and the reverse; every wikilink of any
/// kind resolves and joins a linked pair or a planted naming; no name is
/// written that the truth does not list.
fn check_against_loader(spec: &Spec, vault: &Vault) {
    let (truth, corpus) = (&vault.truth, &vault.corpus);
    let kind = spec.kind;
    assert_eq!(corpus.pages.len(), spec.size.pages(), "{kind:?}");
    assert_eq!(corpus.non_public_pages, 0);
    assert_eq!(corpus.non_wikilink_entries, 0);
    for (page, expected) in corpus.pages.iter().zip(&truth.pages) {
        assert_eq!(page.title, expected.title, "{kind:?}: page order");
        assert_eq!(page.slug, expected.slug);
        assert_eq!(page.aliases, expected.aliases);
        assert_eq!(page.domain.as_deref(), Some(expected.domain.as_str()));
        assert_eq!(
            page.tool.as_ref().map(|t| t.via.as_str()),
            expected.tool.as_deref()
        );
    }

    let pairs: Vec<(usize, usize)> = corpus.pairs.iter().map(|p| (p.a, p.b)).collect();
    let linked: Vec<(usize, usize)> = truth.links.iter().map(|l| (l.a, l.b)).collect();
    assert_eq!(pairs, linked, "{kind:?}: pairs");
    for (pair, link) in corpus.pairs.iter().zip(&truth.links) {
        let keys: Vec<&str> = pair
            .relations
            .iter()
            .map(|r| corpus.relations[r.relation].key.as_str())
            .collect();
        // The loader writes an inverse as the key declared first.
        let drawn = match link.relation {
            "part-of" => "has-part",
            "enabled-by" => "enables",
            "supported-by" => "supports",
            other => other,
        };
        assert!(keys.contains(&drawn), "{kind:?}: {drawn} not in {keys:?}");
    }
    for link in &corpus.links {
        assert!(
            matches!(link.target, Target::Page { .. }),
            "{kind:?}: {link:?}"
        );
    }

    let mentioned: HashSet<(usize, usize)> =
        truth.mentions.iter().map(|m| (m.from, m.to)).collect();
    let linked: HashSet<(usize, usize)> = linked.into_iter().collect();
    for &(from, to) in &mentioned {
        assert!(
            linked.contains(&(from.min(to), from.max(to))),
            "unlinked naming"
        );
    }
    for (p, page) in corpus.pages.iter().enumerate() {
        for wikilink in &page.body_links {
            let target = corpus
                .resolver
                .resolve(&wikilink.target, wikilink.alias.as_deref())
                .page()
                .unwrap_or_else(|| panic!("{kind:?}: unresolved {}", wikilink.target));
            assert!(mentioned.contains(&(p, target)));
        }
        for wikilink in &page.curated_links {
            let target = corpus
                .resolver
                .resolve(&wikilink.target, wikilink.alias.as_deref())
                .page()
                .expect("curated links resolve");
            assert!(linked.contains(&(p.min(target), p.max(target))));
        }
    }

    // No accidental name, anywhere.
    let names = Names::new(truth);
    let mut written: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (p, page) in corpus.pages.iter().enumerate() {
        for unit in units(&page.body) {
            for to in names.in_unit(&unit) {
                if to != p {
                    *written.entry((p, to)).or_default() += 1;
                }
            }
        }
    }
    let mut planted: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for m in &truth.mentions {
        *planted.entry((m.from, m.to)).or_default() += 1;
    }
    assert_eq!(written, planted, "{kind:?}: names written");
}

/// No title, alias or slug holds another as a run of words (section 4.3 (3)),
/// which also means none is shared (4.2).
fn check_names_do_not_nest(truth: &Truth) {
    let split =
        |name: &str| -> Vec<String> { name.split([' ', '-']).map(str::to_lowercase).collect() };
    let mut owners: HashMap<Vec<String>, usize> = HashMap::new();
    for (p, page) in truth.pages.iter().enumerate() {
        for name in [&page.title, &page.slug].into_iter().chain(&page.aliases) {
            let owner = owners.insert(split(name), p);
            assert!(owner.is_none_or(|q| q == p), "shared name {name}");
        }
    }
    for (name, &p) in &owners {
        for length in 1..name.len() {
            for run in name.windows(length) {
                assert!(
                    owners.get(run).is_none_or(|&q| q == p),
                    "{name:?} holds another page's name {run:?}"
                );
            }
        }
    }
}

/// Degree and body-size summaries (sections 13 and 16 item 6).
fn check_shape(spec: &Spec, vault: &Vault) {
    let kind = spec.kind;
    let reading = Reading::new(vault);
    let degrees: Vec<usize> = (0..vault.truth.pages.len())
        .filter(|&p| !vault.truth.pages[p].root)
        .map(|p| reading.degree(p))
        .collect();
    let middle = median(degrees.clone());
    assert!(
        (9..=13).contains(&middle),
        "{kind:?}: median degree {middle}"
    );
    let logs: Vec<f64> = degrees.iter().map(|&d| (d.max(1) as f64).ln()).collect();
    let mean = logs.iter().sum::<f64>() / logs.len() as f64;
    let spread = (logs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / logs.len() as f64).sqrt();
    assert!(
        (0.95..=1.3).contains(&spread),
        "{kind:?}: spread {spread:.3}"
    );
    let cut = (900 * spec.size.pages()).div_ceil(synth::FULL_PAGES);
    let largest = degrees.into_iter().max().unwrap();
    assert!(largest <= 2 * cut, "{kind:?}: largest degree {largest}");

    let bodies: Vec<(usize, usize)> = vault
        .corpus
        .pages
        .iter()
        .map(|p| {
            let units = units(&p.body);
            (units.len(), units.iter().map(|u| u.words.len()).sum())
        })
        .collect();
    let (count, tokens) = (
        median(bodies.iter().map(|b| b.0).collect()),
        median(bodies.iter().map(|b| b.1).collect()),
    );
    println!(
        "{kind:?}: median degree {middle}, spread {spread:.2}, units {count}, tokens {tokens}"
    );
    // Follow-ons are extra units on top of the namings.
    let (most_units, most_tokens) = if kind == Kind::WordingFollowOn {
        (23, 290)
    } else {
        (20, 270)
    };
    assert!(
        (15..=most_units).contains(&count),
        "{kind:?}: median units {count}"
    );
    assert!(
        (210..=most_tokens).contains(&tokens),
        "{kind:?}: median tokens {tokens}"
    );
}

#[test]
fn every_kind_loads_as_its_truth_says() {
    for spec in small() {
        let vault = build(&spec);
        assert_eq!(vault.truth.pages.len(), SMALL_PAGES);
        assert_eq!(vault.truth.pages.iter().filter(|p| p.root).count(), DOMAINS);
        // Half of 2,000 pages' popularity, mean near 2 medians.
        let pairs = vault.truth.links.len();
        assert!((15_000..30_000).contains(&pairs), "{pairs} pairs");
        check_against_loader(&spec, &vault);
        check_names_do_not_nest(&vault.truth);
        check_shape(&spec, &vault);
    }
}

#[test]
fn the_same_seed_gives_the_same_bytes_and_another_does_not() {
    let take = |spec: &Spec, master: u64| {
        let dir = tempfile::tempdir().unwrap();
        let truth = synth::write(spec, dir.path(), &Seeds::new(master)).unwrap();
        (Snapshot::load(dir.path()).unwrap().input_digest, truth)
    };
    for spec in small() {
        assert!(spec.purpose().starts_with("test/"));
        let first = take(&spec, 7);
        assert_eq!(first, take(&spec, 7), "{:?}", spec.kind);
        assert_ne!(first.0, take(&spec, 8).0, "{:?}", spec.kind);
        assert_ne!(first.0, take(&spec.clone().replicate(1), 7).0);
    }
    // The two wording vaults differ only in what follows the namings.
    let plain = take(&Spec::wording_only(Size::Small), 7).1;
    let followed = take(&Spec::wording_follow_on(Size::Small), 7).1;
    assert_eq!(plain.pages, followed.pages);
    assert_eq!(plain.links, followed.links);
    let key = |t: &Truth| {
        t.mentions
            .iter()
            .map(|m| (m.from, m.to, m.form == synth::Form::Alias))
            .collect::<Vec<_>>()
    };
    assert_eq!(key(&plain), key(&followed));
}

#[test]
fn a_bad_spec_or_a_used_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut spec = Spec::planted(Size::Small);
    spec.links.topic = 0.9;
    let error = synth::write(&spec, dir.path(), &Seeds::default()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    std::fs::create_dir(dir.path().join("knowledge")).unwrap();
    std::fs::write(dir.path().join("knowledge/Left.md"), "old").unwrap();
    let error =
        synth::write(&Spec::no_signal(Size::Small), dir.path(), &Seeds::default()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
}

/// Is `to` derivable from `from` without their own pair (section 4.3 (5))?
fn derivable(edges: &[Vec<(usize, u8)>], from: usize, to: usize) -> bool {
    const IS_A: u8 = 0;
    const REQUIRES: u8 = 1;
    const HAS_PART: u8 = 2;
    // States: after T only; after a requires; after a has-part.
    let mut seen = HashSet::from([(from, 0u8)]);
    let mut queue = VecDeque::from([(from, 0u8)]);
    while let Some((page, state)) = queue.pop_front() {
        for &(next, relation) in &edges[page] {
            if (page, next) == (from, to) || (page, next) == (to, from) {
                continue;
            }
            let after = match (state, relation) {
                (0, IS_A) => 0,
                (0 | 1, REQUIRES) | (1, IS_A) => 1,
                (0, HAS_PART) | (2, IS_A) => 2,
                _ => continue,
            };
            if next == to {
                return true;
            }
            if seen.insert((next, after)) {
                queue.push_back((next, after));
            }
        }
    }
    false
}

fn reasoning_edges(corpus: &Corpus) -> Vec<Vec<(usize, u8)>> {
    let mut edges = vec![Vec::new(); corpus.pages.len()];
    for pair in &corpus.pairs {
        for r in &pair.relations {
            let relation = match corpus.relations[r.relation].key.as_str() {
                "is-a" => 0,
                "requires" => 1,
                "has-part" => 2,
                _ => continue,
            };
            let (from, to) = if r.forward {
                (pair.a, pair.b)
            } else {
                (pair.b, pair.a)
            };
            edges[from].push((to, relation));
        }
    }
    edges
}

/// Section 4.4 needs n = 10,000 matched, about 34,000 pairs being eligible on
/// the real corpus. The wording vault is the hardest case: it also loses
/// pairs to 4.3 (4).
#[test]
fn a_full_vault_keeps_enough_pairs_eligible() {
    let spec = Spec::wording_only(Size::Full);
    let vault = build(&spec);
    assert_eq!(vault.corpus.pages.len(), synth::FULL_PAGES);
    assert_eq!(vault.corpus.pairs.len(), vault.truth.links.len());
    let edges = reasoning_edges(&vault.corpus);
    let equivalent: HashSet<usize> = vault
        .truth
        .links
        .iter()
        .filter(|l| l.relation == "same-as")
        .flat_map(|l| [l.a, l.b])
        .collect();
    let mut named: HashMap<(usize, usize), usize> = HashMap::new();
    for m in &vault.truth.mentions {
        *named.entry((m.from, m.to)).or_default() += 1;
    }
    let lengths: Vec<usize> = vault
        .corpus
        .pages
        .iter()
        .map(|p| units(&p.body).len())
        .collect();
    let sample: Vec<_> = vault.truth.links.iter().step_by(50).collect();
    let eligible = sample
        .iter()
        .filter(|l| {
            let roots = [l.a, l.b].iter().any(|&p| vault.truth.pages[p].root);
            let heavy = [(l.a, l.b), (l.b, l.a)]
                .iter()
                // A block is at most two units.
                .any(|&(p, q)| 4 * named.get(&(p, q)).copied().unwrap_or(0) > lengths[p]);
            !roots
                && !equivalent.contains(&l.a)
                && !equivalent.contains(&l.b)
                && !heavy
                && !derivable(&edges, l.a, l.b)
                && !derivable(&edges, l.b, l.a)
        })
        .count();
    let estimate = eligible * vault.truth.links.len() / sample.len();
    println!(
        "about {estimate} of {} pairs eligible",
        vault.truth.links.len()
    );
    // Far above the 10,000 to be matched and the real corpus's 34,000.
    assert!(estimate > 45_000, "{estimate}");
}

#[test]
fn taxonomy_and_requirement_have_no_cycle() {
    let vault = build(&Spec::planted(Size::Small));
    let edges = reasoning_edges(&vault.corpus);
    let mut incoming = vec![0; edges.len()];
    for (to, _) in edges.iter().flatten() {
        incoming[*to] += 1;
    }
    // `has-part` runs the other way, so it is left out of this order.
    let mut ready: Vec<usize> = Vec::new();
    for kind in [[0u8, 1], [2, 2]] {
        incoming.fill(0);
        for (to, r) in edges.iter().flatten() {
            incoming[*to] += usize::from(kind.contains(r));
        }
        ready.clear();
        ready.extend((0..edges.len()).filter(|&p| incoming[p] == 0));
        let mut done = 0;
        while let Some(p) = ready.pop() {
            done += 1;
            for &(to, r) in &edges[p] {
                if kind.contains(&r) {
                    incoming[to] -= 1;
                    if incoming[to] == 0 {
                        ready.push(to);
                    }
                }
            }
        }
        assert_eq!(done, edges.len(), "cycle among {kind:?}");
    }
}

/// The share of linked pairs (roots aside) that share a property, and the
/// share expected if each end were redrawn among link ends of its domain.
fn shared<T: std::hash::Hash + Eq + Copy>(truth: &Truth, of: impl Fn(usize) -> T) -> (f64, f64) {
    let links: Vec<(usize, usize)> = truth
        .links
        .iter()
        .filter(|l| !truth.pages[l.a].root && !truth.pages[l.b].root)
        .map(|l| (l.a, l.b))
        .collect();
    // Ends by domain, then by value of the property.
    let mut ends: HashMap<&str, (HashMap<T, f64>, f64)> = HashMap::new();
    for &(a, b) in &links {
        for p in [a, b] {
            let entry = ends.entry(&truth.pages[p].domain).or_default();
            *entry.0.entry(of(p)).or_default() += 1.0;
            entry.1 += 1.0;
        }
    }
    let (mut same, mut expected) = (0.0, 0.0);
    for &(a, b) in &links {
        same += f64::from(u8::from(of(a) == of(b)));
        let (one, m) = &ends[truth.pages[a].domain.as_str()];
        let (other, n) = &ends[truth.pages[b].domain.as_str()];
        expected += one
            .iter()
            .map(|(value, x)| x * other.get(value).unwrap_or(&0.0))
            .sum::<f64>()
            / (m * n);
    }
    let count = links.len() as f64;
    (same / count, expected / count)
}

#[test]
fn no_signal_links_ignore_topics_communities_and_tools() {
    let vault = build(&Spec::no_signal(Size::Small));
    let page = |p: usize| &vault.truth.pages[p];
    // Below expectation by a little: two hubs can be linked only once.
    for (name, (seen, expected)) in [
        ("topic", shared(&vault.truth, |p| page(p).topic)),
        ("community", shared(&vault.truth, |p| page(p).community)),
    ] {
        assert!(
            (seen - expected).abs() < 0.2 * expected + 0.003,
            "{name}: {seen:.4} against {expected:.4}"
        );
    }
    let (seen, expected) = shared(&vault.truth, |p| page(p).tool.as_deref());
    assert!((seen - expected).abs() < 0.02, "tool: {seen} {expected}");
    assert!(vault.truth.mentions.is_empty());
    let a = Reading::new(&vault).auc(5000, Level::L3);
    println!("no signal: {a:?}");
    for auc in [a.nl, a.sn, a.kw, a.ts] {
        assert!((auc - 0.5).abs() < 0.02, "{a:?}");
    }
}

#[test]
fn planted_signal_is_strong_and_below_delta_is_weak() {
    let gains = |spec: &Spec| {
        let vault = build(spec);
        let page = |p: usize| &vault.truth.pages[p];
        let topic = shared(&vault.truth, |p| page(p).topic);
        let community = shared(&vault.truth, |p| page(p).community);
        let a = Reading::new(&vault).auc(5000, Level::L3);
        println!(
            "{:?}: {a:?}, topic {topic:?}, community {community:?}",
            spec.kind
        );
        ([a.sn - a.nl, a.kw - a.nl, a.ts - a.nl], topic, community)
    };
    let (strong, topic, community) = gains(&Spec::planted(Size::Small));
    assert!(topic.0 > topic.1 + 0.2, "{topic:?}");
    assert!(community.0 > community.1 + 0.08, "{community:?}");
    // On a small vault shared neighbours gain less than on a full one.
    assert!(strong[0] > 0.07 && strong[0] < 0.22, "{strong:?}");
    for gain in &strong[1..] {
        assert!(*gain > 0.10 && *gain < 0.20, "{strong:?}");
    }
    let (weak, topic, _) = gains(&Spec::below_delta(Size::Small));
    assert!(topic.0 > topic.1, "{topic:?}");
    for gain in weak {
        assert!(gain.abs() < 0.03, "{weak:?}");
    }
}

#[test]
fn wording_only_signal_is_naming_and_goes_with_the_names() {
    let vault = build(&Spec::wording_only(Size::Small));
    let truth = &vault.truth;
    let named: HashSet<(usize, usize)> = truth
        .mentions
        .iter()
        .map(|m| (m.from.min(m.to), m.from.max(m.to)))
        .collect();
    let share = named.len() as f64 / truth.links.len() as f64;
    assert!((0.48..0.57).contains(&share), "named share {share}");
    let forms: HashSet<String> = truth
        .mentions
        .iter()
        .map(|m| format!("{:?}", m.form))
        .collect();
    assert_eq!(forms.len(), 5, "{forms:?}");
    assert!(truth.mentions.iter().all(|m| !m.follow_on));
    let reading = Reading::new(&vault);
    let (before, after) = (reading.auc(5000, Level::L0), reading.auc(5000, Level::L3));
    println!("wording only: L0 {before:?}\n  L3 {after:?}");
    assert!(before.nm > 0.65 && before.kw > 0.65, "{before:?}");
    assert!((after.nm - 0.5).abs() < 1e-9, "{after:?}");
    for auc in [after.nl, after.sn, after.kw, after.ts] {
        assert!((auc - 0.5).abs() < 0.02, "{after:?}");
    }
}

/// Every follow-on is after its removal block, carries the head and two own
/// words of the page named, and no name.
#[test]
fn follow_on_words_survive_removal_and_leak() {
    let vault = build(&Spec::wording_follow_on(Size::Small));
    let truth = &vault.truth;
    let followed = truth.mentions.iter().filter(|m| m.follow_on).count();
    let share = followed as f64 / truth.mentions.len() as f64;
    assert!((0.47..0.53).contains(&share), "{share}");
    let names = Names::new(truth);
    let mut found = 0;
    for (p, page) in vault.corpus.pages.iter().enumerate() {
        let units = units(&page.body);
        for m in truth.mentions.iter().filter(|m| m.from == p && m.follow_on) {
            let head = truth.pages[m.to]
                .title
                .split(' ')
                .next()
                .unwrap()
                .to_lowercase();
            let carries = units.windows(3).any(|w| {
                names.in_unit(&w[0]).contains(&m.to)
                    && names.in_unit(&w[2]).is_empty()
                    && w[2].words.len() >= 5
                    && w[2].words[1] == head
            });
            found += usize::from(carries);
        }
    }
    assert_eq!(found, followed);
    let reading = Reading::new(&vault);
    let after = reading.auc(5000, Level::L3);
    println!("wording with follow-on: L3 {after:?}");
    assert!(after.kw > 0.56 && after.ts > 0.56, "{after:?}");

    // Inside the block, hiding takes the words with the name.
    let mut spec = Spec::wording_follow_on(Size::Small);
    if let Some(follow_on) = spec.naming.follow_on.as_mut() {
        follow_on.placement = Placement::InBlock;
    }
    let inside = Reading::new(&build(&spec)).auc(5000, Level::L3);
    println!("follow-on inside the block: L3 {inside:?}");
    for auc in [inside.kw, inside.ts] {
        assert!((auc - 0.5).abs() < 0.02, "{inside:?}");
    }
}

#[test]
fn tool_trace_links_follow_the_tool() {
    let vault = build(&Spec::tool_trace_links(Size::Small));
    let (seen, expected) = shared(&vault.truth, |p| vault.truth.pages[p].tool.as_deref());
    println!("same tool: {seen:.3} against {expected:.3} shuffled");
    assert!(seen > 0.75 && expected < 0.3 && seen > 3.0 * expected);
    let reading = Reading::new(&vault);
    let sn = reading.shared_neighbours_by_domain(5000);
    let plain =
        Reading::new(&build(&Spec::no_signal(Size::Small))).shared_neighbours_by_domain(5000);
    println!("shared neighbours, matched on domain: {sn:.3}, no signal {plain:.3}");
    assert!(sn > 0.6 && sn > plain + 0.08, "{sn} {plain}");
}

/// The cosine of two bodies' word counts.
fn cosine(a: &str, b: &str) -> f64 {
    let count = |body: &str| {
        let mut counts: HashMap<String, f64> = HashMap::new();
        for word in units(body).into_iter().flat_map(|u| u.words) {
            *counts.entry(word).or_default() += 1.0;
        }
        let norm = counts.values().map(|x| x * x).sum::<f64>().sqrt();
        counts.values_mut().for_each(|x| *x /= norm);
        counts
    };
    let (a, b) = (count(a), count(b));
    a.iter().filter_map(|(w, x)| b.get(w).map(|y| x * y)).sum()
}

#[test]
fn tool_trace_text_is_one_template_per_tool() {
    let vault = build(&Spec::tool_trace_text(Size::Small));
    let pages = &vault.corpus.pages;
    let via = |p: usize| vault.truth.pages[p].tool.as_deref();
    let (mut same, mut other) = (Vec::new(), Vec::new());
    for p in (0..pages.len() - 1).step_by(3) {
        for q in [p + 1, (p + 700) % pages.len(), (p + 1300) % pages.len()] {
            let score = cosine(&pages[p].body, &pages[q].body);
            if via(p) == via(q) {
                same.push(score);
            } else {
                other.push(score);
            }
        }
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let (same, other) = (mean(&same), mean(&other));
    println!("body cosine: same tool {same:.3}, other {other:.3}");
    assert!(same > 0.85 && other < 0.65, "{same} {other}");
    let a = Reading::new(&vault).auc(5000, Level::L3);
    println!("tool template: {a:?}");
    assert!((a.ts - 0.5).abs() < 0.02, "{a:?}");
}

#[test]
fn abbreviations_include_ordinary_words_common_in_other_bodies() {
    let vault = build(&Spec::ordinary_abbreviation(Size::Small));
    let truth = &vault.truth;
    assert_eq!(truth.pages.len(), SMALL_PAGES);
    let ordinary: Vec<usize> = (0..truth.pages.len())
        .filter(|&p| truth.pages[p].ordinary_abbreviation)
        .collect();
    assert!(ordinary.len() >= 50, "{}", ordinary.len());
    let words: Vec<HashSet<String>> = vault
        .corpus
        .pages
        .iter()
        .map(|p| units(&p.body).into_iter().flat_map(|u| u.words).collect())
        .collect();
    for &p in &ordinary {
        let capitals = truth.pages[p].abbreviation.as_deref().unwrap();
        let bracketed = format!("{} ({capitals})", truth.pages[p].title);
        assert!(vault.corpus.pages[p]
            .body
            .trim_start()
            .starts_with(&bracketed));
        assert_eq!(words.iter().filter(|w| w.contains(capitals)).count(), 1);
        let lower = capitals.to_lowercase();
        let elsewhere = words.iter().filter(|w| w.contains(&lower)).count();
        assert!(elsewhere >= 50, "{lower} in {elsewhere} bodies");
    }
    // Every vault has a few abbreviations of both sorts.
    let plain = build(&Spec::no_signal(Size::Small)).truth;
    let count = |ordinary: bool| {
        plain
            .pages
            .iter()
            .filter(|p| p.abbreviation.is_some() && p.ordinary_abbreviation == ordinary)
            .count()
    };
    assert_eq!((count(true), count(false)), (2, 20));
    assert_eq!(
        Spec::ordinary_abbreviation(Size::Full).kind,
        Kind::OrdinaryAbbreviation
    );
}
