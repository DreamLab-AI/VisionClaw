//! The server's own provenance writer against a restored store (ADR-2103
//! acceptance item 2). It lives here because only the server owns both the
//! writer and the backup tool; neither crate may depend on the other (ADR-2005).

use oxigraph::model::NamedNode;
use oxigraph::store::Store;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::fs;
use visionclaw_adapters::oxigraph_ontology_repository::GRAPH_PROVENANCE;
use visionclaw_adapters::provenance_emitter::{reify_activity, ActivityRecord};
use visionclaw_backup::{
    backup, restore, BackupRequest, OxigraphSource, OPTIONAL_SQLITE, REQUIRED_SQLITE,
};

fn iri(s: &str) -> NamedNode {
    NamedNode::new(s).expect("valid IRI")
}

struct Fixture {
    _root: tempfile::TempDir,
    data: std::path::PathBuf,
    dest: std::path::PathBuf,
}

/// A data directory with every SQLite store the backup looks for.
fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let dest = root.path().join("nas");
    fs::create_dir_all(&data).expect("mkdir");
    for name in REQUIRED_SQLITE.iter().chain(&OPTIONAL_SQLITE) {
        Connection::open(data.join(name))
            .and_then(|c| c.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY);"))
            .expect("sqlite store");
    }
    Fixture {
        _root: root,
        data,
        dest,
    }
}

fn request(f: &Fixture) -> BackupRequest {
    BackupRequest {
        data_dir: f.data.clone(),
        oxigraph: OxigraphSource::Store(None),
        dest_root: f.dest.clone(),
        keep: 14,
    }
}

/// Every statement of the server's provenance graph. The writer mints only IRIs
/// and literals there, so the statements compare exactly, with no blank nodes.
fn provenance_statements(store: &Store) -> BTreeSet<String> {
    store
        .quads_for_pattern(
            None,
            None,
            None,
            Some(iri(GRAPH_PROVENANCE).as_ref().into()),
        )
        .map(|quad| quad.expect("quad").to_string())
        .collect()
}

fn activity(n: u32) -> ActivityRecord {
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

/// ADR-2103 acceptance item 2: the provenance graph is append-only, and stays so
/// across a restore. The server's own writer fills the graph, a run is restored,
/// and the writer carries on in the restored store. Nothing recorded before the
/// backup may be missing or altered at any later point, including after a second
/// backup and restore, and replaying an old record must not add a variant of it.
#[test]
fn provenance_stays_append_only_after_a_restore() {
    let f = fixture();
    let recorded = {
        let store = Store::open(f.data.join("oxigraph")).expect("open live store");
        for n in 0..3 {
            reify_activity(&store, &activity(n)).expect("record before the backup");
        }
        provenance_statements(&store)
    };
    assert!(recorded.len() > 30, "three full records: {recorded:?}");

    let first = backup(&request(&f)).expect("first backup");
    let target = f.dest.join("restored");
    restore(&first.run_dir, &target).expect("first restore");

    let grown = {
        let store = Store::open(target.join("oxigraph")).expect("open restored store");
        assert_eq!(
            provenance_statements(&store),
            recorded,
            "the restore must reproduce the provenance graph exactly"
        );
        reify_activity(&store, &activity(0)).expect("replay an old record");
        assert_eq!(
            provenance_statements(&store),
            recorded,
            "replaying a restored record must change nothing"
        );
        reify_activity(&store, &activity(3)).expect("append after the restore");
        provenance_statements(&store)
    };
    assert!(
        grown.is_superset(&recorded),
        "an append after the restore must keep every earlier statement"
    );
    let added: Vec<&String> = grown.difference(&recorded).collect();
    assert!(!added.is_empty(), "the append must be stored");
    assert!(
        added
            .iter()
            .all(|s| s.contains("00000000003") || s.contains("-3>")),
        "only the new record may be added: {added:?}"
    );

    // The recovered store is itself backed up and restored.
    let mut again = request(&f);
    again.oxigraph = OxigraphSource::Store(Some(target.join("oxigraph")));
    again.dest_root = f.dest.join("second");
    let second = backup(&again).expect("second backup");
    let target = f.dest.join("restored-again");
    restore(&second.run_dir, &target).expect("second restore");
    let store = Store::open(target.join("oxigraph")).expect("open second restore");
    assert_eq!(provenance_statements(&store), grown);
}
