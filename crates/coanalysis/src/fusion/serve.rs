//! Which links are hidden when, and which pairs a list serves
//! (`PROTOCOL-FUSION.md` section 4), on plain page numbers.

use std::collections::{HashMap, HashSet};

use crate::corpus::PageIx;
use crate::eligible::{page_pair, PagePair};

/// Put each link into the emptiest round that has room and none of its two pages, the
/// first of these if several are as empty. So the rounds are of one size, whatever the
/// number of links. `None` for a link that no round can take: pages with very many links
/// have more than there are rounds.
#[must_use]
pub fn rounds(links: &[PagePair], rounds: usize, room: usize) -> Vec<Option<usize>> {
    let mut taken: Vec<(usize, HashSet<PageIx>)> = vec![Default::default(); rounds];
    links
        .iter()
        .map(|&(p, q)| {
            let fits = |(count, pages): &(usize, HashSet<PageIx>)| {
                *count < room && !pages.contains(&p) && !pages.contains(&q)
            };
            let fitting = (0..rounds).filter(|&round| fits(&taken[round]));
            let round = fitting.min_by_key(|&round| taken[round].0)?;
            taken[round].0 += 1;
            taken[round].1.extend([p, q]);
            Some(round)
        })
        .collect()
}

/// Go down `order` and serve the first `longest` pairs that are allowed. A pair is passed
/// over if `forbidden`, or if one of its pages is in `cap` served pairs. A shorter list
/// is the beginning of a longer one.
pub fn serve(
    order: impl Iterator<Item = [PageIx; 2]>,
    mut forbidden: impl FnMut(PagePair) -> bool,
    cap: usize,
    longest: usize,
) -> Vec<PagePair> {
    let mut on: HashMap<PageIx, usize> = HashMap::new();
    let mut served = Vec::new();
    for [p, q] in order {
        if served.len() == longest {
            break;
        }
        let full = |page| on.get(&page).is_some_and(|&n| n >= cap);
        if full(p) || full(q) || forbidden(page_pair(p, q)) {
            continue;
        }
        for page in [p, q] {
            *on.entry(page).or_default() += 1;
        }
        served.push(page_pair(p, q));
    }
    served
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_hides_one_link_in_a_round() {
        let links = [(0, 1), (0, 2), (3, 4), (0, 3), (5, 6), (1, 2)];
        let placed = rounds(&links, 3, 2);
        assert_eq!(placed, [Some(0), Some(1), Some(2), None, Some(0), Some(2)]);
        let apart: Vec<PagePair> = (0..10).map(|i| (2 * i, 2 * i + 1)).collect();
        let sizes = |of: &[Option<usize>]| {
            [0, 1, 2, 3].map(|round| of.iter().filter(|r| **r == Some(round)).count())
        };
        assert_eq!(sizes(&rounds(&apart, 4, 9)), [3, 3, 2, 2]);
        assert_eq!(sizes(&rounds(&apart, 4, 2)), [2; 4]);
        let hub: Vec<PagePair> = (1..6).map(|q| (0, q)).collect();
        assert_eq!(rounds(&hub, 3, 9), [Some(0), Some(1), Some(2), None, None]);
        assert_eq!(rounds(&links, 0, 9), [None; 6]);
    }

    #[test]
    fn a_list_passes_over_what_is_forbidden_or_full() {
        let order = [[0, 1], [0, 2], [3, 0], [4, 5], [1, 2], [6, 7]];
        let forbidden = |pair| pair == (4, 5);
        let of = |longest| serve(order.into_iter(), forbidden, 2, longest);
        assert_eq!(of(9), [(0, 1), (0, 2), (1, 2), (6, 7)]);
        for short in 0..5 {
            assert_eq!(of(short), of(9)[..short]);
        }
    }
}
