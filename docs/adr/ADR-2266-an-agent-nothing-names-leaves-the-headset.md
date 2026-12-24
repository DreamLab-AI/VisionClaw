---
id: ADR-2266
title: An agent nothing names for a minute leaves the headset
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 6c7e96ec29755c564e107f652b71c32ff7b6aa8f
verified_paths: [xr-client/rust/src/render_store.rs, xr-client/rust/src/binary_protocol.rs, src/actors/agent_roster_feed.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; a producer that sends an agent's state less than once a minute; the first session on a headset
repo: visionclaw
relates: [ADR-2034, ADR-2109, ADR-2135, ADR-2142]
---

# ADR-2266 — An agent nothing names for a minute leaves the headset

## Context
- The server names every agent on a roster every 5 s, finished ones included, and sends `retired` once when one goes (ADR-2142). An agent on no roster, known only by the actions it sends to the hub, was named once for each action and never again.
- The headset removed an agent only on `retired` or when the demo was stopped. After 30 s without a frame it made a working agent idle and kept it.
- So an agent stayed on show for the rest of the session when `retired` was never sent, or was missed on a connection that stayed up (the server skips a frame for a client whose queue is full); dialling again already cleared the registry, and people saw a worker that no longer existed.
- The desktop drops an agent after 30 s without a frame (`VIRTUAL_AGENT_TTL_MS`).

## Decision
1. An agent that no `0x23` frame has named for 60 s leaves the headset's registry, at work or done, and its body goes with it. `retired` still removes one at once.
2. A frame counts even when its news is old and is dropped as out of order: the agent is there.
3. The minute runs on the headset's own clock, from when the frame arrived. Ageing by the frames' timestamps would let one producer with a fast clock empty the room.
4. The 30 s rule stays: a working agent without evidence goes idle and lets go of its node (ADR-2034).
5. An agent that is named again comes back as a new arrival.
6. The server names the agents it knows only by their actions every 5 s too, on the node of their last action, for 30 minutes after it (`HUB_QUIET_MS`), 64 of them at most (added 2026-12-24, after review). An agent that has stopped to wait for its user is silent, and it is the one people look for; decision 1 alone took it away after a minute. Then it is sent `retired`. The frame layout does not change. They carry its name and never what it said about its work: a frame is hidden by the number of its target alone (ADR-060), the agent moves on, and a number can pass to another page. Clients keep the task they last heard; one that joins later sees the agent without it.
7. After 60 s without an action (`HUB_NO_WORD_MS`) those keep-alives say so: their payload carries `quiet_s`, the seconds since the last action (added 2026-12-24). Nobody knows that such an agent works. The headset gives it a state of its own (`AGENT_NO_WORD`): the badge and the Swarm tab say "no word for 12 min" instead of the task, the body stays at its node and holds still, and there is no beam and no ring. An action puts it back to work at once. An agent on a roster keeps the state its producer gives it, and a finished one is finished.

## Consequences
- A connection lost for over a minute empties the scene of agents. They return with the first frames.
- A producer must name its agents at least once a minute. Both of today's do: the server's feed every 5 s, the demo within about 31 s.
- Nothing tells the server that an agent on no roster has gone, so one that has stands at its last node, for up to 30 minutes, on the desktop as well. The headset says how long it has been silent. The desktop does not read `quiet_s` yet and shows it as working. The server cannot tell it from one that waits. A producer can end it at once with an action whose metadata has `"state": "retired"`, or say `"done"`.
- **Why a key and not another `state`.** A headset from before this reads an unknown state as idle, which would do. The desktop knows only `working`, `done` and `retired`, and takes a frame with any other word for an ordinary action (`agentActionPayload.ts`), so each keep-alive would draw a beam. `done` is false too, and sends the body to the edge of the scene. Clients from before this ignore the key and show what they showed.
- A server restart forgets these agents until they act again.
- **Why not the desktop's 30 s.** A demo agent sends nothing while it rests, which is up to 26 s, and its last frame can be up to 5 s before the rest begins (`agent_demo_director.rs`: `REST_MAX_MS`, `KEEPALIVE_MS`). So it can be silent for about 31 s with nothing lost, and at 30 s its body would now and then vanish and come back. On a slow link more is lost: the server skips a frame for a client whose queue is full, and a headset that lost its connection waits 2 s, 4 s, 8 s and so on before it dials again. 60 s bears a rest and a few such losses.
- Until the desktop waits as long, the two can differ for half a minute, and the desktop can blink a resting demo agent for a second. One time for both means 60 s there, or a server that names resting demo agents too.
- ADR-2109's `server_clock_ms` and ADR-2034's `agent_evidence_counters` lose their doors to Godot, which nothing called (ADR-2238).

## Verification
Unit tests in `xr-client/rust/src/render_store.rs` (`an_agent_nothing_names_any_more_leaves_the_headset`, `a_fast_producer_clock_retires_nobody`) and `binary_protocol.rs` (`a_done_real_agent_is_held_until_a_retired_frame`, an hour of keep-alives; `a_keep_alive_that_says_quiet_shows_the_agent_as_silent_and_an_action_wakes_it`); in `test_agent_choreography.gd` and `test_graph_agents.gd`; in `src/actors/agent_roster_feed.rs` (`an_agent_known_only_by_its_actions_is_named_until_it_has_long_been_quiet`; `what_an_agent_said_about_its_work_is_never_repeated`; `a_finished_agent_and_one_on_a_roster_are_never_reported_silent`) and `agent_beam_actor.rs`. Not seen on a headset or against a running server.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

The changes to `agent_roster_feed.rs` are the ones this record describes. `render_store.rs`: a comment on community 0 and a test; the one-minute rule is untouched.

**The decision holds.** Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

The changes are the ones decision 7 describes.

**The decision holds.** Checked by reading the diff.

## Re-verified 2026-12-24 (`a1f28619c`, review of the headset tidy-up)

`agent_roster_feed.rs` (`fb67c6e86`): the keep-alives of agents known only by their actions carry state, name and silence, never the intent (ADR-2266, decision 6). Main with the Codescape pin is merged in.

**The decision holds.** Checked by reading the diff.

## Re-verified 2026-12-24 (`6c7e96ec2`, the headset's menus)

The Agents list ranks an agent without a word after those that surely wait and before those at work, and says that it may be waiting for its user. `binary_protocol.rs` and `render_store.rs` change nothing about when an agent goes.

**The decision holds.** Checked by reading the diff; `test_swarm_tab.gd` holds the order.
