---
id: ADR-2116
title: Ontology proposals are forum ActionRequests, not pull requests — /api/ontology-agent/propose is retired
date: 2026-09-22
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: b9a0bdb77622f08c77855827e9ee79cccf7e8297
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

## Implementation note — 2026-11-06 (re-verified at `809a859aa`)

- **Route count.** Decision 3's "five surviving read routes" was already wrong at `b5200feb4`. The scope has six read POSTs (`/discover`, `/read`, `/query`, `/traverse`, `/validate`, `/check`) plus `GET /status` (`src/handlers/ontology_agent_handler.rs:472-478`). The decision itself is unaffected.
- **Read routes are caller-scoped (`3d1539ef7`).** Each read handler now takes `OptionalAuth` and resolves `caller_hidden_classes`. A class hidden from the caller is answered as one never stored. The routes still carry no auth or rate-limit middleware (`:470-482`), so decision 2 still holds: they are anonymous and read-only, and only the answer depends on who asks.
- **`/propose` is unchanged.** It still answers 410 Gone with `route_retired` (`:301-303`, route `:482`), and `ontology_propose` is still absent from the status list (`:445`).

**Decision unaffected.** Re-run: `git diff b5200feb4..809a859aa -- <verified_paths>`. I checked this by reading that diff; `rec1_route_guard` was not re-run for this stamp.

## Status note — 2026-12-20 (header facts only)

Implementation changed from `complete` to `partial`; `decision_status`, `activation_status` and the body above are unchanged. What still holds: `/api/ontology-agent/propose` answers 410 Gone (`src/handlers/ontology_agent_handler.rs`), and `vault propose` posts a forum kind-31402. What does not: the apply half of the decision, a human's signed kind-31403 carrying `Promote{iri}` or `Demote{iri}` applied through a guarded `vault edit`. The record names agentbox `handleGovernanceDecision` as that path, and agentbox is retired. In this repository `Transition::Approve` and `Transition::Demote` (`crates/vault-core/src/promotion.rs`) are constructed nowhere outside that file and its tests, and `PromotionState` is used by no other code, so nothing here applies a promotion (register `VC-DECIDER-PUBKEY-ELEVATION-ONLY`).

The branch `fix/golden-thread-2026-12-20` closed one gap next to this and did not complete it. A relay kind-31403 that reaches decision elevation, where an approval opens an ontology pull request, now passes the decide route's `verify_signed_decision` (roster signer, no self-approval, binding, rationale) in `src/services/acsp/client.rs` (commit `c2ef50d90`). That makes the pull request follow from a verified decision. It does not apply `Promote`/`Demote` to a page. No test was re-run for this note beyond those named in that commit.

## Implementation note — 2026-12-21 (`710c29e15`, `1d2f92230`): the apply half is built, as `vault apply`, under a proposed record

**What changed.** The apply half this record's status note of 2026-12-20 found missing now exists in source and tests, designed in ADR-2234 (`decision_status: proposed`; accepting it is the owner's act). `vault apply <case>` (crate `vault`, feature `apply`) calls the server library's `services::vault_apply::apply_vault_case`, which admits the human's kind-31403 through `admit_signed_decision`, confirms it with the forum at the point of use (`case_application::confirm_at_point_of_use`), writes the page with `vault_core::apply::apply_promotion` (which constructs `Transition::Approve`, `Propose` and `Demote` through `promotion::apply_with`), stamps it with the decision and proposal event ids, and posts the forum's `applied` receipt. It replaces this record's "guarded `vault edit`" by agentbox, which is retired; the code is followed here, not the record's agentbox wording.

**What changed in `vault propose`.** Requests are filed under `vc-vault-<digest>` instead of the bare digest, and carry no NIP-40 `expiration` tag (ADR-2234, decision 2). Cases proposed under the bare digest are not applied; re-proposing files the same change under the new id.

**Header.** `implementation_status` stays `partial`, which is what is true: the panel's `demote` action is not applied (a demotion is applied by approving a demotion-level proposal), grouped proposals are not applied, and the `apply` feature is built into no image. `activation_status` stays `live` for the retirement this record decided; the apply path is active nowhere. `verified_commit` moved to `1d2f92230` (`crates/vault/src/main.rs` changed in `710c29e15` and `1d2f92230`). `decision_status` is unchanged.

**Checked by** `cargo test -p vault-core -p vault` and the server library's `services::vault_apply` tests (see ADR-2234, Verification). Nobody has run it against a live relay, forum or corpus.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 8 clauses hold, 2 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- `POST /api/ontology-agent/propose` answers 410 only to callers who may write. The gate answers the others 401 or 403 first. (VC-PROPOSE-BEHIND-GATE) *(Settled at `26f1ba536`; see "Read since".)*
- So callers are told that their credentials are the problem, which this record set out to avoid. (VC-PROPOSE-BEHIND-GATE) *(Settled at `26f1ba536`; see "Read since".)*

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`e3a1adb8e`, vault follow-ups.** `crates/vault/src/{main,propose}.rs`: a proposal names hidden characters, one of a whole page says what is known of it, and two more blockers stop a diff that touches a review. The way is still the one of this record: `vault propose` posts a kind-31402, a person decides with a 31403, `vault apply` writes. No route of the server changed. The clauses hold.
- **`38d8389ec`, the fifth read.** `crates/vault/src/propose.rs`: the lines a whole-page proposal lists as signed by nobody are worked out by a function of `vault-core`, which `vault apply` uses too. What is proposed, how it is decided and who writes are the same, and no route of the server changed. The clauses hold.
- **`7e3f4b48e`, the generation on read answers (2026-12-28).** `ontology_agent_handler.rs` now gives `scope` on `/read`, `/validate` and `/status`, with the generation for signed-in callers only. All are still read routes, `/propose` and its 410 did not change, and `ontology_propose` is still out of the capability list. The clauses hold, with the points under **Differs**.
- **`19027a6b4`, 410 to every caller; no expiry (read on 2026-12-28).** The two points under **Differs** are settled at `26f1ba536`: the role gate lets `POST /api/ontology-agent/propose` through, so every caller is answered 410 (clause 1), with a test at the gate. `crates/vault/src/propose.rs` no longer stamps an expiry; `vault propose` posts a kind-31402 as before. The clauses hold.
- **`11defe3cc`, help text only (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: `vault build --help` no longer prints what `VAULT_EMBED_ENDPOINT` holds. `vault propose` and the routes did not change. The clauses hold.
- **`b9a0bdb77`, no address in the output (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: help, errors, success messages and reasons name the settings of the relay and the forum and not their addresses, and the JSON of `propose` and `panel publish` has no field `relay` any more. The reason in the page check of a new proposal, which is signed, names the forum's setting too. How a proposal is made, posted and decided, and to where it goes, is the same. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-01.** The CLI changes repository discovery and layout refusal before dispatch; one proposal call is rustfmt reflow only. Proposal construction, Nostr transport, HTTP retirement and route capability code are unchanged. The real propose CLI test passes in the package suite; no new signed forum transaction or HTTP deployment was exercised.
- **2026-11-07, `7bd25427e`.** `crates/vault/src/main.rs` (`a5a265dd4`): `vault propose --dry-run` no longer demands a signing key up front. A grouped dry run emits `{"proposal": …, "signed": false}` and no event (`:520-533`). A non-dry run is still refused before the vault loads (`:455-461`), and a keyless single-page dry run is refused after the build (`:535`). Nothing unsigned can be posted, so the forum-request model holds. It answers **503** when the caller's view could not be reasoned over, because ADR-2184 Q1 fails closed rather than falling back to the whole-store closure.
- **2026-12-21, `ed35652a5`.** Governed change in `90bac7b14..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `ontology_agent_handler.rs`: the text of the retired route now names `vault apply <case>` (ADR-2234) in place of the Agentbox handler.
- **2026-12-22, `3c649bac5`.** Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `crates/vault/src/propose.rs` diffs the page's own bytes and blocks a header the applier cannot edit in place; `crates/vault/src/main.rs` changes only `vault verify`. Proposals are still forum ActionRequests and no route writes a page. **The decision holds.**
- **2026-12-22, `527657593`.** Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `vault propose` blocks a page that was edited after its last reviewed change (`EDITED_AFTER_REVIEW`), and `vault verify` has new verdicts and exit codes. Proposals are still forum action requests, and the retired route is untouched. **The decision holds.**
- **2026-12-24, `7b935acf5`.** Point 3 no longer describes the tree: nothing called `OntologyMutationService` after this record retired its route, so it is removed, with `ProposeInput`. The three error prefixes live in `src/services/proposal_spine.rs`. `src/handlers/ontology_agent_handler.rs` changes in comments only; `/propose` still answers 410.

**Earlier wording.** This entry replaced 26 sections on 2026-12-26; 10 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2116-ontology-proposals-are-forum-action-requests-not-prs.md`; a pointer elsewhere in this record to a re-verification means that text.

## Amendment, 2026-12-28: the retired route says it is gone to everyone

The `/api` role gate asked for a writing role before `POST /api/ontology-agent/propose` could answer, so a caller without one was told its credentials were at fault (401 or 403) when the route no longer exists. The gate now lets that method and path through, and every caller is answered 410. The handler reaches no service and changes nothing; the route is listed, with that reason, among the writes open to an unsigned caller (`api_routes.rs`). In read-only demo mode the demo guard still answers first.
