---
id: ADR-2147
title: Inferences carry a re-checkable derivation certificate and proposals carry a consequence delta — Whelk stays the blocker
date: 2026-10-20
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: b9a0bdb77622f08c77855827e9ee79cccf7e8297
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
3. **`vault propose` carries `consequences`.** Both the base and the patched corpus are certified inside `Assessment::of`, and `PatchProposal.consequences` (`ConsequenceDelta`) records the verdict word (`conservative_under_rule_table` / `not_conservative_under_rule_table`), conclusions added and lost over the **closure** (asserted and derived; derived-only misreports a consequence that becomes asserted), counts by predicate, bounded examples, the number of blank-node-bearing triples not compared, and the proposed certificate's `asserted.sha256`. `--certificate-dir` writes `base/`, `proposed/` and `consequences.json` beside the proposal. The delta is shown to the signer and is never a blocker. The reasoning blockers remain Whelk's own: an inconsistency (Invariant 9) and a refusal to run (`WHELK_RELEVANT_CAP`), which also blocks the proposal. The 31402 content is the proposal JSON, so the field reaches the forum; the certificate files do not (305 MB), the digest does.
4. **SHACL shape and evaluator are W3C-correct.** `ontology-class.shacl.ttl` says `sh:nodeKind sh:Literal` on `rdfs:label`; the in-house evaluator types a `@language` value as `rdf:langString` (not `xsd:string`) and enforces `sh:Literal` and `sh:BlankNode`.
5. **Not adopted:** Open Ontologies' `plan`/`apply`/`rollback` lifecycle, its store, its SHACL and tableaux engines, its MCP server. ADR-2116 stands: the only write path is `vault propose` into the forum.

## Consequences
- Every inferred subsumption the Loom serves can be re-derived by a party who trusts neither Whelk nor this crate, from two files and a pinned binary. An auditor's cost is ~9 s per generation.
- The signer of a 31403 sees the semantic size of a change. On the published corpus one `rdfs:domain` on `vc:requires` is 206,476 new consequences (5,036 classes retyped as instances of the DAO class and its ancestors); reparenting `technical-standard` is 1,356 named subsumptions over 237 classes; a leaf's new parent is a handful.
- `vault propose` costs two more fixpoints: ~1.2 s each on the full corpus, and ~300 MB per written certificate when `--certificate-dir` is given. Without the flag nothing is written.
- The rule table is RDFS, so the certificate warrants exactly the named closure Whelk computes here and not EL reasoning in general; `whelk_parity` is the check that this stays true, and `defines-as` definitions (ADR-2124) already classify through Whelk only.
- Blank-node-bearing consequences are counted, not compared, because labels are minted per build. A proposal that only changes a restriction's filler reads as conservative over the named closure; the count says how much was not compared.
- Enabled by: the `ontology-publish.yml` build job runs `vault certify` and re-checks the certificate with the pinned `oo-cert` v2.0.1 (by sha256) on every generation it builds, uploading the reports and the certificate as artefacts; the agentbox `vaultSrc` pin moves to the merge commit so the baked `vault` carries `certify` and the delta (agentbox ADR-2108 pin log). The publish pipeline of the corpus repository itself builds with the released `ontomark`, which owns build and gate; `propose` stays in `vault` (agentbox ADR-2136), so the delta needs no ontomark change.

**Amended 2026-12-28.** The client's proposal list (`OntologyProposalList.tsx`), which was to render `consequences`, was mounted nowhere, called routes the server does not serve, and is deleted (ADR-2238). No VisionClaw screen shows the block; it travels on the kind-31402 proposal.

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

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The only governed delta is nostr-bbs-core beta.16 to beta.19 in the vault manifest. Certificate generation, consequence comparison, SHACL implementation and their tests are byte-identical to the previous stamp. The certificate and proposal decision is unchanged. This is source verification only; the independent checker, full corpus and published-generation activation receipt were not rerun.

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

## Note — 2026-12-22: the ontomark commits are published

The commit cited above as `4bc0f22` is part of `8761388` on ontomark's `main`. The text above is unchanged.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 15 clauses hold, 2 differ, 2 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- A refusal of Whelk to run blocks a proposal too, not only an inconsistency. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`e3a1adb8e`, vault follow-ups.** `PatchProposal` gained two optional fields, `page_check` and `hidden_characters`. `consequences` is computed, carried and shown as before, stays outside the digest, and is never a blocker. The clauses hold.

- **`38d8389ec`, the fifth read.** `crates/vault-core/src/proposal.rs`: more characters count as not shown. `crates/vault/src/propose.rs`: the listing of the lines nobody signed moved to `vault-core`, which names `similar` for it. `consequences` (clause 3) is computed, carried and shown as before, and is never a blocker. The clauses hold.

- **`868a4db1a`, the estate's libraries.** `crates/vault/Cargo.toml` moves `nostr-bbs-core` to 1.0.0-beta.27. The certificate engine and its version are untouched, and `vault propose` signs and carries `consequences` as before: its tests pass. The clauses hold.

- **`36170d76e`, merged with the vault follow-ups.** The library versions met the checks of `vault apply` in a merge. The two libraries are used there for verifying events and for the request a proposal is signed into, and both do what they did except for refusing upper-case keys and signatures (read by the reviewer in the published sources too). The certificate and the consequence delta use neither. The clauses hold.

- **`a9a594029`, merged with the fifth read.** The library versions met the repairs after the fifth read. `git diff` against that branch shows only the versions, the lock file and notes. What was read for each holds for both: the listing of the lines nobody signed uses `similar`, neither library. The clauses hold.

- **`6d39237a8`, tasks and results by headset (2026-12-25).** `nostr-bbs-core` goes from 1.0.0-beta.23 to beta.27, for the forum's own check of a card. Certificates are untouched.

  **Not checked clause by clause.** Checked by reading the diff.
- **`7e3f4b48e`, the independent check can be required (2026-12-28).** `certificate_oo_cert.rs` fails instead of skipping when `OO_CERT_REQUIRED` is set, and `ci.yml` sets it with the pinned checker, so decision 1 holds and CI now runs the check. The publishing workflow has since moved from `vault certify` to the certificate `ontomark build` writes, checked by the same `oo-cert`; `vault certify` itself (decision 2) is unchanged, and the lines above that say the publish job runs it are of their day. The clauses of the Decision hold.
- **`19027a6b4`, proposals carry no expiry (read on 2026-12-28).** `crates/vault-core/src/proposal.rs` makes `stale_after` optional and `vault-core` is 0.2.0. The digest and case id never covered the field. `consequences` (clause 3) is computed, carried and shown as before. The clauses hold.
- **`11defe3cc`, help text only (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: `vault build --help` no longer prints what `VAULT_EMBED_ENDPOINT` holds. The certificates, the proposals and their options did not change. The clauses hold.
- **`b9a0bdb77`, no address in the output (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: help, errors, success messages and reasons name the settings of the relay and the forum and not their addresses, and the JSON of `propose` and `panel publish` has no field `relay` any more. In a proposal, the reason of `page_check` names the forum's setting where it held the address. The certificates and `consequences` did not change. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-11-01.** The vault manifest adds only the shared layout feature/dependency, and CLI edits affect discovery/refusal plus formatting of one certificate-building call. Certificate adapters, consequence delta, SHACL and proposal code are unchanged. The package suite passes; external Lean checking and real-corpus parity remain their dated receipts, not new evidence here.
- **2026-11-07, `7bd25427e`.** `crates/vault/src/main.rs` (`a5a265dd4`): a grouped `vault propose --dry-run` emits the unsigned group with no key (`:520-533`). Certificates and `consequences` are still built (`propose::build_with_certificates`, `:486`) before that early return. A grouped dry run therefore still carries its consequence delta and still writes `--certificate-dir`. The single-page dry-run example under Verification still needs `--secret` or `VAULT_NOSTR_SECRET` (`:535`).

**Earlier wording.** This entry replaced 26 sections on 2026-12-26; 6 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2147-inferences-carry-a-re-checkable-certificate-and-proposals-carry-a-consequence-delta.md`; a pointer elsewhere in this record to a re-verification means that text.
