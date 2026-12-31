---
id: ADR-2093
title: The service agent key fails closed and is compared in constant time
date: 2026-09-05
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 07102868f65cb931e4380c4ac1b0b70ade287e4d
verified_paths: [src/utils/agent_key.rs, src/handlers/image_gen_handler.rs, src/handlers/liveness_harness_handler.rs, src/handlers/enrichment_proposals_handler.rs]
owner: jjohare
review_trigger: any new route that authenticates with VISIONCLAW_AGENT_KEY, or a change to the dev-auth build profile
repo: visionclaw
domain: SECURITY-profiles
---

# ADR-2093 — The service agent key fails closed and is compared in constant time

## External review note, 2026-12-28

The [reconciliation](../reference/external-review-2026-12-28.md) records, from source at
`80f844877`, that the key this record governs does not by itself reach any of its routes in a
release build. `POST /api/canary/register`, `/api/canary/observe/{id}`,
`/api/enrichment-proposals/{id}/decide` and `/api/image-gen/agent-submit` are all under `/api`,
where `RbacGate` asks `WriteGraph` of a write and knows no agent key
(`src/middleware/rbac_gate.rs:220`, `src/utils/auth.rs:422-428`), so a request with the key and
no signature is answered 401 before `check_agent_key` runs. The decision here is untouched: where
the check runs it fails closed and compares in constant time. What is undecided is how a service
is meant to pass the gate: a listed exception, or a signed request. The open item is in
[IDENTITY-authority-chain](../IDENTITY-authority-chain.md). Nothing was run for this note.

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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- The key check passes only if a non-empty configured key exactly matches the presented key (`src/utils/agent_key.rs:13-18`)
- No default key is substituted when VISIONCLAW_AGENT_KEY is unset (`image_gen_handler.rs:50-55`, `liveness_harness_handler.rs:40-47`)
- Keys of equal length are compared in constant time with subtle; a length mismatch returns early (`src/utils/agent_key.rs:8`, `Cargo.toml:175`)
- All three handlers use the one shared check_agent_key, and no hand-rolled comparison remains (`image_gen_handler.rs:51`, `liveness_harness_handler.rs:46`)
- image-gen agent-submit needs the key in release builds; debug-assertion or dev-auth builds accept any caller (`src/handlers/image_gen_handler.rs:49-63`, `Cargo.toml:309-311`)
- Canary register and observe need the key in release builds; debug-assertion or dev-auth builds accept any caller (`src/handlers/liveness_harness_handler.rs:39-56`)
- The enrichment decide route requires the key in every build profile, with no bypass (`src/handlers/enrichment_proposals_handler.rs:226-243`)
- The check is a pure function of (expected, provided), testable without a request (`src/utils/agent_key.rs:13`, `image_gen_handler.rs:926-977`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`3adb41e66`, decisions and backups.** `src/handlers/enrichment_proposals_handler.rs` changed in `is_human_outcome` (the rationale rule) and its tests only. The clause that rests on this file, that the decide route needs the key in every build, was read again: `check_agent_key` and its call are untouched. It holds.
- **`d40acfde3`.** `src/handlers/enrichment_proposals_handler.rs`: the lifecycle view and the case history say why a case waits, and give the exact reason only to a signed-in reader who may see what the text names. Both stay in the scope for power users. The decide route still calls `check_agent_key` in every build (line 231), and that function did not change. The clauses hold.
- **`bfd5442ba`, a recorded decision prints without its reasoning.** `enrichment_proposals_handler.rs` changes how a recorded decision is printed, and a test. The key check of the decide route and its call are untouched.
- **`7e3f4b48e`, one identifier built elsewhere (read 2026-12-28).** `enrichment_proposals_handler.rs` takes the IRI of a proposal from `uri::ngm` instead of formatting it in place. The decide route still calls `check_agent_key` in every build. The clauses hold.
- **`19027a6b4`, expiry of older proposals (read on 2026-12-28).** `enrichment_proposals_handler.rs` refuses a late supersession by the expiry in the stored case, and gains tests, one of them that the service credential cannot retry an application. The decide route still calls `check_agent_key` in every build. The clauses hold.
- **`07102868f`, old reasons shown without addresses (read on 2026-12-31).** `enrichment_proposals_handler.rs` takes the forum's addresses out of stored reasons in the answers of the lifecycle route and the case history, and gains a test. The decide route still calls `check_agent_key` in every build, and that function did not change. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-20, `94038d579`.** Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `src/handlers/enrichment_proposals_handler.rs` keeps `require_agent_key` as the gate of `POST /api/enrichment-proposals/{id}/decide` (constant-time, fail-closed, unchanged) but the key no longer attributes anything: a decision is attributed only from a verified, bound, roster-signed kind-31403, and a body `broker_pubkey` is discarded. The decision this record makes (the key fails closed and is compared in constant time) holds; `agent_key_tests` pass.

**Earlier wording.** This entry replaced 26 sections on 2026-12-26; 10 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2093-agent-key-fail-closed-constant-time.md`; a pointer elsewhere in this record to a re-verification means that text.
