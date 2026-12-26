---
id: ADR-2093
title: The service agent key fails closed and is compared in constant time
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: bfd5442bae9c3f0e691d832591c9c0bf4cabed71
verified_paths: [src/utils/agent_key.rs, src/handlers/image_gen_handler.rs, src/handlers/liveness_harness_handler.rs, src/handlers/enrichment_proposals_handler.rs]
owner: jjohare
review_trigger: any new route that authenticates with VISIONCLAW_AGENT_KEY, or a change to the dev-auth build profile
repo: visionclaw
domain: SECURITY-profiles
---

# ADR-2093 — The service agent key fails closed and is compared in constant time

## Context
- Two routes authenticate unattended service-to-service callers with the shared
  `VISIONCLAW_AGENT_KEY` credential. Both got it wrong in the same two ways.
- `image_gen_handler::agent_key()` read the variable and **substituted the literal
  `"changeme-agent-key"` when it was unset**, so an unconfigured deployment accepted a
  publicly-known key on `POST /api/image-gen/agent-submit`. Raised by vc-core.
- `enrichment_proposals_handler::agent_key()` carried an identical fallback — found while fixing the
  first — on `POST /api/enrichment-proposals/:id/decide`, the **governed decision route** the agentbox
  broker-bridge calls. That is the more serious of the two: it gates KG write-back.
- Both compared with `provided != agent_key()`, a short-circuiting `PartialEq<str>` whose runtime
  depends on the length of the matching prefix, leaking the key byte-by-byte to a timing attacker.
- `liveness_harness_handler` already had the correct posture for the same threat model and the same
  credential — fail-closed, constant-time, dev bypass behind a build cfg. The two routes above
  diverged from an in-tree pattern rather than from an unwritten rule.
- PHASE2 decision policy 1: the estate posture is fail-closed, so a code default that fails open is
  fixed, with any dev relaxation gated behind the existing dev profile.

## Decision
A request is authorised **only** when a non-empty `VISIONCLAW_AGENT_KEY` is configured *and* the
presented `X-Agent-Key` matches it exactly. An unset or empty key is never substituted with a
default — it fails closed, so an unconfigured deployment authenticates nobody rather than everybody.

Comparison is constant time: a dependency-free length-check plus XOR-accumulate fold over the byte
slices, matching `liveness_harness_handler::constant_time_eq` (`subtle` and `constant_time_eq` are
transitive-only deps here, so no new direct dependency is taken for four lines of code).

The credential check is a pure function of `(expected, provided)`, split out from the `HttpRequest`
so the fail-closed semantics are unit-testable without a request or a build-cfg dance. On
`image-gen`, the dev bypass lives behind `#[cfg(any(debug_assertions, feature = "dev-auth"))]`,
exactly as `liveness_harness_handler` does it; the release build has no bypass codepath. The
enrichment decision route has **no** bypass in any profile — it is a governed write path.

## Consequences
- A deployment that never set `VISIONCLAW_AGENT_KEY` and relied on the default will now get 401 on
  both routes. That is the point, and it is a deliberate behaviour change: the previous behaviour was
  "any caller who has read the source can drive these endpoints".
- Timing no longer discloses the key prefix.
- Three routes now share one posture and one implementation shape. A fourth would be a good reason to
  lift `check_agent_key`/`constant_time_eq` into a shared module rather than copy it a third time —
  recorded as follow-on work, not done here to keep the security fix small and reviewable.
- `docs/SECURITY-profiles.md` is owned by the estate lead; this ADR is routed to them so the
  fail-closed credential posture can be stated there alongside the other profile rules.

## Verification
Ran on the uncommitted working tree above `b00c28a0d766c8cf46cd00b100dab60ef2dd74a4`; must be re-run
at the landing commit.

```
$ cargo test -p visionclaw-server --lib agent_key
test handlers::enrichment_proposals_handler::agent_key_tests::only_exact_match_authorises ... ok
test handlers::enrichment_proposals_handler::agent_key_tests::unset_or_empty_key_fails_closed ... ok
test handlers::image_gen_handler::agent_key_tests::constant_time_eq_matches_equality_semantics ... ok
test handlers::image_gen_handler::agent_key_tests::empty_key_fails_closed ... ok
test handlers::image_gen_handler::agent_key_tests::exact_match_authorises_and_mismatch_does_not ... ok
test handlers::image_gen_handler::agent_key_tests::missing_header_fails_closed ... ok
test handlers::image_gen_handler::agent_key_tests::unset_key_fails_closed ... ok
test result: ok. 7 passed; 0 failed

$ cargo check -p visionclaw-server --lib            # exit 0
$ cargo check -p visionclaw-server --lib --features dev-auth
0 errors                                            # the dev-bypass cfg arm also compiles

$ grep -rn "changeme-agent-key" src/ --include=*.rs
# only the ADR-2093 comment and the regression assertion that the literal is now REJECTED
```

The tests assert the specific regression: `check_agent_key(None, Some("changeme-agent-key"))` is
`false`, i.e. the old default is now rejected rather than accepted.

Not verified: no live request was issued against either route in this environment; the evidence is
the pure-function tests plus the compile of both cfg arms.

## Amendment — 2026-10-07 at 3b3ee7779: `subtle` replaces the hand-rolled fold

**Governed change:** the comparison is no longer a hand-rolled XOR fold. The three copies of
`constant_time_eq` and the three identical copies of `check_agent_key` (image-gen,
liveness-harness, enrichment-proposals) collapse into one `crate::utils::agent_key::check_agent_key`.
It compares with `subtle::ConstantTimeEq` (`subtle = "2.6.1"`, now a direct dependency; it was
already in the lock through RustCrypto). This completes the shared-module follow-on recorded
under Consequences.

**Why the original "no new dependency" trade-off is reversed:** the estate rule is never to
hand-roll a cryptographic primitive, and a constant-time comparison counts as one. A hand-written
fold carries no guarantee that the optimiser keeps it branch-free. `subtle` is audited and built
to resist exactly that (`black_box`-style barriers, `Choice`).

**Semantics unchanged:** an unset or empty configured key and a missing header still fail closed.
A length mismatch still rejects without comparing bytes (`subtle`'s slice `ct_eq` short-circuits
on length, as the fold did; the key's length is not secret). The release/dev cfg split is
unchanged. Before the swap, each call site gained a test pinning equal, unequal-same-length
(first, middle and last byte) and different-length (empty, prefix, extension) inputs. They passed
on the old fold and pass on `subtle`. A release build compiles the cfg-gated release path warning-free.

```
$ cargo test -p visionclaw-server --lib agent_key
11 passed; 0 failed   (image-gen 5, enrichment-proposals 3, utils::agent_key 3)
$ cargo test -p visionclaw-server --lib liveness_harness_handler::auth_tests
5 passed; 0 failed
```

The decision (fail closed, constant-time) holds; only the implementation of the comparison moved.

## Re-verification — 2026-10-19

Governed path `src/handlers/enrichment_proposals_handler.rs` changed since the stamp: the ER-7 commits added
`effective_tier` to `BrokerDecisionRequest` and `gate_tier` (the stricter of the declared and the forum's
effective tier) in front of the rationale gate. Neither touches the agent-key check: `require_agent_key`
(`:141`) still authorises only a non-empty configured key matched exactly, with no default and no bypass on
the decision route, and `agent_key_tests` still run in the root `cargo test` of this branch. Stamp moved to
`4024ac777`.

Re-verified 2026-10-30 at c75004696: `src/handlers/liveness_harness_handler.rs` gains the opt-in Jev health triage on `GET /api/canary/status` (`status_body`, `jev_triage` key only when degraded and accepted). The key check is untouched: `check_agent_key` still delegates to `crate::utils::agent_key::check_agent_key` (`:44`), fail-closed and constant-time, and `register`/`observe` keep it. The decision holds.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `c75004696`: `src/handlers/liveness_harness_handler.rs`, `bd170e81a` only (`cargo fmt --all`). `git diff -w` shows import reordering and rewrapped expressions; no token changes. `canary_write_authorised` (release `:40`, dev stub `:54`) and `unauthorised_body` (`:58`) are unchanged. **Decision unaffected.** Re-run: `git diff -w c75004696..7bd25427e -- src/handlers/liveness_harness_handler.rs`. Checked by reading that diff; no test was re-run for this stamp.

Re-verified 2026-11-17 at c143ef890: `enrichment_proposals_handler.rs`: a shared `summary_triples` helper and a production-without-forum-client 503 gate (`forum_gate`, `apply_decision`); the `X-Agent-Key` check and the no-bypass rule for the decision route are untouched; this record makes no claim about it.

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `src/handlers/enrichment_proposals_handler.rs` keeps `require_agent_key` as the gate of `POST /api/enrichment-proposals/{id}/decide` (constant-time, fail-closed, unchanged) but the key no longer attributes anything: a decision is attributed only from a verified, bound, roster-signed kind-31403, and a body `broker_pubkey` is discarded. The decision this record makes (the key fails closed and is compared in constant time) holds; `agent_key_tests` pass.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`src/handlers/enrichment_proposals_handler.rs` changed in the decide path (signed client decisions, unattributed decisions left open, no service-signed kind-31403: `4b8695cb7`, `c908096d5`, `aeea8cfa5`). `require_agent_key` and its constant-time comparison are untouched. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `src/handlers/enrichment_proposals_handler.rs` gains the labelled-roster authority, the custodial guard, label fields on the record and response, and two read handlers (case history, agent-only list). `require_agent_key` and `check_agent_key` are untouched. The decision holds.

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `src/handlers/enrichment_proposals_handler.rs` (`d46365b1a`, `eec89ba15`, `6913b069b`, `c7a362f84`): admission, attribution and the decision store changed after an independent review (ADR-2233 note of 2026-12-21); the `X-Agent-Key` check (`require_agent_key`, constant-time, fail-closed) is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `src/handlers/enrichment_proposals_handler.rs` (`df0b05275`, `75ff68f60`): the signed-decision admission is shared with the relay intake, and the production determination moves to `security_profile`; `require_agent_key` and its constant-time comparison are untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`54c63b4d7`)

Governed change in `7a5624582..54c63b4d7` (branch `fix/golden-thread-2026-12-20`, one state machine for an elevation case after an independent review; ADR-2233 note of the same date):

- `src/handlers/enrichment_proposals_handler.rs`: the decide core records through the case state machine and two power-user broker routes are added (`/cases/lifecycle`, `/cases/{id}/retry`); `require_agent_key` and its constant-time, fail-closed comparison are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`7f7a147de`)

Governed change in `723b5d747..7f7a147de` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/handlers/enrichment_proposals_handler.rs` (`e673cf23c`): the retry route answers from the case's outcome in force, the case history and lifecycle bodies gain fields, and a missing journal entry has its own code (independent review, H1, L6). `require_agent_key` and its constant-time comparison are untouched, and the `X-Agent-Key` route still fails closed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`937e89d51`)

Governed change in `7f7a147de..937e89d51` to `src/handlers/enrichment_proposals_handler.rs` (branch `fix/golden-thread-2026-12-20`; ADR-2233 notes after two independent reviews): the case history gains `request_unconfirmed` and the lifecycle view `pending_unconfirmed` and `unreadable_cases`, plus their tests; earlier commits in the range changed the decision admission, the lifecycle views and the retry route, each recorded in ADR-2233's notes. The agent-key check this record governs (`src/utils/agent_key.rs`, the fail-closed, constant-time comparison, and the enrichment decision route with no bypass in any profile) is untouched. The decision holds.

## Re-verification — 2026-12-21 (`9c55d0fc4`)

Governed change in `937e89d51..9c55d0fc4` to `src/handlers/enrichment_proposals_handler.rs` (an independent review; ADR-2233 note of the same date): the lifecycle view's failed cases gain `forum_unconfirmed`. The agent-key check this record governs is untouched. The decision holds.

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `src/handlers/enrichment_proposals_handler.rs` changes only the lifecycle view (`lifecycle_status_body_with`, a top-level `forum_confirmation` block and per-case failure classes). The agent-key check, its fail-closed default and its constant-time comparison are untouched. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `1d2f92230..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `enrichment_proposals_handler.rs`: the decision broadcast names its audience (ADR-2136); two tests were added.

The service agent key and its comparison are untouched. The decision holds.

## Re-verification — 2026-12-22 (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`): `src/handlers/image_gen_handler.rs`: `GET /image-gen/status/{job_id}` answers 400 for an id that is not a UUID, instead of putting it into the path asked of ComfyUI. The agent-key comparison is unchanged. **The decision holds.**

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/handlers/image_gen_handler.rs`: a job id that is not a UUID is refused, so it cannot change the path that is asked for; the agent-key check is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `src/handlers/enrichment_proposals_handler.rs` checks the signed subject of a vault case and passes the clock to the lifecycle view. The agent-key check, its fail-closed default and its constant-time comparison are untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `src/handlers/enrichment_proposals_handler.rs`: the change that branch's own note (`3c649bac5`) describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `src/handlers/enrichment_proposals_handler.rs` reads the verb and subject of a decision on a vault case as the forum contract types them, and refuses a duplicate key. The agent-key check is untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `src/handlers/enrichment_proposals_handler.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `src/handlers/enrichment_proposals_handler.rs`: formatting only; a test message only; comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/handlers/enrichment_proposals_handler.rs`: a write-back holds a lock from its append until its commit mark, so a regeneration cannot erase it. The agent-key check is unchanged. The decision holds. Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

8 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- The key check passes only if a non-empty configured key exactly matches the presented key (`src/utils/agent_key.rs:13-18`)
- No default key is substituted when VISIONCLAW_AGENT_KEY is unset (`image_gen_handler.rs:50-55`, `liveness_harness_handler.rs:40-47`)
- Keys of equal length are compared in constant time with subtle; a length mismatch returns early (`src/utils/agent_key.rs:8`, `Cargo.toml:175`)
- All three handlers use the one shared check_agent_key, and no hand-rolled comparison remains (`image_gen_handler.rs:51`, `liveness_harness_handler.rs:46`)
- image-gen agent-submit needs the key in release builds; debug-assertion or dev-auth builds accept any caller (`src/handlers/image_gen_handler.rs:49-63`, `Cargo.toml:309-311`)
- Canary register and observe need the key in release builds; debug-assertion or dev-auth builds accept any caller (`src/handlers/liveness_harness_handler.rs:39-56`)
- The enrichment decide route requires the key in every build profile, with no bypass (`src/handlers/enrichment_proposals_handler.rs:226-243`)
- The check is a pure function of (expected, provided), testable without a request (`src/utils/agent_key.rs:13`, `image_gen_handler.rs:926-977`)

## Decisions and backups, 2026-12-26 at `3adb41e66`

`src/handlers/enrichment_proposals_handler.rs` changed in `is_human_outcome` (the rationale rule) and its tests only. The clause that rests on this file, that the decide route needs the key in every build, was read again: `check_agent_key` and its call are untouched. It holds.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

The lifecycle view gives the reason an approved case waits; the comparison of the agent key did not change.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`659a2720a`, an elevation applies exactly what was signed)

Two reads, the lifecycle view and the case history, got an additional field. The code that compares the agent key and the routes behind it are unchanged.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/handlers/enrichment_proposals_handler.rs`: the lifecycle view and the case history say why a case waits, and give the exact reason only to a signed-in reader who may see what the text names. Both stay in the scope for power users. The decide route still calls `check_agent_key` in every build (line 231), and that function did not change. The clauses hold.

## Re-verified, 2026-12-26 at `bfd5442ba`

`enrichment_proposals_handler.rs` changes how a recorded decision is printed, and a test. The key check of the decide route and its call are untouched.

**Not checked clause by clause.** Checked by reading the diff against the decision.
