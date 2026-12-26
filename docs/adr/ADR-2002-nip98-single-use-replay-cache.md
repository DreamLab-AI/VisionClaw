---
id: ADR-2002
title: NIP-98 replay protection is a two-layer scheme with a single-use cache
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/utils/nip98.rs, docs/SECURITY-profiles.md]
owner: jjohare
review_trigger: horizontal scaling of the backend (replicas/load balancer), or any change to TOKEN_MAX_AGE_SECONDS
repo: visionclaw
---

# ADR-2002 — NIP-98 replay protection is a two-layer scheme with a single-use cache

## Context

NIP-98 validation enforced only a ±60 s freshness window plus method/URL binding.
A captured signed mutation could be replayed freely for its whole validity window;
the XR client's "single-use NIP-98" comment was aspirational. Both 2026-08-31
external reviews flagged this; the sense-check swarm confirmed no event-id cache
existed anywhere in `src/`.

## Decision

Replay resistance is the freshness window **plus** a process-wide single-use
event-id cache (`src/utils/nip98.rs`). The id is claimed atomically under one
lock only **after** full validation, so failed signatures/URL/method/freshness
checks cannot burn a legitimate id. Cache bookkeeping uses monotonic `Instant`
(TTL 2× the window); a hard cap of 100 000 live entries **fails closed** via
`ReplayCacheFull` — we never evict a live entry, because eviction would hand a
flooder a replay primitive. The cache is **process-local by design**: replay
protection does not span replicas.

## Consequences

- Every NIP-98 call site inherits replay protection automatically because all
  validation funnels through `validate_nip98_token()`.
- Under a sustained valid-signature flood the server rejects new auth
  (availability cost) rather than growing memory or permitting replay.
- Horizontal scaling requires shared state (e.g. Redis) or sticky routing
  before the single-process invariant can be relaxed — see the review trigger.
- `docs/SECURITY-profiles.md` invariant 4 records the scheme; weakening either
  layer re-opens replay-within-60s.

## Verification

`cargo test --lib nip98` → 26 passed at `e78e958fa`, including barrier-race
atomicity (16 threads, exactly one winner), cap-boundary fail-closed on an
isolated map, expired-entry reclaim, and non-burning of ids on failed
signature/URL/method/freshness. Two codex adversarial rounds (round 1 BLOCK →
fixed; round 2 concerns closed by the cap-boundary test + prune-clamp fix).

## Closeout extension — 2026-09-04

CP-04/05/08. Owner remains jjohare with authentication/runtime maintainers. Current helper source preserves atomic claim after validation, bounded capacity and process-local state. Six isolated claim assertions pass, including no live eviction and exact-TTL reuse. Historical complete/live declarations remain scoped to the cache decision; no deployed or full-signature re-certification is implied.

**Acceptance condition:** Test combined wall-clock freshness and monotonic expiry at exact boundaries and clock steps; retain explicit restart/replica policy. Define route-specific body binding because the validator compares payload only when both supplied body and tag exist. Trace token consumption through user resolution, authorisation and mutation failure; specify fresh-token retries and application idempotency after response loss. Verify capacity failure handling without opening an authentication fallback. Reopen on window/TTL, scaling, route body handling, retry or cache lifecycle changes.

See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/runtime-ingress.md#visionclaw-replay-and-operation-boundaries), [reproducer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/replay-cache-probe.py) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/replay-cache-probe.json). The extracted helper test does not exercise signatures, mutex concurrency, HTTP mutation or a deployed service; historical tests remain separately identified.

## Acceptance progress — 2026-09-05

**Implemented.** `src/utils/nip98.rs`. (1) Route-specific body binding is now a
declared policy: `BodyBinding::{NoBody, Required, RequiredWhenTagged}` plus
`validate_nip98_token_bound(...)`. The reproduced gap — the validator compared
the payload hash *only when both a supplied body and a `payload` tag existed*,
so a token minted without the tag authenticated any body — is closed under
`Required`, which rejects a body with no tag (`PayloadHashMissing`) and a tag
with no body (`PayloadHashMismatch`); `NoBody` rejects a stray tag
(`UnexpectedPayloadHash`). `validate_nip98_token` keeps the legacy
`RequiredWhenTagged` semantics so the three existing callers are unchanged;
`BodyBinding::default()` is `Required`, so a newly written route is strict.
(2) Exact-boundary freshness/expiry: the TTL is half-open (replay at
`TTL - 1ns`, claimable at exactly `TTL`), a re-claim restarts the TTL, a
backward monotonic step cannot expire an entry, and `REPLAY_CACHE_TTL` is
asserted equal to `2 x TOKEN_MAX_AGE_SECONDS`. (3) Capacity: the last slot is
usable, the next fails closed with `ReplayCacheFull`, a full cache still detects
a replay, no live entry is evicted, and expiry frees capacity. A binding
rejection happens before the claim, so it does not burn the event id.

**Tests.** `cargo test --lib --no-default-features nip98` — 15 new cases, all
pass (whole-crate run: 1254 passed, 0 failed).

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2002-2009-nip98.txt`.

**Remains open.** Restart/replica policy is unchanged (process-local cache;
horizontal scaling still needs shared storage or sticky routing). Token
consumption through user resolution, authorisation and mutation failure, and
application idempotency after response loss, are not exercised — those need a
running server. No route has yet been migrated to `BodyBinding::Required`; that
is a per-route decision requiring the deployed client to mint payload tags.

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

**Governed changes since `f326a3b11`:** `src/utils/nip98.rs` (+383/-3, the
`BodyBinding` work recorded above) and `docs/SECURITY-profiles.md` (+95, the
2026-09-05 remediation section). Both are additive; neither weakens a layer.

**Both layers still hold at HEAD.** The freshness window is
`TOKEN_MAX_AGE_SECONDS = 60` (`nip98.rs:169`) checked symmetrically at
`:423`/`:428`. The single-use claim is still the *last* step of validation:
signature `verify()` at `:511-512`, then `claim_event_id(&nip98_event.id,
Instant::now())` at `:520` — so a failed signature, URL, method, freshness or
body-binding check cannot burn a legitimate event id. `claim_in`
(`:245-277`) still runs check→prune→cap→insert under one lock; the cap is
`REPLAY_CACHE_MAX_ENTRIES = 100_000` (`:198`) and returns
`Nip98ValidationError::ReplayCacheFull` at `:272` rather than evicting a live
entry. `REPLAY_CACHE_TTL` is still `2 × TOKEN_MAX_AGE_SECONDS` (`:178`). The
cache remains a process-global `HashMap` behind one mutex — process-local by
design, so the horizontal-scaling review trigger is unchanged.

`docs/SECURITY-profiles.md` invariant 4 (`:193-200`) still records both layers,
the process-local scope and the fail-closed ceiling. No citation in this record
was found wrong.

**Commands run:** `git diff --stat f326a3b11..HEAD -- src/utils/nip98.rs
docs/SECURITY-profiles.md`; `grep -n` over `nip98.rs` for `BodyBinding`,
`claim_event_id`, `REPLAY_CACHE_*`, `TOKEN_MAX_AGE_SECONDS`, `verify()`;
`sed -n '230,285p' src/utils/nip98.rs`; `sed -n '187,215p'
docs/SECURITY-profiles.md`.

**Test receipt at this commit:** `cargo test --lib --no-default-features nip98` →
**39 passed, 0 failed** (1228 filtered out), including
`test_invalid_signature_does_not_burn_id`, `test_claim_event_id_atomic_under_concurrency`,
`ttl_boundary_is_exact_and_half_open`, `ttl_covers_the_entire_freshness_window` and
`the_default_policy_is_strict_and_legacy_callers_are_unchanged`.

## Landing re-verification — 2026-09-06 (2cf222406)

Governed paths changed in the Wave 3 landing commit: docs/SECURITY-profiles.md: invariant 6 citation re-pinned to `.bind()` at main.rs:1177 by the ledger lead; src/utils/nip98.rs is token-identical across the range. Decision unaffected; `verified_commit` moved to the landing commit. Gates at that commit: cargo check --workspace --all-targets exit 0, 827 crate + 1600 root + 309 xr-client tests, vitest 809, fmt and lint clean.

## Landing re-verification — 2026-09-06 (c9734a524)

Governed paths changed in the doc-sync commit: docs/SECURITY-profiles.md — frontmatter `version`/`verified_commit` bump and changelog entry for the Remediation — 2026-09-05 section, plus narrative corrections; no code or citation this record depends on changed. `verified_commit` moved to the doc-sync commit.

## Source closeout verification — 2026-09-07

`admit_signed_in` now applies the per-pubkey quota after cryptographic verification and before the global claim under one mutex. Existing single-use TTL/capacity invariants remain; the signed WebSocket carrier enters the same validator. Fairness/expiry, replay and URL-binding tests pass. This remains process-local, not cross-replica replay protection.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed change since `1ad881cab`:** `docs/SECURITY-profiles.md` only, one
table row — the `VISIONCLAW_DEV_MODE` default for the dev compose service is now
`${VISIONCLAW_DEV_MODE:-1}` (ADR-2108), scoped to the `dev` profile.
`src/utils/nip98.rs` is token-identical across the range.

**Decision unaffected.** Nothing in that row touches either replay layer.
Re-checked at HEAD: `TOKEN_MAX_AGE_SECONDS = 60`, `REPLAY_CACHE_TTL` is still
`2 x TOKEN_MAX_AGE_SECONDS`, `REPLAY_CACHE_MAX_ENTRIES = 100_000` still returns
`ReplayCacheFull` rather than evicting a live entry, and the single-use claim is
still the last step after signature verification. Invariant 4 of
`docs/SECURITY-profiles.md` still records both layers, the process-local scope
and the fail-closed ceiling. The horizontal-scaling review trigger is unchanged.
`verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-10-07 at b43a2a1e6 (memory-cloud security review)

**Governed change:** `docs/SECURITY-profiles.md` (0.1.2 → 0.1.3). Invariant 4 now also states that a NIP-98 token is verified once per request: layered checks reuse the identity the first verification left in the request extensions (`src/utils/auth.rs:265-289`, test `tests/rbac_gate_require_auth_stacking_test.rs`). The flag matrix gains the ADR-2133 memory-cloud variables, and invariants 6 and 7 are updated. Replay protection is unchanged: the first verification still records the event id, and a replayed token is still refused (asserted by that test). The decision holds.

## Re-verification — 2026-10-07 at e48099f28 (401 for missing credentials; dev bypass on the memory cloud)

**Governed change:** in `verify_access` (`src/utils/auth.rs`, legacy-header branch) a request with no credentials at all (no `X-Nostr-Pubkey` or no `X-Nostr-Token`) now gets **401** "Authentication required" instead of 403; 403 stays for an identified caller below the required level. The memory-cloud handler admits every caller under `dev_full_bypass_active()` (ADR-2133 amendment); that predicate is unchanged, compile-gated to debug/`dev-auth` builds and refused at boot in release. Every caller in the tree accepts 401 or 403 alike (`UnifiedApiClient` retry rule, the memory-cloud client, `adr142_rbac_gate`, `rec1_route_guard`, the stacking test). Verified with `cargo test --lib -- auth rbac memory_cloud` (69 pass) and those integration tests plus `memory_cloud_auth_test` (all pass). The decision holds.

## Payment route adoption — 2026-11-01

VCS-10 / XR-01 exposed an exception to the earlier all-call-sites claim:
`src/handlers/pay_handler.rs` called the stateless Solid verifier with no body
and an origin-form URL. Authenticated `/pay` routes now use
`nip98_request_url` and `validate_nip98_token_bound`. Their five JSON POST
handlers retain the transmitted bytes and require `BodyBinding::Required`;
GET handlers use `NoBody`. JSON content-type checks and the 2 MiB limit remain.
A successful authentication spends the token even when the subsequent operation
fails; a rejected URL or body does not spend it.

`cargo test --locked --offline --test pay_nip98_test`: six passing route tests.
`cargo test --locked --offline --lib nip98`: 46 passing shared-verifier tests.
The route suite covers forwarded authority, query/body binding, single-use
charges, order creation, failed-operation retries and JSON extraction limits.
It also exposed and verifies a separate response-header repair: mixed-case
upstream payment headers must use the fallible name parser, because
`HeaderName::from_static` panicked after the ledger debit.

This is source verification, not deployment activation. The process-local
cache, compatibility URL matching and fresh-token business retries remain
bounded as before. Solid-proxy URL reconstruction still handles forwarded URI
separately; shared historical token fixtures remain to be exercised with an
explicit clock. `/pay` still maps cache-capacity errors to 401 rather than the
security profile's intended 503. ADR-2111's wallet migration remains proposed.

## Re-verification — 2026-10-31 (`ff849f2ba`)

Re-stamped at the merge of `phys/integrate` and `viz/edge-tracking` (`ff849f2ba`). The governed-path delta since `2107637d6` is the ADR-sprint work recorded in ADR-2169, 2172, 2173, 2174 and the 2026-11-01 consolidation commits. The delta was read from the diff, not re-run against this record's acceptance tests. Re-run: `git diff 2107637d6..ff849f2ba -- $(verified_paths)`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `ff849f2ba`: `docs/SECURITY-profiles.md` 0.1.4 → 0.1.8 (`ab05ee9d6`, `809a859aa`, `57ba04beb`, `1a6dd031f`). The new "Outbound visibility surface" section covers the 2026-11-06 sweep, the ontology deny-list and per-view reasoning, and the `PUBKEY_VISIBILITY_FILTER` anchors are refreshed. The NIP-98 section ("NIP-98 replay resistance", `:75` on) and Invariant 4 (`:212`) are unchanged: both layers are still required, the cache is still process-local, and the capacity ceiling still fails closed. `src/utils/nip98.rs` is unchanged (`REPLAY_CACHE_TTL` `:178`, `ReplayCacheFull` `:187`). **Decision unaffected.** Re-run: `git diff ff849f2ba..7bd25427e -- src/utils/nip98.rs docs/SECURITY-profiles.md`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `docs/SECURITY-profiles.md` changed only in the paragraph on the opt-in Oxigraph checkpoint (now `ONTOLOGY_CHECKPOINT_DIR`, periodic, failure is a warning). The NIP-98 replay cache is not mentioned in it. Nothing this record decides changes. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff e1e9f9891..b188b0397 -- src/utils/nip98.rs docs/SECURITY-profiles.md`. `nip98.rs` gains only `Nip98ValidationResult.session_principal` and the parse of a signed `session` tag (ADR-2205). The replay claim this record decides is untouched: `claim_signed_id` (`nip98.rs:578`) still runs once, after every other check and before the result is built, so an event signed by a bound session key is claimed under its own id exactly like any other. `SECURITY-profiles.md` gains the "Browser session keys" section; invariant 4 is unchanged. Decision holds. Not run: cargo (no build in this pass).

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `docs/SECURITY-profiles.md` records the Viewer default role and adds a section on who may approve a change to shared knowledge (signed kind-31403 decisions, `VISIONCLAW_DECISION_APPROVERS`, the ingest write-back gate). Nothing about NIP-98 replay resistance changes; `src/utils/nip98.rs` is untouched. The decision holds.

## Re-verification — 2026-12-20 (`f397dbcfd`)

Governed change in `aafb185d2..f397dbcfd` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `docs/SECURITY-profiles.md` changed only in its "Who may approve a change to shared knowledge" section (approver-roster labels, the agent-only sign-off setting and its production acknowledgement, headset signing through NIP-46). The NIP-98 replay-resistance section and `src/utils/nip98.rs` are untouched. The decision holds.

## Conformance corpus — 2026-12-21

The forum's NIP-98 corpus (`contracts/nip98/v1`, nostr-rust-forum `8ee00aaf`, 17 signed vectors) is
vendored at `tests/fixtures/nip98/v1/` and run by `src/utils/nip98/conformance.rs` through
`validate_nip98_token_at`, the function every entry point now ends in, with the vector's clock and
the production admission code.

- **A route that declares its binding** (`/pay`, the session-key bind) agrees with all 17.
- **`validate_nip98_token` given a body** accepted `payload-tag-missing`, a signed request whose
  token does not cover its body. The verifier was wrong. The policy is now
  `BodyBinding::RequiredWhenSupplied` (was `RequiredWhenTagged`): a supplied body must be bound.
  It now agrees with all 17. No production caller supplied a body, so no route changes.
- **`validate_nip98_token` given no body** still accepts `payload-tag-missing` and
  `payload-mismatch`. This is a live gap, recorded in the test as a known difference: the REST gate
  (`src/utils/auth.rs`), the settings extractor and the Solid proxy authenticate before the body is
  read, so on those mutating routes a signature does not cover the body even when the client tagged
  it. Within the freshness window, whoever can alter a request in transit can change its body.
  Closing it means buffering the body before authentication, and refusing untagged clients is a
  choice for the owner.

The corpus does not cover `urls_match`, which is looser than the corpus's equality rule: it ignores
the scheme, accepts an origin-form `u`, and drops an `/api` prefix and trailing slashes. The
decision (two replay layers, one single-use cache per process) is unchanged.

## Re-verification — 2026-12-22 (`bd1b49b28`)

Governed change since `f397dbcfd`: `src/utils/nip98.rs` only, the two commits described in the section above. Both layers hold. The freshness window is still symmetric at 60 s, now against a clock passed in by the entry point; the claim is still the last step, after the signature, and goes through `admit_signed_in` under one lock. The corpus's `replay` vectors run that code. `cargo test --lib nip98`: 48 passed.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `f397dbcfd..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `docs/SECURITY-profiles.md` 0.1.9: the dev bypass default, the unassigned-signer role and the query-string token items were brought to the code.

The replay cache and its description are untouched. The decision holds.

## Amendment — 2026-12-22: a claimed body is checked, and the address must be the server's own

Two gaps named above are closed.

- **Body.** `src/middleware/signed_body.rs` runs before every gate and extractor. When an
  `Authorization: Nostr` header carries a `payload` tag it reads the body, up to 2 MiB (no route
  accepts more), and refuses the request with 401 unless the hash matches; a larger body gets 413.
  With it, the third caller of the corpus also answers `payload-mismatch` as the corpus does.
- **Still open, for the owner:** a request whose event has no `payload` tag is accepted, and nothing
  then binds its body. First-party clients that send none: the headset for every write until 2026-12-25
  (see the amendment of that day), and the web client when
  the body is not text (an upload). The web client tags text and JSON, and so do agentbox's
  `per-user-agent.js` and `nostr-bridge.js`.
- **Address.** `urls_match` compares scheme, host, port, path and query exactly. It no longer ignores
  the scheme, accepts an address without a host, or drops `/api` or trailing slashes. The expected
  address is built from configuration (`src/utils/public_origin.rs`), not from the `Host` the caller
  sent; the public path of a Solid route comes from the proxy's `X-Forwarded-URI` and is believed only
  as the published form of the path requested.
- **Login** (`POST /api/auth/nostr`) now applies the same rules: a NIP-98 event for the login address,
  fresh and single use. Any other signed event is refused.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `docs/SECURITY-profiles.md` corrects the default of `VISIONCLAW_DEV_MODE` to off (ADR-2039). Neither the replay cache nor invariant 6 is touched. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `bd1b49b28..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `docs/SECURITY-profiles.md`: version 0.1.9 (the development bypass is off by default, an unassigned key is a Viewer, query-string tokens are ignored in release builds) and the two unsigned write routes that are now off by default. The NIP-98 replay section is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/utils/nip98.rs` and `docs/SECURITY-profiles.md`, as the amendment above describes. The two replay layers, the cache and the 60 s window are unchanged. The decision holds.

## Amendment and re-verification — 2026-12-22 (`e2d81189c`)

**An event has one spelling and one use.** The validator computes the event id from the event's own fields, checks the signature against it, and records that id and the parsed public key; nothing the caller spelled is recorded or returned. An `id`, `pubkey` or `sig` that is not lower-case hex of the right length is refused when the event is parsed, as NIP-01 requires.

**One process, now enforced.** The deployment runs one server process with four worker threads, which share the cache. Start-up takes a lock on the data directory (`src/utils/sole_process.rs`) before any store is opened, and exits if another server holds it, so the single-process assumption is a condition of starting. The lock covers containers that mount one volume on one machine; it cannot see a server with a data directory of its own or on another machine. Running several still needs a shared store first. The `redis` build feature holds legacy sessions only, is off in every shipped build, and no Redis service is deployed.

The window, the cache, its limits and the order of the checks are unchanged. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `docs/SECURITY-profiles.md`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.
- `src/utils/nip98.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-22 (`abce1099a`)

One governed path changed, `docs/SECURITY-profiles.md`: its entry on query-string tokens now says that no socket reads one, and the version line moves to 0.1.11. Its text on replay, and on a body that is unbound when the event has no `payload` tag, is unchanged. No code changed. The decision holds.

## Note — 2026-12-22 (`fix/socket-followups-2026-12-22`)

**A verified request keeps its signer.** The gate in front of `/api` uses the signature up. The pod handlers used to verify it again and met their own replay cache, so every signed pod write was refused; they now act for the signer the gate recorded in the request's extensions, which no caller can write to, and verify only where the gate did not. A signature still counts once.

**What the process lock cannot see.** It is a lock on one file in `DATA_DIR`. A server with another `DATA_DIR`, even one that links to the same files, takes a lock of its own, and so does one started after the lock file was deleted under a running server. `docs/SECURITY-profiles.md` says so and says never to delete the file. The decision holds.

## Note — 2026-12-22 (`6deedff78`)

**The pod store is claimed as well.** Start-up now also takes a lock in `SOLID_DATA_ROOT`, so a second server or a command with another `DATA_DIR` but the same pods is refused. A server for which both directories are others is still not seen. The replay cache and its window are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`24013ddff`)

The pod, socket and command changes of `fix/socket-followups-2026-12-22` are merged with the published main. Governed changes:

- `docs/SECURITY-profiles.md`: what the locks cannot see, as the two notes above describe. `src/utils/nip98.rs` is unchanged since the last check.

**Not checked clause by clause** (corrected 2026-12-26). At this commit the server library's tests gave 2273 passed and 35 failed, the tests that need a GPU and fail by the same name before this work.

## Re-verification — 2026-12-23 (`f6ab36f32`)

`docs/SECURITY-profiles.md`: line citations into `src/` point at the current lines. The replay rules are unchanged. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Re-verification — 2026-12-23 (`04e751249`)

`docs/SECURITY-profiles.md`: the boot-time profile check is described as built, and the routes that need a power user under public reads are listed. The replay cache is untouched. The decision holds. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

The merged tree of the revamp branches. `docs/SECURITY-profiles.md`: its line citations into `src/` point at the current lines. The replay rules are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; no test was run for this stamp.

## Re-verification — 2026-12-23 (`d40cb1afe`, presence)

Governed change on branch `revamp/presence`: `docs/SECURITY-profiles.md` gains one flag row, `PRESENCE_ADMIT_ANY_KEY` (ADR-2236). What it says of NIP-98 and the replay cache is unchanged, and so is the code.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no test was run for this stamp.

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

`docs/SECURITY-profiles.md`: the profile table and the read-only demo's sockets are described (ADR-2245). Replay protection is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-23 (`d40cb1afe`, presence)

Governed change on branch `revamp/presence`: `docs/SECURITY-profiles.md` gains one flag row, `PRESENCE_ADMIT_ANY_KEY` (ADR-2236). What it says of NIP-98 and the replay cache is unchanged, and so is the code.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no test was run for this stamp.

## Re-verified 2026-12-23 (`93dc5f4b5`, wording and tests)

Only comments, a profile description and tests changed. No server behaviour changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

`docs/SECURITY-profiles.md` gains the row for `PRESENCE_ADMIT_ANY_KEY` (ADR-2236). The replay cache is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`6249f8653`, ADR-2260)

`docs/SECURITY-profiles.md` gains a line on what people in a room are told of each other's selections. What it says of replay and signed requests is unchanged, and a desk joins a room with no signature of its own.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`dfe091728`, ADR-2264)

`docs/SECURITY-profiles.md` says that presence rooms are held to the server's own addresses, and that other routes take a loopback address from anybody. Replay is unchanged: a room sign-in now goes through this record's validator and its single-use cache as well.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `tests/presence_sign_in.rs` sends one sign-in twice and the second is refused.

## Re-verified 2026-12-24 (`0f716a7e3`, ADR-2262)

`docs/SECURITY-profiles.md` gains a line on finding a node by voice. What it says of replay and signed requests is unchanged. The voice socket signs its upgrade as the graph socket does, with a new event each time.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

`docs/SECURITY-profiles.md` now says that once `VISIONCLAW_PUBLIC_ORIGINS` lists addresses, only those count for a presence room. Replay is unchanged. Held speech's line, from main, does not touch it either.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `tests/presence_sign_in.rs` (9) passes.

## Re-verified 2026-12-24 (`be4e7904d`, results judged after the run)

Point 16 names every route; the cited code holds.

## Re-verified 2026-12-24 (`084473eb5`, release build refusals are tested)

A release build is started with each development setting and refuses.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a20545306`, release check, main with #135)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`e6e9cdf85`, the signature setting is strict)

The first start-up check refuses the same variables as the profile check. The cited code holds.

## Re-verified 2026-12-24 (`b93a5041b`, every whole-graph route has its test)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`099481758`, the second candidate)

The cited code holds with the five parts together.

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`62ac01204`, Totals over the whole graph go only to who sees it)

Reports are refused while no page is loaded; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4c186ac6e`, The ontology routes wait for the pages)

They answer 503 while no page is loaded; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Amendment, 2026-12-25: the headset signs the body of every write

Every signed POST and PUT of the headset names the SHA-256 of the body it is sent with, an empty one too (`nip98_http_authorization`, `xr-client/rust/src/signer.rs`). Its requests that only read name none. The server needed no change: `signed_body.rs` refuses a body that does not match on every route, and still lets a request without the tag pass, so headsets from before this keep working. A headset with this change works with an older server too, since a tag nobody compares is ignored.

**Who still writes to the approval and task routes** (`/api/broker/…`, `/api/enrichment-proposals/…`, `/api/bots/…`) **without the tag:**

| Caller | How it signs in | Tag |
|---|---|---|
| Headset from before this | NIP-98 | none |
| Web client | NIP-98 | for text and JSON; none when there is no body (retry of a case, removing a pairing) |
| agentbox (`broker-bridge.js`) | `X-Agent-Key` | does not apply: nothing is signed |
| `scripts/activation/adr-2110-check.py`, deciding a case | NIP-98 | yes, since this amendment |
| `scripts/dev/agent-beams-driver.cjs` | NIP-98 | yes |
| Forum | does not call them | |

**Open point, for the owner; not built.** The proposal is to refuse, on `/api/broker`, `/api/enrichment-proposals` and `/api/bots`, a signed write that has a body and no tag.

- It would shut out headsets from before this, and nobody else in the table. So it is put to the owner once the new headset build is in use.
- A request without a body stays allowed, since the web client sends no tag with one.
- Requests with a session token or `X-Agent-Key` carry no signature and would stay as they are, their bodies uncovered.
- The table comes from reading this repository, agentbox and the forum. Other programs that sign for these routes, if there are any, are not in it.

## Re-verified 2026-12-25 (`1a1d93ddc`, the headset signs its body)

The amendment of 2026-12-25 above; the replay cache and the freshness window are untouched. `docs/SECURITY-profiles.md` says who signs a body.

## Re-verified 2026-12-25 (`cdfb4abcd`, voice on a local network)

An event may answer a challenge; `validate_nip98_token_at` then compares it, and refuses an event with a `challenge` tag wherever none was set. That is looked at before the id is claimed, which stays the last step. Single use, the cache and its limits are untouched. `SECURITY-profiles.md` says what such an answer is good for.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-26 (`258f38d20`, fix(client): the sign-in card offers only what works)

Nothing answers /idp since 5b8fc5797, so passkey sign-in and registration always failed. They are removed; ADR-2238 says where they were.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 21 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

26 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- Layer 1: symmetric 60 s freshness window (`src/utils/nip98.rs:188`)
- Layer 2: process-wide single-use event-id cache, claimed atomically under one lock (`nip98.rs:240-255`)
- The id is claimed only after full validation, so failed checks do not burn it (`nip98.rs:525-668`)
- Monotonic Instant bookkeeping, TTL twice the window (`nip98.rs:197`)
- Hard cap of 100,000 live entries fails closed with ReplayCacheFull; a live entry is never evicted (`nip98.rs:217`)
- Per-pubkey quota applied after verification and before the global claim, under the same mutex (2026-09-07) (`nip98.rs:234`)
- Every NIP-98 call site goes through the shared validator (`nostr_service.rs:516`, `nostr_identity_verifier.rs:30`)
- The cache is process-local by design, and one process is a condition of starting (2026-12-22) (`src/main.rs:259-271`, `sole_process.rs`)
- No Redis in shipped builds (`Cargo.toml`, `scripts/rust-backend-wrapper.sh:42`)
- Body binding is a declared policy, default Required; a supplied body must be bound (RequiredWhenSupplied for the shared helper) (`nip98.rs:422-438`)
- /pay: JSON POSTs require binding on the transmitted bytes, GETs use NoBody, 2 MiB limit (`src/handlers/pay_handler.rs:404-418`)
- A claimed body is checked on every route before gates and extractors: 401 on mismatch, 413 above 2 MiB (2026-12-22) (`src/middleware/signed_body.rs`, `src/main.rs:986`)
- A signed request without a payload tag is still accepted, its body unbound (open for the owner) (`signed_body.rs`, `nip98.rs:643`)
- Address compared exactly, and the expected address is built from configuration (`nip98.rs:730-743`, `auth.rs:266-268`)
- Login accepts only a fresh, single-use NIP-98 event for the login address (`src/services/nostr_service.rs:508-526`)
- One spelling and one use: id computed from fields, signature checked against it, verified id and key recorded, lower-case hex enforced (`nip98.rs`)
- A token is verified once per request; layered checks and pod handlers reuse the gate's signer (`auth.rs:345-367`, `settings/auth_extractor.rs`)
- A challenge answer is checked before the claim, and a challenge tag is refused where none was set (`nip98.rs:608-616`)
- The conformance corpus (17 vectors) runs through the production validator (`tests/fixtures/nip98/v1/vectors.json`, `src/utils/nip98/conformance.rs`)
- Every signed POST and PUT of the headset names its body's SHA-256; reads name none (2026-12-25) (`xr-client/rust/src/signer.rs:169-172`, `graph_scene.gd:3470`)
- SECURITY-profiles invariant 4 records the scheme (`docs/SECURITY-profiles.md:294-300`, `auth.rs:412-416`)

Since that check `docs/SECURITY-profiles.md` alone changed among the cited files (`55aa42742`): a version line and a table of questions for the owner. No clause above rests on either.

## The owner's answers, 2026-12-26 at `9ec74c381`

`docs/SECURITY-profiles.md` changed: version 0.1.19, the table of questions now has the owner's answers, and signatures on decisions are required unless the setting says no (ADR-2274). Invariant 4, on which this record rests, was read again and is unchanged. The decision holds.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`urls_match` is used in one more place, the confirmation of a spoken task (ADR-2262, decision 11), and is unchanged. `SECURITY-profiles.md` gains two paragraphs. Sign-in and its replay cache are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`912707256`, spoken work needs a confirmation)

`SECURITY-profiles.md` says that the older voice ways give no agent work (ADR-2262, decision 15). Sign-in and its replay cache are untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/utils/nip98.rs`: `urls_match` can now be called from other modules, and its code is the same; the gate for spoken tasks (`src/services/voice_task.rs`) uses it to compare the server's address. That confirmation is not a sign-in: it has its own event kind, and its proposal is taken out before use, so it works once. `docs/SECURITY-profiles.md` gains two paragraphs on tasks and results and a version line. The freshness window, the single-use cache and the point at which an id is claimed did not change. The clauses hold.
