//! Features of an item's gaps (section 7.2).

use sha2::{Digest, Sha256};

use super::{ItemGaps, UnitType};

/// Numeric features: `ln(1 + units removed)`, any removed, `ln(1 + tokens
/// removed)` and the difference in units removed between the ends.
pub const NUMERIC: usize = 4;
/// Place features: 10 position bins, 5 unit types, first unit and last unit.
pub const PLACE: usize = BINS + TYPES + 2;
/// Hashed nearby-word features.
pub const BUCKETS: usize = 4_096;
/// Most tokens on one side of a gap.
pub const CONTEXT: usize = 10;

const BINS: usize = 10;
const TYPES: usize = 5;

/// The features of one item, before standardisation.
#[derive(Debug, Clone, PartialEq)]
pub struct Features {
    /// In the order of [`NUMERIC`]'s description.
    pub numeric: [f64; NUMERIC],
    /// Shares of gaps by position bin (0 to 9); of removed units by type, in
    /// the order of [`UnitType`]; of gaps holding the first unit; of gaps
    /// holding the last.
    pub place: [f64; PLACE],
    /// The buckets set to 1, sorted and distinct.
    pub words: Vec<u32>,
}

/// The bucket of a nearby token: the first 8 bytes of its SHA-256, read as a
/// **big-endian** unsigned integer, modulo [`BUCKETS`].
#[must_use]
pub fn bucket(token: &str) -> u32 {
    let digest = Sha256::digest(token.as_bytes());
    let mut first = [0; 8];
    first.copy_from_slice(&digest[..8]);
    (u64::from_be_bytes(first) % BUCKETS as u64) as u32
}

/// The features of an item; `None` if a gap is empty, runs past its body, or
/// has more than [`CONTEXT`] tokens on a side.
///
/// Gaps of both pages are pooled for every share and for the words. The bin of
/// a gap is `min(9, floor(10·x))`, `x` = first unit / units of the body,
/// computed in integers. With no gap, every place feature is 0.
#[must_use]
pub fn features(item: &ItemGaps) -> Option<Features> {
    let mut removed = [0u64; 2];
    let (mut tokens, mut gaps) = (0u64, 0u64);
    let mut bins = [0u64; BINS];
    let mut types = [0u64; TYPES];
    let (mut first, mut last) = (0u64, 0u64);
    let mut words = Vec::new();
    for (end, page) in item.pages.iter().enumerate() {
        for gap in &page.gaps {
            let units = gap.unit_types.len() as u64;
            let start = u64::from(gap.first_unit);
            let body = u64::from(page.body_units);
            if units == 0
                || start + units > body
                || gap.before.len() > CONTEXT
                || gap.after.len() > CONTEXT
            {
                return None;
            }
            removed[end] += units;
            tokens += u64::from(gap.tokens);
            gaps += 1;
            // start < body, so the bin is at most 9.
            bins[(BINS as u64 * start / body) as usize] += 1;
            for &kind in &gap.unit_types {
                types[match kind {
                    UnitType::Heading => 0,
                    UnitType::Bullet => 1,
                    UnitType::TableRow => 2,
                    UnitType::Code => 3,
                    UnitType::Prose => 4,
                }] += 1;
            }
            first += u64::from(start == 0);
            last += u64::from(start + units == body);
            words.extend(gap.before.iter().chain(&gap.after).map(|t| bucket(t)));
        }
    }
    words.sort_unstable();
    words.dedup();

    let units = removed[0] + removed[1];
    let numeric = [
        (units as f64).ln_1p(),
        f64::from(u8::from(units > 0)),
        (tokens as f64).ln_1p(),
        removed[0].abs_diff(removed[1]) as f64,
    ];
    let share = |count: u64, of: u64| {
        if of == 0 {
            0.0
        } else {
            count as f64 / of as f64
        }
    };
    let mut place = [0.0; PLACE];
    for (slot, &count) in place.iter_mut().zip(&bins) {
        *slot = share(count, gaps);
    }
    for (slot, &count) in place[BINS..].iter_mut().zip(&types) {
        *slot = share(count, units);
    }
    place[BINS + TYPES] = share(first, gaps);
    place[BINS + TYPES + 1] = share(last, gaps);
    Some(Features {
        numeric,
        place,
        words,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Gap, PageGaps};
    use super::*;

    fn gap(first_unit: u32, unit_types: &[UnitType], tokens: u32, words: &[&str]) -> Gap {
        Gap {
            first_unit,
            unit_types: unit_types.to_vec(),
            tokens,
            before: words.iter().map(|&w| w.to_owned()).collect(),
            after: Vec::new(),
        }
    }

    fn near(found: &[f64], expected: &[f64]) {
        assert_eq!(found.len(), expected.len());
        for (x, y) in found.iter().zip(expected) {
            assert!((x - y).abs() < 1e-12, "{found:?} is not {expected:?}");
        }
    }

    #[test]
    fn buckets_are_big_endian_sha256() {
        // SHA-256("abc") = ba7816bf 8f01cfea ... (FIPS 180-2, appendix B.1), so
        // the integer is 0xba7816bf8f01cfea and its last twelve bits 0xfea.
        assert_eq!(bucket("abc"), 0xfea);
        // SHA-256("") = e3b0c442 98fc1c14 ...: 0xc14.
        assert_eq!(bucket(""), 0xc14);
    }

    #[test]
    fn features_by_hand() {
        use UnitType::{Bullet, Code, Heading, Prose, TableRow};
        let item = ItemGaps {
            pages: [
                PageGaps {
                    body_units: 10,
                    gaps: vec![
                        // x = 0: bin 0, holds the first unit.
                        gap(0, &[Heading, Prose], 7, &["abc", "abc"]),
                        // x = 0.7: bin 7, holds the last unit.
                        gap(7, &[Bullet, TableRow, Code], 5, &[""]),
                    ],
                },
                PageGaps {
                    body_units: 3,
                    // x = 2/3: bin 6, holds the last unit.
                    gaps: vec![gap(2, &[Prose], 2, &["abc"])],
                },
            ],
        };
        let f = features(&item).unwrap();
        // 6 units, 14 tokens, 5 against 1.
        near(&f.numeric, &[7.0f64.ln(), 1.0, 15.0f64.ln(), 4.0]);
        let third = 1.0 / 3.0;
        near(
            &f.place,
            &[
                third,
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
                third,
                third,
                0.0,
                0.0, // bins
                1.0 / 6.0,
                1.0 / 6.0,
                1.0 / 6.0,
                1.0 / 6.0,
                2.0 / 6.0, // types
                third,
                2.0 / 3.0, // first, last
            ],
        );
        assert_eq!(f.words, [0xc14, 0xfea]);
        // The order of the pages has no effect.
        let [a, b] = item.pages;
        assert_eq!(features(&ItemGaps { pages: [b, a] }).unwrap(), f);
    }

    #[test]
    fn no_gap_gives_zeros() {
        let f = features(&ItemGaps::default()).unwrap();
        assert_eq!((f.numeric, f.place), ([0.0; 4], [0.0; PLACE]));
        assert!(f.words.is_empty());
    }

    #[test]
    fn impossible_gaps_are_refused() {
        let of = |g: Gap| {
            let page = PageGaps {
                body_units: 4,
                gaps: vec![g],
            };
            features(&ItemGaps {
                pages: [page, PageGaps::default()],
            })
        };
        assert!(of(gap(3, &[UnitType::Prose], 0, &[])).is_some());
        assert!(of(gap(4, &[UnitType::Prose], 0, &[])).is_none());
        assert!(of(gap(0, &[], 0, &[])).is_none());
        assert!(of(gap(0, &[UnitType::Prose], 0, &["a"; 10])).is_some());
        assert!(of(gap(0, &[UnitType::Prose], 0, &["a"; 11])).is_none());
    }
}
