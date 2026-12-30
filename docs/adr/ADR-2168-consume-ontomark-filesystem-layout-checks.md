---
id: ADR-2168
title: Consume Ontomark filesystem layout checks through crate features
date: 2026-11-01
decision_status: accepted
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: b9a0bdb77622f08c77855827e9ee79cccf7e8297
verified_paths: [Cargo.toml, Cargo.lock, crates/vault/Cargo.toml, crates/vault/src/main.rs, crates/vault/tests/shared_layout.rs, src/services/corpus_source/local.rs]
owner: jjohare
review_trigger: a layout or discovery change, Ontomark dependency upgrade, or producer cutover
repo: visionclaw
domain: VAULT-corpus-format
evidence_class: source+test
acceptance_boundary: registry crate, real vault CLI, actual-module tests and server cargo check; no server link, deployment or producer parity
amends: [ADR-2114, ADR-2137]
---

# ADR-2168 — Consume Ontomark filesystem layout checks through crate features

## Context

The estate audit reproduced ambiguous roots and different relative-path discovery
between corpus consumers. Ontomark owns the shared checks (ADR-OM-011). The operator
authorised owner-first implementation and crate consumption on 2026-11-01. This
adoption must preserve the producer migration's existing parity boundary.

## Decision

- `vault/shared-layout` and server `shared-corpus-layout` are default features.
  Each enables the registry dependency `ontomark-compile >=0.6.3,<0.7`, without
  its default reasoner feature. No cross-repository path dependency ships.
- `vault` shares canonical ancestor discovery and validates its estate layout,
  while retaining `vault-core` vocabulary parsing and the existing producer.
  A layout refusal exits 2 before build promotion.
- The local corpus source checks configured roots before listing: canonical roots
  must remain within the repository and cannot alias or contain each other.
  Missing optional halves remain skippable. Child symlinks are skipped, matching
  Ontomark's walk; prefixes and fetched files must stay within configured roots.
- Feature-off builds preserve the old path for compatibility comparisons. Root
  checks are configuration validation, not a defence against concurrent filesystem
  replacement. GitHub ingestion is outside this filesystem change.

## Consequences

Existing disjoint estate layouts keep page identity and output names. Invalid
layouts now fail before partial ingestion; linked child pages no longer ingest
with the feature enabled. The format contract moves to 3.0.0 because the default
reader rejects layouts previously accepted. No running service is redeployed by
this source change. Producer retirement, full required-key enforcement and the
other audit findings retain their separate acceptance gates.

## Verification

`crates/vault/tests/shared_layout.rs` exercises the actual binary's relative
ancestor discovery and refuses a linked-root build before promotion. Local source
unit tests cover aliases, nested roots, parent escapes, linked roots, child links,
cycles and out-of-root fetches alongside the existing missing-half and ordering
checks. The implementation receipt distinguishes CPU tests from full server/GPU
acceptance; source completion never implies runtime activation.

Verification receipt: [shared layout consumption](../evidence/2026-11-01-shared-layout-consumption.md).

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. Cargo manifests move nostr-bbs-core to beta.19 and Solid to alpha.21, with corresponding HTTP, compression and cryptography lock updates. Parsed Ontomark lock entries remain identical: ontomark-compile 0.6.3, ontomark-parse 0.1.3 and ontomark-ngg1 0.1.0, including their sources, checksums and dependency lists. The shared-layout feature declarations, CLI, local-source implementation and tests are unchanged. This source review preserves staged activation; the historical registry/CLI acceptance suite was not rerun.

## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. The ontomark crates and `crates/vault` are unchanged in both `Cargo.toml` and `Cargo.lock`, as are `crates/vault/src/main.rs`, `crates/vault/tests/shared_layout.rs` and `src/services/corpus_source/local.rs`. Decision intact.

## Amendment — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 5db8ccf30..b188b0397 -- Cargo.toml Cargo.lock`. `Cargo.toml` changes two lines (`rusqlite` 0.43, `tokio-rusqlite` 0.10); `Cargo.lock` moves `rusqlite` 0.31.0 to 0.43.0, `libsqlite3-sys` 0.28 to 0.40, `tokio-rusqlite` 0.5.1 to 0.10.0, drops `ahash`/`hashlink` 0.9 and adds `rsqlite-vfs`/`sqlite-wasm-rs`. The `ontomark-compile = 0.6.3` optional dependency and the `vault` layout checks this record decides are untouched. The 2026-11-16 note's "rusqlite 0.31.0" described the lock at its date. Decision holds.

Re-verified 2026-11-20 at 1f9e79db7: `git diff b188b0397..1f9e79db7 -- Cargo.lock`. Lockfile only: `openssl` 0.10.73 to 0.10.82, `openssl-sys` 0.9.109 to 0.9.118, `rustls` 0.23.31 to 0.23.46, `rustls-webpki` 0.103.4 to 0.103.17, `quinn-proto` 0.11.13 to 0.11.19, and a new `rand_pcg` 0.10.3 entry. No ontomark entry or feature set changes, so no claim in this record is affected.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 13 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- vault/shared-layout and server shared-corpus-layout are default features (`crates/vault/Cargo.toml:20-22`, `Cargo.toml:260-262`)
- Registry dependency ontomark-compile >=0.6.3,<0.7 without its default reasoner feature (`Cargo.toml:45`, `crates/vault/Cargo.toml:33`)
- No cross-repository path dependency ships (`Cargo.toml`, `/Cargo.toml`)
- vault shares canonical ancestor discovery and validates its estate layout (`crates/vault/src/main.rs:440-458`, `src/input/vocabulary.rs:507-523`)
- vault keeps vault-core vocabulary parsing and the existing producer (`crates/vault/src/main.rs:23`)
- A layout refusal exits 2 before build promotion (`crates/vault/src/main.rs:416-420`, `crates/vault/tests/shared_layout.rs`)
- The local source checks configured roots before listing: canonical, inside the repository, no alias, no containment (`src/services/corpus_source/local.rs`, `src/profile/layout.rs:140-165`)
- Missing optional halves remain skippable (`src/services/corpus_source/local.rs`)
- Child symlinks are skipped in the page walk (`src/services/corpus_source/local.rs:208-215`)
- Prefixes and fetched files must stay within the configured roots (`src/services/corpus_source/local.rs:94-111`)
- Feature-off builds preserve the old path (`src/services/corpus_source/local.rs:92-93`, `crates/vault/src/main.rs:433-439`)
- Root checks are configuration validation, not a defence against concurrent replacement; GitHub ingestion is outside (`layout.rs:180-189`, `docs/VAULT-corpus-format.md`)
- The format contract moves to 3.0.0 (`docs/VAULT-corpus-format.md:577`)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`e3a1adb8e`, vault follow-ups.** `crates/vault/src/main.rs` gained options for `vault propose` and a verdict for `vault verify`. The discovery of the layout and its refusal with exit code 2 are unchanged. The clauses hold.
- **`38d8389ec`, the fifth read.** `Cargo.lock` gains one edge, `vault-core` to `similar`, a crate it held already. The `ontomark-compile` entry, both layout features and the refusal with exit code 2 are unchanged. The clauses hold.
- **`868a4db1a`, the estate's libraries.** `Cargo.toml` moves two of the estate's own libraries, `nostr-bbs-core` to 1.0.0-beta.27 and `solid-pod-rs` to 0.5.0-alpha.30; `Cargo.lock` follows with `ipnet`, which the pod library now asks for, and nothing else. `ontomark-compile` stays at 0.6.3 without its reasoner, and the two features are as they were. The clauses hold.
- **`36170d76e`, merged with the vault follow-ups.** The library versions met the checks of `vault apply` in a merge. The two libraries are used there for verifying events and for the request a proposal is signed into, and both do what they did except for refusing upper-case keys and signatures (read by the reviewer in the published sources too). The filesystem layout checks come from ontomark's crates, whose pins did not move. The clauses hold.
- **`a9a594029`, merged with the fifth read.** The library versions met the repairs after the fifth read. `Cargo.lock` differs from that branch by the two libraries, `ipnet` and `percent-encoding`, which they now ask for (the earlier note names only the first). The `ontomark-compile` entry is the same. The clauses hold.
- **`d40acfde3`.** `Cargo.toml` and `Cargo.lock` add `unicode-security` with `unicode-script`, and `uuid` gains its `v7` feature. `ontomark-compile` stays at 0.6.3 without its default features, both layout features are still on by default, and the code of the layout checks did not change. The clauses hold.
- **`7e3f4b48e`, lock file only (read 2026-12-28).** `Cargo.lock` drops `base64`, `byteorder` and `flate2` from `visionclaw-protocol`. The `ontomark-compile` entry is the same, and neither the layout features, the vault code nor the local corpus source changed. The clauses hold.
- **`19027a6b4`, `vault-core` 0.2.0 (read on 2026-12-28).** `Cargo.lock` changes the version of `vault-core` only. The `ontomark-compile` entry, both layout features and the refusal with exit code 2 are unchanged. The clauses hold.
- **`fe28a1783`, the candidate crate and identifier (read on 2026-12-28).** `Cargo.toml` adds the workspace member `crates/visionclaw-candidate`; `Cargo.lock` gains its entry only, on `serde`, `serde_json`, `sha2` and `thiserror`. The `ontomark-compile` entry, both layout features, the vault code and the local corpus source are unchanged. The clauses hold.
- **`9bb6e66ef`, unreadable files in a listing (read on 2026-12-29).** `local.rs` now counts a file, folder or base path that is there and cannot be looked at, and reports the listing as incomplete (`incomplete_listings`). An absent half is still skipped, and so are links as before; the checks of the roots, of prefixes and of fetched files did not change. `Cargo.toml` makes `visionclaw-candidate`, a workspace member already, a dependency of the root package. `Cargo.lock` gains that edge only, and the `ontomark-compile` entry is the same. The clauses hold.
- **`6990f052c`, reading off the calling thread (read on 2026-12-29).** `local.rs`: the check that a fetched file lies in a configured root, and the read after it, are the same and run together on the blocking pool. The check of the roots before a listing did not change. The clauses hold.
- **`62c461730`, lock file only (read on 2026-12-30).** `Cargo.lock` gains one edge, `visionclaw-backup` to `libc`, a crate it held already. The `ontomark-compile` entry, both layout features, the vault code and the local corpus source are unchanged. The clauses hold.
- **`70cf0ba0a`, one exclude less (read on 2026-12-30).** `Cargo.toml` no longer excludes `agentbox/crates/headroom-napi`, a path that left the tree with the agentbox submodule. Members, dependencies, features and profiles are the same, and so are the resolved packages. The clauses hold.
- **`11defe3cc`, help text only (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: `vault build --help` no longer prints what `VAULT_EMBED_ENDPOINT` holds. The layout checks did not change. The clauses hold.
- **`b9a0bdb77`, no address in the output (read on 2026-12-30).** `crates/vault/src/main.rs` alone changed among the cited files: help, errors, success messages and reasons name the settings of the relay and the forum and not their addresses, and the JSON of `propose` and `panel publish` has no field `relay` any more. The layout checks did not change. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-22, `527657593`.** Governed-path change on branch `fix/vault-apply-followups-2026-12-22` (`2bec30bbf` … `527657593`): `crates/vault/src/main.rs` changes `vault verify`'s verdicts and exit codes and one line `vault apply` prints. A layout refusal still exits 2; `vault verify` now also exits 2 for a page name the vault does not hold. **The decision holds.**

**Earlier wording.** This entry replaced 45 sections on 2026-12-26; 18 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2168-consume-ontomark-filesystem-layout-checks.md`; a pointer elsewhere in this record to a re-verification means that text.
