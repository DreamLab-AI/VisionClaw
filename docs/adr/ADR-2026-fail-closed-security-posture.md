---
id: ADR-2026
title: Fail-closed security posture — flag absence widens nothing, release aborts on promoted dev-auth
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 530709ae76e8990342f58e0067a5c5d7692399cc
verified_paths: [src/middleware/rbac_gate.rs, src/main.rs, src/services/role_store.rs]
owner: jjohare
review_trigger: any new security-relevant env flag, or a request to soften the release boot-abort to a warning
repo: visionclaw
domain: SECURITY-profiles
lineage: legacy ADR-011 (no log-and-allow, fail closed), ADR-142 (fail-closed flag defaults), T2-auth-gating V3 resolution
---

# ADR-2026 — Fail-closed security posture — flag absence widens nothing, release aborts on promoted dev-auth

## Context

Two failure modes leak access. First, a security-relevant env flag that defaults
open means a forgotten var silently widens the surface. Second, dev-auth bypass
knobs (`SETTINGS_AUTH_BYPASS`, `ALLOW_INSECURE_DEFAULTS`, `VISIONCLAW_DEV_MODE`,
`--allow-skip-auth`) are `#[cfg]`-stripped from release builds, so they cannot
grant bypass — but their presence at deploy time signals a dev config was
promoted to production and must not pass silently. Legacy ADR-011 forbade
log-and-allow; ADR-142 set the flag lattice; the T2-auth-gating V3 resolution
made env promotion a hard boot failure. This merges those two facets.

## Decision

The absence of any security-relevant flag grants nothing more. `RBAC_PUBLIC_READS`
and `RBAC_ALLOW_OWNERLESS` both `unwrap_or(false)`; an owner-less store aborts
boot with `PermissionDenied` unless `RBAC_ALLOW_OWNERLESS=1` is set explicitly;
every role-lookup `Err` resolves down to `Viewer`, never up. In non-debug builds without dev-auth,
`enforce_release_env_hygiene()` aborts at boot: `--allow-skip-auth` in argv exits
`1`; any of the three suspect env vars, or `NODE_ENV=development`+`DOCKER_ENV`
together, exits `2`. This forecloses defaulting any auth gate open and forecloses
booting a release binary that carries dev-config fingerprints.

## Consequences

- A misconfigured or empty environment is safe by construction; there is no
  "we forgot the flag, so it opened up" path.
- Operators who genuinely run single-operator/owner-less must opt in visibly
  (`RBAC_PUBLIC_READS=1`, `RBAC_ALLOW_OWNERLESS=1`) — friction is the point.
- A non-debug image without dev-auth that inherits both `NODE_ENV=development`
  and `DOCKER_ENV` will refuse to
  boot even though it is not actually vulnerable; the fix is to clean the env,
  not the binary. Exit codes `1`/`2` must be understood by orchestration.
- Role-lookup errors degrade to `Viewer`, which overlaps the RBAC record
  ADR-2010 (cross-ref) rather than being re-litigated here.

## Verification

Re-checked at `e0f8cd896`: `public_reads_enabled` `unwrap_or(false)` at
`src/middleware/rbac_gate.rs:121-128`; owner-less `PermissionDenied` return at
`src/main.rs:729-739` (with `RBAC_ALLOW_OWNERLESS` opt-out at 717-719); role
`Err(e) => UserRole::Viewer` at `src/services/role_store.rs:204-208`;
`enforce_release_env_hygiene` argv `exit(1)` and `SUSPECT_ENVS`/`NODE_ENV+DOCKER_ENV`
`exit(2)` at `src/main.rs:117-163`, gated `#[cfg(not(any(debug_assertions,
feature = "dev-auth")))]` with a no-op dev stub. All four constructs are live.

## Closeout extension — 2026-09-04

CP-01/04/08. Owner remains jjohare with authentication/release maintainers. The scoped default parsers, ownerless boot refusal and non-debug/no-dev-auth hygiene are present. Historical complete/live declarations are retained for those mechanisms, not universal production posture. The release hygiene function is a stub when dev-auth is compiled, role errors resolve to Viewer rather than denying all reads, and the unassigned-signer default remains Editor unless narrowed.

**Acceptance condition:** Define the effective profile across feature set, all bypass/report controls, role fallbacks, peer/proxy handling and public route exceptions. Test missing versus zero-valued variables, report-mode construction/date rollover/restart, ownerless/error paths and production artefact promotion. Bind configuration and binary identity to the same pre-listener acceptance receipt. Reopen on any security-relevant setting, build feature, route exception or fallback. See the [profile review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#profile-claims-and-effective-policy) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/security-profile-snapshot.json). The prior nine helper cases retain matching source hashes; no new live profile or network test ran.

## Acceptance progress — 2026-09-05

**Implemented.** The fail-closed posture gains a boot-time enforcement point.
`enforce_release_env_hygiene()` covered three suspect variables plus the argv
flag; `src/config/security_profile.rs` (see ADR-2038) extends that to the whole
effective profile and runs it **before the listener binds**.

Two gaps in the original hygiene check are closed: `DEV_AUTH_LOOPBACK` — the
ADR-2012 dev-token runtime opt-in — is now in the forbidden set, and
`RBAC_GATE_MODE=report` is now a rejection in a production artefact, which the
env-hygiene list did not cover at all. The presence-not-truthiness rule the ADR
already relied on is made explicit and tested: `SETTINGS_AUTH_BYPASS=0` is a
rejection, not a disabled feature.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** The boot abort's exit code and message are asserted only in
the pure evaluator, not by running a binary; `assert_effective_profile_or_exit`
itself is not exercised end to end.

## Re-verification — 2026-09-05 at b0bc275f6501aae7751b85a72ce15fe1e730e7e8


**Range note.** `bed6b617d..b0bc275f6` is `cargo fmt --all` plus the test-side
fixes that made `--all-targets` build; **no production logic changed**. Verified,
not assumed: comparing every changed file with all whitespace stripped leaves
only rustfmt artefacts — struct-literal reflow, import/module reordering and
added trailing commas. The largest single case,
`src/models/simulation_params.rs` (+303/-70 raw), is the `SIMPARAMS_MANIFEST`
literal reflowed one-field-per-line: its field names and byte offsets hash
identically on both sides. Citations below are
therefore re-derived line numbers over unchanged code, not new findings.

**Governed changes since `f326a3b11`:** `src/main.rs`, `src/middleware/rbac_gate.rs`
(+12/-11) and `src/services/role_store.rs` (+596/-38). None of them softens a
fail-closed default; the main.rs change *adds* the ADR-2038 boot assertion.

**All four constructs still live, line numbers refreshed:**

- `public_reads_enabled()` at `src/middleware/rbac_gate.rs:122-129`, still ending
  `.unwrap_or(false)` at `:128` (cited `:121-128` — off by one after the import
  block grew).
- Owner-less boot refusal at `src/main.rs:732-752`: `RBAC_ALLOW_OWNERLESS_ENV`
  read at `:732`, the explicit opt-in logged at `:739`, and the
  `PermissionDenied` abort at `:747-752` (cited `:729-739`; the block moved down
  and grew).
- `enforce_release_env_hygiene` at `src/main.rs:117-163` — **citation still
  exact**. Argv `--allow-skip-auth` → `exit(1)` at `:120-126`; `SUSPECT_ENVS`
  (`SETTINGS_AUTH_BYPASS`, `ALLOW_INSECURE_DEFAULTS`, `VISIONCLAW_DEV_MODE`) at
  `:129-133`; the `NODE_ENV=development` + `DOCKER_ENV` pair at `:141-147`;
  `exit(2)` at `:161`. Still gated `#[cfg(not(any(debug_assertions, feature =
  "dev-auth")))]` at `:117` with the no-op dev stub at `:167-169`.
- Role-lookup `Err` → `Viewer` has **moved**: it is now `effective_role`'s
  `Err(e) => UserRole::Viewer` at `src/services/role_store.rs:369-372`, not
  `:204-208` as cited above. Lines `:202-208` today hold `parse_default_role`'s
  *other* fail-closed path (an unrecognised `RBAC_DEFAULT_ROLE` value logs and
  resolves to `Viewer`) — so the invariant is now enforced in two places, and the
  original citation points at the newer of them.

**Strengthened, not weakened.** The posture now has a second enforcement point:
`src/config/security_profile.rs` (landed `ac3e12dd1`) runs
`assert_effective_profile_or_exit` at `src/main.rs:873`, before
`HttpServer::new` (`:893`) and `.bind()` (`:1174`), extending presence-not-
truthiness rejection to `DEV_AUTH_LOOPBACK` and `RBAC_GATE_MODE=report`, which
`SUSPECT_ENVS` never covered. See ADR-2038.

**Commands run:** `git diff --stat f326a3b11..HEAD -- src/middleware/rbac_gate.rs
src/main.rs src/services/role_store.rs`; `awk` dumps of `main.rs:115-170` and
`:856-896`, `role_store.rs:195-215` and `:355-395`; `grep -n -A10
'fn public_reads_enabled' src/middleware/rbac_gate.rs`; `cargo test --lib
--no-default-features security_profile` → **37 passed, 0 failed**.

## Source closeout verification — 2026-09-07

The pre-bind assertion now rejects every finding for non-debug builds, including release/dev-auth. main.rs additionally logs selected storage membership and supports opt-in writer checkpointing; neither bypasses the assertion. Actual default release artefact negative probes returned exit 2 for forbidden variables set to zero. The exact artefact receipt predates later storage implementation; no rebuilt deployment image is claimed.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed change since `1ad881cab`:** `src/main.rs` only, +11/-5 — the panic
hook now downcasts the payload to `String` as well as `&str`, so formatted
`panic!`/`debug_assert!` messages stop printing as "unknown". Diagnostics only.

**Decision unaffected.** `enforce_release_env_hygiene()` is unchanged at
`src/main.rs:118-163` (release) with the dev no-op stub at `:169`, and it is
still called at `:201`, before any listener work. `src/middleware/rbac_gate.rs`
and `src/services/role_store.rs` are unchanged across the range.

**Citation note.** The hook edit sits at `src/main.rs:174-190`, so every
`main.rs` citation in this record *after* that point has moved down by six lines
(the RBAC role-store block cited as `732-752` is now `747-767`); citations below
line 170 are unmoved. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `src/main.rs` changed only at the sync-service construction (`GitHubSyncService::new` now takes a `CorpusSource` from `source_from_env_with_github`, ADR-2114). `rbac_gate.rs` and `role_store.rs` are unchanged.

**Decision unaffected.** No security flag was added, read or defaulted; `enforce_release_env_hygiene` and the fail-closed boot order are untouched. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`780eb3edb` (W8v, VisionClaw's own K_broker) inserts eight lines at `src/main.rs:195-202`: `visionclaw-server mint-nostr-key --out <path>` is dispatched first and exits. That path loads no `.env`, reads no environment, binds no listener, and rejects every argument other than `--out`/`--help` with exit 2, so `--allow-skip-auth` cannot ride along. Every path that serves still runs `enforce_release_env_hygiene()` (now `:209`) and `assert_effective_profile_or_exit` (now `:931`) before `HttpServer::new` (`:951`) and `.bind()` (`:1232`). Every `main.rs` citation after `:195` in this record moves down by eight lines. The new panel-key loader (`src/services/acsp/key_file.rs`) also fails closed: a key-file variable that is set but unusable, such as a file that group or other can read, disables the signers and never falls through to an inline key. `rbac_gate.rs` and `role_store.rs` are unchanged. The decision holds. Tests: `--lib key_file` 14, `--test mint_nostr_key_cli` 2.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/main.rs` builds one shared `MemoryCloudService` before `HttpServer::new` (+7 lines after line 884), adds it as app data (+1 near line 1067) and registers `configure_memory_cloud_routes` under the `/api` scope (+4 after line 1191); later line citations shift by up to +12. No boot assertion, env-hygiene check, profile evaluation, feature gate or bind call changes. **Decision unaffected.** The service fails closed: without `RUVECTOR_PG_CONNINFO` the data endpoints answer 503, and there is no default password. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `src/main.rs` gains a shared `memory_cloud_query_limit` (+4 lines after line 890) and passes it to `configure_memory_cloud_routes(..)` (+2 lines near line 1206); later citations shift by up to +6. Current anchors: `assert_effective_profile_or_exit` call `:942` (block `:937-947`), `HttpServer::new` `:962`, `.bind()` `:1250`. The memory cloud fails closed: unset `RUVECTOR_PG_CONNINFO` gives 503, and every endpoint needs a NIP-98 power user even under dev mode (ADR-2133). The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/main.rs`: `io::Error::new(Other, ..)` becomes `io::Error::other(..)`; a `let app = ..; app` binding inlined; `src/services/role_store.rs`: the never-constructed `TxOutcome::NoOp` variant deleted. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/main.rs`: removes the unread `PreReadSocketSettings` construction and its `app_data` registration, and drops dead constructor arguments to `OntologyQueryService` / `OntologyMutationService` (plus earlier lint-only edits since the recorded commit).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`src/main.rs` gains one line, `.on_connect(socket_flow_handler::transport::capture_transport)` (`:1234`), just before `.bind()` (`:1235`). It keeps a dup of each plain-TCP connection's fd so the coordinator can `shutdown(2)` a `/wss` client that never reads. It reads no env var or flag and grants nothing. The new heartbeat and stall-timeout paths only *close* connections, and the heartbeat config is read after NIP-98 auth has resolved `signed_user` (`http_handler.rs:159-182` before `:391`). `enforce_release_env_hygiene` is unchanged (real `:117-118`, stub `:167-169`, call `:209`), and so are the `RBAC_*` defaults and the owner-less refusal. Fail-closed posture unchanged. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/main.rs` changes in two hunks only: the RAGFlow start-up match (`:425-446`; an unset `RAGFLOW_API_KEY` is `RAGFlowError::NotConfigured`, logged as one WARN at `:431`, and the service stays `None`) and Step 1 of the data orchestration (`:605-627`; `FileService::initialize_local_storage` takes the corpus source and skips the GitHub markdown mirror for a local corpus, `:606`). Nothing touches release-build dev-auth exclusion (`enforce_release_env_hygiene`, `:117-169`, called at `:209` before any other start-up work; dev-auth cfg gate at `:293`), the boot profile assertion (`assert_effective_profile_or_exit`, `:934-944`, still before the listener binds) or fail-closed behaviour: no line added or removed in `main.rs` reads a security flag, and an absent RAGFlow key leaves chat off, which widens nothing. Decision holds.

## Re-checked at b4a175412 (2026-10-19)

Governed changes since `bb76e75bd`: `src/main.rs` (+14: telemetry log guard, `SemanticService` registration) and `src/middleware/rbac_gate.rs` (+116: the gate now classifies the router-decoded path `routed_path(&req)`, closing a percent-encoding bypass such as `/api/%61dmin`; `GET /api/admin/rbac/whoami` is `Authenticated`, every other method and sub-path stays `Admin`). Both move the posture only towards stricter. `role_store.rs` is unchanged. **Holds.** Fresh anchors: `public_reads_enabled` `src/middleware/rbac_gate.rs:135-141` (`.unwrap_or(false)`); `enforce_release_env_hygiene` argv `exit(1)` `src/main.rs:125`, `SUSPECT_ENVS` `:129-133`, `NODE_ENV`+`DOCKER_ENV` and `exit(2)` `:161`, dev stub `:169`, call `:209`; owner-less refusal (`RBAC_ALLOW_OWNERLESS` read `:795`, `PermissionDenied` `:814`); boot profile assertion `:950` before `HttpServer::new` `:970` and `.bind()` `:1259`; role-lookup `Err` to `Viewer` `src/services/role_store.rs:369-371`; `parse_default_role` fails closed `:195-211`.

Re-verified 2026-10-30 at c75004696: `src/main.rs` only gains the Jev client (`visionclaw_jev::hub::global()`, `.with_jev`, `configure_jev_routes` under the same authenticated `/api` scope; `src/handlers/jev_handler.rs` takes `AuthenticatedUser`). The fail-closed posture is untouched. Anchors at HEAD: `enforce_release_env_hygiene` real body `src/main.rs:118`, dev stub `:169`, call `:209`; `assert_effective_profile_or_exit` call `:952` (import `:949`), `HttpServer::new` `:972`, `.bind` `:1264`, so the assertion still runs before the listener binds. These supersede the older `main.rs` line numbers in this record. The decision holds.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `c75004696` are additive: `src/main.rs`: the splat store opened once at boot (fails open, test-covered) plus its `app_data` and `/api/splats` routes; no auth, RBAC, profile or env-hygiene code changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff c75004696..5c94c3cbd -- <governed path>`.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `src/main.rs` builds the `/api/graph-export` handler once before `HttpServer::new` (a share store for every worker) and sweeps expired shares at start-up. The RBAC gate wiring and role store are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `b5200feb4`: `src/main.rs` (`57ba04beb`, `f284c2953`, both 2026-11-07, Whelk merge `67de9bd98`): the background sync is handed `app_state.ontology_inference_engine` (`:494`), the ontology-agent services reuse that engine instead of building a fresh `WhelkInferenceEngine` (`:534`), and the query service gains `.with_view_reasoner(app_state.ontology_view_reasoner)` (`:543`, ADR-2184 Q1). Net +1 line after `:543`; nothing before it moves. The view reasoner narrows what a gated caller is reasoned over; it does not open a default. Current anchors: `enforce_release_env_hygiene` `src/main.rs:118-163` with the dev stub at `:169` (unchanged); owner-less refusal `:793-822` (`RBAC_ALLOW_OWNERLESS_ENV` read `:798`, `PermissionDenied` `:817`). `rbac_gate.rs` and `role_store.rs` are unchanged. **Decision unaffected.** Re-run: `git diff b5200feb4..7bd25427e -- src/middleware/rbac_gate.rs src/main.rs src/services/role_store.rs`. Checked by reading that diff and the anchors at HEAD; no test was re-run for this stamp.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `src/main.rs` loses the one-shot `ONTOLOGY_BACKUP_DIR` boot checkpoint block and gains a `ontology_checkpoint::spawn` call and a shutdown await; net 14 fewer lines at the block (about `:753`), so nothing before it moves, plus four lines after `server.await`. Anchors now: `init_solid_state().await` `:906`, `spawn_boot_pull` `:913`, `assert_effective_profile_or_exit` import `:945` and call `:948`, `HttpServer::new` `:991`, `.bind()` `:1289`. The file's net change is 10 fewer lines (13 added, 23 removed: 14 fewer at the block, 4 more after `server.await`). Everything before the block (hygiene call `:209`) is unchanged; the owner-less refusal sits after it and moved up by 14 (`RBAC_ALLOW_OWNERLESS_ENV` import `:782` to `:768`). The assertion and the fail-closed paths are untouched; the only change is that the checkpoint now runs as a background task that cannot fail startup, which does not bypass the profile assertion. The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 5db8ccf30..b188b0397 -- src/services/role_store.rs`. 14 lines changed, all `Connection::call` closures gaining `-> rusqlite::Result<_>` for the `rusqlite` 0.43 / `tokio-rusqlite` 0.10 upgrade (RUSTSEC-2026-0459). No fail-closed branch, default role or refusal path is touched. Decision holds.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `b188b0397`: `src/main.rs` drops the unused `EventBus` it handed to `PhysicsService::new` (CD-F1); nothing in this record's boot, profile or auth path moved. Re-run: `git diff b188b0397..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `src/services/role_store.rs` makes absence of `RBAC_DEFAULT_ROLE` (unset or empty) resolve to Viewer instead of Editor. This makes the record's first rule (flag absence widens nothing) true for the default role, where before absence granted write access to any signer. The fail-closed branches (`parse_default_role` refusing `admin`/`owner`/garbage to Viewer, role lookup errors to Viewer) are unchanged. The decision holds and is strengthened. Checked by the same `rbac role_store auth` test run (127 passed).

## Re-verification — 2026-12-20 (`6a498d9a7`)

`src/main.rs` changed only in how the briefing service's Management API client is built: with `MANAGEMENT_API_HOST` unset it is an explicit disabled client instead of one aimed at the retired `agentic-workstation` host (`6a498d9a7`). The security-profile, dev-mode and boot-assertion code this record governs is untouched. `src/services/role_store.rs` gained the role-change audit (`83b7997a3`): one `role_audit` row per change, written in the role update's transaction. Defaults, the lattice, `can_assign`, the last-Owner guard and fail-closed-to-Viewer are unchanged. **Decision unaffected.** One fail-closed rule moves with this branch: boot no longer refuses a missing `MANAGEMENT_API_KEY` when `MANAGEMENT_API_HOST` is unset, because the Management API integration is then off and no client holds the key (`src/app_state.rs`, `6a498d9a7`); with a host set the key is validated exactly as before, and the `JWT_SECRET` insecure-default check runs in both cases.

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s). Both are fail-closed: a bad setting refuses start-up rather than widening who may approve. The decision holds, and is extended by ADR-2233.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` changed only by a three-line comment in `91313d934` (the nostrconnect start and status routes keep the 30 s default timeout).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` (`c1a28e949`): `signed_decision::startup_check_or_exit` (the approver-roster and agent-only sign-off check) moved from after the application state to straight after environment validation and logging, so a refused start touches no store or device; `tests/startup_refusals.rs` runs the binary to show it. Nothing else in the file changed.
- `src/services/role_store.rs` (`46932dcea`): a second append-only table, `unsigned_write_audit`, is created beside `role_audit` with two methods to write and read it; role resolution, assignment and the role audit are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `src/services/role_store.rs` (`cea314a60`): one start-up line now states the effective unassigned-signer default role and its source (code default, the variable's value, or failed closed); every fail-closed default is unchanged. The compose file still defaults `RBAC_DEFAULT_ROLE` to `editor` and `RBAC_ALLOW_OWNERLESS` to `1`; a patch for the owner aligns it with the code and awaits the owner.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `c7a362f84..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `src/main.rs`: the briefing service, the bead publisher and their route registration are gone (ADR-2085), and one comment changed.

The security profile, the boot assertions and the flag handling are untouched. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `src/main.rs` no longer lists the `/api` routes: the same registrations, in the same order and inside the same `PublicDemoGuard` and `RbacGate`, are in `src/api_routes.rs`, less the two MCP relay routes, which are deleted. It also reads the XR room settings (`PresenceRoomSettings::from_env`) when it builds the presence state. The gate itself is unchanged. The change strengthens this decision: `api_routes::tests` fails when a route that changes state is open to an unsigned caller without a stated reason. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/services/role_store.rs` (`1a4a51592`, and the audit route's commit): role writes and the store's set-up take SQLite's write lock at the start of their transaction, the environment's Owner is granted in one transaction only if the key has no role, and a paged reader of `role_audit` is added. Parsing of `RBAC_DEFAULT_ROLE`, the fail-closed default (Viewer) and role resolution are unchanged. The new route is Admin only.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

Re-verified at `f58d843b8`: `src/services/role_store.rs` changed after that only in its tests. The decision holds.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/main.rs`: the `/api` route table moved to `src/api_routes.rs` unchanged except that the retired briefing routes are gone, and presence rooms take their settings from the environment. The start-up checks, security headers and gate order are untouched.
- `src/services/role_store.rs`: a role change holds SQLite's write lock from its check to its commit, and the audit of role changes can be read.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/main.rs` gains the `SignedBody` middleware, innermost on the application (ADR-2002, 2026-12-22), and the routes outside `/api` move from it to `api_routes::configure_root` without change. No flag, default or boot check changes. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`main.rs`: start-up refuses a data directory another server holds, and mounts all routes with one call. `rbac_gate.rs`: as recorded in ADR-2011; no route opens to a caller it refused before, because each socket makes its own check. The posture holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/main.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/middleware/rbac_gate.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/services/role_store.rs`: formatting only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/main.rs`: start-up claims the pod store as well as the data directory, and the binary has two commands, `fold-respelt-keys` and `root-access-rule`, which run before the server starts and only print unless given `--apply`; any other first word that is not a flag is refused with exit code 2. The commands widen no access: they open no port, and `--apply` needs the locks a server would hold. The refusal of promoted development settings comes after them, and still before a server starts.
- `src/services/role_store.rs`: every committed change of a role signals open sockets to check their caller again. The transactions, the last-Owner guard and the audit records are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `src/main.rs` no longer loads an ontology graph that it threw away, and no longer registers `SemanticService`. The flags, the owner check and `enforce_release_env_hygiene()` are untouched. **The decision holds.**

## Re-verification — 2026-12-23 (`04e751249`)

`src/services/role_store.rs`: the unsigned-write record is read by page, newest first, and serialises. Role lookup, role writes and their defaults are unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/services/role_store.rs`: only the paged unsigned-write record described above. Role lookup still answers Viewer on an error.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The boot refusals and the RBAC gate are untouched, and the new flag, `PRESENCE_ADMIT_ANY_KEY`, is off unless set, as this record asks.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

ADR-2245 tightens defaults: unsigned ontology writes are refused unless an operator allows them, and `demo-open` must also declare `PUBLIC_DEMO=read-only`. Nothing is widened by a missing flag.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The boot refusals and the RBAC gate are untouched, and the new flag, `PRESENCE_ADMIT_ANY_KEY`, is off unless set, as this record asks.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`93dc5f4b5`, wording and tests)

Only comments, a profile description and tests changed. No server behaviour changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`main.rs` passes the role store to the presence rooms' admission rule, one added argument (ADR-2236). It fails closed: a room asks for a role the key was given, not the default role, and a role that cannot be read admits nobody.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`main.rs` gives the presence rooms a way to ask who may see a node: one more field where their state is built. No flag, default or role lookup changes, and the new part fails closed: a graph that cannot be read names no node.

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

`src/main.rs` builds the sync service through `GitHubSyncService::for_server`, which gives it the same markdown mirror as before. No flag, profile, authentication, check or order of start-up changes.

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

`src/main.rs` no longer builds `OntologyMutationService`, and step 2 of the start-up load no longer seeds the graph from the markdown mirror. No environment check, profile, authentication or bind step changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

The merge joins two sides that were each verified above. In `src/main.rs` this branch removes the graph seed from the mirror and `OntologyMutationService`; main tells the sync service where the mirror lies. No flag or boot check changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`main.rs`: the start-up seed from the markdown mirror and the service nothing called are gone; the server still says it is degraded if its store cannot be read. No check, default or route guard changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 7 clauses hold, 1 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

30 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Two flags do not follow "absence grants nothing more". Without `APP_ENV=production` the server also accepts pages from its own host name (`src/main.rs:943-968`), as the flag table in SECURITY-profiles says. The other is the setting for signed proposals, which waits for the owner (VC-PROPOSAL-SIGNATURE-DEFAULT). (VC-PROFILE-PINS-UNCHECKED)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- RBAC_PUBLIC_READS and RBAC_ALLOW_OWNERLESS both unwrap_or(false) **But:** the development compose file sets both to 1 when nobody sets them. (`src/middleware/rbac_gate.rs:140-147`, `src/main.rs:709-711`)
- An owner-less store aborts boot with PermissionDenied unless RBAC_ALLOW_OWNERLESS=1 (`src/main.rs:712-731`)
- Every role-lookup Err resolves down to Viewer, never up (`src/services/role_store.rs:511-525`, `src/utils/auth.rs`)
- In non-debug builds without dev-auth, --allow-skip-auth in argv exits 1 (`src/main.rs:103-112`, `tests/startup_refusals.rs`)
- Any of the three suspect variables, or NODE_ENV=development with DOCKER_ENV, exits 2 (`src/main.rs:114-145`, `src/config/security_profile.rs:60-65`)
- The check applies only to non-debug builds without dev-auth; other builds have a no-op stub (`src/main.rs:103`)
- 2026-09-05 and 2026-09-07 extensions: the whole profile is asserted before the listener binds, presence not truthiness, rejecting DEV_AUTH_LOOPBACK and report mode; every finding is fatal in every … **But:** `APP_ENV` is not among what is checked. (`src/main.rs:857-868`, `security_profile.rs`)

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`main.rs` puts one more filter on the log (`log_filter.rs`), which only takes lines away. It comes after the check of the release environment, whose message goes to stderr as before.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/main.rs` adds one filter to the log (`src/utils/log_filter.rs`), which keeps debug and trace lines of two libraries out unless `RUST_LOG` names them. The defaults of the flags, the refusal of a store without an owner and the check of the release environment did not change, and no variable left the startup checks. The difference recorded on 2026-12-26 stands. The other clauses hold.

## Re-verified, 2026-12-26 at `530709ae7`

`main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. The check of the release environment still runs before it and writes to stderr. No flag, default or exit code changed.

**Not checked clause by clause.** Checked by reading the diff against the decision.
