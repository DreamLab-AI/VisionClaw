---
id: ADR-2253
title: The graph store does not reuse its write-ahead logs
date: 2026-12-24
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 6c1981b2a431abb53ba2bd82c24a280b63cabd40
verified_paths: [Cargo.toml, crates/oxigraph/src/storage/rocksdb_wrapper.rs, crates/visionclaw-adapters/tests/store_reopens.rs]
owner: jjohare
review_trigger: Any change of the Oxigraph version
repo: visionclaw
evidence_class: test
acceptance_boundary: Shown on throwaway stores and a lab copy, with exit, close and SIGKILL. Not shown for a power cut, nor on a deployed store.
---

# ADR-2253 — The graph store does not reuse its write-ahead logs

## Context

From #104 the store was flushed after each sync (ADR-2252, point 8). After that the server could refuse
to start: "Failed to open Oxigraph store: Corruption: SST file is ahead of WALs". On a small vault it was
the third start, in two separate tests.

Oxigraph 0.4 and 0.5 hard-code RocksDB's `recycle_log_file_num = 10`, with a comment that shows another
option was meant. A reused log ends in what it held before. If a flush has finished that log and the next
start writes nothing, RocksDB takes the rest for damage and refuses tables that are newer than the log.

## Decision

1. The workspace builds Oxigraph from `crates/oxigraph`: the published 0.4.11 with that setting at 0, and
   nothing else changed. `PATCH.md` there says how to compare it with upstream and how to raise it.
2. The version is raised together with the patch. Cargo ignores a patch whose version does not match, so
   `a_flushed_store_opens_again` guards it: without the patch it fails every time.
3. The flush after a sync stays, and depends on this. So would a bulk load into a store in use, which
   nothing does today: a restore loads into a new one.
4. A store that already refuses is recovered by hand (`docs/how-to/store-backup-restore.md`). The server
   never moves or deletes a log by itself.

## Consequences

- We carry a copy of a dependency: 0.5 MB of source that nobody updates for us. It goes when upstream
  stops reusing logs.
- RocksDB creates a new log file instead of renaming an old one.
- A store written by an unpatched build opens with the patched one, and the other way round.

## Verification

Random runs of 15 short sessions on throwaway stores, each ending in exit, close or SIGKILL. The number of
quads is compared at every start.

| Sessions | Reuse as upstream | No reuse |
|---|---|---|
| Write, no flush | 0 of 80 refuse | |
| Write and flush, the same runs | 52 of 320 | 0 of 320 |
| Three sessions with flushes and reuse, then as given | 0 of 70 (no flush) | 0 of 70 (flush) |
| Checkpoint (`Store::backup`) | 0 of 80 | 0 of 80 |
| Restore (bulk load into a new store), then ordinary use | 0 of 160 | |
| Bulk loads into a store in use | 7 of 80 | 0 of 80 |
| Heavy writing, RocksDB flushes by itself | 0 of 24 | |

No run lost a quad. All 52 refusing stores opened, complete, with the older log set aside.

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**The decision holds.**
