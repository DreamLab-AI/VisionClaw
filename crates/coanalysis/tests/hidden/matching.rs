use std::collections::{BTreeMap, BTreeSet};

use coanalysis::balance::{self, Fault};
use coanalysis::corpus::{PageIx, Snapshot};
use coanalysis::eligible::{page_pair, Eligible, Exclusion, Ground, Rule};
use coanalysis::matching::{Item, Matching, Rejection, MOST_DRAWS};
use coanalysis::seeds::Seeds;
use coanalysis::text::Texts;
use coanalysis::view::{Level, Views};

use crate::vault::{ix, random, Shape, Vault};

fn run(ground: &Ground<'_>, eligible: &Eligible, seed: u64, target: usize) -> Matching {
    let seeds = Seeds::default();
    Matching::run(
        ground,
        eligible,
        seeds.indexed("test/sample", seed),
        seeds.indexed("test/match", seed),
        target,
    )
}

fn with<T>(vault: &Vault, check: impl FnOnce(&Snapshot, &Ground<'_>, &Eligible) -> T) -> T {
    let snapshot = vault.load();
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(&snapshot, &texts);
    let eligible = ground.eligible();
    check(&snapshot, &ground, &eligible)
}

const SMALL: Shape = Shape {
    pages: 300,
    links: 900,
    filler: 8,
};

/// Check one unlinked item against section 5, from the definitions.
fn verify(ground: &Ground<'_>, eligible: &Eligible, linked: &Item, unlinked: &Item) {
    let is_eligible = |p: PageIx, q: PageIx| {
        let pair = page_pair(p, q);
        eligible
            .pairs
            .binary_search_by_key(&pair, |e| e.pages)
            .is_ok()
    };
    let graph = ground.graph();
    let pages = &ground.corpus().pages;
    let ends = linked.pages().into_iter().zip(unlinked.pages()).enumerate();
    for (end, (p, q)) in ends {
        let (old, new) = (&linked.removals[end], &unlinked.removals[end]);
        assert_eq!(pages[p].domain, pages[q].domain);
        assert_eq!(pages[p].tool, pages[q].tool);
        assert_eq!(graph.degree(p).ilog2(), graph.degree(q).ilog2());
        assert_eq!(old.keys, new.keys);
        assert_eq!(ground.keys(q, new.hidden), new.keys);
        assert_eq!(old.blocks.len(), new.blocks.len());
        assert_eq!(old.units.len(), new.units.len());
        assert_eq!(
            (old.neighbours.len(), &new.neighbours),
            (1, &vec![new.hidden])
        );
        // The partner is `q`'s own, and no neighbour of the other page.
        let other = unlinked.pages()[1 - end];
        assert!(is_eligible(q, new.hidden));
        assert!(new.hidden != other && !graph.linked(new.hidden, other));
        let text = ground.texts().page(q);
        assert_eq!(text.removed_by(&new.blocks), new.units);
        assert!(!text.loses_over_half(new.units.len()));
        // Every block for the other page goes; the rest are for the partner.
        let for_other = text.blocks(other);
        assert!(for_other.iter().all(|u| new.blocks.contains(u)));
        let for_partner = text.blocks(new.hidden);
        assert!(new
            .blocks
            .iter()
            .all(|u| for_other.contains(u) || for_partner.contains(u)));
    }
    let (u, v) = (unlinked.a, unlinked.b);
    assert!(ground.unlinked(u, v) && ground.excluded_by_name(u, v).is_none());
    let absent = [
        (u, unlinked.removals[0].hidden),
        (v, unlinked.removals[1].hidden),
    ];
    assert!(!ground
        .derivations()
        .derivable(u, v, &absent, Rule::Registered));
}

#[test]
fn matched_pairs_agree_exactly_on_a_random_vault() {
    with(&random(&SMALL, "test/vault"), |_, ground, eligible| {
        let matching = run(ground, eligible, 0, usize::MAX);
        assert!(matching.pairs() > 100, "{} pairs", matching.pairs());
        assert!(!matching.is_enough());
        assert!(matching.reserved.is_empty());
        assert_eq!(
            matching.pairs() + matching.unmatched.len(),
            eligible.pairs.len()
        );
        assert!(matching.items.iter().any(|i| !i.loses_no_text()));
        let mut unlinked = BTreeSet::new();
        for pair in matching.items.chunks(2) {
            let [one, two] = pair else { unreachable!() };
            assert!(one.linked && !two.linked);
            assert_eq!((one.partner_item, two.partner_item), (two.id, one.id));
            assert_eq!(one.draw, two.draw);
            assert!((1..=MOST_DRAWS).contains(&one.draw));
            assert!(unlinked.insert(page_pair(two.a, two.b)), "used twice");
            verify(ground, eligible, one, two);
        }
        let balance = balance::check(ground, &matching.items);
        assert!(balance.passes());
        assert_eq!(balance.pairs, matching.pairs());
        // Tests that cannot reject, given the others.
        for impossible in [
            Rejection::SamePartner,
            Rejection::TooFewBlocks,
            Rejection::OverHalf,
            Rejection::Excluded(Exclusion::Equivalent),
            Rejection::Excluded(Exclusion::DomainRoot),
        ] {
            assert!(!matching.rejections.contains_key(&impossible));
        }
        assert!(matching.degree_difference(ground.graph()).unwrap().abs() < 0.5);
        assert!(matching.most_items_on_a_page() >= 2);
        let counts = matching.unmatched_counts(ground);
        let ends: usize = counts.by_domain.values().sum();
        assert_eq!(ends, 2 * matching.unmatched.len());
    });
}

#[test]
fn matching_repeats_and_stops_at_the_target() {
    with(&random(&SMALL, "test/vault"), |_, ground, eligible| {
        let one = run(ground, eligible, 3, 40);
        assert_eq!(one.pairs(), 40);
        assert_eq!(
            40 + one.unmatched.len() + one.reserved.len(),
            eligible.pairs.len()
        );
        assert_ne!(one, run(ground, eligible, 4, 40));
        // A longer run starts with the shorter one.
        assert_eq!(run(ground, eligible, 3, 60).items[..80], one.items[..]);
    });
}

#[test]
fn the_number_of_threads_does_not_matter() {
    let snapshot = random(&SMALL, "test/vault").load();
    let prepare = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build();
        pool.unwrap().install(|| {
            let texts = Texts::new(&snapshot.corpus);
            let ground = Ground::new(&snapshot, &texts);
            let eligible = ground.eligible();
            let matching = run(&ground, &eligible, 0, 50);
            let views = Views::new(&snapshot.corpus, &texts, ground.graph());
            let seen: Vec<_> = matching
                .items
                .iter()
                .map(|item| {
                    let view = views.view(item, Level::L3);
                    let texts = item.pages().map(|p| view.text(p).to_vec());
                    let counts = texts
                        .concat()
                        .iter()
                        .map(|t| view.doc_freq(t))
                        .collect::<Vec<_>>();
                    (texts, counts, view.avgdl().to_bits())
                })
                .collect();
            (eligible, matching, seen)
        })
    };
    assert_eq!(prepare(1), prepare(40));
}

#[test]
fn a_planted_unit_or_a_lost_partner_fails_the_balance() {
    with(&random(&SMALL, "test/vault"), |_, ground, eligible| {
        let clean = run(ground, eligible, 0, 30).items;
        let fault = |change: &dyn Fn(&mut Vec<Item>)| {
            let mut items = clean.clone();
            change(&mut items);
            let found = balance::check(ground, &items);
            assert!(!found.passes());
            found.mismatches[0]
        };
        let planted = fault(&|items| items[4].removals[1].units.push(9_999));
        assert_eq!(
            (planted.item, planted.end, planted.fault),
            (4, 1, Fault::Units)
        );
        assert_eq!(
            fault(&|i| i[4].removals[0].blocks.push(9_999)).fault,
            Fault::Blocks
        );
        assert_eq!(
            fault(&|i| i[5].removals[0].neighbours.clear()).fault,
            Fault::Neighbours
        );
        // An end with keys, whose unlinked partner then hides a page it has none for.
        let (at, end) = (0..clean.len())
            .step_by(2)
            .flat_map(|at| [(at, 0), (at, 1)])
            .find(|&(at, end)| !clean[at].removals[end].keys.is_empty())
            .unwrap();
        let other = clean[at + 1].pages()[1 - end];
        let keys = fault(&|items| items[at + 1].removals[end].hidden = other);
        assert_eq!((keys.item, keys.end, keys.fault), (at, end, Fault::Keys));
        assert_eq!(fault(&|i| drop(i.pop())).fault, Fault::Unpaired);
        assert!(!balance::check(ground, &[]).passes());
    });
}

/// `Ana` uses `Bol`, `Cim` uses `Dun`: `{Ana, Dun}` and `{Cim, Bol}` are the only
/// unlinked pairs to draw. Extra header lines and bodies per page.
fn square(headers: [&str; 4], bodies: [&str; 4], more: &[(&str, &str)]) -> Vault {
    let names = ["Ana", "Bol", "Cim", "Dun"];
    let uses = ["uses: ['[[Bol]]']\n", "", "uses: ['[[Dun]]']\n", ""];
    let mut vault = Vault::default();
    for i in 0..4 {
        let header = format!("{}{}", uses[i], headers[i]);
        vault = vault.page(names[i], header.trim_end(), bodies[i]);
    }
    more.iter().fold(vault, |v, (n, h)| v.page(n, h, "Text."))
}

/// All rejections over ten seeds, and the unlinked pairs found, by stem.
fn outcomes(vault: &Vault) -> (BTreeMap<Rejection, u64>, BTreeSet<[String; 2]>) {
    with(vault, |snapshot, ground, eligible| {
        assert!(eligible
            .pairs
            .iter()
            .any(|p| p.pages == page_pair(ix(snapshot, "Ana"), ix(snapshot, "Bol"))));
        let mut rejections = BTreeMap::new();
        let mut found = BTreeSet::new();
        for seed in 0..10 {
            let matching = run(ground, eligible, seed, usize::MAX);
            for (reason, count) in matching.rejections {
                *rejections.entry(reason).or_insert(0) += count;
            }
            for item in matching.items.iter().filter(|i| !i.linked) {
                found.insert(item.pages().map(|p| snapshot.corpus.pages[p].id.clone()));
            }
        }
        (rejections, found)
    })
}

fn pair(a: &str, b: &str) -> [String; 2] {
    [a.into(), b.into()]
}

const PLAIN: [&str; 4] = ["Text."; 4];

#[test]
fn a_pair_without_a_match_is_given_up_after_a_thousand_draws() {
    let vault = Vault::default()
        .page("Ana", "uses: ['[[Bol]]']", "Text.")
        .page("Bol", "", "Text.");
    with(&vault, |snapshot, ground, eligible| {
        let matching = run(ground, eligible, 0, 5);
        assert!(matching.items.is_empty());
        let only = BTreeMap::from([(Rejection::SamePair, MOST_DRAWS)]);
        assert_eq!(matching.unmatched[0].rejections, only);
        let counts = matching.unmatched_counts(ground);
        let uses = snapshot
            .corpus
            .relations
            .iter()
            .position(|r| r.key == "uses");
        assert_eq!(counts.by_relation, BTreeMap::from([(uses.unwrap(), 1)]));
        assert_eq!(counts.by_blocks, BTreeMap::from([(0, 2)]));
        assert_eq!(counts.by_degree_band, BTreeMap::from([(0, 2)]));
    });
    // With the same key on both pages, either can be drawn for both ends.
    let vault = Vault::default()
        .page("Ana", "uses: ['[[Bol]]']", "Text.")
        .page("Bol", "uses: ['[[Ana]]']", "Text.");
    let (rejections, _) = outcomes(&vault);
    let reasons: Vec<Rejection> = rejections.into_keys().collect();
    assert_eq!(reasons, [Rejection::SamePage, Rejection::SamePair]);
}

#[test]
fn linked_and_used_pairs_are_rejected() {
    let (rejections, found) = outcomes(&square([""; 4], PLAIN, &[]));
    let reasons: Vec<Rejection> = rejections.into_keys().collect();
    assert_eq!(
        reasons,
        [
            Rejection::SamePair,
            Rejection::NotUnlinked,
            Rejection::AlreadyUsed
        ]
    );
    assert_eq!(
        found,
        BTreeSet::from([pair("Ana", "Dun"), pair("Cim", "Bol")])
    );
    // A curated wikilink is enough to spoil a pair.
    let (_, found) = outcomes(&square(["", "", "", "links: ['[[Ana]]']"], PLAIN, &[]));
    assert_eq!(found, BTreeSet::from([pair("Cim", "Bol")]));
}

#[test]
fn each_later_rejection_is_reached_by_its_own_vault() {
    let only_the_other = BTreeSet::from([pair("Cim", "Bol")]);
    let rejected = |vault: &Vault, reason: Rejection| {
        let (rejections, found) = outcomes(vault);
        assert!(
            rejections.contains_key(&reason),
            "{reason:?}: {rejections:?}"
        );
        assert!(!found.contains(&pair("Ana", "Dun")), "{reason:?}");
        found
    };
    let nested = square(["aliases: [Dun Frame]", "", "", ""], PLAIN, &[]);
    let reason = Rejection::Excluded(Exclusion::NestedName);
    assert_eq!(rejected(&nested, reason), only_the_other);

    let partners = square(["", "related-to: ['[[Dun]]']", "", ""], PLAIN, &[]);
    assert!(rejected(&partners, Rejection::NoPartner).is_empty());

    let derivable = square(
        [
            "requires: ['[[Mid]]']",
            "related-to: ['[[Far]]']",
            "related-to: ['[[Far]]']",
            "",
        ],
        PLAIN,
        &[("Mid", "requires: ['[[Dun]]']"), ("Far", "")],
    );
    rejected(&derivable, Rejection::Derivable);

    let too_many = square([""; 4], ["One. A dun. Three. Four", "T.", "T.", "T."], &[]);
    assert_eq!(
        rejected(&too_many, Rejection::TooManyBlocks),
        only_the_other
    );

    // One block each, but the one for `Dun` ends the body and takes one unit.
    let units = square(
        [""; 4],
        [
            "A bol. Two. Three. A dun",
            "T.",
            "A dun. Two. Three. Four",
            "T.",
        ],
        &[],
    );
    assert_eq!(rejected(&units, Rejection::UnitsDiffer), only_the_other);
}

#[test]
fn a_unit_that_names_both_pages_counts_once_as_naming_the_other() {
    let bodies = [
        "A bol and dun. Two. A bol. Four. Five. Six. Seven. Eight",
        "T.",
        "A dun. Two. A dun. Four. Five. Six. Seven. Eight",
        "T.",
    ];
    with(
        &square([""; 4], bodies, &[]),
        |snapshot, ground, eligible| {
            let ana = ix(snapshot, "Ana");
            let items = (0..10).flat_map(|seed| run(ground, eligible, seed, 2).items);
            let mut seen = false;
            for item in items.filter(|i| !i.linked && i.a == ana) {
                assert_eq!(item.removals[0].blocks, [0, 2]);
                assert_eq!(item.removals[0].units, [0, 1, 2, 3]);
                seen = true;
            }
            assert!(seen);
        },
    );
}
