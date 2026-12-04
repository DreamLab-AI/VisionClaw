//! Conformance to upstream's temporal shapes (memory-ontology v0.4.0,
//! `ontologies/temporal-shapes.shacl.ttl`), ADR-2219.
//!
//! This test writes a small history through the PRODUCTION builders and puts two
//! N-Triples files under `$CARGO_TARGET_TMPDIR/temporal-conformance/`:
//!
//! - `builders.nt`: the builders' quads as emitted (`xsd:dateTimeStamp`), which
//!   is the form the conformance claim is made for;
//! - `store-dump.nt`: the same quads after a round trip through Oxigraph 0.4,
//!   which hands every `xsd:dateTimeStamp` back as `xsd:dateTime`
//!   (ADR-2219 Decision 1), recorded so the effect on the shapes is visible;
//! - `export.nt`: [`export_provenance`] of that store, which restores
//!   `xsd:dateTimeStamp` on `temporal:validFrom`/`recordedFrom`. The claim is
//!   that **writer output and this export pass** upstream's shapes;
//! - `held-cases.ttl` and `held-expected.csv`: `(valid time, cut)` cases over the
//!   history and the answer the production evaluator gives, for
//!   upstream's own reference query `held.rq` (see the script).
//!
//! `scripts/check-temporal-conformance.sh` runs this test and validates the
//! files with Jena `shacl validate` and `arq`. The history covers a valid-time close, a
//! recorded-time close, one record closing both clocks, and a correction with a
//! replacement version. Every closed version is in the file, because upstream's
//! `temporal:supersedes` class check only sees records loaded for validation.

use std::path::PathBuf;

use chrono::{DateTime, TimeZone, Utc};
use oxigraph::model::{Quad, Term, Triple};
use oxigraph::sparql::QueryResults;
use oxigraph::store::Store;
use visionclaw_adapters::temporal_vocab::TEMPORAL_VALID_FROM;

use visionclaw_adapters::provenance_writer::{
    build_assertion_version, build_closure, build_correction, effective_valid_to, state_at,
    AssertionInput, AssertionVersion, Clock, ClosureInput, ClosureRecord, CorrectionInput,
};
use visionclaw_adapters::temporal_export::export_provenance;

const AGENT: &str = "did:nostr:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ACTIVITY: &str = "urn:visionclaw:execution:conformance";

fn day(d: u32, h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, d, h, 0, 0).unwrap()
}

fn input(subject: &str, valid: DateTime<Utc>, recorded: DateTime<Utc>) -> AssertionInput {
    AssertionInput {
        subject: format!("urn:ngm:class:{subject}"),
        predicate: "http://www.w3.org/2000/01/rdf-schema#subClassOf".into(),
        object: "urn:ngm:class:device".into(),
        valid_from: valid,
        generated_at: recorded,
        activity_urn: ACTIVITY.into(),
        agent_iri: AGENT.into(),
    }
}

fn closing(clocks: &[Clock], until: Option<DateTime<Utc>>, at: DateTime<Utc>) -> ClosureInput {
    ClosureInput {
        clocks: clocks.to_vec(),
        valid_until: until,
        recorded_at: at,
        activity_urn: ACTIVITY.into(),
        agent_iri: AGENT.into(),
        reason: Some("conformance".into()),
    }
}

/// The history: seven versions (the correction's replacement included) and four
/// closure records, as quads and as the pure values the production evaluator reads.
fn history() -> (Vec<Quad>, Vec<AssertionVersion>, Vec<ClosureRecord>) {
    let mut quads: Vec<Quad> = Vec::new();
    let mut versions: Vec<AssertionVersion> = Vec::new();
    let mut records: Vec<ClosureRecord> = Vec::new();
    let mut add = |i: AssertionInput| -> AssertionVersion {
        let q = build_assertion_version(&i).unwrap();
        quads.extend(q.provenance_quads);
        versions.push(q.version.clone());
        q.version
    };
    let _open = add(input("open", day(1, 9), day(1, 9)));
    let valid_closed = add(input("valid-closed", day(1, 9), day(1, 9)));
    let recorded_closed = add(input("recorded-closed", day(1, 9), day(1, 9)));
    let both_closed = add(input("both-closed", day(1, 9), day(1, 9)));
    let corrected = add(input("corrected", day(1, 9), day(1, 9)));
    let _late = add(input("late-arriving", day(1, 9), day(3, 9)));
    let replacement_input = input("corrected", day(1, 9), day(8, 9));
    let replacement = add(replacement_input.clone());
    let _ = replacement;
    // `add` already emitted the replacement's quads; the correction builder emits them
    // again (same ids), which a set of quads absorbs.

    let mut closure_quads: Vec<Quad> = Vec::new();
    for (v, input) in [
        (
            &valid_closed,
            closing(&[Clock::ValidTime], Some(day(5, 0)), day(5, 9)),
        ),
        (
            &recorded_closed,
            closing(&[Clock::RecordedTime], None, day(6, 9)),
        ),
        (
            &both_closed,
            closing(
                &[Clock::ValidTime, Clock::RecordedTime],
                Some(day(7, 0)),
                day(7, 9),
            ),
        ),
    ] {
        let c = build_closure(v, &input).unwrap();
        closure_quads.extend(c.provenance_quads);
        records.push(c.closure);
    }
    let correction = build_correction(
        &corrected,
        &CorrectionInput {
            recorded_at: day(8, 9),
            activity_urn: ACTIVITY.into(),
            agent_iri: AGENT.into(),
            reason: Some("corrected".into()),
            replacement: Some(replacement_input),
        },
    )
    .unwrap();
    closure_quads.extend(correction.closure.provenance_quads);
    records.push(correction.closure.closure);
    quads.extend(closure_quads);
    (quads, versions, records)
}

fn n_triples(quads: impl IntoIterator<Item = Quad>) -> String {
    let mut lines: Vec<String> = quads
        .into_iter()
        .map(|q| format!("{} .", Triple::from(q)))
        .collect();
    lines.sort();
    lines.dedup();
    lines.join("\n") + "\n"
}

fn stamp(at: &DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Cases for upstream's reference query, and the production evaluator's answers.
fn held_cases(versions: &[AssertionVersion], closures: &[ClosureRecord]) -> (String, String) {
    let ts = [
        day(1, 9),
        day(4, 0),
        day(5, 0),
        day(6, 12),
        day(7, 12),
        day(9, 0),
        day(30, 0),
    ];
    let rs: [Option<DateTime<Utc>>; 8] = [
        None,
        Some(day(2, 0)),
        Some(day(3, 9)),
        Some(day(5, 9)),
        Some(day(6, 9)),
        Some(day(7, 9)),
        Some(day(8, 8)),
        Some(day(8, 9)),
    ];
    let mut cases = String::from(
        "@prefix vec: <https://example.org/vectors#> .\n@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n",
    );
    let mut expected: Vec<String> = Vec::new();
    for (n, (t, r)) in ts
        .iter()
        .flat_map(|t| rs.iter().map(move |r| (t, r)))
        .enumerate()
    {
        cases.push_str(&format!(
            "<urn:case:{n}> a vec:Case ; vec:validAt \"{}\"^^xsd:dateTimeStamp",
            stamp(t)
        ));
        if let Some(r) = r {
            cases.push_str(&format!(
                " ; vec:recordedAsOf \"{}\"^^xsd:dateTimeStamp",
                stamp(r)
            ));
        }
        cases.push_str(" .\n");
        for v in state_at(versions, closures, *t, *r) {
            let end = effective_valid_to(&v.entity_iri, closures, *r).map(|e| stamp(&e));
            expected.push(format!(
                "urn:case:{n},{},{}",
                v.entity_iri,
                end.unwrap_or_default()
            ));
        }
    }
    expected.sort();
    (cases, expected.join("\n") + "\n")
}

#[test]
fn write_the_history_for_the_shape_check() {
    let (quads, versions, closures) = history();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("temporal-conformance");
    std::fs::create_dir_all(&dir).unwrap();

    let builders = n_triples(quads.clone());
    std::fs::write(dir.join("builders.nt"), &builders).unwrap();

    let store = Store::new().unwrap();
    store.extend(quads).unwrap();
    let dump = n_triples(store.iter().map(Result::unwrap));
    std::fs::write(dir.join("store-dump.nt"), &dump).unwrap();

    // The finding behind the export: the store hands the instants back as
    // `xsd:dateTime`, in a dump and in a query result alike.
    let QueryResults::Solutions(rows) = store
        .query(&format!(
            "SELECT ?o WHERE {{ ?s <{TEMPORAL_VALID_FROM}> ?o }}"
        ))
        .unwrap()
    else {
        panic!("SELECT")
    };
    for row in rows {
        let Some(Term::Literal(l)) = row.unwrap().get("o").cloned() else {
            panic!("not a literal")
        };
        assert_eq!(l.datatype(), oxigraph::model::vocab::xsd::DATE_TIME);
    }

    let export = n_triples(export_provenance(&store).unwrap());
    std::fs::write(dir.join("export.nt"), &export).unwrap();

    let (cases, expected) = held_cases(&versions, &closures);
    std::fs::write(dir.join("held-cases.ttl"), cases).unwrap();
    std::fs::write(dir.join("held-expected.csv"), expected).unwrap();

    // Sanity: the files carry what the shapes need to see.
    assert_eq!(builders.matches("temporal#Closure>").count(), 4);
    assert!(builders.contains("^^<http://www.w3.org/2001/XMLSchema#dateTimeStamp>"));
    assert!(!builders.contains("generatedAtTime"));
    assert!(dump.contains("^^<http://www.w3.org/2001/XMLSchema#dateTime>"));
    assert!(
        !dump.contains("dateTimeStamp"),
        "Oxigraph 0.4 keeps no dateTimeStamp"
    );
    assert_eq!(
        export, builders,
        "the export restores exactly what the builders wrote"
    );
    // Every closure, recorded-time-only included, carries a validFrom and a recordedFrom.
    for c in &closures {
        for p in ["validFrom", "recordedFrom"] {
            assert!(
                builders.contains(&format!(
                    "<{}> <https://w3id.org/agent-memory/temporal#{p}>",
                    c.closure_iri
                )),
                "{} lacks {p}",
                c.closure_iri
            );
        }
    }
}
