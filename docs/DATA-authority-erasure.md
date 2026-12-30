---
title: Data Authority & Erasure
doc_id: VC-DATA
version: 0.3.6
status: draft-for-ratification
verified_commit: 
changelog:
  - "0.3.6 (2026-12-30): `visionclaw-backup` names the folder that a killed run left, as it names the others that no rotation removes (ADR-2280, point 11). No invariant changed."
  - "0.3.5 (2026-12-30): which backup folders no rotation removes, and that a copy of the candidates in them stays until somebody deletes them (ADR-2280, point 11). No invariant changed."
  - "0.3.4 (2026-12-29): agent memory is described without Agentbox, which was retired on 19 December 2026: who writes RuVector now, and that the paired erasure record cannot land. No owner, store or invariant changed."
  - "0.3.3 (2026-12-29): co-analysis: whoever has given verdicts may erase them without a role, no log has an address of the candidate routes, and what is done with a row that cannot be read (ADR-2280, ADR-2281). No invariant changed."
  - "0.3.2 (2026-12-29): co-analysis: which sync ends the wait after a start, and how an erasure leaves no copy in the file (ADR-2280). No invariant changed."
  - "0.3.1 (2026-12-28): co-analysis: which pages count as gone or held back for the erasure and which do not, nothing is shown before a sync has finished, and the backup of the other stores goes on without a damaged candidates file (review of ADR-2280's store). No invariant changed."
  - "0.3.0 (2026-12-28): co-analysis candidates and verdicts: their owner and store, their erasure at the end of a sync and at a person's request, and their optional backup (ADR-2280, proposed; off by default). Invariant 7 added."
  - "0.2.19 (2026-12-28): expired shares are removed at start and every hour, not only at the next start; a share restored without its file answers 500 (external review of 2026-12-28). No invariant changed."
  - "0.2.18 (2026-12-28): a restore compares the provenance graph with the dump, statement by statement (ADR-2103)."
  - "0.2.17 (2026-12-25): the words of a recording reach no agent, voice loop or Jev (ADR-2262, decision 15, proposed). No invariant changed."
  - "0.2.16 (2026-12-26): the controls to delete a pod or a file in it are gone, and saved views stay where they are (ADR-2274)."
  - "0.2.15 (2026-12-26): the questions that wait for the owner are listed, with their register ids. No rule changed."
  - "0.2.14 (2026-12-25): what a headset has spoken goes to the speech service and is not kept (ADR-2262, proposed). No invariant changed."
  - "0.2.13 (2026-12-24): one ingest path: the graph is built by the corpus sync alone and never from the markdown mirror (ADR-2267, proposed). No invariant changed."
  - "0.2.12 (2026-12-25): the sync keeps the names of pages it does not publish, so that no text names them (ADR-2040). No invariant changed."
  - "0.2.11 (2026-12-24): a share or export is opened without the pages that are gone or that its maker no longer sees (ADR-2269). No invariant changed."
  - "0.2.10 (2026-12-24): a page that an incomplete GitHub listing leaves out stays (ADR-2040). No invariant changed."
  - "0.2.9 (2026-12-24): what becomes of a withdrawn page in the markdown mirror, and where else text of a page may remain (ADR-2040). No invariant changed."
  - "0.2.8 (2026-12-24): held speech from a headset (ADR-2262, proposed) added to what becomes of audio and transcripts. No invariant changed."
  - "0.2.7 (2026-12-24): the saved layout added to the store table (ADR-2252, proposed)."
  - "0.2.6 (2026-12-23): line citations refreshed on the merged tree; no rule changed."
  - "0.2.5 (2026-12-23): What becomes of audio and transcripts is stated, Codescape's timeline file included. Regenerating the derived graphs keeps `:observed` (ADR-2015)."
  - "0.2.4 (2026-12-21): Oxigraph recovery: measured RPO and RTO figures with their limits, and the per-graph restore policy (ADR-2103 Decision items 2 and 4). No invariant changed; the figures are measured, not ratified."
  - "0.2.3 (2026-11-23): Backup-coverage bullet corrected: the visionclaw-backup tool and the periodic Oxigraph checkpoint are on main since 4f02b817c (2026-11-16), checkpointing is on by default in compose, and the host runs a nightly backup timer; the earlier text said both were unmerged. No invariant changed. Verified at 4900ec60b."
  - "0.2.2 (2026-10-30): PROPOSED only, nothing implemented. ADR-2157 and ADR-2161 add a Proposed section: the NIP-29 membership cache and its persisted per-kind (rev, created_at, event id, content digest) group-state watermark (distinct from the catalogue watermark (rev, event id)), remote data spaces as render-only, and cross-space link records as 7-day leases with tombstones (audit round 2). The ownership matrix and Invariants are untouched. Drafted against e74bcddc7."
  - "0.2.1 (2026-09-06): Remediation — 2026-09-05 section: Wave 3 ADRs (2094–2101, 2061, 2071, 2085; proposed 2102–2105) and the ledger/diagram re-verification landed in 2cf222406 — re-verified at "
  - "0.2.0 — Authored-content owner restated as the Obsidian vault gate (frontmatter `public: true` / `owl-class`, ADR-2040); citations marked `:~` pending re-verification against the vault reader."
  - "0.1.1 — fix GRAPH_PROVENANCE citation 53→55; widen named-graph range 50-55→46-55; add RBAC_ALLOW_OWNERLESS file:line citations"
sources:
  - crates/visionclaw-adapters/src/oxigraph_ontology_repository.rs
  - src/services/role_store.rs
  - src/middleware/rbac_gate.rs
  - crates/visionclaw-domain/src/utils/visibility_filter.rs
  - src/handlers/socket_flow_handler/position_updates.rs
  - scripts/backup-sqlite.sh
  - src/bin/sync_corpus.rs
  - src/services/file_service.rs
date: 2026-08-31
---

# Data Authority & Erasure

## Purpose

Defines the single authoritative owner for each data class in the estate, the
store that actually wins today, and how dual-writes linearise. Erasure and
backup are covered honestly, including where they do not yet exist.

## Current State

### Ownership matrix

Each data class has exactly one authoritative store. "Wins today" is what the
running code reads back as truth, regardless of what legacy ADR prose claims.

| Data class | Authoritative owner (today) | Store / mechanism | Linearisation point |
|---|---|---|---|
| Authored content | Vault `public: true` / `owl-class` markdown (ingested from the local vault via `CorpusSource`, ADR-2114) | `src/services/github_sync_service.rs`, run by the server and by `src/bin/sync_corpus.rs`; gate per [ADR-2040](adr/ADR-2040-obsidian-vault-frontmatter-gate.md) / [`VAULT-corpus-format.md`](VAULT-corpus-format.md) §V4 | Sync run marker (`mtime:size` locally, blob SHA on GitHub); last-writer = the vault edit |
| Visibility intent | Node `visibility` column + owner pubkey | SQLite (settings/node metadata), projected by `visibility_filter.rs` | Write to the node metadata row |
| Graph projection | Oxigraph named graphs | `oxigraph_ontology_repository.rs` (`GRAPH_KNOWLEDGE`) | Oxigraph transaction commit |
| Ontology (asserted + inferred) | Oxigraph | `GRAPH_ONTOLOGY` / `GRAPH_ONTOLOGY_INFERRED` | Oxigraph transaction commit; inferred is derived, never primary. A sync removes the class of an erased page together with its IRI in the record of classes given (`urn:ngm:graph:migrations`, ADR-2252) |
| Operational state | SQLite (WAL) | `data/{kpi,enrichment,settings,liveness}.sqlite3` | SQLite commit |
| Graph shares (a snapshot of the creator's view, ADR-060) | SQLite share store + the share file | `data/shares.sqlite3` (`src/adapters/sqlite_share_repository.rs`), file under `data/shared/` | SQLite commit; the file is written first and removed if the row is not |
| Co-analysis candidates and verdicts (ADR-2280; off by default) | The server; an offline run owns nothing once it is loaded | `data/candidates.sqlite3`, `sqlite_candidate_repository.rs`; page names, byte ranges and digests, no text | SQLite transaction commit |
| Graph layout (node positions) | The GPU engine; a cache on disk (ADR-2252) | `data/saved-layout.json` (`src/actors/gpu/saved_layout.rs`), by `metadata_id`, private pages included; not backed up, not served | Rename of the finished file. A page that leaves the graph of a running engine leaves the file at the next save; without a GPU, after a tripped breaker, or if removed while the server is stopped, it stays named until a later save or until the file is deleted (ADR-2252) |
| Vector / agent memory | RuVector (external Postgres, not part of this stack) | Written by the agent runtime's memory tools: in Stratum [each member's store, or one shared pool on a single-owner node](https://github.com/DreamLab-AI/stratum/blob/main/docs/diagrams/workspace/06-memory.md). `mcp__claude-flow__memory_*` was their name under Agentbox, retired on 19 December 2026. The server itself writes only its class index, off by default (`src/services/ontology_class_index.rs`), and reads the store for the memory cloud (`RUVECTOR_PG_CONNINFO`) | Embedding-pipeline insert |
| Event journal / provenance | Oxigraph append-only | `GRAPH_PROVENANCE` (PROV-O reification), `oxigraph_ontology_repository.rs:55,641,2568` | Append-only in operation (no runtime delete path; exceptions: a recorded contract refit, ADR-2102 erasure; ADR-2016). Since VisionFlow ADR-2022 it also holds corpus history: each full sync appends assertion-versions for public class typing and class relations, and closes a version that left the corpus by appending a closure record, never an end on the version (`crates/visionclaw-adapters/src/corpus_history.rs`, ADR-2219) |
| Audit evidence (RBAC/auth) | SQLite role store | `src/services/role_store.rs` | Role-store write |
| Credentials | `.env` plaintext | filesystem | N/A — see divergences (SOPS never executed) |

The markdown mirror (`/workspace/ext/data/markdown`, `src/services/file_service.rs`) is
a copy, not a source. It is filled at start-up for a GitHub corpus only, and only
`GET /api/files/get_content/{filename}` reads it. The graph is never built from it
(ADR-2267). What becomes of a withdrawn page in it is described below.

### Store of record

The triple store is embedded Oxigraph (RocksDB backend, SPARQL 1.1); Neo4j is
100% removed (legacy ADR-132, no `neo4rs` in tree). Named-graph layout is fixed
in code: `GRAPH_ONTOLOGY`, `GRAPH_ONTOLOGY_INFERRED`, `GRAPH_KNOWLEDGE`,
`GRAPH_AGENT`, `GRAPH_SHAPES`, `GRAPH_PROVENANCE`
(`oxigraph_ontology_repository.rs:46-55`). Non-triple state lives in five
SQLite databases (the five below, `shares.sqlite3` included since 2026-11-06) in WAL mode inside the `visionclaw-data` Docker volume at
`/app/data` (`scripts/backup-sqlite.sh:10-16`).

### Conflict resolution per class

- **Authored content vs graph projection.** GitHub is upstream; the Oxigraph
  `GRAPH_KNOWLEDGE` projection is derived from a sync run and is regenerated,
  never hand-edited. On conflict the sync overwrites the projection.
- **Ontology asserted vs inferred.** `:assert` is authored; `:inferred` is
  whelk-derived and rebuilt on each reasoner run — never a source of truth.
  The `:derived` graphs (`:summary`, `:observed`) are the ONLY writeback path
  through `/api/ontology/derived`; `:assert`/`:inferred` are never writable
  there (`oxigraph_ontology_repository.rs:56-65`).
- **Visibility intent.** The SQLite metadata row wins. The wire encoder applies
  it fail-closed: anonymous or unknown-owner callers are dropped to public-only
  (`visibility_filter.rs:11-14,74`).
- **Audit/RBAC.** Role store resolves the effective role with precedence
  explicit-assignment → power-user-Admin → default `Editor`, failing closed to
  `Viewer` on any error (`role_store.rs:512-527`, `effective_role`).

### Speech: what is kept, logged and sent out

- **Kept.** VisionClaw writes no audio and no transcript to disk, and keeps no
  turns of a voice session. The words of a spoken task are held in memory: while
  it waits for its confirmation (confirmable for 60 s, `PROPOSAL_LIFE`), until it
  is replaced or declined or the socket closes; once confirmed, as the asker's
  last task (`ForumTasks`), with no time limit, until their next confirmed task
  or a restart. A confirmed task that is then dropped or refused stays in that
  memory too.
- **A confirmed spoken task goes to the forum.** Its words are the title (cut
  short) and description of a card on the board and the instructions of the
  intent that asks the agent (`src/services/forum_task.rs`). The person signs
  both and the forum's relay keeps them, so an erasure request has to be passed
  on to the forum.
- **Logged.** The kind of a spoken command and its length, never its words
  (`describe_intent`, `src/services/speech_service.rs`).
- **Sent out.** Audio goes to the configured recogniser: the Whisper service by
  default, or OpenAI when that provider is selected. The words of a recording go
  no further: no agent, voice loop or Jev is sent them (ADR-2262, decision 15).
  Before 25 December 2026 a spoken task went to the agent runtime over MCP, and,
  where configured, to the voice-intent producer and to Jev. An erasure request
  for that time has to be passed on to each of them.
- **Held speech from a headset** (ADR-2262, proposed) is held in memory until the
  wearer lets go, then sent to the recogniser at `VISIONCLAW_ASR_URL` and dropped.
  Its words go back to that headset and nowhere else: not to the voice loop, Jev or
  an agent. The log has the length in seconds, the time taken and an error code.
- **Spoken replies in a headset** (ADR-2262, proposed): the sentence on the wearer's
  card, which may hold the name of a node, goes to the speech service at
  `VISIONCLAW_TTS_URL`. Neither the sentence nor its sound is logged or stored here.
- **Codescape** does keep words: a spoken utterance is a `Say` entry with its text
  in `<data>/<repo>/timeline.jsonl`. The file rotates at 10 MB and three older
  files are kept, so an entry goes only when about 40 MB newer has been written;
  no age limit applies. To erase one sooner, delete the files.

### Pages that are withdrawn or deleted

A page leaves the graph at the next sync after it is withdrawn or deleted. A page
counts as deleted only if a complete listing lacks it: when GitHub cuts its listing
short, or the fallback listing is used, the pages it leaves out stay until a complete
one (ADR-2040). The markdown mirror (`/workspace/ext/data/markdown`, GitHub corpus only) follows it
(ADR-2040):

- `GET /api/files/get_content/{filename}` serves a copy only while the loaded graph
  shows the caller that page, and only if the copy is the page's present text. For
  anything else, and when the graph or the sync record cannot be read, it answers as
  for an unknown page. With a local corpus it has nothing to serve.
- Each sync deletes the copies of pages known to be withdrawn or gone, if the mirror
  wrote them, and writes the published pages it read
  (`src/services/markdown_mirror.rs`). A copy nobody can judge stays, is not served,
  and is named in the log with the reason.

Text or facts of the page can remain elsewhere, and no sync removes them:

| Where | What | Until |
|---|---|---|
| Record of unpublished pages (`withheld_pages` in `data/settings.sqlite3`, ADR-2040) | path, title, aliases and IRIs of every page that is not public, and of deleted ones, for older shares; no text, never sent | a published page leaves it at the next sync; the names of a deleted page stay until the row is deleted by hand |
| Graph shares (`data/shared/`) | the file keeps the sharer's view at that time, and a GEXF or DOT file has a record of its pages' names beside it. Whoever opens the share gets it without pages that are gone or that the sharer no longer sees (ADR-2269); a GraphML or CSV share still has their numbers and links, without names | the expiry the sharer set, or deletion; without either it stays |
| Graph exports | the same, for the maker only | 24 hours |
| Derived graph `:summary` | what approved proposals wrote about a class | kept: it is rebuilt from the stored decisions |
| RuVector `ontology-classes` (off by default) | a class's condensed summary | deletion there |
| Provenance graph | class typing and relations of public pages, no text | kept by design (ADR-2016) |
| Enrichment proposals (`data/enrichment.sqlite3`) | what a proposal quoted | kept as the decision's record |
| Checkpoints and backups | everything above and the graph store | their rotation; unfinished folders, and runs dated later than the newest one, stay until somebody deletes them |
| Bundle files of offline co-analysis runs | page names, passage places and digests, no text; kept outside the server and the repository | whoever made the file deletes it |

**Candidates (ADR-2280).** At the end of a sync every candidate that names a page that is private, withdrawn or gone is
deleted with its verdicts, passages and proposal references, without a note, count or log line. Until then the check on
every read hides it. A page is taken for gone only after a complete listing in which every base path has a page, the rule
by which the graph drops nodes: a vault without a page may just not be mounted. So if the last page of a vault is deleted,
its candidates stay, and stay visible as the page itself does in the graph, until the vault has a page again. Two kinds of
page are hidden and not erased: one with frontmatter that cannot be read, until somebody says it is private, and a public
page while a private note has its name. The server shows nothing of the store until a sync since its start has seen a
complete, non-empty corpus and finished this erasure, because the file may be an old copy that was put back
(`sqlite_candidate_repository.rs`, `is_checked`). An erasure that deleted something, or that follows a load, also writes
the file anew and empties its write-ahead log; what its duration and the file's size still tell is in ADR-2280, point 11. A person's verdicts are deleted on request: their own with their
key alone, whatever their role is now, and another's by an administrator. The note that a verdict was removed says neither whose nor how
many. No log has an address of the candidate routes, which would name a question after its erasure (`src/utils/log_path.rs`). A
stored candidate that cannot be read is shown to nobody and stays until its page, its person or a newer run takes it. Backups keep both until they are rotated out. No rotation removes a folder that a killed run left unfinished, one whose manifest is missing or cannot be read, or, for `visionclaw-backup`, one with a file that is missing or of the wrong size, or, while its date is ahead, a run dated later than the new one: they keep both until somebody deletes them by hand, and so does a copy that was set aside. Each run that `visionclaw-backup` publishes names such folders in its destination, the first ten and how many more, but not a copy elsewhere. After a restore, repeat the persons' erasures. No log or manifest of
a backup has the size or the row counts of this file.

### Linearisation of dual-writes

There is no cross-store two-phase commit. Each class linearises at its own
store's commit point (table above). Where a write fans out to two stores
(content sync → Oxigraph projection; agent action → RuVector + provenance), the
authoritative store commits first and the secondary is best-effort. There is no
distributed transaction and no compensating-action framework in code.

## Known divergences & open items

- **Agent memory has no erasure from VisionClaw.** The browser code that kept agents'
  memory in a pod, `deleteAgentMemory` with it, was never called and has gone
  (ADR-2238, 2026-12-26). An embedding row in RuVector stays, and stays searchable,
  until somebody deletes it there. RuVector is an external Postgres store, written
  via MCP and read by the memory cloud, with no delete-propagation hook. This is the single largest erasure hole.
- **No estate-wide erasure design.** There is no subject-erasure orchestration
  that spans GitHub content, Oxigraph graphs, SQLite state, RuVector vectors and
  the append-only provenance graph. `GRAPH_PROVENANCE` is append-only by design
  (`oxigraph_ontology_repository.rs:55`), so a compliant erasure story must define
  crypto-shredding or redaction for it — neither exists today.
- **Sources-of-truth conflict (legacy).** Legacy ADRs assign primacy to
  Oxigraph (132), Pod write-master (050/052), GitHub `public::true` (051),
  RuVector for agent memory (030) and provenance trails (033/034/124/128). Code
  resolves this as the matrix above; the legacy prose is not reconciled and must
  not be treated as authority.
- **Backup coverage is partial.** `scripts/backup-sqlite.sh` takes lock-consistent online
  snapshots of the SQLite DBs via the SQLite backup API; its default destination is
  `./backups/sqlite`, outside `./data`. Membership is a contract (ADR-2069): a missing
  member of `REQUIRED_DBS` (`settings`, `enrichment`, `kpi`, `shares`) aborts the run and
  publishes no manifest, while a missing `OPTIONAL_DBS` member (`liveness`; `candidates` is optional too, because
  a server with co-analysis off has none. Where it is on, name it in `REQUIRED_DBS`: verdicts
  cannot be rebuilt) is logged and skipped. An optional member that is there and cannot be copied
  is named as an error and in the manifest (`failed_optional`), and the others are backed up. **Oxigraph (corrected 2026-11-23):** the `visionclaw-backup` tool
  (`crates/visionclaw-backup`, workspace member at `Cargo.toml:21`, ADR-2103) is on `main`
  since merge `4f02b817c` (2026-11-16). `backup` dumps the whole store as N-Quads alongside
  SQLite snapshots under a SHA-256 manifest; `verify` and `restore` (into an empty
  directory) complete the set (`crates/visionclaw-backup/src/main.rs:19-40`). The server
  writes its own periodic Oxigraph checkpoint from the open writer, first at start and then
  every `ONTOLOGY_CHECKPOINT_INTERVAL_SECS` (default 6 hours; `0` disables), into
  `ONTOLOGY_CHECKPOINT_DIR` (`src/main.rs:717-721`, `src/services/ontology_checkpoint.rs:23,80-95`);
  this is the live-writer-safe source the tool backs up. Compose turns it on by default
  (`docker-compose.unified.yml:26-28`, volume `visionclaw-checkpoints` at `:184,327,713`).
  The repository schedules nothing itself: `scripts/systemd/visionclaw-backup.{service,timer}.example`
  are templates. On the deployed host a nightly 03:15 user timer runs the tool against the
  server checkpoint, and a real stopped-server backup restored into an empty directory in
  19.512 s (2,093,326 quads) on 2026-11-16
  (`docs/estate-closeout/2026-11-16/deployment-rollout.md:60-86`). That figure is restore
  execution time, not an incident RTO. The receipt puts the worst-case Oxigraph age at
  roughly 30 hours (6-hour checkpoints, nightly runs) before a failure or delay shows; the
  tool refuses a checkpoint older than 24 hours. Measured figures and the per-graph restore
  policy are in [Oxigraph recovery](#oxigraph-recovery-measured-2026-12-22) below. There is still no
  cross-store consistent restore and no ratified RPO/RTO; ADR-2103 stays proposed with
  partial implementation.
- **Graph shares persist, and hold the creator's private nodes.** A share is a file
  of the creator's view at share time (`get_current_graph`, ADR-060), so it can carry
  the creator's own private nodes. Until 2026-11-06 the share record lived in a map per
  actix worker and vanished on restart, leaving the file orphaned under `data/shared/`;
  share creation also always failed (the export file was looked up under the wrong
  name). The record now lives in `data/shares.sqlite3`, one store for every worker,
  built once (`src/app_state.rs:509`, `src/main.rs:895-904`). Retention: a share
  with `expires_in_hours` is answered 410 after expiry, and its file and then its row are
  removed at start-up and every hour after (`sweep_expired_shares`,
  `src/services/share_contents.rs:113-146`, `src/main.rs:896-899`); `ShareRequest::default` sets 7 days, but a
  request may omit the expiry, and such a share is kept until its creator deletes it.
  Only the recorded creator may delete (`withdraw_owned`). **Accepted (2026-11-06):** a
  share is the creator's own view (`caller_view` in `get_current_graph`),
  so it carries every node the creator could see, private ones included, and any
  authenticated holder of the link reads them (`get_shared_graph`). The view was also
  accepted as frozen; ADR-2269 reversed that on 2026-12-24: a page is shown only while it
  exists and the creator still sees it. That a share carries private pages is the
  sharer's choice, the same as mailing an export, not a visibility leak; the register row is
  closed as accepted, not fixed. **Open:** no per-user erasure
  path reaches shares, so erasing a user leaves the shares they created (rows carry
  `creator_id`) and their files. `scripts/backup-sqlite.sh` backs up `shares.sqlite3`
  since 2026-11-06 (a required member, `scripts/backup-sqlite.sh:81`), but not `data/shared/`,
  so a restore keeps the share rows and loses
  their files (content is not lost: a share is a copy). Such a share is still listed as live:
  `GET /api/graph-export/shared/{id}` answers 500, not 404 or 410, because the row is found
  and the file is not (`src/handlers/graph_export_handler.rs:473-475`; read at `80f844877`,
  [external review of 2026-12-28](reference/external-review-2026-12-28.md)).
- **Credentials.** SOPS (legacy ADR-109, VisionClaw) was accepted 2026-05-09 but
  NEVER EXECUTED — `.env` is plaintext, no SOPS artifacts in tree. Open.
- **Open-by-default posture is a compose choice, not a code default.** The code
  fails closed: `public_reads_enabled()` ends `.unwrap_or(false)`
  (`rbac_gate.rs:122-129`), whose doc comment states that "the absence of a
  security flag must never widen access", and `main.rs:758-768` refuses to start
  on an owner-less store unless `RBAC_ALLOW_OWNERLESS` is set explicitly
  (env const `role_store.rs:33`). The shipped compose inverts both:
  `RBAC_PUBLIC_READS: "${RBAC_PUBLIC_READS:-1}"`
  (`docker-compose.unified.yml:93`) and
  `RBAC_ALLOW_OWNERLESS: "${RBAC_ALLOW_OWNERLESS:-1}"` (`:94`). An unassigned
  authenticated pubkey then resolves to `Editor` via `effective_role`
  (`role_store.rs:512`). The open posture is ADR-2027's deliberate demo default
  and stays; corrected here (ADR-2069, ADR-2070 pass; raised by estate ADR-2087)
  because this document previously described the *code* default as open, which
  contradicted `docs/SECURITY-profiles.md`.
- **Landing 2026-08-31.** `PUBKEY_VISIBILITY_FILTER` now defaults ON
  (`position_updates.rs:35-42`, `unwrap_or(true)`) — the privacy encoder was
  previously inert. NIP-98 single-use replay cache added (`src/utils/nip98.rs`).
  These are reflected as current state above.
- **Identifier grammars unreconciled.** `vc:{domain}/{slug}` (legacy ADR-100),
  `urn:visionclaw:*` (105), `visionclaw:owner:{npub}/kg/...` (050), and two rules shared
  with the retired Agentbox, hex-canonical/npub-display (053) and
  minted-URNs-may-return-null (063), coexist. The last still governs how the code maps
  the legacy `urn:agentbox:*` names
  ([mapping](IDENTIFIER-taxonomy.md#cross-substrate-mapping-legacy-urnagentbox--visionclaw)).
  Code mints `urn:ngm:*` IRIs (`oxigraph_ontology_repository.rs:20-24`). A single
  identifier grammar is not yet agreed — cross-class joins rely on convention.

## Proposed (ADR-2157, ADR-2161; proposed, not implemented): membership cache, remote spaces, links

Nothing below exists at `e74bcddc7`, and the ownership matrix above is deliberately unchanged because it records what the code reads back as truth today.

| Data class | Authoritative owner | Store / mechanism | Linearisation point |
|---|---|---|---|
| Space membership (NIP-29 39002) | The space's **home relay**, which signs it (authored by the zone cohort for a zone-backed group, by the home's own event stream for a standalone one) | Not held by VisionClaw as a record. VisionClaw keeps an in-memory cache rebuilt from the persistent subscription | The home relay's signed 39002 (replace-by-`d`; a snapshot replaces another on a greater `["rev"]`, or on an equal `rev` with identical content and later `created_at` (heartbeat); equal `rev` with different content is rejected) |

- **Membership authority has two layers.** Zone cohorts author membership for zone-backed groups; a standalone group takes its membership from the home's own admitted NIP-29 event stream (forum ADR-2030 D3). Either way the home signs the authoritative 39002 projection, and that signed projection is all VisionClaw consumes.
- **Class: disposable derived projection** (Invariant 1 holds: one write-master, the relay). The cache has no write path, is never the source for another store, is excluded from SQLite and Oxigraph backups, and is lost on restart by design; the subscription rebuilds it. The one persisted item is a **watermark per room and per kind** holding (`rev`, `created_at`, event id, content digest), so a replay or late-older snapshot cannot replace a newer one after restart. After a restart the exact accepted event (same id) may be rehydrated from the subscription but is never treated as newer. It holds no member data and no signed payload.
- **Fail closed.** An empty cache, or a 39002 with `now - created_at > L + S` (lease L = 60 s, skew S = 10 s), or one dated beyond `now + S`, refuses admission and closes joined sessions, which are re-checked every C = 10 s; the end-to-end bound is D = 90 s. The home stops re-signing when its cohort projection lags, so the cache goes stale and denies. It never admits (see IDENTITY-authority-chain, Proposed section).
- **Erasure.** The cache holds only the DIDs on the relay's own member list for the groups served, and is never exposed to clients beyond the roster they already receive. Erasing a member is the relay's 9001; the cache follows on the next event. VisionClaw has no copy to purge beyond process memory.
- **Open:** if the member list (not only the watermark) is ever persisted, it becomes a secondary store under Invariant 6 and needs an observable drop path.

### Remote data spaces and link records (ADR-2161, proposed)

| Data class | Authoritative owner | Store / mechanism | Class |
|---|---|---|---|
| A remote node's data-space content | The **home node** | **Never persisted** by any consumer. Render-only in the viewer's session | none held |
| Cross-space link, asserting node's own record `(local subject URN, predicate, remote object URN, asserting node key)` | The **asserting node** (sole write-master) | The asserting node's own store | **Primary local data**: authored there, erasable by its author, **not disposable**. Lease T = 7 days means re-announce to peers, not drop |
| Cross-space link, received copy (from `link_notice`) at the object's owner, and any viewer render state | The **asserting node** (the copy is authoritative for nothing) | Memory or lease-bounded store at the receiver; the viewer's session memory | **Foreign reference**: a disposable projection, purged on retraction or lease expiry, reconstructible by the asserter's re-announcement |

- A remote node is render-only: no consumer copies its nodes, edges, owners or positions into any durable store, server-side import, cache or backup. A **disposable session-memory render store** in the viewer (one per connection, ADR-2159, discarded on disconnect) is permitted, and is how the content is viewed. Home erasure is complete when its `/v1/uri` 410 is live; nothing else holds the content. Remote content already on screen leaves the display on receipt of a retraction or on the next (re)connect, whichever is first.
- A received link copy is derived, droppable without loss and authoritative for nothing about the remote node (the asserting node's own record is not: it is primary data, and its lease means re-announce). The copy is a **lease**: it expires after T = 7 days, renewed by the home's catalogue refresh and the asserter's re-announcement, so an offline consumer drops it at expiry whether or not it received the retraction. On a `retraction` or a 410 for its remote URN it is tombstoned and the reference purged within min(receipt + 24 h, lease expiry). Tombstones persist for T + 1 day as anti-resurrection state. A retraction is accepted only from the key `K` named in the URN, and each sender carries a persisted sequence so replays are rejected. A link that embeds a remote owner's pubkey is a foreign reference in the same class and follows the same rule.
- Persisted state added by these proposals: the per-kind watermarks, per-sender sequences, received-link leases and tombstones (disposable or non-personal), and the asserting node's own link records (primary local data, erasable by their author). None holds a remote node's content.

## Questions for the owner — 2026-12-26

Nothing below has been changed on an assumption; an answer names the record that carries it. The register in VisionFlow (`docs/open-work/register.jsonl`; this repository's rows in [TODO-unified.md](TODO-unified.md)) keeps their state under the id given.

| Question | Today, and what is recommended | Id |
|---|---|---|
| Do "Delete pod" and the pod browser's "Delete" for a file stay? | **Answered 2026-12-26 (ADR-2274):** both are removed. The server cannot delete a whole pod. | VC-POD-DELETE-CONTROLS |
| Do saved views stay in the folder that names the member twice? | **Answered 2026-12-26 (ADR-2274):** they stay. Nobody's files move. | VC-POD-VIEWS-DOUBLE-FOLDER |
| Do journal entries belong in the memory cloud? | By default admins and power users see them, and personal notes are left out. The list of what is left out is a setting, and a development build with the full bypass shows the cloud to everybody. No recommendation recorded. | VC-MEMORY-CLOUD-JOURNALS |

## Invariants

These must not silently change:

1. **One authoritative owner per class.** No class may acquire a second
   write-master without an explicit conflict-resolution rule in this table.
2. **`:assert` / `:inferred` / `:provenance` are never writable through the
   derived-writeback path.** Only `:summary` / `:observed` accept writeback.
3. **`GRAPH_PROVENANCE` is append-only in operation.** Runtime writers insert
   only; there is no runtime delete path. It changes otherwise only by an
   operator-approved, offline contract refit recorded in an ADR (never in the
   data; ADR-2016, ADR-2219) or by erasure. Erasure of provenance must be by an
   explicit, documented redaction mechanism — never in-place mutation.
   Corpus history enters this graph only from pages marked `public: true`,
   and only as IRI triples (no labels or other literals), so until ADR-2102
   lands a redaction mechanism no private or owner-scoped content is written
   to a store that cannot delete it. `VISIONCLAW_CORPUS_HISTORY=0` stops the
   writer.
4. **Visibility filtering stays fail-closed.** Unknown-owner or anonymous
   callers get public-only; the default must remain ON.
5. **Role resolution fails closed to `Viewer`.** Errors never escalate.
6. **Secondary-store fan-out is best-effort but must be observable.** A dropped
   secondary write (e.g. RuVector tombstone) must be logged, not swallowed —
   the current silent gap is a defect, not the invariant.
7. **A co-analysis candidate is never written to Oxigraph and is sent only while
   every page in it is public.**

## Change process

This is a living document. Amend it in the same commit that changes any
authoritative-owner assignment, conflict rule, or backup/erasure behaviour.
Every load-bearing claim carries a `file:line` citation; update the citation
when the code moves. Bump `version` (semver: patch for wording, minor for a
new class or rule, major for an owner reassignment) and refresh
`verified_commit`. Ratification requires closing the open items above or
explicitly accepting each as a signed-off trade-off with a named owner.

## Complete-system closeout qualification — 2026-09-04

ADR-2015/2016/2017 now carry CP-02/04/05/08 acceptance conditions backed by
[current source and a temporary backup probe](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/visionclaw-data-runtime.md).
The derived-writeback method is fenced; that does not exclude other governed
asserted-graph writers. Full sync drops knowledge and agent graphs before batch
processing and separately rebuilds asserted ontology, so no corpus-wide atomic
activation is established. Runtime assertions not yet in the corpus can be lost
on that rebuild even while their separate provenance survives.

Provenance emission is insert-only. The earlier record-atomicity gap is now closed locally: `reify_activity` validates its quad set and `commit_quads_with` commits it in one Oxigraph transaction (`crates/visionclaw-adapters/src/provenance_emitter.rs:282-310`). ADR-2016 remains partial for its wider integration acceptance; local record atomicity does not establish cross-store atomicity. SQLite online backup recovers WAL
data in the tested fixture, but required-member coverage, failure-domain
separation and coordinated application restore remain open. Existing statements
of immutable history or off-volume durability must be read with these limits.

## Remediation — 2026-09-05

- **ADR-2069** — ratifies the required/optional backup membership contract and corrects the
  "missing databases are skipped" sentence: a missing `REQUIRED_DBS` member aborts the run and
  publishes no manifest. Oxigraph point-in-time backup remains open.
- **ADR-2070** — corrects the "Open-by-default posture" bullet: the code fails closed
  (`rbac_gate.rs:122-129`, `main.rs:758-768`); the open posture comes from compose
  (`docker-compose.unified.yml:93,94`) and is ADR-2027's deliberate choice. Raised by estate ADR-2087,
  which found this document contradicting `docs/SECURITY-profiles.md`.
- **ADR-2066** — the unwired `/api/inference/*` stack was removed; it is no longer a store consumer.

- **ADR-2102** (proposed) — estate-wide subject-erasure orchestration across GitHub content,
  Oxigraph, SQLite, RuVector and the append-only provenance graph: one durable erasure record,
  five acknowledgements, partial erasure recorded and retryable. Forces the open
  `GRAPH_PROVENANCE` question — crypto-shredding the per-subject key, or provenance declared out
  of erasure scope — as an explicit choice. The RuVector-side half was to be Agentbox's own
  ADR-2060; Agentbox was retired on 19 December 2026, so it cannot land. Erasure from the
  memory store is an open row in Stratum's [D13 table](https://github.com/DreamLab-AI/stratum/blob/main/docs/design/ADR.md).
- **ADR-2103** (proposed) — Oxigraph point-in-time backup with a declared RPO (schedule) and RTO
  (measured restore drill), as a **required** backup member under ADR-2069 semantics. Extends
  ADR-2017's backup posture; `GRAPH_PROVENANCE` is restore-only because it cannot be re-derived.
- **ADR-2104** (proposed) — forces a choice on legacy ADR-109: execute the SOPS rollout or
  formally withdraw the 2026-05-09 acceptance. The tree shows a rollout that started and stopped
  (a 43 MB gitignored `scripts/sops` binary dated to the acceptance day, none of the four
  deliverables). Plaintext `.env` is documented as the interim state under either branch.
- **ADR-2097** — `MetadataActor::refresh_metadata` is deleted, not implemented. It logged one line and returned `Ok(())`, and `RefreshMetadata` had no senders anywhere in the workspace. It could not be implemented honestly either: `MetadataStore` is a `HashMap` type alias, the actor is constructed empty, and `metadata.json` is owned by `FileService`, which pushes rebuilt stores in via `UpdateMetadata`. Single-writer ownership is now documented on the actor so a future reload requirement lands on `FileService` rather than resurrecting the stub.
- **ADR-2254** — supersedes ADR-2097: `MetadataActor`, its messages and `GET /api/pages` are removed. Nothing ever filled the actor, so the route always answered with an empty list.

## Estate audit — 2026-09-07

The ownership table describes canonical stores, not a distributed transaction. The optional `redis` feature adds Nostr-session persistence (`src/services/nostr_service.rs:149-187,245-299`) beyond the default embedded graph and per-writer SQLite stores. Include it in erasure/restore membership when enabled; do not infer that it is deployed from this source path.

Ontology pull publication is not generation-atomic: `src/services/ontology_pull.rs:345-373` writes resources sequentially and writes the manifest last. Storage failure can expose a mixed generation; an ACL existence error is currently treated as absence. ADR-2106 now records the limitation and failure-injection acceptance work. Neither manifest presence nor HTTP success substitutes for cross-store erasure, restore or generation acceptance.


## Proposed shared ontology workspace extension — 2026-10-11

[Shared workspace proposal](adr/ADR-2137-consume-shared-ontology-workspace.md) is proposed, unimplemented and inactive. Keep authored Markdown and machine-readable headers authoritative while making ontology query stores optional rebuildable projections. Existing accepted invariants and running behaviour are unchanged. OCR and document ingestion are outside this scope.

## Source review and compiler provenance (2026-11-15)

VisionFlow ADR-2024 separates content attribution, compilation, human review,
logical derivation and governance admission. `vault-core::Page` assesses the exact
source through Ontomark's portable contract. A changed bound value makes a human
stamp stale; historical review still protects its keys from automated ingest.
Stamp scope and digest metadata survive the OKF parser/writer round-trip.

The legacy vault builder identifies itself with `built_by`, carries source review
counts in scaffold records and `api/v3/pages`, and preserves explicit attestations
through the public redactor. Counts describe original source content, not redacted
projection bytes. Missing source attribution remains unknown; compiler identity
cannot certify content or grant governance admission. Existing context URLs keep
their meanings; the added review terms use `context/v3.jsonld` and `ns/v3.jsonld`.
Ontomark owns the digest and assessment rules; the legacy builder remains a
compatibility consumer pending its separate retirement decision.

## Oxigraph recovery, measured 2026-12-22

These are measurements for ADR-2103, not a service promise: nobody has ratified an RPO or an RTO.

| Quantity | Figure | Where it comes from |
|---|---|---|
| RPO, Oxigraph, worst case on the current schedule | about 30 h 5 min plus one backup run | A checkpoint every 6 h, a backup nightly at 03:15 with up to 5 min of jitter: just before a run is published, the previous one is a day old and its checkpoint may already have been 6 h old. A failed night adds 24 h. |
| RPO, SQLite, worst case | about 24 h 5 min plus one run | The databases are read live during the run. |
| Writes lost if the store dies as a run is published | 52 s of writing (51 to 60 s) | Drill, below. This is the floor the tool itself sets; the schedule dominates it. |
| RTO, tool only: verify, restore, open, first new record | 28 s (27.9 to 32.8 s) | Drill, below. |

**The drill.** `measure_rpo_and_rto` in `crates/visionclaw-backup/tests/recovery_objectives.rs`, release
build, three runs, median and range. A store holds 3,561,085 synthetic quads, the live checkpoint's
count on 2026-11-23, while a writer appends a provenance record about every 20 ms. The drill takes a
server-side checkpoint (0.7 to 0.8 s), backs it up (51 to 59 s, a 300 MiB dump), deletes the live store
when the run is published, restores into an empty directory (28 to 33 s), opens the store and appends.
Every record committed before the checkpoint began was recovered, with no gap in the sequence.

**Limits.**

- The files were on tmpfs, so these are the processing times with no disk. On
  the machine's NVMe disk, then saturated by other builds, two drills were stopped part-way through
  the 300 MiB dump (47 MB after 14 minutes, 72 MB after 9). So there is no figure for a real disk,
  and a backup on a busy one can take far longer than these.
- The machine (Xeon Gold 6154, 72 threads) was busy with other builds: load average 128 to 215.
  The figures are not representative of a quiet host.
- The quads are synthetic: short labels and links, about 90 bytes each. The live store's text is not.
- The one restore of real data, on 2026-11-16, took 19.512 s for 2,093,326 quads.
- Not included: noticing the loss, finding the run on the NFS mount and reading it from there,
  starting the server, and the first corpus sync. A real recovery takes longer.

- These runs appended with the server's own provenance writer. The drill now writes records of the
  same six statements itself, because the backup crate may not depend on the adapters crate (ADR-2005).
  **These timings need retaking** with the drill as it is now, on a quiet machine and a real disk.

Run it again when the store's size class changes; the command is at the top of that file.

**What to restore, graph by graph.** `restore` rebuilds the whole store from one N-Quads file; it has no
option to choose graphs. Restoring everything is therefore the default. The difference matters when no
usable run exists, or when a run is older than the corpus:

| Graph | If it is lost or stale |
|---|---|
| `urn:ngm:graph:provenance` | Restore only. Append-only and not derivable from anything else; what the run lacks is gone. |
| `urn:ngm:graph:ontology:summary`, `urn:ngm:graph:ontology:observed` | Restore. They hold approved write-backs and outside observations, not corpus content. |
| `urn:ngm:graph:ontology:assert`, `urn:ngm:graph:knowledge` | Either. A corpus sync regenerates them, and must be run after a restore in any case, to catch up with the vault. |
| `urn:ngm:graph:ontology:inferred` | Either. The reasoner rebuilds it. |
| `urn:ngm:graph:shapes`, `urn:ngm:graph:cache:sssp`, `urn:ngm:graph:cache:apsp` | Nothing. Shapes are loaded at start-up; the caches are recomputed. |
| `urn:ngm:graph:agent`, `urn:ngm:graph:migrations` and any graph not named here | Restore. Whether they can be rebuilt has not been traced. |

After a restore, the provenance graph is still append-only: `provenance_stays_append_only_after_a_restore`
(`crates/visionclaw-backup/tests/restore_roundtrip.rs`) restores a store that holds the server writer's records,
checks the graph is identical, replays an old record without effect, and appends a new one. That is a test
on a small synthetic store. Every restore also compares the whole provenance graph with the dump, statement by
statement, and the total quad count with the manifest (`crates/visionclaw-backup/src/oxigraph_dump.rs`).
