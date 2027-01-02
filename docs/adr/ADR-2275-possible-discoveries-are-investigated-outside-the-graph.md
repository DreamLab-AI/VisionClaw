---
id: ADR-2275
title: People and agents investigate possible discoveries outside the graph
date: 2026-12-28
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 9074067124402d460f8476c895272f9f729a87e4
verified_paths: [crates/visionclaw-candidate/src/question.rs, src/handlers/candidate_handler.rs]
relates: [ADR-2010, ADR-2021, ADR-2110, ADR-2113, ADR-2116, ADR-2127, ADR-2147, ADR-2204, ADR-2206, ADR-2234, ADR-2236, ADR-2260, ADR-2262, ADR-2276, ADR-2277, ADR-2278, ADR-2279, ADR-2280, ADR-2281, ADR-2282]
owner: jjohare
review_trigger: "The first discovery method passes the tests of ADR-2276, or none does and work stops."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source
acceptance_boundary: "At verified_commit the changed code was read, and two test programs and the acceptance run were run, over made-up data. Candidates from the real corpus have been shown to one person, the owner, in an informal trial whose results are not recorded here. No blind review by people and no use of the shared room by two people. The only evidence from a worn headset is two informal tries by the owner, and no measurement from either is reported."
---

# ADR-2275 — People and agents investigate possible discoveries outside the graph

## Context
VisionClaw derives what follows from the graph (ADR-2147), groups and ranks it (ADR-2206) and governs changes
to it (ADR-2116). Nothing proposes what the graph may be missing and lets people and agents test that together.
`vault gaps` lists pages that are unsourced, unlinked or overdue; `vault conflicts` lists duplicates, cycles and
contradictions; the desktop shows hubs, communities, outliers and recorded links between domains.

A missing link is weak evidence of anything: about 4.5 million unlinked pairs of public pages share a neighbour.
It may be true and unrecorded, false, unknown, recorded elsewhere, too weak to state, or lost in extraction.

## Decision
1. **A candidate is a question, not a fact.** It is never a node, a link or a triple in the graph, and no
   reasoner, search index or agent answer reads it as one. An absent link is reported as "not recorded"
   (ADR-2127), never as false.
2. **Candidates come from offline runs over one identified corpus generation**, public pages only. The run uses
   the one corpus parser (ADR-2113), the declarative relation schema of ADR-2204 (slices S1–S2 only; GPU physics
   weighting is not a prerequisite) and, if the census shows a need for it, the lexical table of ADR-2278. The
   same inputs, code and seed give the same output. The live server computes none. Running discovery over
   private or team pages is out of scope for v1 and requires a separate ADR once per-node ownership and session
   scoping exist.
3. **Kinds, in build order:** (a) conflicting evidence; (b) a missing step between two linked concepts; (c) a
   missing link; (d) an unexpected link that is recorded; (e) a chain A–B–C across two domains whose ends are
   not linked. Similarity of structure waits until (a) to (e) have been tested. Because most public pages carry
   no external source yet, (a) compares corpus passages against each other, and against cited external sources
   where present, from a copy kept with the run. Likely duplicate names and homonyms are listed for clean-up
   (ADR-2278), not presented as missing links or conflicts.
4. **Each candidate has a record**: id, generation, method and version, question, pages, paths and passages for
   it, evidence against it, the simplest method that also finds it, the comparison of ADR-2276, what would
   disprove it, novelty level, and each verdict with its author, date and generation. A part that is missing is
   shown as missing. Records store page ids, passage locations and digests, not text. A correction is a new entry.
   - **Id:** `urn:visionclaw:candidate:<sha256-12>`, over the kind, the pages in a fixed order, and the relation
     or, for a conflict, the claim in dispute. It never covers the generation or the method, so the same
     question keeps its id. This is a new kind of identifier: it enters `IDENTIFIER-taxonomy.md` and
     `src/uri/mod.rs` first (ADR-2021).
   - **Later generations:** verdicts carry over while every cited page and passage digest is unchanged, and are
     marked `stale` once one changes.
   - **Erasure:** a person's verdicts are erased on request, and a note says that a verdict was removed. When a
     page is withdrawn or made private, every candidate naming it is erased with no trace, so that its absence
     says nothing. The id could be matched to a page by guessing, so it stays in the store and its replies to
     those who may see the candidate.
   - The store, its owner, retention and backups enter `DATA-authority-erasure.md` before the first candidate is stored.
5. **Investigating together.** A candidate opens in the shared room (ADR-2260), at a desk or in a headset, drawn
   so that it cannot be taken for a recorded link. In a later version, under its own record, an agent may gather
   passages for and against, each backed by a verifiable `(page_id or URL, location, content_digest)` reference rather than an ungrounded summary. Only a
   signed-in person whom an administrator has given a role of `Editor` or above gives a verdict; in a private
   room they must also be on its list. The default role, `PRESENCE_ADMIT_ANY_KEY` and a place on a list do not
   count by themselves (ADR-2010, ADR-2236). The verdicts are: worth pursuing, already known, wrong, or cannot
   tell. Until someone has given theirs, they do not see the method, scores, agents' opinions or other people's
   verdicts. Conflicting verdicts in a room stay recorded individually; a person may add a post-discussion
   revision while keeping their original blind verdict intact for metrics. Verdicts used for ADR-2276 are given
   alone, on a plain sheet, not in a room.
6. **Who sees it.** The server sends a candidate only to those who may see every page, path and passage in it,
   including pages made private since the run. Otherwise it is left out, with no count and no placeholder.
7. **There is still one way into the graph**: a `vault propose` bundle and a signed decision (ADR-2116; the
   writing step is ADR-2234, proposed). "Worth pursuing" approves nothing, though it may export an unapplied,
   pre-filled `PatchProposal` that cites a random reference kept in the candidate's record. The path stays
   traceable, and after an erasure the reference in a signed proposal points to nothing. The consequences of a
   proposal (ADR-2147) are shown, and do not rank candidates: one general statement had 206,476 of them.

## Consequences
- The authoritative graph and its certificates cannot be changed by an analysis, good or bad.
- New parts: a Rust crate for runs and records, a command that writes them, a read route, a verdict route and
  one panel. The routes enter `PROTOCOL-registry.md` when they are built. Existing GPU results are reused where a
  CPU reference confirms them; Python is allowed for one-off analysis, not in the product.
- Only 2,783 of 9,900 public pages list a source. Most candidates will need reading outside the corpus.
- The interface may be built and tested before a method passes ADR-2276, but stays off by default and is never on in
  production until one does (owner decision of 28 December 2026, ADR-2279). A provisional pass is not enough. If none
  passes, this record is rejected and the interface is deleted.
- The store, identifier, erasure, routes and interface are settled in ADR-2280 to ADR-2282. If a method passes
  ADR-2276, follow-on ADRs settle: (i) per-node ownership, session scoping and delegated agent identity for private or
  team co-analysis; and (ii) federation key custody if cross-node co-analysis is adopted.

## Verification
Counts are from the public pages of visionGraph `2ca362545`, taken on 28 December 2026 with a one-off script, not the
vault's parser. The census of ADR-2276 (`crates/coanalysis/results/census.md`) replaces them; the text above was not
rewritten from it.

**As built, read at `2cd120590` on 29 December 2026.** The record, the store, the routes and both clients exist, off by
default (ADR-2279 to ADR-2282). The offline command makes candidates of two kinds, (c) and (e)
(`crates/coanalysis/src/bundle.rs`). Not built then: opening a candidate together in a room (point 5, built later that day), agents, and showing
the consequences of a proposal beside the draft (point 7).

**Run `coanalysis-1`, 29 December 2026.** Its report labels all three simple methods it could judge, shared neighbours,
keyword search and text similarity, **recovers**: each found again links that had been hidden, better than the number of
links did. That is recovery of links already recorded, not discovery. It allows blind review of missing links by people,
under a registration of its own; it does not pass a method under ADR-2276, and the interface stays off.

Read again at `39ae4268d` on 29 December 2026, after the final review: in `question.rs` a stored question is read as it
was written, also when its relation has since been put on the list of symmetric ones or taken from it; that list decides
for new questions only. In `candidate_handler.rs` the erasure for another person takes the key in the body, a refused
caller gets the answer of an unknown path, and requests are limited. Nothing goes into the graph by either.

Read again at `a0cebbd7d` on 29 December 2026, with rooms built: in `candidate_handler.rs` a room may ask who can be told that
a question is open, and a verdict that names a room is taken only from somebody who is in it. A question can now be opened
together in a room, as point 5 says, though no people have done so yet. Agents, and showing the consequences of a proposal,
are still not built. Nothing goes into the graph by any of this.

**All five kinds, read at `d43fa6001` on 29 December 2026.** The offline command now makes candidates of every kind of point 3; the sentence
on two kinds above is of an earlier state. (c) and (e) still come from a simple method. The other three have an exact
rule each, stated in full at the head of its file in `crates/coanalysis/src/bundle/`:
- **(a)** `conflict.rs`: a recorded `disjoint-with` or `contrasts-with` between two pages that are also `same-as`, or of
  which one is the other's parent (for `disjoint-with` also through a chain of `is-a`, or by a common descendant); and
  `is-a` recorded both ways. This is less than point 3 asks for. Passages are not compared with each other or with
  external sources, since no exact rule reads what a text says. Other relations recorded both ways are not reported,
  since the vocabulary cannot declare a relation asymmetric (ADR-2126).
  **Owner decision of 31 December 2026:** `contrasts-with` between two pages that are also `same-as` is a conflict, as built.
- **(b)** `step.rs`: A–C is recorded with a relation that the vocabulary declares transitive, one half of A–B–C is too,
  and the text of the first page of the other half names its last, with nothing recorded between them. A step for which
  no page can be proposed is never asked about: no exact rule says that one is missing.
- **(d)** `unexpected.rs`: a recorded link that each of the five simple methods puts among the lowest one in twenty of
  the recorded links, whose ends share no neighbour, do not name each other and do not follow from other links. One in
  twenty was chosen on made-up vaults and says nothing about how many such links of the real corpus are wrong.

The rules were tried on made-up vaults only. Nothing is known of how useful their questions are.

Read again at `6990f052c` on 29 December 2026, after the review of rooms: in `candidate_handler.rs` who may be told of a question is
looked up beside the room, by the same rule as before, and no longer on the thread that sends poses. Nothing about what a candidate
is, who may judge it or what follows from it changed.

Read again at `7ed7f877a` on 29 December 2026, after a second look at rooms: in `candidate_handler.rs` who may be told of a question goes by what is so at
the end of the look, by the same rule as before. Nothing about what a candidate is, who may judge it or what follows from it changed.

**Review of candidates, 30 December 2026.** Nobody has reviewed anything. A screen by two language models comes first and is
registered separately (`crates/coanalysis/PROTOCOL-MODEL-SCREEN.md`). It gives none of the verdicts of point 5: it can only order
what is worth showing to people. The rules for the review by people (`crates/coanalysis/PROTOCOL-BLIND-REVIEW.md`) are a draft and not
registered. As point 5 asks, verdicts are given alone, on a plain sheet. The answers are finer than the four of point 5:
"worth pursuing" becomes right without a source, "already known" becomes known elsewhere, and "follows from something else"
and "two names for one thing" are answers of their own.

**On the owner's workstation, 31 December 2026, at `fbc163b54`** (an RTX 6000 Ada, made-up data, no headset on; as reported by the session
that ran it). This replaces the statement of the same day that the GPU gate had not run.
- **The four co-analysis test programs** (`candidate_erasure`, `candidate_routes`, `co_analysis_flag`, `desk_presence`): 68 passed, 0 failed.
- **The GPU gate, `scripts/gpu-physics-gate.sh`: it EXITED 1, so it did not pass.** Its tests: 4,732 passed, 0 failed, 126 ignored; the
  compute sanitizer found 0 errors. It stopped at its lint limit, with 127 clippy warnings against a limit of 33. The commit just before
  co-analysis was first merged (`2f93d49b7`) gives 127 too, so the count did not rise with co-analysis. The limit and the count are a matter for
  the repository as a whole and are not settled here. The check of the ADR index, which the gate did not reach, was run by itself and passed.
- **`scripts/co-analysis-acceptance.sh`: 146 of 148 in each of two runs.** The same two failed both times: "when the page is back, so are the
  question and its verdicts", and, for a deleted page, "the list has all the others and no gap". Both have one cause, a fault in the server:
  it went for 30 s by a listing of the corpus made while a folder was locked (ADR-2280, Verification). That was reproduced here on fast
  storage, with the same two failures; it is inferred for the workstation, whose sync times were not reported.
  The script had a part in the second: it took the empty list for the one to compare with. Both are changed in `ea6608948` and `e9aebd783`.
  **The fix has NOT been run on the workstation.**
- **Not measured:** the time of a frame or of a layout step with and without a question shown.

Any real headset: **NOT RUN**. The owner decided that the sprint closes without it; it can be run later. Nothing in this record says that it passed.

**On the owner's workstation, 1 January 2027, at `424ca4c36`** (made-up data, no headset on; as reported by the session that ran it).
This adds to the note of 31 December 2026: the fix has now been run there.
- **`scripts/co-analysis-acceptance.sh`: 171 of 171 in each of two runs.** It had 148 checks at the commit run before and has grown since with the
  questions about the selected page (pull request #255). The two checks that failed on 31 December pass. The sync after the lock took 19.7 s and
  20.2 s, under 30 s, so both runs exercise the fix.
- **Three of the candidate test programs** (`an_incomplete_listing_removes_nothing`, `candidate_erasure`, `candidate_routes`): 56 of 56 passed.
- **The cause is now confirmed by timing on the workstation, not inferred.** In an extra run of the version before the fix (`fbc163b54`), with
  the script changed only to ask every 2 s, the question came back 9 to 11 s after the sync answered. That is 29 to 31 s after the listing made
  while the folder was locked, and 30 s is how long a listing was kept. With that wait all 148 checks passed.
- **Not run again:** the full GPU gate (on 31 December it stopped at its lint limit, 127 warnings against 33, as recorded above). **Still not run:** the time of a frame or of a layout
  step with and without a question shown, and any real headset.

**On the owner's workstation, 1 January 2027, at `4000f3fc6`** (an RTX 6000 Ada, made-up data, headset not worn; as reported by the session
that ran it; a development measurement, not a benchmark study: one machine, one session, three or four rounds of 30 s per condition, with
the workstation's other development services sharing the card). This adds to the note at `424ca4c36`: the time of a frame and of a layout
step has now been measured in this limited sense, and the scene has been run on a real headset, unworn and mostly in standby. Intervals are
rough 95 % intervals over rounds.
- **Layout step on the server** (the time the server already records, without readback). At 2,000 nodes the median was 1.091 ms without a
  question and 1.088 ms with one shown to the room; at 9,900 nodes 4.098 ms and 4.089 ms. The differences are within noise: the mean differences
  were +0.03 ms [-0.08, +0.14] and -0.13 ms [-0.43, +0.17]. The layout was still moving.
- **Desktop page** (headless Chromium on the card, not a headed browser on a monitor), camera still. At 2,000 nodes the median time of a
  frame was 1.410 ms without a question, 1.420 ms with a question and its mark, and 1.420 ms narrowed to the selected page; at 9,900 nodes
  1.695, 1.695 and 1.700 ms. The mean cost was about 1 % with a question and about 1 to 2 % narrowed, which also opens the page's own panel.
  With the camera still, the interval excludes zero only for the narrowed case: +0.015 ms [+0.005, +0.025] at 2,000 nodes and +0.047 ms
  [+0.036, +0.059] at 9,900. With a question and not narrowed they were +0.007 ms [-0.004, +0.019] and +0.029 ms [-0.016, +0.075]. In a slow
  orbit at 2,000 nodes both did: +0.011 ms [+0.003, +0.018] with a question and +0.018 ms [+0.006, +0.029] narrowed. So a small cost, about
  1 %, is probably real with a question too. No correction was made for the number of comparisons. Capped at 60 Hz the three were alike
  (2,000 nodes).
- **Real headset at 90 Hz** (SteamVR's own frame timing). The app's GPU time per frame had a median of 2.280 ms without a question, 2.325 ms
  with one and 2.284 ms narrowed, of 11.1 ms. The mean difference with a question was +0.003 ms [-0.022, +0.028], and narrowed +0.048 ms
  [-0.076, +0.173]. There were 90 frames a second in every block and none was reprojected. The mark adds one draw call and about 320 triangles.
- **The headset lay still and, by SteamVR's log, was mostly in standby. It was NOT worn.** The scene was made-up content filled in directly,
  with no server connection. No head movement, controllers or comfort was judged.
- **Missed client frames** (over 16.7 ms) were 0.9 % without a question, 1.7 % with one and 0.3 % narrowed with one open. With a question it
  was higher than without in all three rounds, but narrowed, also with a question open, had the fewest, and blocks of one condition differed
  widely. So this is not evidence that a question causes them, and three rounds cannot rule out a small effect. SteamVR did not count them
  as reprojected, and that disagreement is unexplained.
- **Still not done:** a headset being worn and moved and connected to a server; the desktop page in a headed browser on a monitor; a settled
  layout; any judgement by a person.

## Owner's trial on the real corpus (1 January 2027)
The owner decided on 1 January 2027 to try questions over his own real graph himself. This is what was built for it. When it
was built no question from the real corpus had been loaded or shown to anybody; the note of 2 January 2027 below says what has happened since.

- **What the switch allows.** With `CO_ANALYSIS_OWNER_TRIAL=1` beside `CO_ANALYSIS_EXPERIMENT=1`, the server takes a bundle
  that is not marked synthetic. Without it such a bundle is refused as before (422, `bundle-not-synthetic`).
- **Off by default, never on in production.** It does nothing without the first switch. In production both are ignored, and the
  log says so for each that is set (`src/config/co_analysis.rs`).
- **What it is for:** an informal trial by the owner of the corpus, on his own pages. It is not a blind review by people, not a
  study, and promotes nothing: no method passes ADR-2276 by it, the label "No method has passed its test yet." stays, and so does the
  status of this record.
- **Verdicts given in it are the owner's notes.** They are not evidence that any method finds links worth having, and are not
  counted for ADR-2276.
- **Every other rule holds for a real bundle as for a made-up one:** an administrator loads it with their own key; only public pages,
  checked when it is loaded and at every read; typed codes and no free text; passages by byte range and digest; blind until the first verdict;
  erased by the sync when a page is withdrawn. Nothing goes into the graph.
- **Who can read the questions:** everybody with a stored role of Editor or above on that server, as with any question, and not the
  owner alone.
- **The switch governs loading only.** Real questions that were loaded stay readable after it is switched off, until they are erased or the
  experiment is switched off.
- **Made-up and real questions do not mix** (ADR-2280, point 8). If the store already has the same question from a made-up
  bundle, it stays as it is, labelled as made up, and the real one is left out without a word. So a trial is best begun with a store
  that has no made-up questions.
- **The label "Synthetic data" is trusted as it is written.** Whoever makes a bundle says whether it is synthetic; the server cannot tell.

Read again at `907406712` on 1 January 2027: in `candidate_handler.rs` a bundle that is not marked synthetic is let past one check if the switch is on,
and then goes the way of any other. `tests/candidate_routes.rs` and `tests/co_analysis_flag.rs` were run on a machine without a GPU, and so was
`scripts/co-analysis-acceptance.sh` (176 of 176). All of it used made-up pages, some of them in bundles marked as of the real corpus.

**The trial took place on 2 January 2027**, on a development server with both switches on, never in production. No result of it is recorded here; that is
left for later work.
- **The day before, on made-up data.** On 1 January 2027 the owner tried the feature once in a worn headset, on made-up pages and questions from a
  throwaway server, and reported that it worked as designed. Nothing was measured or recorded.
- **What was loaded:** 60 missing-link questions made from the real corpus, the 20 highest-scoring unlinked public pairs of each of shared
  neighbours (SN), keyword search (KW) and text similarity (TS). The rules were written before loading, and nothing was pruned.
- **How it was loaded:** by a short-lived administrator key, created for that purpose on the development server and removed straight after, at the
  owner's instruction. So it was not loaded with an administrator's own standing key, as the rule above describes.
- **Who judged:** the owner of the corpus himself, in a headset. He judged some of the questions, and saw neither method nor score of one until his first verdict on it.
- **What it is not:** one rater, who is the owner, on his own notes. It is not a blind review by people and not a study, and it promotes nothing.
  The status of this record and the label of the interface stay as they are.
- **Still not done:** a review by people, the use of the shared room by two people, and the structured headset checklist. The erasure of a real question
  was not exercised.
