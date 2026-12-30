//! N-Quads dump and reload of an Oxigraph store.

use crate::regular;
use anyhow::{bail, Context, Result};
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::{GraphNameRef, NamedNodeRef};
use oxigraph::store::Store;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

/// Writer that hashes and counts what passes through it.
struct Tally<W: Write> {
    inner: W,
    hasher: Sha256,
    bytes: u64,
    lines: u64,
}

impl<W: Write> Write for Tally<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(buf)?;
        let chunk = &buf[..written];
        self.hasher.update(chunk);
        self.bytes += written as u64;
        // N-Quads is one statement per line and escapes newlines inside literals.
        self.lines += chunk.iter().filter(|b| **b == b'\n').count() as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Facts about a finished dump.
pub(crate) struct DumpFacts {
    pub bytes: u64,
    pub sha256: String,
    pub quads: u64,
}

/// How the source store is opened.
#[derive(Clone, Copy)]
pub(crate) enum Access {
    /// A live or stopped store: opened read-write because Oxigraph forbids a
    /// read-only reader beside a live writer, so a store locked by a running
    /// server fails by name instead of being read unsafely.
    ReadWrite,
    /// A server checkpoint: nobody writes to it, and a read-only open leaves the
    /// artefact being copied untouched.
    ReadOnly,
}

/// Dumps every graph of the store at `store_dir` to `out` as N-Quads.
pub(crate) fn dump(store_dir: &Path, out: &Path, access: Access) -> Result<DumpFacts> {
    if !store_dir.join("CURRENT").is_file() {
        bail!(
            "{} is not an Oxigraph store (no RocksDB CURRENT file)",
            store_dir.display()
        );
    }
    let opened = match access {
        Access::ReadWrite => Store::open(store_dir),
        Access::ReadOnly => Store::open_read_only(store_dir),
    };
    let store = opened.with_context(|| {
        format!(
            "cannot open Oxigraph store {}: if the server is running it holds the lock; \
             stop it or back up the server's checkpoint directory (--checkpoint-dir) instead",
            store_dir.display()
        )
    })?;
    let file = File::create(out).with_context(|| format!("creating {}", out.display()))?;
    let tally = Tally {
        inner: BufWriter::new(file),
        hasher: Sha256::new(),
        bytes: 0,
        lines: 0,
    };
    // `dump_to_writer` iterates one read snapshot, so the dump is consistent.
    let mut tally = store
        .dump_to_writer(RdfFormat::NQuads, tally)
        .context("dumping Oxigraph as N-Quads")?;
    tally.flush()?;
    let file = tally
        .inner
        .into_inner()
        .map_err(|e| anyhow::anyhow!("flushing dump: {e}"))?;
    file.sync_all()?;
    let expected = store.len().context("counting quads")? as u64;
    if expected != tally.lines {
        bail!(
            "dump holds {} quads but the store reports {expected}; \
             the store changed during the dump",
            tally.lines
        );
    }
    Ok(DumpFacts {
        bytes: tally.bytes,
        sha256: format!("{:x}", tally.hasher.finalize()),
        quads: tally.lines,
    })
}

/// Loads an N-Quads dump into a new store at `store_dir`; returns the quad count.
pub(crate) fn load(dump: &Path, store_dir: &Path) -> Result<u64> {
    let store = Store::open(store_dir)
        .with_context(|| format!("creating Oxigraph store {}", store_dir.display()))?;
    let reader =
        BufReader::new(regular::open(dump).with_context(|| format!("opening {}", dump.display()))?);
    // Parsed here and handed over as quads: the store's own loaders give blank nodes new
    // labels, and the restored graph has to be the dumped one.
    store
        .bulk_loader()
        .load_ok_quads::<_, anyhow::Error>(
            RdfParser::from_format(RdfFormat::NQuads).for_reader(reader),
        )
        .context("loading N-Quads")?;
    check_provenance(&store, dump)?;
    Ok(store.len()? as u64)
}

/// The server's append-only provenance graph.
const GRAPH_PROVENANCE: &str = "urn:ngm:graph:provenance";

/// Fails unless the provenance graph of `store` is exactly the one in `dump`.
///
/// The graph is append-only and cannot be derived from anything else (ADR-2016), so a restore
/// that loses or rewrites a statement of it must not pass, even when the number of quads is
/// still right. Returns the number of statements in the graph.
fn check_provenance(store: &Store, dump: &Path) -> Result<u64> {
    let graph = NamedNodeRef::new_unchecked(GRAPH_PROVENANCE);
    // The dump's statements go through a store of their own, so that both sides hold each term
    // as Oxigraph keeps it.
    let dumped = Store::new()?;
    let file = regular::open(dump).with_context(|| format!("opening {}", dump.display()))?;
    for quad in RdfParser::from_format(RdfFormat::NQuads).for_reader(BufReader::new(file)) {
        let quad = quad.with_context(|| format!("reading {}", dump.display()))?;
        if quad.graph_name.as_ref() == GraphNameRef::from(graph) {
            dumped.insert(&quad)?;
        }
    }
    let expected = dumped.len()? as u64;
    let mut held = 0u64;
    for quad in store.quads_for_pattern(None, None, None, Some(graph.into())) {
        if !dumped.contains(&quad?)? {
            bail!("the restored provenance graph holds a statement that the dump does not");
        }
        held += 1;
    }
    if held != expected {
        bail!("the restored provenance graph holds {held} statements, the dump holds {expected}");
    }
    Ok(held)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxigraph::model::{BlankNode, GraphNameRef, Literal, NamedNode, Quad};

    fn statement(graph: &str, subject: &str, value: &str) -> Quad {
        Quad::new(
            NamedNode::new_unchecked(format!("urn:test:{subject}")),
            NamedNode::new_unchecked("urn:test:said"),
            Literal::new_simple_literal(value),
            NamedNode::new_unchecked(graph),
        )
    }

    /// A dump of two provenance statements and one other, and a store loaded from it.
    fn restored() -> (tempfile::TempDir, std::path::PathBuf, Store) {
        let dir = tempfile::tempdir().unwrap();
        let source = Store::new().unwrap();
        for quad in [
            statement(GRAPH_PROVENANCE, "a", "first"),
            statement(GRAPH_PROVENANCE, "b", "a line\nbreak and \"quotes\""),
            statement("urn:test:graph", "c", "elsewhere"),
        ] {
            source.insert(&quad).unwrap();
        }
        let dump = dir.path().join("oxigraph.nq");
        source
            .dump_to_writer(RdfFormat::NQuads, File::create(&dump).unwrap())
            .unwrap();
        let store = Store::new().unwrap();
        store
            .load_from_reader(RdfFormat::NQuads, File::open(&dump).unwrap())
            .unwrap();
        (dir, dump, store)
    }

    #[test]
    fn a_faithful_restore_keeps_the_provenance_graph() {
        let (_dir, dump, store) = restored();
        assert_eq!(check_provenance(&store, &dump).unwrap(), 2);
    }

    #[test]
    fn a_rewritten_statement_fails_although_the_count_is_right() {
        let (_dir, dump, store) = restored();
        store
            .remove(&statement(GRAPH_PROVENANCE, "a", "first"))
            .unwrap();
        store
            .insert(&statement(GRAPH_PROVENANCE, "a", "rewritten"))
            .unwrap();
        assert_eq!(store.len().unwrap(), 3);
        let err = check_provenance(&store, &dump).unwrap_err().to_string();
        assert!(err.contains("provenance"), "{err}");
    }

    #[test]
    fn a_statement_the_dump_does_not_have_fails() {
        let (_dir, dump, store) = restored();
        store
            .insert(&statement(GRAPH_PROVENANCE, "d", "added"))
            .unwrap();
        let graph = NamedNode::new_unchecked(GRAPH_PROVENANCE);
        let held = store
            .quads_for_pattern(None, None, None, Some(GraphNameRef::from(graph.as_ref())))
            .count();
        assert_eq!(held, 3);
        assert!(check_provenance(&store, &dump).is_err());
    }

    /// A blank node keeps its label through a restore, so a faithful one is not taken for a
    /// change. Oxigraph's own loaders give blank nodes new labels.
    #[test]
    fn a_blank_node_in_the_provenance_graph_is_restored_under_its_label() {
        let dir = tempfile::tempdir().unwrap();
        let source = Store::new().unwrap();
        let node = BlankNode::new_unchecked("record1");
        let graph = NamedNode::new_unchecked(GRAPH_PROVENANCE);
        let said = Quad::new(
            node,
            NamedNode::new_unchecked("urn:test:said"),
            Literal::new_simple_literal("first"),
            graph,
        );
        source.insert(&said).unwrap();
        let dumped = dir.path().join("oxigraph.nq");
        source
            .dump_to_writer(RdfFormat::NQuads, File::create(&dumped).unwrap())
            .unwrap();
        let target = dir.path().join("restored");
        assert_eq!(load(&dumped, &target).unwrap(), 1);
        assert!(Store::open(&target).unwrap().contains(&said).unwrap());
    }
}
