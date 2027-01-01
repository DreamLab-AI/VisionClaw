//! Counts as they may be published (`PROTOCOL.md` section 15).
//!
//! A count of 1 to 4 is printed as `<5`. That is worth nothing if the figures
//! beside it give the number away, so the figures that would are held back:
//!
//! * [`Count::part`]: a part that leaves 1 to 4 of a known whole;
//! * [`that_add_up`]: all the parts of a known sum;
//! * [`nested`]: counts of which each holds the next.
//!
//! What is held back is chosen by size alone, and the choice is not taken as
//! secret: enough is held back that a reader who knows these rules still cannot
//! tell which number from 1 to 4 a `<5` stands for.

use std::fmt;

use serde::{Serialize, Serializer};

/// Smallest count printed as it is, 0 apart.
const SMALLEST: usize = 5;

/// Whether a count is 1 to 4.
pub(crate) fn is_small(count: usize) -> bool {
    (1..SMALLEST).contains(&count)
}

/// A count of pages, pairs, items or units of the corpus. From 1 to 4 it is
/// printed as `<5`; 0 is printed, since a check that passes on zero must say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Count {
    /// Printed, or `<5`.
    Is(usize),
    /// Not printed, because it would give a smaller count away.
    HeldBack,
}

impl Default for Count {
    fn default() -> Self {
        Self::Is(0)
    }
}

impl Count {
    /// The count to publish.
    #[must_use]
    pub fn new(count: usize) -> Self {
        Self::Is(count)
    }

    /// Whether the number itself is printed.
    pub(crate) fn is_printed(self) -> bool {
        matches!(self, Self::Is(n) if !is_small(n))
    }

    /// A count out of `whole`, which readers know: held back if 1 to 4 are not
    /// in it.
    #[must_use]
    pub fn part(count: usize, whole: usize) -> Self {
        if is_small(whole - count) {
            Self::HeldBack
        } else {
            Self::Is(count)
        }
    }
}

/// Counts whose sum readers know. With those of 1 to 4 go as many of the next
/// larger ones, smallest first, as leave each of the former open: it could still
/// be any of 1, 2, 3 and 4. If all together are too few for that, every count but
/// 0 is held back, and `false` says that the sum must be too.
pub(crate) fn that_add_up(counts: &[usize]) -> (Vec<Count>, bool) {
    let few = counts.iter().filter(|&&n| is_small(n)).count();
    let mut sum: usize = counts.iter().filter(|&&n| is_small(n)).sum();
    let mut order: Vec<usize> = (0..counts.len())
        .filter(|&i| counts[i] >= SMALLEST)
        .collect();
    order.sort_by_key(|&i| counts[i]);
    let mut shown: Vec<Count> = counts.iter().map(|&n| Count::Is(n)).collect();
    if few == 0 {
        return (shown, true);
    }
    for held in 0..=order.len() {
        // One `<5` is 1, or 4, if the others can make up the rest: each other `<5`
        // from 1 to 4, each one held back from 5 to the smallest still printed.
        let most = order.get(held).map_or(usize::MAX, |&i| counts[i]);
        // Saturating: with nothing left to print `most` is the largest number there
        // is, and a plain sum overflowed (a panic in a debug build; in a release
        // build it wrapped to a small number, which held back more than was needed
        // and never less).
        let most = (4 * (few - 1)).saturating_add(if held == 0 {
            0
        } else {
            held.saturating_mul(most)
        });
        if sum >= 4 + (few - 1) + SMALLEST * held && sum - 1 <= most {
            return (shown, true);
        }
        if let Some(&next) = order.get(held) {
            shown[next] = Count::HeldBack;
            sum += counts[next];
        }
    }
    let all = counts.iter().map(|&n| {
        if n == 0 {
            Count::Is(0)
        } else {
            Count::HeldBack
        }
    });
    (all.collect(), false)
}

/// Counts of which each is a part of the one before: one that leaves 1 to 4 of the
/// last one printed is held back.
pub(crate) fn nested<const N: usize>(counts: [usize; N]) -> [Count; N] {
    let mut whole = None;
    counts.map(|count| {
        let shown = whole.map_or(Count::Is(count), |whole| Count::part(count, whole));
        if shown != Count::HeldBack && !is_small(count) {
            whole = Some(count);
        }
        shown
    })
}

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Is(n) if is_small(*n) => f.pad("<5"),
            Self::Is(n) => n.fmt(f),
            Self::HeldBack => f.pad("held back"),
        }
    }
}

impl Serialize for Count {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Is(n) if !is_small(*n) => serializer.serialize_u64(*n as u64),
            _ => serializer.collect_str(self),
        }
    }
}

/// Serialise a plain number as a [`Count`].
pub(crate) fn hide_small<S: Serializer>(count: &usize, serializer: S) -> Result<S::Ok, S::Error> {
    Count::Is(*count).serialize(serializer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_counts_are_hidden() {
        let shown = [0, 1, 4, 5, 60].map(|n| Count::new(n).to_string());
        assert_eq!(shown, ["0", "<5", "<5", "5", "60"]);
        let json = serde_json::to_string(&[Count::new(3), Count::new(7)]).unwrap();
        assert_eq!(json, "[\"<5\",7]");
        assert_eq!(
            serde_json::to_string(&Count::HeldBack).unwrap(),
            "\"held back\""
        );
    }

    /// The published form of counts, `usize::MAX` for one held back.
    fn published(counts: &[Count]) -> Vec<usize> {
        let one = |c: &Count| match c {
            Count::Is(n) if is_small(*n) => 1,
            Count::Is(n) => *n,
            Count::HeldBack => usize::MAX,
        };
        counts.iter().map(one).collect()
    }

    /// Every list of three counts with a sum up to 40 is published. Readers know it
    /// (unless told that it is held back) and the rule: they keep the lists that
    /// look the same. Those must leave every `<5` open.
    #[test]
    fn no_small_count_follows_from_a_sum() {
        use std::collections::{BTreeMap, BTreeSet};
        type Seen = (Vec<usize>, Option<usize>);
        let mut lists: BTreeMap<Seen, Vec<BTreeSet<usize>>> = BTreeMap::new();
        for n in 0..41_usize.pow(3) {
            let list = [n % 41, n / 41 % 41, n / 41 / 41];
            if list.iter().sum::<usize>() > 40 {
                continue;
            }
            let (shown, sum_too) = that_add_up(&list);
            let sum = sum_too.then(|| list.iter().sum());
            let seen = lists.entry((published(&shown), sum)).or_default();
            seen.resize(3, BTreeSet::new());
            for (values, value) in seen.iter_mut().zip(list) {
                values.insert(value);
            }
        }
        for ((shown, sum), values) in lists {
            for values in values {
                let small = values.iter().any(|&n| is_small(n));
                assert!(
                    !small || values.len() > 1,
                    "{shown:?} of {sum:?}: {values:?}"
                );
            }
        }
        // Nothing is held back without need.
        assert_eq!(that_add_up(&[0, 7, 9]).0, [0, 7, 9].map(Count::Is));
        let one = [Count::Is(3), Count::HeldBack, Count::Is(900)];
        assert_eq!(that_add_up(&[3, 60, 900]), (one.to_vec(), true));
    }

    #[test]
    fn a_part_that_leaves_a_few_is_held_back() {
        assert_eq!(Count::part(996, 1_000), Count::HeldBack);
        assert_eq!(Count::part(995, 1_000), Count::Is(995));
        assert_eq!(Count::part(1_000, 1_000), Count::Is(1_000));
        let held = Count::HeldBack;
        assert_eq!(nested([100, 98, 60]), [Count::Is(100), held, Count::Is(60)]);
        assert_eq!(nested([100, 98, 97]), [Count::Is(100), held, held]);
        assert_eq!(nested([3, 2, 0]), [3, 2, 0].map(Count::Is));
        assert_eq!(nested([20, 3, 17]), [Count::Is(20), Count::Is(3), held]);
    }
}
