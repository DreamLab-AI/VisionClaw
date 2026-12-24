---
id: ADR-2251
title: A client without the position stream asks for the layout again
date: 2026-12-24
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: c80dfaa10e3b3a7a37eaea4fb78eecc8f8473d31
verified_paths: [client/src/features/graph/managers/dataManager/layoutFollow.ts, client/src/features/graph/managers/graphDataManager.ts, client/src/features/graph/managers/graphWorkerProxy.ts, client/src/features/graph/workers/graph.worker.ts]
relates: [ADR-2141, ADR-2243]
owner: jjohare
review_trigger: "The stream is opened to signed-out visitors; a light read of display-space positions exists; the repeated reads show up in server load."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "Vitest unit tests and software-rendered captures of the live corpus against a stub server replaying recorded layout steps, with /wss refused. Not run against a real server or on a real GPU; server load not measured."
---

# ADR-2251 — A client without the position stream asks for the layout again

## Context
Under public reads a signed-out visitor may read the graph, but `/wss` refuses them. `GET /api/graph/data` was therefore their only source of positions, and it was read once. Just after a server start it answers with a layout that has barely begun, and that picture stayed until a reload.
On a page without shared memory (not cross-origin isolated) even that answer was not drawn, because the renderer waited for a stream frame.

## Decision
- While the stream is down, the desktop client repeats `GET /api/graph/data` after a load, 5, 15, 40 and 100 seconds after the answer before. It never asks more than four times for one load.
- It stops early when the server reports a measured settled layout, when nodes moved on average no more than 2% of their mean distance from the centre between two answers, or when the stream is up. "Settled" with zero counters is not a measurement: the server may say so when it has no physics telemetry.
- A repeated answer only moves nodes the client already holds, matched by id and label. It adds, removes and filters nothing.
- When the stream is up it owns positions; a late REST answer is dropped.
- The topology load gives the renderer its positions with or without shared memory.
- `/wss` stays closed to signed-out visitors, and no wire format changes.

## Consequences
- A visitor who opens the page during start-up ends on the finished layout without a reload.
- Each repeat is a whole graph read (tens of MB of JSON before compression on the live corpus), so many visitors arriving during a layout cost the server up to five reads each. A light read of display-space positions would cut this; it would be a new read path and is not part of this record.
- After the last repeat the visitor sees no further changes until a reload, and the signed-out notice says so.
- A layout slower than about 160 seconds is left at the last answer.

## Verification
`npx vitest run src/features/graph/managers/__tests__/layoutFollow.test.ts src/features/graph/__tests__/positionsWithoutStream.test.ts` in `client/` at `verified_commit`. Captures before and after with the live corpus: without shared memory the canvas went from empty to the graph; with recorded layout steps the picture went from the first snapshot to the gathered layout.
