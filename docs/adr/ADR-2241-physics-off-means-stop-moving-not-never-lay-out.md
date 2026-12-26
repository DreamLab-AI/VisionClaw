---
id: ADR-2241
title: Physics off means stop moving, not never lay out
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2140, ADR-2169]
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/actors/gpu/force_compute_actor.rs, src/actors/physics_orchestrator_actor.rs, src/actors/messages/physics_messages.rs]
owner: jjohare
review_trigger: node positions being saved across restarts (the seed would then be an arrangement), or a graph on which 2,400 steps are visibly too few
repo: visionclaw
domain: PROTOCOL-registry
evidence_class: source+test
acceptance_boundary: unit tests of both actors, one boot of both on a real GPU with a 300-node graph, and the force actor alone stepped over the 9,909-node graph; no server has started with it, and neither a browser nor a headset has shown it
---

# ADR-2241 — Physics off means stop moving, not never lay out

## Context

`physics.enabled` is the dock's Physics switch. Older builds stored it and ignored it, so a stored
`false` may be common and may never have been noticed. The server now obeys it, at boot included
(ADR-2140). Node positions are not saved, so a server that starts with `false` showed the random seed
positions for ever: a tangle that looks like a fault.

## Decision

1. **A graph that has not been laid out gets one initial layout even if physics is off.** Then the
   engine freezes and publishes the resting frame. The stored value is not changed.
2. **The GPU actor decides.** It holds the positions, so it alone knows whether they have been laid
   out (`laid_out`, `is_arranging` in `force_compute_actor.rs`). It tells the orchestrator, which
   schedules the steps, with the internal message `InitialLayout { running }`. The knowledge dies with
   the positions: a restarted GPU actor lays the graph out again.
3. **It ends** at rest (the settled counter of the telemetry), after `INITIAL_LAYOUT_STEPS` = 2,400
   steps, or when the divergence breaker trips. On the live graph (9,909 nodes, 179,996 links, about
   57 steps a second) kinetic energy per node was 118, 7.4, 2.2 and 1.5 at steps 395, 1,089, 1,766 and
   2,445. The descent is over by about step 1,800; the bound adds a third for graphs that settle more
   slowly. Energy flattens far above the rest threshold, so on a large graph the bound is the normal
   end. It counts steps, not seconds: a slow card takes longer, but does not stop half way.
4. **The user's action wins at once.** Switching on during the initial layout carries on as normal
   running. Switching off then, or at any time while physics is on and a graph is loaded, freezes
   there, however far the layout has come. The first parameters a new GPU actor receives are the
   stored ones, so an "off" in them is not such an action.
5. **Nothing else ends or extends it.** Settings writes, holds, resumes and settle modes act as they do
   with physics on, within the same bound. Repeated failed steps stop it through the degraded state,
   as they stop a normal run; clients are then told it is off, and a later resume carries it on.
6. **Graph changes.** A frozen layout keeps every node it had and seeds the new ones, as before. If it
   keeps none, the new graph gets an initial layout. A change during an initial layout keeps the places
   reached so far and starts the bound again only if more than half of the nodes are new.
7. **A layout reset while physics is off** leaves a random sphere, so it is followed by an initial
   layout.
8. **Status uses existing fields.** `physicsRunning` true with `isSettled` false is arranging;
   `physicsRunning` false with `isSettled` true is off. No wire, settings or API format changes.

## Consequences

- After a start with physics off the graph moves for a time while the switch shows off. The status
  flyout reads "Settling", then "Paused".
- To stop an initial layout early, switch physics on and off again.
- A few pages laid out and frozen before a much larger import arrives leave the import on its seed
  positions, because one kept node is enough to keep the freeze. Switching physics on lays it out.
- ADR-2169 item 12 holds once the graph is laid out. During an initial layout its items 3 to 9 apply.
- While frozen the orchestrator now also retries a GPU initialisation that failed without an answer,
  after the same 30 s as with physics on. Before, only a running layout retried it.

## Verification

- `freeze_tests` and `freeze_switch_tests` cover the bound, rest, divergence, the switch in both
  directions, both orders of its arrival, and the retried initialisation.
- On a GPU, `a_boot_with_physics_stored_off_lays_the_graph_out_once_and_freezes` (ignored by default)
  boots both actors as the server does, graph last. Before the change it failed with 0 steps run. With
  it, 2,400 steps took about 44 s, and energy per node fell from about 800 (2 s after
  the start) to 0.09.
- The same test then resets the layout, sees it arranged again, and ends that by switching physics
  on and off.
- The 9,909-node graph (179,996 links) from random seeds, stored physics settings, force actor only,
  two seeds (RTX A6000, about 17 s for 2,400 steps): kinetic energy per node was 50, 5.3, 2.0, 1.2
  and 0.6 at steps 600, 1,200, 1,800, 2,400 and 4,800. Mean link length over mean node distance, lower
  being tighter, was 0.60, 0.59, 0.57, 0.57 and 0.54. The second 2,400 steps gain little.
- The same boot with the first GPU initialisation made to fail was run once by hand: the retry came
  after 30 s and the layout then ran to its end.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

Main now groups a loaded graph once, eight seconds after the load (ADR-2244), which can fall inside the initial layout. Both take the engine's lock: a step waits for the grouping run and then carries on, and only a step that ran is counted. Read in the code, not run on a server.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

ADR-2252 amends two items and is what this record's review trigger named. Item 2: a restarted actor takes up the saved layout, and lays the graph out only if there is none. Item 6: a graph that is mostly new is laid out, where before any kept page prevented it. The rest stands: a frozen layout does not move.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A position read-back from before a graph change is dropped, and a renamed page re-uploads the graph (ADR-2252). A stored "physics off" that arrives after the graph no longer lays a restored, finished layout out again. A frozen layout does not move.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`40ec52979`, second review)

A mostly new graph that replaces a restored one before the stored "physics off" arrives is laid out (ADR-2252). That follows item 6: a mostly new graph is laid out. A frozen layout still does not move.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`45242ca9a`, the review's findings)

A pin that ends frees its index on the device, a hold ends with physics off too, and a first load that succeeds after a failed one says it is loading (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`799f2324b`, community search beside the layout)

The community search runs on a copy of the links while the layout goes on (ADR-2061, amendment of 2026-12-24). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8980050aa`, GPU tests run on request)

The cited tests ask for the GPU through test_device; the cited code is unchanged.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`29dd105c5`, the layout is saved first at a stop)

## Re-verified 2026-12-24 (`aa3aea1f7`, a pin that changes nothing gives no impulse)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`85ab3f562`, the second candidate)

## Re-verified 2026-12-24 (`30743e646`, sizes told by the caller's view)

The cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4237fed0b`, ontology totals)

Totals over the whole ontology store go to those who see all of it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`69ff58e4d`, Say nothing about what nobody measures)

Unmeasured GPU, frame and network figures and the inference depth are null instead of zero or made up; the fields stay. The ontology browser no longer asks for ever when there is nothing or an error, and the inferred links stay when the server cannot answer.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8325de27e`, Try for an engine ever more rarely)

Without a card the attempts have a growing pause, the log stays quiet and the desktop says that the layout stands still. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`42b26ed65`, Try for an engine ever more rarely)

The pause grows to a minute also where the supervisor sends the same address again. What these records decide is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`844e6761b`, A replaced engine actor is asked at once, and the log says less)

The stored address goes to debug; the document says what the log has; the test covers a GPU actor the supervisor replaced.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`14608fccb`, An engine that stops is told, and a changed force starts it again)

After five failed steps in a row, or a layout that ran away, the settlement answer has engineFailed and the desktop says Layout stopped. A changed force now clears the failed mark; before, it gave one step and the layout stood still for good.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`5c1bbf186`, Whatever wakes a layout gives a stopped one a new attempt)

A layout that ran away or whose engine kept failing stays stopped until something is changed. Two ways to
change something did not reach it: a write of the damping alone, and parameters that reached the
orchestrator before the card. Now every wake lets it start again from its last good positions, and new
positions (a reset, an upload, another graph) are kept. The card's actor is told when the orchestrator
gives up, so there is one count, and with physics switched off the status says paused. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`18d6610f7`, A layout that ran away gets its good positions back before it steps again)

When the card was busy at the moment of recovery, the halt was cleared and the layout went on from the bad
positions. The recovery now stays due until it is done.
A changed setting starts the count of failed steps and of bad frames again; a moved pin does not, or frequent
wakes would keep the breaker from tripping. The desktop says "Standing still" where nobody paused anything.
A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b00545810`, A start without a driver does no harm, and every changed setting gives a stopped layout its full attempts)

Where the CUDA toolkit is installed without a driver, its stub library cannot put an error into words, and
formatting one panicked: the layout actor was restarted for ever and engineMissing stayed false. The first call
now prints its error by name.
From the review: a poisoned lock is not a busy one, so a recovery cannot be put off for ever; the orchestrator
and the GPU actor share one answer to "does this setting change the layout"; a changed repulsion mode or edge
weighting starts the count of bad frames again; a step between the arrival of new positions and their upload
does not put the old ones over them.
Not run on a card yet: the two card tests of a layout that ran away.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`086b6828d`, Remove two messages to the layout engine that nobody sent)

UploadPositions had a handler and no sender; UpdateGPUPositions had neither. ADR-2238 says where to read
them. The card test of a layout that ran away sets the far positions on the engine itself, and new positions
are tested by the reset. The repulsion mode is now covered in the orchestrator's test of a new attempt.

## Re-verified 2026-12-25 (`dafad6819`, DAG and maturity layering read what the graph stores)

DAG Layering took its levels from links of type hierarchy, which no sync writes, so it moved nothing on a
real graph. It now uses the ranks the radial layout has, from the subclass links. Maturity Layering knew
three of the vocabulary's words; established, draft, stub and deprecated had no stage. Both forces are off
by default. Not run on a card.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`e867a419e`, Every class lies below all its parents, and an old switch that did nothing is turned off once)

A level is the longest way down through subclass links, with the most general classes on top. A public page
counts public parents only, in the height and in the answer of the route, so neither tells of a hidden page.
The kernel gets the nodes grouped by level. Levels that do not fit the world bounds are told in the log.
A stored "DAG Layering: on" from before is archived and turned off once, so that an update moves no layout.
Not run on a card yet: the new card test, and the goldens semantic_dag and semantic_production, which have to
be recorded anew because the force changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`b741917a7`, No height tells of a hidden page, and the order of the graph decides no level)

From the review. The level at height 0 comes from the public levels only. Cycles are opened by a walk in the
order of the node ids, which no hidden page changes. Publishing or withdrawing a page, a new maturity and a
changed relation of a link give the running layout the graph again. The warning about levels that do not fit
comes only when the bounds act. The measurement runs off, on, on, off.
GET /api/semantic-forces/hierarchy-levels derives the levels for every caller from one snapshot of what they
see; GetHierarchyLevels through three actors is gone (ADR-2238 says where to read it).
Not run on a card yet.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-25 (`8b8ea8053`, The two references of the hierarchy force, recorded anew)

semantic_dag agrees with its reference on the processor. semantic_production has none: its change equals that
of semantic_dag node by node. Both approved by an independent reader by checksum.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 10 clauses hold, 0 differ, 1 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

32 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- 3. Measured energies and timings on the 9,909-node graph; the bound is the normal end on a large graph

**Holds**

- 1. With physics off, a graph not laid out gets one initial layout, then freezes and publishes the resting frame; the stored value is unchanged (`src/actors/gpu/force_compute_actor.rs:507`)
- 2. The GPU actor decides and tells the orchestrator through InitialLayout { running } (`force_compute_actor.rs:583`, `src/actors/messages/physics_messages.rs:540`)
- 3. It ends at rest, after 2,400 steps, or when the divergence breaker trips; it counts steps, not seconds (`force_compute_actor.rs:82`)
- 4. The user's switch wins at once; the first stored `off` a new actor receives is not such an action (`force_compute_actor.rs:3298-3322`)
- 5. Settings writes, holds, resumes and settle modes neither end nor extend it (`physics_orchestrator_actor.rs:3074`)
- 5. Repeated failed steps stop it through the degraded state, clients are told it is off, a later resume carries it on (`physics_orchestrator_actor.rs:155`)
- 6. A frozen layout keeps its nodes and seeds new ones; a change during the initial layout keeps places and restarts the bound only if more than half are new (`force_compute_actor.rs:1326`)
- 7. A layout reset with physics off is followed by an initial layout (`force_compute_actor.rs`)
- 8. Status through existing fields: arranging is physicsRunning true and isSettled false; off is false and true (`force_compute_actor.rs:785-806`, `src/handlers/api_handler/graph/mod.rs:178-222`)
- Consequence: while frozen the orchestrator retries an unanswered GPU initialisation after 30 s (`physics_orchestrator_actor.rs:490`)

## What the engine keeps, 2026-12-26 at `1e686a662`

The end of the first layout now also saves it (ADR-2252); `after_step` is otherwise the same, and so is the message to the orchestrator. Clauses 1 to 5 were read against that, and 6 to 8 rest on lines that did not change. They hold. In `physics_messages.rs` and the orchestrator only the unused constraint upload went.

## Small repairs, 2026-12-26 at `6de248a30`

`src/actors/physics_orchestrator_actor.rs` changed in how it counts who holds a node (ADR-2169). The initial layout, its bound and what ends it are other code, unchanged; decision 5 (a hold acts as with physics on, within the same bound) holds as before.

The two notes above met in a merge. Both changes were read together: the hold count is separate from the constraint sets and from the save at the end of the first layout. `verified_commit` names the merge.

## After the review, 2026-12-26 at `f10325026`

`physics_orchestrator_actor.rs` gained the handler that forgets the holds of a closed connection (ADR-2169). The initial layout, its bound and what ends it did not change. The clauses hold.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`force_compute_actor.rs` changed in one error text. The first layout and its end are untouched. The clauses hold.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

Both actors compare the new numbers when settings change; what physics off means is untouched.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`force_compute_actor.rs` and `physics_orchestrator_actor.rs` compare the four new repulsion factors when settings change, and the first uploads domains without charges. The initial layout, its bound and what ends it did not change. The measured energies cannot be judged from the source. The other clauses hold.
