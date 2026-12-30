---
id: ADR-2117
title: Retire the completed corpus format migration
date: 2026-10-01
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: b9a0bdb77622f08c77855827e9ee79cccf7e8297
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- Remove vault migrate and its implementation (`crates/vault/src/main.rs:49-101`)
- Remove vault-core's migration feature, JSON-LD fence reader and migration mapping types (`crates/vault-core/Cargo.toml`)
- Proposal diff rendering moves to a shared helper (`crates/vault/src/diff.rs:9`, `lib.rs:68`)
- Convert the 50 regression fixtures to canonical Obsidian input and keep their immutable publication references (`golden_parity.rs`)
- New imports supply canonical Markdown/frontmatter through the current creation/proposal workflow (`crates/vault/src/main.rs`, `src/services/page_parser.rs:3-14`)
- Retain rejection of obsolete authoring syntax (`crates/vault/src/validate.rs:216`)
- Retain current body and fence repair (`crates/vault/src/main.rs:138-144`, `repair.rs`)
- Stated consequence: there is one supported authored format (`Cargo.toml:342-343`, `src/bin/validate_md.rs`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`e3a1adb8e`, vault follow-ups.** `crates/vault/src/main.rs` gained options for `vault propose` and a verdict for `vault verify`. No migration command or reader came back. The clauses hold.
- **`38d8389ec`, the fifth read.** `crates/vault-core/Cargo.toml` names `similar`, already in the lock file for `vault`. The migration feature, the fence reader and their types stay gone. The clauses hold.
- **`19027a6b4`, `vault-core` 0.2.0 (read on 2026-12-28).** `crates/vault-core/Cargo.toml` changes its version only. The migration feature, the fence reader and their types stay gone. The clauses hold.
- **`11defe3cc`, help text only (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: `vault build --help` no longer prints what `VAULT_EMBED_ENDPOINT` holds. No subcommand came or went, so the migration stays gone. The clauses hold.
- **`b9a0bdb77`, no address in the output (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: help, errors, success messages and reasons name the settings of the relay and the forum and not their addresses, and the JSON of `propose` and `panel publish` has no field `relay` any more. No subcommand came or went, so the migration stays gone. The clauses hold.

**Earlier wording.** This entry replaced 19 sections on 2026-12-26; 6 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2117-retire-corpus-format-migration.md`; a pointer elsewhere in this record to a re-verification means that text.
