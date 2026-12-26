---
id: ADR-2012
title: Development token and RBAC report mode have distinct activation gates
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []                   # legacy ADR-011 dev-bypass clause distilled — not in this tree; see lineage
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [src/utils/auth.rs, src/middleware/rbac_gate.rs]
owner: jjohare
review_trigger: any change to the dev-auth feature gate, DEV_AUTH_LOOPBACK handling, or the report-mode ack check
repo: visionclaw
domain: IDENTITY-authority-chain
lineage: Distils legacy ADR-011's dev-bypass exception clause; a Codex HIGH finding fenced the literal token behind three compiled-out gates.
---

# ADR-2012 — Development token and RBAC report mode have distinct activation gates

## Context

Local development needs an auth shortcut, but ADR-011's dev-bypass clause was dangerous: a Codex
HIGH finding showed `Bearer dev-session-token` with an arbitrary `X-Nostr-Pubkey` previously
satisfied the whole lattice — including Admin — on any request. Separately, a stray
`RBAC_GATE_MODE=report` env var could silently downgrade all auth denials to logs in production.
Both are foot-guns that must be structurally unreachable in a release build.

## Decision

The `Bearer dev-session-token` bypass (with arbitrary `X-Nostr-Pubkey`) fires only under **all
three** of: a debug or dev-auth build, runtime `DEV_AUTH_LOOPBACK=1`, and a loopback peer
address. RBAC report-mode refuses to disable enforcement unless it is acknowledged — a debug
build, or `RBAC_REPORT_MODE_ACK` equal to today's UTC date — otherwise it logs the refusal and
stays in `Enforce`. The token is absent only when neither debug assertions nor dev-auth is enabled;
report mode can be deliberately activated in a non-debug build with its dated ack.

## Consequences

- Developers must set `DEV_AUTH_LOOPBACK=1` and hit the server from loopback for the shortcut;
  a remote peer or unset flag is rejected with a warning.
- Report-mode checks acknowledgement at construction; it does not automatically
  expire in an already-running middleware instance at UTC midnight.
- The bypass code still ships in release binaries but is fenced (feature + runtime + peer), so it
  is dead unless all gates are opened — complementary to the SECURITY release-env boot-abort (ADR-2026).
- Absorbs the SECURITY-profiles report-mode dated-ack facet — cross-ref SECURITY ADR-2027.

## Verification

Re-checked at `4024ac777` (2026-10-19): `src/utils/auth.rs:139` `dev_bypass_permitted_for_addr`
requires `DEV_AUTH_LOOPBACK=1` (`:140`) and a loopback peer; the acceptance site (`:227` onward) gates on
it and rejects with a warning otherwise. `src/middleware/rbac_gate.rs:92` `GateMode::from_env` returns
`Report` only when the acknowledgement holds (debug build or `RBAC_REPORT_MODE_ACK` = today's UTC
date), else logs the refusal (`:106`) and returns `Enforce` (`:95`, `:110`). The 2026-10-18 routed-path
change in this file (ADR-2011 amendment) does not touch the bypass or the mode gate.
Governing doc: `docs/IDENTITY-authority-chain.md`.

## Closeout extension — 2026-09-04

CP-01/04/08. Owner remains jjohare with authentication/release maintainers. Implementation is partial against the original release-unreachability and midnight-expiry claims. The literal token is gated by debug-or-dev-auth compilation, explicit runtime opt-in and the observed peer being loopback. Report mode is different: a non-debug build may enable it with a current-date acknowledgement and retain it for that middleware instance. The full dev-mode bypass in ADR-2039 is also separate and peer-agnostic.

**Acceptance condition:** Define the effective profile across feature set, all bypass/report controls, role fallbacks, peer/proxy handling and public route exceptions. Test missing versus zero-valued variables, report-mode construction/date rollover/restart, ownerless/error paths and production artefact promotion. Bind configuration and binary identity to the same pre-listener acceptance receipt. Reopen on any security-relevant setting, build feature, route exception or fallback. See the [profile review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/role-authority.md#profile-claims-and-effective-policy) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/security-profile-snapshot.json). The prior nine helper cases retain matching source hashes; no new live profile or network test ran.

## Acceptance progress — 2026-09-05

**Implemented.** New module `src/config/security_profile.rs`, called from
`src/main.rs` immediately before `HttpServer::new`/`bind`.

The reproduced gap — the literal dev token is triple-gated, but **report mode is
not**: a non-debug build can disable RBAC enforcement with a current-date
acknowledgement and retain it for that middleware instance — is closed at boot.
`evaluate_effective_profile(env, build, today)` is a pure function over an
injected environment snapshot, the build identity and the UTC date, so the whole
acceptance matrix runs as unit tests with no global state.

Findings, each fatal in a production artefact (no `debug_assertions`, no
`dev-auth`) and reported-only in a development build:
`ForbiddenDevVariable` (presence, not truthiness — `SETTINGS_AUTH_BYPASS=0` is a
rejection, and `DEV_AUTH_LOOPBACK` is now in the set, which ADR-2026's
`SUSPECT_ENVS` did not cover), `DevelopmentNodeEnvInContainer`,
`AllowSkipAuthArgv`, `DevAuthFeatureInArtefact`, `ReportModeRequested`
(acknowledged or not) and `ProfileDrift` / `UnknownDeclaredProfile`.

**Tests.** `cargo test --lib --no-default-features security_profile` — 29
passed, 0 failed. The missing-versus-zero-valued matrix is explicit: `VAR=0`,
`VAR=""` and `VAR=1` all reject, a missing variable does not. Report mode is
covered at construction, across the date rollover (yesterday's acknowledgement
no longer acknowledges; a future date does not pre-authorise), and on restart
(the same environment evaluated on two dates gives two answers).

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2012-2038-security-profile.txt`.

**Remains open.** Binary identity is asserted from `cfg!` flags, not from an
image digest — binding configuration and artefact identity to one pre-listener
receipt still needs a build-side step. Peer/proxy handling and the full REST +
WebSocket paths are unexercised. No live profile or network test ran.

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

**Governed changes since `f326a3b11`:** `src/middleware/rbac_gate.rs` (+12/-11)
only; `src/utils/auth.rs` is unchanged. The change is this record's own
acceptance work landing: the dated-acknowledgement rule now has exactly one
implementation.

**Gate 1 — the dev token is still triple-gated.**
`dev_bypass_permitted_for_addr` at `src/utils/auth.rs:122` (cited `:82` above —
that citation predates the file's growth and is corrected here) requires
`DEV_AUTH_LOOPBACK` at `:123` **and** a loopback peer; `dev_bypass_permitted`
wraps it at `:139` using `req.peer_addr()`. The acceptance site is
`:188-206` (cited `:130-144`): `Bearer dev-session-token` at `:188` is accepted
only when `dev_bypass_permitted(req)` holds (`:189`), else it warns and falls
through (`:200-205`). The whole block is inside the `#[cfg(any(debug_assertions,
feature = "dev-auth"))]` fence, so it is compiled out of a production artefact.

**Gate 2 — report mode no longer has its own copy of the rule.**
`GateMode::from_env` at `src/middleware/rbac_gate.rs:83-103` (cited `:80`) now
calls `report_mode_requested(&EnvSnapshot::from_process())` at `:85` and returns
`Enforce` immediately when unset (`:86`); the unacknowledged path still logs the
refusal and returns `Enforce` at `:95-101`. `report_acknowledged` at `:111-118`
(cited `:105-110`) delegates to
`config::security_profile::report_mode_acknowledged(env, BuildIdentity::current(),
&today)`. The construction-time capture is unchanged — the consequence about
non-expiry at UTC midnight still stands — but reaching it in a production
artefact is now impossible: `assert_effective_profile_or_exit`
(`src/main.rs:876`) rejects `RBAC_GATE_MODE=report` before the listener binds.

**Status stays `partial`:** binary identity is still asserted from `cfg!` flags
rather than an image digest, and no live profile or network test has run.

**Commands run:** `git diff f326a3b11..HEAD -- src/utils/auth.rs
src/middleware/rbac_gate.rs`; `grep -n` over `auth.rs` for
`dev_bypass_permitted_for_addr|DEV_AUTH_LOOPBACK|dev-session-token`; `awk` dumps
of `auth.rs:185-210` and `rbac_gate.rs:75-124`; `grep -n
assert_effective_profile_or_exit src/main.rs`; `cargo test --lib
--no-default-features security_profile` → **37 passed, 0 failed** (1230 filtered
out).

## Re-verification — 2026-10-02 at e7e6b61d8 (headset NIP-98 behind the prod nginx)

**Governed changes:** `src/utils/auth.rs` gains `nip98_request_url` (`:153`), which is the URL reconstruction that `verify_access` previously did inline: `X-Forwarded-Proto`/`X-Forwarded-Host` first, then `connection_info`. Empty forwarded headers now fall through to `connection_info`. The settings extractor and the `/wss` and `/ws/speech` authenticate URLs share it, and `nip98_proxy_tests` (`:544`) were added. The change exists so that the headset's NIP-98 writes validate behind the prod nginx (owner decision 2026-10-02, Q3). **Decision unaffected.** The dev-session-token branch and `dev_bypass_permitted` are byte-identical. Their lines moved from `:185-210` to `:217-242`; `:82` and `:122` are unchanged. `verified_commit` moved to the landing commit. Source reading, plus the unit tests named in that commit.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `src/utils/auth.rs` adds `effective_access_level(pubkey, nostr)` after `resolve_access_level` (+17 lines after line 75; later citations such as `dev_bypass_permitted_for_addr`, cited at `:122`, now sit at `:139`). It resolves the role of a pubkey the gate has *already* verified, using the same `resolve_access_level` path as `verify_access`, so a handler can demand a higher level without re-verifying a single-use NIP-98 token. It maps the dev-mode sentinel to `Admin` only when `dev_full_bypass_active()` is true, which is compile-gated to dev builds. **Decision unaffected.** No new bypass: the dev token is still triple-gated, and the sentinel mapping is inert outside the dev-mode bypass. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at c16b25774 (NIP-98 single verification per request)

**Governed change:** `verify_access` (`src/utils/auth.rs:191`) no longer verifies a NIP-98 token a second time in one request. When the request carries `Authorization: Nostr …` and an outer layer (`RbacGate`, an enclosing `RequireAuth`) already left an `AuthenticatedUser` in the request extensions, it reuses that identity and checks only the required level via `effective_access_level`; extensions are server-side and cannot be populated from headers. Before this, every `RequireAuth` scope under `/api` answered NIP-98 callers 401 "Token replayed" (proved by `tests/rbac_gate_require_auth_stacking_test.rs`, now green). The dev bypasses still return before the NIP-98 branch, so the triple gate is unaffected. Line citations into `src/utils/auth.rs` after line 265 shift by +25 (the NIP-98 branch of `verify_access` gains the reuse block; e.g. `nip98_request_url(req)` in that branch moves from `:266` to `:291`); earlier lines are unchanged. The decision holds.

## Re-verification — 2026-10-07 at e48099f28 (401 for missing credentials; dev bypass on the memory cloud)

**Governed change:** in `verify_access` (`src/utils/auth.rs`, legacy-header branch) a request with no credentials at all (no `X-Nostr-Pubkey` or no `X-Nostr-Token`) now gets **401** "Authentication required" instead of 403; 403 stays for an identified caller below the required level. The memory-cloud handler admits every caller under `dev_full_bypass_active()` (ADR-2133 amendment); that predicate is unchanged, compile-gated to debug/`dev-auth` builds and refused at boot in release. Every caller in the tree accepts 401 or 403 alike (`UnifiedApiClient` retry rule, the memory-cloud client, `adr142_rbac_gate`, `rec1_route_guard`, the stacking test). Verified with `cargo test --lib -- auth rbac memory_cloud` (69 pass) and those integration tests plus `memory_cloud_auth_test` (all pass). The decision holds.

## Re-verification — 2026-10-31 (`493148a3c`)

The only governed-path change since `4024ac777` is `493148a3c`: the `PROD_WS` nginx marker in `src/utils/auth.rs`'s `#[cfg(test)] mod nip98_proxy_tests` now includes `ws/presence`, matching `nginx.production.conf` after `6d412afa7`. It is a test-only change; production code and this record's decision are unchanged. `cargo test --lib` at `493148a3c` passed 1826, 0 failed. Re-run: `git diff 4024ac777..493148a3c -- src/utils/auth.rs`.

## Accepted residual risk — 2026-11-06 (security review of the ADR-2184 REST visibility gate)

The security review of the REST visibility gate (ADR-2184 precondition, branch `feat/gv-server`) found that the loopback gate's third condition is weaker than its name suggests. The check is `peer_addr().is_loopback()` (`src/settings/auth_extractor.rs:36-56`, `:200-220`; corrected 2026-11-06 — an earlier revision of this note cited a non-existent `src/middleware/auth_extractor.rs`), the TCP peer, not the original client. Behind a reverse proxy on the same host every client arrives from loopback, so with `DEV_AUTH_LOOPBACK=1` set, any client can present `Bearer dev-session-token` with an `X-Nostr-Pubkey` of its choosing and be treated as that pubkey: it reads that owner's private nodes on REST and `/wss` alike.

Operator decision (2026-11-06): accepted as is for dev. Release builds compile the path out (ADR-2037, ADR-2086), so production is unaffected. The dev host must not be published through a same-host reverse proxy while `DEV_AUTH_LOOPBACK=1` is set. Revisit if a dev or staging host is ever exposed beyond the operator's LAN; the fix would be to gate on the forwarded client address from a trusted proxy, or to refuse the dev token whenever a `Forwarded` / `X-Forwarded-For` header is present.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 493148a3c..b188b0397 -- src/utils/auth.rs`; the proxy change is `0df0fce98`, 2026-11-19). **The 2026-11-06 accepted residual risk is now partly closed, and the `dev_bypass_permitted` description above is incomplete.** `dev_bypass_permitted(req)` (`auth.rs:164`) no longer wraps the peer check alone: after `dev_bypass_permitted_for_addr(req.peer_addr())` (`:139`) it requires every address in `X-Real-IP` and `X-Forwarded-For` to parse and be loopback, checking every hop (a client can prepend `127.0.0.1`) and refusing an unparsable entry. A same-host reverse proxy (the dev nginx on :3001 to 127.0.0.1:4000) therefore no longer carries a remote or container-network client through the bypass when it forwards the client address. Every acceptance site now uses the request-level gate: `verify_access` (`auth.rs:307`), the settings extractor (`src/settings/auth_extractor.rs:39`, `:201`) and the `/wss` handshake (`http_handler.rs:423`, was peer-only). **What stays open:** `Forwarded` (RFC 7239) is not read, and a proxy that forwards neither `X-Real-IP` nor `X-Forwarded-For` is still indistinguishable from a local client, so the note's rule that the dev host must not sit behind a same-host proxy that strips these headers stands. `nginx` header forwarding was not observed on a running proxy. The triple gate itself (build feature, `DEV_AUTH_LOOPBACK=1`, loopback) is unchanged. Governing doc updated in the same change: `docs/IDENTITY-authority-chain.md` ("Dev-auth triple gate"). Decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `src/utils/auth.rs` (`b4b9f7dbe`): `resolve_access_level` now delegates to a new `access_level_from(store, pubkey, is_power_user)` with the same rule (stored role, else Admin for a configured power user, else the store's default), so the `/wss` credential check in `socket_flow_handler::ws_auth` resolves roles exactly as REST does. No gate, bypass or level mapping changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/utils/auth.rs`: `nip98_request_url` now builds the signed address from the server's configured origins (`src/utils/public_origin.rs`) instead of the request's `Host`; its proxy tests sign the address a client dials. The three conditions of the bypass are unchanged. The development token now always signs in as `dev-user`; it no longer takes the key a header names. The decision holds.

## Re-verification — 2026-12-22 (`e2d81189c`)

`rbac_gate.rs` changes only as recorded in ADR-2011. One effect here: where `RBAC_PUBLIC_READS` is off, the gate no longer signs a development caller in on the five `/api` sockets; those open to such a caller only under `ALLOW_INSECURE_DEFAULTS`, as every other socket does. No gate of the bypass is widened. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

`rbac_gate.rs` gains the export rule (ADR-2245). The development token and report mode are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 9 clauses hold, 1 differ, 0 cannot be shown from the source, 3 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

2 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- "The development token always signs in as `dev-user`" is true for REST only. In a development build both sockets take the name the client gives (`filter_auth.rs:173`, `speech_socket_handler.rs:971`). (VC-DEV-SOCKET-IDENTITY)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- Gate 1: the dev-session-token code exists only in a debug or dev-auth build (`src/utils/auth.rs:309`, `src/handlers/socket_flow_handler/filter_auth.rs:164`)
- Gate 2: runtime DEV_AUTH_LOOPBACK=1 **But:** `true` counts as well. (`src/utils/auth.rs:171-176`)
- Gate 3: a loopback peer address (`src/utils/auth.rs:177-181`, `auth.rs:527`)
- Amendment 2026-11-20: every address in X-Real-IP and X-Forwarded-For must be loopback, and an unparsable entry is refused (`src/utils/auth.rs:195-213`)
- Amendment 2026-11-20: every acceptance site uses the request-level gate (`src/utils/auth.rs:317`, `src/settings/auth_extractor.rs:42`)
- A refused token is rejected with a warning (`src/utils/auth.rs:322-327`, `src/settings/auth_extractor.rs:43-47`)
- RBAC report mode stays in Enforce unless acknowledged by a debug build or RBAC_REPORT_MODE_ACK equal to today's UTC date, and logs the refusal (`src/middleware/rbac_gate.rs:97-132`, `src/config/security_profile.rs:569-590`)
- The acknowledgement is checked at construction and does not expire in a running middleware instance (`src/middleware/rbac_gate.rs:227-242`)
- Acceptance work: presence of any forbidden dev variable, a dev-auth artefact, --allow-skip-auth or profile drift is fatal in a non-debug artefact before the listener binds (`src/config/security_profile.rs:60-65`, `src/main.rs`)
