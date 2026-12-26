---
id: ADR-2124
title: visionGraph admits a curated set of EL defined classes, and the corpus reasoner saturates restrictions whenever one is emitted
date: 2026-10-05
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: e3a1adb8e9fd9c8b81956021bd4c25b97a4480ac
verified_paths: [crates/vault-core/src/definition.rs, crates/vault-core/src/lib.rs, crates/vault-core/src/vocabulary.rs, crates/vault/src/whelk.rs, crates/vault/src/build/turtle.rs, crates/vault/src/build/mod.rs, crates/vault/src/validate.rs, crates/vault/src/model.rs, crates/vault/src/projection.rs, crates/vault/tests/defined_classes.rs]
owner: jjohare
review_trigger: the first `defines-as` key accepted into ontology/vocabulary.yaml; a corpus build whose wall time with Restrictions::Relevant exceeds the CI budget; any proposal to emit a non-EL class expression
repo: visionclaw
domain: VAULT-corpus-format
---

# ADR-2124 — visionGraph admits curated EL defined classes; restrictions are saturated whenever one is emitted

## Context

Every visionGraph class is *primitive*: the emitter writes only `C ⊑ ∃R.D` in the superclass position and never `owl:equivalentClass` (`crates/vault/src/whelk.rs:75-82`). In EL++ such an axiom adds a named subsumption only when a defined class mentions `∃R.D`, so Whelk can only return the transitive closure of the authored hierarchy plus cycle-equivalences (9,575 inferred subsumptions at the 5,215-class measurement where both modes finished, `whelk.rs:66-71`). The reasoner cannot classify a class *into* anything, because nothing is defined by sufficient conditions (PRD-029 §1). The speed-up that rests on this, `reason()` hard-wiring `Restrictions::Skip` (`whelk.rs:184-186`), is guarded only by a synthetic fixture (`restrictions_change_no_named_subsumption`, `whelk.rs:387-441`), not by any check on the real emitted graph.

## Decision

1. **A defined class is authorable.** The vocabulary gains one provisional key (working name `defines-as`) whose value is an EL class expression over existing slugs and `emitted: true` properties: a conjunction of named classes and `∃property.Class` terms, nothing else. The emitter writes it as `owl:equivalentClass`. Adding the key is a signed Schema change (Invariant 6).
2. **EL only.** `only`, cardinality, `hasValue` over individuals, negation, disjunction, inverse and nominals are refused by `vault validate` with a named rule (`NON_EL_DEFINITION`). Closed-world requirements belong to ADR-2126, not here.
3. **Curated, not general.** A defined class is admitted only where an auto-classification is wanted and the definition has a named owner; the expectation is tens, not thousands.
4. **The skip is decided by the graph, not by a constant — and is never all-or-nothing.** Full `Restrictions::Include` does not finish on the 9,135-class corpus (`whelk.rs:66-71`), so it is not an option. `reason()` gains a third mode, `Relevant`: it keeps exactly those `C ⊑ ∃R.D` axioms whose property `R` is a sub- or super-property of a property mentioned in some defined class (the only existentials that can feed a definition's left-hand side in EL++), and drops the rest. `Skip` remains correct, and is used, when the graph carries no definition. The build logs the mode and the count of restrictions kept.
5. **Inferred memberships stay derived.** A new subsumption entailed by a definition lands in `ontology-inferred.ttl` and the `inferred` edge projection (Invariant 8), never back in a page.

## Consequences

- Whelk starts producing classifications nobody wrote — the capability the "Whelk-reasoned" label currently implies but does not deliver.
- A wrong definition silently re-parents classes. Definitions therefore need the ADR-2125 probe discipline and a reviewed diff of the inferred closure per change.
- `Relevant` saturation costs build time in proportion to how many restrictions share a property with a definition; the trigger above re-opens this if it breaks the CI budget. A definition over a high-fan-out property such as `relatedTo` is the expensive case and should be refused at review.
- `restrictions_change_no_named_subsumption` keeps its meaning only for graphs without definitions. A second test must show `Relevant` and `Include` yield the same closure on a fixture with definitions, and that `Skip` loses an entailment there.

## Verification

Not implemented. Evidence of the current state at `c4570c081`: `whelk.rs:75-82` (emitter contract), `whelk.rs:184-186` (unconditional `Skip`), `whelk.rs:387-441` (fixture-only guard). Implementation is complete when a corpus fixture with one `defines-as` page yields a named subsumption absent from the asserted graph, and the same fixture fails if `reason()` is forced to `Skip`.

### Implementation (2026-10-05, PRD-029 mesh)

**Frontmatter shape.** `defines-as` is a YAML list read as a conjunction. Each item is a named class `"[[Slug]]"` or a one-entry map `relation-key: "[[Slug]]"`, read as `∃relation.Slug`. A lone `"[[Slug]]"` scalar is a one-item list.

```yaml
defines-as:
  - "[[Robot]]"
  - has-part: "[[Gripper]]"
```

This gives `GrippingRobot ≡ Robot ⊓ ∃hasPart.Gripper`. The emitter writes `owl:equivalentClass` to an `owl:Class` blank node carrying an `owl:intersectionOf` RDF list. A lone conjunct is written directly, because OWL 2 needs two or more operands for an intersection. The parser is `vault_core::definition::parse`. An existential's relation must satisfy `Vocabulary::existential_property`: it is declared, `emitted: true`, and maps to an object property, not to anything in the `owl:`, `rdf:`, `rdfs:` or `skos:` namespaces. A definition is all or nothing. If one term names an undeclared class or uses an unusable relation, the emitter drops the whole definition, and `projection` withholds a definition that names a private page. Dropping only that term would weaken the definition and classify too much.

**`NON_EL_DEFINITION`** (`vault validate`, Error) refuses each of the following on the declaring page:
- `only`, `all`, `min`, `max`, `exactly`, `cardinality`, `value`/`has-value`, `not`, `or`/`union-of`, `one-of`, `inverse` and `self` keys, named as "outside OWL 2 EL";
- prose or disjunction inside a string;
- an empty list;
- a list or a nested map as a filler;
- a map with more than one entry;
- a relation that is unemitted, logical (`is-a`, `disjoint-with`, `defines-as`) or undeclared;
- a target that is not a class page;
- a definition on an individual.

**Reasoner.** `whelk::extract` reads each `owl:equivalentClass` back into `EquivalentClasses(C, ObjectIntersectionOf(...))`. `Restrictions::Relevant` keeps a `C ⊑ ∃R.D` only when R is reachable from a property some definition mentions, following `rdfs:subPropertyOf` up or down (reflexively). `reason()` picks `Relevant` when any definition exists and `Skip` otherwise. `vault build` logs `whelk restrictions mode <mode> (<kept> kept, <skipped> skipped, <n> defined class(es))`, and the build `Report` (`--stats`) carries `reasoner_mode`, `restrictions_kept` and `defined_classes`.

**Tests (written first, shown red, then green).** All commands ran with `CARGO_TARGET_DIR=/home/devuser/workspace/.cargo-target-prd029`.

- **Red:** `cargo test -p vault --lib` gave 323 passed, 9 failed: the 5 new whelk tests, 2 turtle emission tests and 2 validate tests. `cargo test -p vault --test defined_classes` gave 3 passed, 1 failed (`one_defines_as_page_yields_a_named_subsumption_absent_from_the_asserted_graph`). `cargo test -p vault-core --lib` gave 108 passed, 6 failed. The build-report test did not compile (`no field reasoner_mode`).
- **Green:**
  - `cargo test -p vault`: lib 335 (318 baseline + 17 new), bin 8, build_cli 1, create_cli 2, defined_classes 4, el_profile 2, golden_parity 15, probe_consistency 2, propose_cli 1, publish_gate 6, whelk_scaling 1 (4 ignored), doctests 7. 0 failed.
  - `cargo test -p vault-core`: lib 114, real_vocabulary 6, doctests 24. 0 failed.
  - `whelk::tests::restrictions_change_no_named_subsumption` still passes.
  - `cargo clippy -p vault -p vault-core --all-targets` and `RUSTDOCFLAGS='-D warnings' cargo doc -p vault -p vault-core --no-deps` are clean, and `rustfmt --check` is clean.
- **Key tests:**
  - `crates/vault/tests/defined_classes.rs`: one `defines-as` page yields `Arm ⊑ GrippingRobot` in the inferred closure and not in the asserted graph, and the same fixture forced to `Skip` loses it.
  - `whelk::tests::relevant_and_include_give_the_same_closure_and_skip_loses_the_entailment`.
  - `whelk::tests::a_graph_without_definitions_still_uses_skip`.
  - `build::tests::a_defined_class_is_classified_into_by_the_build`: a real `vault build` writes the membership into `ontology-inferred.ttl` only.

**Real corpus.** The release `vault` was run on visionGraph. The working tree had `defines-as` registered and no page using it.
- `validate` exited 0: 9380 pages, 0 errors.
- `build` exited 0 with mode `skip`: 22,078 restrictions skipped, `reasoner::assert` 281 ms, 28,126 artefacts. Output is unchanged because there are no definitions.

**Relevant measured on a scratch copy.** Each run added one temporary page, `Scratch Actuated Robot`, to a copy of the corpus outside `visionGraph/knowledge`. The copy was deleted afterwards.

| Definition | Kept | `reasoner::assert` | Whole build | Result |
|---|---|---|---|---|
| None (baseline, `skip`) | 0 | 277 ms | 12.1 s | — |
| `Robot ⊓ ∃standardizedBy.ISO-8373` | 0 | 286 ms | 12.4 s | 0 memberships |
| `Robot ⊓ ∃hasPart.Actuator` | 9,563 | 1.16 s | 15.0 s | 35 classes classified under the definition, 42 new inferred pairs |
| `Robot ⊓ ∃requires.SensorFusion` | 12,515 | did not finish in 600 s | killed | **transitive `requires`** |

A definition over `requires` or `dependsOn` (which are transitive and share a hierarchy) is the expensive case named in Consequences, and it is worse than "expensive": the build does not finish. Until the reasoner or the rule changes, review must refuse one.

- Defect fix 1(a), `DEFINITION_OVER_TRANSITIVE` (2026-10-05): `vault_core::definition::parse` now refuses an existential whose property is transitive or has a transitive property in its sub/super-property closure. `Vocabulary::transitive_in_closure` now returns the sorted set of transitive IRIs in that closure; it previously returned the first one, so a test expecting `requires` got `dependsOn`. `Vocabulary::transitive_refusal` names the whole set, and `vault validate` reports it under its own code. The definition tests were red first (2 failed), then green. On a /dev/shm copy of the real corpus with one `Robot ⊓ ∃requires.SensorFusion` page, `vault validate` exited 1 with `DEFINITION_OVER_TRANSITIVE … transitive properties …#dependsOn, …#requires`, and `vault build` refused at validation in 4.2 s, where it had previously hung for more than 600 s. The copy was deleted.
- Defect fix 1(b), the `Relevant` cap (2026-10-05): `whelk::reason` now returns `Result<Reasoning, ReasoningError>`. It refuses with `WHELK_RELEVANT_CAP` before saturating when `Relevant` would keep more than `RELEVANT_TRANSITIVE_CAP` (2,000) existentials over a transitive property. `vault.toml` has no reasoner section, so the cap is the constant, and `reason_capped` takes another value. The call sites changed as follows. `vault build` fails with the named error and exits 2. `vault propose` reports a `WHELK_RELEVANT_CAP` blocker, which is never postable. The gate's `whelk` check fails with that blocker's text. The scaling tests `.expect` the result. The cap counts only existentials over transitive properties, which deliberately departs from the task's literal "kept existentials". The legitimate `hasPart` definition keeps 9,563 and reasons in 1.2 s, and a re-run on the corpus copy confirmed that: mode `relevant`, 9,563 kept, `reasoner::assert` 1.23 s, build 12.4 s, 36 inferred lines naming the defined class. A total-kept cap of 2,000 would have refused it. The synthetic over-cap fixtures (cap 3) are in `whelk::tests` and `propose::tests`. On the real corpus with validation bypassed (a `requires` definition injected into the graph, `whelk_scaling::real_repo_definition_over_requires_fails_fast`), the reasoner refused in 102 ms: `WHELK_RELEVANT_CAP: … keep 12515 existential(s) over the transitive property …#requires`.
- Defect fix 2, `DEFINITION_NOT_EXISTENTIAL` wired (2026-10-05): a `defines-as` over an emitted object property without `restriction: true` was reported as "not an object property". It now gets `Vocabulary::existential_refusal`, under code `DEFINITION_NOT_EXISTENTIAL`. The test was red first. On the real corpus copy, `enables` gave `[error] DEFINITION_NOT_EXISTENTIAL … relation enables is emitted as a plain property assertion …`.
- Defect fix 3 (2026-10-05): the two red `vault-core` tests are fixed in the fixture and the contract, not by weakening an assertion. The `requires` fixture in `names_and_existentials_parse_in_author_order` gained `restriction: true`. `a_transitive_property_in_the_closure_is_found` now asserts the whole sorted set. The module doctest's `has-part` also gained `restriction: true`. Results: `cargo test -p vault-core` lib 123, real_vocabulary 6, doctests 26, 0 failed. `cargo test -p vault --all-targets`: lib 341, bin 8, build_cli 1, create_cli 2, defined_classes 4, el_profile 2, golden_parity 15, probe_consistency 2, propose_cli 1, publish_gate 6, whelk_scaling 1 (5 ignored), 0 failed. Clippy (`-D warnings`), `cargo doc -D warnings` and `cargo fmt --check` are clean.

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `crates/vault-core/src/vocabulary.rs`: two test asserts become `assert_eq!(.., [])`; `crates/vault/src/build/mod.rs`: two test asserts become `assert_eq!(.., [])`; `crates/vault/src/build/turtle.rs`: two test asserts become `assert_eq!(.., [])`; `crates/vault/src/projection.rs`: one test assert becomes `assert_eq!(.., [])`; `crates/vault/src/whelk.rs`: two test asserts become `assert_eq!(.., [])`. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-checked at b4a175412 (2026-10-19)

**Holds.** The governed vault changes since f6a502e47 are the corpus-layout move (pages sit at the vault root, no `pages/` level; ADR-2112), the supply-chains domain slugs, and the `prov:wasAttributedTo` attribution roster (`build_graph_attributed`, `turtle.rs:204`). None touches definitions. The "evidence of the current state at `c4570c081`" line numbers in Context and Verification (`whelk.rs:66-82`, `:184-186`, `:387-441`) describe the pre-implementation code and are history. Fresh anchors at HEAD:
- **D1-D2:** the key is registered in the corpus's own `ontology/vocabulary.yaml` (outside this repository; the emitter's fixture is `turtle.rs:1366`), and the emitter writes an `owl:equivalentClass` to an `owl:intersectionOf` list (`turtle.rs:428-446`, `definition_members` `:534`); `NON_EL_DEFINITION` is `vault-core/src/definition.rs:74`.
- **D4:** `enum Restrictions { Skip, Relevant, Include }` (`whelk.rs:139`); `reason()` picks `Relevant` when a definition exists and `Skip` otherwise, never `Include` (`:494-533`); `RELEVANT_TRANSITIVE_CAP` 2,000 and `WHELK_RELEVANT_CAP` (`:432`, `:436`); `DEFINITION_OVER_TRANSITIVE` in `whelk.rs:478` and `vault-core`; the build logs the mode and counts (`build/mod.rs:345-349`) and the report carries `reasoner_mode`, `restrictions_kept`, `defined_classes` (`:559-561`).
- **D5:** inferred memberships are build output only.
- **Tests present:** `restrictions_change_no_named_subsumption` (`whelk.rs:796`), `relevant_and_include_give_the_same_closure_and_skip_loses_the_entailment` (`:1046`), `crates/vault/tests/defined_classes.rs:109`, `:142`. Not re-run: no build was permitted.

Governing document `docs/VAULT-corpus-format.md` still listed this ADR as **PROPOSED, not ratified**; it is brought in line in the same change (see its Reasoning and integrity section, version 2.3.0).

Re-verified 2026-10-30 at c75004696: `crates/vault/src/model.rs` changes one rustdoc link (`[`Actor`](vault_core::okf::Actor)`, the ADR-2147 rustdoc fix). No admission code changed. The decision holds.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `crates/vault-core/src/vocabulary.rs` reads `validation.blockers` through `canonical_blocker_code` (the `RESOURCE_MUTATED` alias). Definitions and their checks are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-15

Class records carry explicit attestations through the existing redactor; definition projection and EL reasoning are unchanged. Defined-class, golden and corpus build integration controls pass.

Evidence: `cargo test -p vault-core -p vault --tests` against published
ontomark-parse 0.1.4: 520 passed, 5 existing diagnostics ignored. The source
review contract is recorded in VisionFlow ADR-2024 and Ontomark ADR-OM-013.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff 91fac7731..7da4c1798` over the governed paths). `lib.rs`, `vocabulary.rs`, `build/mod.rs`, `model.rs`, `projection.rs`, `validate.rs`: The changes are additive: the vocabulary 3 `working_types` map form and per-type rules in `vocabulary.rs`, the roster-aware `validate_with` (with `validate` kept) and the `INVALID_*` checks in `validate.rs`, the `Rules` argument threaded into `model.rs`, `projection.rs` (the census) and `build/mod.rs`, and the new `vault-core` modules exported from `lib.rs`. Under vocabulary 2 nothing new is an error; one thing is new as a warning: an unreadable `generated`, `verified` or `sources` value, which the old reader discarded without a word, is now reported (`INVALID_STAMP`, `INVALID_SOURCE`; 0 such values in the real corpus, measured read-only). The curated EL defined-class admission and the saturation rule are untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `bb686f270` (1,027 passed, 0 failed, 22 ignored; every `vault` test target, including `golden_parity`, `el_profile`, `defined_classes`, `probe_consistency`, `propose_cli`, `certificate_oo_cert` and `publish_gate`), and a read-only run over the 11,649 real pages with the real (vocabulary 2) vocabulary gives the same publication answer as the code before the branch for every page.

## Re-verification — 2026-11-25 (roster, stamps, second pass)

Re-verified at `37a08cf11` (`git diff 7da4c1798..37a08cf11` over the governed paths). `crates/vault/src/build/mod.rs` and `validate.rs`: the build stops on a roster file that exists and will not parse (an absent roster is empty, as before), and under vocabulary 3 a `human:` stamp is an error. The defined-class admission is untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `37a08cf11` (1,034 passed, 0 failed, 22 ignored).

## Re-verification — 2026-12-20 (`6a498d9a7`)

`crates/vault/src/build/mod.rs` no longer writes `ns/v2.jsonld`, `context/v3.jsonld` or `ns/v3.jsonld` (ontomark is their single producer), and `golden_parity.rs`'s context test asserts that (`0db8c8d84`). The corpus parse, validation, certificate and graph outputs are unchanged; `cargo test -p vault` passes (golden parity 15/15). **Decision unaffected.**

## Re-verification — 2026-12-20 (`940397126`)

Governed change in `6a498d9a7..940397126` (branch `fix/golden-thread-2026-12-20`, ADR-2221 amendment of 2026-12-20): `crates/vault/src/projection.rs`'s input census counts a page in a `misc`/`_misc` folder at any depth as an excluded directory (it counted only a top-level `_misc`), and a `public`/`visibility` conflict now refuses the build under vocabulary 2 and on knowledge pages as well. Definitions, the EL profile and the reasoner are untouched; `cargo test -p vault` passes (golden parity 15/15, defined classes 4/4). **Decision unaffected.**

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `crates/vault-core/src/lib.rs` declares two new modules (`apply`, `patch`) for the governed `vault apply` (ADR-2234). The EL defined-class admission and the reasoner's saturation are untouched. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `crates/vault/src/projection.rs`: the count of public pages uses the same two-reading rule as the build. Defined classes are untouched. **The decision holds.**

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `6cca64519` changes test vocabularies from version 1 to 3 in the governed files, passes the vocabulary to the publication rules, and removes the vocabulary 2 branches of `vocabulary.rs` and `validate.rs`. Admission of defined classes and the saturation rule are untouched; `defined_classes` passes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `9f92ab6b5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/vault-core/src/definition.rs`: fixtures declare vocabulary 3.
- `crates/vault-core/src/vocabulary.rs`: a vocabulary older than 3 is refused, and `working_types` is read as a map only. Relations, domains, ranges and characteristics are read as before.
- `crates/vault/src/build/mod.rs`: published review counts follow the roster; fixtures declare vocabulary 3.
- `crates/vault/src/build/turtle.rs`: fixtures declare vocabulary 3; the emitter is unchanged.
- `crates/vault/src/model.rs`: the vocabulary itself is passed to the visibility rules.
- `crates/vault/src/projection.rs`: the census counts a page as public only when both readings do, as the build does.
- `crates/vault/src/validate.rs`: the retired `human:` spelling is an `INVALID_STAMP` error; the class checks are unchanged.
- `crates/vault/tests/defined_classes.rs`: fixtures declare vocabulary 3.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `crates/vault-core/src/lib.rs` declares the module `header_edit`. Defined classes and the reasoner are untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `crates/vault-core/src/lib.rs`: one new module, `header_edit`.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `94ec690d8..fc5075037`:

- `crates/vault/src/build/mod.rs`: comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 9 clauses hold, 1 differ, 2 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

4 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- What follows from a definition does not reach the inferred links: the build uses a plain walk over the subclass links, and the server does not read `defines-as`. (VC-DEFINED-CLASSES-NOT-INFERRED)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- D1: adding the defines-as key to the corpus vocabulary is a signed Schema change
- D3: a defined class is admitted only with a named owner and a wanted classification; tens, not thousands

**Holds**

- D1: defines-as takes a conjunction of named classes and existentials, emitted as owl:equivalentClass if the vocabulary has the key (`crates/vault-core/src/definition.rs:66`, `crates/vault/src/build/turtle.rs:427-450`)
- Amended: an existential needs restriction: true and no transitive property in its sub/super-property closure (`crates/vault-core/src/vocabulary.rs:836-869`)
- D2: vault validate refuses non-EL constructs with NON_EL_DEFINITION (`crates/vault-core/src/definition.rs:78`, `crates/vault/src/validate.rs:637-690`)
- D4: Relevant mode if the graph has a definition, else Skip; the production path never uses Include, only tests do (`crates/vault/src/whelk.rs:506-533`)
- D4: Relevant keeps only existentials whose property is a sub- or super-property of one used in a definition (`crates/vault/src/whelk.rs:231`)
- D4: the build logs the restrictions mode and the number kept (`crates/vault/src/build/mod.rs:354-360`)
- Amended: over 2,000 kept transitive existentials, reasoning is refused (WHELK_RELEVANT_CAP) and vault build exits 2 (`crates/vault/src/whelk.rs:432`, `crates/vault/src/main.rs:1244-1246`)
- Amended: one bad term drops the whole definition, and a definition naming a private page is withheld whole (`crates/vault/src/build/turtle.rs`, `crates/vault/src/projection.rs:360-363`)
- D5: a subsumption entailed by a definition lands in ontology-inferred.ttl and is not written back into a page (`crates/vault/src/build/mod.rs:383-386`, `build/mod.rs:1150-1212`)

Change of 2026-12-26 (`b4ebfd738`): the credential loop of `validate.rs` now asks the page for its credentials, header included. D2, the refusal of constructs outside EL, is the clause that rests on this file, and its lines did not change.

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

`crates/vault-core/src/lib.rs` declares two modules, `history` and `verify`. Defined classes, the vocabulary and the reasoner are untouched. The clauses hold.
