# Oxigraph 0.4.11, patched

The published crate (sha256 `86b57a5334aab94d88e1d24b238c093c5efb0d309614b16ac920f23ad77ee77d`, upstream commit
`3f27c43d211320a3e0f15e5d1f21c8bd386dcb19`) without its tests and benches, and with one setting changed.
Decision: ADR-2253.

## The change

`src/storage/rocksdb_wrapper.rs`: `rocksdb_options_set_recycle_log_file_num(options, 10)` is now `0`.

Upstream's comment there reads "We do not keep more than 10 log files", but the option does something
else: RocksDB reuses up to 10 write-ahead logs. After a flush and a restart, it can take what is left in a
reused log for damage and refuse to open the store: "SST file is ahead of WALs".

`Cargo.toml` has no tests, benches or dev-dependencies, and `publish = false`.

## Check it against upstream

```sh
diff -r crates/oxigraph/src "$(find ~/.cargo/registry/src -maxdepth 2 -name oxigraph-0.4.11)/src"
```

It shows the one setting and its comment.

## Raising the version

Copy the new release, make the change again if upstream still reuses logs (0.5.14 does), and raise the
version in the root `Cargo.toml`. Two tests in `crates/visionclaw-adapters/tests/store_reopens.rs` guard it:

- `the_lock_file_builds_the_bundled_oxigraph` fails when the build takes Oxigraph from a registry, also when
  Cargo ignores the patch because the versions differ, which is only a warning.
- `a_flushed_store_opens_again` shows the fault itself, but only in 0.4.11: unpatched 0.5.14 passes it.
