//! The gap classifier on made-up gaps, with the plants of section 7.4.
//!
//! Every test uses the run's size, since 20 made-up tokens spread over too few
//! items are not detectable. The 20 seeds of section 7.4 and the timings are in
//! `cargo test --release --test gapclf -- --ignored --nocapture`.

use std::time::Instant;

use coanalysis::gapclf::{
    check, cross_fit, features, Example, Features, Gap, ItemGaps, Model, PageGaps, Report, UnitType,
};
use coanalysis::seeds::{ChaCha20Rng, Seeds};
use coanalysis::stats::Kind;
use rand::seq::SliceRandom;
use rand::Rng;
use rayon::prelude::*;

const UNITS: [UnitType; 5] = [
    UnitType::Heading,
    UnitType::Bullet,
    UnitType::TableRow,
    UnitType::Code,
    UnitType::Prose,
];

/// A skewed draw from a made-up vocabulary of 30,000 words.
fn word(rng: &mut ChaCha20Rng) -> String {
    let u = f64::from(rng.gen_range(0..1_000_000u32)) / 1e6;
    format!("w{}", (30_000.0f64.powf(u)) as u32)
}

fn context(rng: &mut ChaCha20Rng) -> Vec<String> {
    let mut tokens: Vec<String> = (0..10).map(|_| word(rng)).collect();
    if rng.gen_range(0..2u32) == 0 {
        tokens[9] = "PAGENAME".into();
    }
    tokens
}

fn page(rng: &mut ChaCha20Rng) -> PageGaps {
    let body_units = rng.gen_range(8..40u32);
    // About 61% of pairs lose text at one end or both (section 7.4).
    let gaps = if rng.gen_range(0..100u32) < 38 {
        0
    } else {
        rng.gen_range(1..3u32)
    };
    let gaps = (0..gaps)
        .map(|_| {
            let units = rng.gen_range(1..3u32);
            Gap {
                first_unit: rng.gen_range(0..body_units - units),
                unit_types: (0..units)
                    .map(|_| *UNITS.choose(rng).expect("types"))
                    .collect(),
                tokens: units * rng.gen_range(3..25u32),
                before: context(rng),
                after: context(rng),
            }
        })
        .collect();
    PageGaps { body_units, gaps }
}

/// `pairs` linked and as many unlinked items, drawn alike: no leak.
fn sample(purpose: &str, pages: u32, pairs: usize) -> Vec<Example> {
    let mut rng = Seeds::default().generator(purpose);
    (0..2 * pairs)
        .map(|i| {
            let p = rng.gen_range(0..pages);
            Example {
                pages: [p, (p + rng.gen_range(1..pages)) % pages],
                kind: if i % 2 == 0 {
                    Kind::Linked
                } else {
                    Kind::Unlinked
                },
                gaps: ItemGaps {
                    pages: [page(&mut rng), page(&mut rng)],
                },
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Plant {
    Place,
    Words,
    Number,
}

/// Plant in `percent` of the linked items, taking only those with a gap.
fn plant(examples: &[Example], plant: Plant, percent: usize, purpose: &str) -> Vec<Example> {
    let mut rng = Seeds::default().generator(purpose);
    let mut planted = examples.to_vec();
    let linked = planted.iter().filter(|e| e.kind == Kind::Linked).count();
    let mut with_gap: Vec<usize> = (0..planted.len())
        .filter(|&i| {
            planted[i].kind == Kind::Linked
                && planted[i].gaps.pages.iter().any(|p| !p.gaps.is_empty())
        })
        .collect();
    with_gap.shuffle(&mut rng);
    let wanted = linked * percent / 100;
    assert!(with_gap.len() >= wanted, "too few items with a gap");
    for &i in &with_gap[..wanted] {
        let pages = &mut planted[i].gaps.pages;
        if let Plant::Place = plant {
            for gap in pages.iter_mut().flat_map(|p| &mut p.gaps) {
                gap.first_unit = 0;
            }
            continue;
        }
        let gap = pages
            .iter_mut()
            .find_map(|p| p.gaps.first_mut())
            .expect("has a gap");
        if let Plant::Words = plant {
            gap.after[0] = format!("zzplant{}", rng.gen_range(0..20u32));
        } else {
            gap.unit_types.push(UnitType::Prose);
            gap.tokens += rng.gen_range(3..25u32);
        }
    }
    planted
}

const PAGES: u32 = 9_900;
/// Items of each kind, `n` of section 4.4.
const PAIRS: usize = 10_000;
const REPLICATES: usize = 999;

fn run(examples: &[Example]) -> Report {
    check(PAGES, examples, &Seeds::default(), REPLICATES).unwrap()
}

fn show(name: &str, report: &Report) {
    println!(
        "{name}: AUC {:.4}, interval [{:.4}, {:.4}], passes {}",
        report.auc, report.interval.lower, report.interval.upper, report.passes
    );
}

#[test]
fn no_leak_passes() {
    let report = run(&sample("test/gapclf/null", PAGES, PAIRS));
    show("null", &report);
    assert!((report.auc - 0.5).abs() < 0.015, "{}", report.auc);
    assert!(report.passes);
    assert!(report.fit.predictions.iter().all(Option::is_some));
}

#[test]
fn place_and_word_plants_are_flagged_and_the_number_plant_is_reported() {
    let clean = sample("test/gapclf/null", PAGES, PAIRS);
    for percent in [20, 40] {
        for kind in [Plant::Place, Plant::Words] {
            let report = run(&plant(&clean, kind, percent, "test/gapclf/plant"));
            show(&format!("{kind:?} {percent}%"), &report);
            assert!(!report.passes, "{kind:?} at {percent}% not caught");
        }
        let report = run(&plant(&clean, Plant::Number, percent, "test/gapclf/plant"));
        show(&format!("Number {percent}%"), &report);
    }
}

#[test]
fn thread_count_does_not_change_results() {
    let examples = sample("test/gapclf/threads", 400, 600);
    let on = |threads| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        pool.install(|| check(400, &examples, &Seeds::default(), 199).unwrap())
    };
    let (one, many) = (on(1), on(12));
    assert_eq!(one.auc.to_bits(), many.auc.to_bits());
    assert_eq!(one.interval, many.interval);
    assert_eq!(one.fit.predictions, many.fit.predictions);
    assert_eq!(one.fit.steps, many.fit.steps);
    assert_eq!(one.fit.fold, many.fit.fold);
}

#[test]
fn impossible_input_is_refused() {
    let mut examples = sample("test/gapclf/bad", 50, 20);
    examples[3].pages = [7, 7];
    assert!(cross_fit(50, &examples, &Seeds::default()).is_err());
}

#[test]
#[ignore = "83 whole checks at the run's size; use release mode"]
fn twenty_seeds_and_timing() {
    let clean = sample("test/gapclf/null", PAGES, PAIRS);
    let rows: Vec<Features> = clean.iter().map(|e| features(&e.gaps).unwrap()).collect();
    let refs: Vec<&Features> = rows.iter().collect();
    let labels: Vec<bool> = clean.iter().map(|e| e.kind == Kind::Linked).collect();
    let words: usize = rows.iter().map(|r| r.words.len()).sum();
    println!("mean words per item: {}", words / rows.len());
    let start = Instant::now();
    let model = Model::fit(&refs, &labels).unwrap();
    println!(
        "one fit, {} items, {} features: {:?}, {} Newton steps",
        rows.len(),
        model.coefficients().len(),
        start.elapsed(),
        model.steps()
    );
    let start = Instant::now();
    cross_fit(PAGES, &clean, &Seeds::default()).unwrap();
    println!("15 folds: {:?}", start.elapsed());
    let check_at = |examples: &[Example]| check(PAGES, examples, &Seeds::default(), 9_999).unwrap();
    let start = Instant::now();
    show("unplanted", &check_at(&clean));
    println!("whole check, B = 9,999: {:?}", start.elapsed());
    for percent in [20, 40] {
        for kind in [Plant::Place, Plant::Words, Plant::Number] {
            let start = Instant::now();
            let reports: Vec<Report> = (0..20)
                .into_par_iter()
                .map(|k| {
                    let purpose = format!("test/gapclf/{kind:?}/{k}");
                    check_at(&plant(&clean, kind, percent, &purpose))
                })
                .collect();
            let caught = reports.iter().filter(|r| !r.passes).count();
            let ends = |f: fn(f64, f64) -> f64, of: fn(&Report) -> f64| {
                reports.iter().map(of).reduce(f).expect("20 reports")
            };
            println!(
                "{kind:?} {percent}%: caught {caught}/20, AUC {:.4} to {:.4}, lowest upper end {:.4}, {:?}",
                ends(f64::min, |r| r.auc),
                ends(f64::max, |r| r.auc),
                ends(f64::min, |r| r.interval.upper),
                start.elapsed()
            );
            if !matches!(kind, Plant::Number) {
                assert!(caught >= 19, "{kind:?} at {percent}%");
            }
        }
    }
}
