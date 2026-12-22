//! The provenance records other crates test against, checked against the writer.
//!
//! `fixtures/provenance_records.nq` holds four records exactly as
//! [`build_activity_quads`] makes them, one block each. `visionclaw-backup`
//! proves on it that a restored provenance graph stays append-only (ADR-2103):
//! it may not link this crate (ADR-2005), so this test is what ties the file to
//! the server's writer.

use visionclaw_adapters::provenance_emitter::{build_activity_quads, ActivityRecord};

const FIXTURE: &str = include_str!("fixtures/provenance_records.nq");

fn record(n: u32) -> ActivityRecord {
    ActivityRecord {
        activity_urn: format!("urn:visionclaw:execution:sha256-12-{n:012x}"),
        agent_did: format!("did:nostr:{}", "a".repeat(64)),
        timestamp: format!("2026-12-21T12:00:{n:02}Z"),
        action: "enrich".to_owned(),
        derivation: "asserted".to_owned(),
        used: Some(format!("urn:visionclaw:concept:test:source-{n}")),
        generated: Some(format!("urn:visionclaw:concept:test:output-{n}")),
        informed_by: n
            .checked_sub(1)
            .map(|prior| format!("urn:visionclaw:execution:sha256-12-{prior:012x}")),
    }
}

#[test]
fn the_fixture_is_what_the_writer_makes() {
    let written: Vec<String> = (0..4)
        .map(|n| {
            build_activity_quads(&record(n))
                .expect("a valid record")
                .iter()
                .map(|quad| format!("{quad} .\n"))
                .collect()
        })
        .collect();
    let written = written.join("\n");
    assert_eq!(
        FIXTURE, written,
        "the writer changed: put its new output in the fixture"
    );
}
