//! The test itself (`PROTOCOL-FUSION.md` sections 2 to 6): the links to hide, the checks
//! before any score, the lists of every round, and what they found.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::measure::{Comparison, Link};
use super::rank;
use super::serve::{rounds, serve};
use super::{List, LISTS};
use crate::bundle::blind::{Blind, Round};
use crate::corpus::Snapshot;
use crate::eligible::{page_pair, Eligible, Ground, PagePair};
use crate::gaps::GapTexts;
use crate::leaks::{self, Edited, Failure};
use crate::linksonly;
use crate::matching::{Item, Matching};
use crate::run::Design;
use crate::scores::{score_items, Estimate, ItemScores};
use crate::screen::draw::known;
use crate::screen::seen::Seen;
use crate::screen::Error;
use crate::seeds::{Seeds, BOOTSTRAP};
use crate::stats::{self, Interval, Kind, Level as Confidence, Measure, Method, Plan, Sample};
use crate::text::Texts;
use crate::view::{Level, Views};

/// How large a test is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scale {
    /// The registered one.
    Registered,
    /// For quick tests on small vaults.
    Small,
}

/// The numbers of a scale.
#[derive(Debug, Clone, PartialEq)]
pub struct Sizes {
    /// Recorded links to match with unlinked pairs. All that are matched are hidden, if
    /// they find room in a round.
    pub matched: usize,
    /// Fewest links hidden in the rounds with which scoring may begin.
    pub fewest_hidden: usize,
    /// Rounds.
    pub rounds: usize,
    /// Most links hidden in one round.
    pub room: usize,
    /// The two lengths `K` at which lists are served.
    pub lengths: [usize; 2],
    /// Most pairs of one page in a served list.
    pub cap: usize,
    /// Fewest links that the fused list or a part must find, over all rounds, for a
    /// label.
    pub fewest_finds: usize,
    /// Repetitions of the checks, the shuffles and the bootstrap.
    pub design: Design,
}

impl Scale {
    /// The numbers.
    #[must_use]
    pub fn sizes(self) -> Sizes {
        match self {
            Self::Registered => Sizes {
                matched: 20_000,
                fewest_hidden: 10_000,
                rounds: 20,
                room: 1_000,
                lengths: [100, 1_000],
                cap: 5,
                fewest_finds: 50,
                design: Design::default(),
            },
            Self::Small => Sizes {
                matched: 1_000,
                fewest_hidden: 100,
                rounds: 4,
                room: 200,
                lengths: [50, 200],
                cap: 5,
                fewest_finds: 20,
                design: Design::small(),
            },
        }
    }
}

/// How many pages and pairs there were at each step.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    /// Public pages.
    pub pages: usize,
    /// Pairs with a recorded link.
    pub linked: usize,
    /// Of those, the ones that may be hidden (`PROTOCOL.md` 4.3).
    pub eligible: usize,
    /// Of those, the ones that nobody has scored or tried before.
    pub fresh: usize,
    /// Pairs on the list of those seen before of which a page is not found.
    pub seen_not_found: usize,
    /// Pairs on that list.
    pub seen: usize,
    /// Fresh links matched with an unlinked pair.
    pub matched: usize,
    /// Of those, the ones hidden in a round.
    pub hidden: usize,
    /// Of the hidden ones, those whose hiding took no text.
    pub no_text_lost: usize,
}

/// The links to hide and what is known before any score.
pub struct Drawn<'a> {
    snapshot: &'a Snapshot,
    ground: &'a Ground<'a>,
    eligible: Eligible,
    matching: Matching,
    views: Views<'a>,
    /// The round of each linked item, in the order of the items.
    placed: Vec<Option<usize>>,
    sizes: Sizes,
    /// The counts.
    pub counts: Counts,
}

/// What the lists found, over all rounds.
#[derive(Debug, Clone, PartialEq)]
pub struct Lists {
    /// The hidden links with the lists that found each, in the order of the draw.
    pub links: Vec<Link>,
    /// The smallest pool of a round.
    pub smallest_pool: usize,
    /// For each list, the fewest pairs that it served in a round.
    pub shortest: [usize; LISTS],
}

/// Everything that is scored.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// What the lists found.
    pub lists: Lists,
    /// The four registered comparisons.
    pub comparisons: Vec<Comparison>,
    /// Whether shared neighbours do as well on shuffled links (`PROTOCOL.md` 8.3, S3).
    pub trace: bool,
    /// The secondary measure.
    pub overall: Overall,
}

/// The overall ranking measure of `PROTOCOL.md` 2 and 9 on the matched pairs. It
/// decides nothing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overall {
    /// `A` of each list.
    pub a: Vec<(List, Estimate)>,
    /// Each fused list less each of its parts.
    pub gains: Vec<(List, List, Estimate)>,
}

impl<'a> Drawn<'a> {
    /// Draw the links to hide: eligible links that are not on the list of those seen
    /// before, in random order, matched as in `PROTOCOL.md` 5, then placed into rounds.
    ///
    /// # Errors
    /// [`Error::Input`] if the list of seen pairs names one page twice.
    pub fn new(
        snapshot: &'a Snapshot,
        texts: &'a Texts,
        ground: &'a Ground<'a>,
        seen: &Seen,
        seeds: &Seeds,
        sizes: Sizes,
    ) -> Result<Self, Error> {
        let corpus = &snapshot.corpus;
        let (before, gone) = known(corpus, seen.pairs())?;
        let mut eligible = ground.eligible();
        let all = eligible.pairs.len();
        eligible.pairs.retain(|pair| !before.contains(&pair.pages));
        let matching = Matching::run(
            ground,
            &eligible,
            seeds.generator("fusion/sample"),
            seeds.generator("fusion/match"),
            sizes.matched,
        );
        let linked = || matching.items.iter().filter(|item| item.linked);
        let links: Vec<PagePair> = linked().map(|item| page_pair(item.a, item.b)).collect();
        let placed = rounds(&links, sizes.rounds, sizes.room);
        let hidden = || linked().zip(&placed).filter(|(_, round)| round.is_some());
        let counts = Counts {
            pages: corpus.pages.len(),
            linked: ground.graph().edges().len(),
            eligible: all,
            fresh: eligible.pairs.len(),
            seen: seen.pairs().len(),
            seen_not_found: gone,
            matched: links.len(),
            hidden: hidden().count(),
            no_text_lost: hidden().filter(|(item, _)| item.loses_no_text()).count(),
        };
        Ok(Self {
            views: Views::new(corpus, texts, ground.graph()),
            snapshot,
            ground,
            eligible,
            matching,
            placed,
            sizes,
            counts,
        })
    }

    /// The linked items with their rounds.
    fn links(&self) -> impl Iterator<Item = (&Item, Option<usize>)> {
        let linked = self.matching.items.iter().filter(|item| item.linked);
        linked.zip(self.placed.iter().copied())
    }

    /// One line per link to hide: its page ids and its round. Its digest binds the draw.
    #[must_use]
    pub fn text(&self) -> String {
        let id = |page: usize| self.snapshot.corpus.pages[page].id.as_str();
        self.links()
            .map(|(item, round)| {
                serde_json::json!([id(item.a), id(item.b), round]).to_string() + "\n"
            })
            .collect()
    }

    /// The leak checks of `PROTOCOL.md` 7 on the matched pairs. No score is computed.
    #[must_use]
    pub fn check(&self, seeds: &Seeds) -> Vec<Failure> {
        let (corpus, texts) = (self.ground.corpus(), self.ground.texts());
        let edited = Edited {
            ground: self.ground,
            views: &self.views,
            gap_texts: &GapTexts::new(corpus, texts),
            items: &self.matching.items,
        };
        let effort = &self.sizes.design.leaks;
        eprintln!("coanalysis: leak checks");
        leaks::check(&edited, seeds, effort).failures(effort)
    }

    /// Everything that is scored: the lists, the comparisons, the shuffles and the
    /// secondary measure.
    ///
    /// # Errors
    /// As [`Drawn::lists`], or if a statistic fails.
    pub fn score(&self, seeds: &Seeds) -> Result<Scored, Error> {
        let sizes = &self.sizes;
        let lists = self.lists(seeds)?;
        eprintln!("coanalysis: shuffles");
        let (shuffled, _) = linksonly::shuffle_all(
            self.ground,
            &self.eligible,
            &self.matching,
            seeds,
            &sizes.design.shuffles,
        )
        .map_err(|_| Error::Input("the shuffles failed"))?;
        let alone = self.alone()?;
        Ok(Scored {
            comparisons: Comparison::all(&lists.links, sizes.fewest_finds, shuffled.trace),
            overall: self.overall(&alone, seeds).map_err(statistic)?,
            trace: shuffled.trace,
            lists,
        })
    }

    /// The scores of every matched pair as `PROTOCOL.md` hides it, alone.
    fn alone(&self) -> Result<Vec<ItemScores>, Error> {
        let items: Vec<&Item> = self.matching.items.iter().collect();
        score_items(&items, &self.views, Level::L3).map_err(statistic)
    }

    /// Hide the links round by round, make every list again and see what it finds.
    ///
    /// # Errors
    /// [`Error::Input`] if a hidden link is not scored as `PROTOCOL.md` hides it.
    pub fn lists(&self, seeds: &Seeds) -> Result<Lists, Error> {
        let (texts, sizes) = (self.ground.texts(), &self.sizes);
        let alone = self.alone()?;
        let mut in_round: Vec<Vec<PagePair>> = vec![Vec::new(); sizes.rounds];
        let mut links = HashMap::new();
        for (item, round) in self.links() {
            let Some(round) = round else { continue };
            let pair = page_pair(item.a, item.b);
            in_round[round].push(pair);
            let link = Link {
                pages: [pair.0 as u32, pair.1 as u32],
                round,
                no_text_lost: item.loses_no_text(),
                in_pool: false,
                found: [[false; 2]; LISTS],
            };
            links.insert(pair, (item.id, link));
        }
        let hidden: HashSet<PagePair> = links.keys().copied().collect();
        eprintln!("coanalysis: score every pair of the pool");
        let blind = Blind::new(self.snapshot, texts, self.ground, &hidden)?;
        let tie = seeds.seed("fusion/ties");
        let tie = u64::from_be_bytes(tie[..8].try_into().expect("eight of 32 bytes"));
        let (mut smallest_pool, mut shortest) = (usize::MAX, [usize::MAX; LISTS]);
        for (number, hidden) in in_round.iter().enumerate() {
            eprintln!("coanalysis: round {} of {}", number + 1, sizes.rounds);
            let round = blind.round(hidden, tie)?;
            smallest_pool = smallest_pool.min(round.pairs.len());
            for (&[p, q], scores) in round.pairs.iter().zip(&round.scores) {
                // The links of the other rounds stand, so the pool does not hold them.
                let Some((id, link)) = links.get_mut(&(p, q)) else {
                    continue;
                };
                link.in_pool = true;
                if link.round != number || *scores != alone[*id] {
                    let why = "a hidden link is not scored as if hidden alone";
                    return Err(Error::Input(why));
                }
            }
            for (list, served) in self.served(&round, hidden) {
                let at = list as usize;
                shortest[at] = shortest[at].min(served.len());
                for (place, pair) in served.iter().enumerate() {
                    if let Some((_, link)) = links.get_mut(pair) {
                        link.found[at] = sizes.lengths.map(|length| place < length);
                    }
                }
            }
        }
        let mut links: Vec<(usize, Link)> = links.into_values().collect();
        links.sort_unstable_by_key(|(id, _)| *id);
        let links: Vec<Link> = links.into_iter().map(|(_, link)| link).collect();
        Ok(Lists {
            links,
            smallest_pool,
            shortest,
        })
    }

    /// The served lists of a round.
    fn served(&self, round: &Round, hidden: &[PagePair]) -> Vec<(List, Vec<PagePair>)> {
        let sizes = &self.sizes;
        let hidden: HashSet<PagePair> = hidden.iter().copied().collect();
        // What is derivable with the hidden links in place would give them away.
        let derivations = self.ground.derivations().without(&hidden);
        let mut known: HashMap<PagePair, bool> = HashMap::new();
        let mut forbidden = |pair: PagePair| {
            let excluded = || self.ground.exclusion_by(&derivations, pair.0, pair.1);
            *known.entry(pair).or_insert_with(|| excluded().is_some())
        };
        let of = |list: List| {
            let method = list.method().expect("a single method");
            let scores = round.scores.iter().map(|s| s[method]);
            scores.collect::<Vec<_>>()
        };
        let longest = sizes.lengths[1];
        let mut cut = |list: List| {
            let mut take = |order: &mut dyn Iterator<Item = [usize; 2]>| {
                serve(order, &mut forbidden, sizes.cap, longest)
            };
            let found = |score: &stats::Score| score.value() > 0.0;
            match list {
                List::Nl | List::Sn | List::Kw | List::Ts => {
                    let one = of(list);
                    take(&mut round.ranked(one.iter().map(|s| found(s).then_some(*s))))
                }
                List::SnKw | List::SnTs => {
                    let [one, two] = list.parts().expect("a fused list").map(of);
                    take(&mut round.ranked(rank::keys(&one, &two).into_iter()))
                }
                List::SnThenKw | List::KwThenSn => {
                    let [sn, kw] = [of(List::Sn), of(List::Kw)];
                    let (one, two) = if list == List::SnThenKw {
                        (sn, kw)
                    } else {
                        (kw, sn)
                    };
                    let keys = one.iter().zip(&two);
                    take(&mut round.ranked(keys.map(|(a, b)| found(a).then_some((*a, *b)))))
                }
            }
        };
        List::ALL.map(|list| (list, cut(list))).into()
    }

    /// The secondary measure, with the fused values taken over the matched pairs, as in
    /// the exploratory analysis.
    fn overall(&self, scores: &[ItemScores], seeds: &Seeds) -> Result<Overall, stats::Error> {
        let of = |list: List| -> Result<Vec<stats::Score>, stats::Error> {
            if let Some(parts) = list.parts() {
                let [one, two] = parts.map(of_single(scores));
                let values = rank::fused(&one, &two).into_iter();
                values.map(|x| stats::Score::round(x as f64)).collect()
            } else {
                Ok(of_single(scores)(list))
            }
        };
        let lists = List::SINGLE.into_iter().chain(super::FUSED);
        let methods = lists
            .clone()
            .map(|list| {
                Ok(Method {
                    name: list.name().to_owned(),
                    scores: of(list)?,
                })
            })
            .collect::<Result<_, stats::Error>>()?;
        let items = self.matching.items.iter().map(|item| stats::Item {
            pages: item.pages().map(|page| page as u32),
            kind: if item.linked {
                Kind::Linked
            } else {
                Kind::Unlinked
            },
        });
        let sample = Sample::try_new(self.counts.pages, items.collect(), methods)?;
        let plan = Plan {
            replicates: self.sizes.design.replicates,
            measures: vec![Measure::Auc],
        };
        let bootstrap = sample.bootstrap(seeds, BOOTSTRAP, &plan)?;
        let interval = |values: &[f64]| Interval::from_replicates(values, Confidence::SECONDARY);
        let value = |list: List| sample.estimate(list.name(), Measure::Auc);
        let mut overall = Overall {
            a: Vec::new(),
            gains: Vec::new(),
        };
        for list in lists {
            let replicates = bootstrap.replicates(list.name(), Measure::Auc)?;
            let estimate = Estimate {
                value: value(list)?,
                interval: interval(replicates)?,
            };
            overall.a.push((list, estimate));
            for part in list.parts().into_iter().flatten() {
                let gains = bootstrap.gains(list.name(), part.name(), Measure::Auc)?;
                let gain = Estimate {
                    value: value(list)? - value(part)?,
                    interval: interval(&gains)?,
                };
                overall.gains.push((list, part, gain));
            }
        }
        Ok(overall)
    }
}

/// The scores of one method.
fn of_single(scores: &[ItemScores]) -> impl Fn(List) -> Vec<stats::Score> + '_ {
    |list| {
        let method = list.method().expect("a single method");
        scores.iter().map(|s| s[method]).collect()
    }
}

fn statistic(_: stats::Error) -> Error {
    Error::Input("a statistic cannot be computed")
}
