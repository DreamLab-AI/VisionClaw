---
id: ADR-2010
title: Four-tier pubkey-bound RBAC lattice (Editor default, fail-closed to Viewer) with atomic role mutations
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []                   # legacy ADR-142/ADR-094 distilled — not in this tree; see lineage
superseded_by: []
verified_commit: f1032502623923b655384f7221a1e837a63c88ce
verified_paths: [src/models/rbac.rs, src/services/role_store.rs, src/utils/auth.rs, src/handlers/admin_rbac_handler.rs, tests/rbac_concurrent_mutation_http_test.rs, tests/rbac_audit_http_test.rs, tests/wss_layout_write_roles.rs, src/handlers/socket_flow_handler/position_updates.rs]
owner: jjohare
review_trigger: adoption of a multi-user-locked deployment, or any change to default_authenticated() or the last-Owner guard
repo: visionclaw
domain: IDENTITY-authority-chain
lineage: Distils legacy ADR-142 (multi-user RBAC bound to NIP-98 pubkeys), ADR-131 §3 (branch-only enterprise_auth rejected), ADR-094 (admin-pubkey privilege intent); hardened per Codex round-2 (three checks folded into one transaction).
---

# ADR-2010 — Four-tier pubkey-bound RBAC lattice (Editor default, fail-closed to Viewer) with atomic role mutations

## Context

Authority must attach to the NIP-98 pubkey (ADR-142), not to a branch build flag (ADR-131 §3
rejected `enterprise_auth`). Pre-RBAC `main` granted every authenticated user read+write-graph;
demoting them silently on RBAC rollout would break existing users. Naive check-then-write role
mutations carry TOCTOU risk: two concurrent grants could bypass the `can_assign` privilege check
or the last-Owner guard, permitting escalation or sole-Owner lockout.

## Decision

Persisted per-pubkey roles form an `Owner(4) > Admin(3) > Editor(2) > Viewer(1)` lattice.
An authenticated-but-unassigned pubkey resolves to the **configured default role**:
`RBAC_DEFAULT_ROLE` = `editor` (default, preserving the pre-RBAC grant) or `viewer`
(least-privilege admission for multi-user-locked deployments); unrecognised values — including
`admin`/`owner` — parse fail-closed to `Viewer`, so the env var can narrow access but never
widen it. Any lookup error — including an unparseable stored role — **fails closed to
`Viewer`**, never up. `assign_checked`/`revoke_checked` fold the current-role read, the
`can_assign` privilege check, and the last-Owner guard into a single SQLite transaction, protecting target-role and last-Owner checks from interleaving; caller-role
freshness remains outside this transaction (see the dated closeout extension). This forecloses
role logic scattered across handlers and any code path that reads then writes a role non-atomically.

## Consequences

- Under the shipped `editor` default, new authenticated pubkeys can write the graph immediately;
  the multi-user-locked profile sets `RBAC_DEFAULT_ROLE=viewer` so unknown signers are read-only
  until granted a role (closes the former open item — SECURITY ADR-2027 profile table).
- A role-store outage narrows to Viewer; this does not deny every read operation.
- Role mutations run inside a transaction, so a busy store can contend; the guarantee is atomicity,
  not throughput.
- Also absorbs the SECURITY-profiles Editor-default facet — cross-ref SECURITY ADR-2027.

## Verification

Re-checked at `e0f8cd896`, default-role facet updated 2026-08-31 (see commit for this change):
`src/models/rbac.rs` `default_authenticated()` returns `Editor` with the rationale comment;
`src/services/role_store.rs` `parse_default_role` maps `RBAC_DEFAULT_ROLE` to
`editor`/`viewer` and fails closed to `Viewer` on any other value (unit-tested:
`default_role_parse_lattice`, `unassigned_default_is_store_configured_not_hardcoded`);
`effective_role` returns the constructed default on an empty row and `Viewer` on `Err`;
`assign_checked` (`:243`) enforces `can_assign` at `:266`/`:272` and `LastOwner` at `:287`;
`revoke_checked` (`:310`) enforces `can_assign` `:330` and `LastOwner` `:342`, all inside one
transaction folded through `TxOutcome`. `src/utils/auth.rs:60` `resolve_access_level` maps roles
to access levels. Governing doc: `docs/IDENTITY-authority-chain.md`.

## Closeout extension — 2026-09-04

CP-01/04/05/08. Owner remains jjohare with identity/runtime maintainers. The transaction reads the target role and Owner count, but consumes a caller role resolved earlier by the handler. Caller demotion is not rechecked in the transaction. Implementation is partial against the broad TOCTOU-free authority claim. Removing an assignment restores default or legacy power-user authority; it does not necessarily revoke access. Lookup failure narrows to Viewer rather than denying every read.

**Acceptance condition:** Verify caller/target authority under concurrent changes, removal versus effective revocation, immutable/recoverable audit outcomes and response-loss retries. Exercise the composed route policy, public-prefix methods, whoami, missing identity services and report-mode lifecycle. Bind accepted behaviour to the release profile and effective process settings. Reopen on role fallback, transaction, prefix, middleware ordering or report-mode changes. See the [authority review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/rbac-snapshot.json). This pass is source-only: no role mutation, HTTP request or race test ran.

## Acceptance progress — 2026-09-05

**Implemented.** `src/services/role_store.rs`, `src/handlers/admin_rbac_handler.rs`.

*Caller-role freshness inside the mutation transaction.* The reproduced defect —
the transaction read the target role and Owner count but consumed a caller role
the handler had resolved earlier — is closed. `CallerAuthority { pubkey,
is_power_user, admission_role }` replaces the bare `UserRole` parameter;
`resolve_caller_role_in_tx` re-resolves the caller's effective role **inside**
the same transaction using the same precedence as `effective_role` (explicit
row, then Admin for a legacy power user, then the configured default, with an
unparseable row failing closed to Viewer). `effective_mutation_authority` then
applies the rule: a demotion aborts with `RoleStoreError::CallerAuthorityChanged`
(HTTP 409, distinct from a plain 403 so the client knows re-authentication
helps); a promotion does **not** escalate — the mutation stays bound by the
admission role, so winning a race cannot grant a privilege the request was not
admitted for.

*Removal versus revocation.* `revoke_checked` is replaced by `remove_checked`,
returning `RemovalOutcome { had_explicit_role, previous_role, effective_after,
authority_reduced }` plus `revocation_requires_explicit_viewer()`. Removing a
Viewer row *raises* authority to the unassigned default; removing a power user's
row restores Admin. The handler now reports `authority_reduced` /
`access_revoked` and warns explicitly when removal did not revoke anything,
naming the explicit-Viewer assignment as the real revocation. `RoleStore::new_with_default`
lets the configured default be set programmatically so both postures are testable.

**Tests.** `cargo test --lib --no-default-features role_store` — 29 passed,
0 failed (13 new): concurrent caller demotion on assign and on remove, caller
row deleted mid-request, corrupt caller row failing closed, promotion not
escalating, unchanged authority proceeding, demotion reported distinctly from
denial, and six removal-semantics cases including the Viewer, Admin, power-user,
no-op and Viewer-default variants.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2010-2011-rbac-caller-freshness.txt`.

**Remains open.** No HTTP request or real race ran — the concurrency is
simulated by mutating the store between admission and the transaction, which
exercises the same code path but is not a live race. Immutable/recoverable audit
outcomes, response-loss retries, whoami, missing identity services and
report-mode lifecycle through real routes remain. Binding accepted behaviour to
the release profile is partly addressed by the ADR-2038 boot assertion.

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

**Governed changes since `f326a3b11`:** `src/services/role_store.rs` only
(+596/-38 — the caller-freshness and removal-semantics work recorded above).
`src/models/rbac.rs` and `src/utils/auth.rs` are unchanged.

**Lattice and defaults intact.** `Owner(4) > Admin(3) > Editor(2) > Viewer(1)` at
`src/models/rbac.rs:52-55`; `default_authenticated()` still returns `Editor` with
its rationale comment at `:62-69`. `parse_default_role` (`role_store.rs:195-211`)
still maps only `editor`/`viewer` and logs-then-fails-closed to `Viewer` on any
other value at `:202-208`; unset and empty both take the `Editor` default
(`:197-198`). `effective_role` (`:359-374`) keeps the precedence explicit
row → Admin-for-power-user → configured default, with `Err(e) => UserRole::Viewer`
at `:369-372` — the fail-closed-never-up rule.
`src/utils/auth.rs:60` `resolve_access_level` is unmoved.

**Atomicity holds; the API changed shape.** `assign_checked` is now at `:408`
(was `:243`), enforcing `can_assign` at `:444` and `:450` and the last-Owner guard
at `:465`, all inside one transaction folded through `TxOutcome` (`:775-798`).
`revoke_checked` **no longer exists** — the citation `(:310)`/`:330`/`:342` in the
Verification block above is historical and describes a removed function. Its
replacement is `remove_checked` at `:500-577`, enforcing `can_assign` at `:538`
and last-Owner at `:550`, returning `RemovalOutcome` (`:129-160`) so a caller can
tell removal from revocation. Caller freshness is now *inside* the transaction:
`CallerAuthority` (`:95`), `resolve_caller_role_in_tx` (`:717`) and
`effective_mutation_authority` (`:750`), with a mid-request demotion surfacing as
`RoleStoreError::CallerAuthorityChanged` (`:81`, `:798`).

**Status unchanged at `partial`, and correctly so.** The 2026-09-04 acceptance
condition is only part-discharged: no HTTP request or real race has run, and
audit/idempotency/whoami/report-mode lifecycle remain unexercised.

**Commands run:** `git diff --stat f326a3b11..HEAD -- src/models/rbac.rs
src/services/role_store.rs src/utils/auth.rs`; `grep -n` over `role_store.rs` for
`assign_checked|remove_checked|revoke_checked|CallerAuthority|LastOwner|can_assign|
parse_default_role|effective_role`; `awk` dumps of `role_store.rs:195-215` and
`:355-395`; `cargo test --lib --no-default-features role_store` → **29 passed,
0 failed** (1238 filtered out).

## Re-verification — 2026-10-02 at e7e6b61d8 (headset NIP-98 behind the prod nginx)

**Governed changes:** `src/utils/auth.rs` gains `nip98_request_url` (`:153`), which is the URL reconstruction that `verify_access` previously did inline: `X-Forwarded-Proto`/`X-Forwarded-Host` first, then `connection_info`. Empty forwarded headers now fall through to `connection_info`. The settings extractor and the `/wss` and `/ws/speech` authenticate URLs share it, and `nip98_proxy_tests` (`:544`) were added. The change exists so that the headset's NIP-98 writes validate behind the prod nginx (owner decision 2026-10-02, Q3). **Decision unaffected.** The lattice (`AccessLevel::has_permission`, `:41`) and role resolution (`resolve_access_level`, `:60`) are untouched. `verified_commit` moved to the landing commit. Source reading, plus the unit tests named in that commit.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/utils/auth.rs` adds `effective_access_level(pubkey, nostr)` after `resolve_access_level` (+17 lines after line 75; later citations such as `dev_bypass_permitted_for_addr`, cited at `:122`, now sit at `:139`). It resolves the role of a pubkey the gate has *already* verified, using the same `resolve_access_level` path as `verify_access`, so a handler can demand a higher level without re-verifying a single-use NIP-98 token. It maps the dev-mode sentinel to `Admin` only when `dev_full_bypass_active()` is true, which is compile-gated to dev builds. **Decision unaffected.** The lattice, the `RBAC_DEFAULT_ROLE` default and fail-closed-to-Viewer all apply unchanged, because resolution goes through the same `resolve_access_level`. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at c16b25774 (NIP-98 single verification per request)

**Governed change:** `verify_access` (`src/utils/auth.rs:191`) no longer verifies a NIP-98 token a second time in one request. When the request carries `Authorization: Nostr …` and an outer layer (`RbacGate`, an enclosing `RequireAuth`) already left an `AuthenticatedUser` in the request extensions, it reuses that identity and checks only the required level via `effective_access_level`; extensions are server-side and cannot be populated from headers. Before this, every `RequireAuth` scope under `/api` answered NIP-98 callers 401 "Token replayed" (proved by `tests/rbac_gate_require_auth_stacking_test.rs`, now green). The lattice is untouched: the reused identity is held to the same `has_permission` check at the inner level, and a lower role still gets 403. Line citations into `src/utils/auth.rs` after line 265 shift by +25 (the NIP-98 branch of `verify_access` gains the reuse block; e.g. `nip98_request_url(req)` in that branch moves from `:266` to `:291`); earlier lines are unchanged. The decision holds.

## Re-verification — 2026-10-07 at e48099f28 (401 for missing credentials; dev bypass on the memory cloud)

**Governed change:** in `verify_access` (`src/utils/auth.rs`, legacy-header branch) a request with no credentials at all (no `X-Nostr-Pubkey` or no `X-Nostr-Token`) now gets **401** "Authentication required" instead of 403; 403 stays for an identified caller below the required level. The memory-cloud handler admits every caller under `dev_full_bypass_active()` (ADR-2133 amendment); that predicate is unchanged, compile-gated to debug/`dev-auth` builds and refused at boot in release. Every caller in the tree accepts 401 or 403 alike (`UnifiedApiClient` retry rule, the memory-cloud client, `adr142_rbac_gate`, `rec1_route_guard`, the stacking test). Verified with `cargo test --lib -- auth rbac memory_cloud` (69 pass) and those integration tests plus `memory_cloud_auth_test` (all pass). The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/services/role_store.rs`: the never-constructed `TxOutcome::NoOp` variant deleted. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/services/role_store.rs`: since the recorded commit: `map(canonicalise_pubkey)` and the removal of the never-constructed `TxOutcome::NoOp` variant (both lint-only).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Close-out 2026-10-31 — HTTP-level concurrent role-mutation test

**Gap verified at `1c1ac674b`:** the 2026-09-05 acceptance progress records "No HTTP request or real race ran"; `grep -rln "admin/rbac" tests/` found only `adr142_rbac_gate.rs` (unauthenticated rejection) and the single-request stacking test. No test issued a role mutation over HTTP. The gap was real.

**Test added:** `tests/rbac_concurrent_mutation_http_test.rs`. It mounts `admin_rbac_handler::configure_routes` under `/api` behind the real `RbacGate`, over a SQLite `RoleStore` installed as the process-global store, with genuine NIP-98 signatures (each request has a unique query string because event ids are single-use). Requests are fired together with `join_all`, with a swept number of scheduler yields per request so that admission interleaves against whole mutation closures in every order. The caller re-read, checks and write inside one mutation run to completion on the single `tokio_rusqlite` connection thread and cannot interleave with anything. Four invariants, one test function (the global store is a `OnceCell`; the last-Owner scenario needs the Owner population to itself):

1. *Privilege ceiling.* 50 concurrent requests: an Admin assigning `owner`/`admin` gets 403 every time, `editor`/`viewer` 200; Editor and Viewer callers get 403 for everything; an Admin cannot demote or remove a peer Admin. No row above Editor was written by the Admin, none by an Editor or Viewer.
2. *No lost update.* Two Admins write different roles to one target, 16 interleavings: both 200, and the surviving row is one writer's role paired with that writer's `assigned_by`, never a mixture. Both writers win in some interleavings. This is an authorisation check (both Admins are admitted), not an atomicity proof: closure atomicity plus a single `INSERT … ON CONFLICT` prevents a torn row.
3. *Caller freshness.* An Owner demotes an Admin while that Admin grants `editor`, 36 interleavings. Outcomes observed over 32 runs (the sweep races the connection's background thread, so counts vary): admin-first (grant applied) 8–15, demoted mid-transaction (409 `CallerAuthorityChanged`, grant absent) 12–26, demoted before admission (403, grant absent) 1–11. The sweep asserts that admin-first and 409 both occur, so it cannot go vacuous (that guard is what detects loss of the in-mutation caller re-read), and that a refused caller left no row. The 403 case is a separate deterministic round: the demotion is awaited before the grant is sent, and the test asserts 403 and no row.
4. *Last-Owner guard.* Mutual demotion, mutual removal and double self-demotion between two Owners, 6 lags each (18 rounds): exactly one request succeeds and exactly one Owner remains, every time.

**Result:** no defect found; production code is unchanged. The ADR-2010 caller-freshness fix of 2026-09-05 holds under real HTTP interleaving.

**Limit, stated plainly:** the actix test runtime is single-threaded and the SQLite connection serialises transactions on its own thread, so this sweeps *orderings* rather than exercising OS-thread parallelism, and the orderings reached are timing-dependent. In-process atomicity comes from the single `tokio_rusqlite` connection thread, not from SQLite locking. The test proves that the checks and the write share one closure (moving the last-Owner count into a separate `call` fails it), but it cannot detect removal of `BEGIN`/`COMMIT`; that matters only with multiple connections or processes, which is uncovered.

**Status stays `partial`.** Still open from the 2026-09-04 acceptance condition: immutable or recoverable audit outcomes, response-loss retries (a retried `PUT` is idempotent; a retried `DELETE` reports `had_explicit_role=false`, untested), whoami, missing identity services and report-mode lifecycle through real routes.

**Commands:** `cargo test --test rbac_concurrent_mutation_http_test` (1 test, passes); regression `cargo test --test adr142_rbac_gate --test rbac_gate_require_auth_stacking_test`.

**Re-verification 2026-10-31:** review fixes applied; re-run `git diff 1c1ac674b..685bc974ce4b4f813ffa247be0f866ebe27328bd -- tests/rbac_concurrent_mutation_http_test.rs`.

## Re-verification — 2026-10-31 (`493148a3c`)

The only governed-path change since `685bc974c` is `493148a3c`: the `PROD_WS` nginx marker in `src/utils/auth.rs`'s `#[cfg(test)] mod nip98_proxy_tests` now includes `ws/presence`, matching `nginx.production.conf` after `6d412afa7`. It is a test-only change; production code and this record's decision are unchanged. `cargo test --lib` at `493148a3c` passed 1826, 0 failed. Re-run: `git diff 685bc974c..493148a3c -- src/utils/auth.rs`.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 493148a3c..b188b0397 -- src/services/role_store.rs src/utils/auth.rs`). `role_store.rs` changed only for the `rusqlite` 0.31 to 0.43 / `tokio-rusqlite` 0.5 to 0.10 upgrade: every `Connection::call` closure, including the two that open a transaction (`assign_checked`, closure at `:419`; `remove_checked`, closure at `:509`), gained `-> rusqlite::Result<_>` and nothing else (14 one-line changes, no statement, no `c.transaction()` boundary, no `TxOutcome` fold). The caller's authority is still re-read inside the same transaction, so the atomicity claim holds. `auth.rs` gains the ADR-2205 session-key scope refusal, which bears on this record's surface: a request signed by a bound session key is refused `403 session_key_scope` on every non-GET under `/api/admin/rbac` (`session_key_denied`), whatever the principal's own level, so role mutation needs the account's real signer. `resolve_access_level` (`auth.rs:60`) and `has_permission` are unmoved. Decision holds.

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `UserRole::default_authenticated()` returns **Viewer**, not Editor, and `parse_default_role` maps an unset or empty `RBAC_DEFAULT_ROLE` to Viewer (`src/services/role_store.rs`). This record's Decision text names `editor` as the default "preserving the pre-RBAC grant"; **that clause no longer holds** and is superseded by this note: Editor and above must be granted (an explicit row, `RBAC_OWNER_PUBKEY` for the bootstrap Owner, `POWER_USER_PUBKEYS` for the legacy Admin fallback) or opted into for every signer with `RBAC_DEFAULT_ROLE=editor`. The lattice, `can_assign`, the last-Owner guard and fail-closed-to-Viewer are unchanged. A consequence for the removal semantics: under the new default, removing an Editor or Admin row now reduces authority, and removing a Viewer row no longer raises it; the removal-raises-authority case is still covered under an explicit `editor` default (`removing_a_viewer_assignment_is_not_a_revocation`). Role-change audit, retry and multi-process tests (census work item 6) remain undone. Checked by `cargo test --lib -- rbac role_store auth security_profile admin` (127 passed; two GPU tests matched by the filter fail here for want of a CUDA device).

## Amendment — 2026-12-20, role-change audit (`83b7997a3`)

Census work item 6 is built. Every grant or revoke writes one `role_audit` row (actor, target, old role, new role, time) in the same transaction as the role update, so concurrent changes to one target chain (the second record's old role equals the first's new role). A change that leaves the explicit role unchanged, including a retried DELETE, writes no record; `NULL` means "no explicit assignment", so a revoke records `new_role = NULL`. The table is created idempotently in `RoleStore::new`, the store's own inline-DDL scheme (it has no file under `migrations/`); `audit_for(target)` reads a target's history. Tests (`src/services/role_store.rs`): one record per change, an idempotent retried revoke, two concurrent changes to one target. Checked by `cargo test --lib role_store` (32 passed) and `cargo test --lib rbac` (17 passed). Still not covered: a race between two *processes* (the concurrency test is two tasks on one store, which share one serialised connection), and there is no HTTP surface for reading the audit.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/utils/auth.rs` (`b4b9f7dbe`): `resolve_access_level` now delegates to a new `access_level_from(store, pubkey, is_power_user)` with the same rule (stored role, else Admin for a configured power user, else the store's default), so the `/wss` credential check in `socket_flow_handler::ws_auth` resolves roles exactly as REST does. No gate, bypass or level mapping changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `src/services/role_store.rs` (`46932dcea`): a second append-only table, `unsigned_write_audit`, is created beside `role_audit` with two methods to write and read it; role resolution, assignment and the role audit are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `src/services/role_store.rs` (`cea314a60`): one start-up line now states the effective unassigned-signer default role and its source; parsing, the fail-closed rule, role resolution and mutations are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Amendment — 2026-12-22: two processes on one role store, a route to read the audit, and role changes on open sockets (`a12e720ee`)

This closes the two gaps the amendment of 2026-12-20 named under "Still not covered".

**Two processes (`1a4a51592`).** Five tests in `src/services/role_store.rs` (`two_processes_*`) start two more copies of the test binary, each with its own `RoleStore` on one SQLite file, and release them together round by round. On the previous code all five failed. What they found:

- Role changes ran in deferred transactions that read and then wrote. When the other process committed in between, SQLite refused the write at once with "database is locked", whatever the busy timeout. Two processes changing one target failed in 8 rounds of 8; two Owners removing each other, in 37 to 39 of 40.
- `bootstrap_owner_from_env` looked for a role and then set one in a second transaction. An explicit role assigned by another process in between was overwritten with Owner, or the start failed on the lock (197 to 199 rounds of 200).
- Two processes creating the store on a new file could collide ("table user_roles already exists", 0 to 3 of 200).

The invariants held even so: no run removed the last Owner, and the audit records chained. The loss was refused operations, including an Owner's demotion of an Admin who was granting a role at that moment. Every role write and the store's set-up now take the write lock at the start (`BEGIN IMMEDIATE`), and the bootstrap grants Owner in one transaction only if the key has no role. A second writer waits for the first, up to the connection's 5 s busy timeout, and then reads what it committed. On a deliberately saturated disk that wait can run out (measured: refused after 5,006 ms and more; before the change, after 0 ms), so a caller must still be ready for a storage error; the change is then not made. The racing stores in the tests do not wait for the disk (`f58d843b8`).

**`GET /api/admin/rbac/audit?target=&before=&limit=`.** Read-only and Admin or Owner, by the same `verify_admin` call as `GET /api/admin/rbac/users`, before the query is read. Newest first, 50 records by default and 200 at most; `next_before` reads the next page. A record is `id`, `actor`, `target`, `old_role`, `new_role` and `at`: public keys, role names and a time. A storage failure answers 500 with no detail. `tests/rbac_audit_http_test.rs` covers anonymous (401), unassigned, Viewer and Editor (403), and Admin and Owner (200) callers, each with the route gate in front and with the handler alone, so removing the handler's own check fails the test although the gate would still refuse.

**Open sockets (found by an independent review).** `/wss` read the role once, when the socket authenticated, so an Editor demoted to Viewer went on dragging. Now every drag and pin message reads it first, through `effective_access_level`, the function REST uses; `handle_layout_write` is the only way to those handlers. Reading per message was chosen over closing the sockets of a changed key because it also sees a change made by another process or by editing the store, it needs no register of sockets by key, and a demoted user keeps the read-only view they are still entitled to. The cost is one indexed SQLite read per message, about 60 a second for each held node from our own clients, during which that one connection waits. A hold ends when its owner may no longer drag.

A refusal used to be only logged. The client now receives `layoutWriteRefused` with its role, what is missing and a sentence for the user, which the web client and the headset show. This matters because unlisted signers have been Viewers since 2026-12-20: in production, where nothing sets `RBAC_DEFAULT_ROLE`, they can look but not drag. The server logs the default in force once at start-up ("RBAC: unassigned-signer default role is ..."). `tests/wss_layout_write_roles.rs` drives the real handler over real sockets; on the code before it failed because a demoted Editor was still answered `nodeDragStartAck`. The headset part was written without a Godot binary and has not been run. Not covered: revoking a key or ending a session does not close an open socket.

`unsigned_write_audit` has no read route; this one does not show it.

**Evidence.** Library tests at the code tip, with 8 test threads and the two-process tests among them: 2180 passed, 36 failed, each of which also fails by name on `57e2960d6` (35 need a CUDA device; `a_directory_that_is_not_a_repository_is_an_error_not_a_guess` fails only where the temporary directory is inside a git tree). The two-process tests also passed alone. `cargo test -p vault-core -p vault -p visionclaw-domain`: 1084 passed, 0 failed, 22 ignored (1092 before the vocabulary 2 tests went); `cargo test -p vault --features apply`: 418 passed. `rbac_audit_http_test`, `rbac_concurrent_mutation_http_test`, `unsigned_write_paths_auth`, `adr142_rbac_gate`, `corpus_local_sync`, `relation_edges_golden`, `vault_gate_test` and `wss_layout_write_roles`: all pass. Clippy reports nothing in the lines changed.

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/utils/auth.rs`: `nip98_request_url` now builds the signed address from the server's configured origins (`src/utils/public_origin.rs`) instead of the request's `Host`; its proxy tests sign the address a client dials. The lattice, the default role and the transactions are untouched. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `f58d843b8..fc5075037`:

- `src/models/rbac.rs`: comments only.
- `src/services/role_store.rs`: formatting only.
- `src/utils/auth.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `tests/wss_layout_write_roles.rs`: the test follows the socket rule that a power user's connection ends with the level.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `src/services/role_store.rs`: every committed change of a role signals open sockets to check their caller again. The transactions, the last-Owner guard and the audit records are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`04e751249`)

`src/services/role_store.rs`: the unsigned-write record is read by page, newest first, and serialises. Role lookup, role writes and their defaults are unchanged. Handlers now also take power-user standing from this store (`src/settings/auth_extractor.rs`), which carries the lattice further. The decision holds. Checked by reading the diff.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

ADR-2245 changes one rule stated above: pinning needs the Editor role, not the `POWER_USER_PUBKEYS` list. The lattice, atomic role changes and the per-message role check on open sockets stand. `tests/wss_layout_write_roles.rs` now also pins as an Editor, demotes that Editor on the open socket, and checks that a read-only demo refuses an Editor.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`93dc5f4b5`, wording and tests)

Only comments, a profile description and tests changed. No server behaviour changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fbe0625bc`, server tests hide the card)

The cited tests hide the card unless the run asks for it; the cited code is unchanged.

## Re-verified 2026-12-24 (`b269d7710`, messages name the page)

Drag, pin and unpin messages may name the page; it decides over the number (ADR-2169, item 13).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`65870c13f`, ended grabs and own pins)

A grab the server ended keeps its page; own pins can be taken off when the page is hidden.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`77a5d2b56`, grabs by the client's number)

A drag under way is found by the number the client used for it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e2598329d`, own pins only)

Point 13 narrowed; the cited code holds.

## Re-verified 2026-12-24 (`4cccd2b95`, with #132 and main)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`de2c48f75`, the second candidate)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`46d704421`, Groups stay steady from run to run)

Decisions are plain functions now and drags are tested against the engine; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 14 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

13 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- Persisted per-pubkey roles form Owner(4) > Admin(3) > Editor(2) > Viewer(1) (`src/models/rbac.rs:36-57`, `src/services/role_store.rs:387-420`)
- In force: an unassigned pubkey resolves to the configured default; unset or empty is Viewer, editor opts in (`src/services/role_store.rs:294-311`, `docker-compose.unified.yml:158`)
- Unrecognised values, admin and owner included, fail closed to Viewer (`src/services/role_store.rs:298-309`)
- Any lookup error, including an unparseable stored role, fails closed to Viewer (`src/services/role_store.rs:521-525`, `src/utils/auth.rs:82-88`)
- Assign and remove fold the current-role read, can_assign and the last-Owner guard into one SQLite transaction (`src/services/role_store.rs:566-644`)
- The caller's role is re-read in the transaction; a demotion is refused (409), a promotion does not escalate (2026-09-05, replacing the Decision's 'outside this transaction') (`src/services/role_store.rs:1092-1118`, `src/handlers/admin_rbac_handler.rs`)
- Removal is not revocation, and the API says so (`src/services/role_store.rs:724-739`, `src/handlers/admin_rbac_handler.rs:277-313`)
- No role logic scattered across handlers, no read-then-write of a role outside a transaction (`role_store.rs`, `src/services/room_admission.rs:362`)
- 2026-12-20: every role change writes one audit row in the same transaction; an unchanged role writes none (`src/services/role_store.rs:1025-1049`)
- 2026-12-22: role writes and store set-up take the write lock at the start; the bootstrap grants Owner only to a key with no role (`src/services/role_store.rs:999-1001`)
- 2026-12-22: GET /api/admin/rbac/audit is read-only, Admin or Owner, checked before the query is read, 50 by default and 200 at most, paged by next_before (`src/handlers/admin_rbac_handler.rs`, `tests/rbac_audit_http_test.rs`)
- 2026-12-22: every drag and pin message on /wss reads the role first, handle_layout_write is the only way in, a refusal is answered with layoutWriteRefused, and a hold ends when its owner may no … (`src/handlers/socket_flow_handler/message_routing.rs:56`, `position_updates.rs:330-360`)
- ADR-2245: pinning needs the Editor role, not the power-user list; a read-only demo refuses drags and pins whatever the role (`src/handlers/socket_flow_handler/ws_auth.rs:323-362`)
- 2026-11-20: a bound session key may not change roles (`src/utils/auth.rs:223-229`)

## After the review, 2026-12-26 at `f10325026`

`release_holds` in `position_updates.rs` changed: when a socket closes, the orchestrator is told the holder is gone instead of being told node by node. `handle_layout_write` is still the only way in and still reads the role before every drag and pin. The clauses hold.
