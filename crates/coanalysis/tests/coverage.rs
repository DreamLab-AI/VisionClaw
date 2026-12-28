//! Section 14, "Coverage" and "Top-K coverage", in the model of section 13.
//!
//! `cargo test --release --test coverage -- --ignored --nocapture`. The full
//! test has 1,000 trials; `COVERAGE_TRIALS` sets another number and
//! `RAYON_NUM_THREADS` limits the threads.

use std::time::Instant;

use coanalysis::seeds::{ChaCha20Rng, Seeds};
use coanalysis::stats::{Interval, Item, Kind, Level, Measure, Method, Plan, Sample, Score, TOP_K};
use rand::Rng;
use rayon::prelude::*;

const PAGES: usize = 9_900;
/// Items of each kind.
const PAIRS: usize = 10_000;
const REPLICATES: usize = 999;
const TRIALS: usize = 1_000;

/// Popularity: log-normal with this median and spread, cut at the last value.
/// The protocol does not give the spread; this is the one of its scripts.
const POPULARITY: (f64, f64, f64) = (11.0, 1.15, 900.0);

/// Correlation of the errors of two methods.
const CORRELATION: f64 = 0.3;

struct Setting {
    /// `μ` of the method; that of NL is 0.
    skill: f64,
    /// `τ`, spread of the page effects.
    page: f64,
    /// `h`, spread of the page effects on linked pairs only.
    linked_page: f64,
}

const SETTINGS: [Setting; 4] = [
    Setting {
        skill: 0.0,
        page: 0.0,
        linked_page: 0.0,
    },
    Setting {
        skill: 0.4,
        page: 0.3,
        linked_page: 0.0,
    },
    Setting {
        skill: 0.4,
        page: 0.3,
        linked_page: 0.3,
    },
    Setting {
        skill: 0.42,
        page: 0.5,
        linked_page: 0.3,
    },
];

fn normal(rng: &mut ChaCha20Rng) -> f64 {
    let radius = (-2.0 * (1.0 - rng.gen::<f64>()).ln()).sqrt();
    radius * (std::f64::consts::TAU * rng.gen::<f64>()).cos()
}

/// Standard normal distribution function, by Simpson's rule from 0.
fn normal_cdf(x: f64) -> f64 {
    let steps = 1_000;
    let h = x / f64::from(steps);
    let density = |i: i32| (-(h * f64::from(i)).powi(2) / 2.0).exp();
    let sum: f64 = (0..=steps)
        .map(|i| {
            density(i)
                * match i {
                    0 => 1.0,
                    i if i == steps => 1.0,
                    i if i % 2 == 1 => 4.0,
                    _ => 2.0,
                }
        })
        .sum();
    0.5 + sum * h / 3.0 / std::f64::consts::TAU.sqrt()
}

impl Setting {
    /// The AUC of a method with this `μ`: the difference of a linked and an
    /// unlinked score is normal with this mean.
    fn auc(&self, skill: f64) -> f64 {
        let variance = 2.0 * (1.0 + 2.0 * self.page.powi(2)) + 2.0 * self.linked_page.powi(2);
        normal_cdf(skill / variance.sqrt())
    }

    fn sample(&self, rng: &mut ChaCha20Rng) -> Sample {
        let (median, spread, limit) = POPULARITY;
        let mut total = 0.0;
        let cumulative: Vec<f64> = (0..PAGES)
            .map(|_| {
                total += (median * (spread * normal(rng)).exp()).min(limit);
                total
            })
            .collect();
        let items: Vec<Item> = (0..2 * PAIRS)
            .map(|i| loop {
                let pages = [(); 2].map(|()| {
                    let at = rng.gen::<f64>() * total;
                    cumulative.partition_point(|&c| c <= at) as u32
                });
                if pages[0] != pages[1] {
                    let kind = if i < PAIRS {
                        Kind::Linked
                    } else {
                        Kind::Unlinked
                    };
                    break Item { pages, kind };
                }
            })
            .collect();
        let shared: Vec<f64> = items.iter().map(|_| normal(rng)).collect();
        let methods = [("NL", 0.0), ("M", self.skill)]
            .map(|(name, skill)| {
                let mut effects = || -> Vec<f64> { (0..PAGES).map(|_| normal(rng)).collect() };
                let (always, linked) = (effects(), effects());
                let scores = items
                    .iter()
                    .zip(&shared)
                    .map(|(item, common)| {
                        let both = |effect: &[f64]| -> f64 {
                            item.pages.iter().map(|&p| effect[p as usize]).sum()
                        };
                        let mut score = self.page * both(&always)
                            + CORRELATION.sqrt() * common
                            + (1.0 - CORRELATION).sqrt() * normal(rng);
                        if item.kind == Kind::Linked {
                            score += skill + self.linked_page * both(&linked);
                        }
                        Score::round(score).unwrap()
                    })
                    .collect();
                Method {
                    name: name.into(),
                    scores,
                }
            })
            .to_vec();
        Sample::try_new(PAGES, items, methods).unwrap()
    }
}

#[test]
fn the_true_auc_is_right() {
    assert!((normal_cdf(1.959_964) - 0.975).abs() < 1e-7);
    // One sample of each setting: its AUC deviates from the truth by about
    // 0.004 from pairs, a little more with page effects.
    for (s, setting) in SETTINGS.iter().enumerate() {
        let mut rng = Seeds::default().indexed("test/coverage/truth", s as u64);
        let sample = setting.sample(&mut rng);
        for (name, skill) in [("NL", 0.0), ("M", setting.skill)] {
            let found = sample.estimate(name, Measure::Auc).unwrap();
            let truth = setting.auc(skill);
            assert!((found - truth).abs() < 0.03, "{found} against {truth}");
        }
    }
}

#[test]
#[ignore = "many minutes of processor time; run it in release mode"]
fn intervals_cover_the_truth() {
    let trials = std::env::var("COVERAGE_TRIALS")
        .map(|t| t.parse().expect("COVERAGE_TRIALS is a number"))
        .unwrap_or(TRIALS);
    let top = Measure::TopShare(TOP_K);
    let plan = Plan {
        replicates: REPLICATES,
        measures: vec![Measure::Auc, top],
    };
    let mut failures = Vec::new();
    for (s, setting) in SETTINGS.iter().enumerate() {
        let start = Instant::now();
        // The true top-K gain has no formula: a mean over separate samples.
        let gains: Vec<f64> = (0..2 * trials as u64)
            .into_par_iter()
            .map(|t| {
                let purpose = format!("test/coverage/{s}/top");
                let sample = setting.sample(&mut Seeds::default().indexed(&purpose, t));
                sample.estimate("M", top).unwrap() - sample.estimate("NL", top).unwrap()
            })
            .collect();
        let top_truth = gains.iter().sum::<f64>() / gains.len() as f64;
        let (nl, m) = (setting.auc(0.0), setting.auc(setting.skill));
        let rows = [
            (
                "A_NL, 95%",
                "NL",
                None,
                Measure::Auc,
                Level::SECONDARY,
                nl,
                0.94,
            ),
            (
                "A_M, 95%",
                "M",
                None,
                Measure::Auc,
                Level::SECONDARY,
                m,
                0.94,
            ),
            (
                "gain, 95%",
                "M",
                Some("NL"),
                Measure::Auc,
                Level::SECONDARY,
                m - nl,
                0.94,
            ),
            (
                "gain, 98.33%",
                "M",
                Some("NL"),
                Measure::Auc,
                Level::PRIMARY,
                m - nl,
                0.975,
            ),
            (
                "top-K gain, 95%",
                "M",
                Some("NL"),
                top,
                Level::SECONDARY,
                top_truth,
                0.94,
            ),
        ];
        let found: Vec<Vec<Interval>> = (0..trials as u64)
            .into_par_iter()
            .map(|t| {
                let purpose = format!("test/coverage/{s}/sample");
                let sample = setting.sample(&mut Seeds::default().indexed(&purpose, t));
                let purpose = format!("test/coverage/{s}/bootstrap/{t}");
                let drawn = sample
                    .bootstrap(&Seeds::default(), &purpose, &plan)
                    .unwrap();
                rows.iter()
                    .map(|&(_, method, baseline, measure, level, _, _)| {
                        let values = match baseline {
                            Some(b) => drawn.gains(method, b, measure).unwrap(),
                            None => drawn.replicates(method, measure).unwrap().to_vec(),
                        };
                        Interval::from_replicates(&values, level).unwrap()
                    })
                    .collect()
            })
            .collect();
        println!(
            "setting (μ, τ, h) = ({}, {}, {}), {trials} trials, {:.1} s on {} threads",
            setting.skill,
            setting.page,
            setting.linked_page,
            start.elapsed().as_secs_f64(),
            rayon::current_num_threads()
        );
        for (i, &(label, _, _, _, _, truth, least)) in rows.iter().enumerate() {
            let mean = |f: &dyn Fn(Interval) -> f64| {
                found.iter().map(|row| f(row[i])).sum::<f64>() / trials as f64
            };
            let coverage = mean(&|x| f64::from(u8::from(x.contains(truth))));
            let width = mean(&Interval::width);
            println!("    {label:16} true {truth:.4}  coverage {coverage:.4}  width {width:.4}");
            if coverage < least {
                failures.push(format!("setting {s}, {label}: {coverage} < {least}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
