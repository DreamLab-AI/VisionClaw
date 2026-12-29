//! Recovery point and recovery time, measured (ADR-2103 Decision item 2).
//!
//! One drill holds a store open as the server does, keeps appending provenance to
//! it, takes a server-side checkpoint, backs that checkpoint up, treats the live
//! store as lost the moment the run is published, restores the run into an empty
//! directory and carries on writing there.
//!
//! [`a_drill_loses_only_what_was_written_after_the_checkpoint_began`] asserts the
//! guarantee on a small store. [`measure_rpo_and_rto`] prints the figures quoted
//! in `docs/DATA-authority-erasure.md`; it is ignored because it takes minutes
//! and its result depends on the machine:
//!
//! ```text
//! VISIONCLAW_DRILL_QUADS=3561085 VISIONCLAW_DRILL_RUNS=3 TMPDIR=<disk to measure> \
//!   cargo test --release -p visionclaw-backup --test recovery_objectives \
//!   -- --ignored --nocapture
//! ```

use oxigraph::io::RdfFormat;
use oxigraph::model::vocab::{rdf, xsd};
use oxigraph::model::{Literal, NamedNode, Quad, Term};
use oxigraph::store::Store;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use visionclaw_backup::{
    backup, checkpoint, restore, BackupRequest, OxigraphSource, SetBy, OPTIONAL_SQLITE,
    REQUIRED_SQLITE,
};

/// Gap between two provenance records of the drill's writer.
const WRITE_INTERVAL: Duration = Duration::from_millis(20);
const SQLITE_ROWS: usize = 1_000;
/// The server's provenance graph.
const GRAPH_PROVENANCE: &str = "urn:ngm:graph:provenance";
const EXECUTION: &str = "urn:visionclaw:execution:sha256-12-";

/// What one drill measured.
struct Drill {
    quads: u64,
    dump_bytes: u64,
    checkpoint: Duration,
    backup: Duration,
    /// Age of the recovery point when the run was published: how much writing is
    /// lost if the live store dies at that instant.
    recovery_point_age: Duration,
    /// Restore, which verifies the run first and checks each store after it.
    restore: Duration,
    /// Opening the restored store, reading the provenance graph and appending.
    first_write: Duration,
    writes_lost: usize,
}

impl Drill {
    fn recovery_time(&self) -> Duration {
        self.restore + self.first_write
    }
}

/// Appends one record, in one transaction, with the six statements the server's
/// writer makes for an activity that names no source or output. This crate
/// links no other member (ADR-2005).
fn append(store: &Store, n: u64) {
    let iri = |s: &str| NamedNode::new(s).expect("valid IRI");
    let prov = |s: &str| iri(&format!("http://www.w3.org/ns/prov#{s}"));
    let own = |s: &str| iri(&format!("https://narrativegoldmine.com/ns/v1#{s}"));
    let a = rdf::TYPE.into_owned();
    let activity = iri(&format!("{EXECUTION}{n:012x}"));
    let agent = iri(&format!("did:nostr:{}", "b".repeat(64)));
    let started = Literal::new_typed_literal("2026-12-21T12:00:00Z", xsd::DATE_TIME);
    let statements: [(&NamedNode, NamedNode, Term); 6] = [
        (&activity, a.clone(), prov("Activity").into()),
        (&activity, prov("wasAssociatedWith"), agent.clone().into()),
        (&agent, a, prov("Agent").into()),
        (&activity, prov("startedAtTime"), started.into()),
        (
            &activity,
            own("action"),
            Literal::new_simple_literal("enrich").into(),
        ),
        (
            &activity,
            own("derivation"),
            Literal::new_simple_literal("asserted").into(),
        ),
    ];
    let graph = iri(GRAPH_PROVENANCE);
    store
        .extend(
            statements
                .into_iter()
                .map(|(s, p, o)| Quad::new(s.clone(), p, o, graph.clone())),
        )
        .expect("append");
}

/// Fills a store with `quads` synthetic statements: labels and links in a named
/// knowledge graph, about 90 bytes of N-Quads each.
fn seed_store(dir: &Path, quads: u64) {
    let store = Store::open(dir).expect("open store");
    let mut buffer = Vec::new();
    for n in 0..quads {
        let subject = n / 4;
        if n % 4 == 0 {
            writeln!(
                buffer,
                "<urn:node:{subject}> <http://www.w3.org/2000/01/rdf-schema#label> \
                 \"node number {subject}\" <urn:ngm:graph:knowledge> ."
            )
        } else {
            writeln!(
                buffer,
                "<urn:node:{subject}> <urn:p:links-{}> <urn:node:{}> <urn:ngm:graph:knowledge> .",
                n % 4,
                n.wrapping_mul(7_919) % quads
            )
        }
        .expect("write to memory");
        if buffer.len() > (64 << 20) || n + 1 == quads {
            store
                .bulk_loader()
                .load_from_reader(RdfFormat::NQuads, Cursor::new(std::mem::take(&mut buffer)))
                .expect("seed the store");
        }
    }
}

fn seed_sqlite(path: &Path) {
    let mut conn = Connection::open(path).expect("open sqlite");
    conn.execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT);")
        .expect("schema");
    let tx = conn.transaction().expect("transaction");
    for i in 0..SQLITE_ROWS {
        tx.execute(
            "INSERT INTO items (label) VALUES (?1)",
            [format!("row {i}")],
        )
        .expect("insert");
    }
    tx.commit().expect("commit");
}

/// The drill writer's records present in a store.
fn records_in(store: &Store) -> BTreeSet<u64> {
    let graph = NamedNode::new(GRAPH_PROVENANCE).expect("graph IRI");
    store
        .quads_for_pattern(None, None, None, Some(graph.as_ref().into()))
        .filter_map(|quad| {
            let subject = quad.expect("quad").subject.to_string();
            let hex = subject
                .strip_prefix(&format!("<{EXECUTION}"))?
                .strip_suffix('>')?
                .to_owned();
            Some(u64::from_str_radix(&hex, 16).expect("record number"))
        })
        .collect()
}

fn drill(quads: u64) -> Drill {
    let root = tempfile::tempdir().expect("tempdir");
    let data = root.path().join("data");
    let checkpoints = root.path().join("checkpoints");
    fs::create_dir_all(&data).expect("mkdir");
    seed_store(&data.join("oxigraph"), quads);
    for name in REQUIRED_SQLITE.iter().chain(&OPTIONAL_SQLITE) {
        seed_sqlite(&data.join(name));
    }

    let server = Store::open(data.join("oxigraph")).expect("hold the store like the server");
    let stop = AtomicBool::new(false);
    // `committed` holds the instant each acknowledged record was committed.
    let (committed, began, checkpoint_took, backup_took, published, outcome) =
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                let mut committed: Vec<Instant> = Vec::new();
                while !stop.load(Ordering::Acquire) {
                    append(&server, committed.len() as u64);
                    committed.push(Instant::now());
                    std::thread::sleep(WRITE_INTERVAL);
                }
                committed
            });
            // Let some history build up before the checkpoint.
            std::thread::sleep(WRITE_INTERVAL * 10);

            let began = Instant::now();
            let written = checkpoint::write(&server, &checkpoints).map(|_| began.elapsed());
            let backup_began = Instant::now();
            let outcome = backup(&BackupRequest {
                data_dir: data.clone(),
                oxigraph: OxigraphSource::Checkpoint {
                    dir: checkpoints.clone(),
                    max_age: Duration::from_secs(24 * 3600),
                },
                dest_root: root.path().join("nas"),
                keep: 14,
                allow_empty: false,
                set_by: SetBy::default(),
            });
            let published = Instant::now();
            // Stop the writer before unwrapping, so a failure cannot hang the scope.
            stop.store(true, Ordering::Release);
            let committed = writer.join().expect("writer");
            (
                committed,
                began,
                written.expect("checkpoint"),
                published - backup_began,
                published,
                outcome.expect("backup"),
            )
        });
    drop(server);
    fs::remove_dir_all(&data).expect("lose the live store");

    let target = root.path().join("restored");
    let restore_began = Instant::now();
    let (_, manifest) = restore(&outcome.run_dir, &target).expect("restore");
    let restore_took = restore_began.elapsed();
    let first_write_began = Instant::now();
    let restored = Store::open(target.join("oxigraph")).expect("open restored store");
    let recovered = records_in(&restored);
    append(&restored, u64::from(u32::MAX));
    let first_write = first_write_began.elapsed();

    // The recovered records are an unbroken prefix of what was written.
    let kept = recovered.len();
    assert_eq!(
        recovered,
        (0..kept as u64).collect::<BTreeSet<_>>(),
        "recovered history must have no gap"
    );
    let before_checkpoint = committed.iter().filter(|at| **at < began).count();
    assert!(
        before_checkpoint > 0,
        "the drill must write before it checkpoints"
    );
    assert!(
        kept >= before_checkpoint,
        "{before_checkpoint} records were committed before the checkpoint began, {kept} recovered"
    );
    let before_publication = committed.iter().filter(|at| **at <= published).count();
    let recovery_point_age = committed.get(kept).map_or(Duration::ZERO, |lost| {
        published.saturating_duration_since(*lost)
    });

    let dump = manifest
        .artefacts
        .iter()
        .find(|a| a.name == "oxigraph.nq")
        .expect("Oxigraph artefact");
    Drill {
        quads: manifest
            .oxigraph_checkpoint
            .as_ref()
            .expect("checkpoint record")
            .triples,
        dump_bytes: dump.bytes.expect("the dump is counted"),
        checkpoint: checkpoint_took,
        backup: backup_took,
        recovery_point_age,
        restore: restore_took,
        first_write,
        writes_lost: before_publication.saturating_sub(kept),
    }
}

#[test]
fn a_drill_loses_only_what_was_written_after_the_checkpoint_began() {
    let figures = drill(2_000);
    assert!(figures.quads >= 2_000);
    assert!(
        figures.recovery_point_age <= figures.checkpoint + figures.backup,
        "the recovery point is never older than the checkpoint that made it"
    );
}

#[test]
#[ignore = "a measurement, not a check: minutes long and machine dependent"]
fn measure_rpo_and_rto() {
    let setting = |name: &str, default: u64| -> u64 {
        std::env::var(name).map_or(default, |v| v.parse().expect("a whole number"))
    };
    let quads = setting("VISIONCLAW_DRILL_QUADS", 200_000);
    for run in 1..=setting("VISIONCLAW_DRILL_RUNS", 3) {
        let load = fs::read_to_string("/proc/loadavg").unwrap_or_default();
        let d = drill(quads);
        println!(
            "run {run}: quads={} dump_mib={:.0} checkpoint_s={:.2} backup_s={:.2} \
             recovery_point_age_s={:.2} writes_lost={} restore_s={:.2} first_write_s={:.3} \
             recovery_time_s={:.2} load_before={}",
            d.quads,
            d.dump_bytes as f64 / f64::from(1 << 20),
            d.checkpoint.as_secs_f64(),
            d.backup.as_secs_f64(),
            d.recovery_point_age.as_secs_f64(),
            d.writes_lost,
            d.restore.as_secs_f64(),
            d.first_write.as_secs_f64(),
            d.recovery_time().as_secs_f64(),
            load.split(' ').next().unwrap_or("unknown"),
        );
    }
}
