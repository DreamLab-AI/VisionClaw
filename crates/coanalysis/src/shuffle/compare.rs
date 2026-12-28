//! The real graph against its shuffles (section 8.3).

use serde::Serialize;

use super::{mean_and_deviation, Error, Mixing};
use crate::stats::{AgainstShuffle, Interval, Level};

/// `Δ_s = A_SN(Γ) − mean_r A_SN(H_r)` with all that is reported beside it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Comparison {
    /// `A_SN(Γ)`.
    pub real: f64,
    /// Mean of `A_SN(H_r)` over chains.
    pub shuffled_mean: f64,
    /// Standard deviation over chains (divisor `R − 1`).
    pub shuffled_deviation: f64,
    /// Lowest and highest value over chains.
    pub shuffled_range: [f64; 2],
    /// `Δ_s`.
    pub difference: f64,
    /// Bootstrap interval of `A_SN(Γ)`, less the mean over chains.
    pub interval: Interval,
    /// `(1 + #{r : A_SN(H_r) ≥ A_SN(Γ)}) / (R + 1)`.
    pub rank: f64,
    /// Label of the interval, or `None` if the chains did not mix
    /// (section 8.2).
    pub label: Option<AgainstShuffle>,
}

impl Comparison {
    /// Compare the real AUC with one AUC per chain.
    ///
    /// `replicates` are the bootstrap replicates of the real AUC, `level` that
    /// of the interval ([`Level::PRIMARY`] for S1 to S3), `delta` the smallest
    /// useful gain and `mixing` the outcome of [`super::ShuffleRun::mixing`].
    ///
    /// # Errors
    /// If fewer than two chains are given, a value is not finite, or the
    /// replicates are too few for the level.
    pub fn try_new(
        real: f64,
        replicates: &[f64],
        shuffled: &[f64],
        level: Level,
        delta: f64,
        mixing: Mixing,
    ) -> Result<Self, Error> {
        if shuffled.len() < 2 {
            return Err(Error::TooFewChains(shuffled.len()));
        }
        if let Some(&bad) = shuffled.iter().chain([&real]).find(|x| !x.is_finite()) {
            return Err(Error::AucNotFinite(bad));
        }
        let (shuffled_mean, shuffled_deviation) = mean_and_deviation(shuffled);
        let interval = Interval::from_replicates(replicates, level)?.minus(shuffled_mean);
        let at_least = shuffled.iter().filter(|&&x| x >= real).count();
        Ok(Self {
            real,
            shuffled_mean,
            shuffled_deviation,
            shuffled_range: [
                shuffled.iter().copied().fold(f64::INFINITY, f64::min),
                shuffled.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ],
            difference: real - shuffled_mean,
            interval,
            rank: (1 + at_least) as f64 / (shuffled.len() + 1) as f64,
            label: (mixing == Mixing::Mixed).then(|| AgainstShuffle::of(interval, delta)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::DELTA;

    #[test]
    fn comparison_by_hand() {
        // 39 replicates at 95%: k = 1, so the interval is the whole range.
        let replicates: Vec<f64> = (0..39).map(|i| 0.70 + f64::from(i) / 1_000.0).collect();
        let shuffled = [0.5, 0.6, 0.7, 0.8];
        let of = |shuffled: &[f64], mixing| {
            Comparison::try_new(0.7, &replicates, shuffled, Level::SECONDARY, DELTA, mixing)
        };
        let near = |x: f64, y: f64| assert!((x - y).abs() < 1e-12, "{x} is not {y}");
        let found = of(&shuffled, Mixing::Mixed).unwrap();
        near(found.shuffled_mean, 0.65);
        near(found.shuffled_deviation, (0.05_f64 / 3.0).sqrt());
        near(found.difference, 0.05);
        near(found.interval.lower, 0.05);
        near(found.interval.upper, 0.088);
        assert_eq!(found.shuffled_range, [0.5, 0.8]);
        // 0.7 and 0.8 are at least 0.7.
        near(found.rank, 0.6);
        assert_eq!(found.label, Some(AgainstShuffle::Exceeds));

        assert_eq!(of(&shuffled, Mixing::NotMixed).unwrap().label, None);
        assert_eq!(of(&[0.5], Mixing::Mixed), Err(Error::TooFewChains(1)));
        assert!(of(&[0.5, f64::NAN], Mixing::Mixed).is_err());
    }
}
