//! The fusion test from draw to report on made-up vaults, and its lists against a slow
//! reference that is written from `PROTOCOL-FUSION.md` alone.

mod bundle_support;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use bundle_support::{page, vault};
use coanalysis::corpus::{PageIx, Snapshot};
use coanalysis::eligible::{Ground, Rule};
use coanalysis::fusion::flow::{Fusion, GivenUp, Step, Subject};
use coanalysis::fusion::freeze::{is_registered, FusionFreeze};
use coanalysis::fusion::recovery::{Drawn, Lists, Scale, Sizes};
use coanalysis::fusion::synthetic::Row;
use coanalysis::fusion::{List, HEADLINE, REGISTRATION, REPORT};
use coanalysis::methods::{score_all, ItemView};
use coanalysis::names::fold_tokens;
use coanalysis::run::screen_log::Log;
use coanalysis::run::{crates_dir, synthetic as vaults};
use coanalysis::screen::seen::Seen;
use coanalysis::seeds::Seeds;
use coanalysis::synth::Size;
use coanalysis::text::Texts;
use rand::seq::SliceRandom;
use rand::Rng;
use sha2::{Digest, Sha256};

type Pair = (PageIx, PageIx);

/// A small vault: links at random, some of them named in a body, some of those names as
/// wikilinks, few words, and titles that share words. The word `Barely` is in the titles
/// of the first 50 pages, and `Plenty` in those of the first 51.
fn tangle(k: u64, pages: usize) -> tempfile::TempDir {
    let mut rng = Seeds::rehearsal().indexed("fusion/tangle", k);
    let dir = vault();
    let first = ["Amber", "Birch", "Cobalt", "Dune", "Ember"];
    let title = |i: usize| {
        let (barely, plenty) = (["", " Barely"], ["", " Plenty"]);
        let common = pages > 51;
        format!(
            "{} Zone{i}q{}{}",
            first[i % first.len()],
            barely[usize::from(common && i < 50)],
            plenty[usize::from(common && i < 51)]
        )
    };
    let words = [
        "river", "stone", "cloud", "amber", "birch", "engine", "lamp", "field", "cobalt", "dune",
    ];
    for i in 0..pages {
        let mut targets = BTreeSet::new();
        for _ in 0..rng.gen_range(2..6_u8) {
            let j = rng.gen_range(0..pages);
            if j != i {
                targets.insert(j);
            }
        }
        let (mut header, mut body) = (String::new(), String::new());
        for (key, chance) in [("uses", 0.7), ("is-a", 0.3)] {
            let of: Vec<String> = targets
                .iter()
                .filter(|_| rng.gen_bool(chance))
                .map(|&j| format!("  - \"[[{}]]\"\n", title(j)))
                .collect();
            if !of.is_empty() {
                header += &format!("{key}:\n{}", of.concat());
            }
        }
        for line in 0..rng.gen_range(4..9_u8) {
            let some: Vec<&str> = (0..6)
                .map(|_| words[rng.gen_range(0..words.len())])
                .collect();
            body += &some.join(" ");
            if line % 3 == 1 {
                let j = rng.gen_range(0..pages);
                let near = targets.iter().next().copied().unwrap_or(j);
                let named = if rng.gen_bool(0.6) { near } else { j };
                if named != i {
                    body += &if rng.gen_bool(0.4) {
                        format!(" beside [[{}]]", title(named))
                    } else {
                        format!(" beside {}", title(named))
                    };
                }
            }
            body += ".\n\n";
        }
        page(dir.path(), &format!("{}.md", title(i)), &header, &body);
    }
    dir
}

fn sizes() -> Sizes {
    Sizes {
        matched: 200,
        rounds: 4,
        room: 9,
        lengths: [10, 40],
        exchanges: 3,
        ..Scale::Small.sizes()
    }
}

/// One pair of one round, everything worked out anew.
struct Slow<'a> {
    /// The unedited words of every page.
    bodies: &'a [Vec<String>],
    ends: [PageIx; 2],
    neighbours: [Vec<u32>; 2],
    text: [Vec<String>; 2],
    titles: [Vec<String>; 2],
}

impl<'a> Slow<'a> {
    fn new(
        ground: &Ground<'_>,
        bodies: &'a [Vec<String>],
        hidden: &HashSet<Pair>,
        [p, q]: [PageIx; 2],
    ) -> Self {
        let texts = ground.texts();
        let ends = [p, q];
        let text = [(p, q), (q, p)].map(|(page, other)| {
            let text = texts.page(page);
            let mut gone = BTreeSet::new();
            for out in 0..texts.len() {
                let is_hidden = hidden.contains(&(page.min(out), page.max(out)));
                if out == other || is_hidden {
                    gone.extend(text.removed_by(&text.blocks(out)));
                }
            }
            let units = (0..text.units().len()).filter(|unit| !gone.contains(unit));
            units
                .flat_map(|unit| words_of(ground, page, unit))
                .collect()
        });
        Self {
            bodies,
            ends,
            neighbours: ends.map(|page| {
                left_of(ground, hidden, page)
                    .into_iter()
                    .filter(|other| !ends.contains(other))
                    .map(|q| q as u32)
                    .collect()
            }),
            text,
            titles: ends.map(|page| title_words(ground, page).into_iter().collect()),
        }
    }

    fn end(&self, p: u32) -> usize {
        self.ends.iter().position(|&e| e == p as PageIx).unwrap()
    }

    /// The unedited words of every page but the two.
    fn others(&self) -> impl Iterator<Item = &Vec<String>> {
        let pages = self.bodies.iter().enumerate();
        pages
            .filter(|(page, _)| !self.ends.contains(page))
            .map(|(_, words)| words)
    }
}

impl ItemView for Slow<'_> {
    fn degree(&self, p: u32) -> u32 {
        self.neighbours[self.end(p)].len() as u32
    }
    fn neighbours(&self, p: u32) -> &[u32] {
        &self.neighbours[self.end(p)]
    }
    fn text(&self, p: u32) -> &[String] {
        &self.text[self.end(p)]
    }
    fn title_tokens(&self, p: u32) -> &[String] {
        &self.titles[self.end(p)]
    }
    fn doc_freq(&self, token: &str) -> u32 {
        let holds = |words: &&Vec<String>| words.iter().any(|w| w == token);
        self.others().filter(holds).count() as u32
    }
    fn avgdl(&self) -> f64 {
        let words: usize = self.others().map(|words| words.len()).sum();
        words as f64 / self.others().count() as f64
    }
    fn pages_counted(&self) -> u32 {
        self.others().count() as u32
    }
    fn names_other(&self, _: u32) -> bool {
        false
    }
}

fn left_of(ground: &Ground<'_>, hidden: &HashSet<Pair>, page: PageIx) -> Vec<PageIx> {
    let all = 0..ground.corpus().pages.len();
    all.filter(|&q| ground.graph().linked(page, q) && !hidden.contains(&(page.min(q), page.max(q))))
        .collect()
}

fn title_words(ground: &Ground<'_>, page: PageIx) -> BTreeSet<String> {
    let words = fold_tokens(&ground.corpus().pages[page].title).into_iter();
    words.filter(|word| word.chars().count() > 1).collect()
}

/// The folded words of two or more characters of one unit. A wikilink of these bodies has
/// no label of its own, so the words are those of the text as written.
fn words_of(ground: &Ground<'_>, page: PageIx, unit: usize) -> Vec<String> {
    let range = ground.texts().page(page).units()[unit].range.clone();
    let words = fold_tokens(&ground.corpus().pages[page].body[range]).into_iter();
    words.filter(|word| word.chars().count() > 1).collect()
}

/// The place of each pair in one method's ranking, as the exploratory analysis had it.
fn shares(scores: &[f64]) -> Vec<f64> {
    let last = (scores.len() - 1) as f64;
    let share = |x: &f64| {
        let below = scores.iter().filter(|y| *y < x).count() as f64;
        let equal = scores.iter().filter(|y| *y == x).count() as f64;
        (below + (equal - 1.0) / 2.0) / last
    };
    scores.iter().map(share).collect()
}

/// What is served of one round, by the slow way: the pool, every list, and for SN+KW and
/// SN+TS the lists with the second part exchanged.
type Slowly = (Vec<Pair>, BTreeMap<List, Vec<Pair>>, [Vec<Vec<Pair>>; 2]);

/// The served list of one round, by the slow way.
fn slow_lists(
    snapshot: &Snapshot,
    ground: &Ground<'_>,
    hidden: &HashSet<Pair>,
    seeds: &Seeds,
    sizes: &Sizes,
    round: usize,
) -> Slowly {
    let count = snapshot.corpus.pages.len();
    let left: Vec<Vec<PageIx>> = (0..count).map(|p| left_of(ground, hidden, p)).collect();
    let words: Vec<_> = (0..count).map(|p| title_words(ground, p)).collect();
    let common = |word: &String| words.iter().filter(|of| of.contains(word)).count() <= 50;
    let pool: Vec<Pair> = (0..count)
        .flat_map(|p| (p + 1..count).map(move |q| (p, q)))
        .filter(|&(p, q)| !left[p].contains(&q) && ground.excluded_by_name(p, q).is_none())
        .filter(|&(p, q)| {
            // A wikilink in a body joins two pages too, though it is no recorded link.
            let pages = &snapshot.corpus.pages;
            let to =
                |a: PageIx, b: PageIx| pages[a].body.contains(&format!("[[{}]]", pages[b].title));
            hidden.contains(&(p, q)) || !(to(p, q) || to(q, p))
        })
        .filter(|&(p, q)| {
            left[p].iter().any(|b| left[q].contains(b))
                || words[p].intersection(&words[q]).any(common)
        })
        .collect();
    let body = |page: PageIx| {
        let units = 0..ground.texts().page(page).units().len();
        units
            .flat_map(|unit| words_of(ground, page, unit))
            .collect()
    };
    let bodies: Vec<Vec<String>> = (0..count).map(body).collect();
    let scores: Vec<[f64; 5]> = pool
        .iter()
        .map(|&(p, q)| {
            let slow = Slow::new(ground, &bodies, hidden, [p, q]);
            let of = score_all(&slow, p as u32, q as u32).unwrap();
            of.map(|s| s.value())
        })
        .collect();
    let seed = seeds.seed("fusion/ties");
    let seed = u64::from_be_bytes(seed[..8].try_into().unwrap());
    let tie = |(p, q): Pair| {
        let [p, q] = [p, q].map(|page| snapshot.corpus.pages[page].title.clone());
        let mut text = b"coanalysis-bundle-tie\0".to_vec();
        text.extend(seed.to_le_bytes());
        text.extend(format!("{p}\0{q}").bytes());
        u64::from_be_bytes(Sha256::digest(text)[..8].try_into().unwrap())
    };
    let ties: Vec<u64> = pool.iter().map(|&pair| tie(pair)).collect();
    let absent: Vec<Pair> = hidden.iter().copied().collect();
    let forbidden = |(p, q): Pair| {
        let mut absent = absent.clone();
        absent.push((p, q));
        // Exclusions 4 and 5; the pool has none of the others.
        let half = [(p, q), (q, p)].iter().any(|&(page, other)| {
            let text = ground.texts().page(page);
            2 * text.removed_by(&text.blocks(other)).len() > text.units().len()
        });
        half || ground
            .derivations()
            .derivable(p, q, &absent, Rule::Registered)
    };
    let column = |list: List| -> Vec<f64> {
        let method = list.method().unwrap();
        scores.iter().map(|s| s[method]).collect()
    };
    let serve = |keys: Vec<Option<[f64; 2]>>| {
        let mut order: Vec<usize> = (0..pool.len()).filter(|&i| keys[i].is_some()).collect();
        order.sort_by(|&i, &j| {
            let (a, b) = (keys[i].unwrap(), keys[j].unwrap());
            // Equal shares may differ in the last digit of a floating sum.
            let near = |x: f64, y: f64| (x - y).abs() < 1e-12;
            let first = |x: f64, y: f64| {
                if near(x, y) {
                    std::cmp::Ordering::Equal
                } else {
                    y.total_cmp(&x)
                }
            };
            first(a[0], b[0])
                .then(first(a[1], b[1]))
                .then(ties[i].cmp(&ties[j]))
        });
        let mut served: Vec<Pair> = Vec::new();
        for i in order {
            let (p, q) = pool[i];
            let on = |page| {
                served
                    .iter()
                    .filter(|(a, b)| [*a, *b].contains(&page))
                    .count()
            };
            if served.len() < sizes.lengths[1]
                && on(p) < sizes.cap
                && on(q) < sizes.cap
                && !forbidden((p, q))
            {
                served.push((p, q));
            }
        }
        served
    };
    let fuse = |one: &[f64], two: &[f64]| -> Vec<Option<[f64; 2]>> {
        let (a, b) = (shares(one), shares(two));
        let key = |i: usize| (one[i] + two[i] > 0.0).then_some([(a[i] + b[i]) / 2.0, 0.0]);
        (0..pool.len()).map(key).collect()
    };
    let lists = List::ALL.map(|list| {
        let keys: Vec<Option<[f64; 2]>> = if let Some(parts) = list.parts() {
            let [one, two] = parts.map(column);
            fuse(&one, &two)
        } else {
            let (one, two) = match list {
                List::SnThenKw => (column(List::Sn), column(List::Kw)),
                List::KwThenSn => (column(List::Kw), column(List::Sn)),
                _ => (column(list), vec![0.0; pool.len()]),
            };
            let key = |i: usize| (one[i] > 0.0).then_some([one[i], two[i]]);
            (0..pool.len()).map(key).collect()
        };
        (list, serve(keys))
    });
    // Exchanged among pairs of equal SN whose number of links has as many binary digits.
    let (sn, nl) = (column(List::Sn), column(List::Nl));
    let mut cells: BTreeMap<(u64, u32), Vec<usize>> = BTreeMap::new();
    for i in 0..pool.len() {
        let digits = u64::BITS - (nl[i] as u64 + 1).leading_zeros();
        let cell = cells.entry((sn[i].to_bits(), digits)).or_default();
        cell.push(i);
    }
    let exchanged = [List::SnKw, List::SnTs].map(|list| {
        let two = column(list.parts().unwrap()[1]);
        let one = |k: usize| {
            let purpose = format!("fusion/exchange/{}", list.name());
            let mut rng = seeds.indexed(&purpose, (round * sizes.exchanges + k) as u64);
            let mut new = two.clone();
            for cell in cells.values() {
                let mut from = cell.clone();
                from.shuffle(&mut rng);
                for (to, from) in cell.iter().zip(from) {
                    new[*to] = two[from];
                }
            }
            serve(fuse(&sn, &new))
        };
        (0..sizes.exchanges).map(one).collect()
    });
    (pool, lists.into_iter().collect(), exchanged)
}

/// Every list of every round, against the slow reference.
#[test]
fn the_lists_are_those_of_a_slow_reference() {
    let (mut hidden_in_all, mut found_in_all) = (0, 0);
    // The last vault has title words that 50 and 51 pages hold.
    let mut exchanged_in_all = 0.0;
    for (k, pages) in [
        (0, 48),
        (1, 48),
        (2, 48),
        (3, 48),
        (4, 48),
        (5, 48),
        (6, 60),
    ] {
        let dir = tangle(k, pages);
        let snapshot = Snapshot::load(dir.path()).unwrap();
        let texts = Texts::new(&snapshot.corpus);
        let ground = Ground::new(&snapshot, &texts);
        let (seeds, sizes) = (Seeds::new(k), sizes());
        let drawn = Drawn::new(
            &snapshot,
            &texts,
            &ground,
            &Seen::none(),
            None,
            &seeds,
            sizes.clone(),
        )
        .unwrap();
        let Lists {
            links,
            smallest_pool,
            shortest,
        } = drawn.lists(&seeds).unwrap();
        let (mut pools, mut lengths) = (Vec::new(), BTreeMap::<List, Vec<usize>>::new());
        for round in 0..sizes.rounds {
            let of = || links.iter().filter(|link| link.round == round);
            let pair = |pages: [u32; 2]| (pages[0] as PageIx, pages[1] as PageIx);
            let hidden: HashSet<Pair> = of().map(|link| pair(link.pages)).collect();
            hidden_in_all += hidden.len();
            let (pool, lists, exchanged) =
                slow_lists(&snapshot, &ground, &hidden, &seeds, &sizes, round);
            for link in of() {
                let pair = pair(link.pages);
                assert_eq!(link.in_pool, pool.contains(&pair));
                for (list, served) in &lists {
                    let place = served.iter().position(|&p| p == pair);
                    let found = sizes.lengths.map(|k| place.is_some_and(|place| place < k));
                    assert_eq!(link.found[*list as usize], found, "{k} {round} {list:?}");
                    found_in_all += usize::from(found[1]);
                }
                for (shares, lists) in link.shuffled.iter().zip(&exchanged) {
                    for (share, length) in shares.iter().zip(sizes.lengths) {
                        let holds = |of: &&Vec<Pair>| of.iter().take(length).any(|&p| p == pair);
                        let mean = lists.iter().filter(holds).count() as f64 / lists.len() as f64;
                        assert!((share - mean).abs() < 1e-12, "{k} {round} {share} {mean}");
                        exchanged_in_all += mean;
                    }
                }
            }
            pools.push(pool.len());
            for (list, served) in lists {
                lengths.entry(list).or_default().push(served.len());
            }
        }
        assert_eq!(smallest_pool, *pools.iter().min().unwrap());
        for (list, lengths) in lengths {
            assert_eq!(shortest[list as usize], *lengths.iter().min().unwrap());
        }
    }
    assert!(hidden_in_all > 60, "{hidden_in_all}");
    assert!(found_in_all > 60, "{found_in_all}");
    assert!(exchanged_in_all > 20.0, "{exchanged_in_all}");
}

/// A made-up vault with its private folder.
struct Bench {
    dir: tempfile::TempDir,
    subject: Subject,
    fusion: Fusion,
}

impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        vaults::write(&Row::Gain.spec(Size::Small).unwrap(), &vault).unwrap();
        Self {
            subject: Subject::rehearsal(&vault, None, Scale::Small).unwrap(),
            fusion: Fusion::open(&dir.path().join("private"), Some(&vault)).unwrap(),
            dir,
        }
    }

    fn log(&self) -> Log {
        Log::rehearsal_of(&REGISTRATION, &self.dir.path().join("public"))
    }

    fn freeze(&self, seen: &Seen) -> FusionFreeze {
        FusionFreeze::compute(self.subject.digest(), seen, None, None).unwrap()
    }

    fn public(&self, path: &str) -> String {
        std::fs::read_to_string(self.dir.path().join("public").join(path)).unwrap()
    }

    fn states(&self) -> Vec<String> {
        let state = |line: &str| {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            line["state"].as_str().unwrap().to_owned()
        };
        self.public(REGISTRATION.log).lines().map(state).collect()
    }
}

#[test]
fn a_test_runs_once_and_publishes_counts_only() {
    let bench = Bench::new();
    let (seen, log) = (Seen::none(), &mut bench.log());
    let freeze = bench.freeze(&seen);
    let score = |seen: &Seen, log: &mut Log| bench.fusion.score(&bench.subject, seen, log);
    assert!(score(&seen, log).is_err(), "nothing was prepared");
    let step = bench.fusion.prepare(&bench.subject, &freeze, &seen, log);
    assert_eq!(step.unwrap(), Step::Done);
    assert!(bench
        .fusion
        .prepare(&bench.subject, &freeze, &seen, log)
        .is_err());
    // Another list of pairs seen before is another test.
    let other = Seen::new([["a".to_owned(), "b".to_owned()]], [0; 32]).unwrap();
    assert!(score(&other, log).is_err());
    assert_eq!(bench.states(), ["listing"]);

    score(&seen, log).unwrap();
    assert_eq!(bench.states(), ["listing", "scoring", "complete"]);
    let report = |end: &str| bench.public(&format!("{}/{REPORT}.{end}", REGISTRATION.results));
    let (json, text) = (report("json"), report("md"));
    assert!(text.contains(HEADLINE) && text.contains("rehearsal"));
    let snapshot = Snapshot::load(&bench.dir.path().join("vault")).unwrap();
    for page in &snapshot.corpus.pages {
        assert!(!json.contains(&page.title) && !text.contains(&page.title));
        assert!(!json.contains(&format!("\"{}\"", page.id)));
    }
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["comparisons"].as_array().unwrap().len(), 4);
    assert_eq!(value["comparisons"][0]["list"], "SN+KW");
    assert_eq!(value["comparisons"][0]["places"], 200);
    assert!(value["comparisons"][0]["label"].is_string());
    assert!(value["comparisons"][1]["label"].is_null());

    assert!(score(&seen, log).is_err(), "it is complete");
    assert!(bench.fusion.give_up(GivenUp::OwnerEndsIt, log).is_err());
}

#[test]
fn a_run_that_stopped_goes_on_and_gives_the_same_report() {
    let bench = Bench::new();
    let (seen, log) = (Seen::none(), &mut bench.log());
    let freeze = bench.freeze(&seen);
    let prepared = bench.fusion.prepare(&bench.subject, &freeze, &seen, log);
    assert_eq!(prepared.unwrap(), Step::Done);
    bench.fusion.score(&bench.subject, &seen, log).unwrap();
    let report = format!("{}/{REPORT}.json", REGISTRATION.results);
    let first = bench.public(&report);

    // As if the program had stopped after `scoring`.
    let path = bench.dir.path().join("public").join(REGISTRATION.log);
    let lines = bench.public(REGISTRATION.log);
    let two: String = lines.lines().take(2).map(|l| format!("{l}\n")).collect();
    std::fs::write(&path, two).unwrap();
    std::fs::remove_dir_all(bench.fusion.folder().join("result")).unwrap();
    bench.fusion.score(&bench.subject, &seen, log).unwrap();
    assert_eq!(bench.states(), ["listing", "scoring", "complete"]);
    assert_eq!(bench.public(&report), first);

    // A draw that was changed is not scored.
    let two: String = lines.lines().take(1).map(|l| format!("{l}\n")).collect();
    std::fs::write(&path, two).unwrap();
    std::fs::remove_dir_all(bench.fusion.folder().join("result")).unwrap();
    let draw = bench.fusion.folder().join("draw.jsonl");
    let text = std::fs::read_to_string(&draw).unwrap();
    std::fs::write(&draw, text.split_once('\n').unwrap().1).unwrap();
    let why = bench.fusion.score(&bench.subject, &seen, log).unwrap_err();
    assert!(why.to_string().contains("the draw is not the one"), "{why}");
    assert_eq!(bench.states(), ["listing"]);

    // It can be given up once, and that spends it.
    bench.fusion.give_up(GivenUp::DataLost, log).unwrap();
    assert_eq!(bench.states(), ["listing", "void"]);
    assert!(bench.fusion.give_up(GivenUp::DataLost, log).is_err());
    assert!(bench.fusion.score(&bench.subject, &seen, log).is_err());
}

/// Pairs seen before are hidden in no round, and the checks stop a test with too few.
#[test]
fn pairs_seen_before_are_left_out() {
    let bench = Bench::new();
    let sizes = Scale::Small.sizes();
    let seeds = Seeds::rehearsal();
    let draw = |seen: &Seen| {
        let of = |drawn: &Drawn<'_>| Ok((drawn.counts.clone(), drawn.text()));
        bench.subject.with_draw(&seeds, seen, of).unwrap()
    };
    let pairs = |text: &str| -> BTreeSet<[String; 2]> {
        let line = |line: &str| {
            let (p, q, _): (String, String, Option<usize>) = serde_json::from_str(line).unwrap();
            if p < q {
                [p, q]
            } else {
                [q, p]
            }
        };
        text.lines().map(line).collect()
    };
    let (counts, text) = draw(&Seen::none());
    assert_eq!(counts.matched, sizes.matched);
    assert_eq!(counts.fresh, counts.eligible);
    let before = pairs(&text);
    let gone = ["no such page".to_owned(), "nor this".to_owned()];
    let seen = Seen::new(before.iter().cloned().chain([gone]), [1; 32]).unwrap();
    let (later, text) = draw(&seen);
    assert_eq!(later.fresh, counts.eligible - before.len());
    assert_eq!((later.seen, later.seen_not_found), (before.len() + 1, 1));
    assert!(before.is_disjoint(&pairs(&text)));

    let snapshot = Snapshot::load(&bench.dir.path().join("vault")).unwrap();
    let every = snapshot
        .corpus
        .pairs
        .iter()
        .map(|pair| [pair.a, pair.b].map(|page| snapshot.corpus.pages[page].id.clone()));
    let every = Seen::new(every, [2; 32]).unwrap();
    let (freeze, log) = (bench.freeze(&every), &mut bench.log());
    let step = bench.fusion.prepare(&bench.subject, &freeze, &every, log);
    // Too few links end the test: that is no failed check that could be mended.
    assert_eq!(step.unwrap(), Step::TooFewLinks);
    assert_eq!(bench.states(), ["listing", "void"]);
    assert!(bench.public(REGISTRATION.log).contains("too-few-links"));
    assert!(!bench.fusion.folder().exists());
    let none = Seen::none();
    let again = bench.freeze(&none);
    let step = bench.fusion.prepare(&bench.subject, &again, &none, log);
    assert!(step.is_err(), "it is over");
}

/// The rules as they are committed decide whether a real vault is read at all.
/// Links that an earlier state of the corpus did not have are counted and not hidden.
#[test]
fn links_added_since_the_old_snapshot_are_not_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let vault = dir.path().join("vault");
    let old = dir.path().join("old");
    let spec = Row::Gain.spec(Size::Small).unwrap();
    vaults::write(&spec, &vault).unwrap();
    // The same vault before some of its links were drawn.
    vaults::write(&spec.with_withheld(300), &old).unwrap();
    let of = |old: Option<&Path>| {
        let subject = Subject::rehearsal(&vault, old, Scale::Small).unwrap();
        let drawn = |drawn: &Drawn<'_>| Ok((drawn.counts.clone(), drawn.text()));
        let draw = subject.with_draw(&Seeds::rehearsal(), &Seen::none(), drawn);
        draw.unwrap()
    };
    let ((all, _), (some, text)) = (of(None), of(Some(&old)));
    assert_eq!(all.added, 0);
    assert!(some.added > 50, "{some:?}");
    assert_eq!(some.fresh + some.added, all.fresh);
    let had = Snapshot::load(&old).unwrap().corpus;
    let had: HashSet<[&str; 2]> = had
        .pairs
        .iter()
        .flat_map(|pair| {
            let [a, b] = [pair.a, pair.b].map(|page| had.pages[page].id.as_str());
            [[a, b], [b, a]]
        })
        .collect();
    for line in text.lines() {
        let (p, q, _): (String, String, Option<usize>) = serde_json::from_str(line).unwrap();
        assert!(
            had.contains(&[p.as_str(), q.as_str()]),
            "an added link is hidden"
        );
    }
}

/// The mark of a made-up vault can be put into any folder. A clone of the corpus is
/// refused all the same.
#[test]
fn a_marked_clone_of_the_corpus_is_no_rehearsal() {
    let dir = vault();
    let git = |arguments: &[&str]| {
        let mut git = std::process::Command::new("git");
        let git = git.arg("-C").arg(dir.path()).args(arguments);
        assert!(git.status().unwrap().success(), "{arguments:?}");
    };
    page(dir.path(), "Amber.md", "", "Text.");
    Subject::rehearsal(dir.path(), None, Scale::Small).unwrap();
    git(&["init", "--quiet"]);
    Subject::rehearsal(dir.path(), None, Scale::Small).unwrap();
    let address = "https://github.com/DreamLab-AI/visionGraph.git";
    git(&["remote", "add", "origin", address]);
    let why = Subject::rehearsal(dir.path(), None, Scale::Small).unwrap_err();
    assert!(
        why.to_string().contains("clone of the real corpus"),
        "{why}"
    );
}

#[test]
fn a_draft_reads_no_real_data() {
    let path = crates_dir().join("coanalysis/PROTOCOL-FUSION.md");
    let rules = std::fs::read_to_string(path).unwrap();
    let nowhere = Path::new("/no/such/snapshot");
    let why = Subject::real(nowhere, nowhere, "Status: DRAFT, not registered")
        .unwrap_err()
        .to_string();
    assert!(why.contains("draft"), "{why}");
    if is_registered(&rules).is_err() {
        let why = Subject::real(nowhere, nowhere, &rules)
            .unwrap_err()
            .to_string();
        assert!(why.contains("draft"), "{why}");
        for step in ["source", "freeze", "prepare", "score", "void"] {
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_coanalysis"))
                .args(["fusion", step])
                .args(match step {
                    "source" => &[][..],
                    "void" => &["--private", "/no/such", "--reason", "data-lost"],
                    "freeze" => &[
                        "--snapshot",
                        "/no/such",
                        "--old",
                        "/no/such",
                        "--seen",
                        "/no/such",
                        "--private",
                        "/no/such",
                    ],
                    _ => &[
                        "--snapshot",
                        "/no/such",
                        "--old",
                        "/no/such",
                        "--seen",
                        "/no/such",
                        "--private",
                        "/no/such",
                    ],
                })
                .output()
                .unwrap();
            assert!(!output.status.success(), "{step}");
            let said = String::from_utf8_lossy(&output.stderr);
            assert!(said.contains("the rules are a draft"), "{step}: {said}");
        }
    }
    // With registered rules a made-up vault still is not a real one.
    let dir = vault();
    let why = Subject::real(dir.path(), nowhere, "Status: REGISTERED").unwrap_err();
    assert!(why.to_string().contains("made-up"), "{why}");
    std::fs::remove_file(dir.path().join("SYNTHETIC")).unwrap();
    assert!(Subject::rehearsal(dir.path(), None, Scale::Small).is_err());
}
