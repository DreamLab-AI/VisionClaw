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
//!   (ADR-2219 Decision 1), recorded so the effect on the shapes is visible.
//!
//! `scripts/check-temporal-conformance.sh` runs this test and validates both
//! files with Jena `shacl validate`. The history covers a valid-time close, a
//! recorded-time close, one record closing both clocks, and a correction with a
//! replacement version. Every closed version is in the file, because upstream's
//! `temporal:supersedes` class check only sees records loaded for validation.

use std::path::PathBuf;

use chrono::{DateTime, TimeZone, Utc};
use oxigraph::model::{Quad, Triple};
use oxigraph::store::Store;

use visionclaw_adapters::provenance_writer::{
    build_assertion_version, build_closure, build_correction, AssertionInput, AssertionVersion,
    Clock, ClosureInput, CorrectionInput,
};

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

/// The history: seven versions (the correction's replacement included) and four closure records.
fn history() -> Vec<Quad> {
    let mut quads = Vec::new();
    let mut version = |i: AssertionInput| -> AssertionVersion {
        let q = build_assertion_version(&i).unwrap();
        quads.extend(q.provenance_quads.clone());
        q.version
    };
    let open = version(input("open", day(1, 9), day(1, 9)));
    let valid_closed = version(input("valid-closed", day(1, 9), day(1, 9)));
    let recorded_closed = version(input("recorded-closed", day(1, 9), day(1, 9)));
    let both_closed = version(input("both-closed", day(1, 9), day(1, 9)));
    let corrected = version(input("corrected", day(1, 9), day(1, 9)));
    let late = version(input("late-arriving", day(1, 9), day(3, 9)));
    let _ = (&open, &late);

    let mut closures = Vec::new();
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
        closures.push(build_closure(v, &input).unwrap().provenance_quads);
    }
    let correction = build_correction(
        &corrected,
        &CorrectionInput {
            recorded_at: day(8, 9),
            activity_urn: ACTIVITY.into(),
            agent_iri: AGENT.into(),
            reason: Some("corrected".into()),
            replacement: Some(input("corrected", day(1, 9), day(8, 9))),
        },
    )
    .unwrap();
    closures.push(correction.closure.provenance_quads);
    closures.push(correction.replacement.unwrap().provenance_quads);
    quads.extend(closures.into_iter().flatten());
    quads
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

#[test]
fn write_the_history_for_the_shape_check() {
    let quads = history();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("temporal-conformance");
    std::fs::create_dir_all(&dir).unwrap();

    let builders = n_triples(quads.clone());
    std::fs::write(dir.join("builders.nt"), &builders).unwrap();

    let store = Store::new().unwrap();
    store.extend(quads).unwrap();
    let dump = n_triples(store.iter().map(Result::unwrap));
    std::fs::write(dir.join("store-dump.nt"), &dump).unwrap();

    // Sanity: the files carry what the shapes need to see.
    let closures = builders.matches("temporal#Closure>").count();
    assert_eq!(closures, 4, "valid, recorded, both, correction");
    assert!(builders.contains("^^<http://www.w3.org/2001/XMLSchema#dateTimeStamp>"));
    assert!(!builders.contains("generatedAtTime"));
    assert!(dump.contains("^^<http://www.w3.org/2001/XMLSchema#dateTime>"));
    assert!(
        !dump.contains("dateTimeStamp"),
        "Oxigraph 0.4 keeps no dateTimeStamp"
    );
}
