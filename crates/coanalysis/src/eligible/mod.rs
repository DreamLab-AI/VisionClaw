//! Which pairs can be tested (`PROTOCOL.md` sections 3 and 4).
//!
//! * [`LinkGraph`] is `Γ`: one edge per linked pair, `same-as` left out.
//! * [`Ground`] holds what the exclusions of 4.3 need and applies them.
//! * [`Derivations`] is the search of exclusion 5.
//!
//! # Readings of section 4
//!
//! * The slug of 4.2 and of exclusion 3 is the publish slug alone, not the
//!   `resource` tail, which section 3 lists apart. As the loader gives it: a page
//!   without a `slug` value has its slugged title.
//! * Exclusion 3 compares joined folded names, as a name match does.
//! * The domain roots are the vocabulary's `scalars.domain.roots`, resolved as a
//!   wikilink would be.
//! * A key points to a page only if its target resolves to it. A spelling
//!   variant makes a pair not unlinked, but is no key of a signature.

mod derive;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rayon::prelude::*;

pub use derive::{Derivations, Rule};

use crate::census::likely_synonyms;
use crate::corpus::{link_name, Cause, Corpus, PageIx, PageRecord, RelationIx, Snapshot, Target};
use crate::names::{fold_tokens, load_allow, norm};
use crate::text::{file_stem, Texts};

/// An unordered pair of pages, lower index first.
pub type PagePair = (PageIx, PageIx);

/// Order two pages into a [`PagePair`].
#[must_use]
pub fn page_pair(p: PageIx, q: PageIx) -> PagePair {
    (p.min(q), p.max(q))
}

/// The graph `Γ` (section 3).
#[derive(Debug, Clone, Default)]
pub struct LinkGraph {
    neighbours: Vec<Vec<PageIx>>,
    edges: Vec<PagePair>,
}

impl LinkGraph {
    /// One edge per pair with a relation other than `same-as`.
    #[must_use]
    pub fn new(corpus: &Corpus) -> Self {
        let mut neighbours = vec![Vec::new(); corpus.pages.len()];
        let mut edges = Vec::with_capacity(corpus.pairs.len());
        for pair in &corpus.pairs {
            if pair
                .relations
                .iter()
                .any(|r| corpus.relations[r.relation].key != "same-as")
            {
                neighbours[pair.a].push(pair.b);
                neighbours[pair.b].push(pair.a);
                edges.push((pair.a, pair.b));
            }
        }
        for list in &mut neighbours {
            list.sort_unstable();
        }
        Self { neighbours, edges }
    }

    /// The edges, sorted, lower page first.
    #[must_use]
    pub fn edges(&self) -> &[PagePair] {
        &self.edges
    }

    /// The neighbours of a page, sorted.
    ///
    /// # Panics
    /// If the graph has no such page.
    #[must_use]
    pub fn neighbours(&self, page: PageIx) -> &[PageIx] {
        &self.neighbours[page]
    }

    /// The number of neighbours of a page.
    #[must_use]
    pub fn degree(&self, page: PageIx) -> usize {
        self.neighbours(page).len()
    }

    /// Whether two pages are linked.
    #[must_use]
    pub fn linked(&self, p: PageIx, q: PageIx) -> bool {
        self.neighbours(p).binary_search(&q).is_ok()
    }
}

/// A frontmatter key that can point to a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// A relation of the vocabulary.
    Relation(RelationIx),
    /// The curated `links` list.
    Links,
}

/// Why a pair is left out, in the order of section 4.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Exclusion {
    /// 1. A page has an equivalent.
    Equivalent,
    /// 2. A page is a domain root.
    DomainRoot,
    /// 3. A name of one page contains one of the other.
    NestedName,
    /// 4. Hiding would remove more than half the units of a body.
    OverHalf,
    /// 5. The link can be derived from what remains.
    Derivable,
}

/// A linked pair that passes section 4.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EligiblePair {
    /// The two pages, lower index first.
    pub pages: PagePair,
    /// Derivable under the wide rule: a flag, not an exclusion.
    pub wide: bool,
}

/// Every linked pair, sorted into eligible and not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Eligible {
    /// The eligible pairs in (lower, higher) page order.
    pub pairs: Vec<EligiblePair>,
    /// The others in the same order, each with its first reason.
    pub excluded: Vec<(PagePair, Exclusion)>,
}

impl Eligible {
    /// Number of pairs under each first reason.
    #[must_use]
    pub fn counts(&self) -> BTreeMap<Exclusion, usize> {
        let mut counts = BTreeMap::new();
        for (_, reason) in &self.excluded {
            *counts.entry(*reason).or_insert(0) += 1;
        }
        counts
    }
}

/// The unedited corpus as the exclusions and the matching need it.
///
/// Methods never receive one: they see a [`crate::view::View`].
#[derive(Debug)]
pub struct Ground<'s> {
    corpus: &'s Corpus,
    texts: &'s Texts,
    graph: LinkGraph,
    derivations: Derivations,
    equivalent: Vec<bool>,
    root: Vec<bool>,
    unresolved_roots: usize,
    nested: HashSet<PagePair>,
    wikilinked: HashSet<PagePair>,
    keys: HashMap<(PageIx, PageIx), BTreeSet<Key>>,
}

/// Title, stem, aliases and slug: the names of 4.2 and of exclusion 3.
fn plain_names(page: &PageRecord) -> impl Iterator<Item = &str> {
    [page.title.as_str(), file_stem(&page.id), &page.slug]
        .into_iter()
        .chain(page.aliases.iter().map(String::as_str))
}

/// Pages by a key made from each of their plain names.
fn by_name(corpus: &Corpus, key: impl Fn(&str) -> String) -> HashMap<String, BTreeSet<PageIx>> {
    let mut pages: HashMap<String, BTreeSet<PageIx>> = HashMap::new();
    for (i, page) in corpus.pages.iter().enumerate() {
        for name in plain_names(page) {
            let key = key(name);
            if !key.is_empty() {
                pages.entry(key).or_default().insert(i);
            }
        }
    }
    pages
}

/// Pages that have an equivalent (section 4.2).
fn equivalents(snapshot: &Snapshot) -> Vec<bool> {
    let corpus = &snapshot.corpus;
    let mut equivalent = vec![false; corpus.pages.len()];
    for link in &corpus.links {
        if let Some(target) = link.target.page() {
            if corpus.relations[link.relation].key == "same-as" && target != link.source {
                equivalent[link.source] = true;
                equivalent[target] = true;
            }
        }
    }
    for sharing in by_name(corpus, norm).values().filter(|p| p.len() > 1) {
        for &page in sharing {
            equivalent[page] = true;
        }
    }
    let allow = load_allow(&snapshot.allow_list);
    for (p, q) in likely_synonyms(corpus, &allow).into_values().flatten() {
        equivalent[p] = true;
        equivalent[q] = true;
    }
    equivalent
}

/// Pairs of pages where a name of one contains a name of the other.
fn nested_names(corpus: &Corpus) -> HashSet<PagePair> {
    let mut whole = by_name(corpus, |name| fold_tokens(name).concat());
    for (i, page) in corpus.pages.iter().enumerate() {
        for name in &page.loose_names {
            whole
                .entry(fold_tokens(name).concat())
                .or_default()
                .insert(i);
        }
    }
    whole.retain(|name, _| name.len() > 1);
    corpus
        .pages
        .par_iter()
        .enumerate()
        .flat_map_iter(|(page, record)| {
            let mut pairs = HashSet::new();
            let loose = record.loose_names.iter().map(String::as_str);
            for name in plain_names(record).chain(loose) {
                let tokens = fold_tokens(name);
                for start in 0..tokens.len() {
                    let mut run = String::new();
                    for token in &tokens[start..] {
                        run.push_str(token);
                        for &other in whole.get(&run).into_iter().flatten() {
                            if other != page {
                                pairs.insert(page_pair(page, other));
                            }
                        }
                    }
                }
            }
            pairs
        })
        .collect()
}

/// Pairs joined by a typed, curated or body wikilink, spelling variants of typed
/// and curated targets included (section 3, *Unlinked*).
fn wikilinked(corpus: &Corpus) -> HashSet<PagePair> {
    let mut variants: HashMap<String, BTreeSet<PageIx>> = by_name(corpus, norm);
    for (i, page) in corpus.pages.iter().enumerate() {
        // The loader's variant test also reads the whole id and the tail.
        for name in [&page.id, &page.resource_slug] {
            variants.entry(norm(name)).or_default().insert(i);
        }
    }
    let mut pairs = HashSet::new();
    let mut join = |source: PageIx, target: &Target, by_variant: bool| match target {
        Target::Page { page, .. } => {
            pairs.insert(page_pair(source, *page));
        }
        Target::Unresolved {
            name,
            cause: Cause::Variant,
        } if by_variant => {
            for &page in variants.get(&norm(name)).into_iter().flatten() {
                pairs.insert(page_pair(source, page));
            }
        }
        Target::Unresolved { .. } => {}
    };
    for link in &corpus.links {
        join(link.source, &link.target, true);
    }
    for (i, page) in corpus.pages.iter().enumerate() {
        for (links, by_variant) in [(&page.curated_links, true), (&page.body_links, false)] {
            for link in links {
                let target = corpus.resolver.resolve(&link.target, link.alias.as_deref());
                join(i, &target, by_variant);
            }
        }
    }
    pairs
}

/// For each page and each other page its frontmatter points to, the keys.
fn keys(corpus: &Corpus) -> HashMap<(PageIx, PageIx), BTreeSet<Key>> {
    let mut keys: HashMap<(PageIx, PageIx), BTreeSet<Key>> = HashMap::new();
    let typed = corpus.links.iter().filter_map(|l| {
        let target = l.target.page()?;
        Some((l.source, target, Key::Relation(l.relation)))
    });
    let curated = corpus.pages.iter().enumerate().flat_map(|(i, page)| {
        page.curated_links.iter().filter_map(move |w| {
            let target = corpus.resolver.resolve(&w.target, w.alias.as_deref());
            Some((i, target.page()?, Key::Links))
        })
    });
    for (source, target, key) in typed.chain(curated) {
        if source != target {
            keys.entry((source, target)).or_default().insert(key);
        }
    }
    keys
}

impl<'s> Ground<'s> {
    /// Collect what the exclusions need. `texts` are those of the same corpus.
    #[must_use]
    pub fn new(snapshot: &'s Snapshot, texts: &'s Texts) -> Self {
        let corpus = &snapshot.corpus;
        let mut root = vec![false; corpus.pages.len()];
        let mut unresolved_roots = 0;
        let roots = snapshot.vocabulary.scalars.get("domain");
        for name in roots.into_iter().flat_map(|domain| &domain.roots) {
            match corpus.resolver.resolve(link_name(name), None).page() {
                Some(page) => root[page] = true,
                None => unresolved_roots += 1,
            }
        }
        Self {
            corpus,
            texts,
            graph: LinkGraph::new(corpus),
            derivations: Derivations::new(corpus),
            equivalent: equivalents(snapshot),
            root,
            unresolved_roots,
            nested: nested_names(corpus),
            wikilinked: wikilinked(corpus),
            keys: keys(corpus),
        }
    }

    /// The unedited corpus.
    #[must_use]
    pub fn corpus(&self) -> &'s Corpus {
        self.corpus
    }

    /// The unedited texts.
    #[must_use]
    pub fn texts(&self) -> &'s Texts {
        self.texts
    }

    /// The unedited `Γ`.
    #[must_use]
    pub fn graph(&self) -> &LinkGraph {
        &self.graph
    }

    /// The search of exclusion 5.
    #[must_use]
    pub fn derivations(&self) -> &Derivations {
        &self.derivations
    }

    /// Domain roots of the vocabulary that are no public page.
    #[must_use]
    pub fn unresolved_roots(&self) -> usize {
        self.unresolved_roots
    }

    /// The frontmatter keys on `p` that point to `q`, sorted.
    #[must_use]
    pub fn keys(&self, p: PageIx, q: PageIx) -> Vec<Key> {
        self.keys
            .get(&(p, q))
            .map_or_else(Vec::new, |keys| keys.iter().copied().collect())
    }

    /// Whether two pages are unlinked: no edge, and no wikilink of any kind
    /// (section 3). A pair can be neither linked nor unlinked.
    #[must_use]
    pub fn unlinked(&self, p: PageIx, q: PageIx) -> bool {
        p != q && !self.graph.linked(p, q) && !self.wikilinked.contains(&page_pair(p, q))
    }

    /// Exclusions 1 to 3, which concern pages and names only.
    #[must_use]
    pub fn excluded_by_name(&self, p: PageIx, q: PageIx) -> Option<Exclusion> {
        if self.equivalent[p] || self.equivalent[q] {
            Some(Exclusion::Equivalent)
        } else if self.root[p] || self.root[q] {
            Some(Exclusion::DomainRoot)
        } else if self.nested.contains(&page_pair(p, q)) {
            Some(Exclusion::NestedName)
        } else {
            None
        }
    }

    /// The pairs of exclusion 3.
    pub fn nested_pairs(&self) -> impl Iterator<Item = (PageIx, PageIx)> + '_ {
        self.nested.iter().map(|&(a, b)| (a as PageIx, b as PageIx))
    }

    /// Whether a page falls under exclusion 1 or 2, which concern one page alone
    /// (section 8.3).
    #[must_use]
    pub fn page_excluded(&self, page: PageIx) -> bool {
        self.equivalent[page] || self.root[page]
    }

    /// The first exclusion of a linked pair, in the order of section 4.3.
    #[must_use]
    pub fn exclusion(&self, a: PageIx, b: PageIx) -> Option<Exclusion> {
        let over_half = |p: PageIx, q: PageIx| {
            let text = self.texts.page(p);
            text.loses_over_half(text.removed_by(&text.blocks(q)).len())
        };
        self.excluded_by_name(a, b).or_else(|| {
            if over_half(a, b) || over_half(b, a) {
                Some(Exclusion::OverHalf)
            } else if self
                .derivations
                .derivable(a, b, &[(a, b)], Rule::Registered)
            {
                Some(Exclusion::Derivable)
            } else {
                None
            }
        })
    }

    /// Apply section 4.3 to every linked pair.
    #[must_use]
    pub fn eligible(&self) -> Eligible {
        let outcomes: Vec<Result<EligiblePair, (PagePair, Exclusion)>> = self
            .graph
            .edges()
            .par_iter()
            .map(|&(a, b)| match self.exclusion(a, b) {
                Some(reason) => Err(((a, b), reason)),
                None => Ok(EligiblePair {
                    pages: (a, b),
                    wide: self.derivations.derivable(a, b, &[(a, b)], Rule::Wide),
                }),
            })
            .collect();
        let mut eligible = Eligible::default();
        for outcome in outcomes {
            match outcome {
                Ok(pair) => eligible.pairs.push(pair),
                Err(excluded) => eligible.excluded.push(excluded),
            }
        }
        eligible
    }
}
