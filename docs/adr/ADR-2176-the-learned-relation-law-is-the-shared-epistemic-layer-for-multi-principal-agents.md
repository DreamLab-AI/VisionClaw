---
id: ADR-2176
title: The learned relation law is the shared epistemic layer for multi-principal agents, built into the estate, not beside it
date: 2026-11-05
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: b9a0bdb77622f08c77855827e9ee79cccf7e8297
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

## Scoped source review — 2026-11-14

Reviewed the governed-path delta through `a6d05ed1a8d090e290944ebb8a9c122c7f59ef8c`. The governed preregistration now includes D4 and the original static H1 result. It reports H1 not supported: gates 1, 3 and 5 fail, while 2, 4 and 6 pass. The committed summary agrees with all six numeric comparisons. The result supplies no evidence for activating the shared learned law, and the D2 target-state exposure disclosure must accompany any later D2 result. I1–I4 and M1–M4 retain their separate acceptance requirements. ADR-2174 now records this result and corrects its live-force description (I5). This record remains proposed/none/inactive; no federated inference or live kernel integration was implemented by the offline experiment.

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff e1e9f9891..b188b0397 -- src/handlers/api_handler/graph/mod.rs src/services/semantic_type_registry.rs`). The registry still holds 46 `register_internal` entries; the diff changes a comment and replaces a label-list test with `registry_agrees_with_the_relation_schema_for_predicate_labels`. The earlier notes (2026-11-10) say the visibility gate "still runs first" in `GET /api/graph/data`. **It is now second:** a boot-readiness wait (`graph_not_ready_response`, `graph/mod.rs:226`, called at `:261`) answers `503 graph_loading` / `graph_load_failed` while the stored graph is not loaded, before any gate. It returns no graph data, so it cannot widen what a caller sees; once ready, the visibility gate and the caller's own node-filter snapshot run exactly as before. Decision unaffected.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Holds as far as the source can show.** 1 clauses hold, 0 differ, 9 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`9ec74c381`, the owner's answers.** `docs/DATA-authority-erasure.md` changed: version 0.2.16, and the table of questions now has the owner's answers (ADR-2274). No data class, owner or visibility rule changed. No clause of this record rests on that table. The decision, still proposed, is unaffected by this change.
- **`d40acfde3`.** `crates/visionclaw-domain/src/utils/visibility_filter.rs` judges the slug of a class by the link on record, or else by names at its beginning and behind known folders, and can list hidden names. `docs/DATA-authority-erasure.md` says that the words of a recording go to no agent. I5 does not rest on either file and holds. The other conditions, M2 on filtering every read among them, could not be shown from the source on 2026-12-26, and this change does not show them.
- **`7e3f4b48e`, a restore check and a removed route (read on 2026-12-28).** `docs/DATA-authority-erasure.md` (0.2.18) says a restore compares the provenance graph statement by statement, and renames the share withdrawal it cites. `src/handlers/api_handler/graph/mod.rs` loses the auto-balance notifications route; the reads still take the caller and apply `visible_subgraph`. No clause of this proposed record changes; I5 holds and the rest still cannot be shown from the source.
- **`19027a6b4`, what becomes of a spoken task (read on 2026-12-28).** `docs/DATA-authority-erasure.md` says that no turns of a voice session are kept, how long the words of a spoken task stay in memory, and that a confirmed one goes to the forum. No data class, owner or visibility rule changed, and no clause of this proposed record rests on that section.
- **`d1fc671fd`, notes from an external review (read on 2026-12-28).** `docs/DATA-authority-erasure.md` alone changed among the cited files (0.2.18 to 0.2.19): expired shares are removed at start and every hour, and a share restored without its file answers 500. No data class, owner or visibility rule changed, and no clause of this record rests on shares. Only that diff was read, not every clause again.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `mod.rs`: the settlement answer gains `switchedOff`. The clauses hold as before.
- **`22ba0b208`, co-analysis candidates (read on 2026-12-29).** `docs/DATA-authority-erasure.md` alone changed among the cited files (0.2.19 to 0.3.2): owner, store, erasure and backup of co-analysis candidates and verdicts, and an invariant for them (ADR-2280, proposed). They are a data class of their own. No verdict reaches the learner, so M4 is no nearer. No clause of this proposed record rests on that section; I5 holds and the rest still cannot be shown from the source.
- **`b8a8bb866`, merge of main `a62c5a5bd` (read on 2026-12-29).** Both sets of changes read together. They touch different listed files: main `graph/mod.rs`, ours `docs/DATA-authority-erasure.md`. The settlement answer says nothing of candidates. Nothing new for this record.
- **`39ae4268d`, after the final review of co-analysis (read on 2026-12-29).** `docs/DATA-authority-erasure.md` alone changed among the cited files (0.3.3): whoever has given verdicts may erase them without a role, no log has an address of the candidate routes, and what is done with a row that cannot be read. No verdict reaches the learner. Nothing new for this record.
- **`531ed103a`, agent memory without Agentbox (read on 2026-12-29).** `docs/DATA-authority-erasure.md` alone changed among the cited files (0.3.4): who writes RuVector now, two rules shared with the retired Agentbox, and that the paired erasure record cannot land. No data class, owner or visibility rule changed. Read against the code: I5 holds (ADR-2174, first point of its context); `crates/relational-field` still has its own `[workspace]`, so I1 is not met; `GET /api/graph/data` still applies `visible_subgraph` in its projection. M4 has no Agentbox loop to join. The other conditions still cannot be shown from the source.
- **Count corrected (read on 2026-12-29).** `semantic_type_registry.rs` has 44 `register_internal` entries for 43 names (`dependency` is there twice), not 46: a text search also counts the function and its one other caller. It was 44 at `309c03ae2` too. No clause rests on the number.
- **`e63fbeac3`, backup folders that no rotation removes (read on 2026-12-30).** `docs/DATA-authority-erasure.md` alone changed among the cited files (0.3.5): an unfinished backup folder, one without a manifest that can be read, for `visionclaw-backup` one with a file that is missing or of the wrong size, a run dated later than the new one and a copy that was set aside keep co-analysis candidates and verdicts until somebody deletes them. No data class, owner or visibility rule changed, and no clause of this proposed record rests on backups. I5 holds (ADR-2174, first point of its context), and the rest still cannot be shown from the source.
- **`80136be44`, such folders are named (read on 2026-12-30).** `docs/DATA-authority-erasure.md` alone changed among the cited files (0.3.6): each run that `visionclaw-backup` publishes names the folders in its destination that its rotation passes over, unfinished ones too, up to ten and how many more. No data class, owner or visibility rule changed, and no clause of this proposed record rests on backups. I5 holds as before, and the rest still cannot be shown from the source.
- **`b9a0bdb77`, one sentence made exact (read on 2026-12-30).** `docs/DATA-authority-erasure.md` alone changed among the cited files: the runs of `visionclaw-backup` that name such folders are the ones that it publishes. No data class, owner or visibility rule changed. I5 holds as before, and the rest still cannot be shown from the source.

**Earlier wording.** This entry replaced 61 sections on 2026-12-26; 41 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2176-the-learned-relation-law-is-the-shared-epistemic-layer-for-multi-principal-agents.md`; a pointer elsewhere in this record to a re-verification means that text.
