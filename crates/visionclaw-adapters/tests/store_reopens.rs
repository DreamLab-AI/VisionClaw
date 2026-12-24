//! The graph store opens again after a flush (ADR-2253). Upstream Oxigraph lets RocksDB reuse its logs,
//! and then this sequence ends in "SST file is ahead of WALs" every time.

use oxigraph::model::{GraphName, Literal, NamedNode, Quad};
use oxigraph::store::Store;

fn write(store: &Store, session: usize) {
    let quads = (0..3).map(|n| {
        Quad::new(
            NamedNode::new_unchecked(format!("urn:test:{session}:{n}")),
            NamedNode::new_unchecked("urn:test:p"),
            Literal::from(n),
            GraphName::DefaultGraph,
        )
    });
    store.extend(quads).unwrap();
}

#[test]
fn a_flushed_store_opens_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    write(&store, 0);
    store.flush().unwrap();
    drop(store);

    // The first start after the flush writes nothing.
    drop(Store::open(dir.path()).unwrap());

    for session in 1..6 {
        let store = Store::open(dir.path()).expect("the store opens");
        assert_eq!(store.len().unwrap(), 3 * session);
        write(&store, session);
        store.flush().unwrap();
    }
}

/// Fails on a lost patch however it is lost. The sequence above only shows the fault in the release it
/// was written against: with upstream 0.5.14, which still reuses logs, it passes. A patch that Cargo
/// ignores also leaves the build working, with one warning.
#[test]
fn the_lock_file_builds_the_bundled_oxigraph() {
    let lock = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock"))
        .expect("the workspace lock file");
    let stores: Vec<&str> = lock
        .split("[[package]]")
        .filter(|package| package.contains("\nname = \"oxigraph\"\n"))
        .collect();
    assert_eq!(stores.len(), 1, "one oxigraph in the build: {stores:?}");
    assert!(
        !stores[0].contains("\nsource = "),
        "oxigraph comes from a registry, not from crates/oxigraph: {}",
        stores[0]
    );
}

/// `Store::backup` flushes the store it copies, so the server's checkpoint task (at start, then every
/// six hours) has flushed live stores since before the flush after a sync (ADR-2253, context).
#[test]
fn a_checkpoint_flushes_the_live_store() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("live")).unwrap();
    write(&store, 0);
    store.backup(dir.path().join("checkpoint")).unwrap();

    let tables = dir.path().join("tables");
    std::fs::create_dir(&tables).unwrap();
    for entry in std::fs::read_dir(dir.path().join("live")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "log") {
            std::fs::copy(&path, tables.join(path.file_name().unwrap())).unwrap();
        }
    }
    drop(store);
    assert_eq!(Store::open(&tables).unwrap().len().unwrap(), 3);
}
