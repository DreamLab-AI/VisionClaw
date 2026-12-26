---
id: ADR-2221
title: The vault readers accept vocabulary 3 headers beside vocabulary 2, through one shared reading
date: 2026-11-25
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 4f0f2d92a7e5e87e69e95ff4fddbcb4d982433e4
verified_paths: [crates/vault-core/src/promotion.rs, crates/vault-core/src/visibility.rs, crates/vault-core/src/page.rs, crates/vault-core/tests/ontomark_adversarial.rs, crates/vault-core/tests/visibility_rule.rs, crates/vault/src/projection.rs, crates/vault/src/build/publish.rs, crates/vault-core/src/roster.rs, crates/vault-core/src/lifecycle.rs, crates/vault-core/src/principal.rs, crates/vault-core/tests/ontomark_v3_parity.rs, crates/visionclaw-domain/tests/ontomark_v3_parity.rs, crates/vault/tests/journal_source_target.rs, crates/vault-core/src/vocabulary.rs, crates/vault-core/src/okf.rs, crates/vault/tests/vocabulary_2_refused.rs]
owner: jjohare
review_trigger: a vocabulary version after 3, or the corpus sync being taught to honour authored clocks
repo: visionclaw
domain: VAULT-corpus-format
lineage: visionGraph ADR-VG-010 (time, supersession, typed sources, memory kinds), ADR-VG-011 (stamps name a principal key and the instrument), ADR-VG-012 (identity and visibility), ADR-VG-013 (review lifecycle); VisionClaw ADR-2113 (one parser), ADR-2112 (frontmatter-only), VisionFlow ADR-2022 (corpus history); estate plan of 2026-11-25
---

# ADR-2221 — The vault readers accept vocabulary 3 headers beside vocabulary 2, through one shared reading

## Context

visionGraph's vocabulary 3 is decided and being rolled out (ontomark's reader shipped in 0.10.0; the corpus is still vocabulary 2). It changes what a page header says: `visibility` replaces `public` on working pages, `generated.by` becomes a `did:nostr:` principal with the instrument in `via`, `sources` gain `rel`, `locator` and pins, and working pages gain `Brief`, `Proposal`, `Belief` and `Procedure` with a per-type `status`. VisionClaw reads headers in three places that did not share code: the domain parser (`PageMeta`, the sync and KG gate), `vault-core` (`Page`, `OkfBlock`, the `vault` CLI and build) and the publication census. By reading the code, and by tests that failed on the old code, a v3 header was mis-read, not rejected: a working page that lost `public` fell out of the graph (ontomark 0.9.0 measured 171 public working pages become 170 on that mistake; the same follows here because the gate read only `public`), a `did:nostr:` stamp was dropped without a word (`Stamp::from_yaml` returned `None`), and a human's `verified` entry lost its weight (`is_human_verified` is a prefix test). The old VisionClaw code was not run against a migrated copy.

## Decision

1. **One reading, in `vault-core`.** `visibility`, the stamp and actor grammar, the principal roster, per-type status and current recall live in `vault_core::{visibility, okf, principal, roster, lifecycle}`. `visionclaw-domain` depends on `vault-core` and calls them; the census in `vault` does too. There is no second parser to drift.
2. **Which key publishes a page is decided by the vault and the vocabulary version, as ontomark decides it.** `visibility` is honoured **only** for a working page whose vault vocabulary declares version 3 or later (`Rules::Visibility`); every other page (every knowledge page at any version, every page under vocabulary 2, a source with no vocabulary) is public by `public: true` alone and `visibility` is ignored (`Rules::PublicFlag`). Every reader takes the `Rules`; there is no context-free reading, and the compiler lists the callers. Under `Rules::Visibility` the answer fails closed: `visibility: public` that `public: false` contradicts is **not public** and is reported as `Problem::Conflict`, `public: true` with `visibility: shared` or `private` is not public (conflict), an unknown `visibility` is not public, and `public: true` with no `visibility` is not public (an unmigrated page; ontomark flags the missing key). The census refuses to build over a conflict. A re-rendered page writes each key as authored and never derives one from the other: a migrated page gains no `public`, a v2 page renders as before, a conflicting page keeps both keys (an earlier version of this record said visibility decides and dropped `public` on re-render; both were wrong). The version reaches the readers from the vault's own `ontology/vocabulary.yaml`: the sync takes it from the corpus source's vocabulary and **stops if that vocabulary exists and will not load** (it never guesses a version); `vault build` and `vault validate` use the vocabulary they were given; the vault kind is the vault directory (`working/`), and for a repo path only a path under `working/` is a working page.
3. **Stamps name a principal through the roster.** `did:nostr:<64 lowercase hex>` is an `Actor` beside `human:<npub>`; `via` is kept; `human:<npub>`, a `did:nostr:` key and an `also` key resolve to one canonical principal. Human certification follows the roster: a `human:` actor is human, a `did:nostr:` actor only if the roster resolves it to `kind: human`, so Fungible Token keeps its human `verified` after its stamp is rewritten. This reaches the promotion state machine too (`PromotionState::of_with`, `promotion::apply_with`): a human's `did:nostr:` approval is accepted, an organisation's is refused; the roster-less `of` and `apply` keep the vocabulary 2 rule. bech32 is the maintained `bech32` crate, pinned `=0.11.1` (the release ontomark pins), checked against the NIP-19 vector and the seven published npub/hex pairs.
4. **Nothing is dropped silently.** An unreadable `generated`, `verified` or `sources` value is listed (`OkfBlock::problems`, `PageMeta::stamp_problems`) and reported by `vault validate` as `INVALID_STAMP` (warning under vocabulary 2, error under 3); a re-render writes it back as authored. Typed sources keep `rel`, `at`, `locator`, pins and unknown fields; an id-only source is legal.
5. **The new kinds are recognised.** The vocabulary loader reads the vocabulary 3 `working_types` map and `working_required`, `valid-from`, `valid-to`, `supersedes`, `superseded-by` and `statements` are known keys from version 3, and `vault validate` checks `status` per type (memory kinds take `draft`, `approved`, `superseded`, `invalidated`, `archived`; a vocabulary may declare a set for a type). `lifecycle::is_recallable` is the one recall rule: an `approved` memory kind inside its valid-time window; never a brief, a proposal, or a superseded, invalidated, archived or draft page.
6. **Drift from ontomark fails the build, for the pages the fixture holds.** ontomark's vocabulary 3 fixture vault is vendored byte-for-byte (hash manifest) with VisionClaw's own pages, and `golden.json` holds ontomark's answers for every page under **both** vocabulary versions, generated by calling ontomark's predicates. For publication the asserted rule is stronger than equality: VisionClaw must **never read as public a page ontomark keeps private**, for every page under vocabulary 2 and 3 in its own vault; the one page where it reads *less* than ontomark (`working/VcConflictPublic` under 3, the fail-closed conflict) is named in the test. Four knowledge pages that carry `visibility` pin that it is ignored there. The other parity (principal, certification, recall) is asserted equal; one difference is deliberate and named: a `human:<name>` resolves through the roster label, so the page names the same principal before and after its migration. The claim is about the fixture (and a read-only run over the 11,649 real pages with the real vocabulary, version 2, which differs from the pre-branch reader on none), not about every possible page.

## Consequences

- A page answers the same (visibility, principal, human certification) before and after it is migrated. Recall is the one answer that changes by design: the 188 Episodes become `approved` and 109 aggregates become Briefs, so what is recalled changes at the migration, not because a reader differs.
- **Deleted once the vault is fully on vocabulary 3** (a small follow-up, not done here because both forms must read until the migration lands): the `human:` actor and its prefix rule (`Actor::Human`, `Actor::is_human`, `OkfBlock::is_human_verified`, the `human:<name>` label route in `Roster::resolve`, and the named exception in the parity test); the roster's vocabulary 2 `generators` section and `GeneratorFacts`; the vocabulary 2 list form of `working_types`; the `INVALID_STAMP` warning branch and the `is_v3()` severity and status branches in `vault validate`; the `Status` enum's role for working pages; and, for working pages, the `public:` reading under `Rules::Visibility` (the conflict and `public`-without-`visibility` cases). Knowledge pages keep `public: true` under vocabulary 3, which is why `visibility::read` already takes `Rules` and stays.
- **Known limits, stated.** (a) The flat legacy fallback (`FileService` and the markdown-mirror page handler) has no vault layout and no vocabulary, so it reads `public: true` alone: it never publishes on `visibility`, but a v3 working page that still says `public: true` beside a non-public `visibility` would be admitted there, where ontomark would keep it private. The corpus sync, which has both, applies the vocabulary 3 rule. (b) `public: true` with no `visibility` under vocabulary 3 is not public here and ontomark does not publish it either; it is not reported as a `Problem`. (c) **Roster, stamps and the class-marker label (review V5, V6, V7), done.** A roster file that exists but will not parse is an error (`Roster::load`; `vault validate`, `gate` and `build` stop on it), never an empty roster; a file that does not exist is an empty roster, so no `did:nostr:` key resolves and none certifies. The corpus sync does not read the roster, so there is nothing to stop there. Under vocabulary 3 the `human:<anything>` spelling certifies nobody (`Roster::under_vocabulary`, applied by `validate_with`) and `validate` reports it as an `INVALID_STAMP` error (ruling 2); under vocabulary 2 the prefix rule stands. A `verified` stamp certifies only with an RFC 3339 `at` (milliseconds allowed, as the corpus writes them). `npub_to_hex` refuses a Bech32m checksum: the `bech32` crate's `decode` accepts both, so the checksum is checked explicitly (test `a_bech32m_checksum_is_refused`). `public_declared_false` feeds only `inclusion_reason`, a label, never the gate; a migrated `visibility: shared|private` page with a class marker keeps the ADR-2014 answers (graph-included, not publishable, "despite public false"), pinned by a test. The disagreement this paragraph once pinned (`knowledge/VcVerifiedNpub`) is closed: ontomark v0.10.0 agrees, see the re-vendoring note below.
- **Roster rule: only a principal's own keys carry its kind (review V4, fixed).** A key is human only if the roster lists it as a principal of `kind: human`: its canonical `did` or a key under its `also`. A generator (swarm, process, instrument) filed under or attributed to a principal resolves to that principal for attribution, but keeps its own kind and is **never** human, whatever principal it acts for and even if it states `kind: human`; a generator that states no kind is not human. So a page `verified` only by a swarm key is not certified, and the promotion state machine and every approver check (they all go through `Roster::is_human`) refuse it; the operator's canonical key and `also` keys, Fungible Token's included, still certify. Tests: `a_page_verified_only_by_a_swarm_key_is_not_certified`, `a_generator_filed_under_a_principal_acts_for_it_but_is_never_human`. The ontomark fixture holds no generator, so the vendored `golden.json` is unaffected; ontomark v0.10.0 applies the same rule under vocabulary 3 (its B1), so the two tools now agree on that case. **Trust boundary kept:** whoever can commit `ontology/attribution.yaml` decides who is human (they can mark any DID `kind: human` or list it under `also`); that is no more than vault write access already grants, because stamps are `asserted`, not signed. Owner review of that file remains advisable (the implementer's suggestion).
- `visionclaw-domain` now depends on `vault-core` (and so on `ontomark-parse`, `rdfs-certificate` and `bech32`): the cost of one reading.
- **Not done here.** The corpus sync does not yet honour authored clocks (a page that says `corrected`, `withdrawn` or `world-changed`); see the scope below. Replacing `vault-core`'s header code with ontomark's parser needs a released, light crate; today nothing of the kind is published (visionGraph's v3 reader is unreleased and lives in `ontomark-compile`, which brings the reasoner and takes ontomark's own `Page` types).
- The root crate type-checks with the feature set the temporal work used (see Verification); its test targets cannot be compiled in this container.

## Scope: the corpus sync honouring authored clocks (planned ADR-2022 P2 amendment; not implemented)

The sync (`corpus_history::plan_history`) closes every open version whose triple has left the public projection, with a valid-time closure at the sync instant. Authored clocks would add, per page: `corrected` or `withdrawn` produces a recorded-time closure through `build_correction`; `world-changed` or a deprecated-but-public page's `valid-to` produces a valid-time closure at that `valid-to`; knowledge `merged` and `renamed` close nothing. It needs the page header to reach the planner (today `public_subgraph` sees only node metadata), a `(page, version)` link, and tests on the vector cases; the design, files and risks are in the delivery report and are to be written into ADR-2022's amendment when the work is scheduled.

## Verification

At `bb686f270`: `cargo test -p vault-core -p visionclaw-domain -p vault`: 1,034 passed, 0 failed, 22 ignored; `cargo test -p visionclaw-adapters`: 160 passed, 0 failed, 2 ignored; `cargo fmt --all --check` clean; `cargo clippy --all-targets` on the four crates reports no warning in a file this branch touched (one earlier warning remains in `visionclaw-domain/src/weighting.rs`). The root crate type-checks (`cargo check --lib --no-default-features --features ontology,dev-auth,persistence-oxigraph,solid-pod-embed`, `CUDA_ARCH=86`, with `agentbox/schema/federation-kinds.json` copied in for the check and removed); its **test targets could not be compiled in this container, so the edited root tests (`tests/vault_gate_test.rs`, the unit tests in `github_sync_service.rs`, `decision_elevation.rs`, `ontology_mutation_service.rs`, `elevation_actor.rs`) were read, not run**. The parity run over the real corpus (11,649 pages, real vocabulary version 2, the code before the branch against this code) shows 0 differences in publication (9,766 public both) and in the KG gate; the before/after-migration trial of the earlier delivery was not repeated after the fix. Source and test only: nothing deployed, no store touched.

## Re-vendoring — 2026-11-25

The fixture is re-vendored from ontomark `79ffafb` (release/v3): 36 upstream files (three pages added: `SwarmVerified` not certified, `OperatorVerified` certified, `EmptyStamp`; `attribution.yaml` gained a generator filed under the operator) and `golden.json` is regenerated from that checkout with the oracle: no earlier entry changed, so the swarm rule agrees with ontomark's fix. Two disagreements remain and are named in the parity test: `working/VcConflictPublic` under 3 (VisionClaw fails closed) and `knowledge/VcVerifiedNpub` (ontomark still certifies a `human:` stamp under 3; VisionClaw does not).

## Re-vendoring at ontomark v0.10.0 — 2026-11-25

The fixture is re-vendored from ontomark tag `v0.10.0` (`fa173a183e65a29944becb6eb4d55b52b9ba6b06`), `crates/ontomark-cli/tests/vocab-v3-vault`: 39 upstream files, three added (`knowledge/HumanPrefixVerified`, `working/JournalProposal`, `working/journals/2026-11-25`), no earlier file changed, `UPSTREAM.sha256` regenerated. `golden.json` is regenerated by the oracle harness built against that checkout, whose `human_certified` line now calls `OkfBlock::is_human_verified_under(&vocab, …)`: under vocabulary 3 the `human:` spelling no longer certifies there, and `is_human_verified_with` remains the vocabulary 2 reading.

- **One earlier answer changed:** `knowledge/VcVerifiedNpub`, vocabulary 3, `human_certified` true → false. VisionClaw already read it so; the `NOT_CERTIFIED_HERE` exception is **removed**, and `human_certification_matches_ontomark` asserts equality for every page. A new test pins the `human:` spelling certifying under vocabulary 2 only.
- **New pages:** `knowledge/HumanPrefixVerified` (v2 certified, v3 not; VisionClaw agrees on both), `working/JournalProposal` and the journal (keyed `working/2026-11-25`; neither public, principal the operator; agree). Nothing else moved.
- **The only named difference left** is `working/VcConflictPublic` under vocabulary 3, where VisionClaw fails closed (and the principal exception `working/VcHumanName`, which resolves a name through the roster label).
- **What VisionClaw does with a journal as a source target.** ontomark now resolves a journal by page urn or `[[date]]` as a `sources` target (and flags a date nobody holds). VisionClaw has no such notion: it resolves no `sources` target at all (link integrity covers the vocabulary's relation keys only). A journal is `journals/` furniture, read into `Vault::journals`, outside the ontology pages and with no graph node; `JournalProposal` is read as an ordinary working page, its two typed sources kept as written. `vault validate` over the fixture draws no source finding on either page (the proposal's only finding is `MISSING_DOMAIN`). Pinned by `a_journal_is_furniture_and_a_source_citing_it_is_kept_not_resolved` (vault-core) and `journal_source_target` (vault); no exception is claimed. If a resolver is added, those tests change knowingly.
- The oracle's recipe (`ORACLE.md`) uses a placeholder for the ontomark checkout; no machine path is tracked in the fixture.

## Amendment — 2026-12-20: visibility fails closed on every vocabulary, and a held-back folder is never public (`9403971269`)

**Who decided.** This is a recommendation, made on privacy grounds because it can only reduce what is published; the estate's owner has not ruled on it in their own words and may reverse it. It brings VisionClaw to the rule ontomark adopted the same day on the same footing (ontomark ADR-OM-014, "Ruling — 2026-12-20: visibility fails closed"; `decide_public` at ontomark `36f75d8`, `held_back` applied by the projection at `2ed9446`).

**What it amends.** Decision 2's sentence "every other page … is public by `public: true` alone and `visibility` is ignored (`Rules::PublicFlag`)" no longer holds. Since `14ec1ad77`:

- A page is public only if no field and no held-back folder says otherwise, on every vocabulary and every page kind. A `public` that is present and is not the YAML boolean `true` (including a null or a string) vetoes; a `visibility` that is present and is not `public` (including `shared`, `private`, a null or an unknown value) vetoes. Then `Rules::PublicFlag` needs `public: true` and `Rules::Visibility` needs `visibility: public`, as before.
- `Rules::HeldBack` is new: a page in a `misc` or `_misc` folder at any depth (`vault_core::page::is_held_back`, ontomark's `held_back`) is never public. `Rules::for_path` and `Page::is_public` apply it from the page's path, so the corpus sync, the ontology loader, the page API, the vault build's model, graph and staging, and the census all get it without a rule of their own. The vault crate's private copy of the folder list is gone.
- Conflicts and unreadable values are reported under every rule, so the census now refuses a build over a conflict under vocabulary 2 and on knowledge pages too. `visibility: shared|private` is an explicit "not public" for the ADR-2014 label under vocabulary 2 as well.
- Known limit (a) in Consequences is closed: the flat fallback still reads `public: true`, but a `visibility` that is not `public` now vetoes there too. Decision 6's "Four knowledge pages that carry `visibility` pin that it is ignored there" is replaced: they pin that it vetoes. `golden.json` is still ontomark v0.10.0's; four more cells where a field says "not public" are listed as fail-closed in both parity tests, and ontomark's current rule agrees with VisionClaw on each.

**Evidence (source and test only; nothing deployed).** `40001e84d` pinned the old rule's three gaps against a transcription of ontomark's (84 held-back cells, 44 where `visibility` was ignored, 8 where an unreadable `public` was ignored, all in the publishing direction). After the change `tests/visibility_rule.rs` requires all 900 cells to equal ontomark's answer, and `tests/ontomark_adversarial.rs` requires VisionClaw's public set to equal `expected/inclusion.json` exactly under vocabulary 3, 2 and none, with no named differences ("Held Scratch" under 3 failed before the fix). `cargo test -p vault-core -p vault -p visionclaw-domain`: every target passes. The root crate's sources changed only in comments and were not built. On visionGraph `origin/main` (`29d6a86dc`, 11,981 pages under `knowledge/` and `working/`, vocabulary 3) the old and new readers agree on every page: 10,071 public under both, 0 changed, no page in a held-back folder, no new problem; VisionClaw tracks no vault of its own beyond test fixtures.

## Re-verification — 2026-12-21 (`4c284ab5f`)

Governed change in `11043e11f..4c284ab5f` (branch `fix/golden-thread-2026-12-20`):

- `crates/vault-core/tests/ontomark_v3_parity.rs` (`3e83d820f`): a test names the ontomark release (`v0.10.0`, `fa173a1`) and the SHA-256 of `golden.json`, matching a new line in the fixture's upstream record, so a regeneration is a visible diff. `82b82f2bb` moved `vault_core::frontmatter::split` onto ontomark-parse (same rule; the only difference, the body line of an empty body after a closing fence with no newline, now follows ontomark).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`1d2f92230`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`1d2f92230`): `crates/vault-core/tests/ontomark_adversarial.rs` gains one test, `a_promotion_does_not_change_what_is_published`: every page of the vendored bundle, promoted by a governed `vault apply` (ADR-2234), is public exactly when the bundle's contract says, under vocabularies 3, 2 and none. The bundle and the existing comparison are unchanged. **The decision holds.** `cargo test -p vault-core --test ontomark_adversarial`: 3 passed.

## Re-verification — 2026-12-21 (`90bac7b14`)

Governed-path change on branch `fix/golden-thread-2026-12-20` (`9d077bfd0` … `90bac7b14`; an independent review's conditions): `crates/vault-core/src/page.rs` adds `page_rel_path` and `is_valid_page_filename` (names only; reading pages is unchanged), and `crates/vault-core/tests/ontomark_adversarial.rs` binds its proposal to its base page for the new `vault apply` rule. Vocabulary-2 and vocabulary-3 headers are read as before. **The decision holds.** Checked by reading the diff; `cargo test --no-fail-fast -p vault-core -p vault -p visionclaw-domain` (1092 passed, 0 failed) and `cargo test -p vault --features apply` (all passed) at `90bac7b14`, and the library tests (2174 passed; the 35 failures are the GPU modules', the same set by name as at `23a0e07b2`).

## Re-verification — 2026-12-22 (`9f92ab6b5`)

Governed change in `57e2960d6..9f92ab6b5` (branch `feat/visibility-conformance-2026-12-21`): `vault-core`'s visibility rule is held to ontomark's own table, `conformance/visibility/cases.json`, vendored by hash (`crates/vault-core/tests/fixtures/ontomark-visibility`).

At `57e2960d6`, 7 of its 38 cases read public here and are held back by ontomark. All seven were wrong here:

- a tagged value (`public: !!bool true`, `visibility: !!str public`): the YAML mapping no longer shows the tag. `visibility::source_is_public` now asks ontomark-parse's reading of the text too, and both must say public;
- a page under `journals/`, `templates/`, `assets/` or `bases/` at the vault root, or in a dot folder: only `misc` and `_misc` were checked. `page::is_publishable_path` is the whole path rule.

Beyond the table, 200,000 generated pages were compared with ontomark's compiler under vocabularies 3, 2 and none (600,000 answers per reader): the page build published what ontomark holds back 44,826 times before and 0 times after; the domain reader 50,894 times before and 0 after. The domain reader still holds back a public page that begins with a byte-order mark (6,312 answers), because it sees no header there. 600 of the pages are committed with ontomark's answers and the recipe (`ORACLE.md`).

**The decision holds**; decision 2 (which key publishes a page) is unchanged.

## Note — 2026-12-22: the byte-order-mark difference

**Known difference, accepted.** The domain reader (`visionclaw-domain`) holds back a page that begins with a byte-order mark even when ontomark publishes it, because it sees no header there. The page build agrees with ontomark. The difference is in the safe direction: a public page can be missing from the graph, and no held-back page is shown. It stays as it is; saving the page without the mark removes it. It is recorded with the generated pages too (`crates/vault-core/tests/fixtures/ontomark-visibility/ORACLE.md`).

## Amendment — 2026-12-22: VisionClaw reads vocabulary 3 only (`a12e720ee`)

**The follow-up in Consequences is done.** The corpus is on vocabulary 3, so the vocabulary 2 reading paths are removed. This replaces Decision 1's title claim ("beside vocabulary 2"), the vocabulary 2 halves of Decisions 2, 3, 4 and 6, and the "Deleted once the vault is fully on vocabulary 3" list.

**What still produced vocabulary 2 data (read-only survey, 2026-12-21).** visionGraph `origin/main` (`29d6a86dc`) declares version 3: on the knowledge pages every `generated.by` is a `did:nostr:` key; on the working files that have headers it is too, and each has `visibility` and none `public`; no `human:` stamp in either vault. No `human:` value is in the SQLite stores under this repository's `data/`. A deployed instance's stores were not reachable and were not read. One local, unmerged visionGraph branch of October, `resume/prep-ngg1`, is still vocabulary 1 (it has `human:` stamps); it must be migrated before it is used. nostr-rust-forum's promotion guide and end-to-end script describe a `verified` entry `by: human:<npub>`; on this corpus that was already an `INVALID_STAMP` error.

**What the readers do now.**

- `Vocabulary::from_yaml_str` refuses a version below 3 (`vocabulary::MIN_VERSION`) before it reads anything else, with a message that names `ontomark migrate m0002-vocabulary-v3`. The `vault` commands, the build, the ontology loader and the corpus sync all load through it, so each stops.
- An actor spelt `human:…` does not parse. The stamp is listed in `problems`, `vault validate` reports it as an `INVALID_STAMP` error, and it certifies nobody. `INVALID_STAMP` and `INVALID_SOURCE` are always errors.
- `Actor::Human`, `Actor::is_human`, the roster-less `is_human_verified`, `PromotionState::of` and `promotion::apply`, `Roster::under_vocabulary`, the `human:<name>` label route, the list form of `working_types`, the npub conversions and the `bech32` dependency are gone. The roster-taking functions carry the plain names.
- `visibility::Rules` is chosen by the vault and by whether there is a vocabulary at all, not by a version number. A source with no vocabulary still publishes by `public: true` alone, as in ontomark.

**Two items on the old list are kept, because they are not vocabulary 2.** The roster's `generators:` section is live in the corpus (7 entries beside `principals:`). The `public` veto on a working page is the fail-closed rule of the 2026-12-20 amendment.

**Parity with ontomark.** The vendored fixture and `golden.json` are unchanged. Its `v2` publication column is compared with VisionClaw's no-vocabulary reading, which follows the same rule. Five fixture pages carry a `human:` stamp; ontomark still parses that spelling, because its migration must, and VisionClaw does not. They are named in both parity tests (`RETIRED_SPELLING`), and a test requires the list to be exact.

**A vocabulary 2 path the list missed.** The published review counts (`review_binding`, `reviewBinding`) counted a `verified` entry only when its key began `human:`, so every `did:nostr:` review was published as no review. They now follow the roster, as certification does (`1b98e6c6b`), through a hook ontomark-parse added in 0.1.5.

**Evidence (source and test only; nothing deployed).** `crates/vault/tests/vocabulary_2_refused.rs` failed on the code before (`vault validate` accepted a version 1 vocabulary) and passes now. Library tests at the code tip, with 8 test threads: 2174 passed, 36 failed, each of which also fails by name on `57e2960d6` (35 need a CUDA device; `a_directory_that_is_not_a_repository_is_an_error_not_a_guess` fails only where the temporary directory is inside a git tree). The five two-process tests were run alone in the library's own binary three times: 5 passed each time. `cargo test -p vault-core -p vault -p visionclaw-domain`: 1084 passed, 0 failed, 22 ignored (1092 before the vocabulary 2 tests went); `cargo test -p vault --features apply`: 418 passed. `rbac_audit_http_test`, `rbac_concurrent_mutation_http_test`, `unsigned_write_paths_auth`, `adr142_rbac_gate`, `corpus_local_sync`, `relation_edges_golden`, `vault_gate_test` and `wss_layout_write_roles`: all pass. Clippy reports nothing in the lines changed.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `a12e720ee..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `crates/vault-core/src/page.rs`: the whole path rule for publication (`is_publishable_path`), and review counts that follow the roster.
- `crates/vault-core/src/visibility.rs`: the tag-aware reading and the whole path rule of one branch, joined to the vocabulary-3-only rules of the other. `Rules::strictest_for_path` serves the mirror, which has no vocabulary. The answers on ontomark's 600 generated pages are the same before and after the join.
- `crates/vault-core/tests/visibility_rule.rs`: the matrix covers vocabulary 3 and no vocabulary.
- `crates/vault/src/projection.rs`: the census counts a page as public only when both readings do, as the build does.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Note — 2026-12-22: the ontomark commits are published

The commits cited above as `2ed9446` and `36f75d8` are part of `8761388` and `86196d8` on ontomark's `main`. The text above is unchanged.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `crates/vault-core/src/page.rs`: formatting only; comments only.
- `crates/vault-core/tests/ontomark_adversarial.rs`: formatting only.
- `crates/vault-core/tests/ontomark_v3_parity.rs`: a citation only.
- `crates/vault-core/tests/visibility_rule.rs`: a citation only.
- `crates/vault/src/build/publish.rs`: formatting only; example names only: one folder and one page now have invented names.
- `crates/visionclaw-domain/tests/ontomark_v3_parity.rs`: a citation only.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

`crates/vault-core/src/roster.rs` gains a digest of the loaded roster. How a roster or a header is read has not changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 19 clauses hold, 2 differ, 0 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

4 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- A generator filed under nobody is human if the roster says so (`roster.rs:251`), although a generator is never to be. (VC-ROSTER-GENERATOR-KIND)
- `vault apply` also asks a separate list of approvers, beside `Roster::is_human`. (VC-ROSTER-GENERATOR-KIND)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- Every reader takes publication, stamps and roster rules from vault-core; visionclaw-domain keeps its own YAML header splitter (`crates/visionclaw-domain/Cargo.toml:22`, `src/vault/mod.rs:666`)
- Working pages under a vocabulary publish by visibility: public; other pages by public: true; an opposing second key vetoes (`crates/vault-core/src/visibility.rs`, `visibility_rule.rs`)
- Pages under misc/_misc, dot folders or top-level journals, templates, assets, bases are never published (`crates/vault-core/src/page.rs:717`)
- The page build refuses a conflicting or invalid visibility header instead of guessing (`crates/vault/src/projection.rs:121-146`)
- The flat markdown mirror admits a file only by the strictest rule for its path (`src/services/file_service.rs:451-456`, `src/handlers/api_handler/files/mod.rs:221`)
- A re-render keeps the authored visibility keys and unreadable stamps, and adds no public key that was not authored (`crates/visionclaw-domain/src/vault/mod.rs`)
- A declared vocabulary below 3 is refused, naming ontomark migrate; the GitHub corpus source loads none, so checks none (`crates/vault-core/src/vocabulary.rs:425`, `crates/vault/src/main.rs:434`)
- A human:<name> actor does not parse; only lower-case 64-hex did:nostr keys, agents and processes do (`crates/vault-core/src/okf.rs:150`)
- A stamp keeps via; a source keeps rel, at, locator and extensions, and may be an id alone (`crates/vault-core/src/okf.rs:241-248`)
- A page is human-verified only if a verified stamp has an RFC 3339 time and a key the roster calls human (`crates/vault-core/src/okf.rs:480-493`)
- A generator filed under or attributed to a principal is never human, even if it states kind: human (`crates/vault-core/src/roster.rs`)
- A listed also key resolves to its principal's canonical key; a broken roster is an error, an absent one is empty (`crates/vault-core/src/roster.rs`)
- Promotion approve and demote need a signer the roster calls human (`crates/vault-core/src/promotion.rs:269-330`)
- vault validate always reports a bad stamp or source as an error and checks status against the page's working type (`crates/vault/src/validate.rs:738-751`)
- Published review counts follow the roster, not a human: prefix (`crates/vault-core/src/page.rs:218-235`, `review_binding.rs`)
- Recall eligibility is decided by lifecycle::is_recallable, which only tests and an example call today (`crates/vault-core/src/lifecycle.rs:123`, `examples/core_census.rs`)
- Vocabulary 2 paths (list working_types, npub conversion, bech32, roster-less certification) are gone (`vocabulary.rs:401-412`, `xr-client/rust/Cargo.toml:52`)
- Fixtures from ontomark are vendored unchanged and disagreements are named; the domain reader holds back pages with a BOM (`golden.json`, `vault-core/tests/ontomark_v3_parity.rs`)
- The corpus sync does not honour authored clocks (declared not done) (by search)

Change of 2026-12-26 (`b4ebfd738`): `page.rs` has a new method, `Page::credentials`, and the staging in `publish.rs` calls it, so a page with a credential in its header is refused as one with it in the body is. Which pages are public (`is_public`, `is_held_back`) and how reviews are counted did not change.

Later on 2026-12-26: The same method now reads the header value by value instead of as re-rendered text (`3efa06635`), so an escaped tab hides nothing. Which pages are public and how reviews are counted were read again: unchanged.

## Decisions and backups, 2026-12-26 at `3adb41e66`

The first point under **Differs** is settled: a generator is never human, filed under nobody included (`Roster::resolve_did`). The rule for one filed under a principal is the same line of code now. The corpus has no such entry today (its one generator that states `human` is filed under a principal), so no page changes. The clauses that rest on `roster.rs` were read again: a principal's own and `also` keys resolve as before, and a broken roster is still an error. They hold. The second point, the separate list of approvers of `vault apply`, stands (VC-ROSTER-GENERATOR-KIND).

The two changes of this day, to `page.rs` and to `roster.rs`, met in a merge. Neither touches the other; `verified_commit` names the merge.

## Vault follow-ups, 2026-12-26 at `e3a1adb8e`

`crates/vault-core/src/roster.rs` gained `Roster::with_human`: a signed change is made again under the roster as it was when a signer has since left it. How a header's actors are read and who counts as human for a new review did not change. The clauses hold, with the points under **Differs**.

## Merged with the small repairs, 2026-12-26 at `4f0f2d92a`

The rule that a generator is never human (`resolve_did`) and `Roster::with_human` met in a merge. A principal's own key is matched before a generator's, so a past signer counted as human stays so while a signed change is made again, also if the roster files that key as a process today. Read in `roster.rs` and in its two callers in `verify.rs`. The clauses hold, with the points under **Differs**.
