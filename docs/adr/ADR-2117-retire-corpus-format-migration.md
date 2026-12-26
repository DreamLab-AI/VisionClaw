---
id: ADR-2117
title: Retire the completed corpus format migration
date: 2026-10-01
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 38d8389ec93f140f6acb8901cbc919ae7bedd210
verified_paths: [crates/vault/src/main.rs, crates/vault-core/Cargo.toml]
owner: jjohare
review_trigger: "any reintroduction of a corpus-format converter, a JSON-LD fence reader or migration mapping types; a second supported authored format"
repo: visionclaw
---

# ADR-2117 — Retire the completed corpus format migration

## Context

The corpus already uses Obsidian Markdown and YAML frontmatter. ADR-2113
required deletion of its one-shot converter after conversion, but the command,
fence reader and migration vocabulary types remained available. The owner
explicitly requested their removal to avoid competing authoring systems.

## Decision

Remove `vault migrate`, its implementation, `vault-core`'s migration feature,
JSON-LD fence reader and migration mapping types. Proposal diff rendering moves
to a shared helper. Convert the 50 regression fixtures to canonical Obsidian
input and retain their immutable publication references.

New imports must supply canonical Markdown/frontmatter through the current
creation/proposal workflow. Retain rejection of obsolete authoring syntax and
current body/fence repair; neither is a legacy corpus reader.

## Consequences

There is one supported authored format. Historical ADRs and fixture provenance
remain evidence, not operational instructions. Existing installed binaries and
host images must be updated separately; this source change does not claim deployment.

## Verification

`cargo test -p vault -p vault-core --no-default-features`: 452 passed, four
existing external/real-corpus probes ignored. This includes 15 golden publication
checks, six publication-gate tests, and explicit rejection of the retired CLI
command. `cargo fmt -p vault -p vault-core` and `git diff --check` pass.
Verification applies to the working tree; no commit or deployment is claimed.

## Close-out 2026-10-30

`staged → live`. `verified_commit` moves from the placeholder `working-tree` to `772039bd172027af034d64befacca1ebcf0bbc04`.

**Code at this commit.**
- `vault --help` lists `validate, propose, panel, gate, conflicts, build, certify, repair` and has no
  `migrate`. `crates/vault/src/main.rs:895` asserts that the retired command is rejected.
- `cargo test -p vault -p vault-core --no-default-features`: 544 passed, 0 failed, 5 ignored, including
  `golden_parity` 15 and `publish_gate` 6.

**Activation.** This record's trigger was the installation of the updated binary. The installed binary
(`/nix/store/83ilg82h5ar8vvnqqzysamvxc08iycxq-vault-0.1.0/bin/vault`) answers
`vault migrate --fences-to-properties` with `error: unrecognized subcommand 'migrate'`.

## Scoped re-verification — 2026-11-01, ADR-2168

The CLI adds shared discovery/layout checks, without restoring the retired migrate command or migration feature. The package suite retains the retired-command refusal test. Ontomark migration commands belong to the separate owner and do not reintroduce this retired VisionClaw converter.

All governed paths were byte-identical between the previous verification pin and
the pre-change baseline `5e1bd90a4`. The reviewed delta is the shared-layout change
through `974daf5d22d2d0ea709140777eae58d60ddb2c36`. Existing activation and acceptance limits
remain in force; this stamp does not repeat historical runtime measurements.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `974daf5d2`: `crates/vault/src/main.rs` (`a5a265dd4`) lets a grouped `vault propose --dry-run` run without a signing key (`:455-461`, `:520-535`). No subcommand was added or removed. The close-out cites the retired-command test at `crates/vault/src/main.rs:895`; it is now `retired_migration_command_is_rejected` at `:941-942`, and `parse(&["migrate", "--fences-to-properties"])` must still fail. **Decision unaffected.** Re-run: `git diff 974daf5d2..7bd25427e -- crates/vault/src/main.rs`. Checked by reading that diff and the test at HEAD; the test was not re-run for this stamp.

## Re-verification — 2026-11-15

The manifest adds the published portable Ontomark parser for review assessment. The retired converter stays absent; no migration command or corpus rewrite was reintroduced.

Evidence: `cargo test -p vault-core -p vault --tests` against published
ontomark-parse 0.1.4: 520 passed, 5 existing diagnostics ignored. The source
review contract is recorded in VisionFlow ADR-2024 and Ontomark ADR-OM-013.

## Re-verification — 2026-11-25 (vocabulary 3 readers, review fixes)

Re-verified at `7da4c1798` (`git diff 91fac7731..7da4c1798` over the governed paths). `vault/src/main.rs` (the roster argument to `validate`) and `vault-core/Cargo.toml` (`bech32 = "=0.11.1"`). The migration remains retired: `main.rs` still accepts no `migrate` subcommand except to refuse `--fences-to-properties` (test at `:952`). `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `bb686f270` (1,027 passed, 0 failed, 22 ignored; every `vault` test target, including `golden_parity`, `el_profile`, `defined_classes`, `probe_consistency`, `propose_cli`, `certificate_oo_cert` and `publish_gate`), and a read-only run over the 11,649 real pages with the real (vocabulary 2) vocabulary gives the same publication answer as the code before the branch for every page.

## Re-verification — 2026-11-25 (roster, stamps, second pass)

Re-verified at `37a08cf11` (`git diff 7da4c1798..37a08cf11` over the governed paths). `crates/vault/src/main.rs`: roster loading as for ADR-2116. The migration stays retired. `cargo test -p vault-core -p visionclaw-domain -p vault` passes at `37a08cf11` (1,034 passed, 0 failed, 22 ignored).

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`23f4bb47a`, `710c29e15`, `1d2f92230`): `crates/vault/src/main.rs` gains the `apply` subcommand (governed application of a decided case, ADR-2234) and a `case_id` in `propose`'s output. No migration verb returns; the retirement holds. **The decision holds.** Checked by reading the diff; the library tests were run at `710c29e15` and `cargo test -p vault-core -p vault -p visionclaw-domain` at `1d2f92230` (which changes only the `vault` binary and a `vault-core` test, outside the library) (ADR-2233 and ADR-2234 notes of the same date).

## Re-verification — 2026-12-21 (`90bac7b14`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`9d077bfd0` … `90bac7b14`; an independent review's conditions): `crates/vault/src/main.rs` gains the `verify` subcommand and the `apply` flag `--allow-no-human-signer`, and installs a logger in the `apply` build. Nothing reintroduces a corpus format migration. **The decision holds.** Checked by reading the diff; `cargo test --no-fail-fast -p vault-core -p vault -p visionclaw-domain` (1092 passed, 0 failed) and `cargo test -p vault --features apply` (all passed) at `90bac7b14`, and the library tests (2174 passed; the 35 failures are the GPU modules', the same set by name as at `23a0e07b2`).

## Re-verification — 2026-12-22

Governed change on branch `feat/revive-and-archive-2026-12-21`, up to `0e5a7247f`: `crates/vault/src/main.rs` gains the read-only `gaps` subcommand. It converts nothing; no migration verb returns. **The decision holds**. Checked by reading the diff; the server library tests at the same code pass except the 35 that need a GPU here and two caused by the build directory, which pass outside it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `crates/vault-core/Cargo.toml`: `ontomark-parse` 0.1.4 to 0.1.5 and `bech32` removed; `crates/vault/src/main.rs`: one argument (`1b98e6c6b`, `6cca64519`). No migration command returned; an old vocabulary is refused with the name of ontomark's migration.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `0e5a7247f..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/vault-core/Cargo.toml`: `ontomark-parse` 0.1.5; `bech32` dropped, since no reader converts an npub.
- `crates/vault/src/main.rs`: the read-only `vault gaps` command, and the visibility rules take the vocabulary itself. `certify`, `propose` and `apply` are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `crates/vault/src/main.rs` changes only `vault verify`. Nothing reintroduces a corpus format migration. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `5b27585e1..94ec690d8`:

- `crates/vault/src/main.rs`: `vault verify` loads its own pages and reports `CONTENT UNPROVEN`; after the merge it takes the publication rule from the vocabulary itself. `vault gaps` stands beside it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`527657593`)

Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `crates/vault/src/main.rs` changes only `vault verify`'s verdicts and exit codes and one line `vault apply` prints. No migration code returned. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features, doc tests included: 694 passed, 0 failed), `cargo test -p vault --features apply` (all passed, 32 of 32 against the built binary) and the server library tests (the failures are the 35 device tests in `utils::unified_gpu_compute` and `actors::gpu`).

## Re-verification — 2026-12-22 (`0d568ff0b`)

The vault follow-ups are merged. Governed changes in `94ec690d8..0d568ff0b`:

- `crates/vault/src/main.rs`: the change this record's note for `527657593` describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `a6ef16f33` the workspace's tests gave 4481 passed and 35 failed, the library tests that fail by the same name at `57e2960d6` (no GPU here). `vault` passes with `apply` (450) and with no default features (416), and `vault` with `vault-core` by default (698).

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `0d568ff0b..fc5075037`:

- `crates/vault/src/main.rs`: formatting only; comments only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-24 (`bafa13cc0`, unreadable settings are named by their place)

The .env reader, two argument checks and the help of the vault commands changed; no setting has another meaning.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

6 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- Remove vault migrate and its implementation (`crates/vault/src/main.rs:49-101`)
- Remove vault-core's migration feature, JSON-LD fence reader and migration mapping types (`crates/vault-core/Cargo.toml`)
- Proposal diff rendering moves to a shared helper (`crates/vault/src/diff.rs:9`, `lib.rs:68`)
- Convert the 50 regression fixtures to canonical Obsidian input and keep their immutable publication references (`golden_parity.rs`)
- New imports supply canonical Markdown/frontmatter through the current creation/proposal workflow (`crates/vault/src/main.rs`, `src/services/page_parser.rs:3-14`)
- Retain rejection of obsolete authoring syntax (`crates/vault/src/validate.rs:216`)
- Retain current body and fence repair (`crates/vault/src/main.rs:138-144`, `repair.rs`)
- Stated consequence: there is one supported authored format (`Cargo.toml:342-343`, `src/bin/validate_md.rs`)

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

`crates/vault/src/main.rs` gained options for `vault propose` and a verdict for `vault verify`. No migration command or reader came back. The clauses hold.

## The fifth read, 2026-12-26 at `38d8389ec`

`crates/vault-core/Cargo.toml` names `similar`, already in the lock file for `vault`. The migration feature, the fence reader and their types stay gone. The clauses hold.
