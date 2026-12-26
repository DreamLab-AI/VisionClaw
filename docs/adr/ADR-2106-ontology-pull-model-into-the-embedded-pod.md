---
id: ADR-2106
title: The published ontology is pulled into the embedded pod, not pushed from CI
date: 2026-09-06
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 530709ae76e8990342f58e0067a5c5d7692399cc
verified_paths: [src/services/ontology_generation.rs, .github/workflows/ontology-publish.yml, src/services/ontology_pull.rs, src/main.rs, scripts/ontology/pack-pod-resources.py, client/src/features/ontology/services/jss/contextLoader.ts, client/src/features/ontology/services/jss/schemaParser.ts, env.example, scripts/ontology/build-local-release.sh, docker-compose.unified.yml]
owner: jjohare
review_trigger: A pod that becomes reachable from CI (self-hosted runner or public endpoint); a change to the /public/ontology/ resource set; the release channel moving off GitHub (e.g. to the Loom or narrativegoldmine.com).
repo: visionclaw
domain: BASELINE-architecture
lineage: completes ADR-2098 (SOLID_POD_URL names the in-process endpoint); relates to ADR-032 M3 (embedded solid-pod-rs), ADR-2040 (vault format), ADR-2005 / ADR-2006 in VisionFlow (substrate-sourced, canon owns the cross-repo view); diagram docs/diagrams/estate/09-build-deploy-and-ci-estate.md ES-09.13
---

# ADR-2106 — The published ontology is pulled into the embedded pod, not pushed from CI

> **Current state, 2026-12-21.** **Do not follow "run in agentbox" (amendment of 2026-11-16) to build the local ontology release.** Agentbox was retired on 19 December 2026. The pull itself is unchanged. the operator's deployment repository, `visionclaw/dev-overlay.yml` replaces the mount and says to run `scripts/ontology/build-local-release.sh` from a Stratum session with `ONTOLOGY_RELEASE_DIR` set. That script still calls the `vault` binary, which the workspace this was checked from does not have (it has `ontomark`); a patch that moves the script to `ontomark` waits for the owner. Nothing runs the build on a schedule. This is a recommendation, applied under the owner's general instruction; the owner may reverse it.

## Context

`ontology-publish.yml` builds the pod resources for `/public/ontology/`
(`visionflow.ttl`, `context.jsonld`, `ontology.jsonld`, `index.jsonld`) and
its `deploy-jss` job PUTs them to `SOLID_POD_URL`. Since ADR-032 M3 the pod is
served in-process by this server under `/solid` (ADR-2098), on a LAN host. A
GitHub-hosted runner cannot reach it; no self-hosted runner is registered for
the organisation or the repository; `vars.SOLID_POD_URL` is unset. The job
had never succeeded.

On 2026-09-06 the workflow was made to run end to end for the first time
(`ONTOLOGY_SOURCE_TOKEN`, archived-source default, pip-cache failure) and the
converter it carried was found to be wrong for the ADR-2040 vault: an inline
`md_to_ttl.py` read Logseq `key:: value` lines and never the `json-ld` fence,
shipping 0 `owl:Class` from 380 pages under an `example.org` vocabulary with
valid syntax and matching digests (run 34045488066). It was replaced by the
vault's own `python -m pipeline.build` and `scripts/ontology/pack-pod-resources.py`
(8,434 classes, 265,455 triples, substance floor 4000 / 100k; run 34046473943).

That left one question: how the resources reach a pod no runner can see.

Three options were weighed. A LAN self-hosted runner puts a GitHub-controlled
agent on the trusted server segment for a public repository. A public pod URL
exposes a write surface that only CI needs. A pull from the server keeps the
LAN inbound-closed and matches how this server already ingests the vault
(`GitHubSyncService` pulls markdown from GitHub at runtime into Oxigraph).

## Decision

**Delivery is inverted.** The workflow attaches the resources plus a
`SHA256SUMS` to a rolling GitHub release `ontology-latest` on this public
repository (`publish-release` job; tag moved to the publishing commit, assets
replaced). The server, on `solid-pod-embed`, spawns
`services::ontology_pull::spawn_boot_pull` right after the pod state is
initialised (`src/main.rs`): it fetches `index.jsonld`, compares
`visionflow:buildSha` and, when present, `visionflow:sourceSha` with the manifest already in the pod (and requires an atomic generation), and only if either differs fetches `SHA256SUMS` and every content file, verifies each digest, then
writes through the `Storage` trait: containers, a public-read WAC ACL at
`/public/ontology/.acl` (an observed existing ACL is preserved; an existence-probe error is currently treated as absence), the four content files, and the manifest last. It repeats every
`ONTOLOGY_PULL_INTERVAL_SECS` (default one hour, one small GET when nothing
changed). Fetch and digest failures occur before resource writes. Storage failures are logged, but publication is sequential and can leave a partially updated generation; manifest-last ordering is a retry signal, not an atomic commit. The ACL absence check currently treats a storage error as absence.

`deploy-jss` remains as the push path for a deployment whose pod a runner can
reach, gated on `vars.SOLID_POD_URL`. `deploy-target-missing` states in the
run view that the pull model is in effect.

The client's JSS-era contract of one negotiated URL is corrected at the same
time: `schemaParser.ts` fetches `/public/ontology/ontology.jsonld` and
`/public/ontology/visionflow.ttl` (`getOntologyJsonLdUrl`,
`getOntologyTurtleUrl`), because on the embedded pod a GET of the bare
container path is a container listing, not the ontology.

Configuration: `ONTOLOGY_PULL_URL` (default the release download base),
`ONTOLOGY_PULL_ENABLED`, `ONTOLOGY_PULL_TIMEOUT_SECS`,
`ONTOLOGY_PULL_INTERVAL_SECS` (0 = boot only). Documented in `env.example`.

## Consequences

- After a successful complete pull, the pod holds the selected release generation, identified
  by the vault source SHA and the workflow build SHA in `index.jsonld`. Nothing
  on the LAN accepts inbound traffic for it and no token is involved anywhere
  in the read path.
- A container that runs for weeks converges on the current release within the
  interval; a container that boots offline serves what it last held and says so
  in the log.
- Integrity is transfer integrity: `SHA256SUMS` comes from the same origin as
  the files, so it defends against truncation and corruption, not against a
  compromised origin. A signed manifest (the server already carries Nostr keys;
  CI could sign with the organisation key and the puller verify Schnorr) is the
  full-strength version and is deliberately not in this record.
- The release tag is mutable by design. Anyone who wants an immutable
  generation pins `ONTOLOGY_PULL_URL` at a fixed release or at the Loom.
- `notify-websocket` cannot fire for a pulled update; the pod's own LDP
  notifications do not fire either, because the puller writes through
  `Storage`, not the HTTP handler. Clients re-read on their cache TTL.
- The `./` semantics in the pre-existing per-pod root ACL (`build_pod_root_acl`)
  normalise to `/`; this record's ACL uses absolute paths so its grant is
  exactly the `/public/ontology/` subtree.

## Verification

`cargo test --no-default-features --features solid-pod-embed --lib services::ontology_pull`
exercises the sequence against `MemoryBackend` and a map-backed `Fetch`: first
pull writes all resources with the ACL and the manifest last; an unchanged
`buildSha` and `sourceSha` fetch only the manifest (the same build with a different source is not current); a new build replaces content and keeps an
operator's ACL; a digest mismatch, a missing `SHA256SUMS` entry and an
unreachable release write nothing; `ONTOLOGY_PULL_ENABLED=off` short-circuits.
`ontology-publish.yml` run on the publishing commit: `publish-release` diffs
the public `SHA256SUMS` against the one it uploaded. Live: the server log line
`ontology pull: /public/ontology/ updated to build <sha>` and
`GET /solid/public/ontology/index.jsonld` returning that `visionflow:buildSha`.

## Estate audit — 2026-09-07

The pull direction and boot/interval wiring are source-supported. The earlier blanket failure guarantee was not: `src/services/ontology_pull.rs:345-373` mutates containers, ACL and content sequentially, and `exists(&acl_path).await.unwrap_or(false)` treats a failed ACL probe as absence. A later write error does not roll back earlier writes. The existing operator ACL is preserved only when its existence is successfully observed. The implementation axis is therefore partial for the full contract; the recorded live activation of pull delivery is retained as historical evidence, not re-observed here.

Closeout: publish to an immutable generation and switch an authoritative pointer atomically, or implement a proven equivalent transaction/rollback boundary; abort on an indeterminate ACL check. Inject failure at every write and ACL probe, verify prior-generation readability and operator ACL preservation, restart, and demonstrate convergence without mixed resources. Bind the result to the tested storage backend and reader path. CP-02/04/08; owner remains the maintainer named above. See the [source audit](../../../VisionFlow/docs/estate-review/2026-09-07-visionclaw-audit.md), VC-A01/A02.

## Source closeout verification — 2026-09-07

Actual publication now uses PublishedStorage in ontology_generation.rs: stage five immutable resources and metadata, fsync, then atomically replace an active pointer. Canonical index advertises a generation; schemaParser pins JSON-LD/Turtle reads to it, including concurrent activation. Pinned resources inherit canonical resource ACLs. Eight injected pre-activation failure boundaries preserve the old generation after restart; a post-rename root-fsync failure can leave the new complete generation visible with durability unknown. Unpinned clients may straddle activation. Old generations are retained; no live rollout or reader-safe garbage collection is certified.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.


Workflow provenance re-verification at `5350edbb6d3bf3d8d696608f5a2fa959d06e8ad0`: external actions in ontology-publish.yml are pinned to immutable SHAs. Release resource generation and pull direction are unchanged; YAML parsing passes. This verifies the workflow edit without claiming a new hosted publish run.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed change since `5350edbb6`:** `src/main.rs` only, +11/-5 — the
panic-hook payload downcast. Diagnostics only.

**Decision unaffected.** The boot pull is still spawned from `main.rs` under
`#[cfg(feature = "solid-pod-embed")]` immediately after the pod state is
initialised: `services::ontology_pull::spawn_boot_pull(Arc::clone(&solid_state.storage))`
at `src/main.rs:883`, with `init_solid_state().await` at `:876`.
`src/services/ontology_pull.rs` and the client-side URL contract are outside
this record's `verified_paths` and unchanged in this range. `verified_commit`
moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `src/main.rs` changed only at the sync-service construction (ADR-2114 `CorpusSource`).

**Decision unaffected.** The ontology pull into the embedded pod is downstream of ingest and its wiring is not on the changed lines. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at 853c4a069 (Sovereign Corpus landing)

**Governed changes since `a32abac57`:** `.github/workflows/ontology-publish.yml` builds the corpus with `vault build` (the Python `pipeline.build` it ran was deleted), and `scripts/ontology/pack-pod-resources.py` reads `context/v1.jsonld` and counts corpus classes (`owl:Class` with a `vc:slug`, 8,432) rather than every `owl:Class` subject. **Decision unaffected.** Delivery is still pull-model: the resources and `SHA256SUMS` are attached to the rolling `ontology-latest` release and the embedded pod pulls and verifies them. `verified_commit` moved to the landing commit. Gates at that commit: vault 294 + vault-core 111 + golden parity 15/15; server lib 1,444; corpus_local_sync 4, vault_gate_test 18, jsonld_validator_test 3; client tsc clean; fmt and clippy -D warnings clean on the crates.

## Re-verification — 2026-10-02 at 805219679 (exact-SHA corpus dispatch)

**Governed changes since `853c4a069`:** in `.github/workflows/ontology-publish.yml`, `ONTOLOGY_SOURCE_REPO` also reads `client_payload.source_repo`. Both source checkouts are now pinned: `validate-source` uses `client_payload.source_sha || 'main'` and the build job uses `needs.validate-source.outputs.source_sha`. A `corpus-sync` `repository_dispatch` therefore builds exactly the revision the site pipeline validated. The other governed paths are unchanged. **Decision unaffected.** Delivery is still pull-model. `publish-release` attaches the resources and `SHA256SUMS` to `ontology-latest`, the embedded pod pulls and verifies them, and `deploy-jss` is still gated on `vars.SOLID_POD_URL`. Pinning the source revision tightens the provenance of what the pod pulls without changing who moves it. `verified_commit` moved to the landing commit. Source reading only.

## Re-verification — 2026-10-03 at fdcbc9120fda25fd93fdaee744d68d2c00713d6b

`1d3e14a30` adds `inherited: false` to the `AclDocument` literal in `public_read_acl` (`src/services/ontology_pull.rs`), the field solid-pod-rs 0.5.0-alpha.12 added. The document is the container's own sidecar, so `false` is its meaning, and it is never serialised. The ACL the pull writes is byte-identical. Tests: `cargo test -p visionclaw-server --lib -- ontology_pull ontology_generation` (16 pass). The decision holds unchanged.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`780eb3edb` inserts the eight-line `mint-nostr-key` dispatch at `src/main.rs:195-202`, ahead of `.env` loading. The boot pull and `init_solid_state` are untouched, and they move down by eight lines. The other governed paths are unchanged. The decision holds.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/main.rs` builds one shared `MemoryCloudService` before `HttpServer::new` (+7 lines after line 884), adds it as app data (+1 near line 1067) and registers `configure_memory_cloud_routes` under the `/api` scope (+4 after line 1191); later line citations shift by up to +12. No boot assertion, env-hygiene check, profile evaluation, feature gate or bind call changes. `env.example` documents the new variables after the RuVector Swarm block. **Decision unaffected.** The ontology pull at boot is untouched. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `env.example` changes the commented memory-cloud conninfo example to `user=ruvector_reader` (+2 comment lines at 127) and documents `MEMORY_CLOUD_QUERY_PER_MINUTE` and the power-user rule (+5 lines after 137); no other variable changes. `src/main.rs` gains a shared `memory_cloud_query_limit` (+4 lines after line 890) and passes it to `configure_memory_cloud_routes(..)` (+2 lines near line 1206); later citations shift by up to +6. Current anchors: `assert_effective_profile_or_exit` call `:942` (block `:937-947`), `HttpServer::new` `:962`, `.bind()` `:1250`. The ontology pull model is untouched. The decision holds.

## Re-verification — 2026-10-07 (ae8349b85)

`env.example` changed only in the memory-cloud comment block: the `RUVECTOR_PG_CONNINFO` example is now shown quoted. No ontology pull-model variable or default changed; the decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/main.rs`: `io::Error::new(Other, ..)` becomes `io::Error::other(..)`; a `let app = ..; app` binding inlined. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/main.rs`: removes the unread `PreReadSocketSettings` construction and its `app_data` registration, and drops dead constructor arguments to `OntologyQueryService` / `OntologyMutationService` (plus earlier lint-only edits since the recorded commit).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`src/main.rs` gains one line, the `on_connect` hook (`:1234`). `spawn_boot_pull` is still spawned off the embedded pod's storage (`:892`). The other governed paths did not change. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/main.rs` changes in two hunks only: the RAGFlow start-up match (`:425-446`; an unset `RAGFLOW_API_KEY` is `RAGFlowError::NotConfigured`, logged as one WARN at `:431`, and the service stays `None`) and Step 1 of the data orchestration (`:605-627`; `FileService::initialize_local_storage` takes the corpus source and skips the GitHub markdown mirror for a local corpus, `:606`). The boot pull is unchanged (`spawn_boot_pull`, `:904`). Decision holds.

## Re-verification — 2026-10-08 at 67086c29e

`env.example` changed only in the memory-cloud sample default
(`MEMORY_CLOUD_SAMPLE` 6000 → 30000, ADR-2133 amendment; `env.example:133`). Nothing
this decision governs moved, so it holds as written.

## Amendment — 2026-10-19

Re-verified at b4a175412. The delivery direction (publish to the rolling `ontology-latest` release, pull into the embedded pod) holds, but the Decision's write-path prose describes code that no longer exists. Governing doc `docs/BASELINE-architecture.md` is amended in the same change (new bullet under Remediation).

- **Drifted: sequential writes and the ACL probe.** The Decision says the pull writes "through the `Storage` trait" in sequence and that an existence-probe error "is currently treated as absence". At HEAD `ontology_pull.rs` is generic over `OntologyPublication` (`:30`, `:302`): container and ACL probes use `storage.exists(..).await?` so an indeterminate probe aborts the pull (`:354-363`, no `unwrap_or(false)` remains), and the five resources plus manifest go through one `storage.publish_ontology(files)` call (`:380`). `PublishedStorage` (`src/services/ontology_generation.rs:33`; trait `:26`) stages an immutable generation, fsyncs, and atomically replaces an active pointer (`:127-206`); the pod handler uses it as its filesystem backend (`src/handlers/solid_proxy_handler.rs:48`). The up-to-date short-circuit also requires `has_atomic_generation()` (`ontology_pull.rs:313`), so a pod that predates generations is re-pulled once. The client pins JSON-LD and Turtle reads to one generation (`client/src/features/ontology/services/jss/schemaParser.ts:47-79`, `pinnedUrl` `:73`), replacing the `getOntologyJsonLdUrl`/`getOntologyTurtleUrl` pair cited above. This matches the 2026-09-07 closeout; the caveats there (post-rename root-fsync durability, no garbage collection of old generations) still stand, so `implementation_status` stays `partial`.
- **Holds, anchors refreshed.** `spawn_boot_pull` is `ontology_pull.rs:389`, called at `src/main.rs:915` straight after `init_solid_state()` `:908`; `ONTOLOGY_PULL_URL/ENABLED/TIMEOUT_SECS/INTERVAL_SECS` are read at `ontology_pull.rs:81-93` and documented at `env.example:209-212`; `ontology-publish.yml` keeps `publish-release` `:233` (tag `ontology-latest` `:242`), `deploy-jss` gated on `vars.SOLID_POD_URL != ''` `:307`, `deploy-target-missing` `:546`; the converter is `vault build` (`:170`), with all `uses:` pinned to SHAs.
- Governed diff `67086c29e..b4a175412` is only `env.example` (comment-level) and `src/main.rs` (unrelated). Source reading; the `ontology_pull` and `ontology_generation` tests were not re-run.

Re-verified 2026-10-30 at c75004696: `src/main.rs` gains Jev wiring only; `.github/workflows/ontology-publish.yml` gains the `vault certify` and `oo-cert` steps and two artefact uploads in `build-ontology` (ADR-2147); `env.example` gains the System One block and re-words the GitHub source header (ADR-2115). The pull model is untouched. Anchors at HEAD: `init_solid_state` `src/main.rs:910`, `spawn_boot_pull` `:917`; `publish-release` `ontology-publish.yml:286` (tag `ontology-latest` `:295`), `deploy-jss` `:356` gated at `:360`; `ONTOLOGY_PULL_*` documented at `env.example:236-239`. The decision holds.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `c75004696` are additive: `src/main.rs`: the splat store opened once at boot (fails open, test-covered) plus its `app_data` and `/api/splats` routes; no auth, RBAC, profile or env-hygiene code changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff c75004696..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `src/services/ontology_pull.rs` (`6b811f7a1`). The manifest parser reads an optional `visionflow:sourceSha`, and the up-to-date short-circuit now requires `buildSha` **and** `sourceSha` to agree with the manifest in the pod, in addition to `has_atomic_generation()`. A manifest without `sourceSha` is comparable only with another legacy manifest, so existing releases still short-circuit. Pull-model delivery, SHA256 verification, ACL preservation and manifest-last publication are untouched. **Claims otherwise unchanged; the Decision's comparison sentence and the test summary are amended above to name `sourceSha`**, the same-build-different-source case being `same_build_with_a_different_source_is_not_treated_as_current`.

Re-run: `git diff 5c94c3cbd..81e711267 -- src/services/ontology_generation.rs .github/workflows/ontology-publish.yml src/services/ontology_pull.rs src/main.rs scripts/ontology/pack-pod-resources.py client/src/features/ontology/services/jss/contextLoader.ts client/src/features/ontology/services/jss/schemaParser.ts env.example`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `src/main.rs` builds the `/api/graph-export` handler once before `HttpServer::new` and sweeps expired shares at start-up. Ontology generation and pull wiring are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `b5200feb4`:
- `src/main.rs` (`57ba04beb`, `f284c2953`, both 2026-11-07, Whelk merge `67de9bd98`): the background sync is handed `app_state.ontology_inference_engine` (`:494`), the ontology-agent services reuse that engine instead of building a fresh `WhelkInferenceEngine` (`:534`), and the query service gains `.with_view_reasoner(app_state.ontology_view_reasoner)` (`:543`, ADR-2184 Q1). Net +1 line after `:543`; nothing before it moves. Boot wiring is unchanged in order: `init_solid_state()` `src/main.rs:920`, then `spawn_boot_pull` `:927`.
- `.github/workflows/ontology-publish.yml` (`9f2e75fa3`, `d27b3d2d7`): `push` drops the non-existent `develop` branch; `push` and `pull_request` also fire on `crates/vault/**` and `crates/vault-core/**`; a concurrency group cancels in-progress runs on pull requests only, so a run that moves the `ontology-latest` tag is never cut off half-way; every job gains `timeout-minutes`. `publish-release` and `deploy-target-missing` (the pull-model jobs) keep their steps and conditions.

**Decision and `partial` status unaffected.** Re-run: `git diff b5200feb4..7bd25427e -- <verified_paths>`. Checked by reading that diff and the anchors at HEAD; the workflow was not run for this stamp.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `.github/workflows/ontology-publish.yml` (`d1d3fa0d5`) drops the `pull_request` trigger (`:12`) and deletes the `pr-preview` dry-run job, which only that trigger reached. `push` to main (`:4`), `repository_dispatch` corpus-sync (`:14`) and `workflow_dispatch` are unchanged, as are `build-ontology` (`:140`), `publish-release` (`:294`, still needing `build-ontology`), `deploy-jss` (`:365`) and `deploy-target-missing` (`:560`). The pull model holds: the release the server boot-pulls is still published only from a successful main build. Ontology changes are no longer built on pull requests; run the workflow by dispatch to pre-check one.

Re-verified 2026-11-16 at 9450923f9: the only change to this record's governed paths since its previous stamp is the cloud-judge default (`*_JEV_ALLOW_CLOUD` 1 to 0, ADR-2148 owner ruling) in `docker-compose.unified.yml` and `env.example`. This record makes no claim about that setting, so its decision and evidence are unaffected.

## Amendment — 2026-11-16: the default source is local; the GitHub release is parked

Owner policy: the GitHub path is network-expensive and parked, and ingest is local only. This is the `review_trigger` case "the release channel moving off GitHub". The corpus graph was already local (`CORPUS_SOURCE=local`, ADR-2114). This amendment moves the pod ontology to match, at `a45077526e9bad84163ccd0883c2fd1ff8a9378a`.

- **Changed: where the release comes from.** The pull contract is unchanged (a release directory of `index.jsonld`, `SHA256SUMS` and four content files under one base URL), but the base URL is now local by default. `docker-compose.unified.yml:134` sets `ONTOLOGY_PULL_URL` to `file:///vault/.ontology-release/current`. `FileFetch` (`src/services/ontology_pull.rs:158`) reads `file://` URLs, which `file_url_path` (`:178`) accepts only when absolute, and `fetcher_for` (`:184`) picks it by scheme for `spawn_boot_pull` (`:446`, called at `src/main.rs:927`). `https://` sources still use `HttpFetch`. Digest verification, the skip-if-current check and generation activation are unchanged. The code default, `DEFAULT_RELEASE_URL` (`:49`), stays the GitHub release, so a deployment without the compose default keeps the old behaviour.
- **Changed: who builds it.** `scripts/ontology/build-local-release.sh`, run in agentbox, builds the committed HEAD of the vault checkout in a clean detached worktree with the baked `vault`. It runs the workflow's gates (certify, oo-cert pinned by SHA-256, the rdflib re-parse, the three-resource manifest) and publishes `gen-<identity>/` under `~/workspace/.ontology-release`, which the container sees read-only through the `/vault` mount. It swaps `current` by renaming a relative symlink. The identity (`visionflow:buildSha` = `local-<vault sha12>-vault<ver>-<binary hash>`) changes with the vault commit or the `vault` binary, so the hourly re-check is a local read that re-pulls only when either moves. Re-running against an unchanged HEAD is a no-op.
- **Changed: the workflow is dispatch-only.** `ontology-publish.yml` keeps only `workflow_dispatch` (`:9`). Push, pull_request and the `corpus-sync` `repository_dispatch` are removed. `publish-release`, `deploy-jss` and `deploy-target-missing` are unchanged, so a deliberate dispatch still refreshes `ontology-latest`, and `ONTOLOGY_PULL_URL` set to the release URL restores the GitHub source.
- **Parity.** Building visionGraph `1df8eb49` (the source of release `d2780e26f`) locally reproduced it: `visionflow.ttl`, `visionflow.stats.json` and `context.jsonld` are byte-identical, and `ontology.jsonld` differs only by rdflib's per-run blank-node label prefix and node order, as it does between any two CI runs. The first local generation, built from visionGraph `a5b754af4445`, passes certify (731,244 derivations, Whelk parity) and oo-cert, with 9,595 classes and 352,196 triples.
- **Open.** Nothing runs the builder on a schedule yet: until a trigger exists, the pod ontology moves only when the script is run. The script is shell, for parity with the workflow; a `vault release` subcommand is the follow-up. `implementation_status` stays `partial` for the reasons in the 2026-10-19 amendment.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `src/main.rs` loses the one-shot `ONTOLOGY_BACKUP_DIR` boot checkpoint block and gains a `ontology_checkpoint::spawn` call and a shutdown await; net 14 fewer lines at the block (about `:753`), so nothing before it moves, plus four lines after `server.await`. Anchors now: `init_solid_state().await` `:906`, `spawn_boot_pull` `:913`, `assert_effective_profile_or_exit` import `:945` and call `:948`, `HttpServer::new` `:991`, `.bind()` `:1289`. The file's net change is 10 fewer lines (13 added, 23 removed: 14 fewer at the block, 4 more after `server.await`). Everything before the block (hygiene call `:209`) is unchanged; the owner-less refusal sits after it and moved up by 14 (`RBAC_ALLOW_OWNERLESS_ENV` import `:782` to `:768`). `env.example` gains a backup and checkpoint comment block near `:99` (net 8 lines), so `ONTOLOGY_PULL_URL/ENABLED/TIMEOUT_SECS/INTERVAL_SECS` are now at `env.example:249-252`. The pull model, `init_solid_state` and `spawn_boot_pull` order are unchanged. The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

Re-verified 2026-11-17 at c143ef890: `docker-compose.unified.yml` dev service (dev-mode default `:-0`, loopback port binding) and `env.example` (comment block documenting `VISIONCLAW_BIND` and `VISIONCLAW_DEV_MODE`); no ontology-pull setting changed; this record makes no claim about it.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `c143ef890`: `src/main.rs` drops the unused `EventBus` it handed to `PhysicsService::new` (CD-F1); nothing in this record's boot, profile or auth path moved. Re-run: `git diff c143ef890..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff 745a46f12..a33927b16 -- docker-compose.unified.yml env.example` (commits `fbb46da25`, `e067fac18`). Governed changes: `docker-compose.unified.yml` drops the dev service's `agentbox/schema` bind mount (ten lines; later anchors move up), binds `loom` to `${LOOM_BIND:-127.0.0.1}` and repoints the `codescape` estate scene; `env.example` gains a three-line `STRATUM_DECISIONS=local` comment at `:163-165`, which moves the `ONTOLOGY_PULL_*` block down to `:262-265`. No ontology-pull setting changed. Anchors at `a33927b16`: `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` `docker-compose.unified.yml:141` (the record's `:134` is stale), the read-only `agent-workspace:/vault` mount `:233`; `env.example:262` documents the same default; `src/services/ontology_pull.rs` is unchanged in the range (`DEFAULT_RELEASE_URL` `:49`, `FileFetch` `:158`, `file_url_path` `:178`, `fetcher_for` `:184`, `spawn_boot_pull` `:446`), `src/main.rs` calls it at `:911`. The pull delivery model and the local-by-default feed hold. The record's statement that `build-local-release.sh` runs "in agentbox" describes the builder's host and was not re-checked; nothing in this range touches it. Read from the diff and source only; no test was run. Nothing in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20) touches these governed paths.

## Re-verification — 2026-12-20 (`0db8c8d84`)

`vault build` no longer writes `ns/v2.jsonld`, `context/v3.jsonld` or `ns/v3.jsonld`; ontomark is the single producer of the versioned contexts (its v3 bytes and sha256 are pinned in ontomark `conformance/contexts/`). The pod release is unaffected: `scripts/ontology/pack-pod-resources.py` reads `context/v1.jsonld`, which the build still writes, byte-identical to `api/schema/context.jsonld`. **Decision unaffected.** Checked by `cargo test -p vault` (all suites pass, golden parity 15/15). `src/main.rs` changed only in how the briefing service's Management API client is built: with `MANAGEMENT_API_HOST` unset it is an explicit disabled client instead of one aimed at the retired `agentic-workstation` host (`6a498d9a7`). The security-profile, dev-mode and boot-assertion code this record governs is untouched.

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s). The ontology pull is untouched. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` changed only by a three-line comment in `91313d934` (the nostrconnect start and status routes keep the 30 s default timeout).
- `src/services/ontology_pull.rs` (`a514a2753`): one test added (an equal build from a changed source updates the pod); no production code changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` (`c1a28e949`): `signed_decision::startup_check_or_exit` (the approver-roster and agent-only sign-off check) moved from after the application state to straight after environment validation and logging, so a refused start touches no store or device; `tests/startup_refusals.rs` runs the binary to show it. Nothing else in the file changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `4c284ab5f..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `src/main.rs`: the briefing service, the bead publisher and their route registration are gone (ADR-2085), and one comment changed.

The ontology pull is untouched. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `src/main.rs` no longer lists the `/api` routes: the same registrations, in the same order and inside the same `PublicDemoGuard` and `RbacGate`, are in `src/api_routes.rs`, less the two MCP relay routes, which are deleted. It also reads the XR room settings (`PresenceRoomSettings::from_env`) when it builds the presence state. The start of the ontology pull is untouched. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/main.rs`: the `/api` route table moved to `src/api_routes.rs` unchanged except that the retired briefing routes are gone, and presence rooms take their settings from the environment. The start-up checks, security headers and gate order are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/main.rs` gains the `SignedBody` middleware, innermost on the application (ADR-2002, 2026-12-22), and the routes outside `/api` move from it to `api_routes::configure_root` without change. The boot pull is unchanged. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`main.rs`: the data-directory lock and the one-call route mount. The ontology pull model is untouched. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/main.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/services/ontology_pull.rs`: formatting only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/main.rs`: start-up claims the pod store as well as the data directory, and the binary has two commands, `fold-respelt-keys` and `root-access-rule`, which run before the server starts and only print unless given `--apply`; any other first word that is not a flag is refused with exit code 2. The pull is unchanged.
- `src/services/ontology_generation.rs`: the store announces each write, publication included, to the notification socket, and keeps the lock file out of reach of pod requests. The publication steps are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-22 (`21dcc6ad3`)

One governed file changed, `src/services/ontology_generation.rs`: the store now says whether a folder is at an address, which the pods' access rules ask. The pull, the publication steps and the rule that opens the published ontology for reading are unchanged. **The decision holds.** Checked by reading the change; the server library's tests fail only by the 35 names that fail before this work.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `src/main.rs` no longer loads an ontology graph that it threw away, and no longer registers `SemanticService`. `spawn_boot_pull` still starts once the pod state is ready. **The decision holds.**

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. `spawn_boot_pull` still starts once the pod state is ready.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

Compose now gives a signed-in key with no stored role the Viewer role by default (ADR-2245). Nothing this record governs changed. Checked by reading the diff.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. `spawn_boot_pull` still starts once the pod state is ready.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`main.rs` passes the role store to the presence rooms' admission rule, one added argument (ADR-2236). The pod and the ontology pull are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`main.rs` gives the presence rooms a way to ask who may see a node: one more field where their state is built. The boot pull is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/main.rs`: the sync service is told where the markdown mirror lies (ADR-2040). No profile, authentication, check or order of start-up changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`c21bd6c74`, a stop in time)

Point 2 amended; the cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e6e9cdf85`, the signature setting is strict)

The first start-up check refuses the same variables as the profile check. The cited code holds.

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b4b11d808`, the second candidate)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`src/main.rs` builds the sync service through `GitHubSyncService::for_server`. The boot pull is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed004f546`, links to hidden pages, shares judged by identity)

`src/main.rs` removes an expired share together with the record of its pages. Nothing about start-up, profiles or access changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`bcca246df`, third candidate)

Merging #148, #150, #151 and #154 onto main changes the files this record cites only as those reviewed pull requests do.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cde8366c5`, reading the environment)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

`src/main.rs` no longer builds `OntologyMutationService`, and step 2 of the start-up load no longer seeds the graph from the markdown mirror. No environment check, profile, authentication or bind step changes. The boot pull is called as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/main.rs` this branch removes the graph seed from the mirror and `OntologyMutationService`; main tells the sync service where the mirror lies. The boot pull is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`main.rs`: the start-up seed from the markdown mirror and the service nothing called are gone; the server still says it is degraded if its store cannot be read. The pod and its routes are as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 13 clauses hold, 1 differ, 2 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

26 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- The browser neither fetches nor pins the ontology from the pod: the code is there and nothing calls it since 2026-12-23. (VC-UNMOUNTED-ONTOLOGY-PARTS)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Parity figures: the local build is byte-identical to the release for three files; 9,595 classes and 352,196 triples
- Current-state note 2026-12-21: the deployment repository's dev-overlay.yml replaces the mount and gives the new instructions

**Holds**

- Delivery is inverted: the server, under solid-pod-embed, spawns the pull right after the pod state is initialised (`src/main.rs:819-827`, `Cargo.toml:260`)
- Fetch index.jsonld and compare buildSha and sourceSha with the pod's manifest. An atomic generation is also required. Only if something differs fetch SHA256SUMS and the content files (`src/services/ontology_pull.rs:360-375`)
- Every digest is verified before anything is written (`src/services/ontology_pull.rs:378-406`)
- Amended: staged immutable generation, fsync, then atomic replacement of an active pointer. The pod handler uses the same storage (`src/services/ontology_generation.rs:147-226`, `src/handlers/solid_proxy_handler.rs`)
- Public-read WAC ACL at /public/ontology/.acl with absolute paths. An existing ACL is preserved (`src/services/ontology_pull.rs:307-334`)
- Repeats every ONTOLOGY_PULL_INTERVAL_SECS (default one hour, 0 = boot only). The four ONTOLOGY_PULL_* variables are read and documented in env.example (`src/services/ontology_pull.rs:88-113`)
- Fail-open: an unreachable release leaves the pod as it was and is logged (`src/services/ontology_pull.rs:493-496`)
- Workflow: publish-release attaches the resources and SHA256SUMS to the rolling ontology-latest release (`.github/workflows/ontology-publish.yml:287-355`)
- deploy-jss stays, gated on vars.SOLID_POD_URL, and deploy-target-missing reports that the pull model is in effect (`.github/workflows/ontology-publish.yml:358-363`)
- Amendment 2026-11-16: the workflow is dispatch-only (`.github/workflows/ontology-publish.yml:3-19`)
- Amendment 2026-11-16: the base URL is local by default, file:// is read by FileFetch, https still uses HttpFetch, and the code default stays the GitHub release **But:** in the development service only. (`docker-compose.unified.yml:141`, `ontology_pull.rs:49`)
- Amendment 2026-11-16: build-local-release.sh builds committed HEAD in a detached worktree, runs the gates, publishes gen-<identity>, swaps `current` by renaming a relative symlink, and is a no-op … (`scripts/ontology/build-local-release.sh:39-50`)
- Current-state note 2026-12-21: do not run the builder in agentbox; the script still calls `vault`; nothing schedules it (`scripts/ontology/build-local-release.sh:27`)

## The owner's answers, 2026-12-26 at `9ec74c381`

`env.example` changed in one variable: `FORCE_FULL_SYNC` is 0 and has a comment. The clause that rests on this file, that the four `ONTOLOGY_PULL_*` variables are documented there, was read again: they are. It holds.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`main.rs` puts one more filter on the log (`log_filter.rs`), which only takes lines away. The pull of the ontology is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

Three unused voice modules are deleted (ADR-2238). `env.example` no longer names their Jev item in two comments; no variable changed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/main.rs` adds one filter to the log and `env.example` changes comments on Jev only; the pull, its variables and its place after the pod state did not change. In `src/services/mod.rs` two feature gates had changed places in a merge; `ontology_pull` needs `solid-pod-embed` again and `ontology_checkpoint` does not, and the server builds without that feature. The clauses hold, and the difference recorded on 2026-12-26 (the browser does not fetch the ontology) stands.

## Re-verified, 2026-12-26 at `530709ae7`

`main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. The pull of the ontology did not change.

**Not checked clause by clause.** Checked by reading the diff against the decision.
