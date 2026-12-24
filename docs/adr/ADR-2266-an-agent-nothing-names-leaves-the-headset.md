---
id: ADR-2266
title: An agent nothing names for a minute leaves the headset
date: 2026-12-24
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: c0768af8e19a43bcd8f87aed75fc7731f831176c
verified_paths: [xr-client/rust/src/render_store.rs, xr-client/rust/src/binary_protocol.rs]
owner: jjohare
review_trigger: the owner accepts or rejects this record; a producer that sends an agent's state less than once a minute; the first session on a headset
repo: visionclaw
relates: [ADR-2034, ADR-2109, ADR-2135, ADR-2142]
---

# ADR-2266 — An agent nothing names for a minute leaves the headset

## Context
- The server names every agent it holds every 5 s, finished ones included, and sends `retired` once when one goes (ADR-2142).
- The headset removed an agent only on `retired` or when the demo was stopped. After 30 s without a frame it made a working agent idle and kept it.
- So an agent stayed on show for the rest of the session when `retired` was missed (a dropped connection, a server restarted) or never sent, and people saw a worker that no longer existed.
- The desktop drops an agent after 30 s without a frame (`VIRTUAL_AGENT_TTL_MS`).

## Decision
1. An agent that no `0x23` frame has named for 60 s leaves the headset's registry, at work or done, and its body goes with it. `retired` still removes one at once.
2. A frame counts even when its news is old and is dropped as out of order: the agent is there.
3. The minute runs on the headset's own clock, from when the frame arrived. Ageing by the frames' timestamps would let one producer with a fast clock empty the room.
4. The 30 s rule stays: a working agent without evidence goes idle and lets go of its node (ADR-2034).
5. An agent that is named again comes back as a new arrival.

## Consequences
- A connection lost for over a minute empties the scene of agents. They return with the first frames.
- A producer must name its agents at least once a minute. Both of today's do: the roster every 5 s, the demo within 26 s.
- The headset waits twice as long as the desktop, so for half a minute the two can differ. One value for both is the owner's choice.
- ADR-2109's `server_clock_ms` and ADR-2034's `agent_evidence_counters` lose their doors to Godot, which nothing called (ADR-2238).

## Verification
Unit tests in `xr-client/rust/src/render_store.rs` (`an_agent_nothing_names_any_more_leaves_the_headset`, `a_fast_producer_clock_retires_nobody`) and `binary_protocol.rs` (`a_done_real_agent_is_held_until_a_retired_frame`, an hour of keep-alives). Not seen on a headset or against a running server.
