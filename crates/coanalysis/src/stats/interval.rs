//! Interval rule (section 9) and labels (sections 2 and 8.3).

use serde::Serialize;

use super::Error;

/// Smallest useful gain, `δ` (section 2).
pub const DELTA: f64 = 0.05;

/// A two-sided level `1 − α`, with `α` held as a fraction so that the order
/// statistic is found without rounding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Level {
    numerator: u32,
    denominator: u32,
}

impl Level {
    /// 98.33%: `α = 0.05/3`, corrected for the three primary comparisons.
    pub const PRIMARY: Self = Self {
        numerator: 1,
        denominator: 60,
    };

    /// 99%: `α = 0.05/5`, corrected for the five primary comparisons of
    /// `PROTOCOL-debian.md` section 4.
    pub const FAMILY: Self = Self {
        numerator: 1,
        denominator: 100,
    };

    /// 95%: `α = 0.05`, for everything secondary.
    pub const SECONDARY: Self = Self {
        numerator: 1,
        denominator: 20,
    };

    /// The level with `α = numerator/denominator`.
    ///
    /// # Errors
    /// [`Error::InvalidLevel`] unless `0 < α < 1`.
    pub fn try_new(numerator: u32, denominator: u32) -> Result<Self, Error> {
        if numerator == 0 || numerator >= denominator {
            return Err(Error::InvalidLevel {
                numerator,
                denominator,
            });
        }
        Ok(Self {
            numerator,
            denominator,
        })
    }

    /// `k = floor((B + 1)·α/2)` for `B` replicates.
    ///
    /// # Errors
    /// [`Error::TooFewReplicates`] if that is 0.
    pub fn order(self, replicates: usize) -> Result<usize, Error> {
        let k = (replicates as u128 + 1) * u128::from(self.numerator)
            / (2 * u128::from(self.denominator));
        // α < 1, so k is below the replicate count, which is a `usize`.
        match usize::try_from(k) {
            Ok(k) if k > 0 => Ok(k),
            _ => Err(Error::TooFewReplicates(replicates)),
        }
    }
}

/// A bootstrap interval.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Interval {
    /// Lower end, `L`.
    pub lower: f64,
    /// Upper end, `U`.
    pub upper: f64,
}

impl Interval {
    /// The sorted replicates numbered `k` and `B + 1 − k`, counted from 1, with
    /// `k` from [`Level::order`] (section 9).
    ///
    /// # Errors
    /// [`Error::TooFewReplicates`] or [`Error::ReplicateNotFinite`].
    pub fn from_replicates(replicates: &[f64], level: Level) -> Result<Self, Error> {
        if let Some(&bad) = replicates.iter().find(|x| !x.is_finite()) {
            return Err(Error::ReplicateNotFinite(bad));
        }
        let k = level.order(replicates.len())?;
        let mut sorted = replicates.to_vec();
        sorted.sort_unstable_by(f64::total_cmp);
        Ok(Self {
            lower: sorted[k - 1],
            upper: sorted[sorted.len() - k],
        })
    }

    /// Both ends moved down by `amount`.
    #[must_use]
    pub fn minus(self, amount: f64) -> Self {
        Self {
            lower: self.lower - amount,
            upper: self.upper - amount,
        }
    }

    /// Upper end less lower end.
    #[must_use]
    pub fn width(self) -> f64 {
        self.upper - self.lower
    }

    /// Whether `value` lies between the ends, both included.
    #[must_use]
    pub fn contains(self, value: f64) -> bool {
        self.lower <= value && value <= self.upper
    }
}

/// Label of a method against number of links (section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Recovery {
    /// The lower ends of both intervals are above `δ`.
    Recovers,
    /// The upper end of either interval is below `δ`.
    Fails,
    /// Anything else.
    Undecided,
}

impl Recovery {
    /// The label from the interval of the gain `g_m = A_m − A_NL` and that of
    /// `A_m − 0.5`. The second stops a gain that comes only from the number of
    /// links falling below chance.
    #[must_use]
    pub fn of(gain: Interval, above_chance: Interval, delta: f64) -> Self {
        if gain.lower > delta && above_chance.lower > delta {
            Self::Recovers
        } else if gain.upper < delta || above_chance.upper < delta {
            Self::Fails
        } else {
            Self::Undecided
        }
    }
}

/// Label of shared neighbours against a shuffle (section 8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgainstShuffle {
    /// Lower end above 0: exceeds what the shuffle keeps.
    Exceeds,
    /// Lower end above 0 and upper end below `δ`: exceeds, but by less than
    /// useful.
    ExceedsByLessThanUseful,
    /// Upper end below `δ`, lower end not above 0.
    Vanishes,
    /// Neither.
    NotShown,
}

impl AgainstShuffle {
    /// The label of the interval of `Δ`.
    #[must_use]
    pub fn of(difference: Interval, delta: f64) -> Self {
        match (difference.lower > 0.0, difference.upper < delta) {
            (true, false) => Self::Exceeds,
            (true, true) => Self::ExceedsByLessThanUseful,
            (false, true) => Self::Vanishes,
            (false, false) => Self::NotShown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::REPLICATES;

    fn interval(lower: f64, upper: f64) -> Interval {
        Interval { lower, upper }
    }

    #[test]
    fn order_statistics_are_the_registered_ones() {
        assert_eq!(Level::PRIMARY.order(REPLICATES), Ok(83));
        assert_eq!(Level::SECONDARY.order(REPLICATES), Ok(250));
        assert_eq!(Level::PRIMARY.order(999), Ok(8));
        assert_eq!(Level::SECONDARY.order(999), Ok(25));
        assert_eq!(Level::SECONDARY.order(39), Ok(1));
        assert_eq!(Level::SECONDARY.order(38), Err(Error::TooFewReplicates(38)));
        assert!(Level::try_new(0, 5).is_err());
        assert!(Level::try_new(5, 5).is_err());
    }

    #[test]
    fn interval_takes_the_kth_from_each_end() {
        // 1..=9999 in a scrambled order: replicate number k has value k.
        let values: Vec<f64> = (0..9_999u32)
            .map(|i| f64::from(i * 7 % 9_999 + 1))
            .collect();
        assert_eq!(
            Interval::from_replicates(&values, Level::SECONDARY),
            Ok(interval(250.0, 9_750.0))
        );
        assert_eq!(
            Interval::from_replicates(&values, Level::PRIMARY),
            Ok(interval(83.0, 9_917.0))
        );
        assert!(Interval::from_replicates(&[f64::NAN; 50], Level::SECONDARY).is_err());
    }

    #[test]
    fn recovery_labels_are_strict() {
        let clear = interval(0.1, 0.3);
        let label = |l, u| {
            let gain = Recovery::of(interval(l, u), clear, DELTA);
            // The rule treats its two intervals alike.
            assert_eq!(gain, Recovery::of(clear, interval(l, u), DELTA));
            gain
        };
        assert_eq!(label(0.051, 0.2), Recovery::Recovers);
        assert_eq!(label(0.05, 0.2), Recovery::Undecided);
        assert_eq!(label(-0.1, 0.049), Recovery::Fails);
        assert_eq!(label(-0.1, 0.05), Recovery::Undecided);
    }

    #[test]
    fn a_gain_needs_the_method_itself_above_chance() {
        let label = |gain: (f64, f64), chance: (f64, f64)| {
            Recovery::of(
                interval(gain.0, gain.1),
                interval(chance.0, chance.1),
                DELTA,
            )
        };
        // The number of links fell below 0.5: a large gain, a method at chance.
        assert_eq!(label((0.1, 0.2), (-0.02, 0.04)), Recovery::Fails);
        assert_eq!(label((0.1, 0.2), (0.02, 0.12)), Recovery::Undecided);
        assert_eq!(label((0.1, 0.2), (0.06, 0.12)), Recovery::Recovers);
        // Either upper end below the limit fails, whatever the other says.
        assert_eq!(label((0.01, 0.04), (0.06, 0.12)), Recovery::Fails);
    }

    #[test]
    fn shuffle_labels_are_strict() {
        let label = |l, u| AgainstShuffle::of(interval(l, u), DELTA);
        assert_eq!(label(0.01, 0.2), AgainstShuffle::Exceeds);
        assert_eq!(label(0.01, 0.04), AgainstShuffle::ExceedsByLessThanUseful);
        assert_eq!(label(0.0, 0.04), AgainstShuffle::Vanishes);
        assert_eq!(label(0.0, 0.05), AgainstShuffle::NotShown);
    }
}
