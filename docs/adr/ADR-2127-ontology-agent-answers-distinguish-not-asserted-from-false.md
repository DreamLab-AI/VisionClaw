---
id: ADR-2127
title: Ontology agent answers state their basis and never report "not asserted" as "false"
date: 2026-10-05
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: a0cebbd7d54d8ffbdb24b1f9bfc5103b4c40512c
verified_paths: [src/bin/generate_types.rs, crates/visionclaw-ontology/src/open_world.rs, crates/visionclaw-ontology/src/lib.rs, crates/visionclaw-ontology/src/types/ontology_tools.rs, src/services/ontology_query_service.rs, src/handlers/ontology_agent_handler.rs, tests/ontology_agent_integration_test.rs]
owner: jjohare
review_trigger: the first entailed-false result (ADR-2125 disjointness landing); a change to the ontology-agent response types; an agent decision traced to an empty ontology result
repo: visionclaw
domain: BASELINE-architecture
---

# ADR-2127 — Ontology agent answers distinguish "not asserted" from "false"

## Context

The ontology agent surface (`src/handlers/ontology_agent_handler.rs:366-378`: discover, read, query, traverse, validate, status) returns rows and summaries (`crates/visionclaw-ontology/src/types/ontology_tools.rs:29-38,83-89,117-121`). Some types flag inference (`whelk_inferred`, `is_inferred`), but `QueryResult` and the traversal outputs do not, and no response says what an *empty* result means. The graph is open-world: no triple means the corpus does not say, not that the relationship is false. A closed-world reader — an agent, or a Cypher-trained developer — turns "no row" into "no", which the store cannot license (PRD-029 §4). Today no answer can be *entailed* false, because nothing is disjoint (ADR-2125). Once disjointness lands, three outcomes exist and the API can only express two.

## Decision

1. **Every fact carries a basis**: `asserted` (authored), `inferred` (Whelk closure), or `provenance` (named graph), on every row or edge the surface returns, including `QueryResult` rows.
2. **Membership and relation checks are tri-valued**: `entailed`, `entailed_false` (contradicts a disjointness or definition), or `not_asserted`. A boolean field is not used for these.
3. **Empty results are labelled.** An empty result carries `closure: "open"` and, for signed-in callers, the generation it was computed against (ADR-2128 `versionIRI`), so the caller can tell "the corpus is silent at this generation" from "the answer is no".
4. **The response types are generated** (`cargo run --bin generate_types`); the client and agent consumers read the new fields rather than inferring them.

## Consequences

- Agents get the information needed to ask, defer or propose rather than conclude.
- It is a breaking shape change to agent-facing types; consumers and `tests/ontology_agent_integration_test.rs` move together.
- `entailed_false` stays unreachable until ADR-2125; shipping the field first is deliberate, so the shape does not change twice.

## Verification

Not implemented. Evidence of the current state at `c4570c081`: `ontology_tools.rs:117-121` (`QueryResult` has no basis or closure field). Complete when the integration test asserts an empty query returns `closure: "open"` with a generation id, and a fixture with one disjointness returns `entailed_false`.

### Implementation evidence (2026-10-05, uncommitted on `feat/prd-029-reasoning`)

- `CARGO_TARGET_DIR=/home/devuser/workspace/.cargo-target-prd029 cargo test -p visionclaw-ontology --lib open_world`: red first (the rules replaced by a closed-world-naive baseline: 3 passed, 10 failed), then the implementation: `cargo test -p visionclaw-ontology --lib` **139 passed, 0 failed** (126 baseline + 13 new `open_world::tests`).
- Root crate (`tests/ontology_agent_integration_test.rs`, 7 new ADR-2127 tests): `cargo test --test ontology_agent_integration_test` **cannot build in-container** (`visionclaw-gpu` build.rs: `PTX validation failed for semantic_forces`). Run on the host. In-container, the service and handler files were compiled verbatim (`#[path]`) in a scratch harness crate against the real `visionclaw-domain`, `-adapters` and `-ontology`, with the ADR-2127 test section extracted verbatim: red against the HEAD service (did not compile: `missing field basis` ×4), then **7 passed**, including `test_empty_discover_is_labelled_open_with_its_generation`, `test_membership_in_a_disjoint_class_is_entailed_false` and the HTTP test over `configure_ontology_agent_routes`. The pre-existing discovery/read/Cypher tests passed in the same harness (**9 passed**).
- Not met: decision 4. `cargo run --bin generate_types` only writes the hand-maintained settings interfaces (`client/src/types/generated/settings.ts`), and no ontology-agent type is generated, so running it would change nothing relevant. Generating these types needs a generator change. No client code consumes these types today.
- Breaking change: `QueryResult.rows` is now `Vec<QueryRow { values, basis }>` instead of bare maps (no producer existed). Every other change is additive with serde defaults (`basis` on `DiscoveryResult`, `RelationshipSummary`, `InferredAxiomSummary`, `RelatedNote` and `TraversalEdge`; `scope` on `TraversalResult` and `QueryResult` and in the discover/query JSON; new `POST /ontology-agent/check`).

- Review fixes (2026-10-05): (a) generation is derived per loaded ontology and refreshed on reload: `OntologyQueryService` caches its index keyed by an order-free fingerprint of the asserted axioms, class IRIs and Whelk closure, and on change resolves the generation from the bundle `ONTOLOGY_BUNDLE_DIR` pins, else the one `$VAULT_ROOT/vault.toml` names (`[build] out` + `[build.artifacts] ontology`/`generation`), else a non-null store digest `urn:visionclaw:generation:store:sha256-12-…` of what was loaded (caveat: a vault.toml bundle older than the loaded pages still reports its own versionIRI); `answer_scope()` is now async; (b) tri-valued relation check `open_world::RelationIndex` (asserted edge; inferred via subject/object subsumption and `SubPropertyOf`; `entailed_false` only from a declared domain/range the subject/object is entailed-disjoint with), exposed as `POST /ontology-agent/check` with optional `property` (`object` accepted for `class`) and `ontology_check_relation` in `/status`; (c) `version_iri_from_turtle` reads only the `owl:versionIRI` of a subject typed `owl:Ontology`, with a tokenizer that skips literals, comments and other subjects; (d) `read_note` uses `SubsumptionIndex::subject_view` (ancestors and descendants walked once) on the cached index and `traverse` lists classes once per walk. `cargo test -p visionclaw-ontology --lib` in place: red first (version-IRI test failed; new API did not compile), then 148 passed (139 + 9 new). Root crate via the scratch harness compiling the service and handler verbatim (`#[path]`): the new tests were red against reconstructed pre-fix copies (`generation is null` for production construction; missing `check_relation`/`with_bundle_location`), then 12 ADR-2127 tests passed (7 prior + 5 new) and the 9 pre-existing discovery/read/Cypher tests passed. Host run still owed: `cargo test --test ontology_agent_integration_test`.

- Defect fix 7 (2026-10-05): fixed `clippy::redundant_closure` at `open_world.rs:478` (`.and_then(expand)`). `cargo clippy -p visionclaw-ontology --no-deps --all-targets -- -D warnings 2>&1 | grep -c open_world` now prints 0. The remaining errors are pre-existing debt in other modules. `cargo test -p visionclaw-ontology --lib`: 148 passed.
- Defect fix 8, a cheap cache check (2026-10-05): the repository exposes no sound store revision. The Oxigraph `Store` is shared through `store()` with direct writers (GitHub sync, the decision handler, the mutation service), so a repository-side counter would serve a stale generation. `loaded()` therefore still reads the axioms, but it no longer materialises every class. The new `OntologyRepository::class_iris` (a default method, overridden in Oxigraph with a `SELECT DISTINCT ?s` probe) supplies the class set. The Whelk closure is keyed on the new `WhelkInferenceEngine::generation` counter, which is bumped on every write to the cached closure, instead of being cloned and hashed. The hierarchy is read only on a rebuild, under the same guard as the generation it is keyed by. In place, `cargo test -p visionclaw-adapters --lib` gives 78 passed (the 2 new tests were red first). The root service was checked in a /dev/shm scratch harness compiling `loaded`, `fingerprint_of`, `loaded_from` and `loaded_for` verbatim over an in-memory Oxigraph store. It shows no rebuild when nothing changed (`Arc::ptr_eq`), and a rebuild on a new axiom, a new class or a Whelk reload, with the answers following the change. On 9,000 classes with 2 KB bodies, the cache check per request fell from 378–413 ms to 135 ms. Host run still owed: `cargo test --test ontology_agent_integration_test`.

## Close-out 2026-10-31 — decision 4 (generated types)

**Gap verified at `1c1ac674b`:** `src/bin/generate_types.rs` emitted only `client/src/types/generated/settings.ts`; `grep -n ontology src/bin/generate_types.rs` was empty. The gap was real. No client code consumes these types, so nothing else moved.

**Change:** `generate_types` now also writes `client/src/types/generated/ontology-agent.ts` (a build artefact: `client/src/types/generated/` is gitignored and regenerated by `npm run build` through `types:generate`). It emits `FactBasis`, `Entailment` (`"entailed" | "entailed_false" | "not_asserted"`), `Closure`, `RelationConstraint`, `AnswerScope`, `DisjointnessWitness`, `MembershipCheck(Input)`, `RelationCheck(Input)`, `RelationWitness`, `QueryRow`, `QueryResult`, `DiscoveryResult`, `RelationshipSummary`, `InferredAxiomSummary`, `RelatedNote` and `TraversalNode/Edge/Result`, and an `isEntailedFalse` guard. Two deliberate choices:

- **Scope.** The file covers the *response* payload types only. The `*Input` interfaces are the crate's tool-schema types, not HTTP request bodies (the handler's request structs are camelCase), and the handler's `success`/`results`/`count` envelopes are untyped.
- **Wire names, not camelCase.** The `settings.ts` pass camel-cases fields because the settings API does; the ontology-agent surface serialises with serde defaults, so the file keeps `snake_case` and bypasses `convert_to_camel_case`.
- **Anti-drift rather than a second hand-kept copy.** The enum unions are built by serialising the Rust variants (an exhaustive `match` forces an edit when a variant is added, but the variant arrays are separate consts, so a forgotten array entry is caught only by review: `strum` is not a dependency and stable Rust cannot enumerate variants), and a test serialises a sample of every emitted struct and requires its JSON keys to equal the TypeScript interface's fields. A field added to `ontology_tools.rs` without a generator change fails `cargo test --bin generate_types`. Only key names are checked, not field types or optionality. The interfaces themselves are still hand-written (the repo's existing generator idiom); `specta` is a root dependency but the ontology crate does not derive it, and adding that is a larger change than this record needs.

**Evidence:** `cargo test --bin generate_types` → 5 passed (2 pre-existing, 3 new). `cargo run --bin generate_types` wrote both files; `tsc --noEmit --strict --skipLibCheck client/src/types/generated/ontology-agent.ts` → clean. `cargo clippy` reports nothing in `src/bin/generate_types.rs`.

**Status stays `partial`.** Decision 4 now holds. The other half of the gap is out of scope and recorded: "ADR-2125 disjointness producing the first `entailed_false`" depends on corpus vocabulary declaring `owl:disjointWith`; until then `entailed_false` is reachable only in fixtures. The host run of `cargo test --test ontology_agent_integration_test` recorded above is also still owed (`visionclaw-gpu` PTX validation blocks it in-container).

**Re-verification 2026-10-31:** review fixes applied; re-run `git diff 1c1ac674b..685bc974ce4b4f813ffa247be0f866ebe27328bd -- src/bin/generate_types.rs`.

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** `generate_types.rs` gains one `layout_mode` line in the hand-written settings interface (ADR-2140 item 1). It still emits only the settings interfaces and the ontology-agent types it emitted; nothing this record decides changed. **Decision unaffected.** Re-run: `git diff --stat 75b72416b 93302275e -- src/bin/generate_types.rs`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

## 2026-12-13 amendment — inspect a private analytical answer

The Query pane accepts Loom ADR-140 `grounded-task/v1` reports locally.
A reported record is a lexical match or explicit data binding. An empty
selection means `not_asserted` for this search. Neither outcome establishes
an OWL entailment. The displayed count covers the selected records only.
Truncation and the report generation remain visible.

The inspector follows answer → count → record or assertion → source →
concept. It treats the file as untrusted display data, bounds file size
and graph depth, rejects forward edges and renders values as text. It
does not resolve links, call a model, persist inputs, or publish them to
the shared graph. The user can clear the in-memory selection. Replay
belongs to the local producer with current access to the original data.
A structurally valid report carries no proof of authenticity.

The React component and tests live under
`client/src/features/ontology/components/TaskInspector.tsx` and
`__tests__/TaskInspector.test.tsx`. No ontology REST response changes.

## Note — 2026-12-28: `/read` and `/validate` carry the labels

`/read` and `/validate` answer with `scope` (closure, generation, whether inference is loaded), and `/read` lists `ontology_metadata.parents`, each parent with its basis. Both are additions; `parent_classes` and every other field are unchanged.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 4 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- `/read` gives parent classes without a basis. (VC-READ-ANSWERS-UNLABELLED) **Settled at `8aede9641`:** `parents` carries each with its basis.
- `/read` and `/validate` do not say that an empty answer is open-world. (VC-READ-ANSWERS-UNLABELLED) **Settled at `8aede9641`:** both carry `scope`.

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- D4b: client and agent consumers read the new fields

**Holds**

- D2: membership and relation checks answer entailed_true, entailed_false or not_asserted, never a bare false (`ontology_query_service.rs`, `open_world.rs:197-234`)
- D4a: TypeScript types for the new fields are generated from Rust (`src/bin/generate_types.rs:57`, `client/package.json`)
- Amendment 2026-12-13: a local task inspector shows a task's report without network or storage, with bounded input (`client/src/features/ontology/components/TaskInspector.tsx`, `OntologyTabContent.tsx:79-82`)
- Consequence: the integration test asserts the new shapes (`tests/ontology_agent_integration_test.rs:226-519`)

**Read since.** Only what had changed in the cited files was read, not every clause again.

- **`ad200cbab`, labels on every answer (read on 2026-12-28).** `/read` and `/validate` carry the scope, and the generation is given to signed-in callers only (point 3 as amended). The generator now writes the types of the `/read` note, its parents included, so decision 4 holds for them; no client reads them yet. The three-valued answers did not change. The clauses hold.
- **`9bb6e66ef`, types for another feature (read on 2026-12-29).** `generate_types.rs` also writes `client/src/types/generated/candidates.ts` for the co-analysis replies. What it writes for the ontology agent is unchanged, and so are the services and the handler. The clauses hold as recorded.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `generate_types.rs`: the types of the co-analysis replies are now committed, with a header that says how they are made and a test that they are current, because the client imports tables from them. The types of the ontology agent are still ignored by git and made by `npm run build`, and what is written for them is unchanged. The clauses hold as recorded.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `generate_types.rs` writes one more table of words, for a question in a room. What is written for the ontology agent is unchanged. The clauses hold as recorded.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-07, `7bd25427e`.** **Decision 3 is extended, not changed** (`e913673e7`). `AnswerScope` gains `inference_loaded: bool` (`crates/visionclaw-ontology/src/types/ontology_tools.rs:85`, serde default `false`; `with_inference_loaded` `:99`). The query service fills it from the engine it reasons with (`src/services/ontology_query_service.rs:67`). A `not_asserted` answer computed before any Whelk closure is loaded can therefore be told apart from one computed with the closure loaded. `closure: "open"` and `generation` are unchanged. **Per-caller answers** (`3d1539ef7`, `57ba04beb`, `1a6dd031f`). A class hidden from the caller is answered as one never stored. For a caller whose view hides classes, inferred facts are re-derived over that view (`with_view_reasoner`, `ontology_query_service.rs:115`). If that is not possible the handler answers 503 rather than serving the whole-store closure (see ADR-2116's 2026-11-07 note).
- **2026-11-10, `7a6adcc83`.** Governed-path change: `crates/visionclaw-ontology/src/lib.rs` changes one doc line (the deleted `ontology_pipeline_service` is no longer listed). With `qualityGates.ontologyReasoning` off (default on), the shared engine holds no inferred closure, so answers come from asserted axioms only; the not-asserted versus false distinction is unchanged.
- **2026-12-21, `ed35652a5`.** Governed change in `7a6adcc83..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `ontology_agent_handler.rs`: the text of the retired route now names `vault apply <case>` (ADR-2234) in place of the Agentbox handler.

**Earlier wording.** This entry replaced 15 sections on 2026-12-26; 7 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2127-ontology-agent-answers-distinguish-not-asserted-from-false.md`; a pointer elsewhere in this record to a re-verification means that text.
