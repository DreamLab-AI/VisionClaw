# How-to: back up and restore the VisionClaw stores (nightly dump, verify, restore)

`visionclaw-backup` (crate `crates/visionclaw-backup`) backs up the Oxigraph
store and the SQLite databases in one run, checks a run against its manifest,
and rebuilds the stores from a run into an empty directory. It implements
ADR-2103 and extends ADR-2017; the owner's decision is register row G-7.

**Status (2026-11-16): merged and deployed. A real stopped-server backup has
verified and restored successfully into an empty scratch directory.** Host
checkpoint/schedule activation evidence is recorded in
[the deployment receipt](../estate-closeout/2026-11-16/deployment-rollout.md).
The exact read-only checkpoint backup service also completed successfully;
the nightly 03:15 user timer is enabled (up to five minutes of jitter).

Deployment integration (2026-11-16): compose now mounts a dedicated
`visionclaw-checkpoints` volume outside `/app/data`. The dev Solid root
`/data/solid` also receives a named `visionclaw-solid` volume: existing
container-layer data must be copied and verified while the backend is stopped
before the first recreation. Keep the original container and an independent
private recovery copy until that migration is verified. This Solid copy is
not part of the store-backup tool's coverage.

## The stores

| Store | Path under the data directory | Compose volume | Irreplaceable? |
|---|---|---|---|
| Oxigraph (RocksDB), all graphs | `oxigraph/` (`src/app_state.rs:416`) | `visionclaw-data` at `/app/data` | **Partly.** `:assert` is rebuilt from the corpus; the provenance graph is append-only and cannot be re-derived (ADR-2016). Treat the store as irreplaceable. |
| `settings.sqlite3` (also the RBAC role store) | `app_state.rs:442` | same | **Yes**: authored configuration |
| `enrichment.sqlite3` | `app_state.rs:455` | same | **Yes**: proposal and decision ledger |
| `kpi.sqlite3` | `app_state.rs:508` | same | **Yes**: KPI lineage series |
| `shares.sqlite3` | `app_state.rs:517` | same | **Yes**: shared graph records |
| `liveness.sqlite3` | `app_state.rs:481` | same | No: canary telemetry, recreated on boot (optional member) |
| `candidates.sqlite3` | `src/adapters/sqlite_candidate_repository.rs` | same | **Verdicts, yes**; the rest comes from bundles that can be loaded again. There only where the co-analysis experiment has run (ADR-2280, proposed; optional member) |
| `headset-signer.sqlite3` | `src/services/headset_signer.rs` | same | No, and **left out on purpose**: it holds the key of each paired headset in plain text. After a restore, pair the headset again (Decisions, on the desktop). |

### What no run holds

A run holds Oxigraph and the SQLite databases listed above, and nothing else. Only a
[copy of the whole volume](#with-docker-volumes) has these:

- Solid pods: the volume `visionclaw-solid` in development, `solid/` in `visionclaw-data` in production
- the payment and exchange ledger: `ledger/`, unless `PAY_LEDGER_DIR` names another place
- the files of shared graphs: `shared/`. A run has only their records in `shares.sqlite3`, and a share
  without its file does not open
- the journal of decision requests: `acsp-requests/`
- the headset pairings, and any `*.sqlite3` that no list names. The run names both as `NOT in this backup`
- everything else in the data directory, such as `metadata/`, `markdown/`, `exports/` and the saved layout. The
  tool says nothing of folders and other files

The corpus comes back from GitHub and the vault; the ledger, the pods and the shared files do not. The
November deployment keeps a separate one-off Solid migration archive, which is not a recurring backup.

## What a run contains

`<destination>/<UTC stamp>/` holds `oxigraph.nq` (N-Quads: every statement, in every graph),
one snapshot per SQLite database (SQLite online backup API, integrity-checked,
single file) and `manifest.json` (per artefact: size but for `candidates.sqlite3`, SHA-256, quad count or
per-table row counts and a content digest). The run is built as
`.<stamp>.partial` and renamed only when complete; a failed run is deleted. A run that was killed leaves its
`.<stamp>.partial` folder. Nothing removes it. Each later `backup` that publishes a run names it as unfinished, and it names
the folder of a backup that is still being written in the same words, since it cannot tell them apart. Look at the folder first,
and delete it by hand only when no backup is running.
Required members are Oxigraph and `settings`, `enrichment`, `kpi`, `shares`; a
missing one fails the whole run (same contract as `scripts/backup-sqlite.sh`,
ADR-2069). `liveness` and `candidates` are optional: a missing one is recorded in the manifest
(`absent_optional`) and skipped. One that is there and cannot be copied is left out and named in the output and in
`failed_optional`, and the rest of the run is kept.
A SQLite database that is there and is not copied is named in the output and in the manifest
(`left_out`): the headset store, and any new one that nobody added to a list yet.
With an optional store that is damaged the run is published and old runs are removed as usual, but the command exits with
[status 10](#exit-status).
The newest `VISIONCLAW_BACKUP_KEEP` runs that hold statements are kept (default 14). An empty run does not count, so it
cannot push out a good one; it goes when it is older than all that are kept. A run whose manifest cannot be read does not
count either, and is never removed. The same holds for a run dated later than the new one, and for a run with a
file that is missing or not of the size in its manifest. `backup` names each such folder, and each unfinished one, in a `WARNING` line with the reason
(the first ten, then how many more) and still exits 0. Look at each before you delete anything: a run dated later can be a
good one, made by another backup at the same time, and a folder without `manifest.json` can be a run of
`scripts/backup-sqlite.sh`. Delete by hand only what you know to be of no use.

Put a damaged optional database right soon. Its runs count towards `VISIONCLAW_BACKUP_KEEP`, so after that many runs the last
good copy of that database is removed. Copy the last run that holds it to another folder first. Delete that copy when it is
no longer needed: no rotation removes it.

**Never give this tool and `scripts/backup-sqlite.sh` the same destination.** Versions of that script up to 2026-12-30
that lack `remove_unfinished` keep the newest `KEEP` folders (default 14) whose names begin with `20` and delete the others,
whatever they hold: runs of this tool too, and with them the only copies of Oxigraph. Later versions remove only their own, but one old checkout is enough, and each tool
names the runs of the other in its log. This tool does not delete the script's runs. A folder for each is enough, also below
one parent, such as `/srv/backups/stores` and `/srv/backups/sqlite`.

## Settings

| Setting | Flag | Default | Meaning |
|---|---|---|---|
| `VISIONCLAW_BACKUP_DEST` | `--dest` | none, **required** | Folder that receives the dated runs (`/mnt/dell`, an NFS mount). Refused, and not made, if inside the data directory. |
| `DATA_DIR` | `--data-dir` | `./data` | The server's data directory (same variable the server reads). With Docker, `./data` in the checkout is not the server's data. |
| `VISIONCLAW_BACKUP_CHECKPOINT_DIR` | `--checkpoint-dir` | none | The server's `ONTOLOGY_CHECKPOINT_DIR`. When set, Oxigraph is dumped from the latest complete checkpoint there (the route for a running server). Conflicts with `--oxigraph-dir`. |
| `VISIONCLAW_BACKUP_MAX_CHECKPOINT_AGE_SECS` | `--max-checkpoint-age-secs` | 86400 (24 h) | A checkpoint older than this is refused with an error naming it. |
| `VISIONCLAW_BACKUP_OXIGRAPH_DIR` | `--oxigraph-dir` | `<DATA_DIR>/oxigraph` | A store (stopped, or a bare `Store::backup` directory) to dump directly. A store held by a server is refused. |
| `VISIONCLAW_BACKUP_KEEP` | `--keep` | 14 | Runs to keep. One without statements does not count. |
| none | `--allow-empty` | off | Take an Oxigraph store without statements. Removes no old runs. |

## Commands

```bash
umask 077                                       # a run holds private data; otherwise others may be able to read it
cargo build --release -p visionclaw-backup      # needs a C++ compiler and libclang (LIBCLANG_PATH, if it is not found)
export PATH="$PWD/target/release:$PATH"
visionclaw-backup backup  --dest /mnt/dell/visionclaw-backups --checkpoint-dir <ONTOLOGY_CHECKPOINT_DIR>   # server running
visionclaw-backup backup  --dest /mnt/dell/visionclaw-backups                                            # server stopped: dumps <DATA_DIR>/oxigraph
ls /mnt/dell/visionclaw-backups                                          # the runs; the tool has no list command
visionclaw-backup verify  --run  /mnt/dell/visionclaw-backups            # newest run, or a run folder
visionclaw-backup restore --run  /mnt/dell/visionclaw-backups --target /srv/restore-test   # must be empty
```

Before you trust a run:

- **Look at the number of statements.** Every command prints it. It should be close to `"triples"` in the newest
  `checkpoint.json`: `verify` compares files with the manifest, and cannot tell that a store had lost most of its content.
  A store with **no** statements is refused, nothing is published and no old run is removed. If it is meant to be empty,
  `--allow-empty` takes it; the manifest then says `"allow_empty": true`, and that command removes no old runs.
- **Act on `fewer than half` the first time.** `backup` warns, and still exits 0, if a run holds fewer than half of the
  statements of the run before it, and names both numbers and that run. The next run is compared with the small one and says
  nothing. Copy the larger run to another folder before it is removed, and find out what the store lost. Delete that copy too
  when it is no longer needed. Stores of fewer than 1,000 statements are not compared: a new or trial store changes that much by
  itself.
- **Runs from before 2026-12-29 can be empty.** Older versions took an empty store without a word. `verify` and `restore`
  still accept such a run, with the warning `holds NO statements`.
- **Look at which run was read.** Given the folder of all runs, `verify` and `restore` take the newest one that
  has a manifest. The first line of the output names it, and a warning names each newer one that has none.
- **Look at where it was read from.** The output and the manifest (`sources`) name both folders, and the option, variable or
  default that chose each. `--data-dir` beside `VISIONCLAW_BACKUP_CHECKPOINT_DIR` or `VISIONCLAW_BACKUP_OXIGRAPH_DIR` is
  refused, because the variable alone would decide where Oxigraph is read from: unset the variable, or type its option
  as well (`--checkpoint-dir` or `--oxigraph-dir`). `DATA_DIR` as a variable goes with either, as in the example unit.
- **Without `--checkpoint-dir`, give the tool a copy.** It opens the store for writing and leaves new files
  in it, owned by whoever ran it. A server that runs as another user can then not write its own store.

### Exit status

| Status | `backup` |
|---|---|
| 0 | The backup is complete. Read the output for warnings all the same. |
| 1 | It failed and nothing was published. Or, if the last line says so, the new backup is there and only removing old runs failed. |
| 2 | The command line is wrong. |
| 10 | The backup is there and can be used, except for an optional database that cannot be read or is damaged. The last line names it and the run. |

systemd marks a unit that ends with 10 as failed, and the timer goes on. `SuccessExitStatus=10` in the unit makes it pass, and then
nobody is told; the example unit does not set it. `verify` and `restore` exit 0 on such a run and name the missing database.

`verify` and `restore` exit non-zero on failure. `restore` verifies the run first,
refuses a non-empty target, and checks each restored store against the manifest
(quad count; SQLite integrity, row counts and content digest) and the provenance graph
against the dump, statement by statement. Restored `oxigraph/` is a normal Oxigraph store;
graphs, terms and blank-node labels are those of the dump. A named graph that was empty is not there. The
SQLite files drop in under their own names. All files belong to whoever ran the restore.

**Never put a restored database beside an old `-wal` or `-shm` file of the same name.** SQLite applies the old
log to it, and says nothing: in our test, rows came back that the backup did not have.

## With Docker volumes

**None of the container commands below has been run.** They were written from the Compose file.
On 2026-12-29 every block of this section was run on ordinary folders with made-up data, by a script that stands in for
`docker` and runs the inner commands with the GNU tools; hence a Debian image, not Alpine. Not covered: Docker
itself, files of several owners, and a server started on the result. Try the whole of it on a scratch volume first.

Run these steps in `bash`, as root (the files belong to the server's user), with `visionclaw-backup` on the `PATH`.
No step deletes anything, except the one named in step 5 of
[Put a folder back](#put-a-folder-back-into-an-empty-volume). Keep the old volume and the recovery folder until the server has run on the restored data
and you have looked at it.

Each name is set in one place and then used as `"${NAME:?}"`: a command whose name is missing stops. A step that fails
forgets its name, so that the next one stops too. **A new shell knows no names.** Run the first block of
[Copy a volume out](#copy-a-volume-out) again, and set `R` (and `TRY`, if you made it) to the folder you were using,
without `mkdir`. An older recovery folder would put older data back, and nothing stops it.

### Copy a volume out

1. Define the comparison that the later steps use. It says `SAME` only if names, owners, permissions, links and
   contents agree, nothing went wrong, and there is something to compare:

   ```bash
   same() {   # same <volume> <folder>
     docker volume inspect "${1:?}" > /dev/null && docker run --rm --network none \
       --mount type=volume,src="${1:?}",dst=/a,readonly \
       --mount type=bind,src="${2:?}",dst=/b,readonly \
       debian:stable-slim sh -c '
         list() { (cd "$1" && find . -exec stat -c "%u:%g %a %N" {} + | sort && find . -type f -exec sha256sum {} + | sort); }
         list /a > /tmp/a 2> /tmp/e; list /b > /tmp/b 2>> /tmp/e; cat /tmp/e
         [ ! -s /tmp/e ] && [ "$(wc -l < /tmp/a)" -gt 1 ] && cmp /tmp/a /tmp/b' &&
     echo "SAME: $1 and $2" || { echo "NOT THE SAME: $1 and $2"; return 1; }
   }
   ```

2. Make a **new** private folder on a local disk, with room for the volumes and three more copies of the data. If it
   is there already, this forgets `R`: set another one.

   ```bash
   unset VOL DIR TRY NEW FROM OWNER FILLED OWNED
   R=/srv/recovery
   mkdir -m 700 "${R:?}" && mkdir "${R:?}/safe" || unset R
   ```

3. While the server's container (`visionclaw_container`, or `visionclaw_prod_container`) is still there, read the
   names of its volumes, then stop it:

   ```bash
   docker inspect -f '{{range .Mounts}}{{.Name}} at {{.Destination}}{{println}}{{end}}' visionclaw_container
   ./scripts/launch.sh down <env>
   ```

   **Write the names down:** after `down` Docker cannot show them. If you have lost them, the data volume is
   `DATA_VOLUME_NAME` in the file that the launcher loads, or `visionclaw-data` if that is not set.
4. Name the volume and its folder. Fill in `VOL` with the name shown at `/app/data`. **Do not guess it:** after an
   earlier recovery the old volume is still there under the usual name, and a copy of it would also say `SAME`.

   ```bash
   VOL=   DIR="${R:?}/safe/data"
   ```

5. Copy and compare. This stops if the volume does not exist or is in use, or if the folder is there already.
   Start no server until it has said `SAME`.

   ```bash
   docker volume inspect "${VOL:?}" > /dev/null && used=$(docker ps -q --filter volume="${VOL:?}") &&
   [ -z "$used" ] && mkdir "${DIR:?}" && docker run --rm --network none \
     --mount type=volume,src="${VOL:?}",dst=/from,readonly \
     --mount type=bind,src="${DIR:?}",dst=/to \
     debian:stable-slim cp -a /from/. /to/ &&
   same "${VOL:?}" "${DIR:?}" || { echo "NOT COPIED: put it right, then go back to step 2 with another R"; unset R VOL DIR; }
   ```

6. Run step 5 again after each of these lines. The pods have a volume of their own only in development; in production
   they are in the data volume, so leave the first line out.

   ```bash
   VOL=visionclaw-solid         DIR="${R:?}/safe/solid"
   ```

   ```bash
   VOL=visionclaw-checkpoints   DIR="${R:?}/safe/checkpoints"
   ```

7. `ls -lan "${R:?}/safe/data"` must show `oxigraph` and `settings.sqlite3`.

The copy holds keys in plain text. Keep it private, and change nothing in it.

### Back up the copy with the tool

This gives a portable, checked run beside the raw copy.

1. Back up a second copy, because the tool writes to what it reads, and prove the run by restoring it. A second try
   needs another `TRY`:

   ```bash
   TRY="${R:?}/try-1"
   mkdir "${TRY:?}" && cp -a "${R:?}/safe/data" "${TRY:?}/work" &&
   { env -u VISIONCLAW_BACKUP_CHECKPOINT_DIR -u VISIONCLAW_BACKUP_OXIGRAPH_DIR \
     visionclaw-backup backup --data-dir "${TRY:?}/work" --dest "${TRY:?}/runs" || [ $? = 10 ]; } &&
   grep '"quads": [1-9]' "${TRY:?}"/runs/*/manifest.json &&
   visionclaw-backup restore --run "${TRY:?}/runs" --target "${TRY:?}/restored" ||
   { echo "NOT DONE: put it right and set another TRY"; unset TRY; }
   ```

   `env -u` leaves out the two variables that would decide where Oxigraph is read from; the tool refuses them here. It stops
   if the store has no statements. Status 10 (an optional database is damaged) does not stop it: the output names what the
   run does not hold, and the whole copy has that file as it was found. Compare the number with `"triples"` in the newest
   `checkpoint.json`.
2. Copy `safe` and the `runs` of this try to another machine or disk before you delete any volume.

For regular backups beside a running server, use the one-shot or the unit under
[Deployment checklist](#deployment-checklist).

### Put a folder back into an empty volume

Do this **before** the server's first start on the volume: it fills an empty one. You need `same` and `R` from
[Copy a volume out](#copy-a-volume-out), steps 1 and 2.

1. Name the volume to fill and the folder to put back. `NEW` must be a name that no volume has. **The whole copy is the
   best source**, because nothing is missing:

   ```bash
   NEW=visionclaw-data-2
   FROM="${R:?}/safe/data"
   ```

   For the run you restored above, set `FROM="${TRY:?}/restored"` instead. For any other run, first
   `visionclaw-backup restore --run <run> --target "${R:?}/restored"`, then `FROM="${R:?}/restored"`.
2. **Not for the whole copy**, only for a folder that the tool restored or opened: add what no run holds, and set the
   owner. Lines with `<` are in the copy only; name in the `cp` line the folders you have. Without a copy, leave
   that line out and set `OWNER` yourself: `1000:1000` in production, `0:0` in development.

   ```bash
   diff <(ls -A "${R:?}/safe/data") <(ls -A "${FROM:?}")
   OWNER=$(stat -c %u:%g "${R:?}/safe/data/settings.sqlite3")
   ```

   ```bash
   unset OWNED
   [ "${FROM:?}" != "${R:?}/safe/data" ] &&
   cp -a "${R:?}"/safe/data/{shared,ledger,acsp-requests,solid,metadata,markdown} "${FROM:?}/" &&
   chown -Rh "${OWNER:?}" "${FROM:?}" && OWNED="${FROM:?}" || { echo "NOT DONE: put it right and go back to step 1"; unset NEW; }
   ```

   Copy no `oxigraph`, no `*.sqlite3` that the run restored, and never a `-wal` or `-shm` file by itself. The
   production server cannot write files that have the wrong owner.
3. Make the volume, fill it and compare. This stops if the name is taken. If it stops half-way, do step 1 again with
   another `NEW`:

   ```bash
   unset FILLED
   [ -d "${FROM:?}" ] && { [ "${FROM%/*}" = "${R:?}/safe" ] || [ "${OWNED:-}" = "$FROM" ] ||
     { echo "Not a whole copy: do step 2 first"; false; }; } &&
   ! docker volume inspect "${NEW:?}" > /dev/null 2>&1 &&
   docker volume create "${NEW:?}" && docker run --rm --network none \
     --mount type=bind,src="${FROM:?}",dst=/from,readonly \
     --mount type=volume,src="${NEW:?}",dst=/to \
     debian:stable-slim sh -c '[ -z "$(ls -A /to)" ] && cp -a /from/. /to/' &&
   same "${NEW:?}" "${FROM:?}" && FILLED="${NEW:?}" || { echo "NOT DONE: put it right and set NEW again"; unset NEW; }
   ```

4. Put the line that this prints into the file that the launcher loads: `.env.dev` or `.env.prod`, or `.env` if there
   is no `.env.dev`. It replaces any older one. `dev` and `prod` use the same volume by default: if you use both, put
   it in both files, or they go on with different data.

   ```bash
   [ "${FILLED:?}" != visionclaw-solid ] && [ -f "${FROM:?}/settings.sqlite3" ] && echo "DATA_VOLUME_NAME=${FILLED:?}"
   ```

5. Only if the pods' volume is **gone**: run step 3 again after this line. Its name is fixed. If the volume is there and
   good, leave it; if it holds something you do not want, stop: nothing here empties a volume.
   If it stops half-way, do not take another name and do not start the server. Only if this step printed
   `visionclaw-solid`, and so made the volume itself: `docker volume rm visionclaw-solid`, then run step 3 again after
   the line below.

   ```bash
   NEW=visionclaw-solid FROM="${R:?}/safe/solid"
   ```

6. Run `./scripts/launch.sh up <env>`. Compose warns that it did not create the volume, and uses it.
7. Read the volume names again, with the `docker inspect` line of [Copy a volume out](#copy-a-volume-out): `/app/data`
   must be the volume you filled. Look at the server's log, the settings, a shared graph and a pod. A corpus sync then
   brings the pages up to date.
8. Change every backup job that names the old volume, such as `DATA_DIR` in the systemd unit.

`./scripts/launch.sh clean` deletes every volume with `visionclaw` in its name: the new one and the old one too.

## Oxigraph and a running server

Oxigraph on RocksDB admits one read-write process, and its documentation calls a
read-only open beside a live writer undefined behaviour (0.4.11 has no shared-read
mode). A second process therefore cannot dump the store while the server holds it,
and the tool, opening it read-write, **fails by name** rather than reading unsafely.

So the server checkpoints itself (owner decision, 16 November 2026). A background task
in the server calls `Store::backup`, which asks RocksDB for a checkpoint of the open
transactional database: a point-in-time image (immutable SST files hard-linked when on
the same filesystem), consistent without pausing writers. It runs off the async
worker threads, once at start and then every interval, and logs one line per run.

| Setting (server) | Default | Meaning |
|---|---|---|
| `ONTOLOGY_CHECKPOINT_DIR` | none (falls back to the older `ONTOLOGY_BACKUP_DIR`) | Where checkpoints are written. Must be outside the data directory. With neither variable set the task does not run and logs why. |
| `ONTOLOGY_CHECKPOINT_INTERVAL_SECS` | 21600 (6 h) | Gap between checkpoints. `0` disables the task, including its first run. |

Each checkpoint is a folder `checkpoint-<UTC stamp>/` holding `store/` (the RocksDB
checkpoint) and `checkpoint.json` (when it was taken, the quad count, the format). It
is built as `.checkpoint-<stamp>.partial` and renamed only when both are on disk, so a
reader never sees a half-written one; a folder without a parsable sidecar is not a
checkpoint. The newest two complete checkpoints are kept. Old `ontology-<uuid>`
folders from the previous boot-only checkpoint are not touched; delete them by hand.

`visionclaw-backup backup --checkpoint-dir <dir>` dumps the latest complete checkpoint
(opened read-only, so the checkpoint itself is not altered), checks its quad count
against the sidecar, refuses one older than the maximum age (default 24 hours, so a
stalled checkpoint task fails the nightly run loudly instead of backing up stale data),
and records in `manifest.json` under `oxigraph_checkpoint` the checkpoint's name, when it
was taken and its quad count. The SQLite databases are safe to snapshot live.

Disk: `link(2)` does not cross mount points, so a checkpoint directory on a separate
Docker volume gets copied SSTs, not hard links; size that volume for about two full
copies of the store (the newest two checkpoints are kept).

Consequence for the RPO: Oxigraph is as old as the latest checkpoint (up to the
checkpoint interval plus the backup interval), the SQLite files as old as the run.
Measured figures, their limits and what to restore for each graph are in
[Oxigraph recovery](../DATA-authority-erasure.md#oxigraph-recovery-measured-2026-12-22).

## Where the backups go: `/mnt/dell`

The owner chose `/mnt/dell`; the default destination in the example unit and
`env.example` is `/mnt/dell/visionclaw-backups`. That path is an NFS mount. It
must be mounted on the host or container where `visionclaw-backup` runs (the example
unit's `RequiresMountsFor` makes systemd wait for it), and the tool must be able to read
the server's `ONTOLOGY_CHECKPOINT_DIR` and `DATA_DIR` there. The checkpoint directory
should be a mounted volume of the server, or the host will not see it.

## Schedule

The repository schedules nothing itself (no cron, supervisor or compose job; the
cron and supervisord snippets in `sqlite-backup-restore.md` are examples). An
example systemd service and timer are in `scripts/systemd/`
(`*.example`; nothing installs them). They run the tool nightly at 03:15 and mark
the unit failed on a non-zero exit.

## Deployment checklist

For another installation, explicitly provision and verify each step:

1. Build the server image from `main` at or after merge `4f02b817c` (2026-11-16), which
   carries the checkpoint task in the server binary (`src/main.rs:720-724`). Compose
   already mounts the `visionclaw-checkpoints` volume at `/app/checkpoints` for both
   profiles (`docker-compose.unified.yml:179,314`); a deployment outside that file needs
   its own volume for the checkpoint directory.
2. Set `ONTOLOGY_CHECKPOINT_DIR` for the server to that directory (outside `/app/data`).
   The interval needs no setting unless 6 hours is wrong.
3. Build `visionclaw-backup` on the host and copy it to `/usr/local/bin`; the production image ships only `visionclaw-server`.
4. Mount `/mnt/dell` on the host, copy and edit the two example units (set
   `VISIONCLAW_BACKUP_CHECKPOINT_DIR` to the checkpoint directory as the host sees it,
   and `DATA_DIR`), then `systemctl enable --now visionclaw-backup.timer`.
5. Check the server log for `ontology checkpoint: wrote`, run `visionclaw-backup verify` on the first run, then a `restore` into an empty directory on the live data and time it: that figure is the RTO ADR-2103 asks for. The drill in `crates/visionclaw-backup/tests/recovery_objectives.rs` measures the same steps on synthetic data.

Evidence that the tool works: `docs/estate-closeout/2026-11-16/store-backup-restore-test.md`
(synthetic fixtures), plus the linked deployment receipt (real stores).

The deployed host uses a user-systemd Docker one-shot, not direct traversal of
Docker's private volume directories: data and checkpoints are read-only mounts (this works only
while the server runs: after a clean stop SQLite must write beside its databases, and the run fails),
network is disabled, the executable is mounted read-only, output is the private
NAS directory, and `UMask=0077` applies inside and outside the container. The
example host-binary unit remains a template, not an installer. Both approaches
must refuse a missing NAS mount. Keep the one-shot's image and executable when
reclaiming old runtime images.

## The server refuses to start: "SST file is ahead of WALs"

**For this one error only**, on a store that was run by a build of `main` from 2026-12-24 between #104
and #109. Those builds could leave a finished log that RocksDB takes for damage (ADR-2253). With any other
error, or a store no such build has run, a log may hold data that is nowhere else: restore a checkpoint
instead (below).

**Opening the store after step 3 cannot be undone.** On a healthy store these steps lost a whole batch of
data, and putting the logs back did not bring it back. Only the untouched copy from step 1 does.

The current build does not repair such a store by itself. Never run or go back to a build from #104 to
#109: they break new stores, at the third start in our tests.

1. Stop the server. **Copy the whole data folder and the checkpoint folder to a new, empty place**, and keep both
   copies untouched until the end. A server that starts writes a checkpoint and keeps only two, so two trial
   starts would remove your good ones.

   ```bash
   R=/srv/recovery                                  # a new folder: if it is there, this stops; set another one
   mkdir -m 700 "${R:?}" && mkdir "${R:?}/safe" &&
   cp -a "${DATA_DIR:?}" "${R:?}/safe/data" &&
   cp -a "${ONTOLOGY_CHECKPOINT_DIR:?}" "${R:?}/safe/checkpoints" || unset R
   ```

2. Make a second copy, from the first, to work on. Do nothing in the original: even the count in step 4
   changes the SQLite files of the folder it reads (their pending log is merged).

   ```bash
   mkdir "${R:?}/trial" && cp -a "${R:?}/safe/data/." "${R:?}/trial/" &&
   ls "${R:?}"/trial/oxigraph/*.log
   ```

   Look at the `.log` files with a number for a name, such as `000679.log`. (`LOG` and `LOG.old.*` are
   RocksDB's own messages: leave them.)
3. In `trial/oxigraph`, move every numbered `.log` except the one with the highest number to another
   folder. Delete nothing.
4. Count what it holds, without a server:

   ```bash
   env -u VISIONCLAW_BACKUP_CHECKPOINT_DIR -u VISIONCLAW_BACKUP_OXIGRAPH_DIR \
     visionclaw-backup backup --data-dir "${R:?}/trial" --dest "${R:?}/count"   # a new, empty folder
   grep '"quads"' "${R:?}"/count/*/manifest.json                    # the trial copy
   cat "${R:?}"/safe/checkpoints/checkpoint-*/checkpoint.json       # "triples": the same count, at that time
   ```

   Never use the folder of your regular backups for `--dest`: the tool removes old runs there. The count
   should be close to that of the newest checkpoint, and differ only by what changed since. **Do not judge
   by the pages a running server shows:** a sync fills even an empty store with all pages, but not with
   what exists only in the store, such as the provenance records.
5. If the count is right, move the original `$DATA_DIR/oxigraph` aside, copy `trial/oxigraph` into its place
   and start the server. If the count fails (a store with no statements is refused) or is too low, stop, and restore the checkpoint.

If you must start a server on a trial copy, set `ONTOLOGY_CHECKPOINT_INTERVAL_SECS=0`, so that it writes
and removes no checkpoints.

**To restore a checkpoint**, with the server stopped: move `$DATA_DIR/oxigraph` away and copy
`checkpoint-<newest>/store` from the safe copy to `$DATA_DIR/oxigraph`. What was written after the
checkpoint is missing; the next sync brings back the pages.

**With Docker volumes**, do step 1 with [Copy a volume out](#copy-a-volume-out), for the data and the checkpoints, and
keep its `R`. Instead of step 5, [put the trial copy into an empty volume](#put-a-folder-back-into-an-empty-volume) with
`FROM="${R:?}/trial"`. Set its owner first, without the `cp` line there: the count in step 4 opened it. For a
checkpoint, do the same with a copy of `safe/data` in which `oxigraph` is the checkpoint's `store`.

`cp -a` as root keeps each file's owner. Other ways of copying can leave files that the server's user
cannot write; compare `ls -ln` with the original before you start it.

Tested on copies: the log steps opened all 52 broken test stores and, in the review, 17 of 17 broken by a
real server, each complete. All steps were run as written on a copy of a real store with 2.4 million quads:
no file of the original or of the checkpoints changed before step 5. Three starts after it then removed
both original checkpoints, and the safe copies were still unchanged. The commands of steps 1, 2 and 4 were since
changed to use `R`, and run again on made-up data only. The Docker commands were not run.
