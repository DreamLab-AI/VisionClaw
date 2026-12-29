---
id: ADR-2247
title: Withdraw features that no screen offers
date: 2026-12-23
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: a0cebbd7d54d8ffbdb24b1f9bfc5103b4c40512c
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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 8 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- 1. The withdrawn features' code is deleted and ADR-2238's table indexes each to the commit that still has it **But:** about 40 paths were looked up; `gpu_semantic_analyzer.rs` stays for a type that live code uses. (`crates/visionclaw-domain/src/ports/gpu_semantic_analyzer.rs`, `src/handlers/workspace_handler.rs`)
- 2. Withdrawn addresses answer 410 with feature_withdrawn and a sentence (`src/handlers/retired_handler.rs:9-48`, `src/api_routes.rs:137`)
- 3. Stress fields, the GPU flag bit and stored settings keep their place, unused (`src/handlers/api_handler/analytics/performance_handlers.rs:66-75`, `crates/visionclaw-domain/src/models/simulation_params.rs:125`)
- 4. Stored settings and files are left in their format (`client/src/features/settings/config/settings.ts:291-296`, `workspaces.json`)
- 5. /ws/speech stays; a typed command that names no agent is refused with the reason (`src/api_routes.rs:74`, `src/handlers/speech_socket_handler.rs`)
- 6. The status chip no longer reports voice (`client/src/features/control-center/status/StatusSurface.tsx`, `voiceSupport.ts`)
- 7. Raw research output and duplicate media are removed (by search)
- Consequence: the page loads no face-tracking code (by search)

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`d40acfde3`.** `src/handlers/speech_socket_handler.rs` takes frames for spoken tasks, and the older voice ways are gone. A typed command that names no agent, or names one badly, is still refused with that reason; one that names an agent well is now refused too, because it needs a confirmation. No route was removed, and no caller of the deleted voice modules is left in the source. The clauses hold.
- **`7e3f4b48e`, more addresses answer 410 (read on 2026-12-28).** `retired_handler.rs` also answers for the constraint addresses that read or wrote nothing and, under ADR-2238, for the relay and multi-MCP sockets, with the same `410` and `feature_withdrawn`; the multi-MCP address and the constraint writes still ask who is calling. The analytics scope's `GET /constraints` is one of them; the stress fields are untouched. `/ws/speech` signs the development token in as `dev-user`, and its refusal of a command without a confirmed agent is unchanged. The tests of the relay are gone with it. The clauses hold.
- **`19027a6b4`, speaking asks the voice level (read on 2026-12-28).** `speech_socket_handler.rs` takes its level from `voice_authority::VOICE_LEVEL`, which is `WriteGraph`, the level it had. `/ws/speech` stays and refuses a command that names no agent as before. The clauses hold.
- **`9bb6e66ef`, one more argument in a test (read on 2026-12-29).** `tests/speech_socket_auth.rs` passes `None` for the co-analysis routes that `api_routes::mount` now takes. No withdrawn address and no check of the speech socket changed. The clauses hold.
- **`a0cebbd7d`, an open question in a shared room (read on 2026-12-29).** `tests/speech_socket_auth.rs` sets one new field of the presence state to none. No withdrawn address came back. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-25, `9f5b4b73c`.** `speech_socket_handler.rs`: a sentence can be spoken to the socket that asked for it (ADR-2262, decision 10). This is the headset's; nothing that was withdrawn from the browser comes back.
- **2026-12-25, `c80f147ae`.** `speech_socket_handler.rs` takes one more frame before the sign-in, `challenge`. Nothing withdrawn comes back. A socket signed in with one takes held speech only.
- **2026-12-25, `912707256`.** Decision 5 stands: `/ws/speech` stays, and a command that names no agent, or names one badly, is refused with that reason. One that names an agent well is now refused too, for want of a confirmation (ADR-2262, decision 15).
- **2026-12-25, `e735fb4ac`.** Three unused voice modules are deleted (ADR-2238). `/ws/speech` answers as before. `set_ptt` ignores an `actorDid`, which only they read.

**Earlier wording.** This entry replaced 27 sections on 2026-12-26; 21 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2247-withdraw-features-no-screen-offers.md`; a pointer elsewhere in this record to a re-verification means that text.

## One route for shortest paths, 2026-12-26 at `977f325bd`

One address more is withdrawn by the rule of decision 2: `/api/analytics/sssp/compute`, which answered no distances. It answers 410 and names the route that does. A write is still asked to sign in first. `every_withdrawn_address_says_it_is_gone` covers it.
