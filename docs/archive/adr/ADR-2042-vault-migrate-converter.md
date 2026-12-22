---
id: ADR-2042
title: "`vault-migrate` is the sole Logseq→Obsidian converter — deterministic, output-dir by default, preserve-and-report"
date: 2026-09-02
decision_status: superseded
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: [ADR-2113]
verified_commit: ed35652a5e504542ae144176a33f78690c42772e
verified_paths: [crates/vault-migrate, Cargo.toml, docs/VAULT-corpus-format.md]
owner: jjohare
review_trigger: the in-place conversion of the corpus repo is committed, after which the crate is kept only as the round-trip/no-op checker
repo: visionclaw
domain: VAULT-corpus-format
lineage: corpus-repo `obsidian_to_visionflow.py` (Obsidian→VisionFlow JSON-LD injector, the reverse direction), PRD-LCR-01 (swarm refactor of the same corpus)
---

# ADR-2042 — `vault-migrate` is the sole converter

> **Current state, 2026-12-21.** **The `vault-migrate --in-place` command below does not exist any more, and nothing may rewrite the corpus in place.** The converter was removed (ADR-2117). A change to a curated page needs a human-signed decision, applied with `vault apply` (ADR-2234, still `proposed` and not cleared for use on a real vault).

## Context

The corpus is the owner's private graph (never pushed by agents). A
conversion that guesses, deletes, or edits in place by default would be an
unrecoverable action on that graph. The transformation is mostly mechanical
(leading property block → frontmatter, `___` → folders, a handful of body
rewrites) with a small tail of constructs that have no faithful Obsidian
equivalent (13 dangling block refs, 193 pages with body-level properties).

## Decision

1. One Rust binary, `crates/vault-migrate`, in the server workspace. No LLM,
   no network. Rules are exactly the V2/V3 tables in the governing doc.
2. Modes: `vault-migrate <logseq-graph-dir> --out <vault-dir>` (default,
   creates `<vault-dir>` and never touches the source) and
   `vault-migrate <dir> --in-place` (explicit; refuses to run on a dirty git
   working tree unless `--allow-dirty`).
3. Output includes a starter `.obsidian/` (`app.json` with `newLinkFormat:
   "shortest"`, `attachmentFolderPath: "assets"`; `daily-notes.json` with
   `folder: "journals"`, `format: "YYYY-MM-DD"`; `core-plugins.json`) and a
   `.gitignore` excluding `.obsidian/workspace*.json` and `.obsidian/cache`.
4. Unknown or unconvertible constructs are preserved verbatim and counted in
   `vault-migrate-report.json` (per-rule counts, per-file list of leftovers).
   The binary exits non-zero only on I/O failure, never on leftovers.
5. Idempotent: running on its own output is a byte-identical no-op and the
   report shows zero conversions (`--check` mode exits non-zero if it would
   change anything — the CI hook for the converted repo).
6. `--dry-run` prints the report without writing.

## Consequences

- The owner decides when to apply in place; agents run output-dir mode.
- The report is the evidence artefact for EXP-V04/V05.
- The crate is small (frontmatter emitter, property-block parser, path mapper,
  body rewriters) and unit-tested per rule with fixtures under
  `crates/vault-migrate/tests/fixtures/`.

## Verification

2026-09-02 on the `obsidian` branch: `cargo test -p vault-migrate` — 66 unit
+ 16 integration tests green (per-rule fixtures under
`crates/vault-migrate/tests/fixtures/logseq-mini` against a byte-exact
`expected-vault` golden, two-run byte identity, no-op on own output,
`--check` drift detection, source-graph never modified, `--in-place`
namespace rename). Real runs, output-dir mode only, source graphs
fingerprint-identical before and after:
`mainKnowledgeGraph` → `/home/devuser/workspace/vault` in 2.6 s
(8,655 pages, 8,634 converted; public 8,615, namespace 201, journals 308,
tasks 239, assets 168; leftovers: 14 block-ref files, 6,541 body-property
files, 4 SCHEDULED/DEADLINE journals; one unreadable root-owned tool file
reported); `workingGraph` → `/home/devuser/workspace/vault-working` in
0.65 s. `--check` on both outputs exits 0. Three survey rows in the
governing doc were corrected from the report (no page embeds exist; body
properties are the corpus's inline relation fields, 6,541 files not 193;
one task page is fully fenced). Two defects found by the real in-place run
and the shadow sync, both fixed the same day (67 unit + 16 integration
tests): zero-byte pages/journals refused to complete their rename (12
journals), and the first release wrote the identity path into `title:` on
223 namespace pages — `title` is display-only, echoes are now removed on
any rerun (`rules.title_echo_removed`) and `--check` flags them as drift.
Applied in place on the corpus (owner decision: branch-first, then a
history-preserving split into jjohare/visionGraph with `knowledge/` and
`working/` vault roots; the logseq `obsidian` branch is the archived
converted source). `activation_status: live` once visionGraph is the
configured `GITHUB_REPO`.

## Closeout extension — 2026-09-04

CP-01/02/08. Owner remains jjohare with vault/data maintainers. Current suite: 70 unit and 16 integration tests pass. Additional actual-CLI output-directory fixtures accept colliding legacy/folder paths and retain only one output body, while preserving both source files. Implementation is partial against complete content preservation. Historical activation evidence is retained, not repeated on the real corpus.

--dry-run combined with explicit --report writes that report, though it creates no vault output. This is narrower than the unconditional no-write decision. The planner's claimed-path set only protects starter config; it does not reject duplicate page destinations.

**Acceptance condition:** Reject or explicitly resolve every destination collision before writing; account for every source page/asset and validate consumer inclusion/identity after conversion. Cover mixed namespace/folder layouts, journal collisions, case/normalisation, existing destinations, source/output aliases and interrupted writes. Define report side effects in dry-run/check modes and test recovery before in-place promotion. Reopen on path mapping, body/frontmatter conversion, write planning or consumer format changes. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/authored-vault-transition.md#converter-collision-and-dry-run-boundaries), [reproducer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/vault-converter-probe.py) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/vault-converter-probe.json). No real corpus or in-place operation ran.

## Acceptance progress — 2026-09-05

**Implemented.** `crates/vault-migrate/`. All three acceptance items that do not
need the real corpus are closed.

1. *Destination collisions rejected or explicitly resolved before writing.* The
   reproduced defect — colliding legacy/folder paths were accepted, both source
   files preserved but only one output body retained — is closed.
   `resolve_collisions` groups the whole action plan by destination **before any
   write**. `CollisionPolicy::Fail` (the default) aborts the run naming every
   colliding destination and its sources, because keeping one body and
   discarding the other is data loss only the operator can adjudicate;
   `CollisionPolicy::Suffix` (`--on-collision suffix`) keeps the first source at
   the natural path and gives the rest a deterministic ` (2)`, ` (3)` … suffix.
   Either way the collision is recorded in the report as
   `report::Collision { destination, sources, resolution }`.
2. *Report side effects defined in dry-run/check modes.* Stated in the CLI
   long-help, the library docs and the artefact itself: `--dry-run` and
   `--check` produce **no vault output**; the single permitted side effect is
   the JSON report, and only when `--report <PATH>` asks for it (without it,
   `--dry-run` prints to stdout). The report records this in
   `report_side_effects`.
3. *Interrupted writes.* `write_atomically` / `copy_atomically` stage into a
   sibling temporary file and rename, so a killed run never leaves a truncated
   page that a later `--check` would read as valid; the temporary is removed on
   any failure.

**Tests.** `cargo test -p vault-migrate` — 70 unit + 28 integration passed,
0 failed (12 new integration cases): collision rejected before any write with
the message naming both sources and the resolution flag; suffix policy
preserving every body; suffix determinism across runs; a three-way collision
getting distinct suffixes; mixed namespace/folder layouts that do *not* collide
converting normally; journal collisions (`2026_01_02.md` vs `2026-01-02.md`);
`--check` surfacing collisions; dry-run producing no vault output; a refused run
leaving the source graph byte-identical; a truncated destination repaired by the
next run with no staging file left behind; `--check` seeing a truncated
destination as drift; and case-differing names handled on either filesystem.

**Receipts.** `docs/estate-closeout/2026-09-05/adr-2042-vault-migrate.txt`.

**Remains open.** No real corpus or in-place operation ran. Accounting for every
source page/asset and validating consumer inclusion/identity after conversion is
not done, and recovery before in-place promotion is untested against a real
graph.

## Disposition — 2026-10-02

- **Suitability:** discordant
- **Priority:** withdrawn
- **Why:** The claim "vault-migrate is the sole converter" no longer holds. `crates/vault-migrate` was deleted in `f9720fbcb` and replaced by `vault migrate` in `crates/vault` (ADR-2113 "Follow-on"; ADR-2112 §"Supersession"). That converter was itself retired by ADR-2117 once the corpus was converted. `crates/` at `95e98ab12` holds no `vault-migrate`. TODO-unified row N-1 confirms that no rerun of conversion remains.
- **Next:** None. `decision_status` set to `superseded` with `superseded_by: [ADR-2113]`, the record that took over the converter role, and ADR-2113 now lists `supersedes: [ADR-2042]`. ADR-2117 amends ADR-2113 and is not a direct successor. The validator requires a `verified_commit`, so it is stamped `95e98ab12`. The other status fields are unchanged.

## Re-verification — 2026-10-03 at fdcbc9120fda25fd93fdaee744d68d2c00713d6b

`1d3e14a30` and `fdcbc9120` change `Cargo.toml` (the solid-pod-rs pin, feature `mrc20`, a `[patch.crates-io]` for `nostr-bbs-core`; ADR-2111, S4 amendment). None of it concerns the converter this superseded record describes, and `crates/vault-migrate` and `docs/VAULT-corpus-format.md` are untouched. Nothing to re-decide.

## Re-verification — 2026-10-03 at 780eb3edb788c9cb568d5756689a3c8455db79b7

`1e55daebb` removes the `nostr-bbs-core` `[patch.crates-io]` from `Cargo.toml`, which the 2026-10-03 note above covered. It does not concern this superseded converter, and `docs/VAULT-corpus-format.md` is untouched. Nothing to re-decide.

## Re-verification — 2026-10-07 at ed5644d03 (live memory cloud, ADR-2133)

**Governed change:** `Cargo.toml` adds the workspace member `crates/visionclaw-memory-cloud` (pure logic, no server-layer dependency), root dependencies `tokio-postgres 0.7.18`, `deadpool-postgres 0.14.2` and the new crate, and a `[profile.dev.package.visionclaw-memory-cloud] opt-level = 3` override. Line citations into `Cargo.toml` after line 15 shift by +1, after line 128 by +8 and after line 310 by +14. **Decision unaffected.** The vault and its migrate converter are untouched. `verified_commit` moved to `ed5644d03`. Source reading of the diff (`git diff 20499efc6..ed5644d03` on the governed paths) plus `cargo check --lib --bins` and `cargo test --lib -- auth rbac memory_cloud` (62 + 5 pass) at the landing commit.

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `Cargo.toml`: adds `subtle = "2.6.1"` as a direct dependency for the constant-time `X-Agent-Key` comparison (`utils::agent_key`).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 adds the path dependency `visionclaw-tri-layout` to the root `Cargo.toml`. The vault converter and its crates are untouched. Decision holds. Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Amendment — 2026-10-19

Re-verified at b4a175412. Decision 1 ("one Rust binary, `crates/vault-migrate`") is no longer true and the record is superseded by ADR-2113: `crates/vault-migrate` was deleted in `f9720fbcb`, `crates/` now holds `vault` and `vault-core`, and the root `Cargo.toml` workspace lists `crates/vault-core` and `crates/vault` (`Cargo.toml:14-15`), with no `vault-migrate` member or dependency. The one-shot converter that replaced it (`vault migrate`) was itself retired by ADR-2117 (`docs/VAULT-corpus-format.md` §V6). The in-place conversion this record gated is finished (TODO-unified N-1), so its modes, report schema and idempotence guarantees have no live code to verify. Governing doc `docs/VAULT-corpus-format.md` already records the deletion (line 108) and §V6; no further edit was needed. Only comment-level references to `vault-migrate` remain (`src/services/parsers/knowledge_graph_parser.rs:212`, `:457`; `crates/vault/src/bodies.rs:915`; `crates/vault/src/build/attribution.rs:146`). Test counts above are historical.

## Re-checked at 8e380aad3 (2026-10-20)

Governed changes since 2107637d6: `Cargo.toml` solid-pod-rs bump (db7ea58de) and `docs/VAULT-corpus-format.md` 2.4.0 (Invariant 12, ADR-2147). Neither touches the converter. Superseded status unchanged.

Re-verified 2026-10-30 at c75004696: `Cargo.toml` adds the member and dependency `visionclaw-jev`. This record stays superseded by ADR-2113; `crates/vault-migrate` is still absent and `docs/VAULT-corpus-format.md` is untouched. Nothing to re-decide.

Re-verified 2026-10-30 at 17e3cdda0: `Cargo.toml` changed only in `[profile.dev-runtime]` (ADR-2156); vault-migrate converter wiring unchanged, claim holds.

## Scoped re-verification — 2026-11-01, ADR-2168

This superseded converter decision remains historical. The manifest adds shared checks, and the governing document records their rejection boundary. No migration binary, old authored format or in-place conversion path is restored.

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

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `efbd7f6f0` are additive: `Cargo.toml`: a workspace member and path dependency for `crates/visionclaw-splat`; no profile, feature or other dependency changed. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff efbd7f6f0..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-05 (`dcf38bf50`)

Governed-path change since `5c94c3cbd`: `docs/VAULT-corpus-format.md` (`dcf38bf50`) amends Invariant 3 (an amendment changing a page's resource IRI is refused as `RESOURCE_IMMUTABLE`) and notes that `vault propose` event construction refuses grouped proposals. Neither touches the Logseq-to-Obsidian converter, which this record covers and ADR-2113 supersedes. `crates/vault-migrate` and `Cargo.toml` are unchanged. **Decision unaffected.** Re-run: `git diff 5c94c3cbd..dcf38bf50 -- crates/vault-migrate Cargo.toml docs/VAULT-corpus-format.md`.

Governed-path change since the last stamp (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `docs/VAULT-corpus-format.md` records the one ingest-exclusion rule (`_misc/` ingested; ADR-2114 amendment) and the `RESOURCE_MUTATED` alias of `RESOURCE_IMMUTABLE`. The converter is untouched. **Decision unaffected.** Re-run: `git diff 923feef34..b5200feb4 -- <verified_paths>`.


## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. Only Cargo dependency version requirements changed: nostr-bbs-core beta.19 and Solid alpha.21. The retired converter, workspace membership and corpus-format document are unchanged. ADR-2113 remains the successor; this source check does not reactivate the superseded converter or repeat its historical migration receipts.


## Scoped source review — 2026-11-15

Reviewed the governed-path delta through `d1d3fa0d5a70ecf366ccbce6681944a4cce5988d`. `Cargo.toml` (`ea7de1fb5`, VisionClaw #43) moves the four solid-pod-rs crates from 0.5.0-alpha.21 to alpha.22; the lock also moves `rustix` 1.0.8 to 1.1.6 (RUSTSEC-2026-0486) with `libc` and `linux-raw-sys`. No workspace member, feature or patch changes. Nothing concerns the converter; `crates/vault-migrate` and `docs/VAULT-corpus-format.md` are unchanged. Superseded status unchanged.

## Re-verification — 2026-11-16 (visionclaw-backup workspace member)

Governed-path change: `Cargo.toml` adds the workspace member `crates/visionclaw-backup`
and `Cargo.lock` gains its package entry (it reuses oxigraph 0.4.11 and rusqlite 0.31.0
already locked; rusqlite gains the `backup` feature). The converter record is unaffected. No decision in this record
changes. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `Cargo.toml` gains the path dependency `visionclaw-backup = { path = "crates/visionclaw-backup" }` and a comment line (two lines, after the `visionclaw-ontology` entry); `Cargo.lock` gains one dependency line for the root package and no registry package. Line numbers after `:57` of `Cargo.toml` move down by two. The retired converter, workspace membership of `vault` and `vault-core`, and `docs/VAULT-corpus-format.md` are unchanged; the record stays superseded by ADR-2113. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Amendment — 2026-11-20

Re-verified 2026-11-20 at b188b0397: `git diff 5db8ccf30..b188b0397 -- Cargo.toml` is two lines, `rusqlite` 0.31 to 0.43 and `tokio-rusqlite` 0.5 to 0.10 (RUSTSEC-2026-0459). The converter this record decides does not use either crate; the 2026-11-16 note's "it reuses oxigraph 0.4.11 and rusqlite 0.31.0" was true of `Cargo.lock` at its date and is now `rusqlite 0.43.0`. Decision holds.

## Re-verification — 2026-11-25 (stale on main, cleared)

Re-verified at `66326c866` (`git diff b188b0397..66326c866` over the governed paths). Governed changes since `b188b0397`: `Cargo.toml` (dependency bumps (`validator` 0.20, `utoipa` 6, `utoipa-swagger-ui` 10, `lru` 0.16.3, the four `solid-pod-rs` crates to 0.5.0-alpha.26, `horned-functional` removed), `shared-corpus-layout` in the default features, and the workspace members listed there.) and `docs/VAULT-corpus-format.md` (3.0 to 3.1.1: the vocabulary 3 headers, the visibility rule, ADR-2221). None concerns the converter: `crates/vault-migrate` is still absent (`ls` fails) and this record stays superseded by ADR-2113.

## Re-verification — 2026-12-20 (`94038d579`)

Governed change in `a33927b16..94038d579` is the golden-thread branch `fix/golden-thread-2026-12-20` (estate audit 2026-12-20): `Cargo.toml` bumps `nostr-bbs-core` from 1.0.0-beta.19 to 1.0.0-beta.23 (`Cargo.lock` changes that crate only). Oxigraph, SQLite and the persistence features are untouched. The decision holds. This record is superseded; the stamp only clears the index.

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `Cargo.toml` adds a direct `nostr = 0.43.1` dependency (default features off; `std`, `nip44`, `nip46`) to switch on NIP-46 in the version `nostr-sdk` 0.43 already locks; `Cargo.lock` gains only an edge from `nostr` 0.43.1 to the already-present `aes`. The converter is untouched. The decision holds.

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`, estate audit wave 2, w9):

- `docs/VAULT-corpus-format.md` (`edeb918ea`): one sentence corrected; it said `working/` is never published, beside the vocabulary-3 rule that publishes a working page with `visibility: public`. The text now states that rule. (`82b82f2bb` also moved `vault_core::frontmatter::split` onto ontomark-parse's identical fence rule.)

The decision holds.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `4c284ab5f..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `docs/VAULT-corpus-format.md` 3.1.2 names `vault apply` and `vault verify` among the readers and writers; the format did not change.

The migration rules are untouched. The decision holds.

## Re-verification — 2026-12-22 (`2eceab354`)

Governed change in `f812a8301..2eceab354` (branch `feat/visibility-conformance-2026-12-21`, w45): `Cargo.toml` names `async-wsocket` and `tokio-tungstenite` 0.26 as direct dependencies of the server, for the headset relay connection (ADR-2233). Both were already locked through `nostr-sdk`, so no crate or version is new. **The decision holds.**

## Archived — 2026-12-21

Superseded by ADR-2113; `crates/vault-migrate` is deleted and the conversion is done. The truth now lives in: [ADR-2113](../../adr/ADR-2113-crates-vault-is-the-single-corpus-parser-and-build.md). The text above is unchanged. This is the coordinator's recommendation, applied under the owner's general instruction; the owner may reverse it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21` (w42), from `57e2960d6`: `docs/VAULT-corpus-format.md` (`6cca64519`) now describes vocabulary 3 only (version 4.0.0). The converter is not touched.

**The decision holds.** Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`3c649bac5`)

Governed-path change on branch `fix/vault-apply-fitness-2026-12-21` (`57e2960d6` … `3c649bac5`): `Cargo.toml` adds a direct `rustix = "1.1"` (feature `fs`) dependency, already in the lock file through other crates, for the page exchange of `vault apply`. The converter is untouched; this record stays superseded. **The decision holds.** Checked by reading the diff; `cargo test -p vault -p vault-core` (default features: every unit and integration test, and the 42 doc tests, passed), `cargo test -p vault --features apply` (all passed, 21 of 21 against the built binary) and the server library tests (2180 passed; the 35 failures are the GPU modules': 32 in `utils::unified_gpu_compute`, 3 in `actors::gpu`).
