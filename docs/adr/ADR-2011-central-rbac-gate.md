---
id: ADR-2011
title: One central RbacGate covers the whole /api scope; writes gate at WriteGraph, not mere Authenticated
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []                   # legacy ADR-011/ADR-142 distilled — not in this tree; see lineage
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [src/middleware/rbac_gate.rs, src/utils/auth.rs]
owner: jjohare
review_trigger: addition of an /api sub-scope with a distinct auth requirement, or any change to the public-prefix allowlist
repo: visionclaw
domain: IDENTITY-authority-chain
lineage: Distils legacy ADR-011 (enforce at scope config not handler) + ADR-142 ('15+ endpoints missing auth' gap).
---

# ADR-2011 — One central RbacGate covers the whole /api scope; writes gate at WriteGraph, not mere Authenticated

## Context

Per-handler auth checks left an audited gap of 15+ `/api` endpoints with no enforcement (ADR-142).
Prefix matching on raw string segments risks `/api/administrator` inheriting `/api/admin`'s
policy. Gating writes at `Authenticated` alone would let a `Viewer` mutate the graph, because an
authenticated Viewer is still authenticated. ADR-011 required enforcement at scope config, not
scattered across handlers.

## Decision

A single middleware (`RbacGate`) computes `required_level` per `(method, whole-segment path)` across
the entire `/api` scope. Matching is whole-`/`-segment, so `/api/administrator` does not inherit
`/api/admin`. The admin surface requires `Admin` for every method; mutations require `WriteGraph`
— satisfied by Editor(→Authenticated)/Admin but refused to a Viewer(→ReadOnly). This forecloses
per-handler auth as the enforcement point and any write path gated only at `Authenticated`.

## Consequences

- New `/api` routes are covered by default; forgetting a per-handler guard no longer opens a hole.
- A public route must be added to the whole-segment allowlist explicitly, or it is gated.
- The gate enforces the level; the role model it maps to lives in ADR-2010 — the two must stay
  consistent (WriteGraph ⇔ Editor+).
- Whole-segment matching means near-miss paths (`/api/admin-x`) are treated as distinct scopes,
  which is the intended behaviour, not a bug.

## Verification

Re-checked at `4024ac777` (2026-10-19): `src/middleware/rbac_gate.rs:147` `required_level` uses
`has_segment_prefix` (`:78`) over `segments(path)` (`:73`); the public allowlist is whole-segment
(`PUBLIC_SEGMENT_PREFIXES`, `:55`); `has_segment_prefix(&segs, &["api","admin"])` → `Admin` at
`:168`; mutating methods → `Some(AccessLevel::WriteGraph)` at `:188`. `src/utils/auth.rs:41` `has_permission`
implements the lattice comparison that refuses WriteGraph to a ReadOnly (Viewer) level.
Governing doc: `docs/IDENTITY-authority-chain.md`.

## Amendment — 2026-10-19

Two changes since the last stamp, both inside this decision. (1) The gate classifies the path the
router matches, `routed_path` at `src/middleware/rbac_gate.rs:69` (`req.match_info().as_str()`),
not the raw URI: Actix decodes percent-escapes before routing, so classifying the raw path let
`/api/%73ettings/...` reach the settings handlers at the graph-write level and `/api/%61dmin`
skip the Admin rule (security review of 2026-10-18; tests `routed_path_is_the_full_decoded_path_inside_the_api_scope`
and `the_gate_classifies_the_path_the_router_matches`). Whole-segment matching is unchanged; an
encoded `/` stays encoded, so it cannot split a segment. (2) One named exception to "the admin
surface requires `Admin` for every method": `GET /api/admin/rbac/whoami` requires only
`Authenticated` (`:160-166`), because it reports the caller's own role and power-user flag and the
handler checks the caller itself (ER-26; test `whoami_is_open_to_any_signed_in_user_and_nothing_else_is`,
which also pins every other method and sub-path of `whoami` to `Admin`).

## Closeout extension — 2026-09-04

CP-01/04/05/08. Owner remains jjohare with identity/runtime maintainers. The central gate is installed on /api, with explicit public-prefix exceptions and a report mode that forwards denials. The complete/live declaration remains scoped to that implementation, not unconditional enforcement. Release builds can activate report mode using the current-date acknowledgement; construction captures the mode without per-request expiry. The whoami handler inherits the stricter central admin-prefix requirement.

**Acceptance condition:** Verify caller/target authority under concurrent changes, removal versus effective revocation, immutable/recoverable audit outcomes and response-loss retries. Exercise the composed route policy, public-prefix methods, whoami, missing identity services and report-mode lifecycle. Bind accepted behaviour to the release profile and effective process settings. Reopen on role fallback, transaction, prefix, middleware ordering or report-mode changes. See the [authority review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/rbac-snapshot.json). This pass is source-only: no role mutation, HTTP request or race test ran.

## Acceptance progress — 2026-09-05

**Implemented.** The shared half of the ADR-2010/2011 acceptance.
`src/middleware/rbac_gate.rs` no longer carries its own copy of the report-mode
dated-acknowledgement rule: `GateMode::from_env` and `report_acknowledged` now
call `config::security_profile::{report_mode_requested, report_mode_acknowledged}`,
so the gate and the new boot-time assertion cannot drift apart. The
construction-time capture is unchanged, but reaching it in a production artefact
is now impossible: the ADR-2038 assertion rejects `RBAC_GATE_MODE=report` before
the listener binds, acknowledged or not.

The caller-authority and removal-versus-revocation work is recorded under
ADR-2010; the central gate is the surface that composes it.

**Tests.** `cargo test --lib --no-default-features rbac` — 13 passed, 0 failed
(existing gate tests, unchanged behaviour). `cargo test --lib --no-default-features
security_profile` — 29 passed, 0 failed, covering the shared acknowledgement
rule including the date rollover.

**Receipts.** `adr-2010-2011-rbac-caller-freshness.txt`,
`adr-2012-2038-security-profile.txt`.

**Remains open.** The composed route policy, public-prefix methods, whoami and
missing identity services are still not exercised through real routes.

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

**Governed changes since `f326a3b11`:** `src/middleware/rbac_gate.rs` only
(+12/-11). The whole delta is the ADR-2012 de-duplication — `GateMode::from_env`
and `report_acknowledged` now call `config::security_profile::{report_mode_requested,
report_mode_acknowledged}` instead of reading the env vars themselves. **No routing,
matching or level-mapping logic changed.** `src/utils/auth.rs` is unchanged.

**Every invariant re-confirmed, line numbers refreshed (the +3-line
`security_profile` import shifted the file down):**

- `required_level` at `:138` (was cited `:133`), still a pure function over
  `(method, path, public_reads)`.
- Whole-segment matching: `segments` at `:64-67`, `has_segment_prefix` at
  `:69-72` (was cited `:60-66`); `required_level` uses them at `:143-147`.
- Public allowlist `PUBLIC_SEGMENT_PREFIXES` at `:55-61` (was cited `:50`), still
  a list of whole-segment slices — `api/auth`, `api/client-logs`, `api/health`,
  `api/healthz`, `api/readyz`.
- Admin surface: `has_segment_prefix(&segs, &["api", "admin"])` → `Admin` at
  `:152-153` (was cited `:146-147`), ahead of the safe-method branch, so admin
  **reads** stay Admin even with `RBAC_PUBLIC_READS=1`.
- Mutations gate at `WriteGraph`, not `Authenticated`: `:169-173` (was cited
  `:159-167`), with the rationale comment at `:163-168`. `src/utils/auth.rs:41`
  `has_permission` still implements the lattice comparison, and the unit test at
  `rbac_gate.rs:377-378` still asserts `ReadOnly` fails `WriteGraph` while
  `Authenticated` passes it.
- `/api/administrator` still does not inherit `/api/admin` — test at `:331-335`.

**Commands run:** `git diff f326a3b11..HEAD -- src/middleware/rbac_gate.rs`
(full patch read); `awk` dumps of `rbac_gate.rs:40-76`, `:75-124`, `:134-176`;
`grep -n has_permission src/utils/auth.rs`; `cargo test --lib
--no-default-features rbac` → **14 passed, 0 failed** (1253 filtered out).

## Re-verification — 2026-10-02 at e7e6b61d8 (headset NIP-98 behind the prod nginx)

**Governed changes:** `src/utils/auth.rs` gains `nip98_request_url` (`:153`), which is the URL reconstruction that `verify_access` previously did inline: `X-Forwarded-Proto`/`X-Forwarded-Host` first, then `connection_info`. Empty forwarded headers now fall through to `connection_info`. The settings extractor and the `/wss` and `/ws/speech` authenticate URLs share it, and `nip98_proxy_tests` (`:544`) were added. The change exists so that the headset's NIP-98 writes validate behind the prod nginx (owner decision 2026-10-02, Q3). **Decision unaffected.** `RbacGate` still delegates to `verify_access`, and `required_level` is unchanged. The new helper sits on the NIP-98 branch only. `verified_commit` moved to the landing commit. Source reading, plus the unit tests named in that commit.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/utils/auth.rs` adds `effective_access_level(pubkey, nostr)` after `resolve_access_level` (+17 lines after line 75; later citations such as `dev_bypass_permitted_for_addr`, cited at `:122`, now sit at `:139`). It resolves the role of a pubkey the gate has *already* verified, using the same `resolve_access_level` path as `verify_access`, so a handler can demand a higher level without re-verifying a single-use NIP-98 token. It maps the dev-mode sentinel to `Admin` only when `dev_full_bypass_active()` is true, which is compile-gated to dev builds. `/api/memory-cloud{,/vectors,/query}` add a handler-level `PowerUser` check (`src/handlers/memory_cloud_handler.rs`) **above** the gate. **Decision unaffected.** `RbacGate` remains the enforcement floor for the whole `/api` scope, and the handler only raises the bar for private memory, as `RequireAuth::power_user()` already does for the broker inbox. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at c16b25774 (NIP-98 single verification per request)

**Governed change:** `verify_access` (`src/utils/auth.rs:191`) no longer verifies a NIP-98 token a second time in one request. When the request carries `Authorization: Nostr …` and an outer layer (`RbacGate`, an enclosing `RequireAuth`) already left an `AuthenticatedUser` in the request extensions, it reuses that identity and checks only the required level via `effective_access_level`; extensions are server-side and cannot be populated from headers. Before this, every `RequireAuth` scope under `/api` answered NIP-98 callers 401 "Token replayed" (proved by `tests/rbac_gate_require_auth_stacking_test.rs`, now green). This completes the central-gate design: the gate verifies the signature once per request and inner `RequireAuth` scopes or handler `verify_*` calls only narrow the level. Replay protection is intact: a replayed token is still refused by the first verification. Line citations into `src/utils/auth.rs` after line 265 shift by +25 (the NIP-98 branch of `verify_access` gains the reuse block; e.g. `nip98_request_url(req)` in that branch moves from `:266` to `:291`); earlier lines are unchanged. The decision holds.

## Re-verification — 2026-10-07 at e48099f28 (401 for missing credentials; dev bypass on the memory cloud)

**Governed change:** in `verify_access` (`src/utils/auth.rs`, legacy-header branch) a request with no credentials at all (no `X-Nostr-Pubkey` or no `X-Nostr-Token`) now gets **401** "Authentication required" instead of 403; 403 stays for an identified caller below the required level. The memory-cloud handler admits every caller under `dev_full_bypass_active()` (ADR-2133 amendment); that predicate is unchanged, compile-gated to debug/`dev-auth` builds and refused at boot in release. Every caller in the tree accepts 401 or 403 alike (`UnifiedApiClient` retry rule, the memory-cloud client, `adr142_rbac_gate`, `rec1_route_guard`, the stacking test). Verified with `cargo test --lib -- auth rbac memory_cloud` (69 pass) and those integration tests plus `memory_cloud_auth_test` (all pass). The decision holds.

## Re-verification — 2026-10-31 (`493148a3c`)

The only governed-path change since `4024ac777` is `493148a3c`: the `PROD_WS` nginx marker in `src/utils/auth.rs`'s `#[cfg(test)] mod nip98_proxy_tests` now includes `ws/presence`, matching `nginx.production.conf` after `6d412afa7`. It is a test-only change; production code and this record's decision are unchanged. `cargo test --lib` at `493148a3c` passed 1826, 0 failed. Re-run: `git diff 4024ac777..493148a3c -- src/utils/auth.rs`.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 493148a3c..b188b0397 -- src/utils/auth.rs`). `RbacGate` still sends every non-public `/api` request through `verify_access`, and the level lattice (`has_permission`, `auth.rs:41`) is untouched. **The gate is no longer the only place a route is refused on who signed.** ADR-2205 adds `session_key_denied(method, routed_path)` inside `verify_access` (on both the reused-identity path and the fresh NIP-98 path): a request signed by a bound browser session key is refused `403 session_key_scope` for binding keys, API-key management and non-GET `/api/admin/rbac`, regardless of the principal's level. It is segment-aware over the router-decoded path, like the gate. Anything that reads "the gate decides every refusal" in this record should be read with that second, signer-scoped refusal in mind. Decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/utils/auth.rs` (`b4b9f7dbe`): `resolve_access_level` now delegates to a new `access_level_from(store, pubkey, is_power_user)` with the same rule (stored role, else Admin for a configured power user, else the store's default), so the `/wss` credential check in `socket_flow_handler::ws_auth` resolves roles exactly as REST does. No gate, bypass or level mapping changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/utils/auth.rs`: `nip98_request_url` now builds the signed address from the server's configured origins (`src/utils/public_origin.rs`) instead of the request's `Host`; its proxy tests sign the address a client dials. `/api/client-logs` leaves the public list and needs any signed-in user; every other level of `RbacGate` is unchanged. Speech and the sockets now ask for the level this gate asks of the same action over HTTP. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

Two changes to `required_level`. `POST /api/bots/settings-command` needs `WriteSettings`: it starts an agent told to write settings. A `GET` of a route in the socket table (`ws_upgrade::SOCKET_ROUTES`) is left to `ws_upgrade::admit`, which signs in every socket's caller and checks the role; the gate reads only headers, so it refused an upgrade signed in the subprotocol wherever `RBAC_PUBLIC_READS` was off. The five socket routes under `/api` are listed among the reviewed open reads in `src/api_routes.rs`, and a test over real connections tries every listed route for an upgrade.

`main.rs` now mounts `api_routes::mount`, which wraps `/api` in the gate, and a test sends every non-public write unsigned through that function. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Note — 2026-12-22 (`fix/socket-followups-2026-12-22`)

`api_routes::mount` now places one more layer in front of the whole route table, outside the gate: an upgrade to a route that is not a listed socket is answered 400 (`src/middleware/listed_sockets.rs`). No level changes. The decision holds.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

One exception is added to the write rule: `POST /api/graph-export` needs a signed-in caller, so Viewers can export (ADR-2245). Every other write still needs `WriteGraph`; a gate test covers both.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 13 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

2 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- A single middleware computes the required level per (method, whole-segment path) for the entire /api scope (`src/api_routes.rs:32-39`, `src/main.rs:1053`)
- Whole-segment matching: /api/administrator does not inherit /api/admin (`rbac_gate.rs:78-85`)
- The gate classifies the router's decoded path, not the raw URI (2026-10-19) (`rbac_gate.rs:74-76`)
- The admin surface requires Admin for every method, except GET /api/admin/rbac/whoami, which needs Authenticated (`rbac_gate.rs:176-178`, `admin_rbac_handler.rs:105-109`)
- Mutations require WriteGraph, refused to a Viewer (`rbac_gate.rs:214`, `auth.rs:41-51`)
- POST /api/bots/settings-command needs WriteSettings (2026-12-22) (`rbac_gate.rs:210-212`)
- POST /api/graph-export needs only a signed-in caller (2026-12-23, ADR-2245) (`rbac_gate.rs:185-187`)
- A public route must be on the whole-segment allowlist, or it is gated; client-logs is no longer public (`rbac_gate.rs:61-66`)
- GET of a listed socket route is left to ws_upgrade::admit, which signs in the caller and checks the role (2026-12-22) (`rbac_gate.rs:167-171`, `ws_upgrade.rs:141-165`)
- An upgrade to a route that is not a listed socket is answered 400, outside the gate (2026-12-22) (`src/middleware/listed_sockets.rs`, `api_routes.rs:41-42`)
- Per-handler auth is foreclosed as the enforcement point; handlers may only narrow (`rbac_gate.rs:312-318`, `auth.rs:345-367`)
- A bound browser session key is refused 403 on key binding, API-key management and non-GET /api/admin/rbac, whatever its level (2026-11-20) (`auth.rs:223-229`)
- Report mode forwards denials only when acknowledged, and cannot be reached in a production artefact (2026-09-05) (`rbac_gate.rs:97-132`, `security_profile.rs:635-641`)
