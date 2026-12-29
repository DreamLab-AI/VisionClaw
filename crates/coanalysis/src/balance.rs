//! Exact balance of what hiding removes (`PROTOCOL.md` section 7.1).

use std::collections::{BTreeSet, HashMap};

use crate::eligible::{Ground, Key};
use crate::matching::Item;

/// What must be equal between the ends of two matched items.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Removed {
    keys: Vec<Key>,
    blocks: usize,
    units: usize,
    neighbours: usize,
}

/// What differs, or why two items cannot be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fault {
    /// No linked and unlinked item name each other as partners.
    Unpaired,
    /// The sets of frontmatter keys.
    Keys,
    /// The numbers of removal blocks.
    Blocks,
    /// The numbers of distinct units removed.
    Units,
    /// The numbers of neighbours removed.
    Neighbours,
}

/// One failed comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mismatch {
    /// The id of the item: the linked one, unless it is [`Fault::Unpaired`].
    pub item: usize,
    /// 0 for `a` with `u`, 1 for `b` with `v`.
    pub end: usize,
    /// What differs.
    pub fault: Fault,
}

/// The outcome of the check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Balance {
    /// Matched pairs compared.
    pub pairs: usize,
    /// Every mismatch.
    pub mismatches: Vec<Mismatch>,
}

impl Balance {
    /// One mismatch fails, and so does a check of nothing.
    #[must_use]
    pub fn passes(&self) -> bool {
        self.pairs > 0 && self.mismatches.is_empty()
    }
}

/// Count what an end loses. Repeated entries count once; keys are read again
/// from the corpus, and only true neighbours count.
fn removed(ground: &Ground<'_>, item: &Item, end: usize) -> Removed {
    let removal = &item.removals[end];
    let page = item.pages()[end];
    let distinct = |units: &[usize]| units.iter().collect::<BTreeSet<_>>().len();
    Removed {
        keys: ground.keys(page, removal.hidden),
        blocks: distinct(&removal.blocks),
        units: distinct(&removal.units),
        neighbours: removal
            .neighbours
            .iter()
            .filter(|&&q| ground.graph().linked(page, q))
            .collect::<BTreeSet<_>>()
            .len(),
    }
}

/// Compare every linked item with its unlinked partner, end by end.
#[must_use]
pub fn check(ground: &Ground<'_>, items: &[Item]) -> Balance {
    let by_id: HashMap<usize, &Item> = items.iter().map(|i| (i.id, i)).collect();
    let mut balance = Balance::default();
    for item in items {
        let partner = by_id
            .get(&item.partner_item)
            .filter(|p| p.partner_item == item.id && p.linked != item.linked);
        let Some(partner) = partner else {
            balance.mismatches.push(Mismatch {
                item: item.id,
                end: 0,
                fault: Fault::Unpaired,
            });
            continue;
        };
        if !item.linked {
            continue;
        }
        balance.pairs += 1;
        for end in [0, 1] {
            let (one, two) = (removed(ground, item, end), removed(ground, partner, end));
            let faults = [
                (one.keys != two.keys, Fault::Keys),
                (one.blocks != two.blocks, Fault::Blocks),
                (one.units != two.units, Fault::Units),
                (one.neighbours != two.neighbours, Fault::Neighbours),
            ];
            for (_, fault) in faults.into_iter().filter(|(differs, _)| *differs) {
                balance.mismatches.push(Mismatch {
                    item: item.id,
                    end,
                    fault,
                });
            }
        }
    }
    balance
}
