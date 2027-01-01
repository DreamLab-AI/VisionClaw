---
id: ADR-2002
title: NIP-98 replay protection is a two-layer scheme with a single-use cache
date: 2026-08-31
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 9074067124402d460f8476c895272f9f729a87e4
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

## Source closeout verification — 2026-09-07

`admit_signed_in` now applies the per-pubkey quota after cryptographic verification and before the global claim under one mutex. Existing single-use TTL/capacity invariants remain; the signed WebSocket carrier enters the same validator. Fairness/expiry, replay and URL-binding tests pass. This remains process-local, not cross-replica replay protection.

Verified implementation: `1ad881cab5ed786fc112f6e50db03fd587e23ec0`. Evidence: [VisionClaw execution report](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/closeout/2026-09-07-execution-visionclaw.md). The embedded-pod library suite passed 1,364 tests (six ignored); a subsequent focused three-test handshake suite also passes. Source verification does not assert deployment activation. Earlier dated observations remain historical.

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

## Amendment and re-verification — 2026-12-22 (`e2d81189c`)

**An event has one spelling and one use.** The validator computes the event id from the event's own fields, checks the signature against it, and records that id and the parsed public key; nothing the caller spelled is recorded or returned. An `id`, `pubkey` or `sig` that is not lower-case hex of the right length is refused when the event is parsed, as NIP-01 requires.

**One process, now enforced.** The deployment runs one server process with four worker threads, which share the cache. Start-up takes a lock on the data directory (`src/utils/sole_process.rs`) before any store is opened, and exits if another server holds it, so the single-process assumption is a condition of starting. The lock covers containers that mount one volume on one machine; it cannot see a server with a data directory of its own or on another machine. Running several still needs a shared store first. The `redis` build feature holds legacy sessions only, is off in every shipped build, and no Redis service is deployed.

The window, the cache, its limits and the order of the checks are unchanged. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Note — 2026-12-22 (`fix/socket-followups-2026-12-22`)

**A verified request keeps its signer.** The gate in front of `/api` uses the signature up. The pod handlers used to verify it again and met their own replay cache, so every signed pod write was refused; they now act for the signer the gate recorded in the request's extensions, which no caller can write to, and verify only where the gate did not. A signature still counts once.

**What the process lock cannot see.** It is a lock on one file in `DATA_DIR`. A server with another `DATA_DIR`, even one that links to the same files, takes a lock of its own, and so does one started after the lock file was deleted under a running server. `docs/SECURITY-profiles.md` says so and says never to delete the file. The decision holds.

## Note — 2026-12-22 (`6deedff78`)

**The pod store is claimed as well.** Start-up now also takes a lock in `SOLID_DATA_ROOT`, so a second server or a command with another `DATA_DIR` but the same pods is refused. A server for which both directories are others is still not seen. The replay cache and its window are unchanged. The decision holds.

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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 21 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`9ec74c381`, the owner's answers.** `docs/SECURITY-profiles.md` changed: version 0.1.19, the table of questions now has the owner's answers, and signatures on decisions are required unless the setting says no (ADR-2274). Invariant 4, on which this record rests, was read again and is unchanged. The decision holds.
- **`d40acfde3`.** `src/utils/nip98.rs`: `urls_match` can now be called from other modules, and its code is the same; the gate for spoken tasks (`src/services/voice_task.rs`) uses it to compare the server's address. That confirmation is not a sign-in: it has its own event kind, and its proposal is taken out before use, so it works once. `docs/SECURITY-profiles.md` gains two paragraphs on tasks and results and a version line. The freshness window, the single-use cache and the point at which an id is claimed did not change. The clauses hold.
- **`7e3f4b48e`, two socket routes withdrawn (read on 2026-12-28).** `docs/SECURITY-profiles.md` alone changed among the cited files (0.1.21): the two new start-up pins, the withdrawn relay and multi-MCP sockets, and the hidden-node list without `/api/constraints/list`. Invariant 4, on which this record rests, is unchanged. The clauses hold.
- **`9bb6e66ef`, one row in the flag matrix (read on 2026-12-29).** `docs/SECURITY-profiles.md` alone changed among the cited files (0.1.22): a row for `CO_ANALYSIS_EXPERIMENT` and a version line. Invariant 4, on which this record rests, is unchanged. The clauses hold.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `nip98.rs`: two debug lines cut the address of a candidate route down. The check of an address, the cache of used events and what the signature covers did not change. The clauses hold.
- **`907406712`, one row in the flag matrix (read on 2027-01-01).** `docs/SECURITY-profiles.md` alone changed among the cited files (0.1.23): a row for `CO_ANALYSIS_OWNER_TRIAL` and a version line. Invariant 4, on which this record rests, is unchanged. The clauses hold.

**Earlier wording.** This entry replaced 54 sections on 2026-12-26; 28 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2002-nip98-single-use-replay-cache.md`; a pointer elsewhere in this record to a re-verification means that text.
