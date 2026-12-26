---
id: ADR-2116
title: Ontology proposals are forum ActionRequests, not pull requests — /api/ontology-agent/propose is retired
date: 2026-09-22
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 38d8389ec93f140f6acb8901cbc919ae7bedd210
verified_paths: [src/handlers/ontology_agent_handler.rs, tests/rec1_route_guard.rs, crates/vault/src/main.rs, crates/vault/src/propose.rs]
owner: jjohare
review_trigger: "the first caller reported still POSTing to /api/ontology-agent/propose; any change to the 410 body, or any new HTTP ontology write route"
repo: visionclaw
---

# ADR-2116 — Ontology proposals are forum ActionRequests, not pull requests

## Context

`POST /api/ontology-agent/propose` was the only sanctioned ontology write path (ADR-120, WS-1): an agent posted a proposal, the Whelk consistency gate ran, and an approved proposal became a pull request against the corpus repository. Its one HTTP consumer was agentbox's `mcp/servers/ontology-propose.js`. VisionFlow `PRD-sovereign-corpus` §3.3 replaces that loop entirely: `vault propose` builds a `PatchProposal`, runs Whelk and the conflict detector as **blockers**, and posts a forum kind-31402; a human's signed kind-31403 carries `Promote{iri}` or `Demote{iri}`; agentbox applies it through a guarded `vault edit`. A pull request is nobody's signature — it carries no `did:nostr`, no rationale requirement and no receipt ladder — so the PR path is not deprecated-but-working. It is gone.

## Decision

1. **`/api/ontology-agent/propose` answers 410 Gone, to every caller, always.** The body names its replacement: the `vault propose` command line, the decision outcomes, the apply path, and the four records that explain them. A 404 would read as a deployment fault and get retried; a 410 is terminal and names its successor.

2. **The auth and rate-limit middleware come off with it.** The nested `/propose` sub-scope, `RequireAuth::authenticated()` and `RateLimit::per_minute(20)` are removed and `/propose` becomes a plain route. A 401 on a route that can only refuse would tell a caller its credentials were the problem, which is false, and would invite exactly the retry loop the 410 exists to stop. Every route on the `/ontology-agent` surface is now anonymous because every route on it is now read-only.

3. **Shared code is untouched.** `OntologyMutationService` and its three error prefixes (`CONFLICT_BLOCKED_PREFIX`, `ENVELOPE_REJECTED_PREFIX`, `IDEMPOTENCY_CONFLICT_PREFIX`) are no longer imported by this handler but are not removed: `decision_handler.rs` and `decision_service.rs` still use them. `ProposeInput` and `AgentContext` stay in `visionclaw-domain`. `OntologyQueryService` and `build_traversal` serve the five surviving read routes.

4. **`ProposeRequest` is deleted, not parked.** It had exactly one reader, and a DTO nothing deserialises is a standing claim that the route still accepts something.

5. **`ontology_propose` is removed from `GET /ontology-agent/status`'s capability list**, because advertising it would point an agent at a 410.

6. **The REC-1 route guard is inverted, not deleted.** It asserted the route stayed auth-gated; it now asserts the route stays retired — 410 to authenticated and unauthenticated callers alike, with a body that names `vault propose`. That is the property a later refactor could silently break by re-introducing a write path. `/ontology/{load,load-axioms}` are unchanged and still gated `power_user().mutations_only()`.

## Consequences

- Ontology writes leave HTTP entirely. There is no authenticated REST mutation of the corpus; there is a signed Nostr event and a CLI. An agent that wants to change the corpus must produce something a human can sign.
- The callers still holding this URL — agentbox's `ontology-propose.js` and `ontology-bridge.js`, the `ontology-augment` and `podcast-knowledge-ingest` skills, the `ontology-curator` agent — get a 410 that tells them what to run instead until WS-G deletes and rewrites them. That is the point of keeping the route.
- Documentation drift is now visible rather than latent: `docs/reference/mcp-tools.md`, `rest-api.md` and `agents-catalog.md` still describe the propose tool, and `docs/reference/rest-api.md:719` already cited the wrong file. Correcting them is WS-G/WS-A work, tracked by this ADR's `review_trigger` rather than done here.
- **Staged, not live**: the replacement the 410 points at (`vault propose`) does not exist yet. Between this change and WS-C landing, the corpus has no agent write path at all. That is deliberate and short-lived — the alternative is leaving a PR path running that the PRD has already replaced.

## Verification

`implementation_status: partial` — the retirement is complete; the replacement it names is WS-C's.

At `verified_commit`:

- `cargo check -p visionclaw-server` — clean, no new warnings; the removed imports and DTO leave nothing dangling.
- `cargo test --test rec1_route_guard` — 5 pass: `ontology_agent_propose_is_retired_and_answers_410` (410, body `error: "route_retired"`, `replacement.command` starting `vault propose`, and an explicit assertion that the status is **not** 401/403 — a retired route must not look like an auth failure), `ontology_agent_propose_is_retired_for_authenticated_callers_too` (410 with an `Authorization` header, proving the middleware is off rather than passing), plus the three unchanged guards for the read side and the `/ontology` ingest routes.

## Re-verification — 2026-09-22 at a32abac57f3a7cfe66ab68ea1b0faca013c0d6b2

**Governed changes since `06dfe97a5`:** `src/handlers/ontology_agent_handler.rs` and `tests/rec1_route_guard.rs` now carry the retirement this record decides: `/propose` answers 410 Gone with a body naming `vault propose`, the `ProposeRequest` DTO and the handler's `OntologyMutationService`/`RequireAuth`/`RateLimit` imports are deleted, `ontology_propose` is gone from the status capability list, and the REC-1 guard asserts the route stays retired for authenticated and anonymous callers alike.

**Decision unaffected — the code caught up with the record.** `verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/handlers/ontology_agent_handler.rs`: `split(..).last()` becomes `next_back()` (same element). No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Close-out 2026-10-30

`partial / staged → complete / live`. Verified at `772039bd172027af034d64befacca1ebcf0bbc04`.

**Implementation.** The replacement the 410 names now exists.
- `vault propose` is a subcommand (`crates/vault/src/main.rs:53`, `:210`, `:417`). `cargo test -p vault --test propose_cli`
  passes 1.
- The installed binary answers `vault propose --help` with "Build a `PatchProposal` and post it as a forum 31402".

**Activation.** Runtime provenance: `visionclaw_container` runs `/app/target/dev-runtime/visionclaw-server` (build stamp `features=gpu,ontology,dev-auth`, i.e. the dev profile with the dev-auth bypass compiled in); its wrapper log (`/app/logs/rust.log`) reads `[RUST-WRAPPER][2026-10-30 19:01:06] Building from published inputs: source_sha=772039bd172027af034d64befacca1ebcf0bbc04 source_dirty=0`, so the responses below come from this commit.
- `POST /api/ontology-agent/propose`, sent with no credentials, answered `{"success":false,"error":"route_retired", …,
  "replacement":{"command":"vault propose <iri> --level content|schema …"}}`. The body comes from
  `ontology_agent_handler.rs:242`.
- `GET /api/ontology-agent/status` lists `ontology_discover, ontology_read, ontology_query, ontology_traverse,
  ontology_validate, ontology_check, ontology_check_relation` and no `ontology_propose` (decision 5).

## Scoped re-verification — 2026-11-01, ADR-2168

The CLI changes repository discovery and layout refusal before dispatch; one proposal call is rustfmt reflow only. Proposal construction, Nostr transport, HTTP retirement and route capability code are unchanged. The real propose CLI test passes in the package suite; no new signed forum transaction or HTTP deployment was exercised.

All governed paths were byte-identical between the previous verification pin and
the pre-change baseline `5e1bd90a4`. The reviewed delta is the shared-layout change
through `974daf5d22d2d0ea709140777eae58d60ddb2c36`. Existing activation and acceptance limits
remain in force; this stamp does not repeat historical runtime measurements.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `crates/vault/src/propose.rs` (`6b811f7a1`): a blocker `RESOURCE_IMMUTABLE` for an amendment that changes a page's resource IRI, and a formatting change. The retirement of `POST /api/ontology-agent/propose` (the handler and `rec1_route_guard.rs`) is untouched, and `vault propose` still builds a `PatchProposal` and posts a forum 31402. **Decision unaffected:** the added blocker narrows what may be posted without changing the forum-request model.

Re-run: `git diff 974daf5d2..81e711267 -- src/handlers/ontology_agent_handler.rs tests/rec1_route_guard.rs crates/vault/src/main.rs crates/vault/src/propose.rs`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `crates/vault/src/propose.rs` names the `RESOURCE_IMMUTABLE` blocker through the `vault_core::promotion::RESOURCE_IMMUTABLE` constant; the emitted code is byte-identical. The forum-request model is untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Implementation note — 2026-11-06 (re-verified at `809a859aa`)

- **Route count.** Decision 3's "five surviving read routes" was already wrong at `b5200feb4`. The scope has six read POSTs (`/discover`, `/read`, `/query`, `/traverse`, `/validate`, `/check`) plus `GET /status` (`src/handlers/ontology_agent_handler.rs:472-478`). The decision itself is unaffected.
- **Read routes are caller-scoped (`3d1539ef7`).** Each read handler now takes `OptionalAuth` and resolves `caller_hidden_classes`. A class hidden from the caller is answered as one never stored. The routes still carry no auth or rate-limit middleware (`:470-482`), so decision 2 still holds: they are anonymous and read-only, and only the answer depends on who asks.
- **`/propose` is unchanged.** It still answers 410 Gone with `route_retired` (`:301-303`, route `:482`), and `ontology_propose` is still absent from the status list (`:445`).

**Decision unaffected.** Re-run: `git diff b5200feb4..809a859aa -- <verified_paths>`. I checked this by reading that diff; `rec1_route_guard` was not re-run for this stamp.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `809a859aa`:
- `crates/vault/src/main.rs` (`a5a265dd4`): `vault propose --dry-run` no longer demands a signing key up front. A grouped dry run emits `{"proposal": …, "signed": false}` and no event (`:520-533`). A non-dry run is still refused before the vault loads (`:455-461`), and a keyless single-page dry run is refused after the build (`:535`). Nothing unsigned can be posted, so the forum-request model holds.
- `src/handlers/ontology_agent_handler.rs` (`57ba04beb`, `1a6dd031f`, `2dc83e43a`, `e913673e7` and their tests): read failures go through `failed()` (`:117-126`). It answers **503** when the caller's view could not be reasoned over, because ADR-2184 Q1 fails closed rather than falling back to the whole-store closure. Most of the +562 lines are the `per_view_reasoning_tests` module (`:849` on). The scope is still six read POSTs plus `GET /status` (`:470-477`), with no auth or rate-limit middleware. `/propose` still answers 410 `route_retired` (`:305-316`, route `:481`). `ontology_propose` is still absent from the status list (`:444-446`).

**Decision unaffected.** Re-run: `git diff 809a859aa..7bd25427e -- <verified_paths>`. Checked by reading that diff; `rec1_route_guard` and `propose_cli` were not re-run for this stamp.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff 7bd25427e..7da4c1798` over the governed paths). `vault/src/main.rs`: `validate` and `build --validate` call `validate_with` with `Roster::discover`. The propose path (`propose.rs`) and the forum ActionRequest route are untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `bb686f270` (1,027 passed, 0 failed, 22 ignored; every `vault` test target, including `golden_parity`, `el_profile`, `defined_classes`, `probe_consistency`, `propose_cli`, `certificate_oo_cert` and `publish_gate`), and a read-only run over the 11,649 real pages with the real (vocabulary 2) vocabulary gives the same publication answer as the code before the branch for every page.

## Re-verification — 2026-11-25 (roster, stamps, second pass)

Re-verified at `37a08cf11` (`git diff 7da4c1798..37a08cf11` over the governed paths). `crates/vault/src/main.rs`: `validate` and `gate` load the roster once with `Roster::load` and stop if it exists and will not parse. The propose path is untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `37a08cf11` (1,034 passed, 0 failed, 22 ignored).

## Status note — 2026-12-20 (header facts only)

Implementation changed from `complete` to `partial`; `decision_status`, `activation_status` and the body above are unchanged. What still holds: `/api/ontology-agent/propose` answers 410 Gone (`src/handlers/ontology_agent_handler.rs`), and `vault propose` posts a forum kind-31402. What does not: the apply half of the decision, a human's signed kind-31403 carrying `Promote{iri}` or `Demote{iri}` applied through a guarded `vault edit`. The record names agentbox `handleGovernanceDecision` as that path, and agentbox is retired. In this repository `Transition::Approve` and `Transition::Demote` (`crates/vault-core/src/promotion.rs`) are constructed nowhere outside that file and its tests, and `PromotionState` is used by no other code, so nothing here applies a promotion (register `VC-DECIDER-PUBKEY-ELEVATION-ONLY`).

The branch `fix/golden-thread-2026-12-20` closed one gap next to this and did not complete it. A relay kind-31403 that reaches decision elevation, where an approval opens an ontology pull request, now passes the decide route's `verify_signed_decision` (roster signer, no self-approval, binding, rationale) in `src/services/acsp/client.rs` (commit `c2ef50d90`). That makes the pull request follow from a verified decision. It does not apply `Promote`/`Demote` to a page. No test was re-run for this note beyond those named in that commit.

## Implementation note — 2026-12-21 (`710c29e15`, `1d2f92230`): the apply half is built, as `vault apply`, under a proposed record

**What changed.** The apply half this record's status note of 2026-12-20 found missing now exists in source and tests, designed in ADR-2234 (`decision_status: proposed`; accepting it is the owner's act). `vault apply <case>` (crate `vault`, feature `apply`) calls the server library's `services::vault_apply::apply_vault_case`, which admits the human's kind-31403 through `admit_signed_decision`, confirms it with the forum at the point of use (`case_application::confirm_at_point_of_use`), writes the page with `vault_core::apply::apply_promotion` (which constructs `Transition::Approve`, `Propose` and `Demote` through `promotion::apply_with`), stamps it with the decision and proposal event ids, and posts the forum's `applied` receipt. It replaces this record's "guarded `vault edit`" by agentbox, which is retired; the code is followed here, not the record's agentbox wording.

**What changed in `vault propose`.** Requests are filed under `vc-vault-<digest>` instead of the bare digest, and carry no NIP-40 `expiration` tag (ADR-2234, decision 2). Cases proposed under the bare digest are not applied; re-proposing files the same change under the new id.

**Header.** `implementation_status` stays `partial`, which is what is true: the panel's `demote` action is not applied (a demotion is applied by approving a demotion-level proposal), grouped proposals are not applied, and the `apply` feature is built into no image. `activation_status` stays `live` for the retirement this record decided; the apply path is active nowhere. `verified_commit` moved to `1d2f92230` (`crates/vault/src/main.rs` changed in `710c29e15` and `1d2f92230`). `decision_status` is unchanged.

**Checked by** `cargo test -p vault-core -p vault` and the server library's `services::vault_apply` tests (see ADR-2234, Verification). Nobody has run it against a live relay, forum or corpus.

## Re-verification — 2026-12-21 (`90bac7b14`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`9d077bfd0` … `90bac7b14`; an independent review's conditions): `crates/vault/src/propose.rs` binds each single-page proposal to the whole page it was made against (`base`, inside the digest, so the case id commits to it) and `crates/vault/src/main.rs` gains `vault verify` and `vault apply --allow-no-human-signer`; requests are filed as `vault-<digest>` (ADR-2234's note of 2026-12-21 after an independent review). Proposals are still forum kind-31402 requests decided by a kind-31403. **The decision holds.** Checked by reading the diff; `cargo test --no-fail-fast -p vault-core -p vault -p visionclaw-domain` (1092 passed, 0 failed) and `cargo test -p vault --features apply` (all passed) at `90bac7b14`, and the library tests (2174 passed; the 35 failures are the GPU modules', the same set by name as at `23a0e07b2`).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `90bac7b14..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `ontology_agent_handler.rs`: the text of the retired route now names `vault apply <case>` (ADR-2234) in place of the Agentbox handler.

The proposal route still answers 410 to every caller. The decision holds.

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `crates/vault/src/main.rs` gains the read-only `gaps` subcommand. The propose path is untouched. What this record states still holds; it stays proposed. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `crates/vault/src/propose.rs` changed only in test vocabularies, `crates/vault/src/main.rs` in the argument to `Vault::rules` for `vault verify` (`6cca64519`). Proposals still go out as forum ActionRequests.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/vault/src/main.rs`: the read-only `vault gaps` command, and the visibility rules take the vocabulary itself. `certify`, `propose` and `apply` are unchanged.
- `crates/vault/src/propose.rs`: test fixtures declare vocabulary 3.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `crates/vault/src/propose.rs` diffs the page's own bytes and blocks a header the applier cannot edit in place; `crates/vault/src/main.rs` changes only `vault verify`. Proposals are still forum ActionRequests and no route writes a page. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `crates/vault/src/main.rs`: `vault verify` loads its own pages and reports `CONTENT UNPROVEN`; after the merge it takes the publication rule from the vocabulary itself. `vault gaps` stands beside it.
- `crates/vault/src/propose.rs`: a proposal is diffed against the page's own bytes, and one that `vault apply` could not write exactly is blocked before anyone signs it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `vault propose` blocks a page that was edited after its last reviewed change (`EDITED_AFTER_REVIEW`), and `vault verify` has new verdicts and exit codes. Proposals are still forum action requests, and the retired route is untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `crates/vault/src/main.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault/src/propose.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`bf02b0977`)

`crates/vault/src/main.rs` gains the read-only `vault gaps` command (`d048a030b`); nothing this record governs is altered. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `crates/vault/src/main.rs`: formatting only; comments only.
- `crates/vault/src/propose.rs`: formatting only; comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`61d9caeb2`, names of hidden pages in class IRIs)

`src/handlers/ontology_agent_handler.rs` passes the ontology on when it asks what is hidden from the caller. How proposals are made and decided is as before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7b935acf5`, ADR-2267)

Point 3 no longer describes the tree: nothing called `OntologyMutationService` after this record retired its route, so it is removed, with `ProposeInput`. The three error prefixes live in `src/services/proposal_spine.rs`. `src/handlers/ontology_agent_handler.rs` changes in comments only; `/propose` still answers 410.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

Comments only: the service behind the retired route is deleted (ADR-2267). The route still answers as retired.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 8 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

10 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- `POST /api/ontology-agent/propose` answers 410 only to callers who may write. The gate answers the others 401 or 403 first. (VC-PROPOSE-BEHIND-GATE)
- So callers are told that their credentials are the problem, which this record set out to avoid. (VC-PROPOSE-BEHIND-GATE)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- 1b. The 410 body names the replacement command, decision outcomes, apply path and the records. (`ontology_agent_handler.rs:298-310`)
- 2a. The nested /propose sub-scope, RequireAuth and RateLimit are removed; /propose is a plain route. (`ontology_agent_handler.rs:460-475`)
- 4. ProposeRequest is deleted. (`ontology_agent_handler.rs:92`)
- 5. ontology_propose is not in the status capability list. (`ontology_agent_handler.rs:427-445`)
- 6a. The REC-1 guard asserts 410 to authenticated and unauthenticated callers, with a body naming vault propose. **But:** the test mounts the route without the gate, so it does not see the first point above. (`tests/rec1_route_guard.rs`)
- 6b. /ontology/{load,load-axioms} stay gated power_user().mutations_only(). (`src/handlers/api_handler/ontology/mod.rs:1773`)
- Title and context: vault propose runs Whelk and the conflict detector as blockers and posts a forum kind-31402. (`crates/vault/src/propose.rs`, `crates/vault/src/nostr.rs:110-122`)
- Apply half (notes of 2026-12-20 and 2026-12-21): a signed 31403 is applied by 'vault apply', replacing agentbox's guarded vault edit. (`crates/vault/src/main.rs:475`, `crates/vault/Cargo.toml`)

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

`crates/vault/src/{main,propose}.rs`: a proposal names hidden characters, one of a whole page says what is known of it, and two more blockers stop a diff that touches a review. The way is still the one of this record: `vault propose` posts a kind-31402, a person decides with a 31403, `vault apply` writes. No route of the server changed. The clauses hold.

## The fifth read, 2026-12-26 at `38d8389ec`

`crates/vault/src/propose.rs`: the lines a whole-page proposal lists as signed by nobody are worked out by a function of `vault-core`, which `vault apply` uses too. What is proposed, how it is decided and who writes are the same, and no route of the server changed. The clauses hold.
