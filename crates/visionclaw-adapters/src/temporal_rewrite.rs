//! One-off offline rewrite of a provenance store from the `estate-temporal-v2`
//! form (placeholder-namespace IRIs, `dl:Closure` records) to
//! `estate-temporal-v3` (upstream agent-memory terms), VisionClaw ADR-2219.
//!
//! The ids of versions and closures do not change (their hash inputs hold no
//! predicate or namespace IRI), so nothing that names a version is invalidated.
//! What changes is the vocabulary: versions gain `temporal:TemporalAssertion` and
//! use the upstream `validFrom` / `recordedFrom`; a closure becomes
//! `TemporalAssertion` + `Closure` with `supersedes`, `closes`, its own
//! `validFrom` as the end and `recordedFrom` as its recorded time.
//!
//! Rather than a second, hand-written copy of the writer, the tool **reads each
//! old version and closure into its pure value and re-emits it through the
//! production builders** ([`build_assertion_version`], [`build_closure`]), then
//! checks that the re-minted id equals the stored one. Only the provenance graph
//! is touched. Offline (RocksDB admits one writer) and **dry-run by default**:
//!
//! 1. **Preflight** ([`plan`]): scan every graph for any quad that uses a
//!    placeholder-namespace IRI or a retired `dl:` closure term; refuse unless
//!    each belongs to a version or closure the tool can read in full, with
//!    exactly the predicates the old writer wrote, in the provenance graph, and
//!    its builder output reproduces the stored id; refuse a mixed store (v1 or
//!    v3 forms beside v2) and any count that differs from `--expect-*`.
//! 2. **Before-answers** from the old form, with the pure evaluator
//!    ([`state_at`]): the digest of the open triples and the knowledge-cut
//!    answers for a handful of `(t, r)` pairs computed from the data.
//! 3. **Rehearse** the plan on an in-memory copy of the provenance graph and
//!    **verify** (counts, no old term left, every closure fully attributed,
//!    same open digest, same cut answers through the production SPARQL).
//!    A dry run stops here.
//! 4. With `--apply`, one transaction on the real store, then the same
//!    verification on it and a check that a second run finds nothing to do.
//!
//! No marker predicate and no ledger row is written: the rewrite is recorded in
//! the ADR, never in the data. Restore a checkpoint to roll back.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use oxigraph::model::vocab::{rdf, xsd};
use oxigraph::model::{GraphNameRef, NamedNode, NamedNodeRef, Quad, Term};
use oxigraph::sparql::QueryResults;
use oxigraph::store::Store;

use crate::corpus_history::{legacy_forms, triple_digest, Triple};
use crate::legacy_v2 as old;
use crate::provenance_writer::{
    build_assertion_version, build_closure, build_state_at_sparql, effective_valid_to, state_at,
    AssertionInput, AssertionVersion, Clock, ClosureInput, ClosureRecord, GRAPH_PROVENANCE,
};
use crate::temporal_vocab::{
    DL_REASON, TEMPORAL_CLOSURE, TEMPORAL_NS, TEMPORAL_RECORDED_FROM, TEMPORAL_VALID_FROM,
};

const PROV: &str = "http://www.w3.org/ns/prov#";
const PROV_AGENT: &str = "http://www.w3.org/ns/prov#Agent";
const PROV_ENTITY: &str = "http://www.w3.org/ns/prov#Entity";
const PROV_GENERATED_AT_TIME: &str = "http://www.w3.org/ns/prov#generatedAtTime";
const PROV_WAS_GENERATED_BY: &str = "http://www.w3.org/ns/prov#wasGeneratedBy";
const PROV_WAS_ATTRIBUTED_TO: &str = "http://www.w3.org/ns/prov#wasAttributedTo";
const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

/// What the operator asked for.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Write the rewrite. Without it the tool only reports.
    pub apply: bool,
    /// Refuse unless the store holds exactly this many versions.
    pub expect_versions: Option<usize>,
    /// Refuse unless exactly this many closure records are found.
    pub expect_closes: Option<usize>,
}

/// What a run did, for the operator.
#[derive(Debug, Default)]
pub struct Report {
    /// Human-readable lines, in order.
    pub lines: Vec<String>,
    /// True when the store was written.
    pub applied: bool,
    /// True when the store was already in the current form (nothing to do).
    pub already_current: bool,
}

impl Report {
    pub(crate) fn say(&mut self, line: impl Into<String>) {
        self.lines.push(line.into());
    }
}

/// Why a run stopped.
#[derive(Debug)]
pub enum RefitError {
    /// Preflight found something the replay cannot reproduce; nothing was written.
    Refused(Vec<String>),
    /// The store could not be read or written.
    Store(String),
    /// The options are not enough for what was asked (an `--apply` without its
    /// counts). Nothing was read or written.
    Usage(String),
    /// A verify step failed. Before the write, nothing was changed; after it,
    /// restore the pre-rewrite checkpoint (with the previous image).
    VerifyFailed {
        /// True when the store had already been written.
        after_write: bool,
        /// Each failed check.
        failures: Vec<String>,
    },
}

impl std::fmt::Display for RefitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RefitError::Refused(why) => {
                write!(f, "REFUSED (nothing written):")?;
                why.iter().try_for_each(|w| write!(f, "\n  - {w}"))
            }
            RefitError::Store(e) => write!(f, "store error: {e}"),
            RefitError::Usage(e) => write!(f, "{e}"),
            RefitError::VerifyFailed {
                after_write,
                failures,
            } => {
                if *after_write {
                    write!(
                        f,
                        "VERIFY FAILED AFTER WRITE: restore the pre-rewrite checkpoint (with the previous image)."
                    )?;
                } else {
                    write!(f, "VERIFY FAILED before any write (store unchanged):")?;
                }
                failures.iter().try_for_each(|w| write!(f, "\n  - {w}"))
            }
        }
    }
}

impl std::error::Error for RefitError {}

/// Which temporal form a store is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// No versions, no old terms: an empty or foreign store.
    Empty,
    /// The v1 form (a bare `dl:validTo`, `dl:validFrom` on versions): detected so
    /// that it is refused; no tool rewrites it any more.
    V1,
    /// The v2 form: this module's input.
    V2,
    /// Some of v1 and v2, or an old form beside current-form versions: refused.
    Mixed,
    /// The current form, with no old term: nothing to do.
    Current,
}

fn store_err(what: &str, e: impl std::fmt::Display) -> RefitError {
    RefitError::Store(format!("{what}: {e}"))
}

fn prov_graph() -> GraphNameRef<'static> {
    GraphNameRef::NamedNode(NamedNodeRef::new_unchecked(GRAPH_PROVENANCE))
}

/// Classify the store. Read-only.
pub fn detect(store: &Store) -> Result<Form, RefitError> {
    let forms = legacy_forms(store).map_err(|e| store_err("form check", e))?;
    let current = {
        let sparql = format!(
            "PREFIX temporal: <{TEMPORAL_NS}> PREFIX prov: <{PROV}> \
             ASK {{ GRAPH <{GRAPH_PROVENANCE}> {{ ?e a prov:Entity ; <{RDF_NS}subject> ?s ; temporal:validFrom ?f }} }}"
        );
        matches!(
            store
                .query(&sparql)
                .map_err(|e| store_err("form check", e))?,
            QueryResults::Boolean(true)
        )
    };
    Ok(match (forms.v1(), forms.v2(), current) {
        (false, false, false) => Form::Empty,
        (false, false, true) => Form::Current,
        (true, false, false) => Form::V1,
        (false, true, false) => Form::V2,
        _ => Form::Mixed,
    })
}

/// Whether a quad uses a placeholder-namespace IRI or a retired `dl:` term.
fn is_old_form(q: &Quad) -> bool {
    let named = |n: &str| n.starts_with(old::PLACEHOLDER_PREFIX);
    let predicate = q.predicate.as_str();
    named(predicate)
        || old::RETIRED_DL_TERMS.contains(&predicate)
        || matches!(&q.subject, oxigraph::model::Subject::NamedNode(n) if named(n.as_str()))
        || matches!(&q.object, Term::NamedNode(n) if named(n.as_str()) || n.as_str() == old::DL_CLOSURE)
}

/// What the plan will do, and the answers it must preserve.
#[derive(Debug)]
pub struct Plan {
    delete: Vec<Quad>,
    insert: Vec<Quad>,
    versions: Vec<AssertionVersion>,
    closures: Vec<ClosureRecord>,
    /// The agent and activity of every closure, as read.
    attribution: HashMap<String, (String, String)>,
    cuts: Vec<(DateTime<Utc>, Option<DateTime<Utc>>)>,
    before_cuts: Vec<BTreeSet<(String, Option<DateTime<Utc>>)>>,
    open_digest: String,
    open_count: usize,
    quads_before: usize,
    /// Agents the store names without saying that they are agents; the rewrite says so.
    agents_typed: usize,
    census_before: BTreeMap<&'static str, usize>,
}

fn named(t: &Term) -> Option<&str> {
    match t {
        Term::NamedNode(n) => Some(n.as_str()),
        _ => None,
    }
}

/// A timestamp literal of a datatype the old writers produced, whole seconds.
fn stamp(t: &Term) -> Result<DateTime<Utc>, String> {
    let Term::Literal(l) = t else {
        return Err(format!("{t} is not a literal"));
    };
    if l.datatype() != xsd::DATE_TIME && l.datatype() != xsd::DATE_TIME_STAMP {
        return Err(format!("{t} is not an xsd:dateTime"));
    }
    let parsed = DateTime::parse_from_rfc3339(l.value())
        .map_err(|e| format!("{t} does not parse: {e}"))?
        .with_timezone(&Utc);
    if parsed.timestamp_subsec_nanos() != 0 {
        return Err(format!("{t} has sub-second digits the builders would drop"));
    }
    Ok(parsed)
}

/// The one object of `p` among a subject's quads, or why not.
fn one<'a>(quads: &'a [Quad], p: &str) -> Result<&'a Term, String> {
    let mut found = quads.iter().filter(|q| q.predicate.as_str() == p);
    match (found.next(), found.next()) {
        (Some(q), None) => Ok(&q.object),
        (None, _) => Err(format!("no <{p}>")),
        (Some(_), Some(_)) => Err(format!("more than one <{p}>")),
    }
}

fn many<'a>(quads: &'a [Quad], p: &str) -> Vec<&'a Term> {
    quads
        .iter()
        .filter(|q| q.predicate.as_str() == p)
        .map(|q| &q.object)
        .collect()
}

/// Refuse a subject that carries any predicate outside `allowed`.
fn only(quads: &[Quad], allowed: &[&str]) -> Result<(), String> {
    match quads
        .iter()
        .find(|q| !allowed.contains(&q.predicate.as_str()))
    {
        Some(q) => Err(format!(
            "carries <{}>, which the v2 writer never wrote",
            q.predicate.as_str()
        )),
        None => Ok(()),
    }
}

fn typed(quads: &[Quad], class: &str) -> Result<(), String> {
    let types = many(quads, rdf::TYPE.as_str());
    if types.len() == 1 && named(types[0]) == Some(class) {
        Ok(())
    } else {
        Err(format!("is not exactly one <{class}>"))
    }
}

fn read_version(quads: &[Quad]) -> Result<AssertionInput, String> {
    only(
        quads,
        &[
            rdf::TYPE.as_str(),
            &format!("{RDF_NS}subject"),
            &format!("{RDF_NS}predicate"),
            &format!("{RDF_NS}object"),
            old::TEMPORAL_VALID_FROM,
            old::TEMPORAL_RECORDED_FROM,
            PROV_WAS_GENERATED_BY,
            PROV_WAS_ATTRIBUTED_TO,
        ],
    )?;
    typed(quads, PROV_ENTITY)?;
    let iri_of = |p: &str| -> Result<String, String> {
        named(one(quads, p)?)
            .map(str::to_string)
            .ok_or_else(|| format!("<{p}> is not an IRI"))
    };
    Ok(AssertionInput {
        subject: iri_of(&format!("{RDF_NS}subject"))?,
        predicate: iri_of(&format!("{RDF_NS}predicate"))?,
        object: iri_of(&format!("{RDF_NS}object"))?,
        valid_from: stamp(one(quads, old::TEMPORAL_VALID_FROM)?)?,
        generated_at: stamp(one(quads, old::TEMPORAL_RECORDED_FROM)?)?,
        activity_urn: iri_of(PROV_WAS_GENERATED_BY)?,
        agent_iri: iri_of(PROV_WAS_ATTRIBUTED_TO)?,
    })
}

/// A closure as the v2 writer wrote it, read in full.
struct OldClosure {
    version: String,
    clocks: BTreeSet<Clock>,
    end: Option<DateTime<Utc>>,
    recorded: DateTime<Utc>,
    activity: String,
    agent: String,
    reason: Option<String>,
}

fn read_closure(quads: &[Quad]) -> Result<OldClosure, String> {
    only(
        quads,
        &[
            rdf::TYPE.as_str(),
            old::DL_CLOSES_VERSION,
            old::DL_CLOSES,
            old::DL_VALID_UNTIL,
            PROV_GENERATED_AT_TIME,
            PROV_WAS_GENERATED_BY,
            PROV_WAS_ATTRIBUTED_TO,
            DL_REASON,
        ],
    )?;
    typed(quads, old::DL_CLOSURE)?;
    let iri_of = |p: &str| -> Result<String, String> {
        named(one(quads, p)?)
            .map(str::to_string)
            .ok_or_else(|| format!("<{p}> is not an IRI"))
    };
    let mut clocks = BTreeSet::new();
    for k in many(quads, old::DL_CLOSES) {
        clocks.insert(match named(k) {
            Some(old::MEMORY_VALID_TIME) => Clock::ValidTime,
            Some(old::MEMORY_RECORDED_TIME) => Clock::RecordedTime,
            _ => return Err(format!("closes {k}, which is not a clock")),
        });
    }
    if clocks.len() != many(quads, old::DL_CLOSES).len() {
        return Err("closes the same clock twice".to_string());
    }
    let end = match many(quads, old::DL_VALID_UNTIL).as_slice() {
        [] => None,
        [one] => Some(stamp(one)?),
        _ => return Err("more than one end".to_string()),
    };
    let reason = match many(quads, DL_REASON).as_slice() {
        [] => None,
        [Term::Literal(l)] if l.language().is_none() && l.datatype() == xsd::STRING => {
            Some(l.value().to_string())
        }
        _ => return Err("a reason that is not exactly one plain string".to_string()),
    };
    Ok(OldClosure {
        version: iri_of(old::DL_CLOSES_VERSION)?,
        clocks,
        end,
        recorded: stamp(one(quads, PROV_GENERATED_AT_TIME)?)?,
        activity: iri_of(PROV_WAS_GENERATED_BY)?,
        agent: iri_of(PROV_WAS_ATTRIBUTED_TO)?,
        reason,
    })
}

fn subject_quads(store: &Store, s: &NamedNode) -> Result<Vec<Quad>, RefitError> {
    store
        .quads_for_pattern(Some(s.as_ref().into()), None, None, None)
        .collect::<Result<_, _>>()
        .map_err(|e| store_err("read subject", e))
}

/// Pick the knowledge cuts to compare: instants taken from the data itself.
fn pick_cuts(
    versions: &[AssertionVersion],
    closures: &[ClosureRecord],
) -> Vec<(DateTime<Utc>, Option<DateTime<Utc>>)> {
    let spread = |mut v: Vec<DateTime<Utc>>, n: usize| -> Vec<DateTime<Utc>> {
        v.sort();
        v.dedup();
        if v.len() <= n {
            return v;
        }
        let mut out: Vec<DateTime<Utc>> = (0..n).map(|i| v[i * (v.len() - 1) / (n - 1)]).collect();
        out.dedup();
        out
    };
    let mut ts: Vec<DateTime<Utc>> = versions.iter().map(|v| v.valid_from).collect();
    ts.extend(closures.iter().filter_map(|c| c.valid_until));
    let mut ts = spread(ts, 3);
    if let Some(last) = ts.last().copied() {
        ts.push(last + Duration::days(1));
    }
    let mut rs: Vec<DateTime<Utc>> = Vec::new();
    for at in spread(closures.iter().map(|c| c.recorded_at).collect(), 3) {
        rs.push(at - Duration::seconds(1));
        rs.push(at);
    }
    rs.extend(spread(versions.iter().map(|v| v.generated_at).collect(), 2));
    rs.sort();
    rs.dedup();
    let mut cuts = Vec::new();
    for t in &ts {
        cuts.push((*t, None));
        for r in &rs {
            cuts.push((*t, Some(*r)));
        }
    }
    cuts
}

/// The state under a cut by the pure evaluator: (version, effective end).
fn pure_answer(
    versions: &[AssertionVersion],
    by_version: &HashMap<&str, Vec<ClosureRecord>>,
    t: DateTime<Utc>,
    r: Option<DateTime<Utc>>,
) -> BTreeSet<(String, Option<DateTime<Utc>>)> {
    let none = Vec::new();
    versions
        .iter()
        .filter_map(|v| {
            let cs = by_version.get(v.entity_iri.as_str()).unwrap_or(&none);
            let live = state_at(std::slice::from_ref(v), cs, t, r);
            live.first().map(|v| {
                (
                    v.entity_iri.clone(),
                    effective_valid_to(&v.entity_iri, cs, r),
                )
            })
        })
        .collect()
}

fn open_triples(versions: &[AssertionVersion], closures: &[ClosureRecord]) -> BTreeSet<Triple> {
    let closed: HashSet<&str> = closures.iter().map(|c| c.version_iri.as_str()).collect();
    versions
        .iter()
        .filter(|v| !closed.contains(v.entity_iri.as_str()))
        .map(|v| (v.subject.clone(), v.predicate.clone(), v.object.clone()))
        .collect()
}

/// Read the store and decide whether the rewrite can reproduce it. Never writes.
pub fn plan(store: &Store, opts: &Options) -> Result<Plan, RefitError> {
    let mut why: Vec<String> = Vec::new();
    let mut quads_before = 0usize;

    // 1. Every quad anywhere that uses an old term, and the subjects that carry one.
    let mut marked: HashSet<Quad> = HashSet::new();
    let mut subjects: BTreeSet<String> = BTreeSet::new();
    for quad in store.iter() {
        let quad = quad.map_err(|e| store_err("scan", e))?;
        quads_before += 1;
        if is_old_form(&quad) {
            match &quad.subject {
                oxigraph::model::Subject::NamedNode(n) => {
                    subjects.insert(n.as_str().to_string());
                }
                _ => why.push(format!("an old-form quad has a blank subject: {quad}")),
            }
            marked.insert(quad);
        }
    }

    // 2. Read each subject in full, as a version or as a closure.
    let mut versions: BTreeMap<String, (AssertionInput, Vec<Quad>)> = BTreeMap::new();
    let mut closures: BTreeMap<String, (OldClosure, Vec<Quad>)> = BTreeMap::new();
    for s in &subjects {
        let iri = NamedNode::new(s.as_str()).map_err(|e| store_err("iri", e))?;
        let quads = subject_quads(store, &iri)?;
        let provenance =
            oxigraph::model::GraphName::NamedNode(NamedNode::new_unchecked(GRAPH_PROVENANCE));
        if quads.iter().any(|q| q.graph_name != provenance) {
            why.push(format!("{s} has quads outside <{GRAPH_PROVENANCE}>"));
            continue;
        }
        let is_closure = quads.iter().any(|q| {
            q.predicate.as_str() == rdf::TYPE.as_str() && named(&q.object) == Some(old::DL_CLOSURE)
        });
        if is_closure {
            match read_closure(&quads) {
                Ok(c) => {
                    closures.insert(s.clone(), (c, quads));
                }
                Err(e) => why.push(format!("closure {s}: {e}")),
            }
        } else {
            match read_version(&quads) {
                Ok(v) => {
                    versions.insert(s.clone(), (v, quads));
                }
                Err(e) => why.push(format!(
                    "{s} is neither a version nor a closure the tool can read: {e}"
                )),
            }
        }
    }

    // 3. Rebuild each through the production builders; the id must be the stored one.
    let mut delete: Vec<Quad> = Vec::new();
    let mut insert: Vec<Quad> = Vec::new();
    let mut pure_versions: Vec<AssertionVersion> = Vec::new();
    let mut by_iri: HashMap<String, AssertionVersion> = HashMap::new();
    let mut untyped_agents: HashSet<Quad> = HashSet::new();
    let mut check_rebuilt = |id: &str,
                             old_quads: &[Quad],
                             built: &[Quad],
                             why: &mut Vec<String>| {
        let new_self: HashSet<&Quad> = built
            .iter()
            .filter(|q| matches!(&q.subject, oxigraph::model::Subject::NamedNode(n) if n.as_str() == id))
            .collect();
        // The activity quads the builder also emits must already be in the store. Not so the
        // agent's type: the writers of the old form never said it, so the rewrite adds it.
        for q in built.iter().filter(|q| !new_self.contains(q)) {
            if store.contains(q).unwrap_or(false) {
                continue;
            }
            if q.predicate.as_str() == rdf::TYPE.as_str() && named(&q.object) == Some(PROV_AGENT) {
                untyped_agents.insert(q.clone());
            } else {
                why.push(format!(
                    "{id}: the builder would also write {q}, which the store lacks"
                ));
            }
        }
        let old_set: HashSet<&Quad> = old_quads.iter().collect();
        delete.extend(old_quads.iter().filter(|q| !new_self.contains(q)).cloned());
        insert.extend(
            new_self
                .iter()
                .filter(|q| !old_set.contains(**q))
                .map(|q| (*q).clone()),
        );
    };
    for (id, (input, old_quads)) in &versions {
        match build_assertion_version(input) {
            Ok(built) if built.entity_iri == *id => {
                check_rebuilt(id, old_quads, &built.provenance_quads, &mut why);
                by_iri.insert(id.clone(), built.version.clone());
                pure_versions.push(built.version);
            }
            Ok(built) => why.push(format!("version {id} re-mints as {}", built.entity_iri)),
            Err(e) => why.push(format!("version {id}: {e}")),
        }
    }
    let mut pure_closures: Vec<ClosureRecord> = Vec::new();
    let mut attribution: HashMap<String, (String, String)> = HashMap::new();
    for (id, (c, old_quads)) in &closures {
        let Some(version) = by_iri.get(&c.version) else {
            why.push(format!(
                "closure {id} closes {}, which is not a version read here",
                c.version
            ));
            continue;
        };
        let input = ClosureInput {
            clocks: c.clocks.iter().copied().collect(),
            valid_until: c.end,
            recorded_at: c.recorded,
            activity_urn: c.activity.clone(),
            agent_iri: c.agent.clone(),
            reason: c.reason.clone(),
        };
        match build_closure(version, &input) {
            Ok(built) if built.closure_iri == *id => {
                check_rebuilt(id, old_quads, &built.provenance_quads, &mut why);
                attribution.insert(id.clone(), (c.activity.clone(), c.agent.clone()));
                pure_closures.push(built.closure);
            }
            Ok(built) => why.push(format!("closure {id} re-mints as {}", built.closure_iri)),
            Err(e) => why.push(format!("closure {id}: {e}")),
        }
    }

    let agents_typed = untyped_agents.len();
    insert.extend(untyped_agents);

    // 4. Everything the census found must be inside what is being rewritten.
    let deleted: HashSet<&Quad> = delete.iter().collect();
    let stray = marked.iter().filter(|q| !deleted.contains(q)).count();
    if stray > 0 {
        why.push(format!(
            "{stray} old-form quads are not part of any version or closure the tool rewrites"
        ));
    }

    // 5. The counts the operator asked for.
    for (what, got, want) in [
        ("versions", versions.len(), opts.expect_versions),
        ("closure records", closures.len(), opts.expect_closes),
    ] {
        if want.is_some_and(|w| w != got) {
            why.push(format!(
                "expected {} {what}, found {got}",
                want.unwrap_or_default()
            ));
        }
    }
    if versions.is_empty() {
        why.push("no v2 version could be read from this store".to_string());
    }
    if !why.is_empty() {
        why.sort();
        why.dedup();
        let total = why.len();
        why.truncate(12);
        if total > 12 {
            why.push(format!("... and {} more", total - 12));
        }
        return Err(RefitError::Refused(why));
    }

    // 6. The answers to preserve, from the old form, by the pure evaluator.
    let mut by_version: HashMap<&str, Vec<ClosureRecord>> = HashMap::new();
    for c in &pure_closures {
        by_version
            .entry(c.version_iri.as_str())
            .or_default()
            .push(c.clone());
    }
    let cuts = pick_cuts(&pure_versions, &pure_closures);
    let before_cuts = cuts
        .iter()
        .map(|(t, r)| pure_answer(&pure_versions, &by_version, *t, *r))
        .collect();
    let open = open_triples(&pure_versions, &pure_closures);
    Ok(Plan {
        delete,
        insert,
        open_digest: triple_digest(&open),
        open_count: open.len(),
        versions: pure_versions,
        closures: pure_closures,
        attribution,
        cuts,
        before_cuts,
        quads_before,
        agents_typed,
        census_before: census(store),
    })
}

fn apply_plan(store: &Store, plan: &Plan) -> Result<(), RefitError> {
    store
        .transaction(|mut txn| {
            for q in &plan.delete {
                txn.remove(q.as_ref())?;
            }
            for q in &plan.insert {
                txn.insert(q.as_ref())?;
            }
            Ok::<_, oxigraph::store::StorageError>(())
        })
        .map_err(|e| store_err("rewrite transaction", e))
}

/// The same checks on a rehearsal copy and on the real store after the write.
fn verify(store: &Store, plan: &Plan, report: &mut Report) -> Vec<String> {
    let mut failures = Vec::new();
    let mut check = |ok: bool, name: &str, detail: String| {
        report.lines.push(format!(
            "  [{}] {name}: {detail}",
            if ok { "ok" } else { "FAIL" }
        ));
        if !ok {
            failures.push(format!("{name}: {detail}"));
        }
    };
    let g = prov_graph();
    let (after_versions, after_closures) = read_current(store).unwrap_or_default();

    // Counts.
    check(
        after_versions.len() == plan.versions.len(),
        "versions",
        format!("{} (was {})", after_versions.len(), plan.versions.len()),
    );
    check(
        after_closures.len() == plan.closures.len(),
        "closure records",
        format!("{} (was {})", after_closures.len(), plan.closures.len()),
    );

    // No old term left.
    let left = store
        .iter()
        .filter_map(Result::ok)
        .filter(is_old_form)
        .count();
    let forms = legacy_forms(store).unwrap_or_default();
    check(
        left == 0 && !forms.any(),
        "no placeholder IRI and no retired dl: term",
        format!(
            "{left} quads left; guard says {}",
            if forms.any() {
                forms.describe()
            } else {
                "none".into()
            }
        ),
    );

    // Every closure fully attributed, and well formed.
    let mut bad = 0usize;
    for c in &after_closures {
        let Ok(id) = NamedNode::new(c.closure_iri.as_str()) else {
            bad += 1;
            continue;
        };
        let quads: Vec<Quad> = store
            .quads_for_pattern(Some(id.as_ref().into()), None, None, Some(g))
            .filter_map(Result::ok)
            .collect();
        let count = |p: &str| quads.iter().filter(|q| q.predicate.as_str() == p).count();
        let closes_valid = quads.iter().any(|q| {
            q.predicate.as_str() == format!("{TEMPORAL_NS}closes")
                && named(&q.object) == Some(crate::temporal_vocab::TEMPORAL_VALID_TIME)
        });
        let attributed = plan
            .attribution
            .get(&c.closure_iri)
            .is_some_and(|(act, agent)| {
                quads.iter().any(|q| {
                    q.predicate.as_str() == PROV_WAS_GENERATED_BY && named(&q.object) == Some(act)
                }) && quads.iter().any(|q| {
                    q.predicate.as_str() == PROV_WAS_ATTRIBUTED_TO
                        && named(&q.object) == Some(agent)
                })
            });
        let ok = attributed
            && count(&format!("{TEMPORAL_NS}supersedes")) == 1
            && count(&format!("{TEMPORAL_NS}closes")) >= 1
            && count(TEMPORAL_RECORDED_FROM) == 1
            && count(TEMPORAL_VALID_FROM) == 1
            && count(PROV_GENERATED_AT_TIME) == 0
            && count(PROV_WAS_GENERATED_BY) == 1
            && count(PROV_WAS_ATTRIBUTED_TO) == 1;
        let repeats_version = closes_valid
            || plan
                .versions
                .iter()
                .find(|v| {
                    Some(v.entity_iri.as_str())
                        == named_of(&quads, &format!("{TEMPORAL_NS}supersedes"))
                })
                .zip(
                    one(&quads, TEMPORAL_VALID_FROM)
                        .ok()
                        .and_then(|t| stamp(t).ok()),
                )
                .is_some_and(|(v, at)| v.valid_from == at);
        if !ok || !repeats_version {
            bad += 1;
        }
    }
    check(
        bad == 0,
        "closures fully attributed",
        format!("{} closures, {bad} not (activity, agent, supersedes, clocks, recordedFrom, end iff valid time)", after_closures.len()),
    );

    // Term-for-term counts: nothing re-keyed, nothing lost.
    let after = census(store);
    let (b, a) = (&plan.census_before, &after);
    let closures = plan.closures.len();
    let mapped = b["v2 dl:closesVersion"] == a["v3 supersedes"]
        && b["v2 dl:closes"] == a["v3 closes"]
        && b["v2 dl:Closure (type)"] == a["v3 Closure (type)"]
        && b["v2 validFrom"] + closures == a["v3 validFrom"]
        && b["v2 recordedFrom"] + closures == a["v3 recordedFrom"]
        && a["v3 TemporalAssertion (type)"] == plan.versions.len() + closures
        && a.iter()
            .filter(|(k, _)| k.starts_with("v2"))
            .all(|(_, n)| *n == 0);
    check(
        mapped,
        "term-for-term counts",
        format!(
            "after: {}",
            a.iter()
                .map(|(k, n)| format!("{k} {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );

    // The same open set.
    let closed: HashSet<&str> = after_closures
        .iter()
        .map(|c| c.version_iri.as_str())
        .collect();
    let open: BTreeSet<Triple> = after_versions
        .iter()
        .filter(|v| !closed.contains(v.entity_iri.as_str()))
        .map(|v| (v.subject.clone(), v.predicate.clone(), v.object.clone()))
        .collect();
    let digest = triple_digest(&open);
    check(
        digest == plan.open_digest && open.len() == plan.open_count,
        "open-set digest",
        format!(
            "{} open triples, sha256 {}{}",
            open.len(),
            &digest[..16],
            if digest == plan.open_digest {
                " = the old open set's"
            } else {
                " != the old open set's"
            }
        ),
    );

    // The same knowledge-cut answers, by the production SPARQL.
    let mut differing = 0usize;
    for ((t, r), before) in plan.cuts.iter().zip(&plan.before_cuts) {
        let after = sparql_answer(store, *t, *r);
        if after.as_ref() != Some(before) {
            differing += 1;
        }
    }
    check(
        differing == 0,
        "knowledge-cut answers",
        format!("{} (t, r) pairs, {differing} differ (set of versions and reported end, old form by the pure evaluator, new form by the production SPARQL)", plan.cuts.len()),
    );
    failures
}

fn sparql_answer(
    store: &Store,
    t: DateTime<Utc>,
    r: Option<DateTime<Utc>>,
) -> Option<BTreeSet<(String, Option<DateTime<Utc>>)>> {
    let QueryResults::Solutions(rows) = store.query(&build_state_at_sparql(t, r)).ok()? else {
        return None;
    };
    let mut out = BTreeSet::new();
    for row in rows {
        let row = row.ok()?;
        let entity = named(row.get("entity")?)?.to_string();
        let end = match row.get("validTo") {
            Some(term) => Some(stamp(term).ok()?),
            None => None,
        };
        out.insert((entity, end));
    }
    Some(out)
}

/// Read the current form's versions and closures as pure values (for the digest).
fn read_current(store: &Store) -> Result<(Vec<AssertionVersion>, Vec<ClosureRecord>), RefitError> {
    let g = prov_graph();
    let mut versions = Vec::new();
    for q in store.quads_for_pattern(
        None,
        Some(rdf::TYPE),
        Some(NamedNodeRef::new_unchecked(PROV_ENTITY).into()),
        Some(g),
    ) {
        let q = q.map_err(|e| store_err("read versions", e))?;
        let oxigraph::model::Subject::NamedNode(id) = q.subject else {
            continue;
        };
        let quads = subject_quads(store, &id)?;
        let iri_of = |p: &str| one(&quads, p).ok().and_then(named).map(str::to_string);
        let (Some(s), Some(p), Some(o)) = (
            iri_of(&format!("{RDF_NS}subject")),
            iri_of(&format!("{RDF_NS}predicate")),
            iri_of(&format!("{RDF_NS}object")),
        ) else {
            continue;
        };
        let (Ok(vf), Ok(gt)) = (
            one(&quads, TEMPORAL_VALID_FROM).and_then(stamp),
            one(&quads, TEMPORAL_RECORDED_FROM).and_then(stamp),
        ) else {
            continue;
        };
        versions.push(AssertionVersion {
            entity_iri: id.as_str().to_string(),
            subject: s,
            predicate: p,
            object: o,
            valid_from: vf,
            generated_at: gt,
        });
    }
    let mut closures = Vec::new();
    for q in store.quads_for_pattern(
        None,
        Some(rdf::TYPE),
        Some(NamedNodeRef::new_unchecked(TEMPORAL_CLOSURE).into()),
        Some(g),
    ) {
        let q = q.map_err(|e| store_err("read closures", e))?;
        let oxigraph::model::Subject::NamedNode(id) = q.subject else {
            continue;
        };
        let quads = subject_quads(store, &id)?;
        let mut clocks = BTreeSet::new();
        for k in many(&quads, &format!("{TEMPORAL_NS}closes")) {
            match named(k) {
                Some(crate::temporal_vocab::TEMPORAL_VALID_TIME) => clocks.insert(Clock::ValidTime),
                Some(crate::temporal_vocab::TEMPORAL_RECORDED_TIME) => {
                    clocks.insert(Clock::RecordedTime)
                }
                _ => false,
            };
        }
        let (Some(v), Ok(at)) = (
            one(&quads, &format!("{TEMPORAL_NS}supersedes"))
                .ok()
                .and_then(named),
            one(&quads, TEMPORAL_RECORDED_FROM).and_then(stamp),
        ) else {
            continue;
        };
        let clocks_valid = clocks.contains(&Clock::ValidTime);
        closures.push(ClosureRecord {
            closure_iri: id.as_str().to_string(),
            version_iri: v.to_string(),
            clocks,
            // Only a closure that closes valid time reports an end; every closure
            // carries a `validFrom`, which a correction repeats from its version.
            valid_until: clocks_valid
                .then(|| {
                    one(&quads, TEMPORAL_VALID_FROM)
                        .ok()
                        .and_then(|t| stamp(t).ok())
                })
                .flatten(),
            recorded_at: at,
        });
    }
    Ok((versions, closures))
}

fn named_of<'a>(quads: &'a [Quad], p: &str) -> Option<&'a str> {
    one(quads, p).ok().and_then(named)
}

/// Quad counts per vocabulary term in the provenance graph, for the before/after
/// figures the dry run prints (old terms and new terms; a type is counted by its class).
fn census(store: &Store) -> BTreeMap<&'static str, usize> {
    let g = prov_graph();
    let by_predicate = |p: &str| {
        store
            .quads_for_pattern(None, Some(NamedNodeRef::new_unchecked(p)), None, Some(g))
            .count()
    };
    let by_class = |c: &str| {
        store
            .quads_for_pattern(
                None,
                Some(rdf::TYPE),
                Some(NamedNodeRef::new_unchecked(c).into()),
                Some(g),
            )
            .count()
    };
    let t = |l: &str| format!("{TEMPORAL_NS}{l}");
    BTreeMap::from([
        ("v2 dl:Closure (type)", by_class(old::DL_CLOSURE)),
        ("v2 dl:closesVersion", by_predicate(old::DL_CLOSES_VERSION)),
        ("v2 dl:closes", by_predicate(old::DL_CLOSES)),
        ("v2 dl:validUntil", by_predicate(old::DL_VALID_UNTIL)),
        ("v2 validFrom", by_predicate(old::TEMPORAL_VALID_FROM)),
        ("v2 recordedFrom", by_predicate(old::TEMPORAL_RECORDED_FROM)),
        (
            "v3 TemporalAssertion (type)",
            by_class(&t("TemporalAssertion")),
        ),
        ("v3 Closure (type)", by_class(TEMPORAL_CLOSURE)),
        ("v3 supersedes", by_predicate(&t("supersedes"))),
        ("v3 closes", by_predicate(&t("closes"))),
        ("v3 validFrom", by_predicate(TEMPORAL_VALID_FROM)),
        ("v3 recordedFrom", by_predicate(TEMPORAL_RECORDED_FROM)),
    ])
}

/// Run the rewrite: preflight, rehearse, verify and, with [`Options::apply`], write.
///
/// `--apply` needs both `expect_versions` and `expect_closes` (the counts the
/// dry run printed). A store already in the current form
/// returns a report with [`Report::already_current`] set and writes nothing; an
/// empty or foreign store, and a store in a mixed form, are refused.
pub fn run(store: &Store, opts: &Options) -> Result<Report, RefitError> {
    let mut report = Report::default();
    if opts.apply {
        let missing: Vec<&str> = [
            ("--expect-versions", opts.expect_versions.is_none()),
            ("--expect-closes", opts.expect_closes.is_none()),
        ]
        .into_iter()
        .filter_map(|(f, m)| m.then_some(f))
        .collect();
        if !missing.is_empty() {
            return Err(RefitError::Usage(format!(
                "--apply needs the counts the dry run printed: {} (run without --apply first)",
                missing.join(", ")
            )));
        }
    }
    match detect(store)? {
        Form::V2 => {}
        Form::Current => {
            let (v, c) = read_current(store)?;
            report.already_current = true;
            report.say(format!(
                "The store is already in the current form ({} versions, {} closure records, no old term): nothing to do.",
                v.len(),
                c.len()
            ));
            return Ok(report);
        }
        Form::Empty => {
            return Err(RefitError::Refused(vec![format!(
                "the store holds no temporal form this tool knows (nothing in <{GRAPH_PROVENANCE}>): an empty or foreign store, wrong or empty store path?"
            )]))
        }
        Form::V1 => {
            return Err(RefitError::Refused(vec![
                "the store is in the v1 form, which no tool here rewrites any more (the live store left it with the 2026-11 refit): restore a v2 checkpoint".to_string(),
            ]))
        }
        Form::Mixed => {
            return Err(RefitError::Refused(vec![
                "the store mixes forms (v1 beside v2, or an old form beside current-form versions): no tool here reads that"
                    .to_string(),
            ]))
        }
    }

    let plan = plan(store, opts)?;
    report.say("PREFLIGHT (every old-form quad belongs to a version or closure read in full)");
    report.say(format!("  versions: {}", plan.versions.len()));
    report.say(format!("  closure records: {}", plan.closures.len()));
    report.say(format!("  quads in the store: {}", plan.quads_before));
    report.say(format!(
        "  agents to name as prov:Agent: {}",
        plan.agents_typed
    ));
    for (name, n) in &plan.census_before {
        report.say(format!("  before: {name}: {n}"));
    }
    report.say(format!(
        "  to delete: {} quads; to insert: {} quads",
        plan.delete.len(),
        plan.insert.len()
    ));
    report.say(format!(
        "  ids: all {} re-minted by the production builders equal the stored ones",
        plan.versions.len() + plan.closures.len()
    ));
    report.say(format!(
        "  open set: {} triples, sha256 {}",
        plan.open_count,
        &plan.open_digest[..16]
    ));
    report.say(format!("  knowledge cuts to compare: {}", plan.cuts.len()));

    report.say("REHEARSE on an in-memory copy of the provenance graph");
    let scratch = Store::new().map_err(|e| store_err("scratch store", e))?;
    for q in store.quads_for_pattern(None, None, None, Some(prov_graph())) {
        scratch
            .insert(&q.map_err(|e| store_err("copy", e))?)
            .map_err(|e| store_err("copy", e))?;
    }
    apply_plan(&scratch, &plan)?;
    let failures = verify(&scratch, &plan, &mut report);
    if !failures.is_empty() {
        return Err(RefitError::VerifyFailed {
            after_write: false,
            failures,
        });
    }
    drop(scratch);
    if !opts.apply {
        report.say(
            "DRY RUN: the store was not changed. Re-run with --apply and the same counts to write.",
        );
        return Ok(report);
    }

    report.say(format!(
        "APPLY: delete {} quads, insert {} quads, one transaction",
        plan.delete.len(),
        plan.insert.len()
    ));
    apply_plan(store, &plan)?;
    report.applied = true;
    report.say("VERIFY the store");
    let mut failures = verify(store, &plan, &mut report);
    let after = detect(store)?;
    report.say(format!(
        "  [{}] a second run finds nothing to do ({after:?})",
        if after == Form::Current { "ok" } else { "FAIL" }
    ));
    if after != Form::Current {
        failures.push(format!("a second run would see {after:?}"));
    }
    let quads_after = store.len().map_err(|e| store_err("count", e))?;
    let expected_after = plan.quads_before - plan.delete.len() + plan.insert.len();
    report.say(format!(
        "  [{}] quads: {quads_after} (was {} - {} + {})",
        if quads_after == expected_after {
            "ok"
        } else {
            "FAIL"
        },
        plan.quads_before,
        plan.delete.len(),
        plan.insert.len()
    ));
    if quads_after != expected_after {
        failures.push("the quad count is not what the plan implies".to_string());
    }
    if !failures.is_empty() {
        return Err(RefitError::VerifyFailed {
            after_write: true,
            failures,
        });
    }
    report.say("REWRITE COMPLETE. Record the date, tool commit and the figures above in ADR-2219.");
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxigraph::model::{Literal, Quad};
    use std::time::Instant;

    const FIXTURE: &[u8] = include_bytes!("../tests/fixtures/temporal/store-current-form.nq");

    fn fixture() -> Store {
        let store = Store::new().unwrap();
        store
            .load_from_reader(oxigraph::io::RdfFormat::NQuads, FIXTURE)
            .unwrap();
        store
    }

    fn dump(store: &Store) -> BTreeSet<String> {
        store.iter().map(|q| format!("{} .", q.unwrap())).collect()
    }

    fn dry() -> Options {
        Options::default()
    }

    fn apply(versions: usize, closes: usize) -> Options {
        Options {
            apply: true,
            expect_versions: Some(versions),
            expect_closes: Some(closes),
        }
    }

    fn refused(store: &Store, opts: &Options) -> String {
        match run(store, opts) {
            Err(RefitError::Refused(why)) => why.join("\n"),
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    const V: usize = 15;
    const C: usize = 9;
    const G: &str = GRAPH_PROVENANCE;
    const NS: &str = "http://nova.dev/temporal#";

    /// Every subject typed prov:Entity that carries rdf:subject, and every closure.
    fn ids(store: &Store) -> BTreeSet<String> {
        dump(store)
            .into_iter()
            .filter(|l| {
                l.contains("rdf-syntax-ns#subject>")
                    || l.contains("ns/dl#Closure>")
                    || l.contains("temporal#Closure>")
            })
            .filter_map(|l| l.split(' ').next().map(str::to_string))
            .collect()
    }

    #[test]
    fn a_dry_run_reports_everything_and_writes_nothing() {
        let store = fixture();
        let before = dump(&store);
        assert_eq!(detect(&store).unwrap(), Form::V2);
        let report = run(&store, &dry()).unwrap();
        let text = report.lines.join("\n");
        assert!(
            text.contains(&format!("versions: {V}"))
                && text.contains(&format!("closure records: {C}")),
            "{text}"
        );
        assert!(!text.contains("[FAIL]"), "{text}");
        assert!(text.contains("DRY RUN"));
        assert!(!report.applied);
        assert_eq!(dump(&store), before, "a dry run changes nothing");
    }

    #[test]
    fn apply_rewrites_in_one_pass_keeps_every_id_and_is_idempotent() {
        let store = fixture();
        let before = dump(&store);
        let ids_before = ids(&store);
        let report = run(&store, &apply(V, C)).unwrap();
        let text = report.lines.join("\n");
        assert!(report.applied && !text.contains("[FAIL]"), "{text}");
        assert!(
            text.contains("REWRITE COMPLETE") && text.contains("a second run finds nothing to do")
        );
        let after = dump(&store);
        assert_ne!(before, after);
        // Same ids, so nothing that names a version is invalidated.
        assert_eq!(ids(&store).len(), ids_before.len());
        assert_eq!(ids_before, ids(&store));
        // Nothing of the old form, anywhere.
        assert!(!after.iter().any(|l| l.contains("nova.dev")
            || l.contains("ns/dl#Closure")
            || l.contains("closesVersion")
            || l.contains("dl#closes")
            || l.contains("validUntil")));
        // No marker, no ledger row: the only predicates the rewrite adds are the
        // four upstream terms the writers use.
        let predicates = |lines: &BTreeSet<String>| -> BTreeSet<String> {
            lines
                .iter()
                .filter_map(|l| l.split(' ').nth(1).map(str::to_string))
                .collect()
        };
        let added: BTreeSet<String> = predicates(&after)
            .difference(&predicates(&before))
            .cloned()
            .collect();
        let upstream = |t: &str| format!("<https://w3id.org/agent-memory/temporal#{t}>");
        assert_eq!(
            added,
            BTreeSet::from(["validFrom", "recordedFrom", "supersedes", "closes"].map(upstream))
        );
        // A second run finds nothing to do, and writes nothing.
        let again = run(&store, &dry()).unwrap();
        assert!(again.already_current, "{:?}", again.lines);
        assert!(again
            .lines
            .join("\n")
            .contains(&format!("{V} versions, {C} closure records")));
        let again = run(&store, &apply(V, C)).unwrap();
        assert!(again.already_current && !again.applied);
        assert_eq!(dump(&store), after);
    }

    #[test]
    fn apply_needs_both_counts() {
        let store = fixture();
        let before = dump(&store);
        for opts in [
            Options {
                apply: true,
                ..Options::default()
            },
            Options {
                apply: true,
                expect_versions: Some(V),
                ..Options::default()
            },
            Options {
                apply: true,
                expect_closes: Some(C),
                ..Options::default()
            },
        ] {
            assert!(matches!(run(&store, &opts), Err(RefitError::Usage(_))));
        }
        assert_eq!(dump(&store), before);
    }

    #[test]
    fn a_wrong_count_is_refused_and_nothing_is_written() {
        let store = fixture();
        let before = dump(&store);
        assert!(refused(&store, &apply(V + 1, C)).contains("expected 16 versions, found 15"));
        assert!(refused(&store, &apply(V, C - 1)).contains("expected 8 closure records, found 9"));
        assert_eq!(dump(&store), before);
    }

    #[test]
    fn an_old_term_on_something_it_cannot_read_is_refused() {
        // A placeholder IRI on a stray subject, in the provenance graph.
        let store = fixture();
        put(
            &store,
            "urn:x:stray",
            &format!("{NS}validFrom"),
            lit("2026-11-03T09:00:00Z"),
            G,
        );
        assert!(refused(&store, &dry()).contains("urn:x:stray is neither a version nor a closure"));
        // The same term in another graph.
        let store = fixture();
        put(
            &store,
            "urn:x:stray",
            &format!("{NS}validFrom"),
            lit("2026-11-03T09:00:00Z"),
            "urn:ngm:graph:ontology:assert",
        );
        assert!(refused(&store, &dry()).contains("urn:x:stray"));
        // A placeholder IRI as an object.
        let store = fixture();
        put(
            &store,
            "urn:x:s",
            "urn:x:p",
            NamedNode::new_unchecked("http://nova.dev/memory#ValidTime").into(),
            "urn:ngm:graph:ontology:assert",
        );
        assert!(!refused(&store, &dry()).is_empty());
    }

    #[test]
    fn a_version_or_closure_with_anything_the_writer_never_wrote_is_refused() {
        let first = |store: &Store, pat: &str| -> String {
            dump(store)
                .into_iter()
                .find_map(|l| {
                    l.contains(pat).then(|| {
                        l.split(' ')
                            .next()
                            .unwrap()
                            .trim_matches(|c| c == '<' || c == '>')
                            .to_string()
                    })
                })
                .unwrap()
        };
        let store = fixture();
        let v = first(&store, "nova.dev/temporal#validFrom>");
        put(&store, &v, "urn:x:extra", lit("x"), G);
        assert!(refused(&store, &dry()).contains("urn:x:extra"));

        let store = fixture();
        let c = first(&store, "ns/dl#Closure>");
        put(&store, &c, "urn:x:extra", lit("x"), G);
        assert!(refused(&store, &dry()).contains("closure"));

        // A closure with no agent.
        let store = fixture();
        let c = first(&store, "ns/dl#Closure>");
        let attributed = NamedNode::new_unchecked(PROV_WAS_ATTRIBUTED_TO);
        let subject = NamedNode::new_unchecked(c.as_str());
        let gone: Vec<Quad> = store
            .quads_for_pattern(
                Some(subject.as_ref().into()),
                Some(attributed.as_ref()),
                None,
                None,
            )
            .map(Result::unwrap)
            .collect();
        for q in &gone {
            store.remove(q).unwrap();
        }
        assert!(refused(&store, &dry()).contains("closure"));
    }

    #[test]
    fn an_id_that_does_not_re_mint_is_refused() {
        let store = fixture();
        let line = dump(&store)
            .into_iter()
            .find(|l| l.contains("rdf-syntax-ns#object>") && l.contains("urn:ngm:class:device"))
            .unwrap();
        let q = oxigraph::io::RdfParser::from_format(oxigraph::io::RdfFormat::NQuads)
            .for_slice(line.as_bytes())
            .next()
            .unwrap()
            .unwrap();
        store.remove(&q).unwrap();
        store
            .insert(&Quad::new(
                q.subject.clone(),
                q.predicate.clone(),
                NamedNode::new_unchecked("urn:ngm:class:other"),
                q.graph_name.clone(),
            ))
            .unwrap();
        assert!(refused(&store, &dry()).contains("re-mints as"));
    }

    #[test]
    fn a_closure_of_a_version_not_in_the_store_is_refused() {
        let store = fixture();
        let version = dump(&store)
            .into_iter()
            .find(|l| l.contains("rdf-syntax-ns#subject>") && l.contains("decision:d1"))
            .unwrap();
        let id = version
            .split(' ')
            .next()
            .unwrap()
            .trim_matches(|c| c == '<' || c == '>')
            .to_string();
        let subject = NamedNode::new_unchecked(id.as_str());
        let gone: Vec<Quad> = store
            .quads_for_pattern(Some(subject.as_ref().into()), None, None, None)
            .map(Result::unwrap)
            .collect();
        for q in &gone {
            store.remove(q).unwrap();
        }
        assert!(refused(&store, &dry()).contains("which is not a version read here"));
    }

    /// Old decisions name their agent and nothing says what it is: the rewrite does, once for each
    /// agent, and the store is then what the writers of today would have written.
    #[test]
    fn an_agent_the_old_store_never_typed_is_typed() {
        let agent_types = |store: &Store| -> Vec<Quad> {
            let class = Term::from(NamedNode::new_unchecked(PROV_AGENT));
            store
                .quads_for_pattern(None, Some(rdf::TYPE), Some(class.as_ref()), None)
                .map(Result::unwrap)
                .collect()
        };
        let typed = fixture();
        run(&typed, &apply(V, C)).unwrap();
        let store = fixture();
        let known = agent_types(&store);
        assert!(!known.is_empty());
        for q in &known {
            store.remove(q).unwrap();
        }
        let report = run(&store, &apply(V, C)).unwrap();
        let text = report.lines.join("\n");
        assert!(report.applied && !text.contains("[FAIL]"), "{text}");
        let said = format!("agents to name as prov:Agent: {}", known.len());
        assert!(text.contains(&said), "{text}");
        assert_eq!(dump(&store), dump(&typed));
        assert!(run(&store, &dry()).unwrap().already_current);
    }

    #[test]
    fn a_missing_activity_quad_the_builder_would_add_is_refused() {
        let store = fixture();
        let gone: Vec<Quad> = store
            .quads_for_pattern(
                Some(
                    NamedNode::new_unchecked("urn:visionclaw:execution:close-1")
                        .as_ref()
                        .into(),
                ),
                None,
                None,
                None,
            )
            .map(Result::unwrap)
            .collect();
        assert!(!gone.is_empty());
        for q in &gone {
            store.remove(q).unwrap();
        }
        assert!(refused(&store, &dry()).contains("the builder would also write"));
    }

    #[test]
    fn mixed_empty_and_foreign_stores_are_refused() {
        // v2 beside a current-form version.
        let store = fixture();
        run(&store, &apply(V, C)).unwrap();
        put(
            &store,
            "urn:x:v",
            &format!("{NS}validFrom"),
            lit("2026-11-03T09:00:00Z"),
            G,
        );
        assert_eq!(detect(&store).unwrap(), Form::Mixed);
        assert!(refused(&store, &dry()).contains("mixes forms"));
        // v1 beside v2.
        let store = fixture();
        put(
            &store,
            "urn:x:v",
            "https://narrativegoldmine.com/ns/dl#validTo",
            lit("2026-11-03T09:00:00Z"),
            G,
        );
        assert_eq!(detect(&store).unwrap(), Form::Mixed);
        assert!(refused(&store, &dry()).contains("mixes forms"));
        // Empty and foreign.
        assert_eq!(detect(&Store::new().unwrap()).unwrap(), Form::Empty);
        assert!(refused(&Store::new().unwrap(), &dry()).contains("empty or foreign"));
        let foreign = Store::new().unwrap();
        put(
            &foreign,
            "urn:x:s",
            "urn:x:p",
            NamedNode::new_unchecked("urn:x:o").into(),
            "urn:x:g",
        );
        assert!(refused(&foreign, &dry()).contains("empty or foreign"));
    }

    #[test]
    fn other_graphs_and_other_quads_are_not_touched() {
        let store = fixture();
        put(
            &store,
            "urn:ngm:class:camera",
            "http://www.w3.org/2000/01/rdf-schema#subClassOf",
            NamedNode::new_unchecked("urn:ngm:class:device").into(),
            "urn:ngm:graph:ontology:assert",
        );
        let kept: BTreeSet<String> = dump(&store)
            .into_iter()
            .filter(|l| {
                !l.contains("nova.dev")
                    && !l.contains("ns/dl#Closure")
                    && !l.contains("closesVersion")
                    && !l.contains("dl#closes")
                    && !l.contains("validUntil")
                    && !l.contains("generatedAtTime")
            })
            .collect();
        run(&store, &apply(V, C)).unwrap();
        assert!(
            kept.is_subset(&dump(&store)),
            "every quad outside the old form survives"
        );
    }

    /// The verification really compares: a plan whose remembered answers are
    /// wrong, or whose open set differs, fails on the rehearsal copy.
    #[test]
    fn verification_fails_when_the_answers_differ() {
        let store = fixture();
        let mut plan = plan(&store, &dry()).unwrap();
        let scratch = Store::new().unwrap();
        for q in store.quads_for_pattern(None, None, None, Some(prov_graph())) {
            scratch.insert(&q.unwrap()).unwrap();
        }
        apply_plan(&scratch, &plan).unwrap();
        let mut report = Report::default();
        assert!(
            verify(&scratch, &plan, &mut report).is_empty(),
            "{:?}",
            report.lines
        );
        plan.open_digest = "0".repeat(64);
        plan.before_cuts[0].insert(("urn:x:ghost".to_string(), None));
        let failures = verify(&scratch, &plan, &mut Report::default());
        assert!(
            failures.iter().any(|f| f.starts_with("open-set digest")),
            "{failures:?}"
        );
        assert!(
            failures
                .iter()
                .any(|f| f.starts_with("knowledge-cut answers")),
            "{failures:?}"
        );
    }

    /// The v3 writers' quads turned back into the v2 form (test-only), so a store of
    /// any size can be built without the retired builders.
    fn to_v2(q: &Quad) -> Option<Quad> {
        let t = |l: &str| format!("https://w3id.org/agent-memory/temporal#{l}");
        let clock = |o: &Term| match named(o) {
            Some(c) if c == t("ValidTime") => {
                Term::from(NamedNode::new_unchecked(old::MEMORY_VALID_TIME))
            }
            Some(c) if c == t("RecordedTime") => {
                Term::from(NamedNode::new_unchecked(old::MEMORY_RECORDED_TIME))
            }
            _ => o.clone(),
        };
        let (p, o) = (q.predicate.as_str(), &q.object);
        let (p, o): (String, Term) = match p {
            _ if p == rdf::TYPE.as_str() && named(o) == Some(&t("TemporalAssertion")) => {
                return None
            }
            _ if p == rdf::TYPE.as_str() && named(o) == Some(&t("Closure")) => (
                p.to_string(),
                NamedNode::new_unchecked(old::DL_CLOSURE).into(),
            ),
            _ if p == t("supersedes") => (old::DL_CLOSES_VERSION.to_string(), o.clone()),
            _ if p == t("closes") => (old::DL_CLOSES.to_string(), clock(o)),
            _ if p == t("recordedFrom") && closure_subject(q) => {
                (PROV_GENERATED_AT_TIME.to_string(), o.clone())
            }
            _ if p == t("validFrom") && closure_subject(q) => {
                (old::DL_VALID_UNTIL.to_string(), o.clone())
            }
            _ if p == t("validFrom") => (old::TEMPORAL_VALID_FROM.to_string(), o.clone()),
            _ if p == t("recordedFrom") => (old::TEMPORAL_RECORDED_FROM.to_string(), o.clone()),
            _ => (p.to_string(), o.clone()),
        };
        Some(Quad::new(
            q.subject.clone(),
            NamedNode::new_unchecked(p),
            o,
            q.graph_name.clone(),
        ))
    }

    thread_local! {
        static CLOSURES: std::cell::RefCell<HashSet<String>> = std::cell::RefCell::new(HashSet::new());
    }
    fn closure_subject(q: &Quad) -> bool {
        CLOSURES.with(|c| c.borrow().contains(&q.subject.to_string()))
    }

    /// Production size: 158,635 versions, 15 valid-time closures built through the
    /// production builders, turned into the v2 form, rewritten and verified.
    /// `cargo test -p visionclaw-adapters --release -- --ignored production_size`
    #[test]
    #[ignore = "production-size rehearsal: tens of seconds and a few GB"]
    fn production_size_rehearsal() {
        use crate::provenance_writer::{
            build_assertion_version, build_closure, AssertionInput, ClosureInput,
        };
        use chrono::TimeZone;
        let agent = "did:nostr:11ed64225dd5e2c5e18f61ad43d5ad9272d08739d3a20dd25886197b0738663c";
        let day = |d, h| Utc.with_ymd_and_hms(2026, 11, d, h, 0, 0).unwrap();
        let mut v3: Vec<Quad> = Vec::new();
        for i in 0..158_635u32 {
            let v = build_assertion_version(&AssertionInput {
                subject: format!("urn:ngm:class:s{i}"),
                predicate: "http://www.w3.org/2000/01/rdf-schema#subClassOf".into(),
                object: "urn:ngm:class:o".into(),
                valid_from: day(19, 13),
                generated_at: day(19, 13),
                activity_urn: "urn:visionclaw:execution:scale".into(),
                agent_iri: agent.into(),
            })
            .unwrap();
            v3.extend(v.provenance_quads);
            if i < 15 {
                let c = build_closure(
                    &v.version,
                    &ClosureInput {
                        clocks: vec![Clock::ValidTime],
                        valid_until: Some(day(20, 8)),
                        recorded_at: day(20, 8),
                        activity_urn: "urn:visionclaw:execution:scale-2".into(),
                        agent_iri: agent.into(),
                        reason: None,
                    },
                )
                .unwrap();
                CLOSURES.with(|s| s.borrow_mut().insert(format!("<{}>", c.closure_iri)));
                v3.extend(c.provenance_quads);
            }
        }
        let store = Store::new().unwrap();
        store.extend(v3.iter().filter_map(to_v2)).unwrap();
        assert_eq!(detect(&store).unwrap(), Form::V2);
        let started = std::time::Instant::now();
        let report = run(&store, &apply(158_635, 15)).unwrap();
        eprintln!(
            "{}\nrewrite at production size: {:?}",
            report.lines.join("\n"),
            started.elapsed()
        );
        let expected = Store::new().unwrap();
        expected.extend(v3).unwrap();
        assert_eq!(
            dump(&store),
            dump(&expected),
            "round trip: v3 -> v2 -> rewrite == v3"
        );
        let clean = Instant::now();
        assert!(!legacy_forms(&store).unwrap().any());
        eprintln!(
            "boot guard on a clean store of {} quads: {:?}",
            store.len().unwrap(),
            clean.elapsed()
        );
    }

    fn put(store: &Store, s: &str, p: &str, o: Term, g: &str) {
        store
            .insert(&Quad::new(
                NamedNode::new_unchecked(s),
                NamedNode::new_unchecked(p),
                o,
                NamedNode::new_unchecked(g),
            ))
            .unwrap();
    }

    fn lit(v: &str) -> Term {
        Literal::new_simple_literal(v).into()
    }
}
