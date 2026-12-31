//! How often each label comes, for true gains of set sizes (`PROTOCOL-FUSION.md`
//! section 6). No vault: finds are drawn, with page effects, so that links of one page go
//! together.

use rand::Rng;

use super::measure::{Comparison, Label, Link, PRIMARY};
use super::recovery::Sizes;
use super::{List, LISTS};
use crate::screen::power::{normal, threshold, PAGES, PAGE_SHARE};
use crate::seeds::{ChaCha20Rng, Seeds};

/// Share of what is left of an outcome, page effects apart, that the fused list has in
/// common with each part. The two parts share nothing else with each other, as they rank
/// by links and by words.
const COMMON: f64 = 0.5;

/// Shuffled lists of a round, as registered.
const EXCHANGES: u32 = 20;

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
    /// Share of the gain over the better part that the shuffled lists have too: 0 if all
    /// of it is due to the words of the pairs, 1 if nothing is.
    pub control: f64,
    /// Share of the links whose hiding takes no text. They are found like the others.
    pub clean: f64,
}

/// How often each label came, and each mark on a gain.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Found {
    /// In the order of [`Label::ALL`].
    pub labels: [f64; Label::ALL.len()],
    /// Tests in which the claim holds: better by the minimum gain, without a mark.
    pub counts: f64,
    /// Tests with a gain of any size and no mark.
    pub unmarked: f64,
}

impl Found {
    /// The share of a label.
    #[must_use]
    pub fn share(&self, label: Label) -> f64 {
        self.labels[label as usize]
    }

    /// The share of the labels that say that there is a gain.
    #[must_use]
    pub fn better(&self) -> f64 {
        let gains = Label::ALL.into_iter().filter(|label| label.is_gain());
        gains.map(|label| self.share(label)).sum()
    }
}

/// Draw the outcome of one test.
fn draw(rng: &mut ChaCha20Rng, setting: &Setting) -> Vec<Link> {
    let finds = setting.per_hundred * (setting.places * setting.rounds) as f64 / 100.0;
    let limit = |share: f64| threshold(share * finds / setting.hidden as f64);
    let limits = [limit(setting.ratio), limit(1.0), limit(setting.weaker)];
    let shuffled = limit(1.0 + setting.control * (setting.ratio - 1.0));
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
            no_text_lost: rng.gen_bool(setting.clean),
            in_pool: true,
            found: [[false; 2]; LISTS],
            shuffled: [[0.0; 2]; 2],
        };
        for ((list, value), limit) in [(List::SnKw, both), (List::Sn, sn), (List::Kw, kw)]
            .into_iter()
            .zip(limits)
        {
            link.found[list as usize] = [own * pages + rest * value > limit; 2];
        }
        // A shuffled list knows the pages and SN as the fused one does, and nothing of the
        // pair's words. Few links come near the limit; the others need no draws.
        let known = own * pages + rest * (COMMON / 2.0).sqrt() * sn;
        let open = rest * (1.0 - COMMON / 2.0).sqrt();
        if known + 5.0 * open > shuffled {
            let hits = (0..EXCHANGES).filter(|_| known + open * normal(rng) > shuffled);
            link.shuffled[0] = [hits.count() as f64 / f64::from(EXCHANGES); 2];
        }
        link
    };
    (0..setting.hidden).map(&mut link).collect()
}

/// Label `trials` drawn tests.
#[must_use]
pub fn trials(setting: &Setting, sizes: &Sizes, trials: u32, seeds: &Seeds) -> Found {
    use rayon::prelude::*;
    let tests: Vec<Comparison> = (0..u64::from(trials))
        .into_par_iter()
        .map(|trial| {
            let links = draw(&mut seeds.indexed("fusion/power", trial), setting);
            Comparison::new(&links, List::SnKw, PRIMARY, sizes.fewest_finds, None)
        })
        .collect();
    let share = |of: &dyn Fn(&Comparison) -> bool| {
        tests.iter().filter(|test| of(test)).count() as f64 / f64::from(trials)
    };
    Found {
        labels: Label::ALL.map(|label| share(&|test| test.label == label)),
        counts: share(&Comparison::counts),
        unmarked: share(&Comparison::is_unmarked_gain),
    }
}

/// The table of section 6 for the registered comparison: how often each label comes and
/// how often the claim holds, by the true gain and by the share of it that the control
/// has too. The marks that ask for another method and for the shuffle of links are not
/// simulated.
#[must_use]
pub fn table(sizes: &Sizes, hidden: usize, clean: f64, count: u32) -> String {
    use std::fmt::Write as _;
    let mut text = String::from(
        "| Finds per 100, better part | True ratio | Control has of the gain | Better, any label | \
         By the minimum gain | No gain worth having | Worse | Better, no mark | **The claim holds** |\n\
         |---|---|---|---|---|---|---|---|---|\n",
    );
    for per_hundred in [2.0, 4.0] {
        for ratio in [1.0, 1.2, 1.3, 1.5] {
            for control in [0.0, 0.4, 0.7] {
                if ratio == 1.0 && control > 0.0 {
                    continue;
                }
                let setting = Setting {
                    hidden,
                    places: sizes.lengths[PRIMARY],
                    rounds: sizes.rounds,
                    per_hundred,
                    weaker: 0.8,
                    ratio,
                    control,
                    clean,
                };
                let found = trials(&setting, sizes, count, &Seeds::rehearsal());
                let of = if ratio == 1.0 {
                    "–".to_owned()
                } else {
                    format!("{control}")
                };
                let _ = writeln!(
                    text,
                    "| {per_hundred} | {ratio:.1} | {of} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | \
                     **{:.2}** |",
                    found.better(),
                    found.share(Label::WorthHaving),
                    found.share(Label::NoGain),
                    found.share(Label::Worse),
                    found.unmarked,
                    found.counts,
                );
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
        let at = |ratio, control| Setting {
            hidden: 19_500,
            places: 1_000,
            rounds: 20,
            per_hundred: 8.0,
            weaker: 0.8,
            ratio,
            control,
            clean: 0.4,
        };
        let seeds = Seeds::rehearsal();
        let of = |setting: Setting, count| trials(&setting, &sizes, count, &seeds);
        // 2.5% of 1,000, and four standard errors.
        let none = of(at(1.0, 0.0), 1_000);
        assert!(none.better() <= 0.045, "{none:?}");
        assert!(none.share(Label::Worse) <= 0.045, "{none:?}");
        let least = of(at(1.2, 0.0), 1_000);
        assert!(least.share(Label::WorthHaving) <= 0.045, "{least:?}");
        assert!(least.share(Label::NoGain) <= 0.045, "{least:?}");
        let much = of(at(1.5, 0.0), 200);
        assert!(much.counts > 0.8, "{much:?}");
        assert!(of(at(0.7, 0.0), 200).share(Label::Worse) > 0.8);
        // A gain that the control has too is marked, however large.
        let words_say_nothing = of(at(1.5, 1.0), 1_000);
        assert!(words_say_nothing.better() > 0.95, "{words_say_nothing:?}");
        assert!(words_say_nothing.unmarked <= 0.045, "{words_say_nothing:?}");
    }
}
