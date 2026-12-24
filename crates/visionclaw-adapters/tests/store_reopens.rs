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
