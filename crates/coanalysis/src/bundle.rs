//! The candidate bundle that the server loads (ADR-2280 point 6,
//! `WIRING-PLAN.md` slice S3): questions about one snapshot, written as a
//! [`visionclaw_candidate::Bundle`].
//!
//! # Kinds
//!
//! * `missing-link` (c) and `open-chain` (e) come from a simple method of
//!   [`crate::methods`] over the unlinked pairs. Both propose a pair and no
//!   relation, so the relation is `unstated`.
//! * `unexpected-link` (d) comes from the rule in `unexpected.rs`: a recorded
//!   link that every simple method puts among the lowest.
//! * `missing-step` (b) comes from the rule in `step.rs`: a recorded link of a
//!   relation that chains, with a page of which one half is recorded and the
//!   other named in a text.
//! * `conflicting-evidence` (a) comes from the rule in `conflict.rs`: two recorded
//!   links that cannot both hold by the names of their relations.
//!
//! The candidate set and the rule of a kind that has one stand at the head of
//! its file. No rule reads meaning, and none claims a discovery.
//!
//! # One run, several kinds
//!
//! A run may ask for several kinds, with at most `K` candidates of each. A bundle
//! has one method (ADR-2280), so the header names all that took part, joined by
//! `+`: `KW+conflict-rule+step-rule+unexpected-rule`. The server replaces what the same name found before
//! and leaves the rest, so ask for the same kinds each time. A run of one kind
//! under the same method deletes what a run of the other found: `KW` for
//! `missing-link` and then `KW` for `open-chain`.
//!
//! # The candidate set of (c) and (e)
//!
//! All pairs of 9,900 pages are about 49 million, so not all are scored. Both
//! pages must be public, have a server name of their own, be unlinked
//! ([`Ground::unlinked`]) and pass exclusions 1 to 3 of `PROTOCOL.md` section
//! 4.3 (equivalents, domain roots, nested names). Of those:
//!
//! * `missing-link`: pairs that share a neighbour in `Γ`, or share a title or
//!   alias token held by at most [`TOKEN_BLOCK`] pages, or where one body names
//!   the other.
//! * `open-chain`: pairs that share a neighbour and are of two different
//!   domains. The middle is the shared neighbour with the fewest neighbours,
//!   then the first by name.
//!
//! A pair outside the set is never written, however a method would score it:
//! number of links and the two text methods in particular may have higher
//! scores there. Every method is ranked over the same set.
//!
//! # Order
//!
//! A method takes its pairs by score, highest first, and leaves out a score of
//! zero. Ties are broken by a SHA-256 of the seed and the two names, so the
//! seed decides among equals and the number of threads decides nothing.
//!
//! # What a finding says
//!
//! For (c) and (e), `simplest` is the first of NL, SN, NM, KW, TS, the run's own
//! method left out, that would itself have written the pair among its first `K`,
//! and the novelty is `D2` where the link follows by logic from recorded links
//! (exclusion 5), and unset otherwise. The files of the rules say what stands
//! there for them. The comparison is always `None`: it is a gain from blind
//! review, and there was none.
//!
//! # Page names
//!
//! A page is named as the server names it, by
//! [`page_name_from_repo_path`]. If two pages of the vault, public or not, get
//! one name, no candidate names either.

pub(crate) mod blind;
mod conflict;
pub(crate) mod pool;
mod statement;
mod step;
mod unexpected;
mod walk;

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::ops::Range;
use std::path::Path as FsPath;

use rayon::prelude::*;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;
use visionclaw_candidate::{
    Bundle, BundleCandidate, BundleError, ByteRange, CandidateError, Claim, CounterCode,
    CounterNote, DisproofCode, DisproofNote, Evidence, Excerpt, Finding, Kind, MethodRef, Novelty,
    PageName, PassageRef, Path, Question, RecordedLink, Relation, RelationName, RunHeader,
    Sha256Digest, SimplestMethod, Token,
};
use visionclaw_domain::vault::page_name_from_repo_path;

use crate::corpus::{PageIx, Pair, PairRelation, RelationIx, Snapshot};
use crate::eligible::{Ground, PagePair, Rule};
use crate::methods::{self, ItemView};
use crate::names::fold_tokens;
use crate::run::{crates_dir, LogLine, State, LOG_PATH, REGISTERED_SNAPSHOT, SYNTHETIC_MARK};
use crate::text::{Texts, SHORTEST_WORD};

/// A title or alias token held by more pages than this proposes no pair.
pub const TOKEN_BLOCK: usize = 50;
/// A shared neighbour with at least this many neighbours is a hub.
pub const HUB_DEGREE: usize = 100;
/// Most paths, and most pages of one counter-note, of a candidate.
const MOST_SHOWN: usize = 3;
/// The base path of the knowledge vault, as the server configures it.
const BASE: &str = "knowledge";

/// What to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The kinds, one or more.
    pub kinds: BTreeSet<Kind>,
    /// The simple method that selects missing links and open chains, as an index
    /// of [`methods::NAMES`]. `None` if neither is asked for: the other kinds
    /// have a rule each.
    pub method: Option<usize>,
    /// Most candidates to write of each kind, `K`.
    pub limit: u32,
    /// The seed, which breaks ties.
    pub seed: u64,
    /// The corpus is made up.
    pub synthetic: bool,
    /// The person says that this is the real corpus.
    pub real_corpus: bool,
}

const NEEDS_METHOD: &str = "missing links and open chains need a method that selects them";

/// The rule that finds a kind, as the run header names it, or `None` for the
/// kinds that a simple method selects.
fn rule_of(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::ConflictingEvidence => Some("conflict-rule"),
        Kind::MissingStep => Some("step-rule"),
        Kind::UnexpectedLink => Some("unexpected-rule"),
        Kind::MissingLink | Kind::OpenChain => None,
    }
}

impl Request {
    /// What the run header calls the method: the simple method, if there is one,
    /// and the rule of each other kind, joined by `+` in the order of the kinds.
    fn method_name(&self) -> Result<String, MakeError> {
        let rules: Vec<&str> = self.kinds.iter().filter_map(|&k| rule_of(k)).collect();
        let selects = rules.len() < self.kinds.len();
        let simple = match self.method.map(|method| methods::NAMES.get(method)) {
            Some(None) => return Err(MakeError::Request("no such method")),
            Some(Some(_)) if !selects => {
                return Err(MakeError::Request(
                    "a method selects only missing links and open chains; \
                     the other kinds have a rule each",
                ));
            }
            None if selects => {
                return Err(MakeError::Request(NEEDS_METHOD));
            }
            Some(simple) => simple.copied(),
            None => None,
        };
        let names: Vec<&str> = simple.into_iter().chain(rules).collect();
        if names.is_empty() {
            return Err(MakeError::Request("no kind is asked for"));
        }
        Ok(names.join("+"))
    }
}

/// Where each simple method ranks one written candidate among those of its kind,
/// from 1, in the order of [`methods::NAMES`]; `None` where the method does not
/// find it. The bundle has no field for this, so it is returned beside it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Ranks {
    /// The digest of the question.
    pub question: Sha256Digest,
    /// The five positions.
    pub ranks: [Option<usize>; 5],
}

/// How many there were of one kind, before the limit `K`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Count {
    /// The kind.
    pub kind: Kind,
    /// The size of its candidate set.
    pub considered: usize,
    /// How many of them its method finds.
    pub found: usize,
}

/// A bundle and what was not put in it.
#[derive(Debug)]
pub struct Made {
    /// The bundle.
    pub bundle: Bundle,
    /// The ranks of its candidates, sorted by question digest.
    pub ranks: Vec<Ranks>,
    /// The counts of each kind, in the order of the kinds.
    pub counts: Vec<Count>,
}

/// Why no bundle was made. No message names a page.
#[derive(Debug)]
#[non_exhaustive]
pub enum MakeError {
    /// A safety rail.
    Refused(&'static str),
    /// The request cannot be met.
    Request(&'static str),
    /// The snapshot does not load.
    Load(String),
    /// A part of a candidate is not valid.
    Part(CandidateError),
    /// The bundle is not valid.
    Bundle(BundleError),
    /// A score is not a number.
    Stats(crate::stats::Error),
}

impl fmt::Display for MakeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Request(why) => f.write_str(why),
            Self::Load(e) => write!(f, "the snapshot does not load: {e}"),
            Self::Part(e) => e.fmt(f),
            Self::Bundle(e) => e.fmt(f),
            Self::Stats(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for MakeError {}

impl From<CandidateError> for MakeError {
    fn from(e: CandidateError) -> Self {
        Self::Part(e)
    }
}

impl From<BundleError> for MakeError {
    fn from(e: BundleError) -> Self {
        Self::Bundle(e)
    }
}

impl From<crate::stats::Error> for MakeError {
    fn from(e: crate::stats::Error) -> Self {
        Self::Stats(e)
    }
}

/// A claim in words, from text in any Unicode form: NFC here, then the shared
/// crate's rule. The same words give the same claim however they were typed.
///
/// # Errors
/// [`CandidateError::EmptyClaim`] if there is nothing but white space.
pub fn text_claim(text: &str) -> Result<Claim, CandidateError> {
    Claim::text_from_nfc(&text.nfc().collect::<String>())
}

/// The rails that keep a bundle from touching pairs of the real corpus before
/// the registered run. `log` is the run log, if there is one.
fn guard(
    digest: &str,
    marked: bool,
    request: &Request,
    log: Option<&str>,
) -> Result<(), MakeError> {
    let refuse = |why| Err(MakeError::Refused(why));
    if request.synthetic {
        if request.real_corpus {
            return refuse("a corpus is synthetic or real, not both");
        }
        if digest == REGISTERED_SNAPSHOT {
            return refuse("this is the registered real snapshot, which is not synthetic");
        }
        if !marked {
            return refuse("--synthetic needs a vault that holds the file SYNTHETIC");
        }
        return Ok(());
    }
    if !request.real_corpus {
        return refuse(
            "without --synthetic the corpus counts as real, \
             and needs --i-know-this-is-the-real-corpus",
        );
    }
    // Any other real snapshot shares most pairs with the registered one, so the
    // same line is asked for, whatever this digest is.
    let complete = log
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<LogLine>(line).ok())
        .any(|line| line.snapshot == REGISTERED_SNAPSHOT && line.state == State::Complete);
    if complete {
        Ok(())
    } else {
        refuse("the run log has no `complete` line for the registered snapshot")
    }
}

/// Load the snapshot at `root`, apply the rails and make the bundle.
///
/// # Errors
/// [`MakeError`].
pub fn make(root: &FsPath, request: &Request) -> Result<Made, MakeError> {
    request.method_name()?;
    if request.limit == 0 {
        return Err(MakeError::Request("K must be at least 1"));
    }
    let snapshot = Snapshot::load(root).map_err(|e| MakeError::Load(e.to_string()))?;
    let log = crates_dir()
        .parent()
        .and_then(|repository| std::fs::read_to_string(repository.join(LOG_PATH)).ok());
    guard(
        &snapshot.input_digest,
        root.join(SYNTHETIC_MARK).is_file(),
        request,
        log.as_deref(),
    )?;
    build(&snapshot, request)
}

/// The server's name and the file's bytes, for each public page that may be
/// named.
struct Named<'s> {
    name: Option<PageName>,
    source: &'s str,
    /// Where the body starts in the file.
    body_at: Option<usize>,
}

/// The server's name of the file at `rel_path` in the knowledge vault.
fn server_name(rel_path: &FsPath) -> Option<String> {
    let path = format!("{BASE}/{}", rel_path.to_string_lossy().replace('\\', "/"));
    page_name_from_repo_path(&path, &[BASE.to_owned()])
}

fn named(snapshot: &Snapshot) -> Vec<Named<'_>> {
    let mut holders: HashMap<String, u32> = HashMap::new();
    for page in &snapshot.vault.pages {
        if let Some(name) = server_name(&page.rel_path) {
            *holders.entry(name).or_default() += 1;
        }
    }
    let by_id: HashMap<&str, &vault_core::Page> = snapshot
        .vault
        .pages
        .iter()
        .map(|page| (page.id.as_str(), page))
        .collect();
    snapshot
        .corpus
        .pages
        .iter()
        .map(|record| {
            let page = by_id[record.id.as_str()];
            let name = server_name(&page.rel_path)
                .filter(|name| holders[name] == 1)
                .and_then(|name| PageName::new(name).ok());
            let source: &str = &page.source;
            Named {
                name,
                source,
                body_at: source
                    .ends_with(&record.body)
                    .then(|| source.len() - record.body.len()),
            }
        })
        .collect()
}

/// What the methods read, for every public page: the unedited corpus, with the
/// word counts of [`crate::view::Views`].
struct Counts {
    neighbours: Vec<Vec<u32>>,
    text: Vec<Vec<String>>,
    distinct: Vec<BTreeSet<String>>,
    title_tokens: Vec<Vec<String>>,
    pages_with: HashMap<String, u32>,
    total: u64,
}

impl Counts {
    fn new(snapshot: &Snapshot, texts: &Texts, ground: &Ground<'_>) -> Self {
        let pages = &snapshot.corpus.pages;
        let text: Vec<Vec<String>> = (0..pages.len())
            .into_par_iter()
            .map(|page| {
                let body = texts.page(page);
                let mut words: Vec<String> = (0..body.units().len())
                    .flat_map(|unit| body.words(unit).iter().cloned())
                    .collect();
                // Any order will do, and sorted input is quick to sort again.
                words.sort_unstable();
                words
            })
            .collect();
        let distinct: Vec<BTreeSet<String>> = text
            .par_iter()
            .map(|words| words.iter().cloned().collect())
            .collect();
        let mut pages_with: HashMap<String, u32> = HashMap::new();
        for word in distinct.iter().flatten() {
            *pages_with.entry(word.clone()).or_default() += 1;
        }
        let title_tokens = pages
            .par_iter()
            .map(|page| {
                let mut tokens: Vec<String> = std::iter::once(&page.title)
                    .chain(&page.aliases)
                    .flat_map(|name| fold_tokens(name))
                    .filter(|t| t.len() >= SHORTEST_WORD)
                    .collect();
                tokens.sort_unstable();
                tokens.dedup();
                tokens
            })
            .collect();
        Self {
            neighbours: (0..pages.len())
                .map(|p| {
                    let of = ground.graph().neighbours(p).iter();
                    of.map(|&q| q as u32).collect()
                })
                .collect(),
            total: text.iter().map(|t| t.len() as u64).sum(),
            text,
            distinct,
            title_tokens,
            pages_with,
        }
    }
}

/// What the five methods score one pair, in the order of [`methods::NAMES`].
type Scores = [crate::stats::Score; 5];

/// The two pages of one pair, as a method sees them. If they are linked, the link
/// is left out: neither counts as a neighbour of the other. `df` and `avgdl` are those
/// of the unedited bodies, whatever text of the two pages is shown.
struct PairView<'a> {
    counts: &'a Counts,
    pair: [PageIx; 2],
    neighbours: [&'a [u32]; 2],
    text: [Cow<'a, [String]>; 2],
    /// Whether the text of each page names the other.
    names: [bool; 2],
}

impl<'a> PairView<'a> {
    /// The pages as they are, also where one names the other.
    fn unedited(counts: &'a Counts, texts: &Texts, pair: [PageIx; 2]) -> Self {
        let [p, q] = pair;
        Self {
            counts,
            pair,
            neighbours: pair.map(|page| counts.neighbours[page].as_slice()),
            text: pair.map(|page| Cow::Borrowed(counts.text[page].as_slice())),
            names: [(p, q), (q, p)].map(|(page, other)| !texts.page(page).naming(other).is_empty()),
        }
    }

    fn end(&self, p: u32) -> usize {
        usize::from(self.pair[0] != p as PageIx)
    }

    fn scores(&self) -> Result<Scores, crate::stats::Error> {
        let [p, q] = self.pair;
        methods::score_all(self, p as u32, q as u32)
    }
}

impl ItemView for PairView<'_> {
    fn degree(&self, p: u32) -> u32 {
        let end = self.end(p);
        let own = self.neighbours[end];
        let other = self.pair[1 - end] as u32;
        own.len() as u32 - u32::from(own.binary_search(&other).is_ok())
    }

    // Holds the other page if they are linked. That page is never a shared
    // neighbour, as no page is its own.
    fn neighbours(&self, p: u32) -> &[u32] {
        self.neighbours[self.end(p)]
    }

    fn text(&self, p: u32) -> &[String] {
        &self.text[self.end(p)]
    }

    fn title_tokens(&self, p: u32) -> &[String] {
        &self.counts.title_tokens[p as usize]
    }

    fn doc_freq(&self, token: &str) -> u32 {
        let all = self.counts.pages_with.get(token).copied().unwrap_or(0);
        let own = self.pair.iter();
        all - own
            .filter(|&&page| self.counts.distinct[page].contains(token))
            .count() as u32
    }

    fn avgdl(&self) -> f64 {
        let own: usize = self.pair.iter().map(|&p| self.counts.text[p].len()).sum();
        match self.pages_counted() {
            0 => 0.0,
            pages => (self.counts.total - own as u64) as f64 / f64::from(pages),
        }
    }

    fn pages_counted(&self) -> u32 {
        (self.counts.text.len() - 2) as u32
    }

    fn names_other(&self, p: u32) -> bool {
        self.names[self.end(p)]
    }
}

/// The corpus as the selection needs it.
struct Work<'s> {
    snapshot: &'s Snapshot,
    texts: &'s Texts,
    ground: &'s Ground<'s>,
    named: Vec<Named<'s>>,
    counts: Counts,
}

impl<'s> Work<'s> {
    fn new(snapshot: &'s Snapshot, texts: &'s Texts, ground: &'s Ground<'s>) -> Self {
        Self {
            snapshot,
            texts,
            ground,
            named: named(snapshot),
            counts: Counts::new(snapshot, texts, ground),
        }
    }

    /// The scores of each pair by every simple method.
    fn scores(&self, pairs: &[[PageIx; 2]]) -> Result<Vec<Scores>, crate::stats::Error> {
        let (counts, texts) = (&self.counts, self.texts);
        pairs
            .par_iter()
            .map(|&pair| PairView::unedited(counts, texts, pair).scores())
            .collect()
    }

    /// The seeded tie of each pair, by the names of its pages.
    fn ties(&self, seed: u64, pairs: &[[PageIx; 2]]) -> Vec<u64> {
        pairs
            .par_iter()
            .map(|&[p, q]| tie(seed, self.name(p).as_str(), self.name(q).as_str()))
            .collect()
    }

    /// Shared neighbours that may be named, fewest neighbours first, then by
    /// name.
    fn shared(&self, p: PageIx, q: PageIx) -> Vec<PageIx> {
        let graph = self.ground.graph();
        let mut shared: Vec<PageIx> = graph
            .neighbours(p)
            .iter()
            .copied()
            .filter(|&b| graph.linked(q, b) && self.named[b].name.is_some())
            .collect();
        shared.sort_by_key(|&b| (graph.degree(b), self.named[b].name.clone()));
        shared
    }

    /// The candidate set of the module's head, as `(p, q)` with `p < q`, sorted.
    fn pairs(&self, kind: Kind) -> Vec<[PageIx; 2]> {
        let chain = kind == Kind::OpenChain;
        self.pairs_over(&self.counts.neighbours, chain, !chain, &HashSet::new())
    }

    /// The candidate set over the given neighbours of each page. `chain` asks for open
    /// chains; `by_naming` adds pairs of which one body names the other; the pairs of
    /// `hidden` count as unlinked.
    fn pairs_over(
        &self,
        neighbours: &[Vec<u32>],
        chain: bool,
        by_naming: bool,
        hidden: &HashSet<PagePair>,
    ) -> Vec<[PageIx; 2]> {
        let pages = &self.snapshot.corpus.pages;
        let mut blocks: HashMap<&str, Vec<PageIx>> = HashMap::new();
        let tokens: Vec<BTreeSet<String>> = pages
            .iter()
            .map(|page| {
                let names = std::iter::once(&page.title).chain(&page.aliases);
                names
                    .flat_map(|name| fold_tokens(name))
                    .filter(|t| t.len() >= SHORTEST_WORD)
                    .collect()
            })
            .collect();
        for (page, of) in tokens.iter().enumerate() {
            for token in of {
                blocks.entry(token).or_default().push(page);
            }
        }
        // Pages that each page's body names, or is named by.
        let mut naming: Vec<Vec<PageIx>> = vec![Vec::new(); pages.len()];
        if by_naming {
            let names: Vec<Vec<PageIx>> = (0..pages.len())
                .into_par_iter()
                .map(|p| {
                    let text = self.texts.page(p);
                    let all = 0..pages.len();
                    all.filter(|&q| !text.naming(q).is_empty()).collect()
                })
                .collect();
            for (p, named) in names.into_iter().enumerate() {
                for q in named {
                    naming[p.min(q)].push(p.max(q));
                }
            }
        }
        (0..pages.len())
            .into_par_iter()
            .flat_map_iter(|p| {
                let mut others = BTreeSet::new();
                if self.named[p].name.is_some() {
                    for &b in &neighbours[p] {
                        let two = neighbours[b as usize].iter().map(|&q| q as PageIx);
                        if chain {
                            // The middle is named in the question.
                            if self.named[b as usize].name.is_some() {
                                others.extend(two.filter(|&q| q > p));
                            }
                        } else {
                            others.extend(two.filter(|&q| q > p));
                        }
                    }
                    if !chain {
                        others.extend(naming[p].iter().copied());
                        for token in &tokens[p] {
                            let block = &blocks[token.as_str()];
                            if block.len() <= TOKEN_BLOCK {
                                others.extend(block.iter().copied().filter(|&q| q > p));
                            }
                        }
                    }
                }
                others
                    .into_iter()
                    .filter(move |&q| {
                        self.named[q].name.is_some()
                            && (self.ground.unlinked(p, q) || hidden.contains(&(p, q)))
                            && self.ground.excluded_by_name(p, q).is_none()
                            && (!chain
                                || matches!(
                                    (&pages[p].domain, &pages[q].domain),
                                    (Some(a), Some(c)) if a != c
                                ))
                    })
                    .map(move |q| [p, q])
            })
            .collect()
    }

    fn name(&self, page: PageIx) -> PageName {
        let name = self.named[page].name.clone();
        name.expect("only pages with a name of their own are chosen")
    }

    /// The recorded link between two pages of `Γ`, as the pair holds it.
    fn link(&self, p: PageIx, q: PageIx) -> Result<Option<RecordedLink>, CandidateError> {
        let corpus = &self.snapshot.corpus;
        let ends = (p.min(q), p.max(q));
        let Ok(at) = corpus.pairs.binary_search_by_key(&ends, |x| (x.a, x.b)) else {
            return Ok(None);
        };
        let pair = &corpus.pairs[at];
        let relation = pair
            .relations
            .iter()
            .find(|r| corpus.relations[r.relation].key != "same-as");
        relation
            .map(|r| {
                let (from, to) = ends_of(pair, *r);
                self.recorded(from, r.relation, to)
            })
            .transpose()
    }

    /// The link `from` – `relation` – `to` as a path writes it.
    fn recorded(
        &self,
        from: PageIx,
        relation: RelationIx,
        to: PageIx,
    ) -> Result<RecordedLink, CandidateError> {
        let key = self.snapshot.corpus.relations[relation].key.as_str();
        Ok(RecordedLink {
            from: self.name(from),
            relation: RelationName::new(key)?,
            to: self.name(to),
        })
    }

    /// The first unit of `from` that names `to`, as a reference.
    fn passage(&self, from: PageIx, to: PageIx) -> Option<PassageRef> {
        let text = self.texts.page(from);
        let unit = &text.units()[text.naming(to).first()?.unit];
        let at = self.named[from].body_at?;
        self.excerpt(from, at + unit.range.start..at + unit.range.end)
    }

    /// These bytes of the file of `page`, as a reference.
    fn excerpt(&self, page: PageIx, bytes: Range<usize>) -> Option<PassageRef> {
        let page = &self.named[page];
        let range = ByteRange::new(
            u32::try_from(bytes.start).ok()?,
            u32::try_from(bytes.end).ok()?,
        )
        .ok()?;
        Some(PassageRef::Page {
            page: page.name.clone()?,
            excerpt: Excerpt::of(page.source.as_bytes(), range)?,
        })
    }

    /// Whether two pages rest on one source, each on no other.
    fn share_only_source(&self, a: PageIx, c: PageIx) -> bool {
        self.only_source(a)
            .is_some_and(|source| self.only_source(c) == Some(source))
    }

    /// A note about these pages.
    fn note(&self, code: CounterCode, pages: &[PageIx]) -> CounterNote {
        CounterNote {
            code,
            pages: pages.iter().map(|&x| self.name(x)).collect(),
        }
    }

    /// What the code can state against a link between two pages: that only hubs
    /// join them, and that both rest on one source.
    fn against(&self, a: PageIx, c: PageIx, shared: &[PageIx]) -> Vec<CounterNote> {
        let graph = self.ground.graph();
        let mut counter = Vec::new();
        if !shared.is_empty() && shared.iter().all(|&b| graph.degree(b) >= HUB_DEGREE) {
            let hubs = &shared[..shared.len().min(MOST_SHOWN)];
            counter.push(self.note(CounterCode::JoinedByHubs, hubs));
        }
        if self.share_only_source(a, c) {
            counter.push(self.note(CounterCode::OneSource, &[a, c]));
        }
        counter
    }

    /// The one source that a page rests on, if it has exactly one.
    fn only_source(&self, page: PageIx) -> Option<&str> {
        match self.snapshot.corpus.pages[page].sources.as_slice() {
            [one] => one.resource.as_deref(),
            _ => None,
        }
    }

    fn candidate(
        &self,
        kind: Kind,
        [p, q]: [PageIx; 2],
    ) -> Result<(Question, Evidence), CandidateError> {
        // The ends in the order of the question: by the bytes of their names.
        let (a, c) = if self.name(p) <= self.name(q) {
            (p, q)
        } else {
            (q, p)
        };
        let shared = self.shared(a, c);
        let (question, middles, passages): (_, &[PageIx], Vec<(PageIx, PageIx)>) = if kind
            == Kind::OpenChain
        {
            let b = shared[0];
            let question =
                Question::open_chain(self.name(a), self.name(b), self.name(c), Relation::Unstated)?;
            (question, &shared[..1], vec![(a, b), (c, b)])
        } else {
            let question = Question::missing_link(self.name(a), self.name(c), Relation::Unstated)?;
            let middles = &shared[..shared.len().min(MOST_SHOWN)];
            (question, middles, vec![(a, c), (c, a)])
        };
        let mut paths = Vec::new();
        for &b in middles {
            if let (Some(first), Some(second)) = (self.link(a, b)?, self.link(b, c)?) {
                paths.push(Path::new(vec![first, second])?);
            }
        }
        let evidence = Evidence {
            paths,
            passages_for: passages
                .into_iter()
                .filter_map(|(from, to)| self.passage(from, to))
                .collect(),
            passages_against: Vec::new(),
            counter: self.against(a, c, &shared),
            disproof: vec![DisproofNote {
                code: DisproofCode::SourceDenies,
                pages: vec![self.name(a), self.name(c)],
            }],
        };
        Ok((question, evidence))
    }
}

/// The ends of one relation of a pair: from, to.
fn ends_of(pair: &Pair, relation: PairRelation) -> (PageIx, PageIx) {
    if relation.forward {
        (pair.a, pair.b)
    } else {
        (pair.b, pair.a)
    }
}

/// Where a pair stands in one method's order: highest score, then the seeded
/// tie, then the pair itself.
type Place<S = crate::stats::Score> = (Reverse<S>, u64, usize);

fn tie(seed: u64, first: &str, second: &str) -> u64 {
    let mut hasher = Sha256::new();
    hasher.update(b"coanalysis-bundle-tie\0");
    hasher.update(seed.to_le_bytes());
    hasher.update(first.as_bytes());
    hasher.update([0]);
    hasher.update(second.as_bytes());
    let digest = hasher.finalize();
    u64::from_be_bytes(digest[..8].try_into().expect("eight of 32 bytes"))
}

/// The pairs a method scores above zero, in its order.
fn order(scores: &[Scores], ties: &[u64], method: usize) -> Vec<Place> {
    let found = |s: &Scores| (s[method].value() > 0.0).then_some(s[method]);
    order_by(scores.iter().map(found), ties)
}

/// The pairs that have a score, highest first, ties by `ties` and then by place.
fn order_by<S: Ord + Send>(scores: impl Iterator<Item = Option<S>>, ties: &[u64]) -> Vec<Place<S>> {
    let mut order: Vec<Place<S>> = scores
        .zip(ties)
        .enumerate()
        .filter_map(|(at, (score, &tie))| Some((Reverse(score?), tie, at)))
        .collect();
    order.par_sort_unstable();
    order
}

/// One candidate, before the run's method is written beside it.
struct Draft {
    question: Question,
    evidence: Evidence,
    score: f64,
    /// The simplest other method that also finds it.
    simplest: Option<MethodRef>,
    novelty: Option<Novelty>,
    ranks: [Option<usize>; 5],
}

/// What was found of one kind.
struct Found {
    drafts: Vec<Draft>,
    considered: usize,
    found: usize,
}

/// A simple method, or a rule, of this version of the crate.
fn method_ref(name: &str) -> Result<MethodRef, CandidateError> {
    Ok(MethodRef {
        name: Token::new(name)?,
        version: Token::new(env!("CARGO_PKG_VERSION"))?,
    })
}

/// The first simple method, `own` left out, that ranks a candidate among its
/// first `limit`.
fn simplest(
    ranks: &[Option<usize>; 5],
    own: Option<usize>,
    limit: usize,
) -> Result<Option<MethodRef>, CandidateError> {
    (0..methods::NAMES.len())
        .find(|&m| Some(m) != own && ranks[m].is_some_and(|r| r <= limit))
        .map(|m| method_ref(methods::NAMES[m]))
        .transpose()
}

/// For each chosen place of `scores`, its rank in the order of every method.
fn ranks_of(scores: &[Scores], ties: &[u64], chosen: &[usize]) -> Vec<[Option<usize>; 5]> {
    let mut ranks = vec![[None; 5]; chosen.len()];
    for method in 0..methods::NAMES.len() {
        let order = order(scores, ties, method);
        for (&at, rank) in chosen.iter().zip(&mut ranks) {
            rank[method] = order
                .binary_search(&(Reverse(scores[at][method]), ties[at], at))
                .ok()
                .map(|place| place + 1);
        }
    }
    ranks
}

/// The kinds (c) and (e): the unlinked pairs that a simple method ranks first.
fn unlinked(
    work: &Work<'_>,
    kind: Kind,
    method: usize,
    request: &Request,
) -> Result<Found, MakeError> {
    let pairs = work.pairs(kind);
    let scores = work.scores(&pairs)?;
    let ties = work.ties(request.seed, &pairs);
    let limit = request.limit as usize;
    let own = order(&scores, &ties, method);
    let chosen: Vec<usize> = own.iter().take(limit).map(|&(_, _, at)| at).collect();
    let ranks = ranks_of(&scores, &ties, &chosen);
    let mut drafts = Vec::with_capacity(chosen.len());
    for (&at, ranks) in chosen.iter().zip(ranks) {
        let [p, q] = pairs[at];
        let (question, evidence) = work.candidate(kind, pairs[at])?;
        let derivable = work
            .ground
            .derivations()
            .derivable(p, q, &[], Rule::Registered);
        drafts.push(Draft {
            question,
            evidence,
            score: scores[at][method].value(),
            simplest: simplest(&ranks, Some(method), limit)?,
            novelty: derivable.then_some(Novelty::D2),
            ranks,
        });
    }
    Ok(Found {
        drafts,
        considered: pairs.len(),
        found: own.len(),
    })
}

fn build(snapshot: &Snapshot, request: &Request) -> Result<Made, MakeError> {
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(snapshot, &texts);
    let work = Work::new(snapshot, &texts, &ground);

    let mut candidates = Vec::new();
    let mut beside = Vec::new();
    let mut counts = Vec::new();
    for &kind in &request.kinds {
        let found = match kind {
            Kind::ConflictingEvidence => conflict::find(&work, request)?,
            Kind::MissingStep => step::find(&work, request)?,
            Kind::UnexpectedLink => unexpected::find(&work, request)?,
            Kind::MissingLink | Kind::OpenChain => {
                let method = request.method.ok_or(MakeError::Request(NEEDS_METHOD))?;
                unlinked(&work, kind, method, request)?
            }
        };
        counts.push(Count {
            kind,
            considered: found.considered,
            found: found.found,
        });
        for draft in found.drafts {
            beside.push(Ranks {
                question: draft.question.digest(),
                ranks: draft.ranks,
            });
            candidates.push(BundleCandidate {
                question: draft.question,
                evidence: draft.evidence,
                finding: Finding {
                    score: draft.score,
                    simplest: draft
                        .simplest
                        .map_or(SimplestMethod::NoneFindsIt, |method| {
                            SimplestMethod::Found { method }
                        }),
                    comparison: None,
                    novelty: draft.novelty,
                },
            });
        }
    }
    beside.sort_by_key(|r| r.question);

    let digests: BTreeMap<PageName, Sha256Digest> = work
        .named
        .iter()
        .filter_map(|page| Some((page.name.clone()?, Sha256Digest::of(page.source.as_bytes()))))
        .collect();
    let run = RunHeader {
        generation: Token::new(snapshot.input_digest.as_str())?,
        synthetic: request.synthetic,
        method: method_ref(&request.method_name()?)?,
        seed: request.seed,
        source_digest: crate::SOURCE_DIGEST.parse()?,
    };
    Ok(Made {
        bundle: Bundle::new(run, candidates, &digests)?,
        ranks: beside,
        counts,
    })
}

#[cfg(test)]
mod tests;
