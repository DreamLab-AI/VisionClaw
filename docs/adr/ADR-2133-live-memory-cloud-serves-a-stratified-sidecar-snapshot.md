---
id: ADR-2133
title: The memory cloud serves a live stratified snapshot of the RuVector sidecar, and query results come from the sidecar's own index
date: 2026-10-07
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [crates/visionclaw-memory-cloud/src, src/services/memory_cloud_service.rs, src/handlers/memory_cloud_handler.rs, src/utils/auth.rs, tests/memory_cloud_live_test.rs, docker-compose.unified.yml, src/middleware/rate_limit.rs, tests/memory_cloud_auth_test.rs, client/src/features/visualisation/memoryCloud/api.ts, client/src/features/visualisation/memoryCloud/MemoryExplorerPanel.tsx, client/src/features/graph/components/GraphCanvas.tsx]
owner: jjohare
review_trigger: "a change of embedding model or dimension; an HNSW rebuild of idx_memory_embedding_hnsw; any request to expose personal-context; the System One rerank egress (ADR-2148) being widened"
repo: visionclaw
domain: PROTOCOL-registry
---

# ADR-2133 — The memory cloud serves a live stratified snapshot of the RuVector sidecar, and query results come from the sidecar's own index

> **Current state, 2026-12-21.** **The read-only role has no provisioner that I could find.** The sidecar's owner is the operator's deployment repository now, not Agentbox, and `ruvector_reader` appears nowhere in that repository. Check which role the connection string uses before claiming least privilege.

## Context
`EmbeddingCloudLayer` read a static `client/public/embedding-cloud.json` (April 2026) from
`scripts/compute-umap-projection.mjs`: an unordered `LIMIT 50000`, a hard-coded fallback database
password, randomly initialised power iteration and max-radius scaling. The sidecar now holds ~215k
rows, ~162k of them `ruvnet-kb`; the snapshot held only hook/bash noise and none of `project-state`,
`patterns`, `ruvnet-kb`, `knowledge/pages` or `dream-cycle`. A browser-side search over a sample
cannot stand in for the real store: it sees ~3 % of the rows. Measured on 2026-10-07, 11 % of
sampled rows cannot find themselves in the sidecar's HNSW top-10, and ~14 % of rows share an exact
duplicate embedding.

## Decision
1. **Live snapshot.** `GET /api/memory-cloud` serves a sample rebuilt by a background task every
   `MEMORY_CLOUD_REFRESH_SECS` (default 900, minimum 60). The first request waits up to 45 s. The
   sample (`MEMORY_CLOUD_SAMPLE`, default 30000, clamped 500..50000; 6000 and 20000 until 2026-10-08) is stratified per namespace: a floor of
   `min(count, 40)`, then the rest ∝ √count, with noise namespaces (`hooks:*`, `command-*`,
   `legacy/*`, `performance-metrics`, `file-history`) weighted ×0.25. Rows are L2-normalised and
   projected by deterministic PCA. The 99th-percentile |coordinate| is scaled to 100.
   `GET /api/memory-cloud/vectors?snapshot=<id>` serves the same rows as little-endian f32. A stale
   id gets 409.
2. **Search honesty.** The browser may run its own HNSW over the sample to *illustrate* graph
   search. Every query is also answered by `POST /api/memory-cloud/query`, the sidecar's own top-k.
   Global queries use `idx_memory_embedding_hnsw` (cosine `<=>`). Namespace-restricted queries use
   an exact scan over `idx_memory_namespace`, because HNSW post-filtering returned 1 of 5 requested
   hits. A global query whose HNSW candidates were mostly excluded (fewer than k rows after the
   filter) reruns as an exact scan. Every response states `sidecar.method` (`hnsw` | `exact`), so the
   client never labels an exact answer as the index's. `score` is cosine similarity. `sampleIndex` places a hit in the cloud, or is null. The UI
   shows the sidecar's list beside any browser trajectory and never presents the sample search as
   the store's answer.
3. **Measured recall.** After each build the server runs 20 sampled rows through the HNSW path and
   through an exact sequential scan (`SET LOCAL enable_indexscan = off; enable_bitmapscan = off`),
   with k = 10. It checks both plans with `EXPLAIN` and caches tie-aware recall@10 (a hit counts
   when its distance ≤ the 10th exact distance + 1e-6) and the mean latencies.
   `GET /api/memory-cloud/health` reports it with per-namespace counts, the extension version and
   embedder reachability, all served from state cached by the refresh cycle: health never runs a
   `GROUP BY` or calls the embedder per request, so it cannot be used to load either.
4. **Privacy.** `MEMORY_CLOUD_EXCLUDE_NAMESPACES` (default `personal-context`; an empty value keeps
   the default) is never sampled, searched, probed or listed in health. Sidecar sessions run with
   `default_transaction_read_only=on` and connect as the SELECT-only `ruvector_reader` role that the
   sidecar's owner (agentbox) provisions. The connection string comes only from
   `RUVECTOR_PG_CONNINFO`. No password default appears anywhere. Without it, the data endpoints
   return 503 and health returns 200 with `error: "not_configured"`.
5. **Access.** Every endpoint, health included, requires a **NIP-98-signed power user** (Admin
   role or a `POWER_USER_PUBKEYS` key), the broker-inbox bar, regardless of `RBAC_PUBLIC_READS`
   **and of the dev shortcuts**. Any fresh keypair already reaches the default `Editor` tier, so
   `ReadOnly` would protect nothing. `VISIONCLAW_DEV_MODE` admits every caller as one sentinel
   identity, and `DEV_AUTH_LOOPBACK` trusts a header-chosen pubkey. Neither proves who the caller
   is, so the handler reuses the gate's identity only for a `Nostr` header and a non-sentinel
   identity, and otherwise verifies the signature itself. Dev mode is unchanged for the rest of
   the API; a dev operator adds their own pubkey to `POWER_USER_PUBKEYS`. `POST /query` carries a
   per-pubkey budget (`MEMORY_CLOUD_QUERY_PER_MINUTE`, default 30) on the existing `RateLimit`
   middleware. Admission runs before the limiter, so refused callers spend nothing and dev mode's
   shared identity cannot pool the budget.
   **Disclosure.** Clients get fixed messages (`memory store unavailable`, …), with driver detail
   logged only. `health.sidecar.error` is one of `not_configured`, `building` or `unreachable`. The
   embedder URL is not on the wire, and the vectors blob is `Cache-Control: no-store`.
6. **Wire types.** The contract is hand-written in
   `client/src/features/visualisation/memoryCloud/types.ts` and mirrored by
   `visionclaw_memory_cloud::wire`, which has a field-name test. `generate_types` emits only a
   fixed settings string and cannot derive handler structs.

## Consequences
- The cloud shows real memory, so the owner sees `project-state`, `patterns`, `dream-cycle` and the
  knowledge corpora, and every query names the store's own neighbours.
- Anonymous and Editor viewers no longer see a cloud. That is the price of private content. A
  public deployment needs a separate, explicitly public namespace list.
- The recall figure is a property of the sidecar's index, not of this code. It read about 0.70
  before ab-ruvector's serial reindex and 0.89–0.94 after it. This feature never writes to the
  index. The remaining zero-recall probes were investigated (`010609be5`):
  - They are graph unreachability. The index returns a full k rows whose best distance is ~0.75,
    while the exact best is 0.000 (the query is a stored row). It is not filter starvation.
  - `ruvector.ef_search` (0.3.0, default 40) is ignored by the HNSW scan. ef 10 and ef 1000
    return identical results at the same latency in fresh sessions, so no per-query `SET LOCAL`
    is used.
  - The unreachable rows are not duplicates, not post-reindex inserts, not in denser clusters,
    and are unit norm. About 17 % of `hooks:pre-task` and `session-states`, about 2 % of
    `project-state` and 0 % of `ruvnet-kb` are unreachable.
  - The fix belongs to the index owner (ruvector's graph construction or search). The probe
    keeps reporting it.
- The pool stays at 4 connections. Eight concurrent live queries complete in 396 ms wall (max
  395 ms each), and a power-user-only, rate-limited surface does not justify more.
- Snapshot cost: about 1.5 s per rebuild (counts 83 ms, stratified sample 0.9–1.2 s, PCA and
  encoding 0.4 s with the crate at `opt-level = 3`). The payload is 1.4 MiB of JSON plus a 9 MiB
  blob, both encoded once per snapshot.
- Follow-on: the client must switch from `/embedding-cloud.json` to the live endpoints, sending
  NIP-98 headers through `computeAuthHeaders` (raw `fetch` for the binary blob).

## Verification
At `9d1e0d625`: `cargo test -p visionclaw-memory-cloud` passed 43 unit tests and 18 doctests.
`cargo test --lib memory_cloud` passed 5 tests. `cargo test --test memory_cloud_live_test --
--ignored` passed against the live sidecar: 6000 rows over 465 namespaces, 0 skipped, with
`project-state` 183/2197, `patterns` 102/417 and `dream-cycle` 68/84 sampled. A query took 138 ms in
the sidecar and returned 10 hits. A `project-state`-restricted query returned 5/5 in 31 ms. The
probe measured recall@10 = 0.700 over 20 queries, HNSW 96 ms/query against exact 390 ms/query,
and both `EXPLAIN` checks held. An independent psql self-recall check found 89/100 rows. Clippy
and rustfmt are clean on the new files. The client side is not yet implemented, hence `partial`.

At `5a32cbac7` (security review M1, M2, L2, L3): `tests/memory_cloud_auth_test.rs` failed before the
change (an anonymous caller under dev mode reached the handler, 503 instead of 401). It now
passes: with `VISIONCLAW_DEV_MODE=1`, `DEV_AUTH_LOOPBACK=1` and `RBAC_PUBLIC_READS=1`, all four
endpoints answer 401 to anonymous and dev-token callers, 403 to an Editor signer, and admit a
signed power user. A power user's third query in a minute gets 429 against a budget of 2, while a
second power user is unaffected. The live test passed over HTTP through the real gate: the
snapshot, a `no-store` vectors blob, 409 on a stale id, and health with no URL and no excluded
namespace. Recall@10 was 0.940 (HNSW 21 ms/query against exact 370 ms/query).

At `010609be5`: with `ruvnet-kb` excluded, a RuVector-themed global query got 2 of 10 rows from
HNSW (red). The exact fallback now returns 10/10 in 284 ms, labelled `exact`. Global queries
otherwise report `hnsw`, and restricted queries report `exact`. The live test passed.

## Re-verification — 2026-10-07 at c16b25774 (NIP-98 single verification per request)

**Governed change:** `verify_access` (`src/utils/auth.rs:191`) no longer verifies a NIP-98 token a second time in one request. When the request carries `Authorization: Nostr …` and an outer layer (`RbacGate`, an enclosing `RequireAuth`) already left an `AuthenticatedUser` in the request extensions, it reuses that identity and checks only the required level via `effective_access_level`; extensions are server-side and cannot be populated from headers. Before this, every `RequireAuth` scope under `/api` answered NIP-98 callers 401 "Token replayed" (proved by `tests/rbac_gate_require_auth_stacking_test.rs`, now green). The memory-cloud handler's `require_private_reader` keeps calling `effective_access_level` directly; its doc no longer claims `verify_access` must be avoided, because it is now safe to call twice. Line citations into `src/utils/auth.rs` after line 265 shift by +25 (the NIP-98 branch of `verify_access` gains the reuse block; e.g. `nip98_request_url(req)` in that branch moves from `:266` to `:291`); earlier lines are unchanged. The decision holds.

## Re-verification — 2026-10-07 (ae8349b85)

`build_pool` now refuses a connection string with no `user` or `dbname`. An unquoted key=value value in `.env` was cut at its first space and reached the container as `host=…` only, which parsed and then surfaced as an opaque `unreachable`. It now reports `not_configured` with a quoting hint. Read-only sessions, no default password and the exclusions are unchanged; the decision holds.

## Amendment — 2026-10-07: dev bypass admits the memory cloud (operator decision)

**Amends Decision 5 (Access).** At the operator's request, `VISIONCLAW_DEV_MODE=1` now admits every caller to all four endpoints as a power user (`require_power_user`, `src/handlers/memory_cloud_handler.rs`), so a local dev box shows the cloud without a signer. The bypass exists only in debug and `dev-auth` builds, and a release build refuses to boot with the variable set (`utils::auth::dev_full_bypass_active`), so production keeps the signed-power-user rule unchanged. `DEV_AUTH_LOOPBACK` and `RBAC_PUBLIC_READS` still unlock nothing. Under dev mode every caller shares the dev identity's query budget.

**Accepted risk.** The dev compose service publishes its ports on every interface, so with dev mode on, anyone who can reach the dev host can read memory keys, snippets and vectors from non-excluded namespaces (security review M1). `personal-context` and the other excluded namespaces stay excluded. Bind the dev ports to loopback or the rail, or unset `VISIONCLAW_DEV_MODE`, on a shared network.

**Evidence.** `tests/memory_cloud_auth_test.rs` now runs in two phases. With dev mode on, an anonymous caller is admitted on all four endpoints (it failed before this change, getting 401). With dev mode off, anonymous and dev-token callers get 401, an Editor signer 403, and a signed power user is admitted, with the per-pubkey budget enforced. Alongside, `verify_access` now answers a request with no credentials at all with 401 rather than 403 (`src/utils/auth.rs`, legacy-header branch), which the same test pins.

## Re-verification — 2026-10-07 (006332e88)

`wire.rs` gains only `client_fixture_round_trips`, a test that round-trips the client wire fixture through every wire struct so that a field added or removed on either side fails. No wire shape changed. The client now shows `sidecar.method`, the health error category and a 429 rate-limit state, and leaves unsampled sidecar hits out of the agreement count; all of these match this record. The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/middleware/rate_limit.rs`: the inherent `RateLimit::default()` becomes `impl Default` (still 100 req/min). No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 4f705ccac (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `crates/visionclaw-memory-cloud/src/wire.rs`: test-only `type RoundTrip` alias (clippy `type_complexity`).
- `src/middleware/rate_limit.rs`: since the recorded commit: `entry().or_default()`, the inherent `default()` becomes `impl Default`, and the uncalled `extract_identifier` is deleted.
- `src/handlers/memory_cloud_handler.rs`: `cargo fmt` only (it arrived from main unformatted).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at a9d587976 (dev inputs, compose-hash label)

**Governed change (a9d587976, ADR-2008 amendment):** `docker-compose.unified.yml`: the dev `visionclaw` service's six single-file bind mounts (`Cargo.toml`, `Cargo.lock`, `build.rs`, `client/index.html`, `client/vite.config.ts`, `client/tsconfig.json`) are replaced by one read-only directory bind of the gitignored `.dev-inputs/` at `/app/.dev-inputs` (`create_host_path: false`), and both `visionclaw` and `visionclaw-production` gain the label `visionclaw.compose-hash: ${VISIONCLAW_COMPOSE_HASH:-}`. No environment key, profile, port, network or build argument changes. The `RUVECTOR_PG_CONNINFO` and `MEMORY_CLOUD_*` variables are unchanged. **Still holds.**

## Re-verification — 2026-10-07 at ed4c9db3c

`wire.rs` gains only a test pinning `MemoryCloudQueryResponse` to the headset's shared fixture (`xr-client/rust/tests/fixtures/memory_query_response.json`); the wire types themselves are unchanged. Decision holds.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

ADR-2136 keeps the snapshot's PCA basis (`pca.rs` `Projector`, `BuiltSnapshot::projector`) and adds the optional `query.position` to the query response (`wire.rs`, `memory_cloud_service.rs`). Sampling, the snapshot payload, the vectors blob and the PowerUser gate are unchanged, and the snapshot positions are bit-identical (same arithmetic). Decision holds. `cargo test -p visionclaw-memory-cloud`: 47 passed, 19 doc tests. Citations at 31bc3d3a1: `crates/visionclaw-memory-cloud/src/pca.rs:170` (`projector`), `:193` (`Projector`); `snapshot.rs:41` (`BuiltSnapshot::projector`), `:286` (row-lands-on-its-position test); `wire.rs:121` (`QueryEcho::position`); `src/services/memory_cloud_service.rs:637`, `:806` (`query_position`).

## Re-verification — 2026-10-08 at 8e5ab0dc2 (ADR-2136 amendment, hit.position)

The search queries now also select `embedding::text` (`src/services/memory_cloud_service.rs:79`), and each hit gains an optional `position` from `BuiltSnapshot::project_literal` (`crates/visionclaw-memory-cloud/src/snapshot.rs:201`, `wire.rs:110`). The snapshot payload, sampling, the vectors blob, the PowerUser gate and the excluded namespaces are unchanged. The added column is read only from rows the query already returns. Decision holds. `cargo test -p visionclaw-memory-cloud`: 47 passed, 19 doc tests; server lib 1,568.

## Amendment — 2026-10-08: sample 30 000 (operator decision)

Operator: "on both desktop and headset update the sample size from 6000 to
30000." `DEFAULT_SAMPLE_TOTAL` 30 000 and `MAX_SAMPLE_TOTAL` 50 000
(`crates/visionclaw-memory-cloud/src/config.rs:9`, `:14`); the compose
default (`docker-compose.unified.yml:136`, `:275`) and both env templates
follow. The live `.env` does not set the knob, so the default applies.

Measured before the change (live, 6 000): snapshot JSON 1.40 MB, vectors
9.2 MB. At 30 000 the vectors are 30 000 × 384 × 4 = 46.1 MB and the JSON
about 7 MB; the snapshot build time at 30 000 is measured on the live server
after deploy. The browser's HNSW build is an illustration only (Decision 2):
35.9 s at 30 000 in Node (6.7 s at 6 000, recall@10 0.985), still in its Web
Worker, with the panel naming the size it loads and builds
(`client/src/features/visualisation/memoryCloud/MemoryExplorerPanel.tsx:129`).
The sidecar search does not wait for it. The headset's frame budget still
draws at most 8 000 sprites: a 30 000 snapshot draws 8 000, stratified by
namespace, with route and hit rows pinned
(`xr-client/rust/src/memory_cloud.rs:1556`), and the HUD states "drawn of
sampled" (`xr-client/scripts/memory_cloud_layer.gd:298`). HP benchmark with a
30 000 snapshot: 34 draw calls, 94 566 triangles, p99 3.17 ms (2.78 at
20 000), LOD build p99 1.14 ms, all gates pass.

## Re-verification — 2026-10-08 at 6ba4b07ee

`get_vectors` now builds its response through `vectors_response` (`src/handlers/memory_cloud_handler.rs:201`), which sets `Content-Encoding: identity`. Actix's `Compress` middleware had been encoding the float32 blob as br/gzip, spending about 0.5 s of CPU per request for an 8% saving (46.08 → 42.4 MB at 30,000 rows). The decision holds: the blob is still `Cache-Control: no-store`, still served only after the same access check, still 409 on a stale snapshot id, and its wire format (little-endian f32, row-major, L2-normalised) is unchanged. On the client the blob is now fetched and decoded in a worker, which moves the transfer off the main thread; the NIP-98 signature is still computed on the main thread. Test: `tests/memory_cloud_vectors_encoding_test.rs`.

## Amendment — 2026-10-19: expired rows are hidden from every read

Checked at b4a175412 against `git diff 6ba4b07ee..HEAD` over the governed paths. **The code legitimately moved past Decisions 1-3, which describe the queries without an expiry predicate; Decisions 4-6 hold.**

**What changed, and why.** `src/services/memory_cloud_service.rs` now applies the memory MCP's `notExpiredPredicate` (`agentbox/mcp/servers/lib/memory-metadata.js`, text for text) through the `not_expired!` macro (`:66`) to all five read queries: `COUNTS_SQL`, `SAMPLE_SQL`, `SEARCH_SQL`, `SEARCH_NAMESPACE_SQL` and `PROBE_SQL`. A row whose `metadata->>'expires_at'` is in the past is therefore not counted, not sampled, never returned by a query, and not used by the recall probe, so the cloud agrees with what the memory MCP read path shows (estate register ER-11). A missing, malformed or timestamp-shaped-but-invalid value keeps the row, because the CASE orders the guards (`!~ '^[0-9]{4}-...T'`, `pg_input_is_valid(..., 'timestamptz')`, PostgreSQL 16+) before the cast, so one bad value cannot fail the whole statement. The test `every_read_query_hides_expired_rows_like_the_memory_mcp` (`:1069`) pins the guard on every statement. The stratification rule (floor of `min(count, 40)`, then ∝ √count, noise ×0.25), the exclusions and the privacy rules are unchanged; only the `count` they read now excludes expired rows. This also depends on the sidecar running PostgreSQL 16+ for `pg_input_is_valid`.

**Unchanged and re-opened at HEAD.**
- D1: `DEFAULT_SAMPLE_TOTAL` 30,000, clamp 500..50,000, refresh 900 s with a 60 s floor (`crates/visionclaw-memory-cloud/src/config.rs:9-18`); first request waits up to 45 s (`memory_cloud_service.rs:46`); `MEMORY_CLOUD_SAMPLE` default 30000 in compose (`docker-compose.unified.yml:136`, `:275`).
- D2-D3: global HNSW, namespace-restricted exact scan, probe with `enable_indexscan`/`enable_bitmapscan` off and `EXPLAIN` checks (`memory_cloud_service.rs:158`, `:906`), `PROBE_QUERIES` 20, `PROBE_K` 10, `TIE_EPS` 1e-6 (`:52-53`, `:154`).
- D4: sessions are `default_transaction_read_only=on` (`:56`); the conninfo comes only from `RUVECTOR_PG_CONNINFO`; the pool is 4 connections (`:897`).
- D5: `require_power_user` guards all four handlers, health included (`memory_cloud_handler.rs:65`, `:234-236`); the dev-mode admission amendment above holds (`dev_full_bypass_active`, `utils/auth.rs:116`, release stub `:129`); the query budget is per pubkey via `query_rate_limit` (`memory_cloud_handler.rs:249`), default 30 (`config.rs:26`). The vectors response sets `Cache-Control: no-store` and `Content-Encoding: identity` (`:200-205`).
- `src/middleware/rate_limit.rs` changed only to stop a panic when a user-keyed limiter sees an unauthenticated request (the pubkey is now copied out of the extensions before the IP fallback); the limiter still keys on the admitted pubkey for this surface.

Governing document `docs/PROTOCOL-registry.md` is amended in the same change (0.1.12): its `/api/memory-cloud/health` row wrongly named the central read policy rather than the handler's `PowerUser` gate, and the rows now state the dev-mode admission and the expiry rule. Not re-run: no build was permitted.

Re-verified 2026-10-30 at c75004696: `crates/visionclaw-memory-cloud/src/wire.rs`, `memory_cloud_service.rs` and `docker-compose.unified.yml` gain the opt-in System One typed-decision client `crates/visionclaw-jev` (a457c0d52, 2c2236725; enabled by the Compose master flag under ADR-2148 and its 2026-10-30 amendment): with the flag on, `apply_jev` reorders the leading hits by judged relevance and `sidecar.jev` carries an advisory note; hits keep their own `sample_index` and `position`, and with the flag off or on any fallback the response is the pre-change one. Decision 4 (privacy) holds: the exclusion list is applied before ranking and `apply_jev` re-filters excluded namespaces defensively (test `jev_never_sends_excluded_namespaces`). Drift note: the Compose default now enables the rerank with `VISIONCLAW_JEV_ALLOW_CLOUD=1`, so snippets from non-excluded namespaces can reach the System One backend; this record never contemplated that egress and is covered only by ADR-2148's operator decision. Anchors at HEAD: `MEMORY_CLOUD_SAMPLE` `docker-compose.unified.yml:157` and `:296`; `TIE_EPS` `memory_cloud_service.rs:156`, `PROBE_QUERIES` `:54`, `SESSION_OPTIONS` read-only `:58`, `not_expired!` `:68`, pool `max_size(4)` `:955`. The decision holds.

## Close-out 2026-10-30

`partial / staged → complete / live`. Verified at `772039bd172027af034d64befacca1ebcf0bbc04`.

**Implementation.** The client side, the only gap named in the Verification section, has landed.
- `client/src/features/visualisation/memoryCloud/api.ts` calls `GET /api/memory-cloud` (`:218`),
  `POST /api/memory-cloud/query` (`:307`) and `GET /api/memory-cloud/health` (`:340`).
- `MemoryExplorerPanel` is mounted by the graph canvas (`client/src/features/graph/components/GraphCanvas.tsx:34`,
  `:526`).

**Activation.** Runtime provenance: `visionclaw_container` runs `/app/target/dev-runtime/visionclaw-server` (build stamp `features=gpu,ontology,dev-auth`, i.e. the dev profile with the dev-auth bypass compiled in); its wrapper log (`/app/logs/rust.log`) reads `[RUST-WRAPPER][2026-10-30 19:01:06] Building from published inputs: source_sha=772039bd172027af034d64befacca1ebcf0bbc04 source_dirty=0`, so the responses below come from this commit.
- `GET /api/memory-cloud/health` returned snapshot `33aff23bb078`, `sidecar.reachable: true`,
  `extensionVersion 0.3.0`, and `embedder bge-small-en-v1.5 reachable`.
- The same response carried per-namespace stratified counts, e.g. `ruvnet-kb` 171,722 total, 11,448 sampled;
  `ontology-corpus` 8,146 total, 2,525 sampled.
- That call was anonymous, and it was admitted only because of the dev-mode admission (Amendment 2026-10-07).
  It is not evidence for decision 5's power-user gate, which stays covered by `tests/memory_cloud_auth_test.rs`.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** `GraphCanvas.tsx` now reads the layout-mode indicator from `physics.layoutMode` and labels the two new modes (ADR-2140 item 1). The `MemoryExplorerPanel` mount this record cites is untouched. **Decision unaffected.** Re-run: `git diff --stat 75b72416b 93302275e -- client/src/features/graph/components/GraphCanvas.tsx`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` replaces the `<BotsVisualization />` mount in `GraphCanvas.tsx` with `<AgentOverlay />` (ADR-2142 amendment: one agent marker path). The canvas structure this record decides is otherwise untouched. The decision holds unchanged.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `15acb9219` are additive: `client/src/features/graph/components/GraphCanvas.tsx`: `<SplatScene/>` and `<SplatInfoPanel/>` mounted, both empty until a splat asset is opened. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 15acb9219..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-10-31 (`493148a3c`)

The only governed-path change since `5c94c3cbd` is `493148a3c`: the `PROD_WS` nginx marker in `src/utils/auth.rs`'s `#[cfg(test)] mod nip98_proxy_tests` now includes `ws/presence`, matching `nginx.production.conf` after `6d412afa7`. It is a test-only change; production code and this record's decision are unchanged. `cargo test --lib` at `493148a3c` passed 1826, 0 failed. Re-run: `git diff 5c94c3cbd..493148a3c -- src/utils/auth.rs`.

## Amendment — 2026-11-07 (re-verified at `7bd25427e`)

Governed-path changes since `493148a3c`:
- **The Memory explorer moved into the control centre's right-hand drawer** (`688622b6e`, `89feeca5c`, `41a1a3ea8`, ADR-2189 §3). The 2026-10-30 close-out says `MemoryExplorerPanel` is mounted by the graph canvas (`GraphCanvas.tsx:34`, `:526`); that is no longer true. It is mounted as `<MemoryExplorerPanel embedded />` in the drawer's **Memory** tab (`client/src/features/control-center/drawer/RightDrawer.tsx:301`). The tab exists, and opens, while `visualisation.embeddingCloud.enabled` is on (`:91`, `:129-136`), which is the same gating as before. The panel's six `embeddingCloud.*` controls now write through `useSettingFieldGroup`, the settings panel's write path, not a bespoke `store.set`. `GraphCanvas.tsx` still mounts the cloud itself, `<EmbeddingCloudLayer>` (`:365`). Its comment at `:34` ("Memory explorer — HTML overlay … mounted with it") is now stale; the import it described has gone.
- `GraphCanvas.tsx` (`5d1b2d04d`): one desktop renderer, `WebGPURenderer` with its WebGL2 fallback.
- `crates/visionclaw-memory-cloud/src/wire.rs` and `src/services/memory_cloud_service.rs`: `bd170e81a` only. I re-ran `rustfmt --edition 2021` on each Rust file as of `bd170e81a^` and got byte-for-byte what `bd170e81a` committed, so no Rust token changed.

The snapshot, stratification, sidecar contract and routes are unchanged. **Decision holds; the client mount point is superseded by ADR-2189.** Re-run: `git diff 493148a3c..7bd25427e -- <verified_paths>`. Checked by reading that diff and the drawer; vitest was not re-run for this stamp.

## Re-verification — 2026-11-07 (`adf382ea4`)

**Governed change:** `client/src/features/graph/components/GraphCanvas.tsx` (`adf382ea4`): a comment-only change. The stale `:34` note this record's 2026-11-07 amendment flagged ("Memory explorer — HTML overlay … mounted with it") now says the explorer is not mounted by the canvas but is a tab of the control centre's right-hand drawer (`RightDrawer.tsx`, ADR-2189 §3). No import, mount or prop changed. `<EmbeddingCloudLayer>` is still mounted at `:366`. **Decision unaffected.** Re-run: `git diff 7bd25427e..adf382ea4 -- client/src/features/graph/components/GraphCanvas.tsx`. Checked by reading that diff; client `npx tsc --noEmit -p .` clean at `adf382ea4`, vitest not re-run.

Re-verified 2026-11-16 at 9450923f9: the only change to this record's governed paths since its previous stamp is the cloud-judge default (`*_JEV_ALLOW_CLOUD` 1 to 0, ADR-2148 owner ruling) in `docker-compose.unified.yml` and `env.example`. This record makes no claim about that setting, so its decision and evidence are unaffected.


## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. The memory-cloud sample default is unchanged (`:168`, `:307`). Decision intact.

**Amendment (2026-11-17).** The "Accepted risk" paragraph of the 2026-10-07 amendment says the dev compose service publishes its ports on every interface. That is no longer true on `main` at `c143ef890`: the dev service publishes 3001 and 4000 on `${VISIONCLAW_BIND:-127.0.0.1}` (`docker-compose.unified.yml:247-248`), and `VISIONCLAW_DEV_MODE` defaults to `0` (`:126`), so with no operator setting neither the bypass nor LAN reachability exists (ADR-2039, owner ruling 2026-11-16). The risk applies only where the operator sets both `VISIONCLAW_DEV_MODE=1` and a non-loopback `VISIONCLAW_BIND`. Decision 5 and the dev-mode admission amendment are otherwise unchanged. The running dev container still predates this change (activation unaffected by this note).

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff c143ef890..b188b0397 -- src/utils/auth.rs`). Dev-mode admission (`dev_full_bypass_active`, `auth.rs:116`) and the `require_power_user` guards are untouched. Two changes to `auth.rs` bear on callers: `dev_bypass_permitted` now also refuses a request whose `X-Real-IP` / `X-Forwarded-For` names a non-loopback client (so a caller reaching the memory-cloud endpoints through a same-host proxy that forwards the client address no longer passes on the dev token; ADR-2012), and a bound session key is refused `403 session_key_scope` only on the key-binding, API-key and RBAC-admin routes (ADR-2205), none of which is a memory-cloud route. Decision holds.

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff b188b0397..a33927b16 -- docker-compose.unified.yml` (commits `fbb46da25`, `e067fac18`). The compose changes are the removal of the dev service's `agentbox/schema` bind mount (ten lines; later anchors move up by ten), the `loom` port bind `${LOOM_BIND:-127.0.0.1}` and the `codescape` estate-scene repoint from `agentbox` to `stratum-extensions`. None touches the memory-cloud settings. Anchors at `a33927b16`: dev service `RUVECTOR_PG_CONNINFO` (empty default) `docker-compose.unified.yml:174`, `MEMORY_CLOUD_SAMPLE:-30000` `:175`, `MEMORY_CLOUD_REFRESH_SECS:-900` `:176`, `MEMORY_CLOUD_EXCLUDE_NAMESPACES:-personal-context` `:177`, `MEMORY_CLOUD_QUERY_PER_MINUTE:-30` `:180`; production service the same block at `:307-313`. The 2026-11-17 amendment's `docker-compose.unified.yml:247-248` and `:126` are now `:237-238` and `:126`: the dev ports still publish on `${VISIONCLAW_BIND:-127.0.0.1}` and `VISIONCLAW_DEV_MODE` still defaults to `0`. The Rust and client governed paths are unchanged in the range. The decision holds. The statement that the sidecar's owner is agentbox is prose about another repository and was not re-checked; nothing in this diff alters it. Read from the diff and source only; no test or live query was run. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/utils/auth.rs` (`b4b9f7dbe`): `resolve_access_level` now delegates to a new `access_level_from(store, pubkey, is_power_user)` with the same rule (stored role, else Admin for a configured power user, else the store's default), so the `/wss` credential check in `socket_flow_handler::ws_auth` resolves roles exactly as REST does. No gate, bypass or level mapping changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/utils/auth.rs`: `nip98_request_url` now builds the signed address from the server's configured origins (`src/utils/public_origin.rs`) instead of the request's `Host`; its proxy tests sign the address a client dials. `src/middleware/rate_limit.rs`: the client key comes from the TCP peer unless a trusted proxy names another; the memory-cloud budget is per user and does not use it. The decision holds.

## Re-verification — 2026-12-23 (`280c7c959`)

Branch `revamp/client-connection`. The one governed change since `bf02b0977` is in `GraphCanvas.tsx`: it mounts `KeepView`, which carries the camera across a rebuild of the canvas after a lost graphics device. `EmbeddingCloudLayer` is mounted as before, with the same setting. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `GraphCanvas.tsx`: the image role now wraps only the canvas, the wisp and fog opacity settings are passed on, and `KeepView` is mounted as noted above. `EmbeddingCloudLayer` is mounted as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

Compose now gives a signed-in key with no stored role the Viewer role by default (ADR-2245). Nothing this record governs changed. Checked by reading the diff.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`c954fd445`, client fixes)

`GraphCanvas.tsx` now passes the page-local effects reduction to the ambient particles. The memory cloud layer is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`5a1f64439`, the renderer is let go)

`GraphCanvas.tsx`: when the canvas leaves the page its renderer is disposed of, and the handles on `window` are removed. The memory cloud's layer and its data are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`GraphCanvas.tsx` takes the fallback of the two light strengths from the settings defaults. The memory cloud's source is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 19 clauses hold, 0 differ, 1 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

7 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- 4c. It connects as the SELECT-only ruvector_reader role provisioned by the sidecar's owner.

**Holds**

- 1a. GET /api/memory-cloud serves a sample rebuilt in the background every MEMORY_CLOUD_REFRESH_SECS (default 900, minimum 60); the first request waits up to 45 s. (`src/services/memory_cloud_service.rs`, `crates/visionclaw-memory-cloud/src/config.rs:16-18`)
- 1b. Sample default 30000, clamped 500..50000 (amended 2026-10-08). (`config.rs:9-14`, `docker-compose.unified.yml:175`)
- 1c. Stratified: floor min(count, 40), rest in proportion to the square root of count, noise namespaces x0.25. (`crates/visionclaw-memory-cloud/src/sampling.rs`)
- 1d. Rows are L2-normalised, projected by deterministic PCA, with the 99th-percentile absolute coordinate scaled to 100. (`crates/visionclaw-memory-cloud/src/pca.rs:29`, `snapshot.rs`)
- 1e. GET /vectors?snapshot=<id> serves the same rows as little-endian f32; a stale id gets 409. (`memory_cloud_handler.rs`, `vector.rs:122`)
- 1f. Expired rows are hidden from every read (amendment 2026-10-19). (`memory_cloud_service.rs`)
- 2a. Global queries use the HNSW index; namespace queries use an exact scan; a global query with fewer than k rows reruns exactly; every response states sidecar.method. (`memory_cloud_service.rs`)
- 2b. score is cosine similarity; sampleIndex places a hit in the cloud or is null. (by search)
- 2c. The UI shows the sidecar's list beside any browser trajectory and never presents the sample search as the store's answer. (`client/src/features/visualisation/memoryCloud/MemoryExplorerPanel.tsx:45-49`)
- 3. After each build 20 sampled rows go through HNSW and an exact sequential scan (k = 10), both plans checked with EXPLAIN; tie-aware recall@10 (1e-6) and mean latencies cached. (`memory_cloud_service.rs`, `recall.rs`)
- 3b. Health is served only from state cached by the refresh cycle. (`memory_cloud_service.rs`)
- 4a. Excluded namespaces (default personal-context; empty keeps the default) are never sampled, searched, probed or listed. (`config.rs:20`, `validate.rs`)
- 4b. Sessions run with default_transaction_read_only=on. (`memory_cloud_service.rs`)
- 4d. The connection string comes only from RUVECTOR_PG_CONNINFO, with no password default; without it data endpoints answer 503 and health 200 with not_configured. (`docker-compose.unified.yml:174`, `tests/memory_cloud_auth_test.rs:212-215`)
- 5a. Every endpoint, health included, needs a NIP-98-signed power user, whatever RBAC_PUBLIC_READS or DEV_AUTH_LOOPBACK say. **But:** not in a development build with the full bypass on, which admits everybody (amendment of 2026-10-07). (`memory_cloud_handler.rs`)
- 5c. POST /query has a per-pubkey budget (default 30 a minute) on RateLimit, with admission before the limiter. (`memory_cloud_handler.rs`, `config.rs:26`)
- 5d. Fixed messages to clients; health error is one of not_configured, building, unreachable; embedder URL not on the wire; vectors no-store. (`wire.rs`)
- 6. The contract is hand-written in types.ts and mirrored by visionclaw_memory_cloud::wire with a field-name test. (`client/src/features/visualisation/memoryCloud/types.ts`, `wire.rs:332`)
- Amendment 2026-11-07: the explorer is mounted in the right-hand drawer; the canvas mounts only the cloud. (`client/src/features/control-center/drawer/RightDrawer.tsx:34`, `GraphCanvas.tsx:383`)
