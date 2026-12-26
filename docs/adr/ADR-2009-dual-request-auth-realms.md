---
id: ADR-2009
title: Two request-auth realms coexist — NIP-98 signatures and login-derived session bearers
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [src/utils/auth.rs, src/services/nostr_service.rs, src/middleware/rbac_gate.rs, client/src/services/api/authInterceptor.ts]
owner: jjohare
review_trigger: React client migrating to per-request NIP-98 signing, or any multi-tenant deployment where session-bearer mutations are unacceptable
repo: visionclaw
domain: IDENTITY-authority-chain
lineage: "legacy ADR-011, ADR-142; corrects the aspiration that NIP-98 is the sole request-auth realm"
---

# ADR-2009 — Two request-auth realms coexist — NIP-98 signatures and login-derived session bearers

> **Current state, 2026-12-22.** The agent-events, client-messages, MCP relay and multi-MCP sockets take a signed event only, and a legacy session does not open them. The question the note of 2026-12-21 below leaves open is settled: those sockets moved to NIP-98 (ADR-2058, Amendment of 2026-12-22). What that note says of legacy sessions on REST still holds.

> **Earlier state, 2026-12-21 (its part on the four sockets is replaced by the note above).** **Correction to the Decision.** Legacy sessions are off by default since the amendment of 2026-10-19, so they are not "accepted on REST" unless `VISIONCLAW_LEGACY_SESSIONS` is on. NIP-98 is also not the only realm agents use: the agent-events, client-messages, MCP relay and multi-MCP sockets check only a legacy session, so by default a release build refuses every client there. Whether those sockets move to NIP-98 or are retired is open.

## Context

The original draft of this record claimed NIP-98 was the *sole* request-auth
realm. Adversarial verification refuted it: `verify_access`
(`src/utils/auth.rs`), which `RbacGate` consults for **every** `/api` route
including `WriteGraph` mutations (`rbac_gate.rs:270`), carries an unconditional
legacy fallback authenticating `X-Nostr-Pubkey` + `X-Nostr-Token` headers via
`validate_session` (`src/services/nostr_service.rs:478`). The original verification found React client dependence on this path. The current
interceptor has migrated to per-request signing; see the dated closeout review
below before relying on that historical retirement constraint.

## Decision

Both realms are accepted as live, with an explicit quality ordering. **NIP-98**
(Schnorr per-request signatures + freshness window + single-use replay cache,
ADR-2002) is the primary realm and the only one the XR client and agents use.
**Legacy session bearers** (UUID minted at Schnorr-verified login, expiring
`token_expiry` after `last_seen`, plain-equality check) remain accepted on REST
for the browser client's benefit. This forecloses pretending the estate has
signature-grade non-replayability on the REST surface: a captured session
header pair is replayable until expiry, unlike a NIP-98 token.

## Consequences

- The RBAC lattice binds to the pubkey regardless of realm, so role enforcement
  is uniform; only the *transport credential* strength differs.
- ADR-2002's replay guarantees apply to the NIP-98 realm only — documentation
  and security reviews must not claim them for the whole REST surface.
- Retiring the legacy realm requires the React client to sign per-request
  (NIP-98 or equivalent) first; that migration is the recorded exit path (see
  review_trigger).
- `docs/IDENTITY-authority-chain.md` must present both realms (it does).

## Verification

`src/utils/auth.rs` ~218-260 legacy branch confirmed unconditional and
non-cfg-gated at `e0f8cd896`; `validate_session` expiry window confirmed at
`nostr_service.rs:478-488`; client dependence confirmed across five
`client/src` files (authInterceptor, restClient, endpoints, ldpClient,
contextLoader). Original sole-realm draft deleted by the adversarial verify
pass of wf_0d0794b9-02c; this record replaces it stating the dual-realm truth.

## Closeout extension — 2026-09-04

CP-01/04/05/08. Owner remains jjohare with identity/client/release maintainers. Complete/live is retained for server coexistence. The browser migration review trigger is reached: current API interceptor, settings and LDP source sign NIP-98, and eleven mocked interceptor tests pass. The old verification remains historical; it does not describe current interceptor dependence. Legacy server acceptance remains active. Session age uses mutable last_seen, not an immutable issuance timestamp.

**Acceptance condition:** Inventory every deployed credential consumer, including sockets and external clients; choose a dated compatibility/retirement contract. Verify realm precedence, body binding, effective roles, refresh/logout/revocation, persisted-session restart and rollback through real routes. Reopen on consumer migration, session lifetime/refresh changes or deployment profile changes. See [request realm review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#request-realms-and-deferred-delegation) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/auth-realms-snapshot.json). Client mocks establish header construction only; no session or deployment was changed.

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

**Governed changes since `f326a3b11`:** `client/src/services/api/authInterceptor.ts`
(+75/-27, the NIP-98 signing migration), `src/services/nostr_service.rs` (+79/-9,
shared session-freshness helper) and `src/middleware/rbac_gate.rs` (+12/-11, the
ADR-2012 report-mode de-duplication). `src/utils/auth.rs` is **unchanged** since
`f326a3b11` (`git diff --stat` empty), so the legacy realm is untouched.

**The dual-realm decision still holds — and is still the uncomfortable truth.**
`verify_access` (`src/utils/auth.rs:142`) still carries the unconditional,
non-`cfg`-gated legacy branch: `X-Nostr-Pubkey` at `:277`, `X-Nostr-Token` at
`:289`, accepted via `nostr_service.validate_session(&pubkey, &token)` at `:310`.
`RbacGate` still routes **every** non-public `/api` request through it —
`verify_access(req.request(), &nostr_service, level.clone())` at
`src/middleware/rbac_gate.rs:270` (was `:265`; the +3-line `security_profile`
import shifted it — citation corrected in Context above).

`validate_session` is still at `src/services/nostr_service.rs:478`, so that
citation was already right. Its expiry check has been refactored, not relaxed:
it now delegates to `Self::session_is_fresh(user.last_seen, now,
self.token_expiry)` at `:486`, defined at `:597-599` as
`now.saturating_sub(last_seen).abs() <= token_expiry`. The doc comment at
`:593-595` states the reason — the WebSocket realm (`:585`) now shares the same
helper, so the two cannot drift apart again. Session age is still measured from
the mutable `last_seen` (`:505`), not an immutable issuance timestamp, exactly as
the 2026-09-04 closeout recorded. The bearer remains replayable until expiry;
ADR-2002's guarantees still apply to the NIP-98 realm only.

**Client migration unchanged in substance:** the interceptor signs per request,
but the server-side legacy acceptance is still live, so the review trigger
(retiring the legacy realm) is *not* yet discharged.

**Commands run:** `git diff --stat f326a3b11..HEAD -- src/utils/auth.rs
src/services/nostr_service.rs src/middleware/rbac_gate.rs
client/src/services/api/authInterceptor.ts`; `grep -n` over `auth.rs` for
`X-Nostr-*`/`validate_session`/`verify_access` and over `nostr_service.rs` for
`validate_session`/`last_seen`/`token_expiry`; `awk` line dumps of
`rbac_gate.rs:259-274` and `auth.rs:270-315`.


## Source closeout verification — 2026-09-07

The React graph upgrade now signs its HTTP GET URL and fails before connection if signing is unavailable or declined. The server verifies the NIP-98 carrier before upgrading and never negotiates the credential subprotocol. REST already signed requests. Opaque session issuance, validation and refresh now default off; VISIONCLAW_LEGACY_SESSIONS=1/true explicitly restores compatibility for real unexpired tokens. The dual realm is conditional, superseding earlier claims of unconditional session acceptance. Remaining MCP clients and deployed proxy/reconnect acceptance remain outstanding.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `1ad881cab`:** `client/src/services/api/authInterceptor.ts` lost one line — an `eslint-disable-next-line no-console` directive above the release-mode `console.warn`, which ESLint reported as unused (the config allows `console.warn`). The other governed paths are unchanged.

**Decision unaffected.** A comment deletion; the interceptor's realm selection and the warning it emits are byte-identical. `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-10-02 at e7e6b61d8 (headset NIP-98 behind the prod nginx)

**Governed changes:** `src/utils/auth.rs` gains `nip98_request_url` (`:153`), which is the URL reconstruction that `verify_access` previously did inline: `X-Forwarded-Proto`/`X-Forwarded-Host` first, then `connection_info`. Empty forwarded headers now fall through to `connection_info`. The settings extractor and the `/wss` and `/ws/speech` authenticate URLs share it, and `nip98_proxy_tests` (`:544`) were added. The change exists so that the headset's NIP-98 writes validate behind the prod nginx (owner decision 2026-10-02, Q3). **Decision unaffected.** Both request realms, and which headers each reads, are unchanged. Only the URL that a NIP-98 `u` tag is compared against is now built in one place. Line shifts: `verify_access` moved from `:142` to `:174`, and the cited `:270-315` is now `:281-326`. `verified_commit` moved to the landing commit. Source reading, plus the unit tests named in that commit.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/utils/auth.rs` adds `effective_access_level(pubkey, nostr)` after `resolve_access_level` (+17 lines after line 75; later citations such as `dev_bypass_permitted_for_addr`, cited at `:122`, now sit at `:139`). It resolves the role of a pubkey the gate has *already* verified, using the same `resolve_access_level` path as `verify_access`, so a handler can demand a higher level without re-verifying a single-use NIP-98 token. It maps the dev-mode sentinel to `Admin` only when `dev_full_bypass_active()` is true, which is compile-gated to dev builds. **Decision unaffected.** Both realms and their ordering are unchanged; the new function verifies nothing itself. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at c16b25774 (NIP-98 single verification per request)

**Governed change:** `verify_access` (`src/utils/auth.rs:191`) no longer verifies a NIP-98 token a second time in one request. When the request carries `Authorization: Nostr …` and an outer layer (`RbacGate`, an enclosing `RequireAuth`) already left an `AuthenticatedUser` in the request extensions, it reuses that identity and checks only the required level via `effective_access_level`; extensions are server-side and cannot be populated from headers. Before this, every `RequireAuth` scope under `/api` answered NIP-98 callers 401 "Token replayed" (proved by `tests/rbac_gate_require_auth_stacking_test.rs`, now green). Both realms are unchanged: the reuse applies only to the NIP-98 realm and only to an identity this request already proved; session bearers still verify as before. Line citations into `src/utils/auth.rs` after line 265 shift by +25 (the NIP-98 branch of `verify_access` gains the reuse block; e.g. `nip98_request_url(req)` in that branch moves from `:266` to `:291`); earlier lines are unchanged. The decision holds.

## Re-verification — 2026-10-07 at e48099f28 (401 for missing credentials; dev bypass on the memory cloud)

**Governed change:** in `verify_access` (`src/utils/auth.rs`, legacy-header branch) a request with no credentials at all (no `X-Nostr-Pubkey` or no `X-Nostr-Token`) now gets **401** "Authentication required" instead of 403; 403 stays for an identified caller below the required level. The memory-cloud handler admits every caller under `dev_full_bypass_active()` (ADR-2133 amendment); that predicate is unchanged, compile-gated to debug/`dev-auth` builds and refused at boot in release. Every caller in the tree accepts 401 or 403 alike (`UnifiedApiClient` retry rule, the memory-cloud client, `adr142_rbac_gate`, `rec1_route_guard`, the stacking test). Verified with `cargo test --lib -- auth rbac memory_cloud` (69 pass) and those integration tests plus `memory_cloud_auth_test` (all pass). The decision holds.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/services/nostr_service.rs`: `io::Error::other`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/services/nostr_service.rs`: since the recorded commit: `io::Error::other` (lint), plus a repair of the `redis` feature build (cfg-gated locals that the redis path reads, a missing import); the default build is unchanged.

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Amendment — 2026-10-19

Re-verified at `b4a175412`. **The Decision's second realm is conditional, and the Decision text is amended to say so**: "Legacy session bearers ... remain accepted on REST" holds only when `VISIONCLAW_LEGACY_SESSIONS` is `1` or `true`. The default is off. The 2026-09-07 source-closeout above recorded this, but the Decision and Verification sections still described an unconditional realm; `implementation_status` stays `complete` because the conditional coexistence is what is implemented. Governing doc updated in the same change: `docs/IDENTITY-authority-chain.md` (session-token section, REST-gate paragraph, trust-chain table row, dev-bypass and line citations).

**Evidence.**
- Flag: `legacy_sessions_enabled(value)` accepts only `1`/`true` (`src/services/nostr_service.rs:115`), captured once at construction from `VISIONCLAW_LEGACY_SESSIONS` (`:174-175`). When off, login returns `session_token: None` (`:439`, `:732`), and `validate_session` (`:510-512`), `get_session` (`:611-613`) and `refresh_session` (`:527`) refuse. Test: `nostr_service.rs:839-859`.
- Realm order in `verify_access` (`src/utils/auth.rs:191`): dev full bypass (debug/`dev-auth` builds only, `:211-221`), triple-gated dev bearer (`:221-260`), NIP-98 `Authorization: Nostr` with reuse of an identity an outer layer already proved (single-use replay cache protected), then the legacy header branch (`:329-365`), which has no `cfg` gate but now fails with 401 "Invalid or expired session" unless legacy sessions are on. `RbacGate` still routes every non-public `/api` request through it (`src/middleware/rbac_gate.rs:286`); the gate now classifies `req.match_info()` (the path the router matches), not the raw URI (`:64-71`, `:262`).
- The browser client has migrated: `getAuthHeaders` signs NIP-98 per request (`client/src/services/api/authInterceptor.ts:60-77`); the only other header it can send is the dev-mode `Bearer dev-session-token` plus `X-Nostr-Pubkey` (`:63-67`). No `X-Nostr-Token` is sent from `client/src`, and the XR client holds no session-token path (grep of `xr-client`: none).
- Unchanged and still true: session age is measured from the mutable `last_seen` (`nostr_service.rs:518`, freshness helper `:634`); the check is plain string equality (`:519`); the RBAC lattice binds to the pubkey whichever realm authenticated (`effective_access_level`, `auth.rs:85`); a missing credential is 401, an insufficient level 403.

**Consequence for the record.** Where this record says the REST surface "cannot claim signature-grade non-replayability", that is now a property of a deployment that opts in, not of the default. Retiring the realm is a deletion of the legacy branch and `VISIONCLAW_LEGACY_SESSIONS`, no longer a client migration; the remaining blocker is any external or MCP consumer still presenting `X-Nostr-Token`, which no in-tree inventory covers. Not verified here: `/wss`, whose credential handling moved to ADR-2058 (signed subprotocol; `?token=` rejected in release, `http_handler.rs:151-213`) and which `IDENTITY-authority-chain.md` ("WebSocket / XR client auth") still describes in its pre-ADR-2058 form; that section needs its own pass.

## Re-verification — 2026-10-31 (`493148a3c`)

The only governed-path change since `2107637d6` is `493148a3c`: the `PROD_WS` nginx marker in `src/utils/auth.rs`'s `#[cfg(test)] mod nip98_proxy_tests` now includes `ws/presence`, matching `nginx.production.conf` after `6d412afa7`. It is a test-only change; production code and this record's decision are unchanged. `cargo test --lib` at `493148a3c` passed 1826, 0 failed. Re-run: `git diff 2107637d6..493148a3c -- src/utils/auth.rs`.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 493148a3c..b188b0397` over `src/utils/auth.rs`, `src/services/nostr_service.rs`, `client/src/services/api/authInterceptor.ts`). **A third request signer exists, and the realm order and status-code evidence above are incomplete.** ADR-2205 (amends this record) lets a browser bind one ephemeral key per session with one real signature; REST calls and `/wss` upgrades are then signed by that key, which names the principal in a signed `session` tag. `verify_access` now calls `verify_nip98_identity` (`nostr_service.rs:797`), which resolves the principal before any user is created, so the session key is never a user in its own right. Consequences for the evidence above: (1) the realm is still NIP-98 `Authorization: Nostr`, each event single-use under the same freshness window and replay cache, but the signer may be the bound key; (2) there are two new refusals besides 401 and 403: `401 session_key_expired` (`auth.rs` `session_key_expired_response`, the client re-binds once) and `403 session_key_scope` (`session_key_denied`), which bars a session key from binding keys, API-key management, non-GET `/api/admin/rbac` and the Solid proxy; (3) on the client, `computeAuthHeaders` (`authInterceptor.ts`; the function the evidence above calls `getAuthHeaders`) still signs per request through `nostrAuth.signRequest` (`:76`), which now picks the bound session key (`nostrAuthService.ts:326-339`, `signWithSessionKey` `:490`) unless the route needs the real signer (`requiresRealSigner`, `:214`); the interceptor diff itself is the dev bearer read from `nostrAuth.getDevSessionToken()` (`:64`, value still `dev-session-token`), `onSessionKeyExpired` wired to `rebindSessionKey()` (`:136`) and an identity provider for GET coalescing (`:141`). Unchanged and re-checked in `nostr_service.rs`: the legacy realm is still default-off, `legacy_sessions_enabled` (`:158`, accepts only `1`/`true`) is captured once from `VISIONCLAW_LEGACY_SESSIONS` (`:297`), login returns `session_token` only when it is on (`:562`, `:1076`), and `validate_session` (`:633`), `refresh_session` (`:649`) and `get_session` (`:734`) refuse when it is off; the freshness rule is `session_is_fresh` (`:757`) over `last_seen`. The legacy anchors cited above (`:115`, `:174-175`, `:439`, `:732`, `:510-512`, `:518-519`, `:527`, `:611-613`, `:634`) have moved to the anchors given in this paragraph. Unchanged: the legacy realm stays off by default, the RBAC lattice binds to the principal pubkey, `has_permission` (`auth.rs:41`) is untouched, and a missing credential is 401. Line anchors after `auth.rs:150` have moved (`verify_access` now begins at `:260`; the dev bearer is accepted at `:307`). `docs/IDENTITY-authority-chain.md` already carries the session-key section ("Browser session keys (ADR-2205)", `:95`). Decision holds as amended by ADR-2205.

## Re-verification — 2026-11-21 (`78e19c8da`)

`git diff b188b0397..78e19c8da -- src/utils/auth.rs src/services/nostr_service.rs src/middleware/rbac_gate.rs client/src/services/api/authInterceptor.ts` touches one function: `update_user_api_keys` (`nostr_service.rs:607`) now patches the stored provider keys (absent leaves a key unchanged, empty string clears) instead of replacing the record (W3-02). No realm, freshness, session-key or RBAC line changed. Every `nostr_service.rs` anchor cited after `:607` in the amendments above has moved down by 14 lines (`validate_session` `:647`, `refresh_session` `:663`, `get_session` `:748`, `session_is_fresh` `:771`, `verify_nip98_identity` `:811`). Decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/utils/auth.rs` (`b4b9f7dbe`): `resolve_access_level` now delegates to a new `access_level_from(store, pubkey, is_power_user)` with the same rule (stored role, else Admin for a configured power user, else the store's default), so the `/wss` credential check in `socket_flow_handler::ws_auth` resolves roles exactly as REST does. No gate, bypass or level mapping changes.
- `src/services/nostr_service.rs` (`b4b9f7dbe`) gains two `#[cfg(test)]` hooks (`age_session_for_test`, `token_expiry_for_test`); no production code changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/utils/auth.rs`: `nip98_request_url` now builds the signed address from the server's configured origins (`src/utils/public_origin.rs`) instead of the request's `Host`; its proxy tests sign the address a client dials. `src/services/nostr_service.rs`: the login that mints a legacy session takes only a fresh, single-use NIP-98 event for its own address. Sessions stay off by default, and four program sockets no longer take one (ADR-2058). A session's user is now found from its token alone (`session_user`, `get_session`): `X-Nostr-Pubkey` is read nowhere, and the informational `/api/auth/nostr` reads that accepted it without proof answer 401. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`nostr_service.rs`: identities are the parsed, lower-case key wherever they are stored or compared; a browser session key cannot log in, whether or not its event names the user it is bound to; an open socket can ask whether a session key is still bound. `rbac_gate.rs`: as recorded in ADR-2011. Both realms and their order are unchanged. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

At `8ee26bea9` one log macro path in `nostr_service.rs` changed so that the `redis` feature compiles; `cargo check --features redis` passes. No behaviour changes.

## Re-verification — 2026-12-22 (`ec434f62f`)

`src/services/nostr_service.rs`: a logout now signals the open sockets to look at their caller again (`src/services/standing.rs`). One added line; both realms and their order are unchanged. The decision holds. Checked by reading the diff, and by the socket test that logs a session out.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

`rbac_gate.rs`: exporting a graph now needs a signed-in caller rather than an Editor (ADR-2245). Both sign-in realms are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`da419449e`, what waits when the person changes)

`authInterceptor.ts`: when a signature cannot be had, the request still goes out without one, as before; it is now marked, so that the client does not take a 401 to it for a refusal of the person. Both sign-in realms and the headers are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`8defe02e4`, voice on a local network)

`nostr_service.rs`: the part that finds whose request a validated token makes it is its own function, now shared with the answer to a challenge. Both realms and the session-key rules are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 9 clauses hold, 0 differ, 1 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

4 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- NIP-98 is the only one of the two realms agents use

**Holds**

- NIP-98 is the primary realm: per-request Schnorr signature, freshness window, single use (`src/utils/auth.rs:332-420`, `src/services/nostr_service.rs:814`)
- The legacy realm is off by default; only 1/true turns it on; when off no token is issued and validate, refresh and lookup refuse (`nostr_service.rs:159`, `docker-compose.unified.yml:16`)
- When on, a UUID session expires token_expiry after last_seen, is compared by plain equality and is replayable until expiry (`nostr_service.rs:536`, `auth.rs:423-467`)
- NIP-98 is the only one of the two realms the XR client uses **But:** a development build may also use the development token. (`xr-client/scripts/graph_scene.gd:3563-3568`)
- Agent-events, client-messages, MCP relay and multi-MCP sockets take a signed event only (note of 2026-12-22) (`src/handlers/socket_flow_handler/ws_upgrade.rs:96-142`, `src/agent_events/ingest.rs:245`)
- The RBAC lattice binds to the pubkey whichever realm authenticated; missing credential 401, insufficient level 403 (`auth.rs:396`, `src/middleware/rbac_gate.rs:312`)
- Amendment of 2026-11-20 (ADR-2205): a bound session key signs as its principal; 401 session_key_expired and 403 session_key_scope (`nostr_service.rs:847-905`, `auth.rs:223-246`)
- The browser signs per request and sends no legacy session token (`client/src/services/api/authInterceptor.ts:51-72`)
- IDENTITY-authority-chain.md presents both realms (`docs/IDENTITY-authority-chain.md:76-90`, `nostr_service.rs`)
