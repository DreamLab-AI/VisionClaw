---
id: ADR-2247
title: Withdraw features that no screen offers
date: 2026-12-23
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/handlers/retired_handler.rs, src/handlers/speech_socket_handler.rs, src/handlers/api_handler/analytics/mod.rs, tests/speech_socket_auth.rs]
relates: [ADR-2189, ADR-2238]
owner: jjohare
review_trigger: "Someone asks for one of these features, or a caller reports a 410."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "Route and socket tests, the client suite and a production build. Not established: whether anybody outside this repository called the withdrawn addresses."
---

# ADR-2247 — Withdraw features that no screen offers

## Context
Several features had code and tests but no way for a person to reach them. Browser voice had a
button no page mounted. Saved workspaces had server routes and no screen, and any Editor could change anyone's.
Webcam parallax was blocked by the page's own security policy. Tagged voice commands always answered that the
feature was deprecated while reporting success. The `/api/physics` addresses drove a private stand-in with a
"Simulated GPU" and reported success without touching the layout; nothing here called them. Stress layout sent its
request to an actor that always refused it, so it never moved a node. The owner approved their removal on 2026-12-23.

## Decision
1. The code is deleted and listed in ADR-2238 with the commit that holds it.
2. A withdrawn address keeps answering, with `410 Gone`, the code `feature_withdrawn` and a sentence. It does
   not pretend to work and does not vanish into a 404.
3. The stress fields of the analytics reply, its bit in the GPU parameters and its stored settings stay, unused.
4. Stored settings and saved files keep their format and are left where they are.
5. `/ws/speech` stays. A typed command that names no agent, or names one badly, is refused with the reason.
6. The Status chip no longer reports on voice, because the page has none (amends ADR-2189 section 4).
7. Raw research output and duplicate media leave the tree; ADR-2238 says how to read them.

## Consequences
The page loads no speech or face-tracking code. Bringing browser voice back starts with choosing a speech
recogniser, since the one the server expects is not started by anything here.

## Verification
`retired_handler.rs` tests the old workspace, physics and stress-layout addresses. `tests/speech_socket_auth.rs` tests the refused
commands over a real socket and that a command to a named agent still goes through.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`speech_socket_auth.rs` gains a test that seats a desk over `/wss`. The withdrawn addresses and their tests are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`72e9c4578`, review of ADR-2260)

`tests/speech_socket_auth.rs` gains one test, that a graph socket which switches to an asserted identity is not seated in a room. No existing test changes, and nothing this record withdraws returns.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the file's 59 tests pass.

## Re-verified 2026-12-24 (`dfe091728`, ADR-2264)

`tests/speech_socket_auth.rs` loses the test of the time in the old room sign-in, which is gone. `tests/presence_sign_in.rs` tests the time in the new one. Nothing this record withdraws returns.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the file's 58 tests pass.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`speech_socket_handler.rs` gains held speech for the headset (ADR-2262), and the tests of it. Nothing this record withdraws returns: the browser has no voice control.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server crate's tests gave 2,735 passed, 0 failed, 90 ignored.

## Re-verified 2026-12-24 (`1cec30460`, review of ADR-2262)

`speech_socket_handler.rs`: a socket that has sent any utterance frame is a held-speech socket, so its audio is never taken for a recording; with tests. Nothing this record withdraws returns.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server crate's tests gave 2,740 passed, 0 failed, 90 ignored.

## Re-verified 2026-12-24 (`5f78b4651`, review of ADR-2264 and main taken in)

The speech handler and its tests are as main left them, apart from what ADR-2264 had already changed in `tests/speech_socket_auth.rs`. Nothing this record withdraws returns.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the file's 69 tests pass.

## Re-verified 2026-12-24 (`95f22d017`, outliers and their graph)

Only when a caller's view is taken changed; the cited code holds.

## Re-verified 2026-12-24 (`fbe0625bc`, server tests hide the card)

The cited tests hide the card unless the run asks for it; the cited code is unchanged.

## Re-verified 2026-12-24 (`65870c13f`, ended grabs and own pins)

A grab the server ended keeps its page; own pins can be taken off when the page is hidden.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`995512eea`, the room test)

Only a test cited here changed: missing and hidden pages are not announced, visible ones are.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`be4e7904d`, results judged after the run)

Point 16 names every route; the cited code holds.

## Re-verified 2026-12-24 (`4cccd2b95`, with #132 and main)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b93a5041b`, every whole-graph route has its test)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`37132a939`, answers to a restricted caller)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`speech_socket_handler.rs`: a sentence can be spoken to the socket that asked for it (ADR-2262, decision 10). This is the headset's; nothing that was withdrawn from the browser comes back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2f195c030`, fixes to spoken replies)

`speech_socket_handler.rs` bounds the sound kept for one socket, the older `tts` sound included. Nothing that was withdrawn comes back.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e75449faa`, speech without a proxy)

`speech_socket_auth.rs` gains a test of the older speech; what was withdrawn stays withdrawn.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c80f147ae`, voice on a local network)

`speech_socket_handler.rs` takes one more frame before the sign-in, `challenge`. Nothing withdrawn comes back. A socket signed in with one takes held speech only.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

16 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- 1. The withdrawn features' code is deleted and ADR-2238's table indexes each to the commit that still has it **But:** about 40 paths were looked up; `gpu_semantic_analyzer.rs` stays for a type that live code uses. (`crates/visionclaw-domain/src/ports/gpu_semantic_analyzer.rs`, `src/handlers/workspace_handler.rs`)
- 2. Withdrawn addresses answer 410 with feature_withdrawn and a sentence (`src/handlers/retired_handler.rs:9-48`, `src/api_routes.rs:137`)
- 3. Stress fields, the GPU flag bit and stored settings keep their place, unused (`src/handlers/api_handler/analytics/performance_handlers.rs:66-75`, `crates/visionclaw-domain/src/models/simulation_params.rs:125`)
- 4. Stored settings and files are left in their format (`client/src/features/settings/config/settings.ts:291-296`, `workspaces.json`)
- 5. /ws/speech stays; a typed command that names no agent is refused with the reason (`src/api_routes.rs:74`, `src/handlers/speech_socket_handler.rs`)
- 6. The status chip no longer reports voice (`client/src/features/control-center/status/StatusSurface.tsx`, `voiceSupport.ts`)
- 7. Raw research output and duplicate media are removed (by search)
- Consequence: the page loads no face-tracking code (by search)

## One route for shortest paths, 2026-12-26 at `977f325bd`

One address more is withdrawn by the rule of decision 2: `/api/analytics/sssp/compute`, which answered no distances. It answers 410 and names the route that does. A write is still asked to sign in first. `every_withdrawn_address_says_it_is_gone` covers it.

## Re-verified 2026-12-25 (`4e20c07e2`, one second press)

`tests/speech_socket_auth.rs`: one test more, of a spoken reply to a socket signed in by a challenge. What this record withdraws stays withdrawn.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

The frames for a spoken task are the headset's (ADR-2262). Nothing that was withdrawn comes back.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`912707256`, spoken work needs a confirmation)

Decision 5 stands: `/ws/speech` stays, and a command that names no agent, or names one badly, is refused with that reason. One that names an agent well is now refused too, for want of a confirmation (ADR-2262, decision 15).

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`26c2dd004`, what became of a spoken task)

`/ws/speech` answers `task_propose` with what is odd about an agent's name, and `task_cancel` more exactly (ADR-2262). Browser voice stays withdrawn.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`e735fb4ac`, unused voice modules deleted)

Three unused voice modules are deleted (ADR-2238). `/ws/speech` answers as before. `set_ptt` ignores an `actorDid`, which only they read.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`src/handlers/speech_socket_handler.rs` takes frames for spoken tasks, and the older voice ways are gone. A typed command that names no agent, or names one badly, is still refused with that reason; one that names an agent well is now refused too, because it needs a confirmation. No route was removed, and no caller of the deleted voice modules is left in the source. The clauses hold.
