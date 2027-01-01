//! Finds, gains, intervals and labels (`PROTOCOL-FUSION.md` sections 4 and 5), on plain
//! page numbers. Nothing here knows the corpus.

use serde::{Deserialize, Serialize};

use super::{List, FUSED, LISTS};
use crate::screen::measure::clustered;

/// Standard errors to a lower end: the one-sided 97.5% point of the normal distribution,
/// for the one registered comparison. The fused list must beat each of its two parts, so
/// nothing is shared between those.
pub const Z_ABOVE: f64 = 1.959_963_984_540_054;
/// Standard errors to an upper end: the 98.75% point. To be worse than one of the two
/// parts is enough, so the 2.5% is shared by them.
pub const Z_BELOW: f64 = 2.241_402_727_604_947;
/// Which of the two lengths decides: the longer.
pub const PRIMARY: usize = 1;
/// The minimum gain, a fifth, as a fraction: 6 finds of the fused list for 5 of a part.
pub const MINIMUM: [usize; 2] = [6, 5];
/// The same as one number.
pub const RATIO: f64 = MINIMUM[0] as f64 / MINIMUM[1] as f64;

/// Whether the estimated gain over a part is at least the minimum: the finds of the
/// fused list over all rounds, divided by those of the part, are at least [`RATIO`]. It is
/// counted in whole numbers, and a ratio of exactly the minimum is enough.
#[must_use]
pub fn is_by_the_minimum(fused: usize, part: usize) -> bool {
    MINIMUM[1] * fused >= MINIMUM[0] * part
}

/// One hidden link and which lists found it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// For each of [`FUSED`], the share of its shuffled lists that found it, for each
    /// length: the same fusion with the second part exchanged among like pairs.
    pub shuffled: [[f64; 2]; 2],
}

impl Link {
    fn finds(&self, list: List, length: usize) -> f64 {
        f64::from(u8::from(self.found[list as usize][length]))
    }

    /// The mean finds of the shuffled lists of a fused one.
    fn shuffled(&self, list: List, length: usize) -> f64 {
        let at = FUSED.iter().position(|fused| *fused == list);
        self.shuffled[at.expect("a fused list")][length]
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
    sum(links, |link| {
        link.finds(list, length) - times * link.finds(other, length)
    })
}

/// The sum of what each link contributes, with its ends as in [`gain`].
fn sum(links: &[Link], of: impl Fn(&Link) -> f64) -> Gain {
    let value: f64 = links.iter().map(&of).sum();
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

/// The finds of one list divided by those of another, with a 95% interval. No label
/// depends on it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ratio {
    /// The estimate; nothing if the other list found nothing.
    pub value: Option<f64>,
    /// The lower end. It is above 1 exactly when the lower end of the gain is above 0.
    pub lower: f64,
    /// The upper end; nothing if the other list found too few for one.
    pub upper: Option<f64>,
}

impl Ratio {
    /// To three decimals.
    #[must_use]
    pub fn rounded(self) -> Self {
        let round = |x: f64| (x * 1_000.0).round() / 1_000.0;
        Self {
            value: self.value.map(round),
            lower: round(self.lower),
            upper: self.upper.map(round),
        }
    }

    /// As printed: the estimate, then the two ends.
    #[must_use]
    pub fn text(self) -> String {
        let or = |x: Option<f64>, none: &str| x.map_or(none.to_owned(), |x| format!("{x:.2}"));
        format!(
            "{} ({:.2}, {})",
            or(self.value, "none"),
            self.lower,
            or(self.upper, "no upper end")
        )
    }
}

/// The ratio of two sums over the links, by Fieller's method: the interval holds every
/// `c` at which the sum of `a_i − c · b_i` is within [`Z_ABOVE`] standard errors of 0, with
/// the errors of [`gain`].
fn ratio(links: &[Link], a: impl Fn(&Link) -> f64, b: impl Fn(&Link) -> f64) -> Ratio {
    let at = |c: f64| {
        let gain = sum(links, |link| a(link) - c * b(link));
        (gain.lower, 2.0 * gain.value - gain.lower)
    };
    // The one end is concave in `c` and the other convex, so each falls through 0 once if
    // it starts above 0 and ends below.
    let crossing = |end: &dyn Fn(f64) -> f64| {
        let (mut low, mut high) = (0.0, 1.0);
        while end(high) > 0.0 && high < 1e6 {
            (low, high) = (high, 2.0 * high);
        }
        for _ in 0..40 {
            let middle = (low + high) / 2.0;
            if end(middle) > 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        low
    };
    let (own, other) = (sum(links, &a), sum(links, &b));
    let lower = if own.lower > 0.0 {
        crossing(&|c| at(c).0)
    } else {
        0.0
    };
    Ratio {
        value: (other.value > 0.0).then(|| own.value / other.value),
        lower,
        upper: (other.lower > 0.0).then(|| crossing(&|c| at(c).1)),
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
    /// Both lower ends are above 0, and the estimated gain over each part is at least the
    /// minimum ([`is_by_the_minimum`]).
    WorthHaving,
    /// Both lower ends are above 0, and the estimated gain over a part is less than the
    /// minimum.
    BetterByLess,
    /// Anything else. It is not evidence of no gain.
    NoGain,
}

impl Label {
    /// Every label.
    pub const ALL: [Self; 5] = [
        Self::TooFew,
        Self::Worse,
        Self::WorthHaving,
        Self::BetterByLess,
        Self::NoGain,
    ];

    /// The label for the finds of the fused list and of each part, and the gain over each.
    #[must_use]
    pub fn of(fused: usize, parts: [usize; 2], fewest: usize, gains: [Gain; 2]) -> Self {
        if parts.into_iter().fold(fused, usize::max) < fewest.max(1) {
            Self::TooFew
        } else if gains.iter().any(|gain| gain.upper < 0.0) {
            Self::Worse
        } else if !gains.iter().all(|gain| gain.lower > 0.0) {
            Self::NoGain
        } else if parts.iter().all(|&part| is_by_the_minimum(fused, part)) {
            Self::WorthHaving
        } else {
            Self::BetterByLess
        }
    }

    /// As printed.
    #[must_use]
    pub fn text(self) -> &'static str {
        match self {
            Self::TooFew => "too few found to compare",
            Self::Worse => "worse than its best part",
            Self::WorthHaving => "better by the minimum gain",
            Self::BetterByLess => "better, but by less than the minimum gain",
            Self::NoGain => "no gain shown",
        }
    }

    /// Whether it says that there is a gain. Only then does a mark take anything away.
    #[must_use]
    pub fn is_gain(self) -> bool {
        matches!(self, Self::WorthHaving | Self::BetterByLess)
    }
}

/// Why a gain does not count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    /// With the second part exchanged among like pairs, the fused list does as well.
    WordsAddNothing,
    /// On the links whose hiding took no text, the relative gain over a part is less than
    /// half of that on all links.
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
            Self::WordsAddNothing => "the words are not shown to add to it",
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
}

/// Whether the relative gain on the links that lost no text is less than half of that on
/// all links, each given as the finds of the fused list and of one part. A part that
/// found nothing leaves the fused list any gain it likes, if that found something.
fn leans_on_wording(clean: [usize; 2], all: [usize; 2]) -> bool {
    let relative = |[fused, part]: [usize; 2]| match (fused, part) {
        (0, 0) => 0.0,
        (_, 0) => f64::INFINITY,
        (fused, part) => fused as f64 / part as f64 - 1.0,
    };
    let (clean, all) = (relative(clean), relative(all));
    // Of two endless gains neither is the smaller.
    clean < all / 2.0
}

/// The fused list against the same list with its second part exchanged at random among
/// pairs of equal SN and of the same band of NL.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Control {
    /// The mean finds of the shuffled lists.
    pub finds: f64,
    /// The gain over them.
    pub gain: Gain,
}

/// A fused list against its parts and its control. One such comparison is registered
/// ([`Comparison::is_primary`]); the others are figures, and their labels are not given
/// out.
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
    /// Against the shuffled lists.
    pub control: Control,
    /// Finds on the links that lost no text: of the fused list, then of its parts.
    pub clean: [usize; 3],
    /// The label.
    pub label: Label,
    /// Its marks. With one, the claim does not hold.
    pub marks: Vec<Mark>,
}

impl Comparison {
    /// Compare a fused list with its parts and its control. `trace` is the outcome of the
    /// shuffle of links, `None` if it is not known.
    ///
    /// # Panics
    /// If `list` is not a fused one.
    #[must_use]
    pub fn new(
        links: &[Link],
        list: List,
        length: usize,
        fewest: usize,
        trace: Option<bool>,
    ) -> Self {
        let parts = list.parts().expect("a fused list");
        let against = parts.map(|part| Against {
            part,
            finds: finds(links, part, length),
            plain: gain(links, list, part, 1.0, length),
        });
        let own = finds(links, list, length);
        let found = against.each_ref().map(|a| a.finds);
        let label = Label::of(own, found, fewest, against.each_ref().map(|a| a.plain));
        let control = Control {
            finds: links.iter().map(|l| l.shuffled(list, length)).sum(),
            gain: sum(links, |l| l.finds(list, length) - l.shuffled(list, length)),
        };
        let whole: Vec<Link> = links.iter().filter(|l| l.no_text_lost).cloned().collect();
        let clean = [list, parts[0], parts[1]].map(|list| finds(&whole, list, length));
        let above = |other| gain(links, list, other, 1.0, length).lower > 0.0;
        let mut marks = Vec::new();
        if label.is_gain() {
            if control.gain.lower <= 0.0 {
                marks.push(Mark::WordsAddNothing);
            }
            let leans =
                |(a, &part): (&Against, &usize)| leans_on_wording([clean[0], part], [own, a.finds]);
            if against.iter().zip(&clean[1..]).any(leans) {
                marks.push(Mark::LeftoverWording);
            }
            let others = List::SINGLE.iter().filter(|single| !parts.contains(single));
            if !others.into_iter().all(|&other| above(other)) {
                marks.push(Mark::NotTheBest);
            }
            if trace == Some(true) {
                marks.push(Mark::CorpusTrace);
            }
        }
        Self {
            list,
            length,
            finds: own,
            parts: against,
            control,
            clean,
            label,
            marks,
        }
    }

    /// The registered comparison, then the three that are only figures.
    #[must_use]
    pub fn all(links: &[Link], fewest: usize, trace: Option<bool>) -> Vec<Self> {
        [
            (FUSED[0], PRIMARY),
            (FUSED[0], 0),
            (FUSED[1], PRIMARY),
            (FUSED[1], 0),
        ]
        .map(|(list, length)| Self::new(links, list, length, fewest, trace))
        .into()
    }

    /// Whether this is the registered comparison: SN+KW at the longer length.
    #[must_use]
    pub fn is_primary(&self) -> bool {
        (self.list, self.length) == (FUSED[0], PRIMARY)
    }

    /// Whether it says without a mark that there is a gain, of whatever size.
    #[must_use]
    pub fn is_unmarked_gain(&self) -> bool {
        self.label.is_gain() && self.marks.is_empty()
    }

    /// The finds divided by those of each part, then by those of the shuffled lists. `links`
    /// are those of the comparison.
    #[must_use]
    pub fn ratios(&self, links: &[Link]) -> [Ratio; 3] {
        let own = |link: &Link| link.finds(self.list, self.length);
        let over = |part: List| ratio(links, own, |link| link.finds(part, self.length));
        let [one, two] = self.parts.map(|of| over(of.part));
        let control = ratio(links, own, |link| link.shuffled(self.list, self.length));
        [one, two, control]
    }

    /// Whether the claim holds: better by the minimum gain, without a mark.
    #[must_use]
    pub fn counts(&self) -> bool {
        self.label == Label::WorthHaving && self.marks.is_empty()
    }

    /// Whether some links would show how few there are of a sort, if the intervals of
    /// part `at` were given out: fewer than 5 found by the one list alone, by the other
    /// alone, or by both. The variance gives those numbers away.
    #[must_use]
    pub fn gives_few_away(&self, links: &[Link], at: usize) -> bool {
        let mut seen = [0_usize; 4];
        for link in links {
            let of = |list: List| usize::from(link.found[list as usize][self.length]);
            seen[2 * of(self.list) + of(self.parts[at].part)] += 1;
        }
        seen[1..].iter().any(|&count| count < 5)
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
                shuffled: [[0.0; 2]; 2],
            };
            for list in found(i) {
                link.found[list as usize] = [true; 2];
            }
            link
        };
        (0..count).map(one).collect()
    }

    fn label(links: &[Link]) -> Label {
        Comparison::new(links, List::SnKw, 0, 50, None).label
    }

    /// Against the normal distribution, integrated: a looser end is a wrong end.
    #[test]
    fn the_ends_are_at_their_levels() {
        for (z, above) in [(Z_ABOVE, 0.025), (Z_BELOW, 0.0125)] {
            let point = crate::screen::power::threshold(above);
            assert!((z - point).abs() < 1e-7, "{z} is not {point}");
        }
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
        let apart = links(5000, found);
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
        assert_eq!(label(&with(620, 500, 400)), Label::WorthHaving);
        assert_eq!(label(&with(530, 500, 400)), Label::BetterByLess);
        assert_eq!(label(&with(500, 500, 400)), Label::NoGain);
        assert_eq!(label(&with(300, 500, 100)), Label::Worse);
        let apart = links(20_000, |i| match i {
            0..=62 => vec![List::SnKw],
            100..=159 => vec![List::Sn],
            200..=249 => vec![List::Kw],
            _ => vec![],
        });
        assert_eq!(label(&apart), Label::NoGain);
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
        for trace in [None, Some(false)] {
            assert!(of(&good, trace).counts());
        }
        assert_eq!(of(&good, Some(true)).marks, [Mark::CorpusTrace]);
        // The gain is all on links that lost text.
        let mut worded = good.clone();
        for link in &mut worded[400..1_200] {
            link.no_text_lost = false;
        }
        let worded = of(&worded, None);
        assert!(worded.label.is_gain() && !worded.counts());
        assert_eq!(worded.marks, [Mark::LeftoverWording]);
        assert_eq!(worded.clean, [200, 200, 200]);
        // The second part exchanged among like pairs does as well.
        let mut like = good.clone();
        for link in &mut like[30..1_220] {
            link.shuffled[0] = [1.0, 0.0];
        }
        let like = of(&like, None);
        assert_eq!(like.marks, [Mark::WordsAddNothing]);
        assert_eq!(
            (like.control.finds, like.control.gain.value),
            (1_190.0, 10.0)
        );
        assert!(!like.counts() && !like.is_unmarked_gain());
        // Text similarity finds as much.
        let mut other = good;
        for link in &mut other[..1_200] {
            link.found[List::Ts as usize] = [true; 2];
        }
        assert_eq!(of(&other, None).marks, [Mark::NotTheBest]);
    }

    #[test]
    fn a_gain_below_the_minimum_does_not_count() {
        let of = |fused| {
            let links = links(20_000, move |i| {
                let lists = [(List::SnKw, fused), (List::Sn, 500), (List::Kw, 400)];
                let one = |(list, limit)| (i < limit).then_some(list);
                lists.into_iter().filter_map(one).collect()
            });
            Comparison::new(&links, List::SnKw, 0, 50, None)
        };
        for (fused, counts) in [(530, false), (590, false), (900, true)] {
            let of = of(fused);
            assert!(of.is_unmarked_gain(), "{of:?}");
            assert_eq!(of.counts(), counts, "{of:?}");
        }
    }

    /// The claim asks for an estimate of 1.2 over the better part and for lower ends above
    /// 1, and for both.
    #[test]
    fn the_claim_turns_on_an_estimated_ratio_of_one_fifth_more() {
        let of = |fused: u32, sn: u32, kw: u32| {
            let links = links(20_000, move |i| {
                let lists = [(List::SnKw, fused), (List::Sn, sn), (List::Kw, kw)];
                let one = |(list, limit)| (i < limit).then_some(list);
                lists.into_iter().filter_map(one).collect()
            });
            let of = Comparison::new(&links, List::SnKw, 0, 50, None);
            let ratios = of.ratios(&links);
            (of, ratios)
        };
        for (fused, label, counts) in [
            (1_190, Label::BetterByLess, false),
            (1_199, Label::BetterByLess, false),
            (1_200, Label::WorthHaving, true),
            (1_210, Label::WorthHaving, true),
        ] {
            // Whichever part is the better one.
            for (sn, kw) in [(1_000, 800), (800, 1_000), (1_000, 1_000)] {
                let (of, ratios) = of(fused, sn, kw);
                assert_eq!((of.label, of.counts()), (label, counts), "{of:?}");
                assert!(ratios[..2].iter().all(|ratio| ratio.lower > 1.0));
            }
        }
        // An estimate of 1.25 whose lower end is below 1 is no gain.
        let apart = links(20_000, |i| match i {
            0..=74 => vec![List::SnKw],
            100..=159 => vec![List::Sn],
            _ => vec![],
        });
        let of = Comparison::new(&apart, List::SnKw, 0, 50, None);
        let [sn, ..] = of.ratios(&apart);
        assert_eq!((of.label, sn.value), (Label::NoGain, Some(1.25)));
        assert!(sn.lower < 1.0);
    }

    #[test]
    fn a_ratio_has_the_ends_at_which_the_gain_is_lost() {
        let links = links(20_000, |i| match i {
            0..=299 => vec![List::SnKw, List::Sn],
            300..=699 => vec![List::SnKw],
            700..=799 => vec![List::Sn],
            _ => vec![],
        });
        let of = Comparison::new(&links, List::SnKw, 0, 50, None);
        let [sn, kw, control] = of.ratios(&links);
        assert_eq!(sn.value, Some(1.75));
        let upper = sn.upper.expect("SN found 400");
        let at = |c| gain(&links, List::SnKw, List::Sn, c, 0);
        assert!(at(sn.lower).lower.abs() < 1e-3, "{sn:?}");
        let high = at(upper);
        assert!(
            (2.0 * high.value - high.lower).abs() < 1e-3,
            "{sn:?} {high:?}"
        );
        assert!(1.0 < sn.lower && sn.lower < 1.75 && 1.75 < upper);
        // Nothing was found by KW or by the shuffled lists.
        for none in [kw, control] {
            assert_eq!((none.value, none.upper), (None, None));
        }
    }

    #[test]
    fn a_clean_gain_of_half_the_size_is_enough() {
        // All links: 150 for 100. Half of that gain is 25 per 100.
        assert!(!leans_on_wording([50, 40], [150, 100]));
        assert!(leans_on_wording([49, 40], [150, 100]));
        assert!(leans_on_wording([0, 0], [150, 100]));
        assert!(!leans_on_wording([3, 0], [150, 100]));
        assert!(!leans_on_wording([3, 0], [150, 0]));
        assert!(leans_on_wording([0, 0], [150, 0]));
    }

    #[test]
    fn few_links_that_two_lists_share_or_do_not_share_are_noticed() {
        let of = |both: u32, fused: u32, part: u32| {
            let links = links(1_000, |i| match i {
                i if i < both => vec![List::SnKw, List::Sn],
                i if i < both + fused => vec![List::SnKw],
                i if i < both + fused + part => vec![List::Sn],
                _ => vec![],
            });
            Comparison::new(&links, List::SnKw, 1, 50, None).gives_few_away(&links, 0)
        };
        assert!(!of(5, 5, 5));
        assert!(of(4, 60, 60) && of(60, 4, 60) && of(60, 60, 4) && of(60, 60, 0));
    }

    #[test]
    fn one_comparison_is_registered() {
        let all = Comparison::all(&links(100, |_| vec![]), 50, None);
        let which: Vec<bool> = all.iter().map(Comparison::is_primary).collect();
        assert_eq!(which, [true, false, false, false]);
        assert_eq!((all[0].list, all[0].length), (List::SnKw, 1));
    }

    #[test]
    fn a_mark_is_said_of_gains_only() {
        let none = links(20_000, |i| match i {
            0..=499 => vec![List::SnKw, List::Sn, List::Ts],
            _ => vec![],
        });
        let of = Comparison::new(&none, List::SnKw, 0, 50, Some(true));
        assert_eq!((of.label, of.marks.len()), (Label::NoGain, 0));
    }
}
