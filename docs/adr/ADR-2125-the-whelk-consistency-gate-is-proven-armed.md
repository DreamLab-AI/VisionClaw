---
id: ADR-2125
title: The Whelk consistency gate must be provably armed — register and wire the existing disjoint-with key for sibling partitions, add end-to-end probes, and a zero-unsatisfiable build gate
date: 2026-10-05
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: bfd5442bae9c3f0e691d832591c9c0bf4cabed71
verified_paths: [crates/vault-core/src/consistency.rs, crates/vault-core/src/lib.rs, crates/vault/src/model.rs, crates/vault/src/build/turtle.rs, crates/vault/src/whelk.rs, crates/vault/src/validate.rs, crates/vault/src/build/mod.rs, crates/vault/src/propose.rs, crates/vault/tests/probe_consistency.rs, src/actors/elevation_actor.rs]
owner: jjohare
review_trigger: the `disjoint-with` key entering ontology/vocabulary.yaml; any proposal to re-enable domain-root disjointness; a WHELK_INCONSISTENT blocker firing on a real proposal
repo: visionclaw
domain: VAULT-corpus-format
---

# ADR-2125 — The Whelk consistency gate must be provably armed

> **Current state, 2026-12-21.** The review trigger has fired: `disjoint-with` is in the corpus vocabulary and three knowledge pages use it (visionGraph `29d6a86dc`). The status stays `staged`: I have not seen a build of the live corpus with the gate armed, and `ontomark`, not `crates/vault`, now builds the published corpus.

## Context

Invariant 9 makes Whelk inconsistency a non-approvable blocker. Two write paths run it, and they disagree about disjointness. The **elevation actor** already reads a hand-added `disjoint-with` key into `DisjointWith` axioms (`src/actors/elevation_actor.rs:591-593,655-658`). It is tested end to end through draft parsing (`gate_blocks_draft_inconsistent_with_base`, `elevation_actor.rs:1910`), but not through `run_consistency_gate`. It also returns a free-text `Err`, not the `WHELK_INCONSISTENT` code (`elevation_actor.rs:693-698`). **`vault propose`** builds its graph with `turtle::build_graph` and reasons with `whelk::reason` (`crates/vault/src/propose.rs:107-108`). There, `disjoint-with` is not in `ontology/vocabulary.yaml`, the emitter writes no `owl:disjointWith`, and `vault::whelk` has no extraction for it (`crates/vault/src/whelk.rs:28-37`). Domain-root disjointness is deliberately off (`crates/vault/src/build/turtle.rs:15-18`: it once made 98.8% of classes unsatisfiable). On this path nothing can be unsatisfiable, so `WHELK_INCONSISTENT` (`propose.rs:117-122`) cannot fire, and no test drives it (the only fixture is hand-made, `crates/vault-core/src/proposal.rs:409`).

## Decision

1. **One key, both paths, siblings only.** `disjoint-with` is registered in `vocabulary.yaml` as a provisional key (a signed Schema change). It is emitted as `owl:disjointWith` and extracted by `vault::whelk` into `DisjointClasses`. Members must share a direct parent. Domain roots and taxonomy categories are refused by `vault validate` (`DISJOINT_NOT_SIBLINGS`), and the elevation actor applies the same rule, so the two paths cannot diverge again.
2. **One blocker code.** The elevation gate reports `WHELK_INCONSISTENT` with the unsatisfiable class, matching `vault propose`.
3. **Probe cases are permanent regression tests.** Each write path carries a probe — `P ⊑ A`, `P ⊑ B`, `A disjoint-with B` — that must yield `WHELK_INCONSISTENT`: through `vault propose` on built output, and through the elevation actor's `run_consistency_gate`, not just `check_axiom_set`. A probe that passes cleanly fails CI. Probes live in test fixtures, never in `knowledge/`.
4. **Zero-unsatisfiable build gate.** `vault build` fails if any class is unsatisfiable, and names root causes (unsatisfiable classes not derived from another unsatisfiable class).
5. **Delta-scoped like the conflict gate.** A proposal blocks only on unsatisfiability it introduces or touches (`src/services/ontology_conflict_gate.rs:19-29`).

## Consequences

- "Whelk-gated" becomes true on the `vault propose` path, and CI keeps proving it.
- Disjointness invites the 98.8% failure back if misused; the sibling-only rule and the build gate contain it.
- `turtle.rs:1033` (`no_domain_disjointness_is_emitted`) checks only `AllDisjointClasses` on an empty corpus; it is narrowed or replaced by a test that domain roots never receive `owl:disjointWith`.
- Integrity (cycles, contradictions) stays with the conflict gate. This ADR arms consistency only (DDD-020 I07).

## Verification

Not implemented. Evidence of the current state at `c4570c081`: the elevation reader at `elevation_actor.rs:655-658`; no `owl:disjointWith` constant or extraction in `whelk.rs:28-37`; no `disjoint` key in `vocabulary.yaml`; the free-text error at `elevation_actor.rs:693-698`. Complete when both probes in item 3 are red without the disjointness axiom and green with it.

Red probes (item 3) landed, `#[ignore = "ADR-2125: red probe until disjointness lands"]`; un-ignore when items 1-2 land. Run with `CARGO_TARGET_DIR=/home/devuser/workspace/.cargo-target-prd029`:

- `cargo test -p vault --test probe_consistency -- --include-ignored` (2026-10-05): 1 passed (`control_without_disjointness_has_no_whelk_inconsistent`), 1 failed (`probe_disjoint_parents_block_with_whelk_inconsistent_naming_p`, `blockers: []`) — red as intended. Default run: 1 passed, 1 ignored.
- `cargo test --lib probe_ -- --include-ignored` (elevation actor: `probe_gate_reports_whelk_inconsistent_for_disjoint_parents`, ignored; `probe_control_gate_passes_without_disjointness`): not executed in-container — the root crate does not build here (`crates/visionclaw-gpu/build.rs:240` PTX validation panic). Run on the host build.

Implementation (2026-10-05, items 1-5; `CARGO_TARGET_DIR=/home/devuser/workspace/.cargo-target-prd029`). Both probes are un-ignored.

- Red before the implementation: `cargo test -p vault --test probe_consistency` gave 1 passed, 1 failed (`probe_disjoint_parents_block_with_whelk_inconsistent_naming_p`, `blockers: []`). `cargo test -p vault --lib` with the new tests did not compile (no `DISJOINT_WITH_JSON_KEY`, `OWL_DISJOINT_WITH`, `Reasoning::root_causes`). After the API landed, 5 failed until the emitter and the `DISJOINT_NOT_SIBLINGS` rule were in.
- `cargo test -p vault --test probe_consistency`: 2 passed, 0 ignored.
- `cargo test -p vault --lib`: 318 passed. New tests: whelk extraction and root causes (4), turtle emission (4, replacing `no_domain_disjointness_is_emitted` with `domain_roots_never_receive_owl_disjoint_with`), `DISJOINT_NOT_SIBLINGS` (4), the build gate (2), propose delta scoping (3).
- `cargo test -p vault`, all targets: lib 318, bin 8, build_cli 1, create_cli 2, el_profile 2, golden_parity 15, probe_consistency 2, propose_cli 1, publish_gate 6, whelk_scaling 1 (4 ignored), doctests 7.
- `cargo test -p vault-core`: lib 108 (7 new in `consistency`), real_vocabulary 6 (the real vocabulary with `disjoint-with` registered), doctests 22.
- `cargo clippy -p vault -p vault-core --all-targets`: no warnings. `RUSTDOCFLAGS=-D warnings cargo doc -p vault -p vault-core --no-deps`: clean.
- Real corpus (`vault --repo visionGraph validate`, then `build --out <scratch>`): exit 0 and exit 0. Whelk ran over 10,069 classes and 0 `disjointWith` axioms, the zero-unsatisfiable gate passed, and 28,126 artefacts were written.
- Negative checks on a scratch copy of the real corpus: `Agent Communication Protocol` `disjoint-with` its sibling `Agent-to-Agent Protocol` validated, then `build` exited 1 with `UNSATISFIABLE_CLASSES: 3 unsatisfiable class(es); no bundle written. 1 root cause(s): .../class/agent-to-agent-protocol`. `Neural Rendering` `disjoint-with` a non-sibling made `validate` exit 1 with `DISJOINT_NOT_SIBLINGS`.
- Elevation actor: `cargo test --lib probe_` still cannot build in-container (`visionclaw-gpu` build.rs PTX validation). As a substitute, a scratch crate compiled `parse_draft_axioms`, `check_draft_disjointness` and the gate body, extracted verbatim, against the real `visionclaw-domain`, `visionclaw-adapters` and `vault-core`. Its six tests passed: probe, control, non-sibling refusal, sibling admission, domain-root refusal, pre-existing unsatisfiability not blamed. The probe's error reads `[WHELK_INCONSISTENT] urn:ngm:class:test is subsumed by owl:Nothing`. The in-crate tests still need a run on the host: `cargo test --lib -- probe_ gate_`.

- Review fix (2026-10-05, elevation sibling rule vs IRI-storing base): `check_draft_disjointness` now keys parents by `class_ref_iri` (the actor's own `slugify` → `ngm::class_iri` mapping; an IRI contributes its local name) on both sides, and `parse_draft_axioms` mints wikilink titles/slugs to that class IRI (IRIs kept as written). Root crate cannot build in-container: in a scratch crate compiling the functions extracted verbatim from `elevation_actor.rs` against the real `visionclaw-domain`/`-adapters`/`vault-core`, the 3 new tests were red first (2 failed; the non-sibling control passed), then 11 passed (3 new + the 8 existing GOV-7/ADR-2125 gate tests). Host run still owed: `cargo test --lib -- probe_ gate_ sibling_rule draft_wikilink`.

- Defect fix 4, draft titles resolve against the base (2026-10-05): `slugify(title)` does not reproduce the stored resource for 430 of the 9,380 real classes (`VeChain` → `vechain`, stored `ve-chain`; `FigJam` → `fig-jam`). The elevation gate now parses the draft against `BaseClassIndex`, built from the base repository's classes. Lookup order is page file stem, then `rdfs:label` or preferred term (case-insensitive, as `project_ontology` does), then the stored IRI's `class_key`. Only a name the base does not hold is minted. The same resolved IRIs feed the sibling rule and the Whelk axioms. `run_consistency_gate` now takes the draft text, and `draft_target_iri` is deleted. The root crate cannot build in-container, so verification used a /dev/shm scratch crate compiling the functions verbatim against the real `visionclaw-domain`/`-adapters`/`vault-core`. There, the 3 new VeChain/FigJam tests were red against the old minting, then all 14 gate and parse tests passed. Run over the real corpus, every class's page id resolved to its stored resource (0 misses, against 430 for slug minting). Six titles shared by two pages, such as `Cryptographic Primitive.md` and `bc-cryptographic-primitive.md`, resolve to the page whose file carries the title, as a wikilink does. Host run still owed: `cargo test --lib -- probe_ gate_ sibling_rule draft_wikilink titles_whose whelk_gate_reasons`.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/vault/src/build/mod.rs`: two test asserts become `assert_eq!(.., [])`; `crates/vault/src/build/turtle.rs`: two test asserts become `assert_eq!(.., [])`; `crates/vault/src/propose.rs`: four test asserts become `assert_eq!`/`assert_ne!` against `[]`; `crates/vault/src/whelk.rs`: two test asserts become `assert_eq!(.., [])`; `src/actors/elevation_actor.rs`: a test helper builds `Node` with a struct literal. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-checked at b4a175412 (2026-10-19)

**Holds.** Governed changes since f6a502e47 are the corpus-layout move (no `pages/` level), 34 new taxonomy category slugs and a ninth domain root in `vault-core/src/consistency.rs` (`DOMAIN_ROOT_SLUGS`, `CATEGORY_SLUGS`, so the sibling-only rule now also refuses the new roots and categories), and the attribution roster. The decision is intact. Fresh anchors at HEAD (the Context line numbers are pre-implementation history):
- **D1:** the key is registered in the corpus's own `ontology/vocabulary.yaml` (outside this repository; the emitter's vocabulary fixture is `turtle.rs:1293`), and emitted as `owl:disjointWith` at `turtle.rs:397-420`; `DISJOINT_NOT_SIBLINGS` at `vault-core/src/consistency.rs:47`, applied by `check_disjoint_pair` (`:177`) from `validate.rs:686-698` and from the elevation actor's `check_draft_disjointness` (`elevation_actor.rs:791`).
- **D2:** one blocker shape, `whelk_inconsistent` (`consistency.rs:213`), used by `propose.rs:137` and the elevation gate (`elevation_actor.rs:847`, `run_consistency_gate` `:851`).
- **D3:** probes are live, not ignored: `crates/vault/tests/probe_consistency.rs:104` and `:130`; `probe_gate_reports_whelk_inconsistent_for_disjoint_parents` (`elevation_actor.rs:2218`).
- **D4:** the zero-unsatisfiable build gate (`build/mod.rs:351-357`, `unsatisfiable_message` `:576`).
- **D5:** the elevation gate blocks only on introduced unsatisfiability (`elevation_actor.rs:886-905`, test `:2498`).

Not re-run: no build was permitted. Governing document `docs/VAULT-corpus-format.md` listed this ADR as proposed; corrected in the same change (version 2.3.0), including Invariant 9.

## Re-checked at 8e380aad3 (2026-10-20)

Governed change since 2107637d6: `crates/vault/src/propose.rs` (9717f9d07, ADR-2147) adds an RDFS certificate to `Assessment` and the consequence delta to the proposal; `delta()`, the `WHELK_INCONSISTENT` scoping and the probe are untouched. `cargo test -p vault --test probe_consistency`: 2 passed. **Still holds.**

Re-verified 2026-10-30 at c75004696: `crates/vault/src/model.rs` changes one rustdoc link only (the ADR-2147 rustdoc fix). The Whelk gate is untouched. The decision holds.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `crates/vault/src/propose.rs` (`6b811f7a1`): `build_with_certificates` adds a `RESOURCE_IMMUTABLE` blocker for an amendment that changes an existing page's resource IRI. The consistency gate (`consistency.rs`, `whelk.rs`, `elevation_actor.rs`) and the Whelk blocker are untouched; the new blocker is an additional, independent refusal. **Decision unaffected.**

Re-run: `git diff c75004696..81e711267 -- crates/vault-core/src/consistency.rs crates/vault-core/src/lib.rs crates/vault/src/model.rs crates/vault/src/build/turtle.rs crates/vault/src/whelk.rs crates/vault/src/validate.rs crates/vault/src/build/mod.rs crates/vault/src/propose.rs crates/vault/tests/probe_consistency.rs src/actors/elevation_actor.rs`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `crates/vault/src/propose.rs` names the `RESOURCE_IMMUTABLE` blocker through a constant; the emitted code is byte-identical. The consistency gate is untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-15

Only metadata fields and fixture constructors changed in the governed code. The Whelk and conflict controls pass, including the armed inconsistency probes; no trust or review result substitutes for a consistency gate.

Evidence: `cargo test -p vault-core -p vault --tests` against published
ontomark-parse 0.1.4: 520 passed, 5 existing diagnostics ignored. The source
review contract is recorded in VisionFlow ADR-2024 and Ontomark ADR-OM-013.

Re-verified 2026-11-17 at c143ef890: `elevation_actor.rs`: one forum-contract test added in `mod tests`; the consistency gate and its probes are untouched; this record makes no claim about it.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff c143ef890..b188b0397 -- src/actors/elevation_actor.rs` is one added line, `provenance: None` in a test fixture `Edge` (`:1969`). The Whelk consistency gate this record proves armed is untouched. Decision holds.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff b188b0397..7da4c1798` over the governed paths). `lib.rs`, `build/mod.rs`, `model.rs`, `validate.rs` and `elevation_actor.rs`: The changes are additive: the vocabulary 3 `working_types` map form and per-type rules in `vocabulary.rs`, the roster-aware `validate_with` (with `validate` kept) and the `INVALID_*` checks in `validate.rs`, the `Rules` argument threaded into `model.rs`, `projection.rs` (the census) and `build/mod.rs`, and the new `vault-core` modules exported from `lib.rs`. Under vocabulary 2 nothing new is an error; one thing is new as a warning: an unreadable `generated`, `verified` or `sources` value, which the old reader discarded without a word, is now reported (`INVALID_STAMP`, `INVALID_SOURCE`; 0 such values in the real corpus, measured read-only). The `disjoint-with` key, the consistency gate and `probe_consistency` are untouched (`elevation_actor.rs` gains one `Rules::PublicFlag` argument). `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `bb686f270` (1,027 passed, 0 failed, 22 ignored; every `vault` test target, including `golden_parity`, `el_profile`, `defined_classes`, `probe_consistency`, `propose_cli`, `certificate_oo_cert` and `publish_gate`), and a read-only run over the 11,649 real pages with the real (vocabulary 2) vocabulary gives the same publication answer as the code before the branch for every page.

## Re-verification — 2026-11-25 (roster, stamps, second pass)

Re-verified at `37a08cf11` (`git diff 7da4c1798..37a08cf11` over the governed paths). `crates/vault/src/build/mod.rs` and `validate.rs`: as for ADR-2124; the `disjoint-with` consistency gate is untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `37a08cf11` (1,034 passed, 0 failed, 22 ignored).

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `src/actors/elevation_actor.rs` stores the published kind-31402's event id on the case row and takes its panel and request types from `nostr-bbs-core`; the Whelk gate wiring and probes are untouched. The decision holds; `cargo test --lib -- elevation` passes.

## Re-verification — 2026-12-20 (`6a498d9a7`)

`crates/vault/src/build/mod.rs` no longer writes `ns/v2.jsonld`, `context/v3.jsonld` or `ns/v3.jsonld` (ontomark is their single producer), and `golden_parity.rs`'s context test asserts that (`0db8c8d84`). The corpus parse, validation, certificate and graph outputs are unchanged; `cargo test -p vault` passes (golden parity 15/15). The governed actor changes are configuration and wiring only: the elevation and decision-elevation actors pass the enrichment store to the decision subscription as its cursor (`9261a2fad`); `agent_monitor_actor.rs` and `task_orchestrator_actor.rs` handle an unconfigured Management API or MCP host (`6a498d9a7`). No crate boundary moves. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): the elevation actors' `CaseDecision` record carries the responder's roster label, a no-human-signer mark and the request signer into the stored row (`decision_record`); the relay intake labels the responder from the roster and refuses a custodial key answering this service's own request unless agent-only sign-off is allowed. Gate, PR and status logic are untouched. The consistency gate and its synthetic `system:whelk-gate` reject are unchanged. The decision holds.

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `src/actors/elevation_actor.rs` (`dfc130782`): after the gate passes, a refused decision record now stops the pull request; the gate itself and its fail-closed behaviour are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`2d60c56ee`)

Governed change in `628fd90ac..2d60c56ee` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs` (`75ff68f60`): the gate's rejection is recorded through `gate_reject_record` (same fields: `system:whelk-gate`, unattributed), and an approval that passes the gate now claims the case before the pull request; the gate itself and its fail-closed behaviour are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`54c63b4d7`)

Governed change in `7a5624582..54c63b4d7` (branch `fix/golden-thread-2026-12-20`, one state machine for an elevation case after an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs`: the gate now runs after the application is claimed (`approved` → `applying`) and before the pull request; a blocked approval records the gate's refusal (`system:whelk-gate`, unattributed, moving nothing) and the case becomes `failed` with `WHELK_INCONSISTENT`'s reason. `run_consistency_gate`, its fail-closed behaviour with no base, and the probe tests are unchanged and pass.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`7f7a147de`)

Governed change in `723b5d747..7f7a147de` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs` (`e673cf23c`, `b7b9efd49`): after the consistency gate passes, the actor asks the store once more that the approval is still in force before requesting the pull request, which is now on a branch of its own. The gate still runs on every claim, before any pull request, and still fails closed; a drive now waits for boot reconciliation.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`1c2640eda`)

Governed change in `ed5a5dcea..1c2640eda` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date):

- `src/actors/elevation_actor.rs` (`d3c1d94e5`, `1c2640eda`): the cycle now expires stale pending cases and re-checks unconfirmed requests before it proposes. The drive (and the cycle) wait for a boot reconciliation that succeeded. The consistency gate is not touched: it still runs on every claim, before any pull request, and still fails closed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`937e89d51`)

Governed change in `1c2640eda..937e89d51` to `src/actors/elevation_actor.rs` (branch `fix/golden-thread-2026-12-20`, an independent review; ADR-2233 note of the same date): the open-case budget, the unconfirmed-request bound and its receipt, and when the decision subscription starts. `run_consistency_gate`, the `WHELK_INCONSISTENT` blocker and the probes are untouched. The decision holds.

## Re-verification — 2026-12-21 (`3fd54f7dd`)

Governed change in `937e89d51..3fd54f7dd` to `src/actors/elevation_actor.rs` (an independent review; ADR-2233 note of the same date): boot ordering only (the gate opens after the catch-up of missed decisions). `run_consistency_gate`, the `WHELK_INCONSISTENT` blocker and the probes are untouched. The decision holds.

## Re-verification — 2026-12-21 (`9c55d0fc4`)

Governed change in `3fd54f7dd..9c55d0fc4` to `src/actors/elevation_actor.rs` (an independent review; ADR-2233 note of the same date): the forum confirmation runs after the gate, immediately before the pull request; boot ordering and the merge poll change. `run_consistency_gate`, the `WHELK_INCONSISTENT` blocker and the probes are untouched. The decision holds.

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `crates/vault-core/src/lib.rs` declares two new modules; `src/actors/elevation_actor.rs` changes the drive's forum gate, an API-only note and the merge poll's in-flight flag (independent review). The consistency gate still runs before every pull request (`run_consistency_gate`, unchanged) and fails closed. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-21 (`90bac7b14`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`9d077bfd0` … `90bac7b14`; an independent review's conditions): `crates/vault/src/propose.rs` adds the base page's digest to a single-page proposal after the gate has run; the Whelk consistency gate and its blockers are unchanged and still refuse a proposal before it is posted. **The decision holds.** Checked by reading the diff; `cargo test --no-fail-fast -p vault-core -p vault -p visionclaw-domain` (1092 passed, 0 failed) and `cargo test -p vault --features apply` (all passed) at `90bac7b14`, and the library tests (2174 passed; the 35 failures are the GPU modules', the same set by name as at `23a0e07b2`).

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `6cca64519` and `1b98e6c6b` change test vocabularies from version 1 to 3, the argument to the publication rules, the source of the review counts and the vocabulary 2 branches of `validate.rs`. The consistency gate is untouched; `probe_consistency` passes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `crates/vault-core/src/lib.rs` declares the module `header_edit`; `crates/vault/src/propose.rs` diffs the page's own bytes and adds the blocker `HEADER_NOT_EDITABLE`. The consistency gate and its blockers are unchanged and still refuse a proposal before it is posted. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `a12e720ee..94ec690d8`:

- `crates/vault-core/src/lib.rs`: one new module, `header_edit`.
- `crates/vault/src/propose.rs`: a proposal is diffed against the page's own bytes, and one that `vault apply` could not write exactly is blocked before anyone signs it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `crates/vault/src/propose.rs` adds one blocker (`EDITED_AFTER_REVIEW`) before the gates. The consistency gate and its probes are untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `crates/vault/src/propose.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`bf02b0977`)

`src/actors/elevation_actor.rs`: a transcript now names its speaker, a spoken reply goes to that user only, and speech may neither open nor rank a case (`src/services/voice_authority.rs`). `run_consistency_gate` is unchanged. The decision holds.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `crates/vault/src/build/mod.rs`: comments only.
- `crates/vault/src/propose.rs`: formatting only; comments only.
- `src/actors/elevation_actor.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it; comments, and example names in one test, only; formatting only; comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-25 (`4aa169008`, Every kind of page reads its domain by one rule)

Class pages read the older key source-domain too. A domain is a plain name; anything else counts as not written.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 10 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

10 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- No hosted check runs the test that proves the gate of the elevation path. (VC-CHECKS-PROMISED-NOT-RUN)
- A proposal that touches an already unsatisfiable class is logged, not blocked. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- 1a. disjoint-with is registered in ontology/vocabulary.yaml as a provisional key by a signed Schema change

**Holds**

- 1b. It is emitted as owl:disjointWith (`crates/vault/src/build/turtle.rs:396-424`)
- 1c. vault::whelk extracts it into DisjointClasses (`crates/vault/src/whelk.rs:276-280`)
- 1d. Members must share a direct parent; domain roots and categories are refused by vault validate with DISJOINT_NOT_SIBLINGS (`crates/vault-core/src/consistency.rs`, `crates/vault/src/validate.rs:488`)
- 1e. The elevation actor applies the same rule (`src/actors/elevation_actor.rs:934`)
- 2. The elevation gate reports WHELK_INCONSISTENT with the unsatisfiable class, matching vault propose (`elevation_actor.rs:1050`, `crates/vault/src/propose.rs:145-147`)
- 3a. A probe through vault propose on built output must yield WHELK_INCONSISTENT (`crates/vault/tests/probe_consistency.rs`)
- 3b. A probe through the elevation actor's run_consistency_gate (`elevation_actor.rs:3199`)
- 3d. Probes live in test fixtures, never in knowledge/ (`probe_consistency.rs`, `elevation_actor.rs:3160`)
- 4. vault build fails if any class is unsatisfiable and names root causes (`crates/vault/src/build/mod.rs:361-368`, `whelk.rs:711-726`)
- Consequence: no_domain_disjointness_is_emitted replaced by a test that domain roots never receive owl:disjointWith (`crates/vault/src/build/turtle.rs:1530`)

Change of 2026-12-26 (`b4ebfd738`): the credential loop of `validate.rs` now asks the page for its credentials, header included. 1d, the refusal of members without a shared parent, is the clause that rests on this file, and its lines did not change.

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

`crates/vault/src/propose.rs` gained blockers for a diff that touches a review and a report on a whole page; the consistency gate, its code `WHELK_INCONSISTENT` and its order are the same. The probe test names two new options and is otherwise unchanged, and passes. The clauses hold.

## The fifth read, 2026-12-26 at `38d8389ec`

`crates/vault/src/propose.rs`: only the listing of the lines nobody signed moved to `vault-core`. The consistency gate, its code `WHELK_INCONSISTENT` and what it blocks on (clauses 2, 3 and 5) are untouched. The clauses hold.

## Elevations declare a risk tier, 2026-12-26 at `163c0f5f8`

`elevation_actor.rs` changed in one field of the request and of the case row (`risk_tier`, ADR-2110). Nothing this record decides rests on it. The clauses hold.

## Who is answerable for a draft, 2026-12-26 at `f14d41e59`

`elevation_actor.rs`: a drafted page names the server's key and the program apart. The draft still goes through `run_consistency_gate` with the same axioms, and the probe is unchanged (clauses 3 and 5). The clauses hold.

## One poll, and two points of the vault review, 2026-12-26 at `3014b05ef`

`elevation_actor.rs` lost its copy of the pull-request poll. The consistency gate and its probe are untouched. The clauses hold.

## Re-verified 2026-12-25 (`103423c7e`, the sight of the elevation actor)

The consistency gate itself did not change. A draft that not everybody may see fails before it reaches the gate.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

The gate runs on the page that goes out, also where its references were brought up to date; it still fails closed.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`659a2720a`, an elevation applies exactly what was signed)

The gate runs at the same place and on the text that was signed. It still blocks, and a blocked case still fails with its reason.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/actors/elevation_actor.rs`: applying a case moved into a method, and `run_consistency_gate` is still called on the signed draft before the pull request, with a block ending the case as failed (line 1998). A case whose text not everybody may see now ends or waits before it reaches the gate. The gate, its codes, the sibling rule and its probes did not change. The two differences recorded on 2026-12-26 stand. The other clauses hold.

## Re-verified, 2026-12-26 at `bfd5442ba`

`elevation_actor.rs` changes the reason stored for a request that is not sent again, and no longer logs the reasoning of a decision. The consistency gate and its probes did not change. The gate's own warning gives the number of classes that were already unsatisfiable, not their names; what it refuses did not change.

**Not checked clause by clause.** Checked by reading the diff against the decision.
