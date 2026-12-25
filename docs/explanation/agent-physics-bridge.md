---
title: Agent-to-Physics State Bridge
description: How agents reach the scene. They are not graph nodes and take no part in the physics. Presence and state ride 0x23 frames, and both clients draw the agent from the registry those frames feed.
category: explanation
difficulty-level: advanced
updated-date: 2026-11-01
---

# Agents and the physics: there is no bridge

An agent is **not a graph node**. It has no position on the position stream, no spring force, and no
place in the GPU simulation. The older design in which agents entered the force graph as flagged
nodes (and `BotsNode`, `BotsVisualization` and `BotsDataContext` drew them) is gone. Governing
records: ADR-2142 (the agent pathway), ADR-2135 (the done run) and ADR-2109 (the headset registry).

## What carries an agent

| Concern | Carrier |
|---|---|
| Presence and state (`working`, `done`, `retired`, plus `intent` and `name`) | `0x23 AGENT_ACTION` frames whose JSON payload has a `state` key. Clients draw no beam for them |
| Work (which node it acts on) | an ordinary `0x23` action frame; the beam runs from the agent to the target node |
| Roster fields (type, status, load) | `/bots/data`, the server's `RosterFeed` view (`src/actors/agent_roster_feed.rs`), keyed by the agent's bare wire id |
| Identity | wire id `AGENT_NODE_FLAG | REAL_AGENT_BASE | h` for a real agent (`h` from the content address of its upstream id), `0xD001..0xD0FF` for the demo. Both are disjoint from compact graph node ids |

Two producers write the frames: the roster feed (real agents) and the demo director. Every frame for
one agent passes one strictly-increasing timestamp guard.

## What each client does with them

- **Desktop.** `agentTargetStore` is the one registry. `agentMarkerPass` derives one marker per
  registered agent per frame: beside its target node, or on the centre ring when it has none. The
  marker map is the only agent position path: markers, nameplate, trail, collaboration edges, payment
  labels and the beam source read it. Agents are not in the drawn-positions array.
  A marker is never drawn smaller than 5 px in radius, and eight agents keep their names at any
  distance, raised where one would cover another or a label, so agents at work can be found from the
  overview. With more than eight, the selected agent, the blocked and those that acted last have the
  places, each kept for two minutes after an action (`namedAgents.ts`), and the Agents button says how
  many have none. A name is cut at 160 px; the list
  and the card have it in full, and a demo agent carries its mark wherever it is named.
  A keep-alive with `quiet_s` (ADR-2266: no action for a minute or more) shows the agent as "no word
  for 12 min" in place of its task: slate marker, no beam, not counted as at work, still at its node.
  The next action brings it back.
  A keep-alive with `blocked: true` (the agent cannot go on without its user) shows it as "blocked":
  amber-red marker, no beam, first in the list and, after the selected one, for a name. It also ends
  with the next action.
  The activity record (`agentActivityStore`) holds the last 200 actions of all agents. It is shown in
  Agent Ops, where an action repeated within five minutes of the last is one line with a count, and per
  node in the node panel, from the same runs (`activityRuns.ts`). What agents said is dropped when the
  server says that the graph changed, or when a load shows a number with another page
  (`useForgetPages.ts`): the words would otherwise stand under a page they were not about. An agent's
  work node is forgotten with a renumbering too, until its next frame. The lines of a page that is only
  hidden by a filter stay. From the server's signal, or a reconnect, until the present graph is in, new
  actions are held back (`agentActionDispatch.ts`); only that the agent is there, and its state, is shown.
- **Headset.** `RenderStore`'s agent registry and `agent_choreography.gd` embody the agent. The beam
  starts at the embodiment anchor and nowhere else; an agent without an anchor has no beam.

## The done run

A finished agent eases out to the scene edge in `AGENT_EDGE_SECONDS` = 30 s and holds there until it
leaves the roster, at which point the server sends `retired` and both clients remove it. No client
timer ends the hold. The closed form and the shared constants are in ADR-2135.

## Where to look

- `client/src/features/bots/agentMarkerPass.ts`, `client/src/store/agentTargetStore.ts`; `client/src/features/graph/utils/agentNudge.ts`
- `xr-client/scripts/agent_choreography.gd`; `xr-client/rust/src/render_store.rs` (`build_beam_buffer`)
- `src/actors/agent_roster_feed.rs`, `src/actors/agent_beam_actor.rs`
- Fixture shared by the server, XR and desktop tests: `tests/fixtures/agents/real-agent-frames.v1.json`
