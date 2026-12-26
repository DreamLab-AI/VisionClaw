---
id: ADR-2037
title: "Production release images are built without the dev-auth cargo feature, asserted in CI"
date: 2026-08-31
decision_status: proposed
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 530709ae76e8990342f58e0067a5c5d7692399cc
verified_paths: [src/config/security_profile.rs, src/main.rs, .github/workflows/ci.yml, Dockerfile.production]
owner: jjohare
review_trigger: any change to the production Dockerfile build line, the dev-auth feature gates, or enforce_release_env_hygiene
repo: visionclaw
domain: SECURITY-profiles
---

# ADR-2037 — Production release images are built without the dev-auth cargo feature, asserted in CI

## Context

`src/main.rs:169` `enforce_release_env_hygiene()` is a no-op stub under
`#[cfg(any(debug_assertions, feature="dev-auth"))]`; the real boot-abort only compiles when
neither holds. ADR-2012's `Bearer dev-session-token` fence is likewise dev-auth-gated. ADR-2008
records the DEV image building `cargo build --release --features gpu,dev-auth` — a `--release`
binary that nonetheless carries the hygiene abort stubbed out AND the bypass fence's compile-time
gate open. No record currently forbids promoting such a dev-auth-featured release binary to
production, so a mis-targeted pipeline could ship stubbed hardening silently.

## Decision

Production and release images MUST be compiled without the `dev-auth` cargo feature; the release
build line carries only production features (e.g. `--features gpu`), never `dev-auth`. A CI or
image-build assertion MUST verify the shipped binary contains neither the
`enforce_release_env_hygiene` no-op stub nor the dev-session-token bypass fence — via a build-time
symbol/feature check on the emitted binary, or a boot self-test proving the hygiene abort is the
real (non-stub) implementation. A release artefact that fails this assertion fails the build; it is
never published. The dev image is exempt and retains `dev-auth` for local work.

## Consequences

- The dev image stays as-is; local development keeps the auth shortcut and the stubbed hygiene.
- The release pipeline gains a gate: a mis-built binary (dev-auth leaked into a release image)
  fails CI rather than silently shipping with the boot-abort stubbed and the bypass gate open.
- Closes the promotion gap between ADR-2008 (dev image recompiles) and ADR-2012 / ADR-2026
  (fences and boot-abort that only bite when dev-auth is absent) — those defences now have a
  build-time guarantee that release binaries actually compile them in.
- Cost: the release pipeline must add and maintain the assertion; a feature-set change to the
  production build line now requires updating this gate in lockstep.

## Verification

None yet — this record is `proposed` / `implementation_status: none`. Implementation lands the CI
or image-build assertion (symbol/feature check or boot self-test) and, once green, updates
`verified_commit` and `verified_paths` to the build config and check that were inspected.
Cross-ref ADR-2008 (dev image recompiles), ADR-2012 (dev bypass triple-gated), ADR-2026
(fail-closed boot-abort). Governing doc: `docs/SECURITY-profiles.md`.

## Closeout extension — 2026-09-04

CP-01/04/06/08. Owner remains jjohare with release/authentication maintainers. Proposed/none/inactive remains appropriate for the shipped-image assertion. Current production build commands/default features omit dev-auth, but that is not a verified emitted-binary guarantee. The isolated matrix confirms that a non-debug build with dev-auth retains the bypass and no-op hygiene.

**Acceptance condition:** Bind image digest, source, feature closure and effective profile to a receipt. Test production rejection before listener bind, including forbidden variables set to zero, and prevent promotion of a dev-auth artefact. Exercise full REST and WebSocket paths, report-mode interaction, network reachability and sentinel attribution separately from helper parsing. Preserve the distinction between the peer-agnostic full bypass and loopback dev-token mechanism. Reopen on build features, boot sequencing, bypass branches or profile policy. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#development-bypass-and-release-identity), [reproducer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.py) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/dev-auth-probe.json). No full image, listener, HTTP or headset execution ran.

## Acceptance progress — 2026-09-05

**Implemented.** `src/config/security_profile.rs` + the call site in
`src/main.rs`. The acceptance item "test production rejection **before listener
bind**, including forbidden variables set to zero, and prevent promotion of a
dev-auth artefact" is implemented as far as it can be without a build pipeline.

`BuildIdentity::current()` captures `cfg!(debug_assertions)` and
`cfg!(feature = "dev-auth")`; `is_production_artefact()` is true only for a
release build without dev-auth. A release build carrying dev-auth raises
`DevAuthFeatureInArtefact` — such a binary retains the loopback dev-token branch
and must never be promoted. `assert_effective_profile_or_exit` runs immediately
before `HttpServer::new`/`bind` and exits 2 on any finding in a production
artefact, so a mis-promoted image never accepts a request. The peer-agnostic
full bypass (ADR-2039) and the loopback dev-token mechanism remain distinct: the
forbidden-variable set names `VISIONCLAW_DEV_MODE` and `DEV_AUTH_LOOPBACK`
separately.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed, including: a release dev-auth artefact reported; a debug
dev-auth build *not* reported (it is not a promotion candidate); a production
artefact with findings refusing to bind; a development build with the same
findings binding; and the forbidden-variable matrix at `0`, `""` and `1`.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** Image digest, source and feature closure are still not bound
to a receipt — that needs a CI step this pass cannot add. Full REST and
WebSocket paths, network reachability and sentinel attribution are unexercised.
No image or listener ran. `implementation_status` is left `none`/`inactive`:
the boot check exists, but the shipped-image assertion this record is about is
not evidenced.

## Executable implementation progress — 2026-09-07

Decision remains proposed; this audit does not ratify image-promotion policy.
Implementation is now partial/staged rather than none: the non-debug pre-bind
profile guard rejects release/dev-auth findings, and the existing CI feature gate
checks production build posture. A default-feature release artefact was actually
built; its hash and two exit-2 forbidden-variable probes are recorded in the
[execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md).
Both probes were repeated with a fully matching explicit profile, so profile drift
is not their refusal reason. The tested artefact predates later storage work.
No claim is made that every produced Docker image has the tested feature closure
or that a deployed image has passed authenticated negative-route probes.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `81929f1f3`:** `.github/workflows/ci.yml` +19/-2 and
`src/main.rs` +11/-5. The CI gate's positive control (check 4) now accepts
`dev-auth` on either `scripts/dev-entrypoint.sh` or
`scripts/rust-backend-wrapper.sh`, because ADR-2008's dev rebuild moved into the
wrapper; and a new check 5 fails the build if `scripts/prod-entrypoint.sh` or
`Dockerfile.production` ever invokes that wrapper. The `main.rs` change is the
panic-hook payload downcast (diagnostics only). `src/config/security_profile.rs`
and `Dockerfile.production` are unchanged.

**Decision unaffected, and the gate is stronger.** Checks 1-3 (no `dev-auth` in
either production Dockerfile or in `prod-entrypoint.sh`) are unchanged, the
positive control now follows the launcher rather than one filename, and the new
check closes the route by which the wrapper's default `BUILD_FEATURES` could
have reached production. The job passed on run 35636184190 while the rest of
that run was red. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `Dockerfile.production` replaced the `sync_local`/`sync_github` bin stubs in the dependency-caching layer with one `sync_corpus` stub; `src/main.rs` — the ADR-2114 `CorpusSource` wiring; `.github/workflows/ci.yml` — the CPU crate list now names `vault-core` and `vault` in place of the deleted `vault-migrate` (the `dev-auth-release-gate` job is unchanged). `security_profile.rs` is unchanged.

**Decision unaffected.** The `--release` build line in `Dockerfile.production` still names no `dev-auth` feature; the CI gate asserting that is untouched and still runs. `verified_commit` moved to the CI-repair commit.

## Disposition — 2026-10-02

- **Suitability:** fits
- **Priority:** P1 — this cycle (Track C item 10, CY-C fresh-host bring-up)
- **Owner decision 2026-10-02, Q1:** the Trust residential runs the **prod profile**, not the dev profile with dev mode off. This record is therefore the only build-time guarantee that Trust hardware carries no auth bypass. There is no dev-mode fallback: the headset's writes sign NIP-98, which works behind the prod nginx since `e7e6b61d8` (owner decision 2026-10-02, Q3).
- **Why:** The source half holds at `95e98ab12`. Both `cargo build --release` lines in `Dockerfile.production` (`:101`, `:164`) use default features: `gpu, ontology, persistence-oxigraph, solid-pod-embed` (`Cargo.toml:254`), with no `dev-auth`. The blocking `dev-auth-release-gate` job is at `.github/workflows/ci.yml:143`. `scripts/launch.sh:165` refuses a `.env.prod` that defines `VISIONCLAW_DEV_MODE`, `SETTINGS_AUTH_BYPASS` or `ALLOW_INSECURE_DEFAULTS`. One clause is open, the one the 2026-09-05 progress note names: no receipt binds an image digest to its feature closure.
- **Next:** During the CY-C fresh-host bring-up, record in one receipt the production image digest, its feature closure and the two exit-2 forbidden-variable probes. The record is then ready to accept. The prod-profile requirements for that host are listed in `docs/TODO-unified.md` ("CY-C: what a fresh Trust host needs on the prod profile").

**Governed changes since `a32abac57`:** `.github/workflows/ci.yml` adds the `prod_ingress` target to the hermetic integration-contract step (host ADR-2119). The `dev-auth-release-gate` job is untouched. In the same commit `scripts/launch.sh` (`:195`) also refuses `DEV_AUTH_LOOPBACK` in `.env.prod`, so its list now matches the release binary's four `FORBIDDEN_DEV_VARS`, in LAN and tunnel ingress alike.

**Decision unaffected.** `verified_commit` moved to `920401379`.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`780eb3edb` (W8v, VisionClaw's own K_broker) inserts eight lines at `src/main.rs:195-202`: `visionclaw-server mint-nostr-key --out <path>` is dispatched first and exits. That path loads no `.env`, reads no environment, binds no listener, and rejects every argument other than `--out`/`--help` with exit 2, so `--allow-skip-auth` cannot ride along. Every path that serves still runs `enforce_release_env_hygiene()` (now `:209`) and `assert_effective_profile_or_exit` (now `:931`) before `HttpServer::new` (`:951`) and `.bind()` (`:1232`). Every `main.rs` citation after `:195` in this record moves down by eight lines. The subcommand is the same in every feature closure, and nothing in it is gated on `dev-auth`. `security_profile.rs`, `ci.yml` and `Dockerfile.production` are unchanged. The decision holds.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/main.rs` builds one shared `MemoryCloudService` before `HttpServer::new` (+7 lines after line 884), adds it as app data (+1 near line 1067) and registers `configure_memory_cloud_routes` under the `/api` scope (+4 after line 1191); later line citations shift by up to +12. No boot assertion, env-hygiene check, profile evaluation, feature gate or bind call changes. **Decision unaffected.** No dev-auth code path is added to release builds. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `src/main.rs` gains a shared `memory_cloud_query_limit` (+4 lines after line 890) and passes it to `configure_memory_cloud_routes(..)` (+2 lines near line 1206); later citations shift by up to +6. Current anchors: `assert_effective_profile_or_exit` call `:942` (block `:937-947`), `HttpServer::new` `:962`, `.bind()` `:1250`. No dev-auth code path is added; the memory cloud explicitly refuses the dev shortcuts. The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/main.rs`: `io::Error::new(Other, ..)` becomes `io::Error::other(..)`; a `let app = ..; app` binding inlined. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/main.rs`: removes the unread `PreReadSocketSettings` construction and its `app_data` registration, and drops dead constructor arguments to `OntologyQueryService` / `OntologyMutationService` (plus earlier lint-only edits since the recorded commit).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`src/main.rs` gains one line, the `on_connect` hook (`:1234`). It is compiled into every build with no `cfg` and contains no auth logic. The dev-auth fences are unchanged: the release `enforce_release_env_hygiene` sits under `#[cfg(not(any(debug_assertions, feature = "dev-auth")))]` (`:117`), the no-op stub under `#[cfg(any(debug_assertions, feature = "dev-auth"))]` (`:167`), and the dev-session-token fence is at `:293` and `:958`. `Dockerfile.production` and `.github/workflows/ci.yml` did not change. No dev bypass reaches release builds. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/main.rs` changes in two hunks only: the RAGFlow start-up match (`:425-446`; an unset `RAGFLOW_API_KEY` is `RAGFlowError::NotConfigured`, logged as one WARN at `:431`, and the service stays `None`) and Step 1 of the data orchestration (`:605-627`; `FileService::initialize_local_storage` takes the corpus source and skips the GitHub markdown mirror for a local corpus, `:606`). Nothing touches release-build dev-auth exclusion (`enforce_release_env_hygiene`, `:117-169`, called at `:209` before any other start-up work; dev-auth cfg gate at `:293`), the boot profile assertion (`assert_effective_profile_or_exit`, `:934-944`, still before the listener binds) or fail-closed behaviour: no line added or removed in `main.rs` reads a security flag, and an absent RAGFlow key leaves chat off, which widens nothing. `Dockerfile.production` and `.github/workflows/ci.yml` are untouched. Decision holds.

## Re-checked at b4a175412 (2026-10-19)

Governed diff `bb76e75bd..b4a175412`: `src/main.rs` (telemetry-logger log guard, new `semantic_service` app data) and `src/config/security_profile.rs` (two doc-comment renames of `parse_visibility_flag`); `Dockerfile.production` and `.github/workflows/ci.yml` unchanged. None touches a dev-auth gate. **Holds.** Fresh anchors, all read in source (no build or test run): release hygiene `src/main.rs:117`, no-op stub `:167`/`:169`, called first at `:209`; dev-auth CORS gate `:293` and `:981`; profile assertion block `:937-955` (call `:950`) before `HttpServer::new` `:970` and `.bind()` `:1259`. `security_profile.rs`: `FORBIDDEN_DEV_VARS` `:59`, `DevAuthFeatureInArtefact` `:275`/`:520`, `assert_effective_profile_or_exit` `:624` (`exit(2)` `:654`). `Dockerfile.production` release builds `:101`, `:164` name no features; `Cargo.toml:274` default features are `gpu, ontology, persistence-oxigraph, solid-pod-embed`; CI job `dev-auth-release-gate` `ci.yml:143` (checks `:185-212`); `scripts/launch.sh:195-198` refuses all four forbidden variables in `.env.prod`. The open clause is unchanged: no receipt binds an image digest to its feature closure.

Re-verified 2026-10-30 at c75004696: `src/main.rs` only gains the Jev client (`visionclaw_jev::hub::global()`, `.with_jev`, `configure_jev_routes` under the same authenticated `/api` scope; `src/handlers/jev_handler.rs` takes `AuthenticatedUser`). The production build exclusion of dev auth is untouched. Anchors at HEAD: `enforce_release_env_hygiene` real body `src/main.rs:118`, dev stub `:169`, call `:209`; `assert_effective_profile_or_exit` call `:952` (import `:949`), `HttpServer::new` `:972`, `.bind` `:1264`, so the assertion still runs before the listener binds. These supersede the older `main.rs` line numbers in this record. The decision holds.

## Re-verified 2026-10-31 at 8775359e3

`.github/workflows/ci.yml` gained one `--test layer_direction` argument on the `rust-cpu` hermetic step (ADR-2005); the `dev-auth-release-gate` job and every Dockerfile check are unchanged. Decision holds; no re-run of this record's own tests.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `8775359e3` are additive: `src/main.rs`: the splat store opened once at boot (fails open, test-covered) plus its `app_data` and `/api/splats` routes; no auth, RBAC, profile or env-hygiene code changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 8775359e3..5c94c3cbd -- <governed path>`.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `src/main.rs` builds the `/api/graph-export` handler once before `HttpServer::new` and sweeps expired shares at start-up. The security-profile boot checks are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `b5200feb4`:
- `src/main.rs` (`57ba04beb`, `f284c2953`, both 2026-11-07, Whelk merge `67de9bd98`): the background sync is handed `app_state.ontology_inference_engine` (`:494`), the ontology-agent services reuse that engine instead of building a fresh `WhelkInferenceEngine` (`:534`), and the query service gains `.with_view_reasoner(app_state.ontology_view_reasoner)` (`:543`, ADR-2184 Q1). Net +1 line after `:543`; nothing before it moves. The dev stub `enforce_release_env_hygiene() {}` is still `src/main.rs:169`.
- `.github/workflows/ci.yml` (`9f2e75fa3`): `push`/`pull_request` gain a `paths:` filter, the concurrency group becomes `${{ github.workflow }}-${{ github.ref }}`, and every job gains `timeout-minutes` (`dev-auth-release-gate` 5, job at `:178`). The gate's assertions are byte-identical and still carry no `continue-on-error`. Every file it reads (`Dockerfile.production`, `Dockerfile.unified`, `scripts/prod-entrypoint.sh`, `scripts/dev-entrypoint.sh`, `scripts/rust-backend-wrapper.sh`) is inside the new filter (`Dockerfile.production`, `Dockerfile.unified`, `scripts/**`), so a change to any gated input still triggers it.

**Decision unaffected; status stays `partial`/`staged`.** Re-run: `git diff b5200feb4..7bd25427e -- <verified_paths>`. Checked by reading that diff; the gate was not re-run locally for this stamp.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The only governed delta removes the CI push-to-main trigger; pull-request and workflow_dispatch definitions remain. The dev-auth-release-gate job is unchanged at `.github/workflows/ci.yml:162`, as are production Dockerfiles and release hygiene code. Repository Actions are currently disabled, so the presence of the job is not evidence that it runs. The binary/image acceptance boundary and proposed/partial/staged status remain.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `.github/workflows/ci.yml` (`d1d3fa0d5`) gates only the advisory `client-quality` job to `workflow_dispatch` (`:254`). `dev-auth-release-gate` (`:162`) is byte-identical, still blocking, and still fires on pull requests; it passed on VisionClaw #44. Production Dockerfiles and release hygiene code are unchanged. The binary/image acceptance boundary and proposed/partial/staged status remain.

## Re-verification — 2026-11-16 (visionclaw-backup workspace member)

Governed-path change: `Cargo.toml` adds the workspace member `crates/visionclaw-backup`
and `Cargo.lock` gains its package entry (it reuses oxigraph 0.4.11 and rusqlite 0.31.0
already locked; rusqlite gains the `backup` feature). The crate has no features and no auth path. No decision in this record
changes. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `src/main.rs` loses the one-shot `ONTOLOGY_BACKUP_DIR` boot checkpoint block and gains a `ontology_checkpoint::spawn` call and a shutdown await; net 14 fewer lines at the block (about `:753`), so nothing before it moves, plus four lines after `server.await`. Anchors now: `init_solid_state().await` `:906`, `spawn_boot_pull` `:913`, `assert_effective_profile_or_exit` import `:945` and call `:948`, `HttpServer::new` `:991`, `.bind()` `:1289`. The file's net change is 10 fewer lines (13 added, 23 removed: 14 fewer at the block, 4 more after `server.await`). Everything before the block (hygiene call `:209`) is unchanged; the owner-less refusal sits after it and moved up by 14 (`RBAC_ALLOW_OWNERLESS_ENV` import `:782` to `:768`). No dev-auth gate is touched. The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `5db8ccf30`: `src/main.rs` drops the unused `EventBus` it handed to `PhysicsService::new` (CD-F1); nothing in this record's boot, profile or auth path moved. Re-run: `git diff 5db8ccf30..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-12-20 (`6a498d9a7`)

`src/main.rs` changed only in how the briefing service's Management API client is built: with `MANAGEMENT_API_HOST` unset it is an explicit disabled client instead of one aimed at the retired `agentic-workstation` host (`6a498d9a7`). The security-profile, dev-mode and boot-assertion code this record governs is untouched. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s). Nothing about the dev-auth feature or the release artefact changes. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` changed only by a three-line comment in `91313d934` (the nostrconnect start and status routes keep the 30 s default timeout).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` (`c1a28e949`): `signed_decision::startup_check_or_exit` (the approver-roster and agent-only sign-off check) moved from after the application state to straight after environment validation and logging, so a refused start touches no store or device; `tests/startup_refusals.rs` runs the binary to show it. Nothing else in the file changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `src/config/security_profile.rs` (`df0b05275`): a production artefact (release without `dev-auth`) is still production first in the new `determine_production`; `BuildIdentity` and the assertion are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `2d60c56ee..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `src/main.rs`: the briefing service, the bead publisher and their route registration are gone (ADR-2085), and one comment changed.

The security profile, the boot assertions and the flag handling are untouched. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `src/main.rs` no longer lists the `/api` routes: the same registrations, in the same order and inside the same `PublicDemoGuard` and `RbacGate`, are in `src/api_routes.rs`, less the two MCP relay routes, which are deleted. It also reads the XR room settings (`PresenceRoomSettings::from_env`) when it builds the presence state. The dev-auth exclusion is untouched. What this record states still holds; it stays proposed. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/main.rs`: the `/api` route table moved to `src/api_routes.rs` unchanged except that the retired briefing routes are gone, and presence rooms take their settings from the environment. The start-up checks, security headers and gate order are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/main.rs` gains the `SignedBody` middleware, innermost on the application (ADR-2002, 2026-12-22), and the routes outside `/api` move from it to `api_routes::configure_root` without change. The build features and the boot self-test are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`main.rs`: a lock on the data directory is taken after the profile and decision-settings checks, and the route table is mounted with one call. The checks this record governs, and their order, are unchanged. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/config/security_profile.rs`: formatting only; comments only.
- `src/main.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/main.rs`: start-up claims the pod store as well as the data directory, and the binary has two commands, `fold-respelt-keys` and `root-access-rule`, which run before the server starts and only print unless given `--apply`; any other first word that is not a flag is refused with exit code 2. Neither command signs anybody in, and the `dev-auth` feature is untouched.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `src/main.rs` no longer loads an ontology graph that it threw away, and no longer registers `SemanticService`. The `dev-auth` feature and the hygiene stub are untouched. **The decision holds.**

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The `dev-auth` feature and the hygiene stub are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

`security_profile.rs` gains one flag and a list of accepted values (ADR-2245). The release build check is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The `dev-auth` feature and the hygiene stub are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`main.rs` passes the role store to the presence rooms' admission rule, one added argument (ADR-2236). The start-up refusal of development sign-in is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`main.rs` gives the presence rooms a way to ask who may see a node: one more field where their state is built. The release checks and the `dev-auth` feature are untouched.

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

The merge joins two sides that were each verified above. In `src/main.rs` this branch removes the graph seed from the mirror and `OntologyMutationService`; main tells the sync service where the mirror lies. The hygiene checks are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`main.rs`: the start-up seed from the markdown mirror and the service nothing called are gone; the server still says it is degraded if its store cannot be read. Nothing about the authentication of a build changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 3 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

27 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- No build step inspects the binary. The hosted check reads Dockerfiles and scripts only (ADR-2086); the tests of a release build are run by hand. (VC-CHECKS-PROMISED-NOT-RUN)
- So a wrong binary could be built and published. It would refuse to serve (`security_profile.rs:627`, `:764`). (VC-CHECKS-PROMISED-NOT-RUN)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Acceptance condition of 2026-09-04: bind image digest, source, feature closure and effective profile to a receipt; exercise REST and WebSocket paths

**Holds**

- Production and release images are compiled without the dev-auth feature; the build line carries only production features (`Cargo.toml:260`, `scripts/prod-entrypoint.sh:9`)
- In a build without dev-auth or debug assertions the real hygiene abort is compiled in and runs first (`src/main.rs:103-146`, `src/utils/auth.rs:309`)
- The dev image is exempt and keeps dev-auth (`scripts/rust-backend-wrapper.sh:42`, `Cargo.toml:309`)

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`main.rs` puts one more filter on the log (`log_filter.rs`), which only takes lines away. No feature is added or read.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/main.rs` adds one filter to the log and nothing else. The `dev-auth` feature and the real check in a build without it did not change. The two differences recorded on 2026-12-26 (no build step inspects the binary) stand. The other clauses hold as recorded.

## Re-verified, 2026-12-26 at `530709ae7`

`main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. No feature is added or read.

**Not checked clause by clause.** Checked by reading the diff against the decision.
