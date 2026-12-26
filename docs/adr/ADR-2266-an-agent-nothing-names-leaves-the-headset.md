---
id: ADR-2266
title: An agent nothing names for a minute leaves the headset
date: 2026-12-24
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [xr-client/rust/src/render_store.rs, xr-client/rust/src/binary_protocol.rs, src/actors/agent_roster_feed.rs]
owner: jjohare
review_trigger: a producer that sends an agent's state less than once a minute; the first session on a headset
repo: visionclaw
relates: [ADR-2034, ADR-2109, ADR-2135, ADR-2142]
---

# ADR-2266 — An agent nothing names for a minute leaves the headset

> **Accepted, 2026-12-24.** Under the owner's leave to change whatever makes sense, as the coordinator of this work passed it on. No headset has shown it yet, so the implementation stays `partial`.

## Context
- The server names every agent on a roster every 5 s, finished ones included, and sends `retired` once when one goes (ADR-2142). An agent on no roster, known only by the actions it sends to the hub, was named once for each action and never again.
- The headset removed an agent only on `retired` or when the demo was stopped. After 30 s without a frame it made a working agent idle and kept it.
- So an agent stayed on show for the rest of the session when `retired` was never sent, or was missed on a connection that stayed up (the server skips a frame for a client whose queue is full); dialling again already cleared the registry, and people saw a worker that no longer existed.
- The desktop dropped an agent after 30 s without a frame (`VIRTUAL_AGENT_TTL_MS`).

## Decision
1. An agent that no `0x23` frame has named for 60 s leaves the headset's registry, at work or done, and its body goes with it. `retired` still removes one at once.
2. A frame counts even when its news is old and is dropped as out of order: the agent is there.
3. The minute runs on the headset's own clock, from when the frame arrived. Ageing by the frames' timestamps would let one producer with a fast clock empty the room.
4. The 30 s rule stays: a working agent without evidence goes idle and lets go of its node (ADR-2034).
5. An agent that is named again comes back as a new arrival.
6. The server names the agents it knows only by their actions every 5 s too, on the node of their last action, for 30 minutes after it (`HUB_QUIET_MS`), 64 of them at most (added 2026-12-24, after review). An agent that has stopped to wait for its user is silent, and it is the one people look for; decision 1 alone took it away after a minute. Then it is sent `retired`. The frame layout does not change. They carry its name and never what it said about its work: a frame is hidden by the number of its target alone (ADR-060), the agent moves on, and a number can pass to another page. Clients keep the task they last heard; one that joins later sees the agent without it.
7. After 60 s without an action (`HUB_NO_WORD_MS`) those keep-alives say so: their payload carries `quiet_s`, the seconds since the last action (added 2026-12-24). Nobody knows that such an agent works. The headset gives it a state of its own (`AGENT_NO_WORD`): the badge and the Swarm tab say "no word for 12 min" instead of the task, the body stays at its node and holds still, and there is no beam and no ring. An action puts it back to work at once. An agent on a roster keeps the state its producer gives it, and a finished one is finished.
8. An agent that says it is `blocked` (or `error`) needs its user, and stays blocked until its next action (added 2026-12-24, after review; before, the next keep-alive called it working). Its own word counts, in the `state` of an action's metadata, and so does its roster's status. Every keep-alive then carries `blocked: true` beside `state: "working"`, for the reason `quiet_s` is a key, and no `quiet_s`: a wait that somebody has explained is not silence. When there are more than 64 of these agents, a blocked one is the last to go. The headset shows it amber with its badge open, puts its badge and its row in the Swarm tab before the others (ADR-2268), and says "blocked" when it joined too late to hear what the agent asks. What it asked stays on show through the keep-alives, which for an agent of the roster carry only its name, until it goes on or says something new; it goes when the agent changes its page, since a keep-alive does not say which page the words were about. That holds after a silence too: a keep-alive for another page does not bring the old question back.
9. The headset counts minutes up to an hour, then says "no word for over an hour". `quiet_s: 0` means that the agent has just acted.

## Consequences
- **A source that has stopped answering** (since 2026-12-25). The server goes on naming its agents every 5 s, so they stay, and no frame says that they are old. The headset reads `sourceSilent` of `GET /api/bots/data` every 10 s while the list of agents is open, and says it there in the desktop's words. Out in the scene nothing marks them. The form of the frames is not changed.
- A lost connection empties the scene and the Agents list of agents at once (since 2026-12-24; before, after a minute or at the next dial), because nobody knows what they do now. They return with the first frames.
- A producer must name its agents at least once a minute. Both of today's do: the server's feed every 5 s, the demo within about 31 s.
- Nothing tells the server that an agent on no roster has gone, so one that has stands at its last node, for up to 30 minutes, on the desktop as well. The headset says how long it has been silent. The desktop says so too: it reads `quiet_s` (nothing above a day, and "under a minute" below 60), draws the agent in slate and does not count it as at work. It reads `blocked: true` as well (decision 8): such an agent is amber-red, stands first in the list and is not counted as at work. The server cannot tell it from one that waits. A producer can end it at once with an action whose metadata has `"state": "retired"`, or say `"done"`.
- **Why a key and not another `state`.** A headset from before this reads an unknown state as idle, which would do. The desktop knows only `working`, `done` and `retired` as a state, and takes a frame with any other word for an ordinary action (`agentActionPayload.ts`), so each keep-alive would draw a beam. `done` is false too, and sends the body to the edge of the scene. Clients from before this ignore the key and show what they showed.
- A server restart forgets these agents until they act again.
- **The headset is not told that a source is silent** (since 2026-12-25). When the Management API or the MCP server stops answering, the server keeps its last roster and goes on naming those agents every 5 s, so the headset shows them as if they were of now. The desktop says how old they are, from `sourceSilent` of `/api/bots/data`. The headset would need it in the frames, and their form is not changed for it now.
- Agents of the MCP server leave with its second empty answer in a row, like any other agent that its producer no longer names (since 2026-12-25; before, they stayed). One empty answer may come from a server that is still loading.
- **Why not the 30 s that the desktop had.** A demo agent sends nothing while it rests, which is up to 26 s, and its last frame can be up to 5 s before the rest begins (`agent_demo_director.rs`: `REST_MAX_MS`, `KEEPALIVE_MS`). So it can be silent for about 31 s with nothing lost, and at 30 s its body would now and then vanish and come back. On a slow link more is lost: the server skips a frame for a client whose queue is full, and a headset that lost its connection waits 2 s, 4 s, 8 s and so on before it dials again. 60 s bears a rest and a few such losses.
- The desktop waits 60 s too since 2026-12-24 (ADR-2142), so both clients let an agent go at the same time.
- ADR-2109's `server_clock_ms` and ADR-2034's `agent_evidence_counters` lose their doors to Godot, which nothing called (ADR-2238).

## Verification
Unit tests in `xr-client/rust/src/render_store.rs` (`an_agent_nothing_names_any_more_leaves_the_headset`, `a_fast_producer_clock_retires_nobody`) and `binary_protocol.rs` (`a_done_real_agent_is_held_until_a_retired_frame`, an hour of keep-alives; `a_keep_alive_that_says_quiet_shows_the_agent_as_silent_and_an_action_wakes_it`, `a_blocked_agent_stays_blocked_through_the_keep_alives_until_it_acts`); in `test_agent_choreography.gd` and `test_graph_agents.gd`; in `src/actors/agent_roster_feed.rs` (`an_agent_known_only_by_its_actions_is_named_until_it_has_long_been_quiet`; `what_an_agent_said_about_its_work_is_never_repeated`; `a_finished_agent_and_one_on_a_roster_are_never_reported_silent`) and `agent_beam_actor.rs`. Not seen on a headset or against a running server.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

The changes to `agent_roster_feed.rs` are the ones this record describes. `render_store.rs`: a comment on community 0 and a test; the one-minute rule is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

The changes are the ones decision 7 describes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`a1f28619c`, review of the headset tidy-up)

`agent_roster_feed.rs` (`fb67c6e86`): the keep-alives of agents known only by their actions carry state, name and silence, never the intent (ADR-2266, decision 6). Main with the Codescape pin is merged in.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

The changes are the ones decisions 8 and 9 describe.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`935a0726a`, hulls come back after a partial cut)

`binary_protocol.rs`: the dictionary of a hull mesh says how many clusters there are. How agents' frames are read is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The Agents list ranks an agent without a word after those that surely wait and before those at work, and says that it may be waiting for its user. The headset lets go of all agents when the connection is lost, as the consequences now say, where it waited a minute or for the next dial.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; `test_swarm_tab.gd` holds the order, `test_graph_agents.gd` the lost connection.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

Decision 8 gained its last sentence: a question stays through the keep-alives and goes with the page.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`cc4cb2e7d`, the headset names the page)

`binary_protocol.rs` and `render_store.rs`: outbound layout messages and one lookup. When an agent leaves is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

Decision 8 gained its last sentence: a question does not come back at another page after a silence. When an agent leaves is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2a69fcffa`, pointers with the frames, a route in two calls)

`binary_protocol.rs`: a test for decision 8, with the frames that can bring a question. The code is untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c3c477cb8`, figures of agents that nobody measured)

`agent_roster_feed.rs`: only the record for `/api/bots/data` changed, which leaves out figures nobody told. Frames, keep-alives and when an agent leaves are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`52a604146`, agents that leave and sources that stop)

One comment in `xr-client/rust/src/binary_protocol.rs` names the desktop's payload reader by its present name. No code changed. The feed is untouched; the consequences now say that the headset is not told of a silent source, and when MCP agents leave.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Every clause in force holds in the source.** 24 clauses hold, 0 differ, 0 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

12 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Holds**

- D1a: an agent that no frame has named for over 60 s leaves the headset registry, whatever its status (`xr-client/rust/src/render_store.rs:472`, `binary_protocol.rs:1566`)
- D1b: its body goes with it, at the next reconcile (about 4 times a second) (`xr-client/scripts/graph_scene.gd:5496-5525`)
- D1c: a `retired` frame removes the agent at once (`render_store.rs:1179-1181`)
- D2: a frame dropped as out of order still counts as hearing from the agent (`render_store.rs`)
- D3: the minute runs on the headset's own clock from when the frame is processed, not on frame timestamps (`binary_protocol.rs:1479-1482`, `render_store.rs:1059`)
- D4: a working or blocked agent without fresh evidence for 30 s goes idle and drops its node (`render_store.rs:467`)
- D5: an agent named again after leaving comes back as a new arrival (`render_store.rs:1267-1277`, `graph_scene.gd:5505`)
- D6a: the server names agents known only by their actions every 5 s, on their last node, for 30 min, then retires them (`src/actors/agent_roster_feed.rs:66`, `agent_beam_actor.rs:190-200`)
- D6b: at most 64 such agents are named (`agent_roster_feed.rs:77`)
- D6c: those keep-alives carry the agent's name and state, never what it said about its work (`agent_roster_feed.rs:435-445`)
- D7a: after 60 s without an action they carry quiet_s, unless the agent is blocked, done or on a roster (`agent_roster_feed.rs:441-445`)
- D7b: the headset shows such an agent as "no word for N min", still at its node, with no beam and no ring (`render_store.rs:1204-1220`, `agent_choreography.gd:169`)
- D7c: an action puts a silent agent back to work at once (`render_store.rs`, `binary_protocol.rs:3054`)
- D8a: an agent blocked by its own word stays so until its next action; by roster status, until the roster changes (`agent_roster_feed.rs:146-148`)
- D8b: keep-alives of a blocked agent carry blocked: true beside state working, and no quiet_s (`agent_roster_feed.rs:253-255`)
- D8c: over the limit of 64, a blocked agent is the last to be retired (`agent_roster_feed.rs:465-476`)
- D8d: a blocked agent is amber with its badge open; only a badge looked at or pointed at is placed before it (`graph_scene.gd:5678-5685`, `agent_avatar.gd:34`)
- D8e: a blocked agent's row comes before other agents in the list, after any decisions asked for (`xr-client/scripts/hud_agents_pages.gd:15`, `test_swarm_tab.gd:37`)
- D8f: a headset that never heard the question shows "blocked" (`render_store.rs:1250-1256`)
- D8g: the question stays through keep-alives, ends when the agent goes on or changes page, also after a silence (`binary_protocol.rs:1110-1140`)
- D9: minutes count up to an hour, then "no word for over an hour"; quiet_s 0 means just acted (`render_store.rs:1205-1207`, `binary_protocol.rs:3223`)
- Consequence: losing the connection to the server empties the headset's agents at once (`graph_scene.gd:6010-6014`)
- Consequence: the headset polls sourceSilent every 10 s while agents are listed; nothing in the scene marks it (`xr-client/scripts/graph_parity.gd:114-117`)
- Consequence: the desktop also waits 60 s, and shows silent and blocked agents as not at work, blocked first (`client/src/features/bots/virtualAgents.ts:17`, `agentState.ts:13`)
