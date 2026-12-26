---
id: ADR-2251
title: A client without the position stream asks for the layout again
date: 2026-12-24
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 6de248a30a399cd20df31f06eefca1435799cb38
verified_paths: [client/src/features/graph/managers/dataManager/layoutFollow.ts, client/src/features/graph/managers/dataManager/restClient.ts, client/src/features/graph/hooks/useCameraAutoFit.ts, src/handlers/api_handler/graph/mod.rs, client/src/features/graph/managers/graphDataManager.ts, client/src/features/graph/managers/graphWorkerProxy.ts, client/src/features/graph/workers/graph.worker.ts]
relates: [ADR-2141, ADR-2243]
owner: jjohare
review_trigger: "The stream is opened to signed-out visitors; the repeated reads show up in server load; the server reports rest for a large layout."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "Vitest unit tests and software-rendered captures of the live corpus against a stub server replaying recorded layout steps, with /wss refused. Cost measured on a serialise-and-compress harness holding the recorded graph, not on the server. Not run against a real server or on a real GPU."
---

# ADR-2251 — A client without the position stream asks for the layout again

## Context
Under public reads a signed-out visitor may read the graph, but `/wss` refuses them. `GET /api/graph/data` was therefore their only source of positions, and it was read once. Just after a server start it answers with a layout that has barely begun, and that picture stayed until a reload.
On a page without shared memory (not cross-origin isolated) even that answer was not drawn, because the renderer waited for a stream frame.

## Decision
- While the stream is down, the desktop client asks `GET /api/graph/data?positions_only=true` after a load, 5, 15, 40 and 100 seconds after the answer before. It never asks more than four times for one load.
- `positions_only=true` answers the caller's nodes without edges or metadata, behind the same visibility gate and in the same shape. The repeat sends no population or node filter, so that no held node is left behind. It is not retried at once when it fails.
- It stops early when the server reports a measured settled layout, when nodes moved on average no more than 2% of their mean distance from the centre between two answers, when the stream is up, or when the read is refused (401, 403). "Settled" with zero counters is not a measurement: the server may say so when it has no physics telemetry.
- It waits while the tab is hidden, and after a failure without an HTTP answer while the browser is offline. `navigator.onLine` alone is not trusted. It does not ask when asking would open the signer's prompt.
- A repeated answer only moves nodes the client already holds, matched by id and label. It adds, removes and filters nothing. A later full load moves held nodes the same way. A camera the user has not touched since its last fit follows.
- When the stream is up it owns positions; a late REST answer is dropped. Once a look has found the stream up, a later drop does not start the follow again: the visitor holds positions from the stream, the socket reconnects by itself, and every client asking at once when a server drops them all would add load at the worst moment. The next graph load starts a new follow if the stream is still down.
- The topology load and each streamed frame give the renderer positions with or without shared memory.
- `/wss` stays closed to signed-out visitors, and no wire format changes.

## Consequences
- A visitor who opens the page during start-up ends on the finished layout without a reload.
- The first load is unchanged: on the recorded graph (9,909 nodes, 179,996 edges) 50 MB of JSON, 7.9 MB with brotli or 9.0 MB with gzip, 330 ms to parse. A repeat is 2.5 MB, 0.6 to 0.8 MB compressed, 22 ms. Fifty at once cost about 15 to 19 CPU seconds and 1.2 to 1.5 GB of memory at peak, against 51 to 87 CPU seconds and 4 to 6 GB for whole-graph reads.
- A large running layout is not reported as settled, so `/api/graph/settlement` cannot save a repeat that the first answer's own `settlementState` does not.
- A server without `positions_only` ignores it and sends the whole graph.
- After the last repeat the visitor sees no further changes until a reload, and the signed-out notice says so.
- A layout slower than about 160 seconds is left at the last answer. A layout that moves under 2% in one gap is taken for finished.

## Verification
`npx vitest run src/features/graph src/components` in `client/` and `cargo test -p visionclaw-server --lib -- positions_only` at `verified_commit`. Captures with the recorded graph and layout steps against a stub server, `/wss` refused, with and without shared memory: the client asked with `positions_only` and ended on the gathered layout.

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b00727da4`, the desktop after a reconnect)

`graphDataManager.ts`: a successful REST load also settles the doubt that a reconnect or `graphUpdated` raises. A later drop of the stream still starts no follow; after the reconnect the desktop loads the graph once if it does not hold the server's, spread over 0.5 to 3 s.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`3ad9e187a`, sign-out and withdrawn pages)

`graphDataManager.ts`, `restClient.ts`: loads are numbered and an older answer is left out; a 401 or 403 ends the stay and every follow with it; polls and retries ask first whether the signer would open its window, as the follow already did.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`da419449e`, what waits when the person changes)

`graphDataManager.ts`: the load for unknown nodes asks first whether the signer would open its window, and looks again after its pause if so. The follow is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`14608fccb`, An engine that stops is told, and a changed force starts it again)

After five failed steps in a row, or a layout that ran away, the settlement answer has engineFailed and the desktop says Layout stopped. A changed force now clears the failed mark; before, it gave one step and the layout stood still for good.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`useCameraAutoFit.ts` reads the cloud's `radiusInGraphs` in place of `cloudScale`. When the layout is asked for is unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. The governed files were changed on one side only.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`3519d59f4`, feat(client): Fit frames what a filter leaves)

While a clause of Explore is active the dock's button reads Fit matches and frames the nodes that pass.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`793521f42`, fix(client): Fit matches frames the rows the Explore panel counts)

From the review of 216e4ed8a: the camera followed a changed filter, a shown path or an all-passing clause
left the button without effect, and the tests did not notice an inverted mask.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 11 clauses hold, 2 differ, 1 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

11 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Four is the number of steps, not of requests: one that failed offline or was interrupted is repeated. (VC-RECORDS-WORDING)
- It does not stop early when nothing moved at all or movement is not measured. Tests pin that on purpose. (VC-RECORDS-WORDING)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Each streamed frame gives the renderer positions with or without shared memory

**Holds**

- While the stream is down, the client asks positions_only=true 5, 15, 40 and 100 s after the answer before (`client/src/features/graph/managers/dataManager/layoutFollow.ts:12`, `restClient.ts:69-71`)
- positions_only answers the caller's nodes without edges or metadata, behind the same gate, in the same shape (`src/handlers/api_handler/graph/mod.rs:113`)
- The repeat sends no population or node filter and is not retried at once (`graphDataManager.ts:301-313`, `restClient.ts:49`)
- It stops early on a measured settled layout; zero counters are not a measurement (`layoutFollow.ts:30-31`)
- It stops when the stream is up or the read is refused with 401 or 403 (`layoutFollow.ts:109`)
- It waits while the tab is hidden, and after a failure without an HTTP answer while offline; onLine alone is not trusted (`layoutFollow.ts:111`)
- It does not ask when asking would open the signer's prompt (`dataManager/mayAsk.ts`, `layoutFollow.ts:109`)
- A repeat only moves nodes already held, matched by id and label; a later full load does the same; an untouched camera follows (`graphDataManager.ts`, `graph.worker.ts:216-234`)
- The stream owns positions when up; a late REST answer is dropped; a later drop does not restart the follow, the next load does (`layoutFollow.ts:109`)
- The topology load gives the renderer positions with or without shared memory (`graphWorkerProxy.ts`)
- /wss stays closed to signed-out visitors **But:** except a development build with insecure defaults allowed. (`src/handlers/socket_flow_handler/ws_upgrade.rs`)

## Small repairs, 2026-12-26 at `6de248a30`

`graphWorkerProxy.ts` and `graph.worker.ts` lost the worker's own pins, which nothing called. The follow of the layout, its times and its rules for moving held nodes do not use them. The clauses hold.
