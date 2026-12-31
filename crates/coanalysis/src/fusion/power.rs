//! How often each label comes, for true gains of set sizes (`PROTOCOL-FUSION.md`
//! section 6). No vault: finds are drawn, with page effects, so that links of one page go
//! together.

use rand::Rng;

use super::measure::{Comparison, Label, Link};
use super::recovery::Sizes;
use super::{List, LISTS};
use crate::screen::power::{normal, threshold, PAGES, PAGE_SHARE};
use crate::seeds::{ChaCha20Rng, Seeds};

/// Share of what is left of an outcome, page effects apart, that the fused list has in
/// common with each part. The two parts share nothing else with each other, as they rank
/// by links and by words.
const COMMON: f64 = 0.5;

/// One setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    /// Links hidden in all rounds.
    pub hidden: usize,
    /// Places of a list.
    pub places: usize,
    /// Rounds.
    pub rounds: usize,
    /// Finds of the better part per 100 places.
    pub per_hundred: f64,
    /// Finds of the other part, as a share of those.
    pub weaker: f64,
    /// Finds of the fused list, as a share of those of the better part.
    pub ratio: f64,
}

/// How often each label came, in the order of [`Label::ALL`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Found(pub [f64; Label::ALL.len()]);

impl Found {
    /// The share of a label.
    #[must_use]
    pub fn share(&self, label: Label) -> f64 {
        self.0[label as usize]
    }

    /// The share of the two labels that claim a gain.
    #[must_use]
    pub fn better(&self) -> f64 {
        self.share(Label::WorthHaving) + self.share(Label::BetterOnly)
    }
}

/// Draw the outcome of one test.
fn draw(rng: &mut ChaCha20Rng, setting: &Setting) -> Vec<Link> {
    let finds = setting.per_hundred * (setting.places * setting.rounds) as f64 / 100.0;
    let limit = |share: f64| threshold(share * finds / setting.hidden as f64);
    let limits = [limit(setting.ratio), limit(1.0), limit(setting.weaker)];
    let effect: Vec<f64> = (0..PAGES).map(|_| normal(rng)).collect();
    let (own, rest) = (PAGE_SHARE.sqrt(), (1.0 - PAGE_SHARE).sqrt());
    let mut link = |i: usize| {
        let p = rng.gen_range(0..PAGES);
        let q = (p + rng.gen_range(1..PAGES)) % PAGES;
        let pages = (effect[p as usize] + effect[q as usize]) / 2f64.sqrt();
        let [sn, kw, alone] = [0; 3].map(|_| normal(rng));
        // The fused list has `COMMON` of its variance from each part.
        let both = (COMMON / 2.0).sqrt() * (sn + kw) + (1.0 - COMMON).sqrt() * alone;
        let mut link = Link {
            pages: [p, q],
            round: i % setting.rounds,
            no_text_lost: true,
            in_pool: true,
            found: [[false; 2]; LISTS],
        };
        for ((list, value), limit) in [(List::SnKw, both), (List::Sn, sn), (List::Kw, kw)]
            .into_iter()
            .zip(limits)
        {
            link.found[list as usize] = [own * pages + rest * value > limit; 2];
        }
        link
    };
    (0..setting.hidden).map(&mut link).collect()
}

/// Label `trials` drawn tests.
#[must_use]
pub fn trials(setting: &Setting, sizes: &Sizes, trials: u32) -> Found {
    use rayon::prelude::*;
    let seeds = Seeds::rehearsal();
    let labels: Vec<Label> = (0..u64::from(trials))
        .into_par_iter()
        .map(|trial| {
            let links = draw(&mut seeds.indexed("fusion/power", trial), setting);
            Comparison::new(&links, List::SnKw, 0, sizes.fewest_finds, false).label
        })
        .collect();
    let share = |label| {
        let count = labels.iter().filter(|&&found| found == label).count();
        count as f64 / f64::from(trials)
    };
    Found(Label::ALL.map(share))
}

/// The table of section 6: labels by true gain, for both lengths.
#[must_use]
pub fn table(sizes: &Sizes, hidden: &[usize], count: u32) -> String {
    use std::fmt::Write as _;
    let mut text = String::from(
        "| Hidden | Places | Finds per 100, better part | True ratio | Better | By the minimum \
         gain | No gain worth having | Worse | Undecided or too few |\n\
         |---|---|---|---|---|---|---|---|---|\n",
    );
    for &hidden in hidden {
        for (places, rates) in sizes
            .lengths
            .into_iter()
            .zip([[3.0, 5.0, 15.0], [2.0, 4.0, 8.0]])
        {
            for per_hundred in rates {
                for ratio in [0.8, 1.0, 1.1, 1.2, 1.3, 1.5] {
                    let setting = Setting {
                        hidden,
                        places,
                        rounds: sizes.rounds,
                        per_hundred,
                        weaker: 0.8,
                        ratio,
                    };
                    let found = trials(&setting, sizes, count);
                    let _ = writeln!(
                        text,
                        "| {hidden} | {places} | {per_hundred} | {ratio} | {:.2} | {:.2} | {:.2} | \
                         {:.2} | {:.2} |",
                        found.better(),
                        found.share(Label::WorthHaving),
                        found.share(Label::NoGain),
                        found.share(Label::Worse),
                        found.share(Label::Undecided) + found.share(Label::TooFew),
                    );
                }
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::super::recovery::Scale;
    use super::*;

    #[test]
    fn a_label_is_seldom_false_and_a_large_gain_is_seen() {
        let sizes = Scale::Registered.sizes();
        let at = |ratio, weaker| Setting {
            hidden: 15_000,
            places: 1_000,
            rounds: 20,
            per_hundred: 8.0,
            weaker,
            ratio,
        };
        // With both parts alike the fused list must beat both, so the chance is less.
        let none = trials(&at(1.0, 0.8), &sizes, 1_000);
        assert!(none.better() <= 0.025, "{none:?}");
        assert!(none.share(Label::Worse) <= 0.0225, "{none:?}");
        let least = trials(&at(1.2, 0.8), &sizes, 1_000);
        assert!(least.share(Label::WorthHaving) <= 0.025, "{least:?}");
        assert!(least.share(Label::NoGain) <= 0.0225, "{least:?}");
        assert!(trials(&at(1.5, 0.8), &sizes, 200).share(Label::WorthHaving) > 0.8);
        assert!(trials(&at(0.7, 0.8), &sizes, 200).share(Label::Worse) > 0.8);
    }
}
