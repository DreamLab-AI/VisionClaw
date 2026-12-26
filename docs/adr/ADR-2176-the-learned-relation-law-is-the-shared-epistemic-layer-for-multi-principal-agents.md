---
id: ADR-2176
title: The learned relation law is the shared epistemic layer for multi-principal agents, built into the estate, not beside it
date: 2026-11-05
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
relates: [ADR-2174, ADR-2139, ADR-2157, ADR-2160, ADR-2170, ADR-2022, ADR-2115]
verified_paths: [crates/relational-field/src/lib.rs, crates/relational-field/src/bin/h1.rs, crates/relational-field/results/h1/summary.json, crates/relational-field/Cargo.toml, crates/relational-field/PREREGISTRATION.md, crates/relational-field/PREREGISTRATION-D2.md, src/services/semantic_type_registry.rs, crates/visionclaw-domain/src/utils/visibility_filter.rs, src/handlers/api_handler/graph/mod.rs, docs/DATA-authority-erasure.md]
owner: jjohare
review_trigger: the relational-field learner builds as a library, the Innovate UK competition 2582 outcome is known, or any of the four mission conditions below is met
repo: visionclaw
evidence_class: source
acceptance_boundary: integration requirements I1–I5 met before any Phase 2 work starts; mission conditions M1–M4 each become their own accepted ADR before activation
---

# ADR-2176 — The learned relation law is the shared epistemic layer for multi-principal agents, built into the estate, not beside it

> **Current state, 2026-12-21.** **Requirement M4 has nothing to join.** The trajectory and judgement loop it names ran in Agentbox, which was retired on 19 December 2026; I found no successor. The rest of the proposal does not depend on it. This is a recommendation, applied under the owner's general instruction; the owner may reverse it.

## Context

- ADR-2174 proposes learning a spring law per relation type and proving it offline first. Since then the design has grown, in the Innovate UK bid (competition 2582) and its whitepaper, into accountable federated inference. The spring energy is read as a Gaussian factor graph. Each company keeps its private factors on its own machine and sees "ghosts": the shared layout conditioned on its own evidence. It releases only bounded summaries with fixed public precision and declared noise. Each release is charged in a signed leakage ledger, and a departing company is removed by cheap retraining.
- The draft learner was merged to `main` in `309c03ae2`: `crates/relational-field` (`corpus.rs`, `embed.rs`, `sim.rs`, `split.rs`), its 3 November preregistration and the D2 amendment. At that initial revision it had no `lib.rs` or runner. Main now includes both the library and the scored H1 harness; the November result review below states its limits. Its `Cargo.toml` declares a standalone `[workspace]`, and the root workspace lists its members explicitly, so the main build is unaffected.
- The owner asked whether this work serves the estate's primary mission, agentic collaboration across organisations, or becomes a side project. It serves the mission only if it is built into the estate.
- Facts that bound this decision (verified at `309c03ae2`):
  - The force registry (`src/services/semantic_type_registry.rs`) holds 46 hand-set `register_internal` entries, many of them aliases (`requires` and `ngm:requires`). Its fields are `strength`, `rest_length`, `is_directional` and `force_type`. The learner trains 14 corpus types; `uses`, `supports`, `depends-on`, `part-of`, `implemented-in-layer` and `related-to` have no registry entry.
  - The learner reads the corpus with its own frontmatter parser, beside VisionClaw's existing knowledge-graph parser and corpus history service.
  - Owner-based visibility is enforced on the WebSocket path only (`visibility_filter.rs`). Nothing writes `owner_pubkey`, edges carry no owner, and the REST graph read (`src/handlers/api_handler/graph/mod.rs`) returns every node.
  - Agents appear as activity beams. They cannot propose, highlight or release anything through the graph, and settings changes triggered by voice are global.
  - ADR-2174's context says every edge gets one Hooke spring; the typed registry above is live. That line is stale.

## Decision

This proposed decision would adopt the learned relation law and its federated inference as core estate infrastructure: the shared epistemic layer that agents acting for different principals reason over. Their adoption would require the integration requirements below. Each mission condition gets its own ADR before it is activated.

### Integration requirements (before any Phase 2 work)

- **I1. One workspace.** Once the learner has a `lib.rs` and builds, `crates/relational-field` drops its standalone `[workspace]` table and joins the root workspace members, sharing the main lockfile. Isolation was right for a preregistered experiment; it becomes drift once the code is reused.
- **I2. One corpus parser.** The learner and the planned history extractor use VisionClaw's knowledge-graph parser and corpus history service, extending them where needed (for example, reading the pre-October-2026 property format). No second reader of the corpus is kept.
- **I3. One relation vocabulary.** A versioned mapping table assigns each learned type to registry entries, adds entries for the six learned types with none, and records aliases. The learner writes its output in the shape the registry already reads (`strength` and `rest_length` from the radial terms, through `sim.rs`'s normalisation). The axial terms `μ` and `h` wait for the `ForceChannel` and kernel follow-on that ADR-2174 requires.
- **I4. Established formats for releases and ledger entries.** Releases and ledger entries travel as signed events using the estate's existing Nostr identity and signing crates (ADR-2022). No bespoke envelope or token format is created.
- **I5. ADR-2174 corrected** to describe the live typed registry instead of a single Hooke spring.

### Mission conditions (what "sufficiently developed" means)

- **M1. Agents act through releases under mandate.** An agent proposes, highlights or releases only under a signed mandate scope, and every release it makes is charged in the ledger against its principal. The mandate settles who may act; the ledger records what acting cost the principal in disclosure.
- **M2. Organisation-scoped sessions and real ownership.** Owners are written for nodes and links at creation. Every read path, REST included, filters server-side. Presence rooms are bound to spaces by membership (ADR-2157), and highlights and settings are scoped to the session.
- **M3. The live engine runs the learned law,** so the model agents reason over is the one people see. Ghosts are computed outside the shared simulation and drawn only for their owner; ghost nodes never enter the shared physics, because pinned nodes still exert force.
- **M4. Collaboration improves the law.** Signed accept and reject outcomes on proposals feed back into the law's training, joining the trajectory and judgment loop that agentbox already runs for agent memory.

Without M1 and M2 the work remains a well-tested library; with all four it is the layer the agent mission sits on.

## Consequences

- The library and offline runner now exist. Any reusable integration and history-extractor work must first satisfy I1–I3; the standalone experiment is not evidence that those integration requirements have been met.
- M2 is security work that pays off regardless of the bid: today's REST read returns private nodes to any caller, so it is a prerequisite for any external session on the workspace.
- The Innovate UK bid does not use the agent framing: that competition excludes agent orchestration, so M1–M4 belong to the whitepaper and the Phase 2 roadmap. The bid stays on physics-structured learning.
- Cost: I1–I3 are small (a membership change, a parser decision, a mapping table). M1–M4 are substantial; each is scoped and accepted separately.

## Alternatives considered

- **Keep the learner standalone permanently.** Rejected: two lockfiles, two corpus parsers and two relation vocabularies drift apart, and the learned law could not replace the hand-set table without a migration.
- **Treat the work as a space-sector product only.** Rejected: partner ranking for joint tenders is the first application that proves the mechanism, not its purpose. The release and ledger primitives are general to multi-principal collaboration.
- **Build disclosure accounting into the agent layer directly, without the physical law.** Possible, but it loses the closed-form account of what a release reveals, which comes from the Gaussian reading of the spring energy.

Governed-path change (server consolidation, 2026-11-06, `923feef34..b5200feb4`): `docs/DATA-authority-erasure.md` gains the graph-share ownership row and retention note. Not re-stamped: other governed paths changed before this branch. **Decision unaffected.**

## Amendment — 2026-11-06 (re-verified at `809a859aa`)

Two statements here no longer hold at `809a859aa`: the Context fact "the REST graph read (`src/handlers/api_handler/graph/mod.rs`) returns every node" (true at `309c03ae2`, as stamped) and the Consequences line "today's REST read returns private nodes to any caller". `GET /api/graph/data` takes the caller as `OptionalAuth` (`src/handlers/api_handler/graph/mod.rs:218-221`), and `graph_data_projection` applies the same `visible_subgraph` gate the `/wss` load uses before any other filter (`:304-318`; `crates/visionclaw-domain/src/utils/visibility_filter.rs:171`). The paginated read and refresh take the caller as well (`graph/mod.rs:381-384`, `:486`). Owner-based visibility is therefore no longer WebSocket-only (`dc7fd3858`, `ab05ee9d6`, `5d1d841a1`).

Only M2's "every read path, REST included, filters server-side" clause has progressed, and only on the handlers named above; this note does not claim every read path. The rest of M2 is still open: outside test fixtures, nothing writes node `owner_pubkey` at creation, edges carry no owner, and highlights and settings are not session-scoped. `docs/DATA-authority-erasure.md` gained the graph-share store row in the same range; no claim of this record rests on it. M1, M3, M4 and I1–I5 are unchanged. **Decision unaffected.**

Re-run: `git diff 309c03ae2..809a859aa -- <verified_paths>`. I checked this by reading that diff and the handlers cited; no tests were re-run for this stamp.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `809a859aa`:
- `crates/visionclaw-domain/src/utils/visibility_filter.rs` (`42498d4c0`, `bd170e81a`). The definition scrub also removes Markdown links to hidden pages (`scrub_md_links`, `:336`): a link whose target is a hidden page name, with or without `.md` and a `#heading`. Links to visible pages survive, and external URLs are kept. `visible_subgraph` (`:171`) is otherwise unchanged. This narrows what a caller sees; it never widens it.
- `docs/DATA-authority-erasure.md` (`2ea01f6d8`, `42498d4c0`): the share-store citation is refreshed. The "share is the creator's frozen view" row is closed as accepted (`graph_export_handler.rs:111`, `:217-260`). **Citation drift, reported, not fixed here:** the doc cites `src/app_state.rs:475-482` for the share store. `57ba04beb` added the shared-engine fields after that edit, so the store is now built at `app_state.rs:483-489`.

Nothing in the diff touches the learned relation law, its crates or its integration requirements. **Decision unaffected.** Re-run: `git diff 809a859aa..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/handlers/api_handler/graph/mod.rs`, where `GET /api/graph/data` takes `apply_node_filter` (the stored node filter's opt-in removal, ADR-2192). The visibility gate still runs first. **Decision unaffected.**

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`graph/mod.rs`: `GET /api/graph/data` takes the caller's own `node_filter` snapshot in place of the stored row, and still runs the visibility gate first. **Decision unaffected.**

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The governed preregistration now includes D4 and the original static H1 result. It reports H1 not supported: gates 1, 3 and 5 fail, while 2, 4 and 6 pass. The committed summary agrees with all six numeric comparisons. The result supplies no evidence for activating the shared learned law, and the D2 target-state exposure disclosure must accompany any later D2 result. I1–I4 and M1–M4 retain their separate acceptance requirements. ADR-2174 now records this result and corrects its live-force description (I5). This record remains proposed/none/inactive; no federated inference or live kernel integration was implemented by the offline experiment.

## Re-verification — 2026-11-15

The governing document adds an independent source-review/provenance section. Learned relation laws, qualification rules and epistemic-layer status are unchanged; no review digest is treated as learned evidence or admission authority.

Evidence: `cargo test -p vault-core -p vault --tests` against published
ontomark-parse 0.1.4: 520 passed, 5 existing diagnostics ignored. The source
review contract is recorded in VisionFlow ADR-2024 and Ontomark ADR-OM-013.

## Re-verification — 2026-11-16

`docs/DATA-authority-erasure.md` changed only in its backup-coverage paragraph (the Oxigraph backup tool on branch feat/store-backup-and-restore). Nothing this record decides changes; `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-16 (periodic Oxigraph checkpoint)

Governed-path change on branch `feat/store-backup-and-restore` (ADR-2103): `docs/DATA-authority-erasure.md` changed only in its backup-coverage paragraph (the server's own periodic checkpoint replaces the mention of the boot-time checkpoint). Nothing this record decides changes. Checked by reading the diff; `cargo test -p visionclaw-backup` and the server's `services::ontology_checkpoint` and `services::data_reconciliation` tests pass. `verified_commit` is bumped on that basis.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff e1e9f9891..b188b0397 -- src/handlers/api_handler/graph/mod.rs src/services/semantic_type_registry.rs`). The registry still holds 46 `register_internal` entries; the diff changes a comment and replaces a label-list test with `registry_agrees_with_the_relation_schema_for_predicate_labels`. The earlier notes (2026-11-10) say the visibility gate "still runs first" in `GET /api/graph/data`. **It is now second:** a boot-readiness wait (`graph_not_ready_response`, `graph/mod.rs:226`, called at `:261`) answers `503 graph_loading` / `graph_load_failed` while the stored graph is not loaded, before any gate. It returns no graph data, so it cannot widen what a caller sees; once ready, the visibility gate and the caller's own node-filter snapshot run exactly as before. Decision unaffected.

## Re-verification — 2026-11-23

Re-verified at `c7c1437959f65e8fe9e45e2a29d568b38d5a4e4a` (`git diff b188b0397..c7c1437959f65e8fe9e45e2a29d568b38d5a4e4a` over the governed paths). The only
change is `docs/DATA-authority-erasure.md`: its backup-coverage bullet now records the
Oxigraph backup tool and periodic checkpoint as on `main` since `4f02b817c`, and changelog
0.2.3. The relational-field crate, `semantic_type_registry.rs`, `visibility_filter.rs` and
`graph/mod.rs` are unchanged. Nothing this record decides depends on backup coverage;
proposed/none/inactive stands. `verified_commit` is bumped on that basis.

## Re-verification — 2026-11-25 (temporal contract v2)

Re-verified at `41fcccb6efb6bb7f12551909f2e741a1d055f7d4`. The only governed path that changed since `c7c1437959f` is `docs/DATA-authority-erasure.md`, in two places by `5c0d13ff0` (ADR-2219): the event-journal / provenance row and invariant 3 now say "append-only in operation" with two named exceptions, and that corpus closes are closure records. This record's claims rest on none of them: I2 names "VisionClaw's knowledge-graph parser and corpus history service", which still exist (the history core now lives in `crates/visionclaw-adapters/src/corpus_history.rs`), and the record makes no claim about append-only or about how a version is closed. The relational-field crate, `semantic_type_registry.rs`, `visibility_filter.rs` and `graph/mod.rs` are unchanged (`git diff c7c1437959f HEAD --stat` over those paths is empty). Decision unaffected; checked by reading the diff.

## Re-verification — 2026-12-22 (`bd1b49b28`)

Governed change since `41fcccb6e`: `docs/DATA-authority-erasure.md` gained measured Oxigraph recovery figures and a per-graph restore policy (ADR-2103), and its backup bullet points to them. No data class, owner or visibility rule changed. The decision is unaffected.

## Re-verification — 2026-12-22 (`94ec690d8`)

Governed changes in `bd1b49b28..94ec690d8`:

- `docs/DATA-authority-erasure.md`: the recovery section says where the append-only test now lives, and that the drill writes its own records. The erasure rules are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). At the merge `0a25cc90a` the workspace's tests gave 4474 passed and 36 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), and the list of process spawns, which lacked `crates/vault/src/history.rs` and passes at `94ec690d8`. `vault` passes with `apply` (438), with default features, and with none (415).

## Re-verification — 2026-12-22 (`6fde3c088`)

`docs/DATA-authority-erasure.md`: the recovery section names the append-only test's place and says the drill's timings need retaking. The erasure rules are unchanged. **The decision holds.**

## Re-verification — 2026-12-23 (`f6ab36f32`)

`docs/DATA-authority-erasure.md`: line citations into `src/` point at the current lines. The erasure rules are unchanged. **The decision holds.** Checked by reading the change; no test was run for this stamp.

## Re-verification — 2026-12-23 (`1b3873f23`)

Branch `revamp/stream-delivery`. Governed changes since `6fde3c088`:

- `src/handlers/api_handler/graph/mod.rs`: one line asks `ClientFilter::admits` whether a node is in the set, because the set is now optional. The visibility gate still runs before it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff of the governed paths. At this commit the server library's tests gave 2322 passed, 0 failed, 30 ignored.

## Re-verification — 2026-12-23 (`04e751249`)

`src/handlers/api_handler/graph/mod.rs`: `POST /graph/update` runs the corpus sync and reload for power users. `docs/DATA-authority-erasure.md`: a section on speech. The decision, still proposed, does not depend on either. Checked by reading the diff.

## Re-verification — 2026-12-23 (`8c2dfb76c`)

`src/handlers/api_handler/graph/mod.rs`: `POST /graph/update` reports sync errors. `docs/DATA-authority-erasure.md`: two more receivers of a transcript are named. The decision, still proposed, does not depend on either. Checked by reading the diff.

## Re-verification — 2026-12-23 (`79ce9dde5`)

`docs/DATA-authority-erasure.md` 0.2.6: line citations only. `src/handlers/api_handler/graph/mod.rs`: the changes noted above, and the REST graph asks the shared filter through `ClientFilter::admits`.

The decision, still proposed, does not depend on either. Checked by reading the diff; no test was run for this stamp.

## Re-verified 2026-12-24 (`ba67ad362`, positions-only repeats)

`src/handlers/api_handler/graph/mod.rs`: `GET /api/graph/data` takes `positions_only=true` (ADR-2251) and then answers nodes without edges or metadata. It is applied after the `visible_subgraph` gate, which is unchanged. The decision, still proposed, does not depend on it. Checked by reading the diff and by its test.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

The data document gained the saved layout file. The relation law is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

The data document now says when a removed page can stay named in the saved layout file. The relation law is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `semantic_type_registry.rs` changed in its module comment only. Decision unaffected.

## Re-verified 2026-12-24 (`40ec52979`, second review)

The data document now says how long the class of an erased page stays. The relation law is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`7876af483`, class record)

The data document now says that a sync removes an erased page's class and its record. The relation law is untouched.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`0f716a7e3`, ADR-2262)

`docs/DATA-authority-erasure.md` says what becomes of speech held on a headset. The relation law is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`21c4d32b0`, the mirror follows the corpus)

`docs/DATA-authority-erasure.md`: a section on what becomes of withdrawn and deleted pages. No invariant changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d991cd45b`, shares and the mirror follow the corpus)

`visible_subgraph` now calls the new `subgraph_where` with the same rule, and `docs/DATA-authority-erasure.md` describes shares opened by today's view (ADR-2269) and the mirror (ADR-2040). Who may see a node has not changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`1fe57eeac`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the rules for shares, incomplete listings and the mirror.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-24 (`d349432f3`, merge with main after #129)

`docs/DATA-authority-erasure.md` says that ADR-2269 is accepted and reverses the frozen view of a share. Who may see a node has not changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`092c19fed`, links to hidden pages, shares judged by identity)

`crates/visionclaw-domain/src/utils/visibility_filter.rs` recognises a hidden page in every form of link and name; who sees which node is as before. `docs/DATA-authority-erasure.md` mentions the record beside a share.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`61d9caeb2`, links in every text a reader gets)

`crates/visionclaw-domain/src/utils/visibility_filter.rs` also goes by the names of unpublished pages; who sees which node is as before. `docs/DATA-authority-erasure.md` says what is kept of them. The filter now goes through every text of a node, and keeps what it worked out while nothing changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`52907d530`, class IRIs made of a page's name)

`visibility_filter.rs` keeps more views and judges the slug of a class IRI. The requirements and conditions of this record are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2698f43e2`, the slug of a cut title)

The slug of a cut title now leaves a view (ADR-2040). What this record decides does not touch views.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`73cf094e5`, ADR-2267)

`docs/DATA-authority-erasure.md`: the row on authored content names the corpus sync as the one ingest path, and the markdown mirror is described as a copy. No invariant changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`86e89e892`, ADR-2267 merged with main)

`docs/DATA-authority-erasure.md` joins main's text on withdrawn pages with this branch's, that the graph is never built from the mirror. Who may see a node has not changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`5576cf558`, merge with main after #130)

The merge joins two sides that were each verified above. In the files this record governs they touch different places: main adds the numbering that analytics follow, this branch the approval states, the roster in the publication rule and the removals of ADR-2267.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the changes of each side.

## Re-verified 2026-12-25 (`790974b74`, server-tidy with the fifth candidate)

`DATA-authority-erasure.md` says that the mirror is a copy and no source. Nothing this record decides changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff to main.

## Re-verified 2026-12-24 (`09f5893dc`, Survive a missing card, and remove what nothing filled or proved)

Asking the driver for a card returned a panic where there is none; it is an error now, so the server goes on running. The layout stands still without a card: there is no CPU fallback. GET /api/pages and the metadata actor are gone: nothing ever filled it (ADR-2254). So is a test that compared two times of a few milliseconds and said nothing of our code.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`3c5c8674c`, Sixth candidate)

Five reviewed branches together: private names in titles, ontology classes during a sync, figures nobody measures, one ingest path, and the unused pages route. The combination was reviewed and tested at a358dab17.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`DATA-authority-erasure.md` says where a spoken reply goes (ADR-2262). The relation law is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`7969cf708`, values checked like text)

One rule for the values of a page changed. What this record decides does not touch it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9326305c2`, Restamp the decision records for the seventh bundle)

All seven reviewed branches are in.

## Re-verified 2026-12-25 (`4761828d6`, names in every spelling)

How class IRIs are judged for a reader changed (ADR-2040). What this record decides does not touch it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`1fadba4fe`, both readings of a title)

The search of a class IRI for names is limited by their length, with the same answers. What this record decides does not touch it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`ce20e9f21`, links on record)

An IRI is judged by the links it was made of. Nothing here reads or writes relation laws.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`ce2be27ac`, names in every spelling with main)

The merge joins two changes to how the text of a page is judged. Relation laws are not touched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`14608fccb`, An engine that stops is told, and a changed force starts it again)

After five failed steps in a row, or a layout that ran away, the settlement answer has engineFailed and the desktop says Layout stopped. A changed force now clears the failed mark; before, it gave one step and the layout stood still for good.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`16cbfaa71`, Eighth bundle: reviewed parts together)

engine-breaks e59177741 and spoken-replies e20b6edd2

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`4484092e0`, Ninth bundle: reviewed parts together)

names-in-every-spelling c1857c582

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-26 (`6614cc3f0`, fix(client): saved views are looked for where the server says the pod is)

The server's whole address got a second /solid. What is read for one person is not given to the next. The governing documents no longer name the removed agent memory.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b1381d6ad`, fix(client): the pod is asked for where the page came from)

The server may name itself without the port. A pod it does not delete is reported. The documents say where agents' memory and saved views lie.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 1 clauses hold, 0 differ, 9 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

38 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- Overall: adopt the learned relation law as core estate infrastructure
- I1. relational-field drops its standalone [workspace] and joins the root workspace once it has a lib.rs and builds
- I2. One corpus parser: the learner uses VisionClaw's parser and history service, no second reader kept
- I3. A versioned mapping table from learned types to registry entries, with entries for the six types that have none
- I4. Releases and ledger entries travel as signed events on the existing Nostr identity and crates
- M1. Agents act only under a signed mandate scope and every release is charged to a ledger
- M2. Owners written at creation; every read path filters server-side; rooms bound to spaces; highlights and settings session-scoped
- M3. The live engine runs the learned law; ghosts stay outside the shared physics
- M4. Signed accept/reject outcomes feed the law's training, joining the Agentbox judgement loop

**Holds**

- I5. ADR-2174 corrected to describe the live typed registry (`docs/adr/ADR-2174-layout-forces-are-learned-per-relation-type.md:23`)

Since that check `docs/DATA-authority-erasure.md` alone changed among the cited files (`55aa42742`): a version line and a table of questions for the owner. No clause above rests on either.

## The owner's answers, 2026-12-26 at `9ec74c381`

`docs/DATA-authority-erasure.md` changed: version 0.2.16, and the table of questions now has the owner's answers (ADR-2274). No data class, owner or visibility rule changed. No clause of this record rests on that table. The decision, still proposed, is unaffected by this change.

## Re-verified 2026-12-25 (`deabaf165`, the link on record decides)

`visibility_filter.rs` judges the slug of a class IRI by the link on record, and without one by names behind folders. Who sees which node is as before.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`2b18d556c`, an approved case can wait)

The filter gained a list of hidden names in a given spelling; relation laws are not touched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`912707256`, spoken work needs a confirmation)

`DATA-authority-erasure.md` says that the words of a recording reach no agent (ADR-2262, decision 15). The relation law is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`crates/visionclaw-domain/src/utils/visibility_filter.rs` judges the slug of a class by the link on record, or else by names at its beginning and behind known folders, and can list hidden names. `docs/DATA-authority-erasure.md` says that the words of a recording go to no agent. I5 does not rest on either file and holds. The other conditions, M2 on filtering every read among them, could not be shown from the source on 2026-12-26, and this change does not show them.
