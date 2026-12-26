---
id: ADR-2253
title: The graph store does not reuse its write-ahead logs
date: 2026-12-24
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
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
the third start, in every test. The server's own checkpoints have flushed the live store as well, since
`dc7d67681` (2026-11-16); no failure was seen from those alone, and we do not know why they differ.

Oxigraph 0.4 and 0.5 hard-code RocksDB's `recycle_log_file_num = 10`, with a comment that shows another
option was meant. A reused log ends in what it held before. If a flush has finished that log and the next
start writes nothing, RocksDB takes the rest for damage and refuses tables that are newer than the log.

## Decision

1. The workspace builds Oxigraph from `crates/oxigraph`: the published 0.4.11 with that setting at 0, and
   nothing else changed. `PATCH.md` there says how to compare it with upstream and how to raise it.
2. The version is raised together with the patch. Cargo ignores a patch whose version does not match, with
   only a warning, so `the_lock_file_builds_the_bundled_oxigraph` guards it. `a_flushed_store_opens_again`
   shows the fault itself; it fails every time with 0.4.11 unpatched, but passes with 0.5.14 unpatched.
3. The flush after a sync stays, and depends on this. So would a bulk load into a store in use, which
   nothing does today: a restore loads into a new one.
4. A store that already refuses is recovered by hand (`docs/how-to/store-backup-restore.md`). The server
   never moves or deletes a log by itself, because on a healthy store that loses data for good.
5. Builds #104 to #109 are never run again: they break new stores.

## Consequences

- We carry a copy of a dependency: 0.5 MB of source that nobody updates for us. It goes when upstream
  stops reusing logs.
- RocksDB creates a new log file instead of renaming an old one.
- A store written by an unpatched build opens with the patched one, and the other way round, also with
  flushes; that rollback was expected to fail and did not (0 of 736 runs).

## Verification

Random runs of 15 short sessions on throwaway stores, each ending in exit, close or SIGKILL. The number of
quads is compared at every start.

| Sessions | Reuse as upstream | No reuse |
|---|---|---|
| Write, no flush | 0 of 80 refuse | |
| Write and flush, the same runs | 52 of 320 | 0 of 320 |
| Checkpoint (`Store::backup`) | 0 of 80 | 0 of 80 |
| Restore (bulk load into a new store), then ordinary use | 0 of 160 | |
| Bulk loads into a store in use | 7 of 80 | 0 of 80 |
| Heavy writing, RocksDB flushes by itself | 0 of 24 | 0 of 24 |

Changing the library on a store in use:

| From | To | Refuse |
|---|---|---|
| Reuse, no flush (long history, reused logs; review) | No reuse, flush | 0 of 400, half with real disk syncs |
| Reuse, flush: the 70 that still opened after three sessions | No reuse, flush | 0 of 70 |
| Reuse, heavy writing | No reuse, heavy writing and flush | 0 of 16 |
| No reuse, flush | Reuse, no flush | 0 of 800 (400, and 400 in the review) |
| No reuse, heavy writing and flush | Reuse, heavy writing, no flush | 0 of 16 |
| No reuse, flush | Reuse, flush | 0 of 720 (320, and 400 in the review) |
| No reuse, heavy writing and flush | Reuse, heavy writing and flush | 0 of 16 |

The review repeated the main cases with its own harness: unpatched with flushes 11 of 100, and 19 of 100
with real disk syncs; patched 0 of 100. On a real server #104 to #109 broke 6 of 40 and 11 of 40 new
stores, always at the third start; main, then patched, then main: 0 of 40.

**A power cut is not covered.** These stops leave the operating system running, and many runs, the heavy
library changes among them, skipped disk syncs or ran in memory.

No run lost a quad. All 52 refusing stores opened, complete, with the older log set aside.

## Re-verified 2026-12-24 (`6c1981b2a`, main taken in)

Main with one engine per start (#107), the reload that keeps places (#111) and the headset's voice (#115) taken in; none of them touches how the store is opened or flushed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c5db07bf0`, guide and guards)

Only the operators' guide, the guard tests and the counts have changed since the last verification.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

The only change to `Cargo.toml` since is the comment on `secp256k1`, which now names what still uses it (the proposal spine); no dependency, feature or profile changes. The Oxigraph version and its patch are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 6 clauses hold, 0 differ, 2 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

3 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- 2b. a_flushed_store_opens_again shows the fault: fails every time with unpatched 0.4.11, passes with unpatched 0.5.14
- 5. Builds #104 to #109 are never run again

**Holds**

- 1. The workspace builds Oxigraph from crates/oxigraph: published 0.4.11 with the log-reuse setting at 0 and nothing else changed (`Cargo.toml:347-348`, `crates/oxigraph/src/storage/rocksdb_wrapper.rs:369`)
- 1b. PATCH.md says how to compare with upstream and how to raise the version (`crates/oxigraph/PATCH.md`)
- 2. The version is raised together with the patch, guarded by the_lock_file_builds_the_bundled_oxigraph (`crates/visionclaw-adapters/tests/store_reopens.rs:41-57`, `Cargo.toml:345-346`)
- 3. The flush after a sync stays (`src/services/github_sync_service.rs:457-462`, `tests/corpus_local_sync.rs:317`)
- 3b. Nothing bulk loads into a store in use; a restore loads into a new one (`crates/visionclaw-backup/src/oxigraph_dump.rs:111`, `run.rs:448`)
- 4. A refusing store is recovered by hand per the guide; the server never moves or deletes a log by itself (`docs/how-to/store-backup-restore.md:166-215`, `crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs:633-636`)

## The estate's libraries, 2026-12-26 at `868a4db1a`

`Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30. Nothing else in the file changed. The clauses hold.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`nostr-bbs-core` goes from 1.0.0-beta.23 to beta.27, for the forum's own check of a card. The store's logs are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`Cargo.toml` gains `unicode-security` (with `unicode-script`) and the `v7` feature of `uuid`. The graph store's version and options are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`Cargo.toml` and `Cargo.lock` add `unicode-security` with `unicode-script`, and `uuid` gains its `v7` feature. The Oxigraph version, the patch entry and `crates/oxigraph` are the same. The two points that the source cannot show (the runs with unpatched versions, and that old builds are not run again) were not judged. The other clauses hold.
