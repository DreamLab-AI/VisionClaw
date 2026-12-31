//! Finds, gains, intervals and labels (`PROTOCOL-FUSION.md` sections 4 and 5), on plain
//! page numbers. Nothing here knows the corpus.

use serde::{Deserialize, Serialize};

use super::{List, FUSED, LISTS};
use crate::screen::measure::clustered;

/// Standard errors to a lower end: the one-sided 98.75% point of the normal
/// distribution, 5% shared by the four registered comparisons. The fused list must beat
/// each of its two parts, so nothing more is shared between those.
pub const Z_ABOVE: f64 = 2.241_402_727_604_947;
/// Standard errors to an upper end: the 99.375% point. To be worse than one of the two
/// parts is enough, so the 1.25% is shared by them.
pub const Z_BELOW: f64 = 2.497_705_474_412_374;
/// The smallest gain worth having: a fifth more finds in as many places.
pub const RATIO: f64 = 1.2;

/// One hidden link and which lists found it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    /// Its two pages.
    pub pages: [u32; 2],
    /// The round in which it was hidden.
    pub round: usize,
    /// Whether hiding took no text from either page.
    pub no_text_lost: bool,
    /// Whether it was in the pool of its round.
    pub in_pool: bool,
    /// For each of [`List::ALL`], whether it was in the served list, for each length.
    pub found: [[bool; 2]; LISTS],
}

impl Link {
    fn finds(&self, list: List, length: usize) -> f64 {
        f64::from(u8::from(self.found[list as usize][length]))
    }
}

/// How many of the links a list found within a length.
#[must_use]
pub fn finds(links: &[Link], list: List, length: usize) -> usize {
    let found = |link: &&Link| link.found[list as usize][length];
    links.iter().filter(found).count()
}

/// A difference of finds with its ends.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gain {
    /// The difference.
    pub value: f64,
    /// Less [`Z_ABOVE`] standard errors.
    pub lower: f64,
    /// Plus [`Z_BELOW`] standard errors.
    pub upper: f64,
}

impl Gain {
    /// The same per 100 places, when there were `places` in all.
    #[must_use]
    pub fn per_hundred(self, places: usize) -> Self {
        let share = |x: f64| 100.0 * x / places.max(1) as f64;
        Self {
            value: share(self.value),
            lower: share(self.lower),
            upper: share(self.upper),
        }
    }
}

/// The finds of `list` less `times` those of `other`, over all rounds.
///
/// Link `i` contributes `a_i − times · b_i`, less the mean of that over all links. The
/// variance of the sum is the largest of three: that of unrelated links, that with the
/// links of one page together, as in the screen, and that between the rounds, in which
/// links compete for the same places.
#[must_use]
pub fn gain(links: &[Link], list: List, other: List, times: f64, length: usize) -> Gain {
    let of = |link: &Link| link.finds(list, length) - times * link.finds(other, length);
    let value: f64 = links.iter().map(of).sum();
    let mean = value / links.len().max(1) as f64;
    let centred: Vec<([u32; 2], f64)> = links.iter().map(|l| (l.pages, of(l) - mean)).collect();
    let rounds = links.iter().map(|l| l.round + 1).max().unwrap_or(0);
    let mut sums = vec![0.0; rounds];
    for (link, (_, u)) in links.iter().zip(&centred) {
        sums[link.round] += u;
    }
    let between = if rounds > 1 {
        let sum: f64 = sums.iter().map(|s| s * s).sum();
        sum * rounds as f64 / (rounds - 1) as f64
    } else {
        0.0
    };
    let error = clustered(&centred).max(between).sqrt();
    Gain {
        value,
        lower: value - Z_ABOVE * error,
        upper: value + Z_BELOW * error,
    }
}

/// What a fused list gets at one length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Label {
    /// Neither the fused list nor a part found enough links for anything to be said.
    TooFew,
    /// The upper end of the difference to one of the parts is below 0.
    Worse,
    /// Both lower ends are above 0 after [`RATIO`] times the finds of the part.
    WorthHaving,
    /// Both lower ends are above 0.
    BetterOnly,
    /// The upper end after [`RATIO`] times the finds of one part is below 0: whatever
    /// gain there is, is smaller than the least worth having.
    NoGain,
    /// Anything else. It is not evidence of no gain.
    Undecided,
}

impl Label {
    /// Every label.
    pub const ALL: [Self; 6] = [
        Self::TooFew,
        Self::Worse,
        Self::WorthHaving,
        Self::BetterOnly,
        Self::NoGain,
        Self::Undecided,
    ];

    /// The label for the most finds of the three lists and, for each part, the plain gain
    /// and the gain after [`RATIO`] times its finds.
    #[must_use]
    pub fn of(most: usize, fewest: usize, plain: [Gain; 2], beyond: [Gain; 2]) -> Self {
        let above = |gains: [Gain; 2]| gains.iter().all(|gain| gain.lower > 0.0);
        let below = |gains: [Gain; 2]| gains.iter().any(|gain| gain.upper < 0.0);
        if most < fewest.max(1) {
            Self::TooFew
        } else if below(plain) {
            Self::Worse
        } else if above(beyond) {
            Self::WorthHaving
        } else if above(plain) {
            Self::BetterOnly
        } else if below(beyond) {
            Self::NoGain
        } else {
            Self::Undecided
        }
    }

    /// As printed.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::TooFew => "too few found to compare",
            Self::Worse => "worse than its best part at the served list",
            Self::WorthHaving => "better by the minimum gain at the served list",
            Self::BetterOnly => {
                "better at the served list, but not shown to be by the minimum gain"
            }
            Self::NoGain => "no gain worth having at the served list",
            Self::Undecided => "undecided",
        }
    }

    /// Whether it claims a gain. Only then does a mark take anything away.
    #[must_use]
    pub fn is_gain(self) -> bool {
        matches!(self, Self::WorthHaving | Self::BetterOnly)
    }
}

/// Why a gain does not count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    /// On the links whose hiding took no text, it is not above both parts.
    LeftoverWording,
    /// It is not above every other simple method.
    NotTheBest,
    /// Shared neighbours do as well on links shuffled within domain and tool.
    CorpusTrace,
}

impl Mark {
    /// As printed.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::LeftoverWording => "may rest on leftover wording",
            Self::NotTheBest => "not the best simple method",
            Self::CorpusTrace => "may be a trace of how the corpus was made",
        }
    }
}

/// A fused list against one of its parts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Against {
    /// The part.
    pub part: List,
    /// What it found.
    pub finds: usize,
    /// The gain in finds.
    pub plain: Gain,
    /// The gain after [`RATIO`] times the finds of the part.
    pub beyond: Gain,
}

/// One registered comparison.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    /// The fused list.
    pub list: List,
    /// Which of the two lengths.
    pub length: usize,
    /// What it found.
    pub finds: usize,
    /// Against its two parts.
    pub parts: [Against; 2],
    /// The label.
    pub label: Label,
    /// Its marks. A gain with a mark does not count.
    pub marks: Vec<Mark>,
}

impl Comparison {
    /// Compare a fused list with its parts. `trace` is the outcome of the shuffle.
    ///
    /// # Panics
    /// If `list` is not a fused one.
    #[must_use]
    pub fn new(links: &[Link], list: List, length: usize, fewest: usize, trace: bool) -> Self {
        let parts = list.parts().expect("a fused list");
        let against = parts.map(|part| Against {
            part,
            finds: finds(links, part, length),
            plain: gain(links, list, part, 1.0, length),
            beyond: gain(links, list, part, RATIO, length),
        });
        let of = |f: fn(&Against) -> Gain| against.each_ref().map(f);
        let own = finds(links, list, length);
        let label = Label::of(
            against.iter().fold(own, |most, a| most.max(a.finds)),
            fewest,
            of(|a| a.plain),
            of(|a| a.beyond),
        );
        let above = |links: &[Link], other| gain(links, list, other, 1.0, length).lower > 0.0;
        let mut marks = Vec::new();
        if label.is_gain() {
            let whole: Vec<Link> = links.iter().filter(|l| l.no_text_lost).cloned().collect();
            if !parts.iter().all(|&part| above(&whole, part)) {
                marks.push(Mark::LeftoverWording);
            }
            let others = List::SINGLE.iter().filter(|single| !parts.contains(single));
            if !others.into_iter().all(|&other| above(links, other)) {
                marks.push(Mark::NotTheBest);
            }
            if trace {
                marks.push(Mark::CorpusTrace);
            }
        }
        Self {
            list,
            length,
            finds: own,
            parts: against,
            label,
            marks,
        }
    }

    /// The four registered comparisons, the primary one first.
    #[must_use]
    pub fn all(links: &[Link], fewest: usize, trace: bool) -> Vec<Self> {
        FUSED
            .into_iter()
            .flat_map(|list| [0, 1].map(|length| Self::new(links, list, length, fewest, trace)))
            .collect()
    }

    /// Whether it shows a gain that counts.
    #[must_use]
    pub fn counts(&self) -> bool {
        self.label.is_gain() && self.marks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Links without a common page, spread over 10 rounds. `found` gives the lists that
    /// find link `i` at both lengths.
    fn links(count: u32, found: impl Fn(u32) -> Vec<List>) -> Vec<Link> {
        let one = |i: u32| {
            let mut link = Link {
                pages: [2 * i, 2 * i + 1],
                round: i as usize % 10,
                no_text_lost: (i / 10).is_multiple_of(2),
                in_pool: true,
                found: [[false; 2]; LISTS],
            };
            for list in found(i) {
                link.found[list as usize] = [true; 2];
            }
            link
        };
        (0..count).map(one).collect()
    }

    fn label(links: &[Link]) -> Label {
        Comparison::new(links, List::SnKw, 0, 50, false).label
    }

    #[test]
    fn unrelated_links_have_the_plain_variance() {
        // Found by the one in the first 300, by the other in 200 of those.
        let links = links(10_000, |i| match i {
            0..=199 => vec![List::SnKw, List::Sn],
            200..=299 => vec![List::SnKw],
            _ => vec![],
        });
        let gain = gain(&links, List::SnKw, List::Sn, 1.0, 0);
        assert!((gain.value - 100.0).abs() < 1e-9);
        let error: f64 = (100.0 - 100.0 * 100.0 / 10_000.0_f64).sqrt();
        assert!((gain.value - gain.lower - Z_ABOVE * error).abs() < 1e-6);
        assert!((gain.upper - gain.value - Z_BELOW * error).abs() < 1e-6);
    }

    #[test]
    fn links_of_one_page_or_one_round_widen_the_interval() {
        let found = |i: u32| if i < 40 { vec![List::SnKw] } else { vec![] };
        let apart = links(5_000, found);
        let width = |links: &[Link]| {
            let gain = gain(links, List::SnKw, List::Sn, 1.0, 0);
            gain.upper - gain.lower
        };
        let mut hub = apart.clone();
        for link in &mut hub[..40] {
            link.pages[0] = 0;
        }
        assert!(width(&hub) > 2.0 * width(&apart));
        let mut round = apart.clone();
        for link in &mut round[..40] {
            link.round = 0;
        }
        assert!(width(&round) > 2.0 * width(&apart));
    }

    #[test]
    fn each_outcome_has_its_label() {
        let with = |fused: u32, sn: u32, kw: u32| {
            links(20_000, move |i| {
                let one = |list, limit| (i < limit).then_some(list);
                let all = [(List::SnKw, fused), (List::Sn, sn), (List::Kw, kw)];
                all.into_iter().filter_map(|(l, n)| one(l, n)).collect()
            })
        };
        assert_eq!(label(&with(900, 500, 400)), Label::WorthHaving);
        assert_eq!(label(&with(600, 500, 400)), Label::BetterOnly);
        assert_eq!(label(&with(500, 500, 400)), Label::NoGain);
        assert_eq!(label(&with(300, 500, 100)), Label::Worse);
        let apart = links(20_000, |i| match i {
            0..=62 => vec![List::SnKw],
            100..=159 => vec![List::Sn],
            200..=249 => vec![List::Kw],
            _ => vec![],
        });
        assert_eq!(label(&apart), Label::Undecided);
        assert_eq!(label(&with(49, 40, 20)), Label::TooFew);
        assert_eq!(label(&with(90, 5, 0)), Label::WorthHaving);
        assert_eq!(label(&[]), Label::TooFew);
        // Better than the one part is not enough, whichever it is.
        assert_eq!(label(&with(500, 100, 500)), Label::NoGain);
        assert_eq!(label(&with(300, 100, 500)), Label::Worse);
    }

    #[test]
    fn a_gain_can_lose_its_worth_by_a_mark() {
        let base = |i: u32| match i {
            0..=399 => vec![List::SnKw, List::Sn, List::Kw],
            400..=1_199 => vec![List::SnKw],
            _ => vec![],
        };
        let good = links(20_000, base);
        let of = |links: &[Link], trace| Comparison::new(links, List::SnKw, 0, 50, trace);
        assert!(of(&good, false).counts());
        assert_eq!(of(&good, true).marks, [Mark::CorpusTrace]);
        // The gain is all on links that lost text.
        let mut worded = good.clone();
        for link in &mut worded[400..1_200] {
            link.no_text_lost = false;
        }
        let worded = of(&worded, false);
        assert!(worded.label.is_gain() && !worded.counts());
        assert_eq!(worded.marks, [Mark::LeftoverWording]);
        // Text similarity finds as much.
        let mut other = good;
        for link in &mut other[..1_200] {
            link.found[List::Ts as usize] = [true; 2];
        }
        assert_eq!(of(&other, false).marks, [Mark::NotTheBest]);
    }

    #[test]
    fn a_mark_is_said_of_gains_only() {
        let none = links(20_000, |i| match i {
            0..=499 => vec![List::SnKw, List::Sn, List::Ts],
            _ => vec![],
        });
        let of = Comparison::new(&none, List::SnKw, 0, 50, true);
        assert_eq!((of.label, of.marks.len()), (Label::NoGain, 0));
    }
}
