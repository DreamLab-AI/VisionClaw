//! What is published (`PROTOCOL-FUSION.md` section 7): counts and figures, never a
//! page. A count of 1 to 4 is printed as `<5`.

use std::fmt::Write as _;

use serde::Serialize;

use super::freeze::FusionFreeze;
use super::measure::{finds, Comparison, Control, Gain, Label, Mark, Ratio, RATIO};
use super::recovery::{Counts, Overall, Scored, Sizes};
use super::{List, HEADLINE};
use crate::run::{nested, Count, REGISTERED_SNAPSHOT};

/// The report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// [`HEADLINE`].
    pub headline: &'static str,
    /// Whether the corpus is made up.
    pub made_up: bool,
    /// The freeze.
    pub freeze: FusionFreeze,
    /// Its digest.
    pub freeze_digest: String,
    /// What was hidden.
    pub sample: SampleCounts,
    /// The registered comparison, then the three that are only figures.
    pub comparisons: Vec<ComparisonReport>,
    /// What every list found.
    pub lists: Vec<ListReport>,
    /// The secondary measure. It decides nothing.
    pub overall: Overall,
    /// Whether shared neighbours do as well on shuffled links; nothing if it is not known.
    pub trace: Option<bool>,
    /// Whether the claim holds, and what follows.
    pub outcome: &'static str,
}

/// The counts of the draw.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SampleCounts {
    /// Public pages.
    pub pages: Count,
    /// Pairs with a recorded link.
    pub linked: Count,
    /// Those that `PROTOCOL.md` 4.3 lets a test hide.
    pub eligible: Count,
    /// Eligible links that were added since the snapshot of the recovery test. None is
    /// hidden or scored.
    pub added: Count,
    /// Per cent of the pairs on the list of those seen before of which a page is not
    /// found. How long the list is, is not published.
    pub seen_not_found_percent: usize,
    /// Fresh links matched with an unlinked pair.
    pub matched: Count,
    /// Those hidden in a round.
    pub hidden: Count,
    /// Hidden links whose hiding took no text.
    pub no_text_lost: Count,
    /// Hidden links that were in the pool.
    pub in_pool: Count,
    /// Rounds.
    pub rounds: usize,
    /// Pairs in the smallest pool of a round.
    pub smallest_pool: Count,
}

/// One comparison as published. A figure behind which a count of 1 to 4 stands is left
/// out, and so are gains whose intervals would show that fewer than 5 links were found by
/// one list alone, or by both.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComparisonReport {
    /// The fused list.
    pub list: List,
    /// Places of a served list.
    pub places: usize,
    /// The label, for the registered comparison alone.
    pub label: Option<Label>,
    /// The label in words.
    pub text: Option<&'static str>,
    /// Its marks, for the registered comparison alone.
    pub marks: Option<Vec<Mark>>,
    /// Against each part.
    pub parts: Vec<PartReport>,
    /// Against the list with the second part exchanged among like pairs.
    pub control: Option<Control>,
    /// The finds divided by those of that control.
    pub control_ratio: Option<Ratio>,
    /// Finds of the fused list on the links whose hiding took no text.
    pub clean: Count,
}

/// A fused list against one part, as published.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartReport {
    /// The part.
    pub part: List,
    /// The gain in finds per 100 places.
    pub gain: Option<Gain>,
    /// The finds of the fused list divided by those of the part, with a 95% interval. No
    /// label depends on the interval.
    pub ratio: Option<Ratio>,
    /// Finds of the part on the links whose hiding took no text.
    pub clean: Count,
}

/// What the registered comparison means. Nothing is ever put into use by it.
#[must_use]
pub fn outcome(primary: &Comparison) -> &'static str {
    if primary.counts() {
        return "The claim holds: at this length the fused list is the simple method that others \
                have to beat in recovery. Nothing else follows.";
    }
    match primary.label {
        Label::WorthHaving => {
            "The claim does not hold, because of the marks. The fused list takes no place."
        }
        Label::BetterByLess => {
            "The claim does not hold: the gain found is smaller than the minimum. The fused list \
             takes no place."
        }
        Label::Worse => "The claim does not hold. The fused list takes no place.",
        Label::NoGain | Label::TooFew => {
            "Nothing is changed. This says nothing for or against fusion, and it is no reason for \
             another run."
        }
    }
}

/// What one list found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListReport {
    /// The list.
    pub list: List,
    /// Hidden links in its first places, over all rounds, for each length.
    pub finds: [Count; 2],
    /// The fewest pairs that it served in a round.
    pub shortest: Count,
}

fn three_decimals(gain: Gain) -> Gain {
    let round = |x: f64| (x * 1_000.0).round() / 1_000.0 + 0.0;
    Gain {
        value: round(gain.value),
        lower: round(gain.lower),
        upper: round(gain.upper),
    }
}

impl Report {
    /// The report of a scored test.
    #[must_use]
    pub fn new(
        freeze: &FusionFreeze,
        made_up: bool,
        counts: &Counts,
        scored: &Scored,
        sizes: &Sizes,
    ) -> Self {
        let links = &scored.lists.links;
        let in_pool = links.iter().filter(|l| l.in_pool).count();
        let comparison = |of: &Comparison| {
            let places = sizes.lengths[of.length];
            let all = places * sizes.rounds;
            let figures = |gain: Gain| three_decimals(gain.per_hundred(all));
            let ratios = of.ratios(links).map(Ratio::rounded);
            let has_control = of.finds >= 5 && of.control.finds >= 5.0;
            ComparisonReport {
                list: of.list,
                places,
                label: of.is_primary().then_some(of.label),
                text: of.is_primary().then_some(of.label.text()),
                marks: of.is_primary().then(|| of.marks.clone()),
                parts: of
                    .parts
                    .iter()
                    .enumerate()
                    .map(|(at, a)| {
                        let shown = !of.gives_few_away(links, at);
                        PartReport {
                            part: a.part,
                            gain: shown.then(|| figures(a.plain)),
                            ratio: shown.then_some(ratios[at]),
                            clean: Count::part(of.clean[at + 1], a.finds),
                        }
                    })
                    .collect(),
                control: has_control.then(|| Control {
                    finds: (of.control.finds * 10.0).round() / 10.0,
                    gain: figures(of.control.gain),
                }),
                control_ratio: has_control.then_some(ratios[2]),
                clean: Count::part(of.clean[0], of.finds),
            }
        };
        let list = |list: List| {
            let [long, short] = nested([1, 0].map(|length| finds(links, list, length)));
            ListReport {
                list,
                finds: [short, long],
                shortest: Count::new(scored.lists.shortest[list as usize]),
            }
        };
        let [matched, hidden] = nested([counts.matched, counts.hidden]);
        Self {
            headline: HEADLINE,
            made_up,
            freeze_digest: freeze.digest(),
            freeze: freeze.clone(),
            sample: SampleCounts {
                pages: Count::new(counts.pages),
                linked: Count::new(counts.linked),
                eligible: Count::part(counts.eligible, counts.linked),
                added: Count::part(counts.added, counts.eligible),
                seen_not_found_percent: (100 * counts.seen_not_found).div_ceil(counts.seen.max(1)),
                matched,
                hidden,
                no_text_lost: Count::part(counts.no_text_lost, counts.hidden),
                in_pool: Count::part(in_pool, counts.hidden),
                rounds: sizes.rounds,
                smallest_pool: Count::new(scored.lists.smallest_pool),
            },
            comparisons: scored.comparisons.iter().map(comparison).collect(),
            lists: List::ALL.map(list).into(),
            overall: scored.overall.clone(),
            trace: scored.trace,
            outcome: scored.comparisons.first().map_or("", outcome),
        }
    }

    /// The report as Markdown.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut text = format!(
            "# Fusion test `{}`\n\n**{HEADLINE}**\n",
            self.freeze.question
        );
        if self.made_up {
            text.push_str("\nThis is a rehearsal on made-up data.\n");
        }
        if let Some(source) = &self.freeze.source {
            let same = if self.freeze.snapshot == REGISTERED_SNAPSHOT {
                "This is the same corpus as in the recovery test, with a fresh draw of hidden \
                 links that leaves out every pair the earlier run scored."
            } else {
                "The corpus has changed since the recovery test. Only links that it had then are \
                 hidden, and no pair that the earlier run scored."
            };
            let (commit, date) = (&source.commit, &source.date);
            let _ = write!(text, "\nCorpus at commit `{commit}` of {date}. {same}\n");
        }
        let s = &self.sample;
        let _ = write!(
            text,
            "\nFreeze `{}`, snapshot `{}`.\n\n\
             {} public pages; {} linked pairs, {} of them eligible. {} of these were added since the \
             recovery test, and are neither hidden nor scored. {} links that nobody had scored or \
             tried were matched, {} hidden in {} rounds. Hiding took no text from {}. {} were in the \
             pool, which held at least {} pairs. Of the pairs seen before, {}% have a page that was \
             not found.\n\n",
            self.freeze_digest,
            self.freeze.snapshot,
            s.pages,
            s.linked,
            s.eligible,
            s.added,
            s.matched,
            s.hidden,
            s.rounds,
            s.no_text_lost,
            s.in_pool,
            s.smallest_pool,
            s.seen_not_found_percent,
        );
        if let Some(primary) = self.comparisons.first() {
            let marks = primary.marks.iter().flatten().map(|mark| mark.text());
            let marks: Vec<&str> = marks.collect();
            let _ = write!(
                text,
                "## The main comparison\n\n{} at {} places: **{}**. Marks: {}. {}\n\n\
                 Nothing is decided about lists of another length, or about {}.\n\n",
                primary.list.name(),
                primary.places,
                primary.text.unwrap_or_default(),
                if marks.is_empty() {
                    "none".to_owned()
                } else {
                    marks.join("; ")
                },
                self.outcome,
                List::SnTs.name(),
            );
        }
        let _ = write!(
            text,
            "## Gains\n\n\
             Finds per 100 places, with their ends. The first two rows belong to the main \
             comparison; the others are figures without a label. A gain is held back if it would \
             show that fewer than 5 links were found by one list alone or by both. The ratio is the \
             finds of the fused list divided by those of the part, with a 95% interval. The claim \
             asks for an estimate of at least {RATIO} over both parts. No label depends on the \
             interval of the ratio: it says how large or small the gain may be.\n\n\
             | List | Places | Against | Gain (lower, upper) | Ratio (95%) |\n\
             |---|---|---|---|---|\n",
        );
        let show = |g: &Gain| format!("{:.3} ({:.3}, {:.3})", g.value, g.lower, g.upper);
        let held = || "held back".to_owned();
        for of in &self.comparisons {
            let (list, places) = (of.list.name(), of.places);
            for part in &of.parts {
                let gain = part.gain.as_ref().map_or_else(held, show);
                let ratio = part.ratio.map_or_else(held, Ratio::text);
                let name = part.part.name();
                let _ = writeln!(text, "| {list} | {places} | {name} | {gain} | {ratio} |");
            }
        }
        text.push_str(
            "\n## Do the words of the pairs add to it?\n\n\
             The same fusion with the second part exchanged at random among pairs of equal SN and \
             of the same band of NL: the mean finds of 20 such lists, and the gain over them.\n\n\
             | List | Places | Finds, shuffled | Gain over them per 100 places | Ratio (95%) |\n\
             |---|---|---|---|---|\n",
        );
        for of in &self.comparisons {
            let (finds, gain) = match &of.control {
                Some(control) => (format!("{:.1}", control.finds), show(&control.gain)),
                None => (held(), held()),
            };
            let ratio = of.control_ratio.map_or_else(held, Ratio::text);
            let (list, places) = (of.list.name(), of.places);
            let _ = writeln!(text, "| {list} | {places} | {finds} | {gain} | {ratio} |");
        }
        text.push_str(
            "\n## Finds among the links whose hiding took no text\n\n\
             | List | Places | Fused | First part | Second part |\n|---|---|---|---|---|\n",
        );
        for of in &self.comparisons {
            let _ = write!(
                text,
                "| {} | {} | {} |",
                of.list.name(),
                of.places,
                of.clean
            );
            for part in &of.parts {
                let _ = write!(text, " {} {} |", part.part.name(), part.clean);
            }
            text.push('\n');
        }
        let lengths = [1, 0].map(|at| self.comparisons.get(at).map_or(0, |c| c.places));
        let _ = write!(
            text,
            "\n## What each list found\n\n\
             The last two are controls: a list that uses the other method only to order ties.\n\n\
             | List | In the first {} | In the first {} | Shortest list |\n|---|---|---|---|\n",
            lengths[0], lengths[1]
        );
        for of in &self.lists {
            let [short, long] = of.finds;
            let _ = writeln!(
                text,
                "| {} | {short} | {long} | {} |",
                of.list.name(),
                of.shortest
            );
        }
        let trace = match self.trace {
            Some(true) => "yes",
            Some(false) => "no",
            None => "not known, as the shuffle did not mix",
        };
        let _ = write!(
            text,
            "\nShared neighbours do as well on links shuffled within domain and tool: {trace}.\n\n\
             ## Secondary: the overall ranking\n\n\
             The chance that a hidden link stands above an unlinked pair, as in the recovery \
             test, with 95% intervals. It decides nothing.\n\n\
             | List | Value (95%) |\n|---|---|\n"
        );
        let show = |e: &crate::scores::Estimate| {
            let (lower, upper) = (e.interval.lower, e.interval.upper);
            format!("{:.4} ({lower:.4}, {upper:.4})", e.value)
        };
        for (list, estimate) in &self.overall.a {
            let _ = writeln!(text, "| {} | {} |", list.name(), show(estimate));
        }
        for (list, part, gain) in &self.overall.gains {
            let _ = writeln!(
                text,
                "| {} less {} | {} |",
                list.name(),
                part.name(),
                show(gain)
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::super::measure::Link;
    use super::super::recovery::{Lists, Scale};
    use super::super::LISTS;
    use super::*;
    use crate::screen::seen::Seen;

    /// 1,000 links: `both` found by the fused list and SN, `fused` and `sn` by one of
    /// them alone, 3 by KW.
    fn report(both: u32, fused: u32, sn: u32, trace: Option<bool>) -> Report {
        let link = |i: u32| {
            let mut found = [[false; 2]; LISTS];
            found[List::SnKw as usize] = [i < both + fused; 2];
            found[List::Sn as usize] =
                [i < both || (both + fused..both + fused + sn).contains(&i); 2];
            found[List::Kw as usize] = [i < 3; 2];
            Link {
                pages: [2 * i, 2 * i + 1],
                round: i as usize % 4,
                no_text_lost: i >= 2,
                in_pool: true,
                found,
                shuffled: [[0.0; 2]; 2],
            }
        };
        let links: Vec<Link> = (0..1_000).map(link).collect();
        let sizes = Scale::Small.sizes();
        let scored = Scored {
            comparisons: Comparison::all(&links, 50, trace),
            lists: Lists {
                links,
                smallest_pool: 1_000,
                shortest: [50; LISTS],
            },
            trace,
            overall: Overall {
                a: Vec::new(),
                gains: Vec::new(),
            },
        };
        let counts = Counts {
            pages: 2_000,
            linked: 5_000,
            eligible: 3_000,
            added: 77,
            matched: 1_000,
            hidden: 1_000,
            no_text_lost: 998,
            seen: 100,
            seen_not_found: 2,
            ..Counts::default()
        };
        let freeze = FusionFreeze::compute("none", &Seen::none(), None, None).unwrap();
        Report::new(&freeze, true, &counts, &scored, &sizes)
    }

    #[test]
    fn a_small_count_is_held_back_with_the_figures_that_give_it_away() {
        let of = report(50, 10, 5, None);
        let parts = &of.comparisons[0].parts;
        assert!(parts[0].gain.is_some() && parts[0].ratio.is_some());
        assert!(
            parts[1].gain.is_none() && parts[1].ratio.is_none(),
            "KW found 3"
        );
        assert!(of.comparisons[0].control.is_none(), "no shuffled finds");
        let text = of.markdown();
        assert!(text.contains("| KW | <5 | <5 | 50 |"), "{text}");
        assert!(text.contains("| KW | held back | held back |"), "{text}");
        // 998 of 1,000 would say that 2 lost some.
        assert!(!text.contains("998."), "{text}");
        assert!(text.contains("77 of these were added"), "{text}");
        // The variance would show that SN alone found 4, or that both found 4.
        for (both, fused, sn) in [(50, 10, 4), (50, 4, 10), (4, 60, 60)] {
            let of = report(both, fused, sn, None);
            let part = &of.comparisons[0].parts[0];
            assert!(
                part.gain.is_none() && part.ratio.is_none(),
                "{both} {fused} {sn}"
            );
        }
    }

    #[test]
    fn only_the_registered_comparison_has_a_label() {
        let of = report(100, 300, 0, Some(false));
        let labels: Vec<bool> = of.comparisons.iter().map(|c| c.label.is_some()).collect();
        assert_eq!(labels, [true, false, false, false]);
        assert!(of.comparisons[1..]
            .iter()
            .all(|c| c.text.is_none() && c.marks.is_none()));
        let text = of.markdown();
        assert!(
            text.contains("SN+KW at 200 places: **better by the minimum gain**"),
            "{text}"
        );
        assert!(text.contains("The claim holds"), "{text}");
        // 420 finds for 105.
        let ratio = report(100, 320, 5, None).markdown();
        assert!(ratio.contains("| 4.00 ("), "{ratio}");
        let less = report(100, 19, 0, None);
        assert_eq!(less.comparisons[0].label, Some(Label::BetterByLess));
        assert!(
            less.outcome.contains("smaller than the minimum"),
            "{}",
            less.outcome
        );
        assert!(text.contains("within domain and tool: no."), "{text}");
        assert!(report(100, 300, 0, None).markdown().contains("not known"));
        let marked = report(100, 300, 0, Some(true));
        assert!(
            marked.outcome.contains("because of the marks"),
            "{}",
            marked.outcome
        );
        let few = report(3, 3, 3, None);
        assert!(
            few.outcome.contains("no reason for another run"),
            "{}",
            few.outcome
        );
    }
}
