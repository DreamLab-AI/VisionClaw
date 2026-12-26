---
id: ADR-2147
title: Inferences carry a re-checkable derivation certificate and proposals carry a consequence delta — Whelk stays the blocker
date: 2026-10-20
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: a9a594029de16100a30715665d80e65424d6f34d
verified_paths: [crates/vault/Cargo.toml, crates/vault-core/Cargo.toml, crates/vault/src/certificate.rs, crates/vault/src/propose.rs, crates/vault/src/main.rs, crates/vault-core/src/proposal.rs, crates/vault/tests/certificate_oo_cert.rs, crates/visionclaw-ontology/shapes/ontology-class.shacl.ttl, crates/visionclaw-ontology/src/services/jsonld_validator/shacl.rs]
owner: jjohare
review_trigger: "Activation (staged → live): the `vault certify` step of ontology-publish.yml exiting 0 on a published generation. Review: the emitter putting a restriction or an equivalence on the subclass side of rdfs:subClassOf (Whelk parity would no longer be structural), a new release of the oo-cert checker changing the oo-cert/1 grammar, or `vault certify` exiting 1 on a published generation"
repo: visionclaw
---

# ADR-2147 — Inferences carry a re-checkable derivation certificate and proposals carry a consequence delta

## Context
The corpus's inferred closure (`ontology-inferred.ttl`, 81,396 subsumptions on generation `1ec5774ad`) and the `WHELK_INCONSISTENT` blocker (ADR-2125) both rest on one reasoner's word. ADR-2128 §3 asks the build to report the classes a new `rdfs:domain` newly entails before the change is accepted; nothing computes that. `PatchProposal` carries a text diff; one `rdfs:domain` line is one line of diff. Open Ontologies (fabio-rovai/open-ontologies v2.0.1, MIT) writes derivation certificates that a Lean 4 checker with a soundness theorem re-verifies, and ships a conservativity plan. Spike on the published corpus (2026-10-20, `scratchpad/SPIKE-open-ontologies-2026-10-20.md`): its RDFS certificate reproduces Whelk's named closure exactly (81,396 of 81,396); its checker accepts the 731k-line certificate in 9.5 s and refuses a forged line in 8.3 s; its `plan` conservativity ran over 16 min at 12.5 GB and its shape diff degrades to a full reload on our 23k restriction blank nodes. Its binary is glibc-linked and pulls axum, rmcp, arrow and oxigraph 0.5. The same spike showed `ontology-class.shacl.ttl` failing every class under a W3C evaluator: labels are `@en`, the shape said `xsd:string`, and the in-house evaluator hid it.

## Decision
1. **The engine side is internalised, the checker is not.** The engine is the `rdfs-certificate` crate (crates.io 0.1.0, MIT OR Apache-2.0, maintained in the ontomark workspace under ontomark ADR-OM-009 and consumed by both producers; amended 2026-10-20, it first landed as `crates/vault/src/certificate.rs` in this repository): an RDFS forward chainer over N-Triples-spelled terms that records every step (rdfs2, 3, 5, 7, 9, 11, premises in the checker's order) and writes the `oo-cert/1` directory: `asserted.tsv`, `derivations.tsv`, `asserted.sha256`, `scope.tsv`. `crates/vault/src/certificate.rs` is the adapter that spells the vault's `Graph` into it. The format and rule table are adapted from Open Ontologies under MIT with the notice kept verbatim inside the crate (`LICENSE-UPSTREAM.txt`; this repository's `NOTICE` points there). The Lean checker `oo-cert` is never vendored and never a build dependency: its independence from the engine is the warrant. CI and reviewers run it as a pinned release binary; `tests/certificate_oo_cert.rs` runs it when `OO_CERT_BIN` is set and says so when it is not. No sidecar service, no daemon, no MCP server.
2. **`vault certify --out <dir>`** certifies the graph `vault build` publishes and reports `whelk_parity`: the certificate's named `rdfs:subClassOf` closure must equal `whelk::reason(...).inferred`. The command exits 1 when it does not. Parity is structural today — the emitter puts restrictions only on the superclass side, so every named entailment is subsumption transitivity — and the review trigger names the change that would end it.
3. **`vault propose` carries `consequences`.** Both the base and the patched corpus are certified inside `Assessment::of`, and `PatchProposal.consequences` (`ConsequenceDelta`) records the verdict word (`conservative_under_rule_table` / `not_conservative_under_rule_table`), conclusions added and lost over the **closure** (asserted and derived; derived-only misreports a consequence that becomes asserted), counts by predicate, bounded examples, the number of blank-node-bearing triples not compared, and the proposed certificate's `asserted.sha256`. `--certificate-dir` writes `base/`, `proposed/` and `consequences.json` beside the proposal. The delta is shown to the signer and is never a blocker: Whelk inconsistency remains the only reasoning blocker (Invariant 9). The 31402 content is the proposal JSON, so the field reaches the forum; the certificate files do not (305 MB), the digest does.
4. **SHACL shape and evaluator are W3C-correct.** `ontology-class.shacl.ttl` says `sh:nodeKind sh:Literal` on `rdfs:label`; the in-house evaluator types a `@language` value as `rdf:langString` (not `xsd:string`) and enforces `sh:Literal` and `sh:BlankNode`.
5. **Not adopted:** Open Ontologies' `plan`/`apply`/`rollback` lifecycle, its store, its SHACL and tableaux engines, its MCP server. ADR-2116 stands: the only write path is `vault propose` into the forum.

## Consequences
- Every inferred subsumption the Loom serves can be re-derived by a party who trusts neither Whelk nor this crate, from two files and a pinned binary. An auditor's cost is ~9 s per generation.
- The signer of a 31403 sees the semantic size of a change. On the published corpus one `rdfs:domain` on `vc:requires` is 206,476 new consequences (5,036 classes retyped as instances of the DAO class and its ancestors); reparenting `technical-standard` is 1,356 named subsumptions over 237 classes; a leaf's new parent is a handful.
- `vault propose` costs two more fixpoints: ~1.2 s each on the full corpus, and ~300 MB per written certificate when `--certificate-dir` is given. Without the flag nothing is written.
- The rule table is RDFS, so the certificate warrants exactly the named closure Whelk computes here and not EL reasoning in general; `whelk_parity` is the check that this stays true, and `defines-as` definitions (ADR-2124) already classify through Whelk only.
- Blank-node-bearing consequences are counted, not compared, because labels are minted per build. A proposal that only changes a restriction's filler reads as conservative over the named closure; the count says how much was not compared.
- Enabled by: the `ontology-publish.yml` build job runs `vault certify` and re-checks the certificate with the pinned `oo-cert` v2.0.1 (by sha256) on every generation it builds, uploading the reports and the certificate as artefacts; the proposal list in the client (`OntologyProposalList.tsx`) renders the `consequences` block as a chip and a details panel beside the gate chips; the agentbox `vaultSrc` pin moves to the merge commit so the baked `vault` carries `certify` and the delta (agentbox ADR-2108 pin log). The publish pipeline of the corpus repository itself builds with the released `ontomark`, which owns build and gate; `propose` stays in `vault` (agentbox ADR-2136), so the delta needs no ontomark change.

## Verification
At `9717f9d071c811cbfc78228c05e6d225d5cfd7ff`, `CARGO_TARGET_DIR=/home/devuser/workspace/.cargo-target-prd029`:

- `cargo test -p vault -p vault-core` with `OO_CERT_BIN` set to the v2.0.1 `oo-cert` release binary (sha256 `68223b4db193783a52bd2810a66ce2ad3a3780f963a5ef84753564c051e3e532`, Lean toolchain 4.33.1): vault lib 348, bin 7, `certificate_oo_cert` 2 (genuine accepted, forged refused with `first_rejected: 0`), `golden_parity` 15, `probe_consistency` 2, `propose_cli` 1, `publish_gate` 6, `el_profile` 2, `defined_classes` 4, `build_cli` 1, `whelk_scaling` 1 (5 ignored), doctests 26 and 7; vault-core lib 124, `real_vocabulary` 6. 0 failed.
- `cargo test -p visionclaw-ontology --lib shacl`: 32 passed, including `ontology_class_language_tagged_label_conforms`, `ontology_class_label_that_is_a_node_reference_is_nodekind_violation`, `a_language_tagged_literal_is_not_an_xsd_string`.
- `cargo clippy -p vault -p vault-core --all-targets`: no warnings. `RUSTDOCFLAGS=-Dwarnings cargo doc -p vault -p vault-core --no-deps` passes, after the bare `[`Actor`]` link in `model.rs:156` (the field's type lives in `vault_core::okf`, which model.rs never imports) was qualified in the follow-up commit.
- Real corpus, `vault --repo ../visionGraph --json certify` at visionGraph `1ec5774ad+dirty`: 351,450 asserted, 731,144 derivations (rdfs11 688,010; rdfs7 43,134), `certify_ms: 1181`, `whelk_inferred: 81396`, `certified_named_subsumptions: 81396`, `whelk_parity: true`, exit 0; `oo-cert` on the directory: `{"ok":true,"asserted":351450,"derivations":731144,"theorem":"OOCert.certificate_sound"}` in 9.2 s.
- Real corpus, `vault propose "AI Operator" --diff <page with is-a Robotics> --dry-run --certificate-dir <dir>`: 11.8 s end to end, `blockers: []`, `consequences.new_consequences: 6` (the six ancestors of Robotics the class gains), `lost: 0`, `not_compared_blank_node_bearing: 607510`; `base/`, `proposed/`, `consequences.json` written.
- Spike measurements that the decision rests on (upstream engine on the same corpus, pre-implementation): RDFS certificate 16.5 s, 731,141 derivations; named closure 81,396 = Whelk's 81,396, zero either-only; `plan` with conservativity killed at 16 min / 12.5 GB; `shacl` with our shape 9,534 violations in 1.6 s; `defects` 0.
- Cross-vendor audit (Codex, gpt-6-astra, `urn:agentbox:activity:11ed6422…:sha256-12-4ec387f45562`): join completeness, ordering soundness, rule positions and step uniqueness — no defects; the delta's derived-only comparison — two defects, both fixed in this commit and pinned by `asserting_what_was_already_entailed_is_conservative_and_dropping_an_assertion_is_not`.

Re-verified 2026-10-30 at c75004696: the `rdfs-certificate` crate extraction (b7d2a23da) is already recorded in Decision 1's 2026-10-20 amendment and the code matches it: `crates/vault/src/certificate.rs` is the adapter over `rdfs_certificate` (`pub use rdfs_certificate::{consequence_delta, Certificate, ConsequenceDelta, ..}`), `crates/vault-core/src/proposal.rs` re-exports `ConsequenceDelta`, and `crates/vault/licenses/open-ontologies.MIT.txt` moved into the crate with `NOTICE` pointing there. `ontology-publish.yml` still runs `vault certify` and the pinned `oo-cert` v2.0.1 checker. `crates/vault` also gains the feature-gated, off-by-default `vault rank` subcommand (`jev` feature, `main.rs`, `jev_rank.rs`), advisory only with no write path. The decision holds.

## Scoped re-verification — 2026-11-01, ADR-2168

The vault manifest adds only the shared layout feature/dependency, and CLI edits affect discovery/refusal plus formatting of one certificate-building call. Certificate adapters, consequence delta, SHACL and proposal code are unchanged. The package suite passes; external Lean checking and real-corpus parity remain their dated receipts, not new evidence here.

All governed paths were byte-identical between the previous verification pin and
the pre-change baseline `5e1bd90a4`. The reviewed delta is the shared-layout change
through `974daf5d22d2d0ea709140777eae58d60ddb2c36`. Existing activation and acceptance limits
remain in force; this stamp does not repeat historical runtime measurements.

## Scoped patch re-verification — 2026-11-01

Only the Ontomark compiler minimum and registry lock move from 0.6.2 to 0.6.3
in this record's governed paths through `efbd7f6f080df06ecb580254bddabcee59d4fbf8`.
The manifest feature graph and consumer implementation are unchanged. Registry
vault/core tests, strict Clippy, the actual local-module tests and the server
library compile check pass; prior runtime and activation limits remain.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path change since the last stamp: `crates/vault/src/propose.rs` (`6b811f7a1`): a `RESOURCE_IMMUTABLE` blocker and a line wrap on the `consequence_delta` call. The certificate and consequence-delta construction is unchanged. **Decision unaffected.**

Re-run: `git diff efbd7f6f0..81e711267 -- crates/vault/Cargo.toml crates/vault-core/Cargo.toml crates/vault/src/certificate.rs crates/vault/src/propose.rs crates/vault/src/main.rs crates/vault-core/src/proposal.rs crates/vault/tests/certificate_oo_cert.rs crates/visionclaw-ontology/shapes/ontology-class.shacl.ttl crates/visionclaw-ontology/src/services/jsonld_validator/shacl.rs`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `crates/vault/src/propose.rs` names the `RESOURCE_IMMUTABLE` blocker through a constant; the emitted code is byte-identical. Certificate and consequence-delta construction are untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `b5200feb4`:
- `crates/vault/src/certificate.rs` (`bd170e81a`, `cargo fmt --all`): import order, and one expression in a test rewrapped. No logic change.
- `crates/vault/src/main.rs` (`a5a265dd4`): a grouped `vault propose --dry-run` emits the unsigned group with no key (`:520-533`). Certificates and `consequences` are still built (`propose::build_with_certificates`, `:486`) before that early return. A grouped dry run therefore still carries its consequence delta and still writes `--certificate-dir`. The single-page dry-run example under Verification still needs `--secret` or `VAULT_NOSTR_SECRET` (`:535`).

**Decision and `complete`/`staged` status unaffected.** Re-run: `git diff b5200feb4..7bd25427e -- <verified_paths>`. Checked by reading that diff; the vault tests were not re-run for this stamp.

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The only governed delta is nostr-bbs-core beta.16 to beta.19 in the vault manifest. Certificate generation, consequence comparison, SHACL implementation and their tests are byte-identical to the previous stamp. The certificate and proposal decision is unchanged. This is source verification only; the independent checker, full corpus and published-generation activation receipt were not rerun.

## Re-verification — 2026-11-15

The new portable-parser dependency assesses review bindings. Derivation certificates and proposal consequence deltas are unchanged; the existing certificate tests pass.

Evidence: `cargo test -p vault-core -p vault --tests` against published
ontomark-parse 0.1.4: 520 passed, 5 existing diagnostics ignored. The source
review contract is recorded in VisionFlow ADR-2024 and Ontomark ADR-OM-013.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff 91fac7731..7da4c1798` over the governed paths). `vault/src/main.rs` (the roster argument to `validate`) and `vault-core/Cargo.toml` (`bech32`). The certificate module, `propose.rs` and the proposal delta are untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `bb686f270` (1,027 passed, 0 failed, 22 ignored; every `vault` test target, including `golden_parity`, `el_profile`, `defined_classes`, `probe_consistency`, `propose_cli`, `certificate_oo_cert` and `publish_gate`), and a read-only run over the 11,649 real pages with the real (vocabulary 2) vocabulary gives the same publication answer as the code before the branch for every page.

## Re-verification — 2026-11-25 (roster, stamps, second pass)

Re-verified at `37a08cf11` (`git diff 7da4c1798..37a08cf11` over the governed paths). `crates/vault/src/main.rs`: roster loading as for ADR-2116; the certificate and proposal delta are untouched. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `37a08cf11` (1,034 passed, 0 failed, 22 ignored).

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (2026-12-20): `crates/vault/Cargo.toml` bumps `nostr-bbs-core` to 1.0.0-beta.23. The certificate and consequence-delta code is untouched; `cargo test -p vault` passes. The decision holds.

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `crates/vault/Cargo.toml` gains an optional `apply` feature and dependency; `crates/vault/src/main.rs` gains the `apply` subcommand and prints the case id on `propose`. Certificates and the consequence delta a proposal carries are untouched; Whelk stays the blocker. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-21 (`90bac7b14`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`9d077bfd0` … `90bac7b14`; an independent review's conditions): `crates/vault-core/src/proposal.rs` adds the field `base` (the prior page's digest), which is inside the digest; the consequence delta stays outside it and informational, and `crates/vault/src/propose.rs` still attaches it. **The decision holds.** Checked by reading the diff; `cargo test --no-fail-fast -p vault-core -p vault -p visionclaw-domain` (1092 passed, 0 failed) and `cargo test -p vault --features apply` (all passed) at `90bac7b14`, and the library tests (2174 passed; the 35 failures are the GPU modules', the same set by name as at `23a0e07b2`).

## Note — 2026-12-21 (one fixture certified by both producers, in ontomark)

Ontomark commit "Certify one fixture with both producers, and run oo-cert in CI"
(20 December 2026, `4bc0f22`; branch `fix/estate-audit-2026-12-20`, not on its default
branch, and that branch's history has been rewritten once, so find it by subject if the id
does not resolve) records the certificate this repository's `vault` build (at `3105227a6`)
wrote for ontomark's fixture `conformance/fixtures/estate-small`. A test there builds the same
fixture with ontomark and fails if the two `derivations.tsv` files (276 lines) differ by a
byte, if the asserted graphs differ by anything but a recorded delta of 65 declarations
(the version IRI line is left out), or if `oo-cert` refuses either certificate. Ontomark's CI
now fetches `oo-cert` v2.0.1 by tag and digest and requires it, so those tests fail instead of
skipping when the checker is missing.

What it does not do: this repository's certificate is a recorded copy, so a later change to
`crates/vault` is not seen until it is recorded again. Nothing changes here: the publish
workflow already checks each generation with the same `oo-cert` release and digest
(`.github/workflows/ontology-publish.yml:192-207`), and `tests/certificate_oo_cert.rs` still
skips, saying so, without `OO_CERT_BIN`. Status and decision are unchanged. Checked by reading
the commit; ontomark's tests were not run here.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `90bac7b14..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/vault-core/Cargo.toml`: `ontomark-parse` 0.1.5; `bech32` dropped, since no reader converts an npub.
- `crates/vault/src/main.rs`: the read-only `vault gaps` command, and the visibility rules take the vocabulary itself. `certify`, `propose` and `apply` are unchanged.
- `crates/vault/src/propose.rs`: test fixtures declare vocabulary 3.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `crates/vault/Cargo.toml` adds `ontomark-parse` as a development dependency; `crates/vault/src/propose.rs` diffs the page's own bytes and adds the blocker `HEADER_NOT_EDITABLE`; `crates/vault/src/main.rs` changes only `vault verify`. The certificate and the consequence delta are untouched, and the delta is still no blocker. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `crates/vault/Cargo.toml`: `ontomark-parse` as a development dependency.
- `crates/vault/src/main.rs`: `vault verify` loads its own pages and reports `CONTENT UNPROVEN`; after the merge it takes the publication rule from the vocabulary itself. `vault gaps` stands beside it.
- `crates/vault/src/propose.rs`: a proposal is diffed against the page's own bytes, and one that `vault apply` could not write exactly is blocked before anyone signs it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `crates/vault/src/propose.rs` adds one blocker (`EDITED_AFTER_REVIEW`), and `main.rs` changes `vault verify` and one line `vault apply` prints. Certificates and the consequence delta are untouched. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `crates/vault/src/main.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.
- `crates/vault/src/propose.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`bf02b0977`)

`crates/vault/src/main.rs` gains the read-only `vault gaps` command (`d048a030b`); nothing this record governs is altered. The decision holds.

## Note — 2026-12-22: the ontomark commits are published

The commit cited above as `4bc0f22` is part of `8761388` on ontomark's `main`. The text above is unchanged.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `crates/vault-core/src/proposal.rs`: comments only.
- `crates/vault/src/main.rs`: formatting only; comments only.
- `crates/vault/src/propose.rs`: formatting only; comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verification — 2026-12-23 (`2a820b9ce`)

Governed changes in `c108c4b97..2a820b9ce`, branch `revamp/server-truth`: `crates/vault/Cargo.toml` drops `serde_yaml`, `rayon` and `oxrdf`, which `vault` did not use. `rdfs-certificate`, `whelk` and `oxttl` stay. **The decision holds.**

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 15 clauses hold, 2 differ, 2 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

5 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- A refusal of Whelk to run blocks a proposal too, not only an inconsistency. (VC-RECORDS-WORDING)
- No screen shows the consequences: `OntologyProposalList` is mounted nowhere. (VC-UNMOUNTED-ONTOLOGY-PARTS)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- 2b. Parity holds on the published corpus (81,396 of 81,396)
- 3g. The delta is shown to the signer

**Holds**

- 1a. The engine is the rdfs-certificate crate from crates.io 0.1.0, and crates/vault/src/certificate.rs is only the adapter (`crates/vault/Cargo.toml:41`, `crates/vault-core/Cargo.toml:21`)
- 1b. It records rdfs2, 3, 5, 7, 9 and 11 and writes asserted.tsv, derivations.tsv, asserted.sha256 and scope.tsv (`src/lib.rs:298-386`)
- 1c. The upstream MIT notice is inside the crate and NOTICE points to it (by search)
- 1d. oo-cert is never vendored and never a build dependency; it runs as a pinned release binary (`Cargo.toml`, `.github/workflows/ontology-publish.yml:192-207`)
- 1e. tests/certificate_oo_cert.rs runs the checker when OO_CERT_BIN is set and says so when it is not (`crates/vault/tests/certificate_oo_cert.rs:49-57`)
- 2a. `vault certify --out` certifies the published graph, reports whelk_parity, and exits 1 when the closures differ (`crates/vault/src/main.rs:1070-1143`, `ontology-publish.yml:181-187`)
- 3a. Both the base and the patched corpus are certified inside Assessment::of, and the proposal carries `consequences` (`crates/vault/src/propose.rs:102-128`, `crates/vault-core/src/proposal.rs:149-155`)
- 3b. The delta holds the verdict word, additions and losses over the asserted and derived closure, counts by predicate, bounded examples, the uncompared blank-node count and the proposed digest (`src/lib.rs:611-664`)
- 3c. --certificate-dir writes base/, proposed/ and consequences.json (`crates/vault/src/propose.rs:492-506`, `crates/vault/src/main.rs:993-1003`)
- 3d. The delta is never a blocker (`crates/vault/src/propose.rs:640-645`)
- 3f. The 31402 content is the proposal JSON, so the field and the digest are in it (`crates/vault/src/nostr.rs:151`)
- 4a. ontology-class.shacl.ttl uses sh:nodeKind sh:Literal on rdfs:label (`crates/visionclaw-ontology/shapes/ontology-class.shacl.ttl`)
- 4b. The evaluator does not treat a @language value as xsd:string, and enforces sh:Literal and sh:BlankNode (`crates/visionclaw-ontology/src/services/jsonld_validator/shacl.rs:302-311`)
- 5. Open Ontologies' lifecycle, store, SHACL and tableaux engines and MCP server are not adopted; ADR-2116 stands with `vault propose` as the write path (`Cargo.toml`, `src/handlers/ontology_agent_handler.rs:9`)
- The publish job runs `vault certify`, re-checks with oo-cert and uploads the reports and the certificate **But:** the workflow is started by hand only, not on each push. (`.github/workflows/ontology-publish.yml:181-227`)

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

`PatchProposal` gained two optional fields, `page_check` and `hidden_characters`. `consequences` is computed, carried and shown as before, stays outside the digest, and is never a blocker. The clauses hold.

## The fifth read, 2026-12-26 at `38d8389ec`

`crates/vault-core/src/proposal.rs`: more characters count as not shown. `crates/vault/src/propose.rs`: the listing of the lines nobody signed moved to `vault-core`, which names `similar` for it. `consequences` (clause 3) is computed, carried and shown as before, and is never a blocker. The clauses hold.

## The estate's libraries, 2026-12-26 at `868a4db1a`

`crates/vault/Cargo.toml` moves `nostr-bbs-core` to 1.0.0-beta.27. The certificate engine and its version are untouched, and `vault propose` signs and carries `consequences` as before: its tests pass. The clauses hold.

## Merged with the vault follow-ups, 2026-12-26 at `36170d76e`

The library versions met the checks of `vault apply` in a merge. The two libraries are used there for verifying events and for the request a proposal is signed into, and both do what they did except for refusing upper-case keys and signatures (read by the reviewer in the published sources too). The certificate and the consequence delta use neither. The clauses hold.

## Merged with the fifth read, 2026-12-26 at `a9a594029`

The library versions met the repairs after the fifth read. `git diff` against that branch shows only the versions, the lock file and notes. What was read for each holds for both: the listing of the lines nobody signed uses `similar`, neither library. The clauses hold.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`nostr-bbs-core` goes from 1.0.0-beta.23 to beta.27, for the forum's own check of a card. Certificates are untouched.

**Not checked clause by clause.** Checked by reading the diff.
