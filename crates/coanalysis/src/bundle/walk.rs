//! Paths along the links of one relation.

use std::collections::{HashMap, VecDeque};

use super::{ends_of, Work};
use crate::corpus::{PageIx, RelationIx};

/// The recorded links of one relation, inverses included, by page.
pub(super) struct Along {
    /// The pages that each page leads to, in the order of their names.
    next: Vec<Vec<PageIx>>,
    /// The pages that lead to each page, in the order of their names.
    previous: Vec<Vec<PageIx>>,
}

/// What can be reached from one page, itself included.
pub(super) struct Reached {
    from: PageIx,
    /// For each page the one before it on a shortest path, and the length.
    before: HashMap<PageIx, (PageIx, usize)>,
}

impl Reached {
    pub(super) fn has(&self, page: PageIx) -> bool {
        self.before.contains_key(&page)
    }

    /// The number of steps to `page`, if it is reached.
    pub(super) fn distance(&self, page: PageIx) -> Option<usize> {
        self.before.get(&page).map(|&(_, length)| length)
    }

    /// The pages reached, each with its distance, in no order.
    pub(super) fn pages(&self) -> impl Iterator<Item = (PageIx, usize)> + '_ {
        self.before
            .iter()
            .map(|(&page, &(_, length))| (page, length))
    }

    /// The pages of a shortest path to `to`, both ends included, or `None`.
    pub(super) fn path(&self, to: PageIx) -> Option<Vec<PageIx>> {
        let mut path = vec![to];
        let mut at = to;
        while at != self.from {
            at = self.before.get(&at)?.0;
            path.push(at);
        }
        path.reverse();
        Some(path)
    }
}

fn walk(steps: &[Vec<PageIx>], from: PageIx) -> Reached {
    let mut before = HashMap::from([(from, (from, 0))]);
    let mut queue = VecDeque::from([(from, 0)]);
    while let Some((page, length)) = queue.pop_front() {
        for &to in &steps[page] {
            before.entry(to).or_insert_with(|| {
                queue.push_back((to, length + 1));
                (page, length + 1)
            });
        }
    }
    Reached { from, before }
}

impl Along {
    /// The links of `relation`, as pairs are written with it. With `named_only`,
    /// those between pages that a candidate may name.
    pub(super) fn new(work: &Work<'_>, relation: RelationIx, named_only: bool) -> Self {
        let corpus = &work.snapshot.corpus;
        let mut next = vec![Vec::new(); corpus.pages.len()];
        let mut previous = next.clone();
        let may = |p: PageIx| !named_only || work.named[p].name.is_some();
        for pair in corpus.pairs.iter().filter(|x| may(x.a) && may(x.b)) {
            for &r in pair.relations.iter().filter(|r| r.relation == relation) {
                let (from, to) = ends_of(pair, r);
                next[from].push(to);
                previous[to].push(from);
            }
        }
        for list in next.iter_mut().chain(&mut previous) {
            list.sort_by_key(|&p| (&work.named[p].name, p));
        }
        Self { next, previous }
    }

    pub(super) fn next(&self, page: PageIx) -> &[PageIx] {
        &self.next[page]
    }

    pub(super) fn previous(&self, page: PageIx) -> &[PageIx] {
        &self.previous[page]
    }

    /// Everything that `from` leads to.
    pub(super) fn forward(&self, from: PageIx) -> Reached {
        walk(&self.next, from)
    }

    /// Everything that leads to `to`; its paths run against the links.
    pub(super) fn backward(&self, to: PageIx) -> Reached {
        walk(&self.previous, to)
    }
}
