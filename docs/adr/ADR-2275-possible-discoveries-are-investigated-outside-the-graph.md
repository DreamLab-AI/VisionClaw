---
id: ADR-2275
title: People and agents investigate possible discoveries outside the graph
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2110, ADR-2116, ADR-2127, ADR-2147, ADR-2176, ADR-2206, ADR-2234, ADR-2260, ADR-2262, ADR-2276, ADR-2277]
owner: jjohare
review_trigger: "The first discovery method passes the tests of ADR-2276, or none does and work stops."
repo: visionclaw
domain: BASELINE-architecture
evidence_class:
acceptance_boundary:
---

# ADR-2275 — People and agents investigate possible discoveries outside the graph

## Context
VisionClaw derives what follows from the graph (ADR-2147), groups and ranks it (ADR-2206) and governs changes
to it (ADR-2116). Nothing proposes what the graph may be missing and lets people and agents test that together.
The pieces nearest to it stop short. `vault gaps` lists thin pages, `vault conflicts` lists contradictions, and
the desktop's questions show hubs, communities and links between two domains that are already recorded.

A missing link is weak evidence of anything: 4.4 million unlinked pairs of public pages share a neighbour. It
may be true and unrecorded, false, unknown, recorded elsewhere, too weak to state, or lost in extraction.

## Decision
1. **A candidate is a question, not a fact.** It is never a node, a link or a triple in the graph, and no
   reasoner, search index or agent answer reads it as one. An absent link is reported as "not recorded"
   (ADR-2127), never as false.
2. **Candidates come from offline runs over one identified corpus generation**, public pages only. The run uses
   the one corpus parser and relation vocabulary (ADR-2176), and the same inputs, code and seed give the same
   output. The live server computes none.
3. **Kinds, in build order:** (a) conflicting evidence; (b) a missing step between two linked concepts; (c) a
   missing link; (d) an unexpected link that is recorded; (e) a chain A–B–C across two domains whose ends are
   not linked. Similarity of structure waits until (a) to (e) have been tested.
4. **Each candidate has a record**: id, generation, method and version, question, pages, paths and passages for
   it, evidence against it, the simplest method that also finds it, the comparison of ADR-2276, what would
   disprove it, novelty level, and each verdict with its author and date. A part that is missing is
   shown as missing. Records are only added to.
5. **Investigating together.** A candidate opens in the shared room (ADR-2260), at a desk or in a headset, drawn
   so that it cannot be taken for a recorded link. An agent may gather passages for and against. Only a signed-in
   person gives a verdict: worth pursuing, already known, wrong, or cannot tell. Scores and agents' opinions
   appear after that person's verdict, so that they do not lead it.
6. **Who sees it.** The server sends a candidate only to those who may see every page, path and passage in it,
   including pages made private since the run. Otherwise it is left out, with no count.
7. **The one way into the graph is unchanged**: a `vault propose` bundle and a signed decision (ADR-2116,
   ADR-2234). "Worth pursuing" approves nothing. The consequences of a proposal (ADR-2147) are shown, and do not
   rank candidates: one general statement had 206,476 of them.

## Consequences
- The authoritative graph and its certificates cannot be changed by an analysis, good or bad.
- New parts: a Rust crate for runs and records, a command that writes them, a read route, a verdict route and
  one panel. The routes enter `PROTOCOL-registry.md` when they are built. Existing GPU results are reused where a
  CPU reference confirms them; Python is allowed for one-off analysis, not in the product.
- Only 2,783 of 9,900 public pages list a source. Most candidates will need reading outside the corpus.
- No interface is built before a method passes ADR-2276. If none does, this record is rejected.

## Verification
Nothing is built. Counts are from the public pages of visionGraph `2ca362545`, taken on 28 December 2026 with a
one-off script, not the vault's parser. The census of ADR-2276 replaces them.
