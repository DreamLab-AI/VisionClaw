//! The candidate bundle that the server loads (ADR-2280 point 6,
//! `WIRING-PLAN.md` slice S3): the simple methods of [`crate::methods`] over
//! the unlinked pairs of one snapshot, written as a
//! [`visionclaw_candidate::Bundle`].
//!
//! # Kinds
//!
//! * `missing-link` (c) and `open-chain` (e). Both propose a pair and no
//!   relation, so the relation is `unstated`.
//! * `unexpected-link` (d) is not built: it asks about a *recorded* link, this
//!   command scores unlinked pairs only, and no rule says what is unexpected.
//! * (a) and (b) need methods that do not exist here.
//!
//! # The candidate set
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
//! `simplest` is the first of NL, SN, NM, KW, TS, the run's own method left
//! out, that would itself have written the pair among its first `K`. The
//! comparison is `None`: it is a gain from blind review, and there was none. The
//! novelty is `D2` where the link follows by logic from recorded links
//! (exclusion 5), and unset otherwise.
//!
//! # Page names
//!
//! A page is named as the server names it, by
//! [`page_name_from_repo_path`]. If two pages of the vault, public or not, get
//! one name, no candidate names either.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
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

use crate::corpus::{PageIx, Snapshot};
use crate::eligible::{Ground, Rule};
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    /// The method that selects, as an index of [`methods::NAMES`].
    pub method: usize,
    /// [`Kind::MissingLink`] or [`Kind::OpenChain`].
    pub kind: Kind,
    /// Most candidates to write, `K`.
    pub limit: u32,
    /// The seed, which breaks ties.
    pub seed: u64,
    /// The corpus is made up.
    pub synthetic: bool,
    /// The person says that this is the real corpus.
    pub real_corpus: bool,
}

/// Where each method ranks one written candidate, from 1, in the order of
/// [`methods::NAMES`]; `None` where the method scores it zero. The bundle has no
/// field for this, so it is returned beside it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Ranks {
    /// The digest of the question.
    pub question: Sha256Digest,
    /// The five positions.
    pub ranks: [Option<usize>; 5],
}

/// A bundle and what was not put in it.
#[derive(Debug)]
pub struct Made {
    /// The bundle.
    pub bundle: Bundle,
    /// The ranks of its candidates, sorted by question digest.
    pub ranks: Vec<Ranks>,
    /// Pairs that were scored.
    pub scored: usize,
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
    if request.method >= methods::NAMES.len() {
        return Err(MakeError::Request("no such method"));
    }
    if !matches!(request.kind, Kind::MissingLink | Kind::OpenChain) {
        return Err(MakeError::Request(
            "only the kinds missing-link and open-chain are built",
        ));
    }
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

/// The two pages of one unlinked pair, as a method sees them.
struct PairView<'a> {
    counts: &'a Counts,
    texts: &'a Texts,
    pair: [PageIx; 2],
}

impl PairView<'_> {
    fn scores(&self) -> Result<[crate::stats::Score; 5], crate::stats::Error> {
        let [p, q] = self.pair;
        methods::score_all(self, p as u32, q as u32)
    }
}

impl ItemView for PairView<'_> {
    fn degree(&self, p: u32) -> u32 {
        self.counts.neighbours[p as usize].len() as u32
    }

    fn neighbours(&self, p: u32) -> &[u32] {
        &self.counts.neighbours[p as usize]
    }

    fn text(&self, p: u32) -> &[String] {
        &self.counts.text[p as usize]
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
        let p = p as usize;
        let other = self.pair[usize::from(self.pair[0] == p)];
        !self.texts.page(p).naming(other).is_empty()
    }
}

/// The corpus as the selection needs it.
struct Work<'s> {
    snapshot: &'s Snapshot,
    texts: &'s Texts,
    ground: &'s Ground<'s>,
    named: Vec<Named<'s>>,
}

impl Work<'_> {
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
        let pages = &self.snapshot.corpus.pages;
        let graph = self.ground.graph();
        let chain = kind == Kind::OpenChain;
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
        if !chain {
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
                    for &b in graph.neighbours(p) {
                        let two = graph.neighbours(b).iter().copied();
                        if chain {
                            // The middle is named in the question.
                            if self.named[b].name.is_some() {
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
                            && self.ground.unlinked(p, q)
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
                let (from, to) = if r.forward {
                    (pair.a, pair.b)
                } else {
                    (pair.b, pair.a)
                };
                Ok(RecordedLink {
                    from: self.name(from),
                    relation: RelationName::new(corpus.relations[r.relation].key.as_str())?,
                    to: self.name(to),
                })
            })
            .transpose()
    }

    /// The first unit of `from` that names `to`, as a reference.
    fn passage(&self, from: PageIx, to: PageIx) -> Option<PassageRef> {
        let text = self.texts.page(from);
        let unit = &text.units()[text.naming(to).first()?.unit];
        let page = &self.named[from];
        let at = page.body_at?;
        let range = ByteRange::new(
            u32::try_from(at + unit.range.start).ok()?,
            u32::try_from(at + unit.range.end).ok()?,
        )
        .ok()?;
        Some(PassageRef::Page {
            page: page.name.clone()?,
            excerpt: Excerpt::of(page.source.as_bytes(), range)?,
        })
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
        let graph = self.ground.graph();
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
        let note = |code, pages: &[PageIx]| CounterNote {
            code,
            pages: pages.iter().map(|&x| self.name(x)).collect(),
        };
        let mut counter = Vec::new();
        if !shared.is_empty() && shared.iter().all(|&b| graph.degree(b) >= HUB_DEGREE) {
            let hubs = &shared[..shared.len().min(MOST_SHOWN)];
            counter.push(note(CounterCode::JoinedByHubs, hubs));
        }
        if self
            .only_source(a)
            .is_some_and(|source| self.only_source(c) == Some(source))
        {
            counter.push(note(CounterCode::OneSource, &[a, c]));
        }
        let evidence = Evidence {
            paths,
            passages_for: passages
                .into_iter()
                .filter_map(|(from, to)| self.passage(from, to))
                .collect(),
            passages_against: Vec::new(),
            counter,
            disproof: vec![DisproofNote {
                code: DisproofCode::SourceDenies,
                pages: vec![self.name(a), self.name(c)],
            }],
        };
        Ok((question, evidence))
    }
}

/// Where a pair stands in one method's order: highest score, then the seeded
/// tie, then the pair itself.
type Place = (Reverse<crate::stats::Score>, u64, usize);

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
fn order(scores: &[[crate::stats::Score; 5]], ties: &[u64], method: usize) -> Vec<Place> {
    let mut order: Vec<Place> = scores
        .iter()
        .zip(ties)
        .enumerate()
        .filter(|(_, (s, _))| s[method].value() > 0.0)
        .map(|(at, (s, &tie))| (Reverse(s[method]), tie, at))
        .collect();
    order.par_sort_unstable();
    order
}

fn build(snapshot: &Snapshot, request: &Request) -> Result<Made, MakeError> {
    let texts = Texts::new(&snapshot.corpus);
    let ground = Ground::new(snapshot, &texts);
    let work = Work {
        snapshot,
        texts: &texts,
        ground: &ground,
        named: named(snapshot),
    };
    let pairs = work.pairs(request.kind);
    let counts = Counts::new(snapshot, &texts, &ground);
    let scores = pairs
        .par_iter()
        .map(|&pair| {
            PairView {
                counts: &counts,
                texts: &texts,
                pair,
            }
            .scores()
        })
        .collect::<Result<Vec<_>, _>>()?;
    let ties: Vec<u64> = pairs
        .par_iter()
        .map(|&[p, q]| tie(request.seed, work.name(p).as_str(), work.name(q).as_str()))
        .collect();

    let limit = request.limit as usize;
    let own = order(&scores, &ties, request.method);
    let chosen: Vec<usize> = own.iter().take(limit).map(|&(_, _, at)| at).collect();
    let mut ranks = vec![[None; 5]; chosen.len()];
    for method in 0..methods::NAMES.len() {
        let order = order(&scores, &ties, method);
        for (&at, rank) in chosen.iter().zip(&mut ranks) {
            rank[method] = order
                .binary_search(&(Reverse(scores[at][method]), ties[at], at))
                .ok()
                .map(|place| place + 1);
        }
    }

    let version = Token::new(env!("CARGO_PKG_VERSION"))?;
    let method_ref = |method: usize| -> Result<MethodRef, CandidateError> {
        Ok(MethodRef {
            name: Token::new(methods::NAMES[method])?,
            version: version.clone(),
        })
    };
    let mut candidates = Vec::with_capacity(chosen.len());
    let mut beside = Vec::with_capacity(chosen.len());
    for (&at, rank) in chosen.iter().zip(&ranks) {
        let [p, q] = pairs[at];
        let (question, evidence) = work.candidate(request.kind, pairs[at])?;
        let simplest = (0..methods::NAMES.len())
            .find(|&m| m != request.method && rank[m].is_some_and(|r| r <= limit));
        let derivable = ground.derivations().derivable(p, q, &[], Rule::Registered);
        beside.push(Ranks {
            question: question.digest(),
            ranks: *rank,
        });
        candidates.push(BundleCandidate {
            question,
            evidence,
            finding: Finding {
                score: scores[at][request.method].value(),
                simplest: match simplest {
                    Some(m) => SimplestMethod::Found {
                        method: method_ref(m)?,
                    },
                    None => SimplestMethod::NoneFindsIt,
                },
                comparison: None,
                novelty: derivable.then_some(Novelty::D2),
            },
        });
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
        method: method_ref(request.method)?,
        seed: request.seed,
        source_digest: crate::SOURCE_DIGEST.parse()?,
    };
    Ok(Made {
        bundle: Bundle::new(run, candidates, &digests)?,
        ranks: beside,
        scored: pairs.len(),
    })
}

#[cfg(test)]
mod tests;
