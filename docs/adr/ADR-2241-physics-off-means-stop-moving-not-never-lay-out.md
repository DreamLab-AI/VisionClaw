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
verified_commit: d77d26b630e0cc6ebf998540bfe42b10d77c9a3b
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
   *(Since 2026-12-28 `switchedOff` has to be true as well: a settled layout now rests by itself, ADR-2169 item 16.)*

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

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Holds as far as the source can show.** 10 clauses hold, 0 differ, 1 cannot be shown from the source, 2 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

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

**Read since, on 2026-12-26 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`1e686a662`, what the engine keeps.** The end of the first layout now also saves it (ADR-2252); `after_step` is otherwise the same, and so is the message to the orchestrator. Clauses 1 to 5 were read against that, and 6 to 8 rest on lines that did not change. They hold. In `physics_messages.rs` and the orchestrator only the unused constraint upload went.
- **`69b3c73b4`, GPU errors, contexts and reductions.** `force_compute_actor.rs` changes how speed, energy and anomalies are read. The initial layout, its bound of steps and what ends it did not change. The rest check on the card now counts all of the energy, so a graph may reach rest later; the bound holds as before. The clauses hold.
- **`49bc08afa`, the box of a graph and quieter logs (read 2026-12-28).** `force_compute_actor.rs`, `physics_orchestrator_actor.rs`: messages that repeat while the layout runs moved from `info` to `debug`; nothing else changed. The clauses hold as before.
- **`d77d26b63`, a settled layout rests (read 2026-12-29).** `force_compute_actor.rs`: each finished step also says whether anything is under way and how fast the fastest node gets away; a node let go is followed until it is home, and the layout does not rest before; changed community settings wake the layout. Forces, ranks, constraints, the saved layout and the frozen layout are untouched; `physics_messages.rs`: fields added to the step result and the settlement answer, and one message for a hold that ran out; `physics_orchestrator_actor.rs`: a settled layout is paused on the finished step instead of before the next one. **Decision 8 needs one more field now:** `physicsRunning` false with `isSettled` true is off only when `switchedOff` is true; otherwise the layout rests by itself. An initial layout is never paused by the rest. The other clauses hold as before.

- **`6de248a30`, small repairs.** `src/actors/physics_orchestrator_actor.rs` changed in how it counts who holds a node (ADR-2169). The initial layout, its bound and what ends it are other code, unchanged; decision 5 (a hold acts as with physics on, within the same bound) holds as before.

  The two notes above met in a merge. Both changes were read together: the hold count is separate from the constraint sets and from the save at the end of the first layout. `verified_commit` names the merge.

- **`f10325026`, after the review.** `physics_orchestrator_actor.rs` gained the handler that forgets the holds of a closed connection (ADR-2169). The initial layout, its bound and what ends it did not change. The clauses hold.

- **`d244bb982`, one writer for the constraints on the card.** `force_compute_actor.rs` changed in one error text. The first layout and its end are untouched. The clauses hold.

- **`d40acfde3`.** `force_compute_actor.rs` and `physics_orchestrator_actor.rs` compare the four new repulsion factors when settings change, and the first uploads domains without charges. The initial layout, its bound and what ends it did not change. The measured energies cannot be judged from the source. The other clauses hold.
- **`7e3f4b48e`, refused holds, weight uploads and dead messages (2026-12-28).** `force_compute_actor.rs` refuses a hold on a node already in another hand (ADR-2169 item 15) and uploads weight inputs before it reads the freeze switch, so a refused write leaves the switch as it was; the divergence breaker no longer marks a recovery as due at the moment it trips, and still halts. `physics_messages.rs` changes the hold messages and drops an unused one; the orchestrator changed in one comment. The initial layout, its bound and what ends it did not change. The clauses hold.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `a034ffa42`.** Main now groups a loaded graph once, eight seconds after the load (ADR-2244), which can fall inside the initial layout. Both take the engine's lock: a step waits for the grouping run and then carries on, and only a step that ran is counted. Read in the code, not run on a server.
- **2026-12-24, `cf23e9980`.** ADR-2252 amends two items and is what this record's review trigger named. Item 2: a restarted actor takes up the saved layout, and lays the graph out only if there is none. Item 6: a graph that is mostly new is laid out, where before any kept page prevented it. The rest stands: a frozen layout does not move.
- **2026-12-24, `06efac026`.** A position read-back from before a graph change is dropped, and a renamed page re-uploads the graph (ADR-2252). A stored "physics off" that arrives after the graph no longer lays a restored, finished layout out again. A frozen layout does not move.
- **2026-12-25, `18d6610f7`.** A card test holds new positions, the last good ones and a busy card. It has not run on a card yet.
- **2026-12-25, `b00545810`.** Not run on a card yet: the two card tests of a layout that ran away.
- **2026-12-26, `aff2c40ff`.** Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Earlier wording.** This entry replaced 43 sections on 2026-12-26; 33 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2241-physics-off-means-stop-moving-not-never-lay-out.md`; a pointer elsewhere in this record to a re-verification means that text.
