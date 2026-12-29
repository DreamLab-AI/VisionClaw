//! A rough reading of a synthetic vault, to check what was planted.
//!
//! This is not the registered scoring code and shares none of it. It follows
//! sections 3, 5 and 6 of `PROTOCOL.md` only closely enough to say whether a
//! planted property is there and how strong it is: no spelling folds, no
//! derivability, no equivalents, and unlinked pairs matched on domain, tool,
//! degree band and number of naming blocks alone.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use coanalysis::corpus::{Corpus, Snapshot};
use coanalysis::seeds::Seeds;
use coanalysis::synth::{self, Spec, Truth};
use rand::seq::SliceRandom;
use rand::Rng;

/// A vault written to a temporary folder and read back by the real loader.
pub struct Vault {
    pub truth: Truth,
    pub corpus: Corpus,
    /// Held so that the folder lasts as long as the vault.
    _dir: tempfile::TempDir,
}

pub fn build(spec: &Spec) -> Vault {
    let dir = tempfile::tempdir().unwrap();
    let truth = synth::write(spec, dir.path(), &Seeds::default()).unwrap();
    let corpus = load(dir.path());
    Vault {
        truth,
        corpus,
        _dir: dir,
    }
}

pub fn load(root: &Path) -> Corpus {
    Snapshot::load(root).unwrap().corpus
}

/// One unit of a body.
pub struct Unit {
    pub words: Vec<String>,
    line: usize,
    /// The line is a heading, bullet or table row.
    marked: bool,
}

/// A body as it is read: a wikilink as its label.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once("[[") {
        let (link, after) = after.split_once("]]").expect("closed wikilink");
        out.push_str(before);
        out.push_str(link.rsplit('|').next().unwrap());
        rest = after;
    }
    out + rest
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn units(body: &str) -> Vec<Unit> {
    let mut out = Vec::new();
    let mut fence: Option<String> = None;
    for (line, raw) in body.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let marked = ["#", "- ", "|"].iter().any(|m| raw.starts_with(m));
        if raw.starts_with("```") {
            if let Some(code) = fence.take() {
                out.push(Unit {
                    words: words(&code),
                    line,
                    marked: false,
                });
            } else {
                fence = Some(String::new());
            }
            continue;
        }
        if let Some(code) = fence.as_mut() {
            code.push_str(raw);
            code.push(' ');
            continue;
        }
        let text = plain(raw);
        let chars: Vec<char> = text.chars().collect();
        let mut from = 0;
        for i in 0..chars.len() {
            let ends = matches!(chars[i], '.' | '!' | '?')
                && chars.get(i + 1) == Some(&' ')
                && chars
                    .get(i + 2)
                    .is_some_and(|c| c.is_uppercase() || c.is_ascii_digit() || *c == '[');
            if ends || i + 1 == chars.len() {
                let piece: String = chars[from..=i].iter().collect();
                out.push(Unit {
                    words: words(&piece),
                    line,
                    marked,
                });
                from = i + 2;
            }
        }
    }
    out
}

/// The names of every page: whole words joined, case folded except for the
/// abbreviations.
pub struct Names {
    folded: HashMap<String, usize>,
    exact: HashMap<String, usize>,
}

impl Names {
    pub fn new(truth: &Truth) -> Self {
        let join = |name: &str| words(name).concat().to_lowercase();
        let mut folded = HashMap::new();
        let mut exact = HashMap::new();
        for (p, page) in truth.pages.iter().enumerate() {
            for name in [&page.title, &page.slug].into_iter().chain(&page.aliases) {
                let was = folded.insert(join(name), p);
                assert!(was.is_none_or(|q| q == p), "two pages share a name");
            }
            if let Some(a) = &page.abbreviation {
                let was = exact.insert(a.clone(), p);
                assert!(was.is_none(), "two pages share an abbreviation");
            }
        }
        Self { folded, exact }
    }

    /// The pages a unit names, one entry per occurrence.
    pub fn in_unit(&self, unit: &Unit) -> Vec<usize> {
        let mut found = Vec::new();
        for i in 0..unit.words.len() {
            let mut run = String::new();
            for word in &unit.words[i..unit.words.len().min(i + 5)] {
                if run.is_empty() {
                    if let Some(&p) = self.exact.get(word.as_str()) {
                        found.push(p);
                    }
                }
                run.push_str(&word.to_lowercase());
                if let Some(&p) = self.folded.get(&run) {
                    found.push(p);
                }
            }
        }
        found
    }
}

/// How much is hidden.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Nothing but the link.
    L0,
    /// The removal blocks too, on both kinds of pair.
    L3,
}

/// The five AUCs, and how often the two ends share a title head.
#[derive(Debug, Clone, Copy)]
pub struct Auc {
    pub nl: f64,
    pub sn: f64,
    pub nm: f64,
    pub kw: f64,
    pub ts: f64,
}

struct Text {
    units: Vec<Unit>,
    names: Vec<Vec<usize>>,
    query: Vec<String>,
}

impl Text {
    /// Units of the removal blocks for `other`, and the number of blocks.
    fn blocks(&self, other: usize) -> (Vec<bool>, usize) {
        let mut removed = vec![false; self.units.len()];
        let mut blocks = 0;
        for i in 0..self.units.len() {
            if !self.names[i].contains(&other) {
                continue;
            }
            blocks += 1;
            removed[i] = true;
            if let Some(next) = self.units.get(i + 1) {
                if next.line == self.units[i].line || !next.marked {
                    removed[i + 1] = true;
                }
            }
        }
        (removed, blocks)
    }

    fn counts(&self, other: Option<usize>) -> BTreeMap<String, f64> {
        let removed = other.map(|o| self.blocks(o).0);
        let mut counts = BTreeMap::new();
        for (i, unit) in self.units.iter().enumerate() {
            if removed.as_ref().is_some_and(|r| r[i]) {
                continue;
            }
            for word in unit.words.iter().filter(|w| w.len() > 1) {
                *counts.entry(word.to_lowercase()).or_insert(0.0) += 1.0;
            }
        }
        counts
    }
}

pub struct Reading<'a> {
    truth: &'a Truth,
    texts: Vec<Text>,
    neighbours: Vec<Vec<usize>>,
    linked: HashSet<(usize, usize)>,
    df: HashMap<String, f64>,
    mean_length: f64,
}

/// A pair, and at each end the page whose blocks are removed and which stops
/// being a neighbour.
struct Item {
    ends: [usize; 2],
    gone: [usize; 2],
}

impl<'a> Reading<'a> {
    pub fn new(vault: &'a Vault) -> Self {
        let truth = &vault.truth;
        let names = Names::new(truth);
        let texts: Vec<Text> = vault
            .corpus
            .pages
            .iter()
            .map(|page| {
                let units = units(&page.body);
                let names = units.iter().map(|u| names.in_unit(u)).collect();
                let query: std::collections::BTreeSet<String> = std::iter::once(&page.title)
                    .chain(&page.aliases)
                    .flat_map(|n| words(n))
                    .map(|w| w.to_lowercase())
                    .collect();
                Text {
                    units,
                    names,
                    query: query.into_iter().collect(),
                }
            })
            .collect();
        let mut neighbours = vec![Vec::new(); truth.pages.len()];
        let mut linked = HashSet::new();
        for link in truth.links.iter().filter(|l| l.relation != "same-as") {
            neighbours[link.a].push(link.b);
            neighbours[link.b].push(link.a);
            linked.insert((link.a, link.b));
        }
        neighbours.iter_mut().for_each(|n| n.sort_unstable());
        let mut df = HashMap::new();
        let mut total = 0.0;
        for text in &texts {
            for (word, f) in text.counts(None) {
                *df.entry(word).or_insert(0.0) += 1.0;
                total += f;
            }
        }
        let mean_length = total / texts.len() as f64;
        Self {
            truth,
            texts,
            neighbours,
            linked,
            df,
            mean_length,
        }
    }

    pub fn degree(&self, p: usize) -> usize {
        self.neighbours[p].len()
    }

    fn signature(&self, p: usize, partner: usize) -> (&str, Option<&str>, u32, usize) {
        let page = &self.truth.pages[p];
        (
            &page.domain,
            page.tool.as_deref(),
            self.degree(p).ilog2(),
            self.texts[p].blocks(partner).1,
        )
    }

    /// `n` linked pairs and as many unlinked ones.
    fn sample(&self, n: usize) -> (Vec<Item>, Vec<Item>) {
        let rng = &mut Seeds::default().generator("test/synth/reading");
        let root = |p: usize| self.truth.pages[p].root;
        let mut edges: Vec<(usize, usize)> = self
            .linked
            .iter()
            .copied()
            .filter(|&(a, b)| !root(a) && !root(b))
            .collect();
        edges.sort_unstable();
        let mut pools: HashMap<_, Vec<(usize, usize)>> = HashMap::new();
        for &(a, b) in &edges {
            pools.entry(self.signature(a, b)).or_default().push((a, b));
            pools.entry(self.signature(b, a)).or_default().push((b, a));
        }
        edges.shuffle(rng);
        let (mut linked, mut unlinked) = (Vec::new(), Vec::new());
        for &(a, b) in &edges {
            if linked.len() == n {
                break;
            }
            let halves = [&pools[&self.signature(a, b)], &pools[&self.signature(b, a)]];
            for _ in 0..50 {
                let [(u, w), (v, x)] = halves.map(|h| h[rng.gen_range(0..h.len() as u32) as usize]);
                if u != v && !self.linked.contains(&(u.min(v), u.max(v))) {
                    linked.push(Item {
                        ends: [a, b],
                        gone: [b, a],
                    });
                    unlinked.push(Item {
                        ends: [u, v],
                        gone: [w, x],
                    });
                    break;
                }
            }
        }
        (linked, unlinked)
    }

    fn scores(&self, item: &Item, level: Level) -> [f64; 5] {
        let [p, q] = item.ends;
        let degree = |p: usize| (self.degree(p) - 1) as f64;
        let shared = self.neighbours[p]
            .iter()
            .filter(|&&n| n != item.gone[0] && n != item.gone[1])
            .filter(|n| self.neighbours[q].binary_search(n).is_ok())
            .count();
        let hidden = |end: usize| (level == Level::L3).then(|| item.gone[end]);
        let counts = [
            self.texts[p].counts(hidden(0)),
            self.texts[q].counts(hidden(1)),
        ];
        let named = level == Level::L0
            && [(p, q), (q, p)]
                .iter()
                .any(|&(p, q)| self.texts[p].blocks(q).1 > 0);
        let pages = self.texts.len() as f64;
        let coverage = |from: usize, to: &BTreeMap<String, f64>| {
            let length: f64 = to.values().sum();
            let (mut score, mut all) = (0.0, 0.0);
            for word in &self.texts[from].query {
                let df = self.df.get(word).copied().unwrap_or(0.0);
                let idf = (1.0 + (pages - df + 0.5) / (df + 0.5)).ln();
                let f = to.get(word).copied().unwrap_or(0.0);
                let norm = 1.2 * (0.25 + 0.75 * length / self.mean_length);
                score += idf * f * 2.2 / (f + norm);
                all += idf;
            }
            score / all
        };
        let vector = |counts: &BTreeMap<String, f64>| {
            let mut v: Vec<(String, f64)> = counts
                .iter()
                .map(|(word, f)| {
                    let df = self.df.get(word).copied().unwrap_or(0.0);
                    let idf = ((pages + 1.0) / (df + 1.0)).ln() + 1.0;
                    (word.clone(), (1.0 + f.ln()) * idf)
                })
                .collect();
            let norm = v.iter().map(|(_, x)| x * x).sum::<f64>().sqrt();
            v.iter_mut().for_each(|(_, x)| *x /= norm);
            v
        };
        let (left, right) = (vector(&counts[0]), vector(&counts[1]));
        let cosine: f64 = left
            .iter()
            .filter_map(|(word, x)| {
                let i = right.binary_search_by(|(w, _)| w.cmp(word)).ok()?;
                Some(x * right[i].1)
            })
            .sum();
        [
            degree(p) * degree(q),
            shared as f64,
            f64::from(u8::from(named)),
            0.5 * (coverage(p, &counts[1]) + coverage(q, &counts[0])),
            cosine,
        ]
    }

    /// The AUC of shared neighbours as section 8.3 takes it: unlinked ends
    /// matched on domain alone, no text.
    pub fn shared_neighbours_by_domain(&self, n: usize) -> f64 {
        let rng = &mut Seeds::default().generator("test/synth/links-only");
        let mut edges: Vec<(usize, usize)> = self.linked.iter().copied().collect();
        edges.sort_unstable();
        let mut ends: HashMap<&str, Vec<usize>> = HashMap::new();
        for &(a, b) in &edges {
            for p in [a, b] {
                ends.entry(&self.truth.pages[p].domain).or_default().push(p);
            }
        }
        let shared = |p: usize, q: usize| {
            self.neighbours[p]
                .iter()
                .filter(|n| self.neighbours[q].binary_search(n).is_ok())
                .count()
        };
        edges.shuffle(rng);
        let (mut yes, mut no) = (Vec::new(), Vec::new());
        for &(a, b) in edges.iter().take(n) {
            yes.push(shared(a, b));
            let pools = [a, b].map(|p| &ends[self.truth.pages[p].domain.as_str()]);
            let (u, v) = loop {
                let [u, v] = pools.map(|e| e[rng.gen_range(0..e.len() as u32) as usize]);
                if u != v && !self.linked.contains(&(u.min(v), u.max(v))) {
                    break (u, v);
                }
            };
            no.push(shared(u, v));
        }
        no.sort_unstable();
        let wins: f64 = yes
            .iter()
            .map(|s| {
                let below = no.partition_point(|x| x < s);
                let upto = no.partition_point(|x| x <= s);
                (below + upto) as f64 / 2.0
            })
            .sum();
        wins / (yes.len() * no.len()) as f64
    }

    pub fn auc(&self, n: usize, level: Level) -> Auc {
        let (linked, unlinked) = self.sample(n);
        assert!(linked.len() * 10 >= n * 9, "only {} matched", linked.len());
        let score = |items: &[Item]| -> Vec<[f64; 5]> {
            items.iter().map(|i| self.scores(i, level)).collect()
        };
        let (yes, no) = (score(&linked), score(&unlinked));
        let auc = |m: usize| {
            let mut others: Vec<f64> = no.iter().map(|s| s[m]).collect();
            others.sort_unstable_by(f64::total_cmp);
            let wins: f64 = yes
                .iter()
                .map(|s| {
                    let below = others.partition_point(|&x| x < s[m]);
                    let upto = others.partition_point(|&x| x <= s[m]);
                    (below + upto) as f64 / 2.0
                })
                .sum();
            wins / (yes.len() * others.len()) as f64
        };
        Auc {
            nl: auc(0),
            sn: auc(1),
            nm: auc(2),
            kw: auc(3),
            ts: auc(4),
        }
    }
}
