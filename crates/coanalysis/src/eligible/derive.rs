//! What can be concluded from the remaining links (`PROTOCOL.md` section 4.3,
//! exclusion 5, and the wide flag below it).

use std::collections::HashSet;

use crate::corpus::{Corpus, PageIx};

/// Which links a derivation may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// `is-a`, `requires` and `has-part`, as authored: exclusion 5.
    Registered,
    /// Also `depends-on`, joined with `requires`, and `part-of` read as reversed
    /// `has-part`: the flag.
    Wide,
}

/// Where a search stands: which of the three path forms are still open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Only `is-a` steps so far.
    Above = 0,
    /// After a first `requires`.
    Required = 1,
    /// After the one `has-part`.
    Part = 2,
}

/// The directed links that derivations use.
#[derive(Debug, Clone, Default)]
pub struct Derivations {
    is_a: Vec<Vec<PageIx>>,
    requires: Vec<Vec<PageIx>>,
    has_part: Vec<Vec<PageIx>>,
    depends_on: Vec<Vec<PageIx>>,
    part_of_reversed: Vec<Vec<PageIx>>,
}

fn unordered(p: PageIx, q: PageIx) -> (PageIx, PageIx) {
    (p.min(q), p.max(q))
}

impl Derivations {
    /// Read the links of a corpus. A relation the vocabulary lacks has none.
    #[must_use]
    pub fn new(corpus: &Corpus) -> Self {
        let steps = |key: &str, reversed: bool| {
            let mut to: Vec<Vec<PageIx>> = vec![Vec::new(); corpus.pages.len()];
            for link in &corpus.links {
                if corpus.relations[link.relation].key == key {
                    if let Some(target) = link.target.page() {
                        let (from, target) = if reversed {
                            (target, link.source)
                        } else {
                            (link.source, target)
                        };
                        to[from].push(target);
                    }
                }
            }
            to
        };
        Self {
            is_a: steps("is-a", false),
            requires: steps("requires", false),
            has_part: steps("has-part", false),
            depends_on: steps("depends-on", false),
            part_of_reversed: steps("part-of", true),
        }
    }

    /// The same links without those between the two pages of each `hidden` pair.
    #[must_use]
    pub fn without(&self, hidden: &HashSet<(PageIx, PageIx)>) -> Self {
        let kept = |links: &[Vec<PageIx>]| -> Vec<Vec<PageIx>> {
            let of = |(from, targets): (PageIx, &Vec<PageIx>)| {
                let kept = targets.iter().copied();
                kept.filter(|&to| !hidden.contains(&unordered(from, to)))
                    .collect()
            };
            links.iter().enumerate().map(of).collect()
        };
        Self {
            is_a: kept(&self.is_a),
            requires: kept(&self.requires),
            has_part: kept(&self.has_part),
            depends_on: kept(&self.depends_on),
            part_of_reversed: kept(&self.part_of_reversed),
        }
    }

    /// Whether either page is derivable from the other when every link between
    /// the two pages of each `absent` pair is gone.
    #[must_use]
    pub fn derivable(&self, a: PageIx, b: PageIx, absent: &[(PageIx, PageIx)], rule: Rule) -> bool {
        self.reaches(a, b, absent, rule) || self.reaches(b, a, absent, rule)
    }

    /// Breadth-first search over (page, state) from `from` to `to`.
    fn reaches(&self, from: PageIx, to: PageIx, absent: &[(PageIx, PageIx)], rule: Rule) -> bool {
        let absent: Vec<_> = absent.iter().map(|&(p, q)| unordered(p, q)).collect();
        let mut seen = vec![[false; 3]; self.is_a.len()];
        let mut queue = vec![(from, State::Above)];
        seen[from][State::Above as usize] = true;
        let mut next = 0;
        while let Some(&(page, state)) = queue.get(next) {
            next += 1;
            let wide = rule == Rule::Wide;
            let requires = state != State::Part;
            let part = state == State::Above;
            let steps = [
                (&self.is_a, state, true),
                (&self.requires, State::Required, requires),
                (&self.depends_on, State::Required, requires && wide),
                (&self.has_part, State::Part, part),
                (&self.part_of_reversed, State::Part, part && wide),
            ];
            for (links, state, allowed) in steps {
                if !allowed {
                    continue;
                }
                for &target in &links[page] {
                    if absent.contains(&unordered(page, target)) {
                        continue;
                    }
                    if target == to {
                        return true;
                    }
                    if !std::mem::replace(&mut seen[target][state as usize], true) {
                        queue.push((target, state));
                    }
                }
            }
        }
        false
    }
}
