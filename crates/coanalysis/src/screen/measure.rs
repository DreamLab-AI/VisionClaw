//! Gains, their intervals and the labels (`PROTOCOL-MODEL-SCREEN.md` sections 7 and
//! 8), on plain page numbers and outcomes. Nothing here knows the corpus.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{Arm, Arms};

/// Standard errors between a gain and its end: the one-sided 98.33% point of the
/// normal distribution, 5% shared by the three methods.
pub const Z: f64 = 2.128_045_234_184_983;
/// The smallest gain worth anybody's time.
pub const MARGIN: f64 = 0.10;

/// One pair with one outcome, whatever the number of models asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Judged {
    /// Its two pages.
    pub pages: [u32; 2],
    /// The arms it stands for.
    pub arms: Arms,
    /// The outcome.
    pub yes: bool,
}

/// What one arm has over another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gain {
    #[serde(serialize_with = "three_decimals")]
    /// The gain, with one success and one failure added to each share.
    pub value: f64,
    #[serde(serialize_with = "three_decimals")]
    /// The gain less [`Z`] standard errors.
    pub lower: f64,
    #[serde(serialize_with = "three_decimals")]
    /// The gain plus as many. It decides nothing.
    pub upper: f64,
}

/// As published. What is decided, is decided on the whole figure.
fn three_decimals<S: serde::Serializer>(value: &f64, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_f64((value * 1_000.0).round() / 1_000.0)
}

/// Pairs and yeses of an arm.
#[must_use]
pub fn count(items: &[Judged], arm: Arm) -> (usize, usize) {
    let of = || items.iter().filter(|item| item.arms.has(arm));
    (of().filter(|item| item.yes).count(), of().count())
}

/// The variance of a sum of contributions of pairs, those of one page going together:
/// `Σ_p S_p² − Σ_i u_i²`, with `S_p` the sum over the pairs that hold page `p`, and
/// never below `Σ_i u_i²`, that of unrelated pairs.
pub(crate) fn clustered(contributions: &[([u32; 2], f64)]) -> f64 {
    let mut by_page: BTreeMap<u32, f64> = BTreeMap::new();
    let mut alone = 0.0;
    for &(pages, u) in contributions {
        alone += u * u;
        for page in pages {
            *by_page.entry(page).or_default() += u;
        }
    }
    let together = by_page.values().map(|sum| sum * sum).sum::<f64>() - alone;
    together.max(alone)
}

/// The gain of `arm` over `other`.
///
/// Its variance is `Σ_p S_p² − Σ_i u_i²`, where `u_i` is the contribution of pair
/// `i` to the gain and `S_p` the sum of `u_i` over the pairs that hold page `p`. It is
/// never taken below the variance for unrelated pairs. A pair in both arms contributes
/// to both.
#[must_use]
pub fn gain(items: &[Judged], arm: Arm, other: Arm) -> Gain {
    let share = |arm| {
        let (yes, all) = count(items, arm);
        ((yes + 1) as f64 / (all + 2) as f64, all.max(1) as f64)
    };
    let ((p, n), (q, m)) = (share(arm), share(other));
    let mut binomial = 0.0;
    let mut contributions = Vec::new();
    for item in items {
        let y = f64::from(u8::from(item.yes));
        let (one, two) = (item.arms.has(arm), item.arms.has(other));
        let mut u = 0.0;
        if one {
            u += (y - p) / n;
        }
        if two {
            u -= (y - q) / m;
        }
        binomial += match (one, two) {
            (true, false) => p * (1.0 - p) / (n * n),
            (false, true) => q * (1.0 - q) / (m * m),
            (true, true) => {
                let share = f64::midpoint(p, q);
                (1.0 / n - 1.0 / m).powi(2) * share * (1.0 - share)
            }
            (false, false) => continue,
        };
        contributions.push((item.pages, u));
    }
    let error = clustered(&contributions).max(binomial).sqrt();
    let value = p - q;
    Gain {
        value,
        lower: value - Z * error,
        upper: value + Z * error,
    }
}

/// What a method gets. Each is printed with the words "(models only)".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Label {
    /// Anything else. It is not evidence of no gain.
    NoDirection,
    /// Both lower ends are above 0.
    PointsUpward,
    /// Both lower ends are above [`MARGIN`], and each model alone shows a gain.
    ClearsTheMinimum,
}

impl Label {
    /// The label for the gains over NL and over random, and those that each model
    /// shows alone.
    #[must_use]
    pub fn of(both: [Gain; 2], alone: &[[Gain; 2]]) -> Self {
        let above = |limit: f64| both.iter().all(|gain| gain.lower > limit);
        let each = alone.iter().flatten().all(|gain| gain.value > 0.0);
        if above(MARGIN) && each {
            Self::ClearsTheMinimum
        } else if above(0.0) {
            Self::PointsUpward
        } else {
            Self::NoDirection
        }
    }

    /// As printed.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::NoDirection => "no direction shown (models only)",
            Self::PointsUpward => "points upward (models only)",
            Self::ClearsTheMinimum => "clears the minimum gain (models only)",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(pages: [u32; 2], arms: &[Arm], yes: bool) -> Judged {
        let arms = arms.iter().fold(Arms::default(), |a, &arm| a.with(arm));
        Judged { pages, arms, yes }
    }

    /// `n` pairs without a common page, the first `yes` of them yes.
    fn apart(arm: Arm, n: u32, yes: u32, from: u32) -> Vec<Judged> {
        (0..n)
            .map(|i| item([from + 2 * i, from + 2 * i + 1], &[arm], i < yes))
            .collect()
    }

    #[test]
    fn unrelated_pairs_have_the_plain_variance() {
        let mut items = apart(Arm::Sn, 100, 30, 0);
        items.extend(apart(Arm::Nl, 100, 5, 1_000));
        let gain = gain(&items, Arm::Sn, Arm::Nl);
        let (p, q) = (31.0 / 102.0, 6.0 / 102.0);
        assert!((gain.value - (p - q)).abs() < 1e-12);
        let error = (p * (1.0 - p) / 100.0 + q * (1.0 - q) / 100.0_f64).sqrt();
        let found = (gain.value - gain.lower) / Z;
        assert!(
            found >= error - 1e-12 && found < error * 1.01,
            "{found} {error}"
        );
    }

    #[test]
    fn pairs_on_one_page_widen_the_interval() {
        let mut items = apart(Arm::Sn, 20, 0, 0);
        items.extend(apart(Arm::Nl, 20, 2, 1_000));
        let before = gain(&items, Arm::Sn, Arm::Nl);
        // Ten pairs of one page, all yes.
        for i in 0..10 {
            items[i as usize] = item([0, 500 + i], &[Arm::Sn], true);
        }
        let hub = gain(&items, Arm::Sn, Arm::Nl);
        for i in 0..10 {
            items[i as usize] = item([600 + i, 500 + i], &[Arm::Sn], true);
        }
        let spread = gain(&items, Arm::Sn, Arm::Nl);
        assert!((hub.value - spread.value).abs() < 1e-12);
        assert!(hub.lower < spread.lower - 0.05);
        assert!(before.value < 0.0);
    }

    #[test]
    fn a_pair_in_both_arms_cancels_out() {
        let both = [Arm::Sn, Arm::Nl];
        let items: Vec<_> = (0..50)
            .map(|i| item([2 * i, 2 * i + 1], &both, i < 20))
            .collect();
        let gain = gain(&items, Arm::Sn, Arm::Nl);
        assert_eq!((gain.value, gain.lower, gain.upper), (0.0, 0.0, 0.0));
    }

    #[test]
    fn labels_need_both_gains_and_each_model() {
        let of = |lower: f64| Gain {
            value: lower + 0.1,
            lower,
            upper: lower + 0.2,
        };
        let label = |a, b, alone: &[[Gain; 2]]| Label::of([of(a), of(b)], alone);
        assert_eq!(label(0.11, 0.2, &[]), Label::ClearsTheMinimum);
        assert_eq!(label(0.10, 0.2, &[]), Label::PointsUpward);
        assert_eq!(label(0.2, 0.0, &[]), Label::NoDirection);
        let down = [of(0.2), of(-0.1)];
        assert_eq!(label(0.2, 0.2, &[down]), Label::PointsUpward);
    }

    #[test]
    fn a_gain_is_published_with_three_decimals() {
        let gain = Gain {
            value: 1.0 / 3.0,
            lower: -0.000_04,
            upper: 2.0 / 3.0,
        };
        let json = serde_json::to_value(gain).unwrap();
        assert_eq!(json["value"], 0.333);
        assert_eq!(json["lower"].as_f64().unwrap().abs(), 0.0);
        assert_eq!(json["upper"], 0.667);
    }
}
