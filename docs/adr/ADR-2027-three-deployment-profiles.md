---
id: ADR-2027
title: Three named deployment profiles, with the shipped compose booting demo-open
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 530709ae76e8990342f58e0067a5c5d7692399cc
verified_paths: [src/config/security_profile.rs, src/middleware/rbac_gate.rs, src/main.rs, src/services/role_store.rs, src/handlers/socket_flow_handler/position_updates.rs, docker-compose.unified.yml]
owner: jjohare
review_trigger: adding a fourth profile, machine-selecting a profile at boot, or changing a compose security default
repo: visionclaw
domain: SECURITY-profiles
lineage: legacy ADR-142 (RBAC lattice + flag surface), ADR-011 (auth-enforcement exceptions the profiles honour)
---

# ADR-2027 — Three named deployment profiles, with the shipped compose booting demo-open

Deployment review, 2026-11-16: the merged checkpoint task changes only backup
lifecycle in `main.rs`; checkpoint and legacy Solid persistence mounts do not
change the six security-profile flags or their defaults. Existing partial/live
status is retained; no new authority branch is included in this rollout.

## Context

The fail-closed flag surface (ADR-2026) is composable, so the space of legal
security postures is large. Left unnamed, each deployment invents its own flag
soup and no one can say whether a given combination is supported. The estate
needs a small, ratified set of postures. The shipped `docker-compose.unified.yml`
must also preserve the legacy single-operator experience (anonymous graph reads,
owner-less boot) without reintroducing an open code default. ADR-142 defined the
RBAC lattice and flags; ADR-011 defined the auth exceptions each profile honours.

## Decision

Security posture is exactly three ratified profiles — **demo-open**,
**single-tenant**, **multi-user-locked** — each an exact flag set, with any flag
left unlisted taking its fail-closed code default (ADR-2026). The six composable
flags are `RBAC_PUBLIC_READS` (`rbac_gate.rs`), `RBAC_ALLOW_OWNERLESS`
(`main.rs`), `RBAC_OWNER_PUBKEY` (`main.rs`), `RBAC_DEFAULT_ROLE`
(`role_store.rs`, added 2026-08-31 — the multi-user-locked profile sets `viewer`
so unknown signers cannot write), `PUBKEY_VISIBILITY_FILTER`
(`position_updates.rs`) and `RBAC_GATE_MODE` (`rbac_gate.rs`). *(Corrected
2026-09-05 from "four": the profile table always carried six rows, and
`PROFILE_FLAGS` at `src/config/security_profile.rs:73` is `[&str; 6]`.)*
`docker-compose.unified.yml` realises demo-open by inverting two fail-closed code
defaults (`RBAC_PUBLIC_READS:-1`, `RBAC_ALLOW_OWNERLESS:-1`). Any combination
outside the three profiles is unsupported. This forecloses ad-hoc flag mixes
being treated as legitimate deployments.

## Consequences

- A reviewer can classify any deployment by matching its env to one of three
  named rows in `docs/SECURITY-profiles.md`; a mismatch is a defect, not a
  variant.
- The shipped compose is deliberately the *least* locked profile (demo-open);
  operators moving to production must switch profiles, not merely tweak a flag.
- ~~Profiles are documented prose, **not** machine-selected — nothing at boot
  asserts the running env matches a named profile, so drift is possible until a
  selector lands (hence `implementation_status: partial`, `activation: staged`).~~
  **Superseded 2026-09-05:** the selector landed and is committed
  (`src/config/security_profile.rs`, `ac3e12dd1`), asserted at
  `src/main.rs:873` before the listener binds. `activation_status` is now `live`;
  `implementation_status` stays `partial` because the shipped compose still
  declares no profile — see the re-verification below.
- The editor-default facet is owned by ADR-2010 and the report-mode dated-ack by
  ADR-2012 (both cross-ref), not re-decided here.

## Verification

Re-checked at `e0f8cd896`: the three composable flags read fail-closed at
`src/middleware/rbac_gate.rs:121-128`, `src/main.rs:717-739`, and
`src/handlers/socket_flow_handler/position_updates.rs:34-42`
(`parse_visibility_flag` defaults ON). `docker-compose.unified.yml` inverts two of
them for demo-open: `RBAC_PUBLIC_READS: "${RBAC_PUBLIC_READS:-1}"` and
`RBAC_ALLOW_OWNERLESS: "${RBAC_ALLOW_OWNERLESS:-1}"` (against code defaults of
`false`), with `PUBKEY_VISIBILITY_FILTER:-1` matching the code default. No
boot-time profile selector exists (grep) — profiles are documentation, confirming
the partial/staged statuses.

### Re-verification 2026-09-05 (ADR-2087)

Verification ran on the **uncommitted working tree** above SHA
`b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`; `verified_paths` is emptied because
the tree is uncommitted and the staleness gate cannot bind paths to a commit that
does not yet contain them. Both must be restored at the landing commit.

Every claim above re-confirmed against the current tree, with line numbers
refreshed where they had drifted:

- `public_reads_enabled()` at `src/middleware/rbac_gate.rs:122`, ending
  `.unwrap_or(false)` at `:128` — fail-closed, with the rationale comment at
  `:116-121`.
- Owner-less boot refusal at `src/main.rs:732-752` (`RBAC_ALLOW_OWNERLESS_ENV`
  read at `:732`; `FATAL` / `PermissionDenied` at `:746-752`).
- `parse_visibility_flag` at
  `src/handlers/socket_flow_handler/position_updates.rs:34`, defaulting ON, env
  const at `:26`.
- `RBAC_DEFAULT_ROLE_ENV` at `src/services/role_store.rs:41`, `parse_default_role`
  at `:195`, failing closed to `viewer` at `:204`.
- The demo-open inversions are now at `docker-compose.unified.yml:93-94`
  (they were cited as `:78-86` in prose elsewhere), with
  `RBAC_DEFAULT_ROLE:-editor` at `:101` and `PUBKEY_VISIBILITY_FILTER:-1` at
  `:107`.
- At the time of that grep there was **no** boot-time profile selector:
  `grep -rn 'demo-open\|single-tenant\|multi-user-locked' src/ --include=*.rs`
  returned nothing.

### Superseded within the same day — the selector landed

The statement immediately above is **no longer true of the working tree** and is
retained to date the transition honestly. `src/config/security_profile.rs`
(1038 lines) implements the selector, and `src/main.rs:868-878` calls
`assert_effective_profile_or_exit` at `:873` — before `HttpServer::new` (`:893`)
and `.bind()` (`:1146`), logging a boot receipt at `:879-883`. Drawn in
VC-09.4 / VC-09.5 / VC-09.6.

**Provenance and commit state matter here, so state them plainly.** The file is
**untracked** (`git status` → `??`, mtime 2026-09-05 13:10) and the call site is
**not in HEAD** (`git show HEAD:src/main.rs | grep -c assert_effective_profile_or_exit`
→ `0`). It is an uncommitted working-tree addition whose author is not
established — it is *not* the product of this remediation pass, and my earlier
grep returning nothing was correct at the time it ran.

Consequently **ADR-2038 should stay `proposed` until the implementation is
committed.** Recording a `verified_commit` now would point at
`b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`, which contains neither the file nor
the call site, so anyone re-verifying from a clean checkout would reproduce the
original "no selector exists" result and conclude the record was wrong. That is
the staleness failure the gate exists to catch, inverted. Either commit the
implementation and move the record with the landing SHA, or hold it `proposed`
with a note that an uncommitted implementation exists at those paths.

**Two corrections to this ADR's own Decision text follow from the
implementation:**

1. **"The four composable flags" is wrong — there are six.**
   `PROFILE_FLAGS` (`src/config/security_profile.rs:68`) is `[&str; 6]`:
   `RBAC_PUBLIC_READS`, `RBAC_ALLOW_OWNERLESS`, `RBAC_OWNER_PUBKEY`,
   `RBAC_DEFAULT_ROLE`, `PUBKEY_VISIBILITY_FILTER`, `RBAC_GATE_MODE`. This ADR's
   original four omitted `RBAC_OWNER_PUBKEY` and `RBAC_GATE_MODE`, both of which
   the profile table has always carried as rows. The doc comment at `:67` still
   reads "The four composable security flags ADR-2027 names" — it is faithfully
   echoing this ADR's stale count, so the root correction belongs here, not
   there.
2. **`implementation_status` and `activation_status` are no longer accurate at
   `partial`/`staged`** for the machine-selection facet. The queen should move
   this record and ADR-2038 together once the landing commit exists.

**What remains genuinely open** (reported by vc-core, not re-verified by me):
the ADR-2003 illegal pair `RBAC_PUBLIC_READS=1` + `PUBKEY_VISIBILITY_FILTER=0`
is caught only *indirectly* — it matches no named profile, so it raises
`ProfileDrift` when a profile is **declared** but merely classifies as `Unnamed`
when none is. There is no rule keyed on that pair, and an `Unnamed` classification
is not by itself fatal, so a production deployment declaring no profile and
landing on an unnamed combination still binds. ADR-2038's "a production selector
defaults to multi-user-locked" is therefore **not** implemented as a default —
there is no implicit profile.

## Closeout extension — 2026-09-04

CP-01/04/08. Owner remains jjohare with authentication/release maintainers. Partial/staged remains appropriate. Current compose explicitly defaults public reads and ownerless boot on, the unassigned role to Editor and visibility filtering on. These are source defaults, not an observed running profile. Four named settings do not capture every authority-changing mechanism: report mode, build features, full bypass, public prefixes and legacy power-user fallback need explicit profile treatment.

**Acceptance condition:** Define the effective profile across feature set, all bypass/report controls, role fallbacks, peer/proxy handling and public route exceptions. Test missing versus zero-valued variables, report-mode construction/date rollover/restart, ownerless/error paths and production artefact promotion. Bind configuration and binary identity to the same pre-listener acceptance receipt. Reopen on any security-relevant setting, build feature, route exception or fallback. See the [profile review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#profile-claims-and-effective-policy) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/security-profile-snapshot.json). The prior nine helper cases retain matching source hashes; no new live profile or network test ran.

## Acceptance progress — 2026-09-05

**Implemented.** The consequence this record recorded — "profiles are documented
prose, **not** machine-selected; nothing at boot asserts the running env matches
a named profile, so drift is possible until a selector lands" — now has its
selector. `src/config/security_profile.rs` encodes the three ratified profiles
and their exact flag sets from `docs/SECURITY-profiles.md`:

* `VISIONCLAW_SECURITY_PROFILE` declares the intended profile. Every flag that
  does not match is reported as `ProfileDrift`, and drift is fatal in a
  production artefact.
* When undeclared, the observed flags are **classified** against the three
  profiles and the result appears in the boot receipt; an unrecognised
  combination is reported as `<unnamed>`, which this record calls unsupported.
* `RBAC_GATE_MODE` unset satisfies `enforce` (the code default), and a
  whitespace-only flag value is treated as unset, matching compose's
  `${VAR:-default}` interpolation.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed, including a test that constructs each ratified profile from
its own declaration and asserts it classifies as itself with no findings, and
one asserting that **all five** drifted flags in a mis-declared
`multi-user-locked` environment are reported, not just the first.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** The shipped `docker-compose.unified.yml` does not yet set
`VISIONCLAW_SECURITY_PROFILE`, so the deployed stack is classified rather than
asserted. Declaring it is a compose change with a deployment consequence and was
left for the owner.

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

**The 2026-09-05 "provenance and commit state" caveat above is now discharged.**
That section held this record and ADR-2038 open because
`src/config/security_profile.rs` was an *untracked* working-tree file whose call
site was absent from `HEAD`. It has since been committed:
`git log --oneline -1 -- src/config/security_profile.rs` → **`ac3e12dd1`**
(*feat(security): explicit runtime security profile + RBAC gate updates*), and
`git ls-tree HEAD src/config/security_profile.rs` returns the blob. A clean
checkout of `b0bc275f6` now reproduces the selector, so `verified_paths` is
restored (with `src/config/security_profile.rs` added) and the record is bound to
the landing SHA.

**Governed changes since `b00c28a0d`:** `src/main.rs` (boot assertion added),
`src/middleware/rbac_gate.rs` (+12/-11 report-mode de-duplication) and
`src/services/role_store.rs` (+596/-38). `position_updates.rs` and
`docker-compose.unified.yml` are unchanged.

**Flag surface re-confirmed at HEAD:**

- `public_reads_enabled()` `.unwrap_or(false)` at
  `src/middleware/rbac_gate.rs:122-129`.
- Owner-less refusal at `src/main.rs:732-752`.
- `parse_visibility_flag` at
  `src/handlers/socket_flow_handler/position_updates.rs:34`, env const at `:26`,
  still defaulting **ON**; read once and memoised at `:58`.
- `parse_default_role` at `src/services/role_store.rs:195-211`, failing closed to
  `Viewer` at `:207`.
- `docker-compose.unified.yml` still realises demo-open by inverting two
  fail-closed defaults: `RBAC_PUBLIC_READS: "${RBAC_PUBLIC_READS:-1}"` at `:93`
  and `RBAC_ALLOW_OWNERLESS: "${RBAC_ALLOW_OWNERLESS:-1}"` at `:94`, with
  `RBAC_OWNER_PUBKEY` at `:95`, `RBAC_DEFAULT_ROLE:-editor` at `:101` and
  `PUBKEY_VISIBILITY_FILTER:-1` at `:107`.

**Status change, made honestly.** `activation_status` moves `staged` → `live`:
`assert_effective_profile_or_exit` is called unconditionally at
`src/main.rs:868-878` (the call at `:873`), ahead of `HttpServer::new` (`:893`)
and `.bind()` (`:1174`), and its result is logged as a boot receipt at
`:879-883`. `implementation_status` stays **`partial`**, and the two reasons are
still verifiable at HEAD:

1. `grep -n VISIONCLAW_SECURITY_PROFILE docker-compose.unified.yml` returns
   **nothing** — the shipped stack is *classified*, not *asserted*, so
   `ProfileDrift` (which only fires against a declared profile) cannot protect
   it.
2. There is still no rule keyed on the ADR-2003 illegal pair; an undeclared
   deployment landing on an unnamed combination classifies as `<unnamed>`, which
   is not by itself fatal.

**Commands run:** `git ls-tree HEAD src/config/security_profile.rs`;
`git log --oneline -1 -- src/config/security_profile.rs`; `git diff --stat
b00c28a0d..HEAD -- <verified_paths>`; `grep -n PROFILE_FLAGS
src/config/security_profile.rs`; `awk` dump of `src/main.rs:856-896`; `grep -n`
over `docker-compose.unified.yml` for the six flags plus
`VISIONCLAW_SECURITY_PROFILE`; `cargo test --lib --no-default-features
security_profile` → **37 passed, 0 failed** (1230 filtered out).

**Flagged for the queen — since actioned.** ADR-2038 was still
`decision_status: proposed` with `verified_paths: []`, on the reasoning quoted
above: that its implementation was uncommitted. That reasoning stopped holding
once `ac3e12dd1` committed `src/config/security_profile.rs`. On the queen's
decision it is now `accepted`, bound to `b0bc275f6` with
`verified_paths: [src/config/security_profile.rs, src/main.rs]`, and its
staleness gate is armed. Its `activation_status` is `live` (the assertion runs
before the listener binds) and its `implementation_status` was **downgraded**
`complete` → `partial`, because the "production selector defaults to
multi-user-locked" clause in its Decision is still unimplemented — the same gap
this record's "What remains genuinely open" paragraph describes.

## Source closeout verification — 2026-09-07

Missing declared profile and unnamed effective flag sets now produce findings and prevent non-debug listener binding. Compose forwards intent without inventing a default; security documentation records migration. Named flag tables remain unchanged. Explicit intent is stricter than the original implicit production-selector proposal; no operator profile is selected by this audit.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed changes since `1ad881cab`:** `src/main.rs` +11/-5 (the panic-hook
payload downcast, diagnostics only) and `docker-compose.unified.yml` +6/-3 (the
dev service's `VISIONCLAW_DEV_MODE` default `:-0` → `:-1`, ADR-2108, with the
comment block updated to say so). `src/config/security_profile.rs`,
`src/middleware/rbac_gate.rs`, `src/services/role_store.rs` and
`src/handlers/socket_flow_handler/position_updates.rs` are unchanged.

**Decision unaffected.** The three profiles and their boundaries are untouched.
The compose change arms an existing dev-only bypass by default in the `dev`
service alone: it is not in the `*common-environment` anchor, not in the
production service, the codepath is `#[cfg]`-stripped in release, and a release
binary still refuses to boot on the mere presence of the variable.

**Citation note.** As for ADR-2026, `main.rs` citations after line 170 have
moved down by six lines. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `997440cd0`:** `src/main.rs` — the ADR-2114 `CorpusSource` wiring only; `docker-compose.unified.yml` — the ADR-2114 `CORPUS_SOURCE`/`VAULT_*` environment and read-only vault mount. The four other governed paths are unchanged.

**Decision unaffected.** No compose security default moved: `VISIONCLAW_DEV_MODE`, the `RBAC_*` flags and the profile selection are as before; the additions are ingest configuration. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-09-22 at 853c4a069 (Sovereign Corpus landing)

**Governed changes since `a32abac57`:** `src/handlers/socket_flow_handler/position_updates.rs`: a doc comment now names the vault frontmatter `public: true` key instead of the Logseq `public:: true` tag. **Decision unaffected.** No profile, flag or gate changed; behaviour identical. `verified_commit` moved to the landing commit. Gates at that commit: vault 294 + vault-core 111 + golden parity 15/15; server lib 1,444; corpus_local_sync 4, vault_gate_test 18, jsonld_validator_test 3; client tsc clean; fmt and clippy -D warnings clean on the crates.

**Governed changes since `b39b1a626`:** `docker-compose.unified.yml` moved the `cloudflared` service from the `production`/`prod` profiles to its own `tunnel` profile (host ADR-2119).

**Decision unaffected.** No compose security default moved: `VISIONCLAW_DEV_MODE`, the `RBAC_*` flags and the profile selection are as before; the change is ingress, not security posture. `verified_commit` moved to `920401379`.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`780eb3edb` (W8v, VisionClaw's own K_broker) inserts eight lines at `src/main.rs:195-202`: `visionclaw-server mint-nostr-key --out <path>` is dispatched first and exits. That path loads no `.env`, reads no environment, binds no listener, and rejects every argument other than `--out`/`--help` with exit 2, so `--allow-skip-auth` cannot ride along. Every path that serves still runs `enforce_release_env_hygiene()` (now `:209`) and `assert_effective_profile_or_exit` (now `:931`) before `HttpServer::new` (`:951`) and `.bind()` (`:1232`). Every `main.rs` citation after `:195` in this record moves down by eight lines. No profile flag, selector or compose service changed. The decision holds.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `docker-compose.unified.yml` adds `RUVECTOR_PG_CONNINFO` (empty default) and five `MEMORY_CLOUD_*` variables to the `visionclaw` and `visionclaw-production` environment blocks, after `FORUM_RELAY_URL`; no other key, profile, port, volume or build argument changes. `src/main.rs` builds one shared `MemoryCloudService` before `HttpServer::new` (+7 lines after line 884), adds it as app data (+1 near line 1067) and registers `configure_memory_cloud_routes` under the `/api` scope (+4 after line 1191); later line citations shift by up to +12. No boot assertion, env-hygiene check, profile evaluation, feature gate or bind call changes. **Decision unaffected.** The three profiles and their flag sets are unchanged; the new private reads require `PowerUser` under every profile, including `demo-open`. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `docker-compose.unified.yml` adds `MEMORY_CLOUD_QUERY_PER_MINUTE: ${MEMORY_CLOUD_QUERY_PER_MINUTE:-30}` to the visionclaw (after line 135) and visionclaw-production (after line 253) environment blocks; nothing else changes. `src/main.rs` gains a shared `memory_cloud_query_limit` (+4 lines after line 890) and passes it to `configure_memory_cloud_routes(..)` (+2 lines near line 1206); later citations shift by up to +6. Current anchors: `assert_effective_profile_or_exit` call `:942` (block `:937-947`), `HttpServer::new` `:962`, `.bind()` `:1250`. No profile flag changes. Each named profile now pins `MEMORY_CLOUD_EXCLUDE_NAMESPACES` ⊇ `personal-context` (SECURITY-profiles 0.1.3). The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/handlers/socket_flow_handler/position_updates.rs`: the V3 encoder call passes `NodeClassIds::default()`; a percentage uses `checked_div`; `unwrap_or_default`; `src/main.rs`: `io::Error::new(Other, ..)` becomes `io::Error::other(..)`; a `let app = ..; app` binding inlined; `src/services/role_store.rs`: the never-constructed `TxOutcome::NoOp` variant deleted. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/handlers/socket_flow_handler/position_updates.rs`: drops an inert `None` argument to `fetch_hive_mind_agents`.
- `src/main.rs`: removes the unread `PreReadSocketSettings` construction and its `app_data` registration, and drops dead constructor arguments to `OntologyQueryService` / `OntologyMutationService` (plus earlier lint-only edits since the recorded commit).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 at a9d587976 (dev inputs, compose-hash label)

**Governed change (a9d587976, ADR-2008 amendment):** `docker-compose.unified.yml`: the dev `visionclaw` service's six single-file bind mounts (`Cargo.toml`, `Cargo.lock`, `build.rs`, `client/index.html`, `client/vite.config.ts`, `client/tsconfig.json`) are replaced by one read-only directory bind of the gitignored `.dev-inputs/` at `/app/.dev-inputs` (`create_host_path: false`), and both `visionclaw` and `visionclaw-production` gain the label `visionclaw.compose-hash: ${VISIONCLAW_COMPOSE_HASH:-}`. No environment key, profile, port, network or build argument changes. Prod behaviour change: `launch.sh up prod` now recreates a running prod container whose label differs from its resolved config, where it used to leave a compose change unapplied. The RBAC and visibility flags this record ratifies are untouched. **Still holds.**

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`src/main.rs` changes by one line only: the `on_connect` fd-capture hook (`:1234`). It sets no profile and reads no flag. In `position_updates.rs` two unused imports were removed (anchors shift by −2: env const `:24`, `parse_visibility_flag` `:32`, still default-ON). `handle_subscribe_position_updates` (`:596`) now sends one snapshot instead of running a self-re-subscribing loop, and the confirmation reports `"mode": "push"` (`:660`). That snapshot still applies the ADR-060 drop set before encoding (`:705-706`), and an anonymous session still fails closed to public-only. No profile flag, default or gate changed. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-08 at bb76e75bd (fix/startup-errors)

`src/main.rs` changes in two hunks only: the RAGFlow start-up match (`:425-446`; an unset `RAGFLOW_API_KEY` is `RAGFlowError::NotConfigured`, logged as one WARN at `:431`, and the service stays `None`) and Step 1 of the data orchestration (`:605-627`; `FileService::initialize_local_storage` takes the corpus source and skips the GitHub markdown mirror for a local corpus, `:606`). No profile, profile default or compose security default changes (`docker-compose.unified.yml` is untouched); the profile is still asserted at `:934-944`. Nothing touches release-build dev-auth exclusion (`enforce_release_env_hygiene`, `:117-169`, called at `:209` before any other start-up work; dev-auth cfg gate at `:293`), the boot profile assertion (`assert_effective_profile_or_exit`, `:934-944`, still before the listener binds) or fail-closed behaviour: no line added or removed in `main.rs` reads a security flag, and an absent RAGFlow key leaves chat off, which widens nothing. Decision holds.

## Re-verification — 2026-10-08 at 67086c29e

`docker-compose.unified.yml` changed only in the memory-cloud sample default
(`MEMORY_CLOUD_SAMPLE` 6000 → 30000, ADR-2133 amendment; `docker-compose.unified.yml:136`, `:275`). Nothing
this decision governs moved, so it holds as written.

## Amendment — 2026-10-19: `PUBKEY_VISIBILITY_FILTER` is read in the domain crate, not `position_updates.rs`

**What changed.** The decision (three profiles, six flags, compose booting demo-open) holds. One flag's home moved: `parse_visibility_flag`, `PUBKEY_VISIBILITY_FILTER_ENV` and the memoised reader `filter_enabled()` now live in `crates/visionclaw-domain/src/utils/visibility_filter.rs:23-43` (default ON; only `0`/`false`/`off`/`no` disable; unset or unrecognised stays ON). The per-client position streaming rewrite (ADR-2141) removed the old broadcast machinery from `src/handlers/socket_flow_handler/position_updates.rs`, and every position path (connect sync, snapshot request and the live stream) now consults the one function (`src/actors/client_coordinator_actor.rs:407,433`). Read the flag-to-file mapping above as `PUBKEY_VISIBILITY_FILTER` (`visibility_filter.rs`). `src/config/security_profile.rs:445,547` was updated to name the new location in its mirror comments; its behaviour is unchanged.

**Evidence at b4a175412.** `PROFILE_FLAGS: [&str; 6]` `src/config/security_profile.rs:72`; `public_reads_enabled` `src/middleware/rbac_gate.rs:135-141`; owner-less refusal `src/main.rs:795-818`; `RBAC_DEFAULT_ROLE_ENV` `src/services/role_store.rs:41`, `parse_default_role` `:195`; `assert_effective_profile_or_exit` call `src/main.rs:950` before `HttpServer::new` `:970` and `.bind()` `:1259`. `docker-compose.unified.yml` still realises demo-open: `RBAC_PUBLIC_READS:-1` `:111`, `RBAC_ALLOW_OWNERLESS:-1` `:112`, `RBAC_OWNER_PUBKEY` `:113`, `RBAC_DEFAULT_ROLE:-editor` `:119`, `PUBKEY_VISIBILITY_FILTER:-1` `:125`; no `VISIONCLAW_SECURITY_PROFILE` is declared (so `implementation_status: partial` stands). The other governed change in range (the `rbac_gate.rs` routed-path hardening) only tightens classification.

**Governing doc:** `docs/SECURITY-profiles.md`, flag-matrix and divergences anchors refreshed (`rbac_gate.rs:135-141`, `main.rs:795-818`, compose `:111-125`, profile assertion `:950/:970/:1259`), the `PUBKEY_VISIBILITY_FILTER` source repointed to `visibility_filter.rs`, and the stale `position_updates.rs` entry removed from its `sources`.

Re-verified 2026-10-30 at c75004696: `src/main.rs` only gains the Jev client wiring (`jev_client`, `configure_jev_routes` inside the existing authenticated `/api` scope) and `docker-compose.unified.yml` gains the System One block; neither alters a profile flag. Anchors at HEAD: the demo-open inversions are `RBAC_PUBLIC_READS` `docker-compose.unified.yml:132`, `RBAC_ALLOW_OWNERLESS` `:133`, `RBAC_OWNER_PUBKEY` `:134`, `RBAC_DEFAULT_ROLE:-editor` `:140`, `PUBKEY_VISIBILITY_FILTER:-1` `:146`; `src/main.rs` reads `RBAC_ALLOW_OWNERLESS_ENV` at `:797` with the FATAL refusals at `:811`, `:821`, and calls `assert_effective_profile_or_exit` at `:952` before `HttpServer::new` (`:972`). The decision holds.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` deletes the `requestSwarmTelemetry` handler from `socket_flow_handler/position_updates.rs`. That handler was a fourth agent position source, and agents now reach clients only as `0x23` frames (ADR-2142 amendment). Profile selection and the demo-open boot are untouched. The decision holds unchanged. One route-exception change sits outside this record's governed paths and is recorded here for the profile inventory: `POST /api/bots/mock-agents` (`bots_visualization_handler.rs`) now takes `AuthenticatedUser`, as its sibling `POST /api/bots/data` already did. It was anonymous before. Dev builds still pass via the compile-gated dev bypass (`auth_extractor.rs:21`). No script or client calls it.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `15acb9219` are additive: `src/main.rs`: the splat store opened once at boot (fails open, test-covered) plus its `app_data` and `/api/splats` routes; no auth, RBAC, profile or env-hygiene code changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 15acb9219..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `src/handlers/socket_flow_handler/position_updates.rs` (`6b811f7a1`): a blank line is removed and the holder is now passed into `NodeInteractionMessage`. No profile table, flag, RBAC gate or compose default is touched. **Decision unaffected.**

Re-run: `git diff 5c94c3cbd..81e711267 -- src/config/security_profile.rs src/middleware/rbac_gate.rs src/main.rs src/services/role_store.rs src/handlers/socket_flow_handler/position_updates.rs docker-compose.unified.yml`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `src/main.rs` builds the `/api/graph-export` handler once before `HttpServer::new` and sweeps expired shares at start-up. Security-profile selection and the RBAC gate are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `b5200feb4`: `src/main.rs` (`57ba04beb`, `f284c2953`, both 2026-11-07, Whelk merge `67de9bd98`): the background sync is handed `app_state.ontology_inference_engine` (`:494`), the ontology-agent services reuse that engine instead of building a fresh `WhelkInferenceEngine` (`:534`), and the query service gains `.with_view_reasoner(app_state.ontology_view_reasoner)` (`:543`, ADR-2184 Q1). Net +1 line after `:543`; nothing before it moves. No profile table, flag, RBAC gate or compose default is touched. Current anchors: owner-less refusal `src/main.rs:793-822`; `assert_effective_profile_or_exit` called at `:962`, ahead of `HttpServer::new` (`:1005`) and `.bind()` (`:1303`), boot receipt logged at `:968-972`. **Decision and `partial` status unaffected.** Re-run: `git diff b5200feb4..7bd25427e -- <verified_paths>`. Checked by reading that diff and the anchors at HEAD; no test was re-run for this stamp.

Re-verified 2026-11-16 at 9450923f9: the only change to this record's governed paths since its previous stamp is the cloud-judge default (`*_JEV_ALLOW_CLOUD` 1 to 0, ADR-2148 owner ruling) in `docker-compose.unified.yml` and `env.example`. This record makes no claim about that setting, so its decision and evidence are unaffected.

## Scoped source review — 2026-11-16 (local ontology feed)

Reviewed the governed-path delta through `a45077526e9bad84163ccd0883c2fd1ff8a9378a`. `docker-compose.unified.yml` gains one environment default on the dev service, `ONTOLOGY_PULL_URL: "${ONTOLOGY_PULL_URL:-file:///vault/.ontology-release/current}"` (`:134`), with its comment (ADR-2106 amendment 2026-11-16). No service, profile, port, mount, build target or image changes. `PROFILE_FLAGS` and the profile mapping are untouched. Decision intact.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `src/main.rs` loses the one-shot `ONTOLOGY_BACKUP_DIR` boot checkpoint block and gains a `ontology_checkpoint::spawn` call and a shutdown await; net 14 fewer lines at the block (about `:753`), so nothing before it moves, plus four lines after `server.await`. Anchors now: `init_solid_state().await` `:906`, `spawn_boot_pull` `:913`, `assert_effective_profile_or_exit` import `:945` and call `:948`, `HttpServer::new` `:991`, `.bind()` `:1289`. The file's net change is 10 fewer lines (13 added, 23 removed: 14 fewer at the block, 4 more after `server.await`). Everything before the block (hygiene call `:209`) is unchanged; the owner-less refusal sits after it and moved up by 14 (`RBAC_ALLOW_OWNERLESS_ENV` import `:782` to `:768`). No profile flag, selector or compose service changed. The decision holds. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

Re-verified 2026-11-17 at c143ef890: `docker-compose.unified.yml` dev service: `VISIONCLAW_DEV_MODE` default `:-0` and dev ports bound to `${VISIONCLAW_BIND:-127.0.0.1}`; the RBAC flag defaults this record cites are untouched; this record makes no claim about it.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff c143ef890..b188b0397 -- src/services/role_store.rs`. 14 lines changed, all `Connection::call` closures gaining `-> rusqlite::Result<_>` for the `rusqlite` 0.43 / `tokio-rusqlite` 0.10 upgrade. No profile flag, selector, owner-less refusal or compose default is touched, so the three-profile table is unchanged. Decision holds.

## Re-verification — 2026-11-21 (`745a46f12`)

Governed-path change since `b188b0397`: `src/main.rs` drops the unused `EventBus` it handed to `PhysicsService::new` (CD-F1); nothing in this record's boot, profile or auth path moved. Re-run: `git diff b188b0397..745a46f12 -- <verified_paths>`. **Decision unaffected.**

## Re-verification — 2026-12-20 (`94038d579`)

**Re-verified 2026-12-20 at `94038d579`.** `git diff 745a46f12..a33927b16 -- docker-compose.unified.yml` (commits `fbb46da25`, `e067fac18`). The compose changes are: removal of the dev service's `agentbox/schema` bind mount (ten lines, which shifts every later anchor up by ten), the `loom` port now bound to `${LOOM_BIND:-127.0.0.1}`, and the `codescape` estate scene repointed from `agentbox` to `stratum-extensions`. No security-profile flag or default moved. Anchors at `a33927b16`: demo-open inversions `RBAC_PUBLIC_READS:-1` `docker-compose.unified.yml:150`, `RBAC_ALLOW_OWNERLESS:-1` `:151`, `RBAC_OWNER_PUBKEY` `:152`, `RBAC_DEFAULT_ROLE:-editor` `:158`, `PUBKEY_VISIBILITY_FILTER:-1` `:164`; `VISIONCLAW_SECURITY_PROFILE` is still defaulted empty in the common block (`:15`), so the shipped compose still declares no profile and `implementation_status: partial` stands. The other governed paths (`src/config/security_profile.rs`, `src/middleware/rbac_gate.rs`, `src/main.rs`, `src/services/role_store.rs`, `socket_flow_handler/position_updates.rs`) are unchanged in the range. The decision (three profiles, six flags, compose booting demo-open) holds. Read from the diff and source only; nothing was run. In `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20), `src/services/role_store.rs` changes the code default for an unset or empty `RBAC_DEFAULT_ROLE` from `editor` to `viewer` (`UserRole::default_authenticated()`, `src/models/rbac.rs`). The profile table is unchanged: demo-open and single-tenant still require `RBAC_DEFAULT_ROLE=editor` exactly and multi-user-locked `viewer` (`src/config/security_profile.rs` `expected_flags`), and the development compose service still sets `${RBAC_DEFAULT_ROLE:-editor}`. What changes is a deployment that declares no default, such as the production service: unknown signers now read only. `implementation_status: partial` stands for the reason the audit gives (no template or launcher declares `VISIONCLAW_SECURITY_PROFILE`); that fix was not made here, because the owner's standing rule keeps launch scripts and build configuration out of this sprint, and is handed to the owner as a patch. The multi-person default profile remains the owner's choice. Checked by `cargo test --lib -- rbac role_store auth security_profile admin` (127 passed; two GPU tests that match the filter fail here for want of a CUDA device).

## Re-verification — 2026-12-20 (`6a498d9a7`)

`src/main.rs` changed only in how the briefing service's Management API client is built: with `MANAGEMENT_API_HOST` unset it is an explicit disabled client instead of one aimed at the retired `agentic-workstation` host (`6a498d9a7`). The security-profile, dev-mode and boot-assertion code this record governs is untouched. `src/services/role_store.rs` gained the role-change audit (`83b7997a3`): one `role_audit` row per change, written in the role update's transaction. Defaults, the lattice, `can_assign`, the last-Owner guard and fail-closed-to-Viewer are unchanged. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/main.rs` adds one start-up check after the effective-profile assertion (`signed_decision::startup_check_or_exit`: an unknown approver-roster label, a malformed entry, or agent-only sign-off turned on in production without its acknowledgement exits 2; otherwise one log line when agent-only sign-off is enabled) and one request-timeout override for `/api/broker/headset-signer/pairings` (110 s). The agent-only sign-off default follows this record's profile split (allowed in development, refused in production, using the forum gate's `is_production_profile`), with `VISIONCLAW_ALLOW_AGENT_ONLY_SIGNOFF` overriding it and `VISIONCLAW_ACKNOWLEDGE_AGENT_ONLY_SIGNOFF_IN_PRODUCTION` required to turn it on in production (ADR-2233 D4). The three profiles themselves are unchanged. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- Socket handlers (`b4b9f7dbe`, register VCX-01): every `/wss` carrier (signed subprotocol, bearer token, dev-only `?token=`, the `authenticate` frame) now extracts a credential and calls one shared check, `ws_auth::verify`, which also resolves the caller's role from the role store as REST does. Drag frames need `WriteGraph`; pin and unpin need `WriteGraph` and the power-user flag, as `/api/physics/nodes/pin`. A Viewer can no longer drag or pin over the socket. The dev-only paths (`dev-session-token`, `VISIONCLAW_DEV_MODE`, `ALLOW_INSECURE_DEFAULTS`) are unchanged and still behind `cfg(any(debug_assertions, feature = "dev-auth"))`; the duplicate dev `?token=` read after the upgrade is removed.
- `src/main.rs` changed only by a three-line comment in `91313d934` (the nostrconnect start and status routes keep the 30 s default timeout).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/main.rs` (`c1a28e949`): `signed_decision::startup_check_or_exit` (the approver-roster and agent-only sign-off check) moved from after the application state to straight after environment validation and logging, so a refused start touches no store or device; `tests/startup_refusals.rs` runs the binary to show it. Nothing else in the file changed.
- `src/services/role_store.rs` (`46932dcea`): a second append-only table, `unsigned_write_audit`, is created beside `role_audit` with two methods to write and read it; role resolution, assignment and the role audit are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `src/services/role_store.rs` (`cea314a60`): the start-up log names the effective default role and where it came from, so the profile actually in force is visible; profile values are unchanged. Compose defaults: see the patch for the owner (not applied; build configuration).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `src/config/security_profile.rs` (`df0b05275`): `determine_production` adds a separate reading of `VISIONCLAW_SECURITY_PROFILE`: a declared ratified profile makes governance decisions run under production rules (agent-only sign-off off by default, the forum gate, the elevation actors opt-in). The three profiles, their flag table and the boot assertion are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `2d60c56ee..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `src/main.rs`: the briefing service, the bead publisher and their route registration are gone (ADR-2085), and one comment changed.

The security profile, the boot assertions and the flag handling are untouched. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `src/main.rs` no longer lists the `/api` routes: the same registrations, in the same order and inside the same `PublicDemoGuard` and `RbacGate`, are in `src/api_routes.rs`, less the two MCP relay routes, which are deleted. It also reads the XR room settings (`PresenceRoomSettings::from_env`) when it builds the presence state. No profile, flag or default this record sets is touched. What this record states still holds; it stays proposed. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/services/role_store.rs` (`1a4a51592`, and the audit route's commit): role writes and the store's set-up take SQLite's write lock at the start of their transaction, the environment's Owner is granted in one transaction only if the key has no role, and a paged reader of `role_audit` is added. `position_updates.rs` (`33aeaec2a`) reads the role for each drag and pin message and tells a refused client why. The profiles and the default role each one sets are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

Re-verified at `f58d843b8`: `src/services/role_store.rs` changed after that only in its tests. The decision holds.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/handlers/socket_flow_handler/position_updates.rs`: the sender's role is read again on every drag and pin, and a refusal is answered with `layoutWriteRefused` and its reason.
- `src/main.rs`: the `/api` route table moved to `src/api_routes.rs` unchanged except that the retired briefing routes are gone, and presence rooms take their settings from the environment. The start-up checks, security headers and gate order are untouched.
- `src/services/role_store.rs`: a role change holds SQLite's write lock from its check to its commit, and the audit of role changes can be read.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/main.rs` gains the `SignedBody` middleware, innermost on the application (ADR-2002, 2026-12-22), and the routes outside `/api` move from it to `api_routes::configure_root` without change. The profiles and their flags are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`main.rs` and `rbac_gate.rs` as recorded in ADR-2002 and ADR-2011. The development and production services share the volume `visionclaw-data`: on one machine the second of the two to start now exits, saying that another server uses the directory. The three profiles are unchanged. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/config/security_profile.rs`: formatting only; comments only.
- `src/main.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/middleware/rbac_gate.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/services/role_store.rs`: formatting only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/main.rs`: start-up claims the pod store as well as the data directory, and the binary has two commands, `fold-respelt-keys` and `root-access-rule`, which run before the server starts and only print unless given `--apply`; any other first word that is not a flag is refused with exit code 2. No profile or its checks changed.
- `src/services/role_store.rs`: every committed change of a role signals open sockets to check their caller again. The transactions, the last-Owner guard and the audit records are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `src/main.rs` no longer loads an ontology graph that it threw away, and no longer registers `SemanticService`. No profile, flag or check changed. **The decision holds.**

## Re-verification — 2026-12-23 (`04e751249`)

`src/services/role_store.rs`: the unsigned-write record is read by page, newest first, and serialises. Role lookup, role writes and their defaults are unchanged. The three profiles and their flags are unchanged. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `src/services/role_store.rs`: only the paged unsigned-write record described above. The profiles and their flags are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The three profiles and their flags are unchanged. `PRESENCE_ADMIT_ANY_KEY` is off in all of them.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

`demo-open` and `single-tenant` accept `viewer` or `editor` as the default role; `demo-open` also requires `PUBLIC_DEMO=read-only` (ADR-2245). There are still three profiles. Compose no longer matches `demo-open` by itself.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `src/main.rs` gives the presence rooms' admission the role store the server already opened (ADR-2236): one argument, after every check this record describes. The three profiles and their flags are unchanged. `PRESENCE_ADMIT_ANY_KEY` is off in all of them.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verified 2026-12-23 (`93dc5f4b5`, wording and tests)

Only comments, a profile description and tests changed. No server behaviour changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`main.rs` passes the role store to the presence rooms' admission rule, one added argument (ADR-2236). No profile and no profile flag changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`main.rs` gives the presence rooms a way to ask who may see a node: one more field where their state is built. The profiles and their flags are untouched, and there is no new flag.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`49df75006`, a node keeps its number across a reload)

A node keeps its number when the graph is loaded again (ADR-2252, point 15), and the ontology constraints are mapped with the same numbers. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b269d7710`, messages name the page)

Drag, pin and unpin messages may name the page; it decides over the number (ADR-2169, item 13).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`65870c13f`, ended grabs and own pins)

A grab the server ended keeps its page; own pins can be taken off when the page is hidden.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`77a5d2b56`, grabs by the client's number)

A drag under way is found by the number the client used for it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`src/main.rs`: the sync service is told where the markdown mirror lies (ADR-2040). No profile, authentication, check or order of start-up changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`87127a9fb`, main with #131 and #133)

Main merged; the cited code is unchanged in substance.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e2598329d`, own pins only)

Point 13 narrowed; the cited code holds.

## Re-verified 2026-12-24 (`c21bd6c74`, a stop in time)

Point 2 amended; the cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a02510a2a`, the second candidate)

The cited code holds.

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

## Re-verified 2026-12-24 (`d349432f3`, merge with main after #129)

The merge joins two sides that were each verified above. In `src/main.rs` only this branch's use of `GitHubSyncService::for_server` differs from main. No profile or flag changes.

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

The merge joins two sides that were each verified above. In `src/main.rs` this branch removes the graph seed from the mirror and `OntologyMutationService`; main tells the sync service where the mirror lies. No profile or flag changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`main.rs`: the start-up seed from the markdown mirror and the service nothing called are gone; the server still says it is degraded if its store cannot be read. The profiles are as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 7 clauses hold, 0 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

37 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- There are exactly three ratified profiles: demo-open, single-tenant, multi-user-locked, each a defined flag set. (`src/config/security_profile.rs:97`)
- The flags are read at the named places, and unset or unlisted flags have fail-closed code defaults. **But:** a flag outside the profile's list is not noticed. (`src/middleware/rbac_gate.rs`, `src/main.rs:709-731`)
- Each named profile pins MEMORY_CLOUD_EXCLUDE_NAMESPACES to include personal-context (governance note, record line 328). **But:** in the document's table only; the start does not enforce it. (`docs/SECURITY-profiles.md:207`, `src/config/security_profile.rs:73-81`)
- Any combination outside the three profiles is unsupported, and is refused at boot. (`src/config/security_profile.rs:706-709`)
- A missing declared profile is a finding, and compose forwards the declaration without a default. (`src/config/security_profile.rs:706`, `docker-compose.unified.yml:15`)
- The effective profile is asserted before the listener binds. (`src/main.rs:862`)
- The full-disclosure flag pair (ADR-2043) is a finding whether or not a profile is declared. (`src/config/security_profile.rs:660`)

## After the review, 2026-12-26 at `f10325026`

In `position_updates.rs` only what is sent when a socket closes changed. No profile, flag or gate is read there. The clauses hold.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`main.rs` puts one more filter on the log (`log_filter.rs`), which only takes lines away. The profiles are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/main.rs` adds one filter to the log and nothing else. The three profiles, their flags and the check before the listener opens are in files that did not change. The clauses hold.

## Re-verified, 2026-12-26 at `530709ae7`

`main.rs` gives the log's writer one more step (`log_filter::without_case_names`), which replaces the class in the id of an elevation case. No profile changed.

**Not checked clause by clause.** Checked by reading the diff against the decision.
