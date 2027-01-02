---
id: ADR-2268
title: Bodies are drawn a part at a time, and badges make room
date: 2026-12-24
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: b9f6800c3a144d1310ed1914561bb5d83d67ed10
verified_paths: [xr-client/scripts/crowd_view.gd, xr-client/scripts/badge_room.gd, xr-client/scripts/person_look.gd, xr-client/scripts/agent_role.gd, xr-client/perf/shipping_scene.gd]
owner: jjohare
review_trigger: the first session on a headset with other people and agents in the room; a body part that needs its own mesh for each person
repo: visionclaw
relates: [ADR-2109, ADR-2135, ADR-2186, ADR-2188, ADR-2238, ADR-2239, ADR-2266]
---

# ADR-2268 — Bodies are drawn a part at a time, and badges make room

> **Accepted, 2026-12-24.** Under the owner's leave to change whatever makes sense, as the coordinator of this work passed it on. The 12 degrees of decision 4 are open until somebody has worn it: they were chosen on a screen.

## Context
- The headset's budget is 50 draw calls and 100 000 triangles a frame (PRD-008). A person cost four calls and an agent four or more, so with five people and ten agents the scene in use took up to 72.
- Agents gather where the work is. Their badges then lay on top of one another and none could be read.
- A body is 0.42 m across. At a node beside the wearer it filled a third of the view and hid the graph it was working on.

## Decision
1. `crowd_view.gd` draws all people and agents, with one MultiMesh for each part: people (head and body in one), hands, cores, role frames with their pointers, glows, gaze cones. The rings on the floor are drawn with the frames, and the dot over somebody who speaks with the glows. A part has a second MultiMesh for faded bodies, which costs nothing while nobody is faded.
2. `avatar.gd` and `agent_avatar.gd` own where a body is and how it looks, and draw nothing. Their parts are plain nodes.
3. How a person or a role looks does not change near by: same shapes, colours, bands and badges. Decision 14 says who is near.
4. An agent's body fills at most 12 degrees of the view (`WIDEST_RAD` in `agent_avatar.gd`; open until somebody has worn it). It has its full size from 2 m on and gets smaller nearer than that; what a ray must hit gets smaller with it. People keep their size and their own fade (ADR-2239).
5. No agent's badge lies on another, on a person's name, or on the label of a node that is held, selected or hovered. `badge_room.gd` gives out the room: first the agent pointed at, then the one looked at, then those that wait for their user (blocked), then the one selected, then the nearest. A badge whose place is taken moves up, then is cut to the name, then is left out, and the badge in its way counts it ("+2"). One that goes first (pointed at, looked at, waiting for its user or selected) tries more places, and if there is neither a free one nor a badge to count it, as beside a person's name, it is shown all the same.
6. A badge keeps its place while that is free, and goes back to a better one only when that has been free for 0.6 s. Places are directions in the room, so turning the head moves nothing.
7. Nodes and bodies do not hide the badge pointed at, looked at or selected, nor that of an agent that waits for its user. Such an agent's keep-alives say `state: "working"` with `blocked: true` and not `state: "blocked"`, which a client that does not know that word would take for an action every 5 s (ADR-2266, decision 8). The desktop reads the key and shows such an agent as blocked too.
8. An unchecked key stays marked with "?" however short the badge is.
9. The titles of other nodes keep clear of names and badges. They are chosen in Rust (ADR-2188, D5), and never in the physics step that places the badges; the other slow chores of the scene take turns in the same way.
10. `perf/shipping_scene.gd` measures every view a second time with five people and ten agents, and fails when that is over budget. It holds all that can be on show at once (also an open palm with its hint, the ring at the node pointed at, a line in the view, and hulls), allows 46 calls so that four stay free, and fails as well when the scene's own allocator says it is over (`frame_budget_pass.gd`, from 95 000 triangles). The dearest views take 38 (2026-12-25). A view that is meant to take more, for something on show only for a while, is named in `OVER_BY_DESIGN` in that file with its calls and the reason; they come out of the four spare ones, and the limit stays 46 for all others. A third time it measures a full room, 64 agents, eight of them done and faded, and 20 people, one speaking (added 2026-12-25: nobody had measured one, and it took 50 to 52 calls). Everything a body can have is then on show at once, so its limits are its own: for each view the calls that were measured and one more, so that a lost saving shows, and 97 000 triangles, which is what was measured first (94 706) and a small margin. Last comes the dearest of these views with all that is there only now and then: gaze cones, faded agents that point, the name of a memory pointed at and a query's route. Its limit is the headset's 50. There the allocator is over its own 95 000 and that is no failure: it has given the graph its least already.
11. A far node is one triangle around its disc instead of a quad of two, as the memory cloud's points already are. The picture is the same. With 13 000 nodes, the far nodes and links alone had left the allocator over its limit, which nothing reported.

12. The scripts tell the engine only of the bodies and texts that changed since the last frame, keep their lists instead of making them anew, and look for the badges' places eight times a second. A badge still moves there in every frame.
13. Hulls that the budget has no room for are left out at once, the smallest clusters first. The scene keeps asking for all of them, and they come back by themselves when there has been room for all of them, or for more of them, and a tenth to spare for 8 s, the pause of the visual extras. Cut again within a minute, they wait twice as long the next time, up to 64 s, so that they do not swing at the edge of the budget. So somebody who goes from a view without room to one with plenty waits about 10 s for them: 2 s until the budget forgets its peak, and the pause. Whoever switches hulls on is answered at once. When some or all have been left out for 3 s, the panel says so and how many are drawn, once each time hulls are switched on (`graph_parity.gd`).

14. Only the nearest five people and ten agents in view have their full shape. Anybody farther off is one simple mesh with the same outline, visor, crown and bands, and two hands without a thumb; an agent beyond the ten is a disc lit as the ball it stands for, with flat ribbons for its frame. Who is near is found out four times a second and whenever the number in view changes, and somebody who is near counts as 15 % nearer, so two do not take turns. Five and ten are the crowd that the shipping check holds to the budget, so that crowd looks as it did. A bar of a role frame is a flat ribbon turned to the wearer, near by too, with the outline the square bar had, so the frames of all agents are one draw. The glow of every agent is the nodes' halo in one triangle, the rings of effects are flat, and beams and beads lost the triangles nobody saw.

**2026-12-30, `b9f6800c3`.** The updated bodies keep the shared draws. The 64-agent, 20-person mesh test uses 13,978 triangles. The shipping fixture checks the selected name in the HUD and includes a synthetic phrase only for the ontology. On HP OpenGL the previous and updated avatars both exceed the full-room draw-call target in the simultaneous case. The target is unchanged. As reported by the author of that change (pull request #246), the full-room stress case peaked at 53 draw calls, and two views missed hulls in both the control and the updated build.

## Consequences
- The number of people and agents no longer changes the number of draw calls. It still changes the triangles: 956 for a person near by and 336 farther off, about 170 to 270 for an agent near by and 30 to 130 farther off (the hoops of the optimiser are the most), and 60 for the ring and the beam while an agent acts.
- 64 agents and 20 people fit in the frame: 46 calls and 93 404 triangles at most with one speaking and eight faded, where they took 147 266 triangles. On top of that a query's route adds two and gaze cones one, which makes 49 of the 50. Faded agents that point, and the name of a memory pointed at, add none: pointers are drawn with the frames, and that name with the other texts. No feed brings an agent with a gaze cone today (`spawn_agent` has no caller but tests and this check). The allocator, whose own limit is 95 000, still calls the overview and the panel over: the graph is already at its least there. So hulls stay away in those views (decision 13).
- A MultiMesh is drawn whole or not at all, so the script leaves out bodies outside a cone of 65 degrees.
- An agent nearer than 2 m no longer looks nearer by its size. Its place in depth still says so.
- A name can be missing. The count says that it is, and looking or pointing brings it.
- All faded bodies of one kind are sorted among themselves only, so two faded people one behind the other may mix in the wrong order.
- At most 128 agents have role frames and pointers; the farthest beyond that keep the core.

## Verification
- GUT, headless: `test_crowd_view.gd` (calls stay the same from 1 to 20 people and agents; place, colour, mark, size and fade of each; those out of sight cost nothing), `test_badge_room.gd` (3, 10 and 20 badges never overlap and those left out are counted; order; no taking turns), `test_agent_avatar.gd` (size near the wearer, badge forms), `test_graph_agents.gd` (the one looked at comes first in the real scene).
- `perf/shipping_scene.gd`, software GL, with everything of decision 10 on show: 46 calls and 82 886 triangles at most with 2 people and 4 agents, 45 and 90 290 with 5 and 10. No view is over the allocator's budget; the crowd's overview comes nearest, with 3 608 triangles to spare.
- The far nodes as quads and as triangles in one still frame, without multisampling as on a headset: 4 pixels of 914 112 differ where the near and far nodes meet, 317 in the overview. With multisampling the edges of the discs differ slightly, and no disc is cut.
- Placing the badges in the full scene, which happens eight times a second in one step, takes 0.9 to 1.2 ms of script time by the reviewer's measurement and 0.2 to 0.6 ms by the author's, both with 5 people and 10 agents. With 20 and 64 it was 3.3 to 4.3 ms and is 2.3 ms since it asks first what a place could touch.
- 64 agents and 20 people, before and after decision 14, software GL, calls and triangles: overview 42 and 147 266, then 45 and 94 642; panel 43 and 147 154, then 46 and 94 530; before the knowledge volume 46 and 92 688, then 49 and 48 985. There the calls come within one of the 50. The same five people and ten agents near and far, side by side, were compared by eye.
- The full room of decision 10, 2026-12-25, software GL, calls and triangles, with one speaking and eight faded: overview 41 and 93 404, panel 43 and 93 186, knowledge 46 and 47 731, ontology 36 and 61 436, codescape 38 and 54 994; the knowledge view with everything at once 49 and 54 533. By the reviewer's measurement that last one had been 51, and 52 with a solid pointer on show too. The ordinary scene takes 38 and 80 831 at most, the crowd 38 and 85 736. Two of the calls saved are the palm gauge's, whose label had not been given the app's font. People, cuffs, rings, dots, frames and faded agents were compared with main by eye.
- Frames and pointers of all six roles, solid and faded, and a route with its rings and the name of a memory, side by side with main: no difference seen. A strut of a hoop now ends where the next begins; while they overlapped, a faded hoop looked dashed.
- The view of the crowd taken out of the scene and put back, hidden and shown, made anew, and the window's buffers made anew by another size and by multisampling: the picture is the same each time. A lost graphics context was not tried; Godot starts again after one.
- A picture of eight people and fourteen agents of every role, state and fade, drawn before and after, differs only by thin edges.
- Not shown: a headset. Whether 12 degrees, the order of the badges and their steadiness suit somebody who walks about needs one, so the implementation is `partial`.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 27 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- Marking a node in the menu chooses titles in the same step that may place badges. (VC-BADGES-SMALL-DRIFT) **Settled at `ada99c829`:** titles are chosen by the next chore.
- A badge pointed at, looked at or selected goes to a better place at once, not after 0.6 s. (VC-BADGES-SMALL-DRIFT) **Settled at `ada99c829`:** it keeps its place that long too.

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- The measured call and triangle counts are as recorded

**Holds**

- crowd_view.gd draws all people and agents with one MultiMesh per part, plus separate far-shape MultiMeshes (`xr-client/scripts/crowd_view.gd`)
- Pointers and floor rings are drawn with the frames, and the speaking dot with the glows (`crowd_view.gd:32`)
- Parts except glows and gaze cones have a second MultiMesh for faded bodies, hidden while nobody is faded (`crowd_view.gd`)
- avatar.gd and agent_avatar.gd draw no body; their parts are plain nodes, and only their labels are text nodes (`xr-client/scenes/Avatar.tscn`, `AgentAvatar.tscn`)
- An agent's body fills at most 12 degrees, is full size from 2 m and shrinks nearer, as does its hit radius (`agent_avatar.gd:173`, `graph_scene.gd:575`)
- People keep their size and their own near fade (`avatar.gd`)
- Badge room goes to the agent pointed at, then looked at, then blocked, then selected, then the nearest (`graph_scene.gd:5756-5765`, `badge_room.gd`)
- Badges avoid badges, names and pinned node labels, except a first-ranked one with no free place or counter (`graph_scene.gd:5774-5785`, `badge_room.gd`)
- A badge moves up, is cut to the name, then left out; a badge in its way counts it, but a person's name does not (`badge_room.gd`)
- A first-ranked badge tries more places than others (`badge_room.gd`)
- Badge places are directions in the room, so turning the head moves nothing (`badge_room.gd`)
- Nodes and bodies do not hide the badge pointed at, looked at, selected or blocked (`badge_room.gd`, `agent_avatar.gd`)
- A blocked agent's keep-alive says state working with blocked: true (`src/actors/agent_roster_feed.rs:253-254`)
- The desktop reads the blocked key and shows such an agent as blocked (`client/src/services/binaryProtocol/agentActionPayload.ts:52`, `store/agentTargetStore.ts:86`)
- An unchecked key stays marked with ? however short the badge is (`agent_avatar.gd:464-466`)
- Ranked node titles keep clear of names and badges and are chosen in Rust (`graph_scene.gd:2349-2388`, `xr-client/rust/src/title_pick.rs`)
- The timed slow chores take turns, one to a step, outside a badge step unless steps last 1/8 s or more (`graph_scene.gd:3858-3866`)
- The shipping check fails a non-full view over 46 calls, 100 000 triangles or the allocator's budget (`xr-client/perf/shipping_scene.gd:36`)
- The full room of 64 agents and 20 people has limits of measured calls plus one, 50 for all at once, 97 000 triangles (`shipping_scene.gd`)
- A far node is one triangle round its disc (`xr-client/scripts/node_lod.gd:39`)
- Scripts send only changed bodies and texts, and place badges eight times a second while they glide every frame (`crowd_view.gd`, `text_batch.gd:295`)
- Hulls without room go first, smallest clusters first, at the next hull rebuild within half a second (`graph_parity.gd`, `xr-client/rust/src/hulls.rs:202-203`)
- Cut hulls return after 8 s with a tenth to spare, doubling up to 64 s if cut again within a minute (`graph_parity.gd`)
- After 3 s of missing hulls the panel says so, once each time they are switched on, when the panel is open (`graph_parity.gd`)
- Only the nearest five people and ten agents in view have the full shape, except faded people, who always do (`crowd_view.gd:41-42`)
- Nearness is ranked four times a second and when the number in view changes, with 15 % in favour of the near (`crowd_view.gd:43-44`)
- Far agents are lit discs, frame bars are flat ribbons near and far, and effect rings are flat (`crowd_view.gd:195`, `agent_core_far.gdshader`)

**Read since, on 2026-12-28.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, two points of drift repaired and one colour (read 2026-12-28).** `badge_room.gd` makes every badge that has a place wait before moving to a better one (decision 6). `graph_scene.gd` queues the choice of titles as a chore, never in the badge step (decision 9). `person_look.gd` changes one of the eight colours, not how a person looks near by or far. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-24, `aa042c04b`.** `perf/shipping_scene.gd` waits, 25 s at most, for hulls that a tighter view before had cut (decision 13), and fails when fewer are drawn than there is room for.
- **2026-12-24, `d7320614c`.** `shipping_scene.gd`: a comment gives the calls of the dearest views, now 44 with the menus of ADR-2270. The Agents list puts a blocked agent first by its own ranking, so the scene no longer sorts for it. All agents leave when the connection is lost. Bodies, badges and hulls are drawn as decided.
- **2026-12-24, `f584eb300`.** Decision 14 is new, and decisions 3, 5 and 9 follow it: far shapes, a first badge that is never lost, titles never in the badges' step.

**Earlier wording.** This entry replaced 8 sections on 2026-12-26; 7 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2268-bodies-are-drawn-a-part-at-a-time-and-badges-make-room.md`; a pointer elsewhere in this record to a re-verification means that text.
