//! Scores of every member of every question, from the older release alone.
//!
//! A question does not say which member is the true link. Any link between its page
//! and a member is taken out first: only check 1 has one.

use std::collections::{BTreeSet, HashMap};

use coanalysis::methods::{keyword_search, shared_neighbours, text_similarity, ItemView};
use coanalysis::stats::{Error, Score};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cases::{barred, Question, Set};
use crate::meaning::{cosine, Vectors};
use crate::release::Release;

/// The baseline NL, the methods, and what the habits of sections and of maintainers tell.
pub const METHODS: [&str; 8] = [
    "NL",
    "SN",
    "KW",
    "TS",
    "EM",
    "footing",
    "sections",
    "maintainers",
];
/// Length of the lists a user would see.
pub const LISTED: usize = 10;
/// Similar pages that vote in footing.
const SIMILAR: usize = 20;
/// What the vote of a neighbour weighs in footing.
const NEIGHBOUR: f64 = 0.3;

/// The scores of one question: by member, then in the order of [`METHODS`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    /// As in [`Question`].
    pub set: Set,
    /// As in [`Question`].
    pub id: usize,
    /// As in [`Question`], in its order.
    pub members: Vec<String>,
    /// Scores.
    pub scores: Vec<[f64; 8]>,
}

/// The first ten of all allowed packages by each method, ties by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    /// The package.
    pub page: String,
    /// Packages allowed.
    pub allowed: usize,
    /// In the order of [`METHODS`].
    pub first: Vec<Vec<String>>,
}

/// Word counts over all texts.
struct Words {
    distinct: Vec<Vec<String>>,
    pages_with: HashMap<String, u32>,
    total: usize,
}

impl Words {
    fn new(old: &Release) -> Self {
        let distinct: Vec<Vec<String>> = old
            .tokens
            .par_iter()
            .map(|t| {
                t.iter()
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            })
            .collect();
        let mut pages_with = HashMap::new();
        for word in distinct.iter().flatten() {
            *pages_with.entry(word.clone()).or_insert(0) += 1;
        }
        let total = old.tokens.iter().map(Vec::len).sum();
        Self {
            distinct,
            pages_with,
            total,
        }
    }
}

/// Two pages as the methods of the first run see them, numbered 0 and 1.
struct Pair<'a> {
    old: &'a Release,
    words: &'a Words,
    pages: [usize; 2],
    texts: [&'a [String]; 2],
    near: [&'a [u32]; 2],
}

impl ItemView for Pair<'_> {
    fn degree(&self, p: u32) -> u32 {
        self.near[p as usize].len() as u32
    }
    fn neighbours(&self, p: u32) -> &[u32] {
        self.near[p as usize]
    }
    fn text(&self, p: u32) -> &[String] {
        self.texts[p as usize]
    }
    fn title_tokens(&self, p: u32) -> &[String] {
        &self.old.title_tokens[self.pages[p as usize]]
    }
    fn doc_freq(&self, token: &str) -> u32 {
        let all = self.words.pages_with.get(token).copied().unwrap_or(0);
        let holds = |page: usize| {
            let words = &self.words.distinct[page];
            u32::from(words.binary_search_by(|t| t.as_str().cmp(token)).is_ok())
        };
        let [a, b] = self.pages;
        all - holds(a) - if a == b { 0 } else { holds(b) }
    }
    fn avgdl(&self) -> f64 {
        let own: BTreeSet<usize> = self.pages.into();
        let length: usize = own.iter().map(|&p| self.old.tokens[p].len()).sum();
        (self.words.total - length) as f64 / f64::from(self.pages_counted())
    }
    fn pages_counted(&self) -> u32 {
        let own = if self.pages[0] == self.pages[1] { 1 } else { 2 };
        self.old.names.len() as u32 - own
    }
    fn names_other(&self, _: u32) -> bool {
        false
    }
}

/// Values divided by the mean of their ten largest.
fn scaled(values: &[f64]) -> Vec<f64> {
    let mut top = values.to_vec();
    let ten = top.len().min(10);
    if ten < top.len() {
        top.select_nth_unstable_by(ten - 1, |a, b| b.total_cmp(a));
    }
    top.truncate(ten);
    top.sort_unstable_by(f64::total_cmp);
    let mean = top.iter().sum::<f64>() / ten as f64 + 1e-9;
    values.iter().map(|x| x / mean).collect()
}

/// *Footing* of every page for `page`, as fixed on another collection, with the links
/// between `page` and `hidden` gone.
#[must_use]
pub fn footing(old: &Release, page: usize, hidden: Option<usize>) -> Vec<f64> {
    let count = old.names.len();
    let other = |p: usize| match hidden {
        Some(h) if p == page => Some(h),
        Some(h) if p == h => Some(page),
        _ => None,
    };
    let near = |p: usize| {
        old.near[p]
            .iter()
            .copied()
            .filter(move |&q| Some(q) != other(p))
    };
    let needs = |p: usize| {
        old.needs[p]
            .iter()
            .copied()
            .filter(move |&q| Some(q) != other(p))
    };
    let size = |p: usize| near(p).count() as f64;
    let mut shared = vec![0.0; count];
    for a in near(page) {
        let weight = 1.0 / (2.0 + size(a)).ln();
        near(a).for_each(|b| shared[b] += weight);
    }
    let mut similar: Vec<(f64, usize)> = (0..count)
        .filter(|&a| a != page && shared[a] > 0.0)
        .map(|a| (shared[a] / (1.0 + size(a)).sqrt(), a))
        .collect();
    similar.sort_unstable_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    similar.truncate(SIMILAR);
    let mut votes = vec![0.0; count];
    for &(sim, a) in &similar {
        needs(a).for_each(|b| votes[b] += sim / similar[0].0);
    }
    for a in near(page) {
        needs(a).for_each(|b| votes[b] += NEIGHBOUR);
    }
    let needed: Vec<f64> = (0..count)
        .map(|b| popularity(old, b, page, hidden))
        .collect();
    for (vote, n) in votes.iter_mut().zip(&needed) {
        *vote /= (5.0 + n).sqrt();
    }
    let logs: Vec<f64> = needed.iter().map(|n| n.ln_1p()).collect();
    let (v, s, p) = (scaled(&votes), scaled(&shared), scaled(&logs));
    (0..count).map(|b| v[b] + s[b] + 0.3 * p[b]).collect()
}

/// How many packages need `b`, the links between `page` and `hidden` gone.
fn popularity(old: &Release, b: usize, page: usize, hidden: Option<usize>) -> f64 {
    let by = &old.needed_by[b];
    let gone = hidden.is_some_and(|h| {
        (b == h && by.binary_search(&page).is_ok()) || (b == page && by.binary_search(&h).is_ok())
    });
    (by.len() - usize::from(gone)) as f64
}

/// Needs between two groups of packages, and the size of each.
struct Habits<'a> {
    needs: HashMap<(&'a str, &'a str), f64>,
    size: HashMap<&'a str, f64>,
}

impl<'a> Habits<'a> {
    fn new(old: &'a Release, group: &'a [String]) -> Self {
        let (mut needs, mut size) = (HashMap::new(), HashMap::new());
        for (page, own) in group.iter().enumerate() {
            *size.entry(&own[..]).or_insert(0.0) += 1.0;
            for &need in &old.needs[page] {
                *needs.entry((&own[..], &group[need][..])).or_insert(0.0) += 1.0;
            }
        }
        Self { needs, size }
    }
}

/// Scores questions on one release.
pub struct Scorer<'a> {
    old: &'a Release,
    vectors: &'a Vectors,
    words: Words,
    near: Vec<Vec<u32>>,
    texts: Vec<Option<&'a [f64]>>,
    sections: Habits<'a>,
    maintainers: Habits<'a>,
}

/// The text of a page as the model gets it, one unit a line.
#[must_use]
pub fn whole(old: &Release, page: usize) -> String {
    old.units[page].join("\n")
}

/// The two halves of a page by units, the first the smaller.
#[must_use]
pub fn halves(old: &Release, page: usize) -> [String; 2] {
    let (a, b) = old.units[page].split_at(old.units[page].len() / 2);
    [a.join("\n"), b.join("\n")]
}

impl<'a> Scorer<'a> {
    /// Prepare the counts. Every text must have been embedded.
    #[must_use]
    pub fn new(old: &'a Release, vectors: &'a Vectors) -> Self {
        let near = old
            .near
            .iter()
            .map(|l| l.iter().map(|&p| p as u32).collect());
        Self {
            sections: Habits::new(old, &old.section),
            maintainers: Habits::new(old, &old.maintainer),
            near: near.collect(),
            words: Words::new(old),
            texts: (0..old.names.len())
                .into_par_iter()
                .map(|p| vectors.of(&whole(old, p)))
                .collect(),
            old,
            vectors,
        }
    }

    fn pair(
        &self,
        page: usize,
        other: usize,
        own_near: &[u32],
        hidden: Option<usize>,
        footing: &[f64],
    ) -> Result<[f64; 8], Error> {
        let without: Vec<u32>;
        let near = if hidden == Some(other) {
            let kept = self.near[other].iter().copied();
            without = kept.filter(|&p| p as usize != page).collect();
            &without[..]
        } else {
            &self.near[other][..]
        };
        let view = Pair {
            old: self.old,
            words: &self.words,
            pages: [page, other],
            texts: [&self.old.tokens[page], &self.old.tokens[other]],
            near: [own_near, near],
        };
        Ok([
            popularity(self.old, other, page, hidden),
            shared_neighbours(&view, 0, 1)?.value(),
            keyword_search(&view, 0, 1)?.value(),
            text_similarity(&view, 0, 1)?.value(),
            cosine(self.texts[page], self.texts[other]),
            Score::round(footing[other])?.value(),
            self.habit(&self.sections, &self.old.section, page, other, hidden),
            self.habit(&self.maintainers, &self.old.maintainer, page, other, hidden),
        ])
    }

    /// Needs of the group of `page` in that of `other`, for each package of the latter, the
    /// links between `page` and `hidden` gone.
    fn habit(
        &self,
        habits: &Habits<'_>,
        group: &[String],
        page: usize,
        other: usize,
        hidden: Option<usize>,
    ) -> f64 {
        let of = |p: usize| &group[p][..];
        let pair = (of(page), of(other));
        let mut needs = habits.needs.get(&pair).copied().unwrap_or(0.0);
        for (a, b) in hidden.into_iter().flat_map(|h| [(page, h), (h, page)]) {
            if (of(a), of(b)) == pair && self.old.needs[a].binary_search(&b).is_ok() {
                needs -= 1.0;
            }
        }
        needs / habits.size[pair.1]
    }

    fn half(&self, page: usize, other: usize) -> Result<[f64; 8], Error> {
        let [first, _] = halves(self.old, page);
        let [_, second] = halves(self.old, other);
        let tokens = [&first, &second].map(|t| coanalysis::text::text_tokens(t));
        let view = Pair {
            old: self.old,
            words: &self.words,
            pages: [page, other],
            texts: [&tokens[0], &tokens[1]],
            near: [&[], &[]],
        };
        let meaning = cosine(self.vectors.of(&first), self.vectors.of(&second));
        let [kw, ts] = [keyword_search(&view, 0, 1)?, text_similarity(&view, 0, 1)?];
        Ok([0.0, 0.0, kw.value(), ts.value(), meaning, 0.0, 0.0, 0.0])
    }

    /// Score one question.
    ///
    /// # Errors
    /// If a score is not finite.
    ///
    /// # Panics
    /// If it names a package that the release does not have.
    pub fn score(&self, question: &Question) -> Result<Scored, Error> {
        let of = |name: &String| self.old.page(name).expect("a package of the older release");
        let page = of(&question.page);
        let members: Vec<usize> = question.members.iter().map(of).collect();
        let scores: Result<Vec<[f64; 8]>, Error> = if question.set == Set::Halves {
            members.iter().map(|&m| self.half(page, m)).collect()
        } else {
            let linked = |m: &&usize| self.old.near[page].binary_search(m).is_ok();
            let hidden = members.iter().find(linked).copied();
            let footing = footing(self.old, page, hidden);
            let mut near = self.near[page].clone();
            near.retain(|&p| Some(p as usize) != hidden);
            let score = |&m: &usize| self.pair(page, m, &near, hidden, &footing);
            members.iter().map(score).collect()
        };
        Ok(Scored {
            set: question.set,
            id: question.id,
            members: question.members.clone(),
            scores: scores?,
        })
    }

    /// The first ten of all packages that could be suggested for `page`.
    ///
    /// # Errors
    /// If a score is not finite.
    pub fn list(&self, page: usize) -> Result<Listed, Error> {
        let implied = self.old.implied(page, None);
        let footing = footing(self.old, page, None);
        let mut rows = Vec::new();
        for other in 0..self.old.names.len() {
            if self.old.near[page].binary_search(&other).is_err()
                && barred(self.old, page, other, &implied).is_none()
            {
                rows.push((
                    other,
                    self.pair(page, other, &self.near[page], None, &footing)?,
                ));
            }
        }
        let first = (0..METHODS.len()).map(|m| {
            let mut order: Vec<(f64, usize)> = rows.iter().map(|(p, s)| (s[m], *p)).collect();
            order.sort_unstable_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
            order.truncate(LISTED);
            order
                .iter()
                .map(|&(_, p)| self.old.names[p].clone())
                .collect()
        });
        Ok(Listed {
            page: self.old.names[page].clone(),
            allowed: rows.len(),
            first: first.collect(),
        })
    }
}
