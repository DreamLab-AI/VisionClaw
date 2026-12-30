---
id: ADR-2103
title: Give Oxigraph a point-in-time backup with a declared RPO and RTO
date: 2026-09-05
decision_status: proposed
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 80136be447c316b39b52009794eec32d08395e94
verified_paths: [crates/visionclaw-backup/src/run.rs, crates/visionclaw-backup/src/checkpoint.rs, crates/visionclaw-backup/tests/restore_roundtrip.rs, src/services/ontology_checkpoint.rs, src/services/data_reconciliation.rs, docs/how-to/store-backup-restore.md]
owner: jjohare
review_trigger: an Oxigraph/RocksDB data-loss incident, a restore drill, or any change to scripts/backup-sqlite.sh's membership contract
repo: visionclaw
domain: DATA-authority-erasure
evidence_class: deployment+runtime
acceptance_boundary: "Establishes that on the deployed dev host the server writes a six-hourly Oxigraph checkpoint (two complete checkpoints observed 2026-11-23, 03:17 and 09:17 UTC) and that on 2026-11-16 the nightly user timer was enabled, its service backed up a live checkpoint, and a cold backup restored into an empty directory in 19.512 s. Does not establish that the nightly timer has run since 2026-11-16, an append-only check on a restored copy of the live store (tested on synthetic stores only), ratified RPO/RTO figures (measured on synthetic data on a busy host, 2026-12-22), cross-store consistency, or owner acceptance of this record."
lineage: extends ADR-2017 (SQLite-only online backup, no PITR for Oxigraph); ADR-2069 (required/optional backup membership contract); DATA-authority-erasure "Backup coverage is partial — Oxigraph only"
---

# ADR-2103 — Give Oxigraph a point-in-time backup with a declared RPO and RTO

Deployment verification, 2026-11-16: the combined implementation and updated
how-to were reviewed together. The real stopped-server backup restored into
an empty directory in 19.512 seconds with 2,093,326 quads and all SQLite
integrity/content checks passing. The server then produced its first live
checkpoint, the read-only nightly service completed against it, and its user
timer was enabled. See
[the rollout receipt](../estate-closeout/2026-11-16/deployment-rollout.md).
This is an executed restore measurement, not an end-to-end recovery SLA,
cross-store transaction or continuous PITR claim; partial implementation and
the record's existing decision status are retained.

## Context

Diagram **VC-22.7** (`22-data-authority-provenance-erasure.md:329`) records that Oxigraph
has no point-in-time backup, no cross-store consistent restore and no declared RPO or
RTO. ADR-2017 established the backup posture for the four SQLite databases via the SQLite
online-backup API, and ADR-2069 hardened its membership contract, but both are explicitly
SQLite-only: `scripts/backup-sqlite.sh` is the tree's only backup script. ADR-2017's own
Consequences state Oxigraph recovery is "re-sync from GitHub", which reconstructs the
disposable `:assert` projection but **not** the derived and provenance graphs. Since
`GRAPH_PROVENANCE` is append-only and never re-derivable from the corpus (ADR-2016), a
RocksDB loss (Oxigraph's own storage) is an unrecoverable loss of the estate's only audit trail.

## Decision

**Proposed.** Oxigraph is brought under the same backup contract as SQLite, with numbers
attached. When taken:

1. **Backup exists and is scheduled.** A backup routine takes a consistent point-in-time
   snapshot of the Oxigraph store. What a run stores is a full export, every graph as N-Quads
   (`oxigraph.nq`); the server's periodic RocksDB checkpoint is only the source the run reads
   while the server holds the store. It writes to the same destination discipline as `backup-sqlite.sh`, with a
   `MANIFEST.txt` carrying a sha256 per artefact.
2. **RPO and RTO are declared numbers, not aspirations.** The backup interval sets the
   RPO; a measured restore drill sets the RTO. Both are recorded in
   `docs/DATA-authority-erasure.md` and are re-measured whenever the store's size class
   changes. An undeclared RPO/RTO is treated as a failing backup.
3. **Membership is a contract, following ADR-2069.** The Oxigraph store is a **required**
   member: a failed or skipped Oxigraph snapshot aborts the run and publishes no
   manifest, exactly as a missing `REQUIRED_DBS` member does today.
4. **Graph classes are restored differently, and the difference is documented.**
   `:assert` is disposable and may be re-derived from GitHub instead of restored;
   derived/inferred graphs follow whichever is faster; `GRAPH_PROVENANCE` is
   restore-only, because it cannot be re-derived. The restore procedure states this per
   graph rather than treating the store as one opaque blob.
5. **Cross-store consistency remains explicitly out of scope.** ADR-2017 forecloses 2PC.
   This ADR does not claim a cross-store consistent restore; it claims a per-store
   point-in-time one, and the skew window between the SQLite and Oxigraph snapshots is
   stated as a known quantity: the interval between the two snapshot steps when a run dumps
   the store directly; when it dumps the server's checkpoint, the graph is as old as that
   checkpoint, up to `VISIONCLAW_BACKUP_MAX_CHECKPOINT_AGE_SECS` (default 86400).

## Consequences

- The provenance graph stops being a single-copy, unrecoverable artefact — the largest
  durability hole after the erasure gaps in ADR-2102.
- Cost: a new script and schedule, storage for RocksDB checkpoints (cheap while
  hard-linked, expensive once the store churns), and a restore drill that must actually
  be run rather than assumed, since the RTO is defined by measurement.
- ADR-2017 moves closer to `complete` but is **not** superseded: its per-class
  write-master decision and its no-2PC stance are unchanged, and this record extends only
  its backup half.
- A stated skew window is a weaker guarantee than cross-store consistency, and any
  consumer relying on a consistent restore must be corrected rather than accommodated.

## Verification

`implementation_status: none`. Verified at `b0bc275f6501aae7751b85a72ce15fe1e730e7e8`:
`scripts/backup-sqlite.sh` is the only backup script in the tree, its `REQUIRED_DBS`
(`:75`) names three SQLite databases and no triple store, and `docs/DATA-authority-erasure.md`
states "**Oxigraph has NO point-in-time backup.** There is no cross-store consistent
restore and no declared RPO/RTO."

**Acceptance test for the landing change.**

1. Run the backup with a live writer mutating the store. The run completes, publishes a
   `MANIFEST.txt` with a sha256 per artefact, and the snapshot is readable.
2. Restore the snapshot into an empty store. A SPARQL count over `GRAPH_PROVENANCE`
   matches the count at snapshot time, and the `append_only_verified` property still
   holds on the restored store.
3. Time step 2 from a cold start; the measured figure is the declared RTO and appears in
   `docs/DATA-authority-erasure.md` alongside the declared RPO (the schedule interval).
4. Force the Oxigraph snapshot step to fail. The whole run aborts and publishes **no**
   manifest — the ADR-2069 required-member semantics, not a skip-and-continue.
5. `docs/DATA-authority-erasure.md` no longer contains the sentence "Oxigraph has NO
   point-in-time backup", and states the per-graph restore policy from Decision item 4.

## Disposition — 2026-10-02

- **Suitability:** fits, needs revision
- **Priority:** P2 — next cycle (TODO row G-7: reopens once a real deployment exists to set a backup policy for, i.e. after the CY-C fresh-host bring-up)
- **Why:** `implementation_status: none` is out of date. An opt-in checkpoint taken from the open writer now exists: `ONTOLOGY_BACKUP_DIR` at `src/main.rs:728-750` calls `checkpoint_oxigraph` (`src/services/data_reconciliation.rs:284-297`, last touched in `1ad881cab`). It runs once at boot, aborts boot on failure, and writes no `MANIFEST.txt`. It is not called from `scripts/backup-sqlite.sh`, so decision items 1 to 3 (schedule, declared RPO/RTO, required membership) are still unmet. G-7 records the checkpoint and source-loss restore fixture passing, and the deployment-specific policy as unverified. This is the host record. Planning-cycle §10's "ADR-2103 P21 gate" refers to agentbox ADR-2103, a different record.
- **Next:** Restate the verification against the boot-time checkpoint, then bind it into the backup run with a manifest and one timed restore drill on the deployed host.

## Implementation on branch feat/store-backup-and-restore — 2026-11-16

**Built and tested against synthetic stores. Not merged, not scheduled, not run
against the live stores.** Owner decision G-7 (16 November): a nightly dump of
Oxigraph and the SQLite stores to the NAS, plus one recorded restore test.

**What now exists.** `crates/visionclaw-backup` (binary `visionclaw-backup`, with
`backup`, `verify` and `restore`). Following the code as it is, it departs from the
design above in three ways:

1. **Dump, not checkpoint.** The artefact is an N-Quads dump of every graph from one
   read snapshot (portable across Oxigraph versions), not a RocksDB checkpoint.
   A checkpoint (`Store::backup`) is the *source* when the server is running.
2. **A separate process cannot read a live store.** Oxigraph 0.4.11 has no secondary
   or shared-read mode; `Store::open` takes the RocksDB lock and `open_read_only`
   beside a live writer is documented as undefined behaviour. The tool opens the store
   read-write and fails by name when a server holds it. Decision item 1 ("backup
   exists and is scheduled") therefore still needs the owner to pick a live trigger:
   a periodic in-server checkpoint, an authenticated admin route, or a stop window
   (resolved on 2026-11-16: the owner chose the periodic in-server checkpoint; see the next section).
3. **Manifest is `manifest.json`, not `MANIFEST.txt`,** with size and SHA-256 per
   artefact, quad count or per-table row counts, and a SQLite content digest.

Decision item 3 (required membership) is met: Oxigraph and `settings`, `enrichment`,
`kpi` and `shares` are required; `liveness` is optional. Any failure deletes the
partial run (built under a `.partial` name, renamed when complete) and exits
non-zero. Retention keeps the newest 14 complete runs by default.

**Acceptance status.** Item 4 (forced failure publishes no run) is covered by
`missing_required_store_fails_and_publishes_nothing` and the held-store test. Items 1
and 2 are covered on synthetic stores only (round trip equal quads and a SPARQL count
over a named graph); the live-writer variant of item 1 is **not** met, for the reason
in point 2. Item 3 (a timed cold restore on the deployed host, and a declared RPO and
RTO) is **not done**. Item 5 is partly done in `docs/DATA-authority-erasure.md`; the
per-graph restore policy of Decision item 4 is not yet written.

**Evidence.** `docs/estate-closeout/2026-11-16/store-backup-restore-test.md`
(`cargo test -p visionclaw-backup`: 9 passed plus 1 doc-test, synthetic stores in
temporary directories). **Operator guide.** `docs/how-to/store-backup-restore.md`.

**Status.** `decision_status` stays `proposed` (the owner has chosen the direction in
G-7 but has not accepted this record) and `activation_status` stays `inactive`.

## Owner ruling and checkpoint implementation — 2026-11-16

**Owner ruling (16 November 2026).** The server writes a periodic Oxigraph checkpoint
itself, and the backup tool backs that checkpoint up. The backup destination is
`/mnt/dell` (an NFS mount, visible in the agentbox container). This resolves the open
choice of live trigger recorded above (periodic checkpoint, admin route or stop window):
the periodic checkpoint is chosen; the admin route and the stop window are not built.

**What is built on the branch (and nowhere else).**

- `src/services/ontology_checkpoint.rs`: a background task, started from `src/main.rs`,
  that runs `checkpoint_oxigraph` at start and then every
  `ONTOLOGY_CHECKPOINT_INTERVAL_SECS` (default 21600; `0` disables, including the first
  run) into `ONTOLOGY_CHECKPOINT_DIR` (falling back to `ONTOLOGY_BACKUP_DIR`; with
  neither set it does not run, because a default location outside the data volume
  would be an owner choice). Each run is on `spawn_blocking`, logs one line on success
  and a warning on failure, and shutdown waits for a run in progress.
- `crates/visionclaw-backup/src/checkpoint.rs`: the one checkpoint implementation.
  `checkpoint_oxigraph` now delegates to it. It calls `Store::backup` (a RocksDB
  checkpoint of the open transactional database: point-in-time, no writer pause),
  builds under a `.partial` name, counts quads from the checkpoint itself, writes the
  `checkpoint.json` sidecar (taken time, quad count, format) last, renames, and keeps
  the newest two. A folder without a parsable sidecar is never complete.
- `visionclaw-backup backup --checkpoint-dir` dumps the latest complete checkpoint
  read-only, refuses one older than `--max-checkpoint-age-secs` (default 24 hours),
  checks the dump's quad count against the sidecar, and records the checkpoint name,
  time and count in `manifest.json` (`oxigraph_checkpoint`). A direct dump of an unheld
  store still works.

**Behaviour change.** The boot-time `ONTOLOGY_BACKUP_DIR` checkpoint used to abort
start-up on failure and write once; it is now the task's first run, runs after start-up
completes its other work, and a failure is a warning retried at the next interval.

**Tests.** `cargo test -p visionclaw-backup`: 6 unit and 13 integration tests and one
doc-test (complete checkpoint, atomic replace, keep-two, interrupted write never
visible, stale refusal, fresh backup, restore from a checkpoint-sourced run); in the
server, `services::ontology_checkpoint` and `services::data_reconciliation`
(8 tests). All on synthetic stores.

**Status, kept honest.** `decision_status` stays `proposed` (the owner has ruled on the
trigger and destination but has not accepted this record). `implementation_status`
stays `partial`: built and tested on a branch; not merged. `activation_status` stays
`inactive`: nothing is scheduled, no checkpoint directory is configured, the task is not
running, nothing has been written to `/mnt/dell`, and no restore has been timed on live
data (acceptance items 1 live-writer variant and 3 remain unmet). Steps to switch it on
are in `docs/how-to/store-backup-restore.md`.

## Append-only check, measured figures and restore policy — 2026-12-22

- **The artefact is N-Quads, not RocksDB.** Decision item 1 allowed either. What a run stores is
  `oxigraph.nq`, every graph as N-Quads (`crates/visionclaw-backup/src/oxigraph_dump.rs`), and a
  restore loads that file into a new store. RocksDB remains Oxigraph's own storage and the format of
  the server's intermediate checkpoint (`checkpoint.rs`), which the run reads and never copies.
- **Acceptance item 2, on synthetic stores.** `provenance_stays_append_only_after_a_restore`
  (`tests/restore_roundtrip.rs`) fills the provenance graph with the server's writer, backs up and
  restores. The graph is identical, a replayed record changes nothing, a new one only adds, and all of
  that survives a second backup and restore. With a `load` altered to rewrite one provenance
  statement and keep the count, this test fails and the other 13 pass, so the tool's own quad-count
  check would not notice that fault. No defect was found in the tool.
- **Acceptance item 3, measured.** `tests/recovery_objectives.rs` is the drill. At 3,561,085 quads the
  tool-only recovery time was 28 s (27.9 to 32.8 s) and the schedule's worst-case recovery point is
  about 30 h 5 min. `docs/DATA-authority-erasure.md` has the method and the limits, which are
  large: synthetic data, tmpfs, a busy machine. It is not a cold start on the deployed host.
- **Acceptance item 5.** The same document now states the restore policy for each graph.

`implementation_status` stays `partial`: a timed cold restore of live data on the deployed host with this
check, and figures the owner accepts, are still open. `decision_status` stays `proposed`.

## Note — 2026-12-29: an optional store that fails no longer fails the run

The section of 2026-11-16 says that any failure deletes the partial run. That now holds for the required members, Oxigraph among
them. An optional SQLite store that cannot be copied is removed from the run and named in `failed_optional`; the rest is published.
The optional stores are `liveness` and, new, `candidates` (ADR-2280, proposed). For `candidates` the manifest has the digests and
neither size nor row counts, so of that artefact the size named above is missing. Decision item 3 is unchanged.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 6 clauses hold, 1 differ, 4 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- The skew between the two stores is not bounded by the time between two steps of one run: the graph comes from an earlier checkpoint, up to the greatest age allowed. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- 1. The backup is scheduled
- 2. RPO and RTO are declared numbers, recorded in docs/DATA-authority-erasure.md and re-measured
- 2. An undeclared RPO or RTO is treated as a failing backup
- Ruling of 2026-11-16: backups go to the NAS destination

**Holds**

- 1. A backup routine takes a consistent point-in-time Oxigraph snapshot with a sha256 per artefact (`crates/visionclaw-backup/src/run.rs:108-300`, `checkpoint.rs`)
- 3. Oxigraph is a required member; a failed or missing one publishes nothing (`crates/visionclaw-backup/src/run.rs:15-24`, `tests/restore_roundtrip.rs:277`)
- 4. Restore policy is documented per graph, with provenance restore-only (`docs/DATA-authority-erasure.md:421-432`)
- 5. No cross-store consistency is claimed (`docs/DATA-authority-erasure.md:202-204`)
- Ruling of 2026-11-16: periodic in-server checkpoint, stale ones refused, a failure is a retried warning (`src/services/ontology_checkpoint.rs:23-125`, `crates/visionclaw-backup/src/checkpoint.rs:256`)
- Acceptance: provenance stays append-only after a restore (`tests/restore_roundtrip.rs:504`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`3adb41e66`, decisions and backups.** `crates/visionclaw-backup/src/run.rs` and its test changed. A manifest names the SQLite files that were there and are not in the run (`left_out`), and the pairing store of the headsets is left out on purpose (`EXCLUDED_SQLITE`). Read again: clause 1 (a consistent snapshot with a sha256 per artefact) and clause 3 (Oxigraph is required; a failed or missing one publishes nothing) rest on lines that did not change, and their tests pass. The manifest format stays 1: the field is optional, and older manifests read as before. Both clauses hold.
- **`9bb6e66ef`, the candidate store in the backup (read on 2026-12-29).** `run.rs`: `candidates.sqlite3` is a second optional member, of which neither size nor row counts are written down, and an optional store that cannot be copied is named in the manifest while the run goes on: see the note of 2026-12-29 above. Clauses 1 and 3 on Oxigraph rest on lines that did not change: it is still required, with a SHA-256 for each artefact. The how-to guide changed in one phrase on sizes. The clauses hold.
- **`22ba0b208`, the how-to names the candidate store (read on 2026-12-29).** `docs/how-to/store-backup-restore.md` now lists `candidates.sqlite3` and says what the note of 2026-12-29 says of an optional store that fails. No code changed since the line before this one.
- **`7d82a13a7`, the how-to without Agentbox (read on 2026-12-29).** `docs/how-to/store-backup-restore.md` alone changed among the cited files: `/mnt/dell` is an NFS mount that must be mounted where the tool runs, and no longer "visible in the agentbox container" (so the ruling of 2026-11-16 describes that day); a restore keeps blank-node labels and compares the provenance graph with the dump, as the amendment of 2026-12-28 says; line numbers were brought up to date. The clauses under **Holds** were read against `run.rs`, `checkpoint.rs`, `oxigraph_dump.rs`, `ontology_checkpoint.rs`, `data_reconciliation.rs`, the restore tests and the restore policy in `docs/DATA-authority-erasure.md`. They hold, and what was not shown is still not shown. No test was run.
- **`636b930e1`, the how-to tried on made-up stores (read on 2026-12-29).** `docs/how-to/store-backup-restore.md` alone changed among the cited files. It gained the steps for Docker volumes, with every name set in one place, a list of what no run holds, and what to check before a run is trusted. The clauses under **Holds** were read again against `run.rs`, `checkpoint.rs`, `oxigraph_dump.rs`, `ontology_checkpoint.rs`, the restore tests and the restore policy in `docs/DATA-authority-erasure.md`. The crate's tests passed (29, one measurement left out), and the tool backed up, verified and restored a made-up store of 5,132 statements: each came back, provenance and blank-node labels included. Two limits, neither against a clause: a named graph that is empty is not in a dump, and a store with no statement at all is backed up and verified without a warning. The clauses hold; what was not shown is still not shown. The Docker steps were run on ordinary folders with a script in place of `docker`; no container command and no live store was used.
- **`028418619`, an empty store and mixed sources are refused (read on 2026-12-29).** `run.rs`, `restore_roundtrip.rs` and the how-to changed among the cited files. A store or checkpoint without statements now fails the run, so the second limit in the line before this one is gone; `--allow-empty` takes one on purpose, says so in the manifest and removes no old runs. A typed `--data-dir` beside an Oxigraph source that only a variable names is refused; sources set by variable work as before. The manifest names where each part was read from; its format stays 1, and the tool built before this change verified and restored a new run. **Retention differs from the section of 2026-11-16**, which says that the newest 14 complete runs are kept: only runs that hold statements count now. A run whose manifest cannot be read, one dated later than the new run, and one with a file that is missing or not of its recorded size neither count nor are removed. No decision clause speaks of retention. The clauses under **Holds** were read again against `run.rs` and the restore tests; the other files they rest on did not change since the line before this one. They hold, clause 3 more strictly, and what was not shown is still not shown. The crate's tests passed (41, one measurement left out), twelve of them new in `crates/visionclaw-backup/tests/command_line.rs`. Made-up data only; no container command and no live store was used.
- **`be8d98baf`, the runs that retention passes over are named (read on 2026-12-30).** `run.rs` and the how-to changed among the cited files. `backup` prints a warning with the reason for each run that it neither counts nor removes: no manifest, one that cannot be read, a file that is missing or not of its recorded size, or a date later than the new run. The exit status is as before. A run whose manifest names a file outside its own folder no longer counts as one to keep, and is not removed. The how-to also says never to give this tool and `scripts/backup-sqlite.sh` the same destination, because the rotation of the script deletes the oldest folders named `20*`, whatever they hold; that was seen on made-up folders, and the script did not change. The clauses under **Holds** were read again against `run.rs`; the other files they rest on did not change since the line before this one. They hold, and what was not shown is still not shown. The crate's tests passed (45, one measurement left out), four of them new in `crates/visionclaw-backup/tests/command_line.rs`. Made-up data only; no container command and no live store was used.
- **`ba5c5a3ef`, a damaged optional database and a sharp drop are told (read on 2026-12-30).** `run.rs` and the how-to changed among the cited files. A backup without an optional database that is there and cannot be copied is published as before, and the command now ends with status 10 where it ended with 0. This does not go against the note of 2026-12-29: the run does not fail, the rest is published, and only the status tells of it; systemd marks such a unit failed unless `SuccessExitStatus=10` is set. `backup` warns if a run holds fewer than half of the statements of the newest older run that counts, with the exit status as before. The clauses under **Holds** were read again against `run.rs`; the other files they rest on did not change since the line before this one. They hold, and what was not shown is still not shown. The crate's tests passed (49, one measurement left out), four of them new in `crates/visionclaw-backup/tests/command_line.rs`. Made-up data only; no container command and no live store was used.
- **`e63fbeac3`, the how-to after the rotation of the other script changed (read on 2026-12-30).** `docs/how-to/store-backup-restore.md` alone changed among the cited files. It still says never to give this tool and `scripts/backup-sqlite.sh` the same destination, and now that only versions of the script that lack `remove_unfinished` delete the runs of this tool there; what the line on `be8d98baf` says of the rotation was true of that day. It also says that a killed run leaves its `.partial` folder, which nothing removes or names, and to delete the copy that was set aside after a sharp drop. No code of this tool changed, and no clause rests on these sentences. The clauses hold, and what was not shown is still not shown.
- **`62c461730`, the tool never waits for a pipe (read on 2026-12-30).** `run.rs` and `checkpoint.rs` changed among the cited files. A named pipe in the place of a manifest, of a file of a run or of a checkpoint's `checkpoint.json` made the tool wait for ever; the last one is also read by the server's checkpoint task. These files are now opened without waiting (`crates/visionclaw-backup/src/regular.rs`), and only if they are regular files or links to one; a manifest or `checkpoint.json` above 16 MiB is refused. `backup` names a run with such a manifest, and neither counts nor removes it; `verify` and `restore` refuse it with the reason. A checkpoint with such a `checkpoint.json` is not a complete one, as before when it could not be parsed. Not covered: the files inside the live store and a checkpoint's store, and the live SQLite databases with their journals, which RocksDB and SQLite open themselves; a pipe there can still make the tool wait. The clauses under **Holds** were read again against `run.rs` and `checkpoint.rs`; the other files they rest on did not change since the line before this one. They hold, and what was not shown is still not shown. The crate's tests passed (56, one measurement left out), seven of them new: four in `crates/visionclaw-backup/tests/command_line.rs` and three in `regular.rs`. Made-up data only; no container command, no live store and no running server was used.
- **`80136be44`, unfinished folders are named (read on 2026-12-30).** `run.rs`: `backup` puts each `.<stamp>.partial` folder of the destination in the list of folders that it neither counts nor removes, with the reason "unfinished: left by a run that was stopped, or still being written"; links are not followed, and a run is built, published and rotated as before. The store guide says so, and to look first and delete only when no backup is running. So the sentence on `e63fbeac3` above, that nothing names such a folder, was true of that day only. The clauses hold, and what was not shown is still not shown.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-23.** The "Not merged, not scheduled, not running" statements in the two 2026-11-16 sections are superseded by the facts below; the sections stay as the record of that day. **Running (runtime, read-only check 2026-11-23).** In `visionclaw_container` (up 3 days), `/app/checkpoints` holds `checkpoint-20261123T031715826Z` and `checkpoint-20261123T091722716Z`: six hours apart, the keep-two rule in effect. The latest `checkpoint.json` records 3,561,085 triples, format `oxigraph-0.4-rocksdb-checkpoint`. **Scheduled (deployment record).** `docs/estate-closeout/2026-11-16/deployment-rollout.md:60-86`: the nightly 03:15 user timer was enabled, the service backed up a live checkpoint (run `20261116T212245Z`), and a cold stopped-server backup restored into an empty directory in 19.512 s with 2,093,326 quads. The timer runs in the host's user systemd, which this check could not reach, so that it has run since 2026-11-16 is not re-observed here. `implementation_status` stays `partial`: acceptance item 2's `GRAPH_PROVENANCE` count and `append_only_verified` check after restore, item 3's declared RPO/RTO figures in `docs/DATA-authority-erasure.md`, and item 5's per-graph restore policy are not done. `decision_status` stays `proposed`: accepting the record is the owner's call.
- **2026-12-22, `6fde3c088`.** `provenance_stays_append_only_after_a_restore` is back in `crates/visionclaw-backup/tests/restore_roundtrip.rs`, so CI runs it; this replaces what the note for `94ec690d8` says about its place. **The recovery timings need retaking.** The drill now writes its own records, and the published figures were measured with the server's writer, on tmpfs and a busy machine.

**Earlier wording.** This entry replaced 11 sections on 2026-12-26; 7 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2103-oxigraph-point-in-time-backup.md`; a pointer elsewhere in this record to a re-verification means that text.

## Amendment — 2026-12-28: a restore checks the provenance graph

`visionclaw-backup restore` now fails unless the restored `urn:ngm:graph:provenance` graph holds exactly
the statements the dump holds (`crates/visionclaw-backup/src/oxigraph_dump.rs`, three tests there), beside
the quad count it already compared. This shows that a restore lost and rewrote nothing of what was backed
up; that the graph was append-only before the backup is not something a restore can show. The recovery
times in DATA-authority-erasure were not taken again: the host was not quiet.
