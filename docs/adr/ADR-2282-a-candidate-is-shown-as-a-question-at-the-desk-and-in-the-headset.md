---
id: ADR-2282
title: A candidate is shown as a question, at the desk and in the headset
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2110, ADR-2127, ADR-2242, ADR-2260, ADR-2263, ADR-2270, ADR-2275, ADR-2277, ADR-2279, ADR-2281]
owner: jjohare
review_trigger: "Anyone mistakes a candidate for a recorded link, or a headset session shows that the page or the mark cannot be read."
repo: visionclaw
domain: XR-client
evidence_class:
acceptance_boundary:
---

# ADR-2282 — A candidate is shown as a question, at the desk and in the headset

## Context
Both clients already have the pattern: a list, a card, a decision (`AcspCaseQueue.tsx`; `hud_decisions.gd`). Both also draw
many kinds of line. At the desk, amber dashes mean inferred links. In the headset one MultiMesh draws annotations,
bridges and data-space links. A candidate drawn as one more line would soon be read as one more link.

## Decision
1. **Same words in both.** The feature is called "Questions". Each is worded as a question, with "not recorded" for a
   missing link and never "false" (ADR-2127). Both show the label of ADR-2279, and "Synthetic data" where it applies.
2. **Desktop.** `client/src/features/co-analysis/`: a chip and a `CornerPanel`, mounted in `MainLayout.tsx` as the
   approvals are. It lists questions, opens one, shows the passages for and against side by side, and has the four verdicts.
   After a verdict it shows what was hidden. An Editor can add a revision, erase their own verdicts and copy the draft
   proposal; an Admin can load a run.
3. **Types come from Rust.** `src/bin/generate_types.rs` writes `coAnalysis.ts` from the shared crate
   `crates/visionclaw-candidate`. The headset links the same crate. The server uses it for its replies.
4. **Headset.** A page "Questions" under **Find**. Parsing, state, wording, request bodies and the geometry of the
   mark are in the gdext crate (`xr-client/rust/src/candidate.rs`). `hud_candidates.gd` only binds it to controls and
   sends requests with Godot's `HTTPRequest`, as the decisions card does. If the list route answers 404 or 403, the page
   is not there.
5. **The mark.** It is drawn only for the question that is open, and only between nodes that are shown.
   - Each page has a ring, unlike the room's shells.
   - A missing link, step or chain end is a row of separate dots with a wide gap in the middle and a "?" in it, in a colour
     used for no link. Shape alone must tell it from a link, for people who do not see the colour.
   - A recorded link that is in question keeps its own line, and gets the "?" beside it.
   - It has no arrow, cannot be picked, and is not in the edge data, so filters, paths, counts, layout and exports never
     meet it.
6. **Giving a verdict in the headset.** The buttons take the same ray press from a controller and a bare hand (ADR-2242).
   ADR-2263 asks for a second press where a change is for everybody and cannot be undone. A verdict changes no graph, but
   the first cannot be taken back and opens what was hidden, so it takes two presses (`second_press.gd`) and has the
   0.8 s wait of the decisions card. A revision takes one. The desktop asks once more before the first one too.
7. **In a shared room** a person's open question may be shown to others, as their selection is (ADR-2260). The room message
   gets one optional field, the candidate's id. The server passes it only to receivers with a stored Editor role who may see
   the candidate, and otherwise drops it without saying so. Never relayed, before or after a verdict: verdicts, the
   fact that one was given, method, scores, and an unsent choice. After their own verdict each client asks the server.
8. **No claims.** No text says that the feature, the graph view or the headset improves discovery (ADR-2277).

## Consequences
- One wire definition for three programs, and one set of fixtures that all of them read.
- The headset gains a page under Find. It must fit the 532 px, or `test_hud_ia.gd` fails.
- Older clients ignore the new room field. Older servers do not send it.
- Reading comfort, the mark in stereo, and both kinds of press on a real device can only be judged in a headset. Until
  then these points are built and not confirmed.
- `XR-client.md` changes in the same pull request as the headset page.

## Verification
Nothing is built. Read on branch `closing/candidate`: the approval panel and card, `InferredEdges.tsx`, `RoomMarks.tsx`,
`link_layer.gd`, `room_marks.gd`, `hud_ia.gd`, `second_press.gd`, and
`crates/visionclaw-xr-presence/src/participants.rs`. The checks to come are rows T22 to T32 of the test matrix in
`crates/coanalysis/WIRING-PLAN.md`.
