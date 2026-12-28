//! The unlinked pair for each linked pair (`PROTOCOL.md` sections 4.4 and 5).
//!
//! [`Matching::run`] shuffles the eligible pairs, takes them in order and builds
//! an unlinked pair for each. It runs on one thread and makes its draws in a
//! fixed order, so the two generators decide the result.
//!
//! # Draws
//!
//! The protocol fixes the generators and `gen_range` on 32-bit values, but not
//! the order of the draws. It is:
//!
//! 1. *sample*: Fisher–Yates from the last place down, place `i` changing with a
//!    draw from `0..=i`;
//! 2. *match*, one stream for all pairs: the half for `u`, the half for `v`; the
//!    partner `w` (if there is one to draw), then `x`; the filler blocks of `u`,
//!    then those of `v`. Fillers come from a partial Fisher–Yates over the
//!    candidate naming units in body order. A draw rejected at one point makes
//!    none of the later ones.

use std::collections::{BTreeMap, HashMap, HashSet};

use rand::Rng;
use rand_chacha::ChaCha20Rng;
use rayon::prelude::*;

use crate::corpus::{PageIx, RelationIx};
use crate::eligible::{
    page_pair, Eligible, EligiblePair, Exclusion, Ground, Key, LinkGraph, PagePair, Rule,
};

/// Linked pairs to match, `n` (section 4.4).
pub const SAMPLE_SIZE: usize = 10_000;

/// Fewest matched pairs with which the run may go on (section 4.4).
pub const SMALLEST_SAMPLE: usize = 5_000;

/// Draws tried before a linked pair is left unmatched (section 5, step 5).
pub const MOST_DRAWS: u32 = 1_000;

/// What hiding takes from one end of an item at level L3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    /// The page whose links to this end are hidden: the other end of a linked
    /// pair, the partner (`w` or `x`) in an unlinked one.
    pub hidden: PageIx,
    /// The frontmatter keys that pointed to `hidden`, sorted.
    pub keys: Vec<Key>,
    /// The naming unit of each removal block, sorted.
    pub blocks: Vec<usize>,
    /// The distinct units removed, sorted.
    pub units: Vec<usize>,
    /// The neighbours taken out of `Γ`.
    pub neighbours: Vec<PageIx>,
}

/// One pair to score.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Position in [`Matching::items`].
    pub id: usize,
    /// Whether the pair is linked in the unedited `Γ`.
    pub linked: bool,
    /// The first end: `a` of a linked pair, `u` of an unlinked one.
    pub a: PageIx,
    /// The second end: `b` of a linked pair, `v` of an unlinked one.
    pub b: PageIx,
    /// The id of the item it is matched with. Its ends correspond in order.
    pub partner_item: usize,
    /// The draw, from 1, at which the unlinked pair was found. Both items of a
    /// match carry it.
    pub draw: u32,
    /// Derivable under the wide rule of section 4.3, with this item's hidden
    /// pairs absent.
    pub wide: bool,
    /// What is removed from `a` and from `b` at level L3.
    pub removals: [Removal; 2],
}

impl Item {
    /// The two ends, in order.
    #[must_use]
    pub fn pages(&self) -> [PageIx; 2] {
        [self.a, self.b]
    }

    /// Whether neither end loses text: the pairs of the first mark of section 2.
    #[must_use]
    pub fn loses_no_text(&self) -> bool {
        self.removals.iter().all(|r| r.blocks.is_empty())
    }
}

/// Why one draw was rejected, in the order in which it is tested.
///
/// Four of the registered tests can never reject, given the others; they are made
/// and counted all the same. `u` and `v` come from eligible pairs, so exclusions 1
/// and 2 hold already. `x` is a neighbour of `v` and `w` is not, so `w ≠ x`. `w` is
/// a partner with `u`'s signature, so `u` has blocks enough. And `u` already lost
/// that number of units, no more than half its body, in its own eligible pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rejection {
    /// Step 1: `u = v`.
    SamePage,
    /// Step 1: `{u, v} = {a, b}`.
    SamePair,
    /// Step 1: `u` and `v` are not unlinked.
    NotUnlinked,
    /// Step 1: an earlier item has this unlinked pair.
    AlreadyUsed,
    /// Step 1: exclusion 1, 2 or 3 of section 4.3.
    Excluded(Exclusion),
    /// Step 2: no partner is left for `u` or for `v`.
    NoPartner,
    /// Step 2: `w = x`.
    SamePartner,
    /// Step 3: `{u, v}` is derivable.
    Derivable,
    /// Step 4: more blocks for the other page than the signature has.
    TooManyBlocks,
    /// Step 4: too few blocks, those for the partner included.
    TooFewBlocks,
    /// Step 4: another number of units removed than the signature has.
    UnitsDiffer,
    /// Step 4: exclusion 4 of section 4.3, by what was removed.
    OverHalf,
}

/// What a half must share with another (section 5).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Signature {
    keys: Vec<Key>,
    blocks: usize,
    units: usize,
    domain: Option<String>,
    tool: Option<String>,
    degree_band: u32,
}

fn degree_band(graph: &LinkGraph, page: PageIx) -> u32 {
    graph.degree(page).checked_ilog2().unwrap_or(0)
}

/// Removal of the blocks `blocks` from `page`, whose links to `hidden` go.
fn removal(ground: &Ground<'_>, page: PageIx, hidden: PageIx, blocks: Vec<usize>) -> Removal {
    let units = ground.texts().page(page).removed_by(&blocks);
    let neighbours = if ground.graph().linked(page, hidden) {
        vec![hidden]
    } else {
        Vec::new()
    };
    Removal {
        hidden,
        keys: ground.keys(page, hidden),
        blocks,
        units,
        neighbours,
    }
}

fn hide_link(ground: &Ground<'_>, page: PageIx, other: PageIx) -> Removal {
    let blocks = ground.texts().page(page).blocks(other);
    removal(ground, page, other, blocks)
}

fn signature(ground: &Ground<'_>, page: PageIx, partner: PageIx) -> Signature {
    let removed = hide_link(ground, page, partner);
    let record = &ground.corpus().pages[page];
    Signature {
        keys: removed.keys,
        blocks: removed.blocks.len(),
        units: removed.units.len(),
        domain: record.domain.clone(),
        tool: record.tool.as_ref().map(|t| t.via.clone()),
        degree_band: degree_band(ground.graph(), page),
    }
}

/// The halves `(page, partner)` of the eligible pairs by signature.
struct Pools {
    signatures: HashMap<(PageIx, PageIx), usize>,
    pools: Vec<(Signature, Vec<(PageIx, PageIx)>)>,
}

impl Pools {
    fn new(ground: &Ground<'_>, pairs: &[EligiblePair]) -> Self {
        let mut halves: Vec<(PageIx, PageIx)> = pairs
            .iter()
            .flat_map(|p| [p.pages, (p.pages.1, p.pages.0)])
            .collect();
        halves.sort_unstable();
        let found: Vec<Signature> = halves
            .par_iter()
            .map(|&(p, q)| signature(ground, p, q))
            .collect();
        let mut index: HashMap<Signature, usize> = HashMap::new();
        let mut pools: Vec<(Signature, Vec<(PageIx, PageIx)>)> = Vec::new();
        let mut signatures = HashMap::with_capacity(halves.len());
        for (half, signature) in halves.into_iter().zip(found) {
            let at = *index.entry(signature.clone()).or_insert_with(|| {
                pools.push((signature, Vec::new()));
                pools.len() - 1
            });
            // Halves come sorted, so each pool is sorted by (page, partner).
            pools[at].1.push(half);
            signatures.insert(half, at);
        }
        Self { signatures, pools }
    }

    fn of(&self, half: (PageIx, PageIx)) -> &(Signature, Vec<(PageIx, PageIx)>) {
        &self.pools[self.signatures[&half]]
    }
}

/// The halves of `page` in a pool sorted by (page, partner).
fn halves_of(pool: &[(PageIx, PageIx)], page: PageIx) -> &[(PageIx, PageIx)] {
    let start = pool.partition_point(|h| h.0 < page);
    let end = pool.partition_point(|h| h.0 <= page);
    &pool[start..end]
}

/// A uniform draw from `0..below` on a 32-bit value (section 12).
fn below(rng: &mut ChaCha20Rng, below: usize) -> usize {
    let bound = u32::try_from(below).expect("fewer than 2^32 candidates");
    rng.gen_range(0..bound) as usize
}

/// Shuffle in place: Fisher–Yates from the last place down.
fn shuffle<T>(values: &mut [T], rng: &mut ChaCha20Rng) {
    for i in (1..values.len()).rev() {
        values.swap(i, below(rng, i + 1));
    }
}

/// `count` of `values`, uniformly, by a partial Fisher–Yates.
fn choose(mut values: Vec<usize>, count: usize, rng: &mut ChaCha20Rng) -> Vec<usize> {
    for i in 0..count {
        let j = i + below(rng, values.len() - i);
        values.swap(i, j);
    }
    values.truncate(count);
    values
}

/// Step 4 for one end: the blocks for `other`, then fillers for `partner`.
fn edit_end(
    ground: &Ground<'_>,
    (page, partner): (PageIx, PageIx),
    other: PageIx,
    wanted: &Signature,
    rng: &mut ChaCha20Rng,
) -> Result<Removal, Rejection> {
    let text = ground.texts().page(page);
    let mut blocks = text.blocks(other);
    let missing = wanted
        .blocks
        .checked_sub(blocks.len())
        .ok_or(Rejection::TooManyBlocks)?;
    let mut fillers = text.blocks(partner);
    fillers.retain(|unit| blocks.binary_search(unit).is_err());
    if fillers.len() < missing {
        return Err(Rejection::TooFewBlocks);
    }
    blocks.extend(choose(fillers, missing, rng));
    blocks.sort_unstable();
    let removed = removal(ground, page, partner, blocks);
    if removed.units.len() != wanted.units {
        Err(Rejection::UnitsDiffer)
    } else if text.loses_over_half(removed.units.len()) {
        Err(Rejection::OverHalf)
    } else {
        Ok(removed)
    }
}

/// An unlinked pair and what is removed from it.
struct Unlinked {
    pages: [PageIx; 2],
    wide: bool,
    removals: [Removal; 2],
}

/// One draw: steps 1 to 4 of section 5.
fn draw(
    ground: &Ground<'_>,
    pools: &Pools,
    (a, b): PagePair,
    used: &HashSet<PagePair>,
    rng: &mut ChaCha20Rng,
) -> Result<Unlinked, Rejection> {
    let graph = ground.graph();
    // Step 1: pages.
    let (wanted_u, pool_u) = pools.of((a, b));
    let (wanted_v, pool_v) = pools.of((b, a));
    let u = pool_u[below(rng, pool_u.len())].0;
    let v = pool_v[below(rng, pool_v.len())].0;
    if u == v {
        return Err(Rejection::SamePage);
    }
    if page_pair(u, v) == page_pair(a, b) {
        return Err(Rejection::SamePair);
    }
    if !ground.unlinked(u, v) {
        return Err(Rejection::NotUnlinked);
    }
    if used.contains(&page_pair(u, v)) {
        return Err(Rejection::AlreadyUsed);
    }
    if let Some(reason) = ground.excluded_by_name(u, v) {
        return Err(Rejection::Excluded(reason));
    }
    // Step 2: partners.
    let mut partner = |pool: &[(PageIx, PageIx)], page: PageIx, other: PageIx| {
        let left: Vec<PageIx> = halves_of(pool, page)
            .iter()
            .map(|h| h.1)
            .filter(|&q| q != other && !graph.linked(q, other))
            .collect();
        if left.is_empty() {
            Err(Rejection::NoPartner)
        } else {
            Ok(left[below(rng, left.len())])
        }
    };
    let w = partner(pool_u, u, v)?;
    let x = partner(pool_v, v, u)?;
    if w == x {
        return Err(Rejection::SamePartner);
    }
    // Step 3: derivability.
    let absent = [(u, w), (v, x)];
    let derivations = ground.derivations();
    if derivations.derivable(u, v, &absent, Rule::Registered) {
        return Err(Rejection::Derivable);
    }
    // Step 4: text.
    let from_u = edit_end(ground, (u, w), v, wanted_u, rng)?;
    let from_v = edit_end(ground, (v, x), u, wanted_v, rng)?;
    Ok(Unlinked {
        pages: [u, v],
        wide: derivations.derivable(u, v, &absent, Rule::Wide),
        removals: [from_u, from_v],
    })
}

/// A linked pair for which no unlinked pair was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmatched {
    /// The pair, lower page first.
    pub pages: PagePair,
    /// Its 1,000 rejected draws by reason.
    pub rejections: BTreeMap<Rejection, u32>,
}

/// Unmatched pairs counted as step 5 asks. A pair counts once under each of its
/// relations; domain, blocks and degree band are counted for each end, so they
/// sum to twice the number of pairs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnmatchedCounts {
    /// Pairs by relation, inverses merged.
    pub by_relation: BTreeMap<RelationIx, usize>,
    /// Ends by domain.
    pub by_domain: BTreeMap<Option<String>, usize>,
    /// Ends by number of removal blocks.
    pub by_blocks: BTreeMap<usize, usize>,
    /// Ends by `floor(log2 degree)`.
    pub by_degree_band: BTreeMap<u32, usize>,
}

/// The sample: linked pairs with their unlinked pairs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Matching {
    /// The items: each linked pair followed by its unlinked pair.
    pub items: Vec<Item>,
    /// The linked pairs left out, in sample order.
    pub unmatched: Vec<Unmatched>,
    /// Every rejected draw by reason, those of matched pairs included.
    pub rejections: BTreeMap<Rejection, u64>,
    /// Eligible pairs never reached: the reserve of section 4.4.
    pub reserved: Vec<PagePair>,
}

impl Matching {
    /// Match linked pairs in sample order until `target` are matched or the list
    /// ends.
    ///
    /// The run passes the generators of [`crate::seeds::SAMPLE`] and
    /// [`crate::seeds::MATCH`] and [`SAMPLE_SIZE`]; tests pass purposes that
    /// begin with `test/` (section 12).
    #[must_use]
    pub fn run(
        ground: &Ground<'_>,
        eligible: &Eligible,
        mut sample: ChaCha20Rng,
        mut matcher: ChaCha20Rng,
        target: usize,
    ) -> Self {
        let pools = Pools::new(ground, &eligible.pairs);
        let mut order: Vec<&EligiblePair> = eligible.pairs.iter().collect();
        shuffle(&mut order, &mut sample);
        let mut out = Self::default();
        let mut used = HashSet::new();
        let mut order = order.into_iter();
        while out.pairs() < target {
            let Some(linked) = order.next() else { break };
            out.match_one(ground, &pools, linked, &mut used, &mut matcher);
        }
        out.reserved = order.map(|p| p.pages).collect();
        out.reserved.sort_unstable();
        out
    }

    fn match_one(
        &mut self,
        ground: &Ground<'_>,
        pools: &Pools,
        linked: &EligiblePair,
        used: &mut HashSet<PagePair>,
        rng: &mut ChaCha20Rng,
    ) {
        let (a, b) = linked.pages;
        let mut rejections: BTreeMap<Rejection, u32> = BTreeMap::new();
        for number in 1..=MOST_DRAWS {
            match draw(ground, pools, (a, b), used, rng) {
                Ok(unlinked) => {
                    let [u, v] = unlinked.pages;
                    used.insert(page_pair(u, v));
                    let id = self.items.len();
                    self.items.push(Item {
                        id,
                        linked: true,
                        a,
                        b,
                        partner_item: id + 1,
                        draw: number,
                        wide: linked.wide,
                        removals: [hide_link(ground, a, b), hide_link(ground, b, a)],
                    });
                    self.items.push(Item {
                        id: id + 1,
                        linked: false,
                        a: u,
                        b: v,
                        partner_item: id,
                        draw: number,
                        wide: unlinked.wide,
                        removals: unlinked.removals,
                    });
                    return;
                }
                Err(reason) => {
                    *rejections.entry(reason).or_insert(0) += 1;
                    *self.rejections.entry(reason).or_insert(0) += 1;
                }
            }
        }
        self.unmatched.push(Unmatched {
            pages: linked.pages,
            rejections,
        });
    }

    /// Number of linked pairs matched.
    #[must_use]
    pub fn pairs(&self) -> usize {
        self.items.len() / 2
    }

    /// Whether enough pairs are matched for the run to go on (section 4.4).
    #[must_use]
    pub fn is_enough(&self) -> bool {
        self.pairs() >= SMALLEST_SAMPLE
    }

    /// The largest number of items on one page (section 5).
    #[must_use]
    pub fn most_items_on_a_page(&self) -> usize {
        let mut counts: HashMap<PageIx, usize> = HashMap::new();
        for page in self.items.iter().flat_map(Item::pages) {
            *counts.entry(page).or_insert(0) += 1;
        }
        counts.into_values().max().unwrap_or(0)
    }

    /// The unmatched pairs by relation, domain, blocks and degree.
    #[must_use]
    pub fn unmatched_counts(&self, ground: &Ground<'_>) -> UnmatchedCounts {
        let mut counts = UnmatchedCounts::default();
        let pairs = &ground.corpus().pairs;
        for unmatched in &self.unmatched {
            let (a, b) = unmatched.pages;
            if let Ok(at) = pairs.binary_search_by_key(&(a, b), |p| (p.a, p.b)) {
                let relations: HashSet<RelationIx> =
                    pairs[at].relations.iter().map(|r| r.relation).collect();
                for relation in relations {
                    *counts.by_relation.entry(relation).or_insert(0) += 1;
                }
            }
            for (page, other) in [(a, b), (b, a)] {
                let domain = ground.corpus().pages[page].domain.clone();
                let blocks = ground.texts().page(page).naming(other).len();
                let band = degree_band(ground.graph(), page);
                *counts.by_domain.entry(domain).or_insert(0) += 1;
                *counts.by_blocks.entry(blocks).or_insert(0) += 1;
                *counts.by_degree_band.entry(band).or_insert(0) += 1;
            }
        }
        counts
    }

    /// The standardised difference in `log(1 + degree)` between the ends of
    /// linked and of unlinked pairs (section 5): the difference of the means over
    /// the root of the mean of the two variances (divisor `count − 1`). Degrees
    /// are those of the unedited `Γ`. `None` if the variances are 0.
    #[must_use]
    pub fn degree_difference(&self, graph: &LinkGraph) -> Option<f64> {
        let moments = |linked: bool| {
            let logs: Vec<f64> = self
                .items
                .iter()
                .filter(|i| i.linked == linked)
                .flat_map(Item::pages)
                .map(|p| (graph.degree(p) as f64).ln_1p())
                .collect();
            let count = logs.len() as f64;
            let mean = logs.iter().sum::<f64>() / count;
            let squares: f64 = logs.iter().map(|x| (x - mean).powi(2)).sum();
            (mean, squares / (count - 1.0))
        };
        let ((linked, var_linked), (unlinked, var_unlinked)) = (moments(true), moments(false));
        let spread = ((var_linked + var_unlinked) / 2.0).sqrt();
        (spread > 0.0).then(|| (linked - unlinked) / spread)
    }
}
