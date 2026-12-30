//! How often a true gain gets each label, and how often the intervals hold the
//! truth, for lists of the registered size (`PROTOCOL-BLIND-REVIEW.md` section 5).
//! No vault: outcomes are drawn.

use rand::Rng;

use super::measure::{Judged, Label, Resampled};
use super::{Arm, Arms};
use crate::seeds::{ChaCha20Rng, Seeds};

/// Pages of the imagined corpus.
const PAGES: u32 = 9_900;
/// Pages among which the pairs with most links lie.
const HUBS: u32 = 30;
/// Share of the variance of "valid" that belongs to pages.
const PAGE_SHARE: f64 = 0.3;

/// One setting: true shares of valid items.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// Of every method but the simplest.
    pub method: f64,
    /// Of the simplest method.
    pub simplest: f64,
    /// Of random pairs.
    pub random: f64,
}

/// What came of the trials of a setting, over all methods and trials.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Found {
    /// Share labelled "holds up".
    pub holds_up: f64,
    /// Share labelled "fails".
    pub fails: f64,
    /// Share of intervals of the gain over the simplest method that hold it.
    pub covered: f64,
    /// Their mean width.
    pub width: f64,
}

fn normal(rng: &mut ChaCha20Rng) -> f64 {
    let radius = (-2.0 * (1.0 - rng.gen::<f64>()).ln()).sqrt();
    radius * (std::f64::consts::TAU * rng.gen::<f64>()).cos()
}

/// The point above which a standard normal value falls with chance `share`:
/// bisection on Simpson's rule.
fn threshold(share: f64) -> f64 {
    let density = |x: f64| (-x * x / 2.0).exp() / std::f64::consts::TAU.sqrt();
    let above = |x: f64| {
        let h = x / 200.0;
        let sum: f64 = (0..=200)
            .map(|i| {
                let times = match i {
                    0 | 200 => 1.0,
                    i if i % 2 == 1 => 4.0,
                    _ => 2.0,
                };
                times * density(h * f64::from(i))
            })
            .sum();
        0.5 - sum * h / 3.0
    };
    let (mut low, mut high) = (-6.0, 6.0);
    for _ in 0..60 {
        let middle = (low + high) / 2.0;
        if above(middle) > share {
            low = middle;
        } else {
            high = middle;
        }
    }
    low
}

/// Draw one review with lists of `k` and `controls` items of each control arm.
fn draw(rng: &mut ChaCha20Rng, setting: Setting, k: usize, controls: usize) -> Vec<Judged> {
    let effect: Vec<f64> = (0..PAGES).map(|_| normal(rng)).collect();
    let mut items = Vec::new();
    for arm in Arm::ALL {
        let (count, share, among) = match arm {
            Arm::Nl => (k, setting.simplest, HUBS),
            Arm::Random => (controls, setting.random, PAGES),
            Arm::KnownTrue => (controls, 0.8, PAGES),
            _ => (k, setting.method, PAGES),
        };
        let limit = threshold(share);
        for _ in 0..count {
            let (p, q) = loop {
                let (p, q) = (rng.gen_range(0..among), rng.gen_range(0..among));
                if p != q {
                    break (p, q);
                }
            };
            let pages = (effect[p as usize] + effect[q as usize]) / 2f64.sqrt();
            let value = PAGE_SHARE.sqrt() * pages + (1.0 - PAGE_SHARE).sqrt() * normal(rng);
            items.push(Judged {
                pages: [p, q],
                arms: Arms::default().with(arm),
                valid: value > limit,
            });
        }
    }
    items
}

/// Label `trials` drawn reviews.
#[must_use]
pub fn trials(
    setting: Setting,
    (k, controls): (usize, usize),
    margin: f64,
    trials: u32,
    replicates: usize,
) -> Found {
    let seeds = Seeds::rehearsal();
    let truth = setting.method - setting.simplest;
    let mut found = Found::default();
    for trial in 0..trials {
        let mut rng = seeds.indexed("blind/power", u64::from(trial));
        let items = draw(&mut rng, setting, k, controls);
        let seeds = Seeds::new(u64::from(trial));
        let drawn = Resampled::new(PAGES, &items, &seeds, replicates).expect("no arm is empty");
        for method in Arm::METHODS {
            let gain = |other| {
                let gain = drawn.gain(method, other).expect("replicates enough");
                gain.interval
            };
            let (simplest, random) = (gain(Arm::Nl), gain(Arm::Random));
            match Label::of(simplest, random, margin) {
                Label::HoldsUp => found.holds_up += 1.0,
                Label::Fails => found.fails += 1.0,
                Label::Undecided => {}
            }
            found.covered += f64::from(u8::from(simplest.contains(truth)));
            found.width += simplest.width();
        }
    }
    let all = f64::from(trials) * Arm::METHODS.len() as f64;
    Found {
        holds_up: found.holds_up / all,
        fails: found.fails / all,
        covered: found.covered / all,
        width: found.width / all,
    }
}
