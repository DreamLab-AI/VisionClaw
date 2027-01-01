//! How often a true gain gets each label, and how often the lower end stays below the
//! truth, for lists of the registered size (`PROTOCOL-MODEL-SCREEN.md` section 7).
//! No vault: outcomes are drawn, with page effects, so that pairs of one page go
//! together.

use rand::Rng;

use super::draw::Sizes;
use super::measure::{gain, Judged, Label};
use super::{Arm, Arms};
use crate::seeds::{ChaCha20Rng, Seeds};

/// Pages of the imagined corpus.
pub(crate) const PAGES: u32 = 9_900;
/// Share of the variance of an outcome that belongs to pages.
pub(crate) const PAGE_SHARE: f64 = 0.3;

/// One setting: observed shares of yes, both models together.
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
    /// Share labelled "clears the minimum gain".
    pub clears: f64,
    /// Share labelled that or "points upward".
    pub upward: f64,
    /// Share of gains over the simplest method whose lower end is not above the
    /// truth.
    pub covered: f64,
}

pub(crate) fn normal(rng: &mut ChaCha20Rng) -> f64 {
    let radius = (-2.0 * (1.0 - rng.gen::<f64>()).ln()).sqrt();
    radius * (std::f64::consts::TAU * rng.gen::<f64>()).cos()
}

/// The point above which a standard normal value falls with chance `share`:
/// bisection on Simpson's rule.
pub(crate) fn threshold(share: f64) -> f64 {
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

/// Draw one screen. The lists of a method lie on hub pages, each in at most `cap`
/// of its pairs, as the lists of the real methods may.
fn draw(rng: &mut ChaCha20Rng, setting: Setting, sizes: Sizes) -> Vec<Judged> {
    let effect: Vec<f64> = (0..PAGES).map(|_| normal(rng)).collect();
    let mut items = Vec::new();
    for arm in Arm::ALL {
        let (count, share, hubs) = match arm {
            Arm::Nl => (sizes.list, setting.simplest, true),
            Arm::Random => (sizes.random, setting.random, false),
            Arm::KnownTrue => (sizes.known, 0.8, false),
            _ => (sizes.list, setting.method, true),
        };
        let limit = threshold(share);
        for at in 0..count {
            let other = rng.gen_range(PAGES / 2..PAGES);
            let one = if hubs {
                // Each arm has hubs of its own; the pages opposite are any.
                (arm as usize * 1_000 + at / sizes.cap) as u32
            } else {
                rng.gen_range(0..PAGES / 2)
            };
            let pages = (effect[one as usize] + effect[other as usize]) / 2f64.sqrt();
            let value = PAGE_SHARE.sqrt() * pages + (1.0 - PAGE_SHARE).sqrt() * normal(rng);
            items.push(Judged {
                pages: [one, other],
                arms: Arms::default().with(arm),
                yes: value > limit,
            });
        }
    }
    items
}

/// Label `trials` drawn screens.
#[must_use]
pub fn trials(setting: Setting, sizes: Sizes, trials: u32) -> Found {
    let seeds = Seeds::rehearsal();
    let truth = setting.method - setting.simplest;
    let mut found = Found::default();
    for trial in 0..trials {
        let mut rng = seeds.indexed("screen/power", u64::from(trial));
        let items = draw(&mut rng, setting, sizes);
        for method in Arm::METHODS {
            let both = [Arm::Nl, Arm::Random].map(|other| gain(&items, method, other));
            let label = Label::of(both, &[]);
            let count = |yes: bool| f64::from(u8::from(yes));
            found.clears += count(label == Label::ClearsTheMinimum);
            found.upward += count(label >= Label::PointsUpward);
            found.covered += count(both[0].lower <= truth);
        }
    }
    let all = f64::from(trials) * Arm::METHODS.len() as f64;
    Found {
        clears: found.clears / all,
        upward: found.upward / all,
        covered: found.covered / all,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lower end must hold in 98.33 of 100. 6,000 gains leave a standard error of
    /// 0.17 of a point.
    #[test]
    fn the_lower_end_holds_as_often_as_it_says() {
        for (simplest, method) in [(0.05, 0.05), (0.15, 0.15), (0.05, 0.25), (0.15, 0.45)] {
            let setting = Setting {
                method,
                simplest,
                random: simplest,
            };
            let found = trials(setting, Sizes::default(), 2_000);
            assert!(found.covered >= 0.975, "{setting:?} {found:?}");
        }
    }
}
