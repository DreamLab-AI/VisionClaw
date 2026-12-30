//! A second implementation of `PROTOCOL-debian.md` section 5, written from its text
//! with sets, on a copy of the graph from which the hidden pair is really gone.

use std::collections::BTreeSet;

use coanalysis::footing::{invented, ranks, scores, Net, Without};
use coanalysis::seeds::Seeds;

type Sets = Vec<BTreeSet<usize>>;

fn z(x: &[f64]) -> Vec<f64> {
    let mut sorted = x.to_vec();
    sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
    let mean = sorted[..10].iter().sum::<f64>() / 10.0;
    x.iter().map(|x| x / (mean + 1e-9)).collect()
}

fn second(
    net: &Net,
    (i, j): (usize, usize),
    without: Without,
    narrow: bool,
) -> ([Vec<f64>; 4], [f64; 4]) {
    let sets = |lists: &Vec<Vec<usize>>| -> Sets {
        let mut sets: Sets = lists.iter().map(|l| l.iter().copied().collect()).collect();
        sets[i].remove(&j);
        sets[j].remove(&i);
        sets
    };
    let (near, needs) = (sets(&net.near), sets(&net.needs));
    let pages = 0..near.len();
    let n = |b: usize| needs.iter().filter(|s| s.contains(&b)).count() as f64;
    let n: Vec<f64> = pages.clone().map(n).collect();
    let in_section = |b: usize| {
        let there = pages.clone().filter(|&p| net.section[p] == net.section[i]);
        there.filter(|&p| needs[p].contains(&b)).count() as f64
    };
    let out = |p: usize| {
        let maintainer = net.maintainer[p] == net.maintainer[i];
        let common = needs[i].intersection(&needs[p]).count() as f64;
        let alike = !needs[i].is_empty() && common >= needs[i].len() as f64 / 2.0;
        let needy = alike || needs[p].contains(&i);
        match without {
            Without::Nothing => false,
            Without::SameMaintainer => maintainer,
            Without::SameNeeds => needy,
            Without::Both => maintainer || needy,
        }
    };
    let witnesses: Vec<usize> = near[i].iter().copied().filter(|&a| !out(a)).collect();
    let s: Vec<f64> = pages
        .clone()
        .map(|b| {
            let shared = witnesses.iter().filter(|&&a| near[a].contains(&b));
            shared
                .map(|&a| 1.0 / (2.0 + near[a].len() as f64).ln())
                .sum()
        })
        .collect();
    let sim = |a: usize| s[a] / (1.0 + near[a].len() as f64).sqrt();
    let mut order: Vec<usize> = pages
        .clone()
        .filter(|&a| a != i && !out(a) && s[a] > 0.0)
        .collect();
    order.sort_by(|&a, &b| sim(b).partial_cmp(&sim(a)).unwrap().then(a.cmp(&b)));
    order.truncate(20);
    let v: Vec<f64> = pages
        .clone()
        .map(|b| {
            let like = order.iter().filter(|&&a| needs[a].contains(&b));
            let like: f64 = like.map(|&a| sim(a) / sim(order[0])).sum();
            let close = witnesses.iter().filter(|&&a| needs[a].contains(&b)).count() as f64;
            (like + 0.3 * close) / (5.0 + n[b]).sqrt()
        })
        .collect();
    let popular: Vec<f64> = n.iter().map(|n| (1.0 + n).ln()).collect();
    let (zv, zs, zp) = (z(&v), z(&s), z(&popular));
    let footing = pages.clone().map(|b| zv[b] + zs[b] + 0.3 * zp[b]).collect();
    let all = [s, n, pages.clone().map(in_section).collect(), footing];
    let reach = |from: usize, to: usize| {
        let (mut seen, mut level) = (BTreeSet::new(), BTreeSet::from([from]));
        while !level.is_empty() {
            level = level
                .iter()
                .flat_map(|&p| needs[p].iter().copied())
                .collect();
            level.retain(|p| seen.insert(*p));
        }
        seen.contains(&to)
    };
    let never = |b: usize| {
        net.equivalent[b] || narrow && (net.nested[i].contains(&b) || reach(i, b) || reach(b, i))
    };
    let never: Vec<bool> = pages.clone().map(never).collect();
    let ranks = all.each_ref().map(|x: &Vec<f64>| {
        let others = pages
            .clone()
            .filter(|&b| b != i && b != j && !near[i].contains(&b) && !never[b]);
        others
            .map(|b| f64::from(u8::from(x[b] > x[j])) + 0.5 * f64::from(u8::from(x[b] == x[j])))
            .sum()
    });
    (all, ranks)
}

#[test]
fn equals_a_second_implementation() {
    use Without::{Both, Nothing, SameMaintainer, SameNeeds};
    let seeds = Seeds::rehearsal();
    for (at, (pages, groups)) in [(60, false), (240, true), (400, false)]
        .into_iter()
        .enumerate()
    {
        let mut rng = seeds.indexed("q2/second", at as u64);
        let mut net = invented::net(pages, groups, &mut rng);
        net.equivalent[7] = true;
        (0..pages).for_each(|p| net.nested[p].push((p + 1) % pages));
        for case in invented::cases(&net, 60, &mut rng) {
            for (without, narrow) in [
                (Nothing, false),
                (SameMaintainer, false),
                (SameNeeds, false),
                (Both, false),
                (Nothing, true),
            ] {
                let ours = scores(&net, case, without);
                let (theirs, places) = second(&net, case, without, narrow);
                for (method, (x, y)) in ours.iter().zip(&theirs).enumerate() {
                    for (b, (x, y)) in x.iter().zip(y).enumerate() {
                        assert!(
                            (x - y).abs() < 1e-9,
                            "{case:?} {without:?} {method} {b}: {x} {y}"
                        );
                    }
                }
                // Ties of the three plain methods are exact; footing's may differ in the last bit.
                let found = ranks(&net, case, without, narrow);
                assert!(
                    found.iter().zip(places).all(|(x, y)| (x - y).abs() <= 1.0),
                    "{found:?} {places:?}"
                );
            }
        }
    }
}
