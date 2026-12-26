---
id: ADR-2169
title: A drag is a hold: the released node rejoins the simulation and the graph answers the hand within a few ticks
date: 2026-11-01
decision_status: accepted
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
amends: [ADR-2140]
relates: [ADR-2141, ADR-2172]
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [src/utils/unified_gpu_compute/hold_overlay.rs, src/utils/unified_gpu_compute/execution.rs, crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu, src/actors/gpu/hold_registry.rs, src/actors/gpu/force_compute_actor.rs, src/actors/physics_orchestrator_actor.rs, src/handlers/socket_flow_handler/position_updates.rs, src/handlers/socket_flow_handler/types.rs, src/handlers/layout_handler.rs, scripts/drag-physics-acceptance.mjs]
owner: jjohare
review_trigger: the first headset session after the server carrying this change is deployed (does the graph answer the hand, does it rest about two seconds after release), or any change to the FA2 integrator or the stored `globalSpeed`.
repo: visionclaw
domain: PROTOCOL-registry
evidence_class: source+test
acceptance_boundary: registry, actor, orchestrator and handler rules are covered by unit tests, and the response of a held node's neighbours to `global_speed` and the Verlet-mode damping by tests on an RTX A6000 (ring graph, FA2 integrator). The elastic overlay (item 8) is covered by GPU tests on an RTX 6000 Ada (GPU 1) with synthetic hub fixtures run with `VISIONCLAW_GPU_TESTS_REQUIRED=1`; its effect on the live graph is not established (calibrated prediction of the probe's median follow ratio: about 0.007 to 0.026 against today's 0.0019 before item 9; item 9's gain of 20 with `springK` 30 measures 0.336 on the same shape, from a fixture with the live degree, weight, mass, drag distance and step count). Not established: the step and broadcast rate with a hold on the live graph, the time to rest on the live graph, whether the live graph rests within about 2 s of a release, the second-connection view against a running backend (the acceptance script follows the ack-paced stream and has only been run against a local mock), why the live settings PUTs register as changes, and whether the ADR-2140 amendment in item 6 is accepted by the owner.
---

# ADR-2169 — A drag is a hold: the released node rejoins the simulation and the graph answers the hand within a few ticks

## External review note, 2026-11-02

At `e78210c4d`, `HoldNodes` and `ReleaseNodes` carry holder identity and the
GPU registry applies ownership checks. The orchestrator's separate
`NodeInteractionMessage` bookkeeping still inserts/removes a node-only set
(`physics_orchestrator_actor.rs:1194-1200`), so the external finding is scoped
to that layer. The acceptance script at `scripts/drag-physics-acceptance.mjs:320-388`
still compares the dragger's drop sample with an observer sample without
requiring ordered post-release observer frames. Its five checks alone do not
prove release. See the [reconciliation](../reference/external-review-2026-11-02.md).

**Update, 2026-11-05 (`6b811f7a1`):** both gaps named above are closed in code. `NodeInteractionMessage` carries `holder` and the orchestrator's `held_nodes` is a node-to-holder map (`track_hold_owner`); a release from a connection that is not the current holder no longer clears the node, so a stale release cannot restore the orchestrator's inter-step sleep or let the equilibrium auto-pause latch while another hand holds it (`stale_holder_release_cannot_put_the_orchestrator_to_sleep`). The acceptance script now takes release evidence from sequence-ordered observer samples after release (`scripts/lib/drag-release-evidence.mjs`): a cross-socket displacement, a single old sample, duplicate or out-of-order frames or total silence cannot prove release, and the held node must move between post-release samples. The sentence in the note above is kept as the record at `e78210c4d`. The acceptance script is still only run against a local mock.

## Context
- Owner requirement, 2026-11-01: up to two nodes held at once (one per controller), the whole graph responds as fast as practical on the server and every client, and a released node rejoins the physics instead of staying pinned.
- Before this change `nodeDragEnd` left the node pinned on the GPU until an explicit `nodeUnpin`. One global pin map served drags and pins alike, so a second client's release freed a node the first still held. A connection could hold five nodes.
- While a node was held nothing forced the GPU to step: the stability kernel and the orchestrator's equilibrium check could skip a still graph.
- The settings reheat adds uniform random velocity of up to twice its factor to every node on every step while it lasts (`inject_velocity_perturbation`, 0.997 decay per step to a 0.02 floor, about 1,300 steps from 1.0). Any write the GPU actor judged a change re-armed it. The orchestrator's FastSettle damping override and restore are such writes. The live log shows 22–1,680 consecutive reheat steps after each "params CHANGED", and the per-step "Reheating physics" line is that one reheat logged once per step, not a stream of senders.
- Measured step: about 9–10 Hz on the live graph (9,688 nodes), 84–94 ms of it the force kernel with the full live force set, on a card the backend shares with other work (it sits at 87–95 % utilisation). A ring of 9,478 nodes with only spring and repulsion steps in 4.5 ms on the same card, so the live cost is the force set and the sharing, not the node count; not investigated further. At the stored `globalSpeed` 0.4 a node held 300 units out moves its neighbours 4.5 units in 120 steps.

## Decision
1. **A drag is a hold, owned by a connection.** `nodeDragStart` and `nodeDragUpdate` send `HoldNodes{holder, holds}`; `nodeDragEnd`, the 2 s drag timeout and a disconnect send `ReleaseNodes` / `ReleaseHolder`. The node leaves the pinned set and rejoins the simulation. The last write wins when two connections hold one node, and a release counts only from the node's current owner. A connection holds at most two nodes (one per hand). A rate-limited update is coalesced and applied by a trailing timer or at drag end, not dropped.
2. **Explicit pins are separate.** `nodePin` (new, `{nodeId, position}`, ack `nodePinAck`) and `nodeUnpin` keep their meaning. A pin made before or during a hold survives the release; the node stays anchored where it was dropped.
3. **The GPU steps every tick while anything is held, by any client, and for 2 s after the last release.** The stability bypass is `warmup > 0 || any_held || settling`; the orchestrator never auto-pauses while a node is held and drops its 16 ms inter-step target (a no-op while a step takes longer than 16 ms, as it does on the live graph). A hold not written for 5 s is expired by the physics actor itself, and a disconnect always releases by holder, so a release that was lost or overtaken by its hold cannot leave the graph in hold mode.
4. **The settings reheat is withheld during a hold and the settle window**, and a grab clears any standing one. A damping-only `UpdateSimulationParams` is applied without re-arming the reheat or the 30 s warmup (the orchestrator's FastSettle override and restore were such writes). Pin events use a one-shot impulse (0.05) instead of a decaying reheat. The "params CHANGED" log now names the differing fields. **Not fixed:** the repeated settings PUTs from `dev-mode-local-admin` (about every 3 s) that the gate counts as changes; the next such PUT after the settle window closes re-arms the reheat at 1.0, and its per-step noise resumes until the field that differs is found and the cause removed.
5. **`global_speed` floors at 2.0 while held and through the settle window.** Under the live FA2 integrator velocity is set from `force * global_speed`, and the measured response (neighbour travel over 120 steps, ring graph) is 4.5 / 10.5 / 19 / 33 / 55 units at 0.4 / 1 / 2 / 4 / 8. `damping`, `max_force` and `max_velocity` have no effect there. The settle-window damping cap was dropped on 2026-11-01 (owner); damping is always the stored value., so under FA2 it is inert.
6. **Amends ADR-2140 item 2 for the span of a hold. The owner accepted this on 2026-11-01 for holds and the 2 s settle window, after being shown R16's ring-graph measurement of about 22x more residual motion in the window, and dropped the settle-window damping cap (`damping` is always the stored value). To withdraw it, set `HOLD_GLOBAL_SPEED` to 0.0 in `force_compute_actor.rs`, which restores "applied exactly as stored".** ADR-2140 forbids any multiplier, clamp or floor between the store and the GPU. Items 3 and 5 are such an override: while a node is held or settling, the step runs with `global_speed = max(stored, 2.0)`; the stored document is untouched and the stored values apply again the moment the window closes. This is the same kind of transient override the FastSettle damping already is. If the owner wants the 2.0 to be stored, user-tunable values (compliant with ADR-2140 item 1), that is a schema, validator and client change and is open follow-up.
7. **Every client sees it.** The GPU's per-step snapshot is published to the client coordinator as before; nothing in the drag path broadcasts or paces. `/api/layout/status` now reports the GPU actor's iterations, settled flag and kinetic energy instead of fixed zeros.
8. **Amendment — spring mode while held (owner-accepted 2026-11-01).** The stored LinLog attraction (`log1p(dist) * weight`, ignores `springK`) and FA2 adaptive speed (velocity divided by `1 + sqrt(swing)`) left a held node's neighbours moving a median 0.35 units of a 183-unit drag on the live graph (0.19 %), so the owner saw no live spring motion. For a hold and through the 2 s settle window, and only then, the step runs an **elastic overlay**: the force pass adds `spring_k * (dist - rest) * edge_weight * spring_scale` along every edge, where `rest` is the edge length captured on the GPU (`snapshot_edge_rest_kernel`) when the overlay switched on, so the term is exactly zero at the moment of grab; and the integrator takes the Verlet path (`adaptive_speed` read as 0 for those steps, `prev_force` cleared so adaptive speed resumes with no stale swing). It is an overlay, not a model swap: LinLog and repulsion still run, `max_force` and `max_velocity` still clamp, no stored value is changed or retuned, and the resting layout style is unchanged. The snapshot is taken once per overlay activation: a second hold, a continuous hold, or a re-grab inside the settle window keeps it; a hold that begins after the window closed snapshots again. Plumbing: `StepOverrides.elastic_overlay` (same span as the bypass), `UnifiedGPUCompute::set_hold_overlay`, the `g_edge_rest_snapshot` device global (null = off; a global rather than a kernel parameter keeps `force_pass_kernel` at 30 parameters for Codescape, ADR-2143 I7, and `SimParams` and the feature word are untouched). This is a further ADR-2140 item 2 exception, active only while held and settling; withdraw it by returning `false` from `elastic_overlay` in `step_overrides`. **Measured behaviour the owner should know:** (a) the overlay is a rubber band: a released node is pulled back toward its pre-grab rest lengths while the window is open (dense fixture: hub released at +60 returned to +21.6 after 120 overlay steps), so a drag does not place a node, the layout forces and the settle do; (b) the response is bounded by the step rate and by degree, a neighbour with about 30 other springs settles near `1/(1+30)` of the hub travel; (c) any held-only multiplier on `springK` is **an owner decision and is not implemented**. **Interaction with items 5 and 6:** the overlay's span is exactly the `HOLD_GLOBAL_SPEED` span and the Verlet integrator ignores `global_speed`, so while the overlay is on the 2.0 floor of items 5 and 6 has no effect, and item 6's withdrawal recipe (`HOLD_GLOBAL_SPEED = 0.0`) changes nothing. Withdrawing this item (`elastic_overlay` returning `false`) brings the FA2 behaviour and the floor back. The constant is left in place; removing an owner-accepted override is the owner's call. **Superseded in part by item 9:** the release now places the node (no pull-back) and a held-only gain exists.


9. **Amendment — held-only spring gain, force cap scaled with it, and a release that places the node (owner-decided 2026-11-01: "both raise stored k and multiply, we need a big effect"; "place it").** Three changes to item 8, all active only while a node is held (or, for the Verlet integrator, settling). (i) **Gain:** while any node is held, `execute_physics_step_with_bypass` multiplies `spring_k` by `HOLD_SPRING_GAIN` (`src/utils/unified_gpu_compute/mod.rs`, **20**). Under the stored LinLog mode `spring_k` is read only by the overlay term, so this is a gain on the overlay alone. (ii) **Force cap:** `max_force` is multiplied by the same gain for the same span, because the stored 150 saturates a `springK` 12 spring at 12.5 units of stretch and the gain would otherwise change nothing. `max_force` is a coefficient as well as a ceiling: the hard overlap push is `max_force * penetration` in both force kernels and the boundary force is `max_force` itself, so while held every overlapping pair and every node past the boundary is pushed 20 times harder, not only allowed to be. In Hooke mode (`lin_log_mode` off) the stored edge springs read `spring_k` as well, so they are 20 times stronger too. The `max_force` and `spring_k` figures in this item therefore describe a gain on those terms; they are not only a raised cap on the overlay. It is a further per-hold ADR-2140 item 2 exception, alongside the `global_speed` floor (item 6, inert under Verlet) and the Verlet span (item 8); the stored document is untouched and the gain is not applied once the hold ends. **Open conflict between two owner decisions, for the lead:** the cap scaling was asked for "while held or settling", and the release was asked to place the node. This change scales the cap only while the springs run (a hold). Scaling it through the settle window as well lifts the cap on LinLog attraction for a heavy node: a 1,200-neighbour hub is then pulled 26.5 units back toward the grab point in the 2 s window, against 1.55 with the cap at its stored value. The switch is one line (`springs_active()` to `is_active()` on the `max_force` multiplier in `execute_physics_step_with_bypass`). (iii) **Place it:** the springs end at release. `StepOverrides.hold_springs = any_held` drives `set_hold_springs`; `elastic_overlay` (the Verlet integrator, `adaptive_speed` read as 0, `prev_force` cleared) still spans the hold and the 2 s settle window, so the release has the same stability as before, but no term pulls toward the pre-grab rest lengths. Every spring off to on transition takes a fresh snapshot, so a re-grab inside the window measures the shape the node was dropped into (this replaces the "re-grab keeps the snapshot" rule of item 8). **Recommended stored value: `springK` 30** (from 12), written through `PUT /api/settings/physics`; `maxForce` stays 150 (the gain scales it while held) and the stored `maxVelocity` 100 is not changed. **Measured (probe shape: hub of 1,200 neighbours with 17 leaves, weight 1.1, mass 2.7, 183-unit drag over 30 steps and 20 held steps, RTX 6000 Ada, GPU 1):** one-hop median follow 0.026 at gain 1, 0.336 at gain 20 with `springK` 30 (two hops 0.189); the maximum node speed reaches `maxVelocity` 100, which is the limit: gain 40 adds only 0.03, and a 300-unit drag reaches only 0.22 because 50 steps at `maxVelocity` x `dt` cannot carry the neighbours farther. No NaN, and the tail speed of the settle window is about 0.23 of the peak. Hop-3 nodes end a median 18 units from their pre-grab place after release and settle, against 11.4 for a run with no drag. **What "placed" means, measured:** the snapshot spring is a small effect in a 2 s window at the live step rate, because Verlet integrates `position += velocity * dt` and the force cap bounds the speed. On a low-degree held node (a leaf of the probe graph, 183-unit drag, 100-step window, no gain) the springs of `1a16d43b3` kept through the window pull it back 11.6 units, and with the springs ended at release it moves 1.5 (the GPU test `a_released_leaf_is_placed_where_it_was_dropped`, which fails with the springs kept). For a 1,200-neighbour hub the snapshot makes no measurable difference in the live 2 s window: the hub moves 1.55 units back toward the grab point whether the springs are kept at gain 1 or dropped (the cap is 150 in both), and 26.5 whenever the cap is multiplied by 20 through the window, with the springs kept or dropped (measured both ways, the second with a temporary change that is reverted). After the window the stored LinLog and the 1,200 neighbours, which followed a median 34 %, pull a hub that heavy back towards its old place (after 400 further steps it was 14 units from where it started); that is the layout, not the overlay, and only a pin or a larger follow keeps such a hub where it was dropped. The 2.0 `global_speed` floor remains inert under Verlet and is left for the owner. Withdraw by returning `false` from `elastic_overlay` (item 8) or by setting `HOLD_SPRING_GAIN` to 1.0 (item 9 (i) and (ii) only). The live effect is not established: the fixture is synthetic and the lead has not run the headset probe.

10. **Constraints are not part of the hold (owner, 2026-11-01).** The ontology constraints act at their stored strength through a hold, the 2 s settle window and warm-up, as they do at idle; none of the hold overrides (items 5 to 9) touches them. The actor uploads the constraint set when it changes and not on every step, which is what made the constraints exert no force on bypass steps. ADR-2173 records the mechanism and the evidence.

11. **Amendment — the hand leads (owner-accepted 2026-12-23).** Item 9's gain multiplies every spring alike, so a neighbour of the held node is pulled by one spring and held back by all its others, and follows by about one over its link count. Replaying grabs on the live graph (9,909 nodes, stored settings), neighbours followed 0.14 of the drag with a third of the links and 0.05 with all 117,808 linked pairs, which is the slowness reported in the headset; time since start made no difference. While a node is held, each free neighbour now gives a share of its total spring stiffness to its held link and scales its other links down to match (`HOLD_FOLLOW_SHARE`, **0.3**), so its total stiffness is unchanged. The share fades as 64 over the link count for neighbours with more than 64 links, so that a small node does not tow a hub. The pinned mask reads 2 (`HOLD_MASK_HELD`) for a held node and 1 for an explicit pin, which leads nobody. Nothing changes outside a hold, and nothing stored changes. To withdraw it, set the share to 0. Measured on the live graph: neighbours follow 0.41 of the drag; with the hand still, the fastest node averages at most 0.41 units per tick over the first second, against 0.39 before; the graph as a whole drifts more, a median 0.04 to 0.18 units per tick against 0.004 to 0.015; 30 s after release the node is back by 0.61 of the drag against 0.68. **Not established:** how it feels in the headset or browser.

12. **Amendment — a node may be moved by hand while physics is off (owner-accepted 2026-12-23).** The Physics switch (`physics.enabled`) freezes the layout: no GPU step runs, whatever is held, so items 3 to 9 apply only while physics is on. A held node still follows the hand, every other node keeps still, and on release the node stays where it was put. When physics is switched on again it rejoins the simulation from there, unless it has an explicit pin. The rule is one constant, `HELD_NODES_MOVE_WHILE_FROZEN` in `force_compute_actor.rs`; `false` makes the freeze total. Tests: `a_held_node_follows_the_hand_while_every_other_node_keeps_still`, `dragging_the_median_node_of_a_frozen_population_shifts_nobody_else`. Switching on again after a move was checked by reading the code (each move is written to the GPU and to the kept layout), not by a test. Not run in a browser or a headset.

13. **Amendment — a message may name the page (proposed 2026-12-24).** A node's number can go to another page when the graph is loaded again, and a client that has not read the new graph would then move, pin or release the wrong one. A drag, pin or unpin message may carry `metadataId` beside `nodeId`; the page then decides. When the page is not in the graph, or the caller may not see it, the message is refused with `page_in_graph` and the number is not used instead; the two cases are not told apart. A drag under way keeps the number and page it began with and the engine follows the page through every renumbering (ADR-2252, point 13). Once a second the server looks whether the person still sees the page; if not, the drag ends with the same refusal. The number of a grab that the server ended keeps its meaning until the hand opens or grabs again: the rest of a refused grab is dropped, and one that only timed out goes on with its page or not at all, never with the page that has the number now. Each refused grab is answered once. Whoever pinned a page can take the pin off when they no longer see it (ADR-2252, point 13). Without a name the number decides, and a number that no node has or that belongs to a hidden page gets the same refusal: until now an Editor could move a page they may not see. The desktop and the headset send the name. In the headset a held node keeps the page it was taken with, a pin set from there follows its page to a new number, and a drag that the server refuses or ends opens the hand.

## Consequences
- A client that relied on the drag-end pin must send `nodePin`. The XR client's own pin set (`fx/fy/fz`) is a client follow-up (ADR-2172 stops recording drag releases as pins).
- Time to rest after a release is bounded by the FA2 integrator, not by damping. At `globalSpeed` 2.0 the neighbourhood moves about four times faster, but the ring measurements show almost no decay of residual energy within 40 steps at any `globalSpeed`, so **rest within about 2 s of a release is not established**; the live graph has to be measured (`scripts/drag-physics-acceptance.mjs`).
- The tick rate stays at the GPU-bound 9–10 Hz on the live graph; nothing here raises it. ADR-2173 later found and removed the dominant cost (the force kernels scanned every ontology constraint per node); on a graph of the live shape the step falls from 29 to 9.8 ms, to be confirmed on the live card after redeploy. Per-client delivery is ack-paced (ADR-2141) and was not measured.
- Known gap: the orchestrator tracks held nodes by node id only, and a release is forwarded to it even when the physics actor ignored it (another connection owns the node). Two connections holding one node can therefore make the orchestrator think nothing is held; the live effect is nil today (`pauseOnEquilibrium` is false, the interval change is a no-op).
- Why the live settings PUTs (about every 3 s, `dev-mode-local-admin`) register as changes while the visible fields are equal is not established; the gate returns "unchanged" for the live document in a unit test, so a hidden field differs between PUTs.

## Verification
Item 8: `hold_spring_overlay_gpu_tests` and `hold_overlay::tests` (run with `VISIONCLAW_GPU_TESTS_REQUIRED=1 CUDA_VISIBLE_DEVICES=1`); the fail-first run is the same tests at the commit that wired the overlay but left its force term disabled. `cargo test --lib` and `cargo test -p visionclaw-domain` at the verified commit (see the stream report); the GPU tests in `execution.rs` (`grid_gpu_tests`) on an RTX A6000; `scripts/drag-physics-acceptance.mjs` against a local mock only. Each rule above was also broken in turn and its test shown to fail.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Re-verification — 2026-11-01 (`d5c46cdd8`)
Governed-path change since `f1fa1862c`: `d6c091f0f` (speed floor through the settle window, settle damping cap dropped), already reflected in items 5 and 6, plus ADR-2173's `StepTiming` kernel sub-phases (logging only, no behaviour). Re-read against the code: `HOLD_GLOBAL_SPEED = 2.0` and `base_global_speed.max(HOLD_GLOBAL_SPEED)` in `force_compute_actor.rs`, no settle-window damping cap constant, `begin_release_settle` unchanged; `cargo test --lib hold` 39 passed. Claims unchanged.

## Re-stamp — 2026-11-01 (integration of `phys/tick-rate` and `phys/hold-springs`, `8f796ad86`)

Re-read against the merged code: the hold overlay's rest lengths reach the force kernels through `g_edge_rest_snapshot` (item 8 now says so; the earlier trailing kernel parameter is gone), the held-only gain and `max_force` scaling (item 9) are unchanged, and the settle window still runs the Verlet switch without springs. `cargo test --lib hold_` with `VISIONCLAW_GPU_TESTS_REQUIRED=1`: 43 passed, 1 ignored; full `cargo test --lib`: 1791 passed, 0 failed, 11 ignored. Bit-identity of the shared `edge_spring_scale` function against the two kernels it replaced: 6,144 of 6,144 output words equal over {plain, stability gate} x {LinLog, Hooke} x {SSSP off, on} x {overlay off, on} x {constraints, none}. The overlay changed the result in every pair; the SSSP leg is active by construction (flag from the runtime toggle, `sssp_alpha` 1.5, `norm_delta_cap` 100, non-null distances with some infinite) but the run did not separately assert that SSSP on differs from SSSP off. Re-run: `git diff --stat 531df5ef7 8f796ad86 -- src/utils/unified_gpu_compute/hold_overlay.rs src/utils/unified_gpu_compute/execution.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/actors/gpu/hold_registry.rs src/actors/gpu/force_compute_actor.rs src/actors/physics_orchestrator_actor.rs src/handlers/socket_flow_handler/position_updates.rs src/handlers/socket_flow_handler/types.rs src/handlers/layout_handler.rs scripts/drag-physics-acceptance.mjs` → `4 files changed, 1859 insertions(+), 168 deletions(-)`.

## Re-stamp — 2026-11-01 (comment-only follow-up, `1ec762f39`)

Comment-only change since `8f796ad86` (the commit the tests and measurements in the previous stamp ran at): `git diff 8f796ad86 1ec762f39 -- crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/utils/unified_gpu_compute/execution.rs` is 3 comment lines in the `.cu` file and 1 doc-comment line in `execution.rs`, no code token. The `.cu` still compiles with `nvcc -ptx`, and its PTX still has `force_pass_kernel` at 30 parameters, `force_pass_with_stability_kernel` at 29, `c_params[212]` and no `blend_semantic_physics_forces`. Re-run: `git diff --stat 531df5ef7 1ec762f39 -- src/utils/unified_gpu_compute/hold_overlay.rs src/utils/unified_gpu_compute/execution.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/actors/gpu/hold_registry.rs src/actors/gpu/force_compute_actor.rs src/actors/physics_orchestrator_actor.rs src/handlers/socket_flow_handler/position_updates.rs src/handlers/socket_flow_handler/types.rs src/handlers/layout_handler.rs scripts/drag-physics-acceptance.mjs` → `4 files changed, 1861 insertions(+), 169 deletions(-)`.

## Re-stamp — 2026-11-01 (constraint scheduling and the held-gain wording, `e2afd65d6`)

Item 9 now says what the held gain scales: `max_force` and `spring_k` multiplied by `HOLD_SPRING_GAIN` also scale the overlap push, the boundary force and, in Hooke mode, the stored springs (R21 F3, read against `visionclaw_unified.cu` `sep_force = max_force * penetration` and `max_boundary_force = max_force`). Item 10 records that constraints are unaffected by holds. No gain, span or constant changed. Re-run: `git diff --stat 7fbcd997b e2afd65d6 -- crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/utils/unified_gpu_compute/execution.rs src/actors/gpu/force_compute_actor.rs`. `cargo test --lib` at `e2afd65d6`: 1794 passed, 0 failed, 11 ignored.

## Re-verification — 2026-11-01 (`3f25181a2`, branch `viz/edge-tracking`)

Re-verified against two changes to governed paths since `f1fa1862c`. Re-run: `git diff f1fa1862c 3f25181a2 --stat -- src/actors/gpu/hold_registry.rs src/actors/gpu/force_compute_actor.rs src/actors/physics_orchestrator_actor.rs src/handlers/socket_flow_handler/position_updates.rs src/handlers/socket_flow_handler/types.rs src/handlers/layout_handler.rs scripts/drag-physics-acceptance.mjs` lists exactly two files:
- `src/handlers/socket_flow_handler/position_updates.rs` (this branch, `15acb9219`): 95 deleted lines, the `handle_request_swarm_telemetry` handler and nothing else (`git diff 531df5ef7 3f25181a2 -- src/handlers/socket_flow_handler/position_updates.rs`). The hold path (`may_hold`, `HoldNodes`, the per-connection hand limit) is untouched. Unrelated to holds; every claim above holds.
- `src/actors/gpu/force_compute_actor.rs` (already on `main`, not this branch; `git diff f1fa1862c 531df5ef7 -- src/actors/gpu/force_compute_actor.rs`): the settle window keeps the `HOLD_GLOBAL_SPEED` floor and damping is always the stored value (`RELEASE_SETTLE_DAMPING` deleted). Item 5 and item 6 above already say exactly this, so the record needs no change.

Evidence: `cargo test --lib -- hold_physics_tests hold_registry socket_flow_handler stored_layout_mode`, 57 passed, 0 failed (`CUDA_VISIBLE_DEVICES=1`). Not repeated: the GPU tests on the A6000 and the acceptance script against a mock.

## Re-verification — 2026-10-31 (`ff849f2ba`)

Re-stamped at the merge of `phys/integrate` and `viz/edge-tracking` (`ff849f2ba`). The governed-path delta since `e2afd65d6` is the ADR-sprint work recorded in ADR-2169, 2172, 2173, 2174 and the 2026-11-01 consolidation commits. The delta was read from the diff, not re-run against this record's acceptance tests. Re-run: `git diff e2afd65d6..ff849f2ba -- $(verified_paths)`.

## Re-verification — 2026-11-05 (`81e711267`)

Governed-path changes since the last stamp, all `6b811f7a1`: orchestrator hold ownership (`held_nodes` node-to-holder map; `holder` on `NodeInteractionMessage`, passed by `position_updates.rs`), and `drag-physics-acceptance.mjs` using ordered post-release evidence. Item 1's rule that a release counts only from the node's current owner is now true at the orchestrator as well as the GPU registry, which is what the external review note above recorded as missing. Items 2 to 10 (GPU stepping, spring overlay, gains) are untouched. **Claims otherwise unchanged; text amended above.** The repair record reports server lib 1,809 passed, 11 ignored, and three Node tests for the evidence helper; not repeated here.

Re-run: `git diff ff849f2ba..81e711267 -- src/utils/unified_gpu_compute/hold_overlay.rs src/utils/unified_gpu_compute/execution.rs crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu src/actors/gpu/hold_registry.rs src/actors/gpu/force_compute_actor.rs src/actors/physics_orchestrator_actor.rs src/handlers/socket_flow_handler/position_updates.rs src/handlers/socket_flow_handler/types.rs src/handlers/layout_handler.rs scripts/drag-physics-acceptance.mjs`. Read from the diff and the repair record; the repair's own test results are in that record and were not repeated here.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path changes since `81e711267`:
- `src/actors/gpu/force_compute_actor.rs` (`7c58d3e6e`, `ab05ee9d6`, `405edcfe1`): `GetCurrentPositions` (`:3246`) skips a GPU slot with no node id (`slot_node_id`, `:3226`) instead of labelling it with its own index, and averages KE over mapped slots only (review L2); the refusing `Handler<RunCommunityDetection>` stub is deleted (community detection is `ClusteringActor`'s). No force, kernel parameter, rank or constraint code moved.
- `src/handlers/layout_handler.rs` (`61115d43e`): `set_layout_mode` places the caller's view only (`caller_view_for`, `:141`).
- `src/handlers/socket_flow_handler/types.rs`: the visibility sweep (see ADR-2054's 2026-11-07 note).

No hold, pin, release or settle line is in the diff; the single grep hit is the `slot_node_id` doc comment. **Decision unaffected.** Re-run: `git diff 81e711267..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (ADR-2191, `212465a0d`)

**Decision unaffected.** `resize_buffers` now replaces every graph-sized buffer from one registered table (ADR-2191), and still unbinds `g_edge_rest_snapshot` (`bind_edge_rest(0)`) before the old `edge_rest_snapshot` is freed and invalidates the overlay afterwards; `edge_rest_snapshot` is a registered per-edge buffer sized to `allocated_edges`. The `.cu` change is confined to two analytics kernels; `edge_spring_scale` and both force kernels are untouched. Re-run on the RTX 6000 Ada (bus 0xAF) at `3f6c5faeb`, whose governed files are identical to `212465a0d`: `scripts/gpu-physics-gate.sh` (lib suite 1974 passed, harness 40 of 40), then the lib test binary that run built, filtered by name (`visionclaw_server-<hash> <filter> --test-threads=4`): `cargo test --lib hold` (55, 1 ignored) passes, and the `hold_overlay_*` goldens pass in the harness.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `src/actors/gpu/force_compute_actor.rs`, where `sync_constraints` clears the device when a writer empties the cache (`constraint_sync_action`). Hold and release are untouched. **Decision unaffected.**

## Re-verification — 2026-11-10 (`01196ca74`, ADR-2192 review round)

`force_compute_actor.rs`: two constraint sources (ontology, user), uploaded as their union (ADR-2192). Hold and release are untouched; the four `constraint_schedule_tests` pass on the device. **Decision unaffected.**

## Amendment — 2026-11-20

Amendment 2026-11-20, re-verified at b188b0397 (`git diff 01196ca74..b188b0397` over the governed paths). The hold rules are untouched: `HOLD_GLOBAL_SPEED` still floors with `base_global_speed.max(...)` while any node is held or settling (`force_compute_actor.rs:4891-4892`), and `hold_overlay.rs` is not in the diff. The orchestrator's re-upload gate changed from node count to a content fingerprint of nodes and edges (`graph_fingerprint`), which still skips an identical re-upload, so a drag does not trigger one. **One figure is now relative to a different default.** Item 5's measurements and the Consequences line "at `globalSpeed` 2.0 the neighbourhood moves about four times faster" were taken against the old stored default 0.4 (table: 4.5 / 10.5 / 19 units at 0.4 / 1 / 2). The default is now 1.0 (`c4c2f47e1`), so the 2.0 floor is about 1.8 times the default's response at rest, not 4 times, and it only binds when the stored value is below 2.0, which the default still is. The floor, the settle window and the unproven "rests within about 2 s" are unchanged. Not run: GPU tests.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- Socket handlers (`b4b9f7dbe`, register VCX-01): every `/wss` carrier (signed subprotocol, bearer token, dev-only `?token=`, the `authenticate` frame) now extracts a credential and calls one shared check, `ws_auth::verify`, which also resolves the caller's role from the role store as REST does. Drag frames need `WriteGraph`; pin and unpin need `WriteGraph` and the power-user flag, as `/api/physics/nodes/pin`. A Viewer can no longer drag or pin over the socket. The dev-only paths (`dev-session-token`, `VISIONCLAW_DEV_MODE`, `ALLOW_INSECURE_DEFAULTS`) are unchanged and still behind `cfg(any(debug_assertions, feature = "dev-auth"))`; the duplicate dev `?token=` read after the upgrade is removed. The drag-as-hold behaviour is unchanged; only who may drag changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `91313d934..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. Socket handlers: a session now also carries what it may be sent of a restricted broadcast, computed from its server-side access level (ADR-2136). Authentication itself is unchanged.

The drag hold is untouched. The decision holds.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21`, from `57e2960d6`: `src/handlers/socket_flow_handler/position_updates.rs` and `types.rs` (`33aeaec2a`): the drag and pin handlers are reached only through `handle_layout_write`, which reads the caller's role first (ADR-2010). A hold now also ends when its owner may no longer drag, beside `nodeDragEnd`, the timeout and a disconnect; the node rejoins the simulation as in those cases. Message order, the two-node limit, coalescing and the pin messages are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `src/handlers/socket_flow_handler/position_updates.rs`: the sender's role is read again on every drag and pin, and a refusal is answered with `layoutWriteRefused` and its reason.
- `src/handlers/socket_flow_handler/types.rs`: the connection records whether its identity came from the development token, and whether the client was told that its drag is refused.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-22 (`e2d81189c`)

`socket_flow_handler/types.rs` gains one field, where a sign-in by frame is recorded so that the socket ends with it. Nothing this record governs is touched. The decision holds. Checked by reading the diff; the server library tests pass except the 35 that need a GPU or freshly compiled kernels here.

## Re-verification — 2026-12-22 (`fc5075037`)

The socket sign-in branch and its later tests are merged; comments, some test names and formatting followed. Governed changes in `5b27585e1..fc5075037`:

- `src/handlers/socket_flow_handler/types.rs`: the socket branch's change, which its own note in this record describes; the merge altered nothing in it.

**Not checked clause by clause** (corrected 2026-12-26). At `fc5075037` the workspace's tests gave 4565 passed and 35 failed, the library tests that need a GPU and fail by the same name before this work; `vault` passes with `apply` (450) and with no default features (416).

## Re-verified 2026-12-23 (node holds while physics is off)

Item by item against the merged tree, by reading the code and with the library tests passing (4,668 workspace tests, 0 failures; GPU tests were not forced to run):
- Items 1 and 2: `hold_registry.rs` and the socket handlers are as described.
- Item 3: `step_overrides` keeps `warmup > 0 || any_held || settling`; the 2 s window and 5 s expiry are unchanged. It now applies only while physics is on (item 12).
- Items 4 to 6: the reheat is withheld and `global_speed` floors at 2.0 for the same span; damping is the stored value.
- Items 8 and 9: the overlay, the Verlet path and the gain of 20 on `spring_k` and `max_force` are unchanged; both force kernels now share one force body with the same `max_force * penetration` push.
- Item 10: `constraints_act_through_a_hold_the_settle_window_and_warmup` still covers it.
The measured figures above were not taken again.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-23 (`1eb37f599`, unused kernels removed)

The hold overlay, the pinned mask and the settle window are untouched; the changes are deleted kernels and the source of the community centres.

**Not checked clause by clause** (corrected 2026-12-26). The 44 force-kernel tests passed on an RTX A6000 with the change.

## Re-verified 2026-12-23 (`65727989b`, neighbours follow a held node)

Merged with the combined revamp branch, so items 11 and 12 are together for the first time. Item 11 acts only inside a GPU step, and item 12 covers the time when no step runs, so they do not overlap: with physics off a held node moves and nobody follows.

The server library tests passed (2,326), with the 44 force-kernel tests and the hold and pin tests on an RTX A6000. Not established: how it feels in a headset or browser.

## Re-verified 2026-12-23 (`19e100494`, the revamp branches together)

The unused-kernel removal (`1eb37f599`) and the held-node change (`65727989b`) were each checked against this record on their own branches; the notes above say how.

**Item 11 is accepted:** the owner agreed on 2026-12-23 to try it on the trial server and to merge it. How it feels in a headset is still not established.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

`position_updates.rs`: who may pin changed from the key list to the Editor role, and a read-only demo refuses drags and pins (ADR-2245). What a hold does is unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (initial layout while physics is off)

ADR-2241 (proposed): with physics off, a graph that was never laid out first gets one initial layout.
- Item 12 holds once the graph is laid out: `HELD_NODES_MOVE_WHILE_FROZEN`, the fixed display centres and the frozen frame are unchanged, and their tests pass.
- During the initial layout items 3 to 9 apply as with physics on. A hold does not extend it, and it may end while a node is held; item 12 then applies.
- `hold_registry.rs`, `step_overrides` and the hold handlers are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2329 passed, 0 failed, 45 ignored.

## Re-verified 2026-12-23 (review of the initial layout)

Since `ba2996527` the actors change in one branch of the orchestrator (a failed initial layout is reported as off, ADR-2241) and in tests. `hold_registry.rs`, `step_overrides`, the hold handlers and item 12 are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server library's tests gave 2335 passed, 0 failed, 46 ignored.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

The held-node change and the kernel clean-up from main now stand beside the initial layout (ADR-2241). Each was checked against this record on its own branch; no text of theirs overlaps. During an initial layout a held node's neighbours follow it (item 11), because steps run; once it ends, item 12 applies and they do not.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the merged tree, with its tests: the server workspace (4,669 passed; the one failure was the process-spawn list, corrected in `a034ffa42`) and the GPU tests on an RTX A6000 (160 passed).

## Re-verified 2026-12-23 (`753963027`, access follows the stored role)

## Re-verified 2026-12-23 (`6581f3852`, withdrawn features)

The features withdrawn by ADR-2247 left these paths, and `revamp/land` was merged. What this decision relies on is still there; this branch only deletes in these files.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server, GPU and client suites pass.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-23 (`ac6e13bec`, presence and the access rules together)

On the socket a drag and a pin now both ask for Editor (ADR-2245, on main). Who may hold a node changes with it; what a hold does, and the initial layout (ADR-2241), do not.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading both sides' diffs in the merged tree; the server workspace tests gave 4,674 passed, 0 failed, 162 ignored.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`types.rs`: a socket that stops also gives up its seat in a room. Its holds are released as before. The room is told what a person holds by that person's client and takes no part in a hold.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff; the server's library tests gave 2,293 passed, 0 failed, 43 ignored, with `desk_presence` (11), `speech_socket_auth` (58) and `xr_room_admission` (14) all passing.

## Re-verified 2026-12-24 (`cf23e9980`, the saved layout)

Node positions are saved and restored by page identity (ADR-2252). Holds, release and settling are unchanged. A frozen layout now reports rest whatever the pause latch says.

## Re-verified 2026-12-24 (`5f09541aa`, a comment)

Only a comment in `layout_handler.rs` changed: the client now repeats the call on page load for the one-shot modes only.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`06efac026`, review fixes)

A position read-back from before a graph change is dropped, and a renamed page re-uploads the graph (ADR-2252). Holds, release and settling are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`680eb6aad`, test change)

Only tests in the engine and its supervisor changed since the last check.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`4522892bd`, one copy of each GPU kernel)

Since the last stamp, `visionclaw_unified.cu` lost a host template, an unused scan wrapper, three unread helpers and the second bounding-box kernel, and `compute_aabb_reduction_kernel` gained a nullable degree-weight filter; no force, integration, grid-build or constraint code changed; `execution.rs` passes a null filter to the bounding-box kernel and lost the uncalled `execute_physics_step` wrapper. The hold overlay is unchanged. Decision unaffected.

## Re-verified 2026-12-24 (`84591dca9`, review fixes and the merge of main)

Since the last stamp, `execution.rs` changed in one test comment only. The merge of main brought one comment in `layout_handler.rs`, noted above. Decision unaffected.

## Re-verified 2026-12-24 (`40ec52979`, second review)

The GPU clean-up on main (#106, ADR-2238) is merged in; its own check is above. A mostly new graph that replaces a restored one before the stored "physics off" arrives is laid out (ADR-2252). Holds, release and settling are unchanged here.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`58f052b09`, merge of the shared room with main)

The merge joins two sides that were each verified above. The only file outside the records that both changed is `GraphManager.tsx`, in separate places: main moved the layout request into a hook, this branch mounts the room marks.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing the files each side changed since `82e88b6c4`.

## Re-verified 2026-12-24 (`c3b1e7c09`, one engine per start)

Only when and where the layout engine is built changed: the supervisor's is waited for, and an engine that replaces another gets the resident graph with its present positions (ADR-2053). The GPU gate gained the first-engine tests. What a step computes, the buffers, the constraints, the labels, the switches and what is saved are as this record says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`15ef25cd6`, one engine per start, with main)

The physics actor keeps the clustering settings for whichever engine arrives, and its own engine, built only if none does, knows where to publish positions. What a step computes and what is stored are unchanged.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`c7a4b36ae`, pins follow their node, and the first graph waits for the engine)

Pins and holds follow their node through a renumbering, and the graph is served once the engine has placed it (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

## Re-verified 2026-12-24 (`37953a886`, community detection once)

Community detection runs once per graph and settings, and the route refuses detector values that the engine cannot use (ADR-2140, amendment of 2026-12-24). Nothing else here changes.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`ca540a85d`, linear Louvain pass)

Community detection reads each link once and is otherwise unchanged (ADR-2061, amendment of 2026-12-24). Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`cc342282a`, new link weights detect communities again)

The engine detects communities again when the links' weights change (ADR-2061), and the merge of a settings patch repairs stored detector settings in one function. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`35c228cfa`, community weights added up on the host)

The host adds up community weights between Louvain passes, in node order (ADR-2061). Nothing this record describes has changed.

## Re-verified 2026-12-24 (`81bb5b6fa`, main with room sign-in and single detection)

Main brought room sign-in (ADR-2264) and one community detection per graph (ADR-2061). Pins and holds follow their page as before. Nothing this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`45242ca9a`, the review's findings)

A pin that ends frees its index on the device, a hold ends with physics off too, and a first load that succeeds after a failed one says it is loading (ADR-2252, points 13 and 14). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`eaf3fd247`, communities contracted on the host, main taken in)

Communities are contracted on the host in node order, and two clustering kernels are gone (ADR-2061, ADR-2238). Main with pins that follow their page (#117) is in. What this record describes has not changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`b7daef001`, communities found on the host)

Louvain and Leiden run on the host (ADR-2061, amendment of 2026-12-24); their kernel and its buffer are gone. Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`799f2324b`, community search beside the layout)

The community search runs on a copy of the links while the layout goes on (ADR-2061, amendment of 2026-12-24). Nothing else this record describes has changed.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`26581b016`, one community search at a time)

A community search keeps its place until its thread ends, an unchanged graph is not searched again, and detection runs take turns (ADR-2061, amendment of 2026-12-24). What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8dd1d2bca`, steady groups with one search at a time)

Community searches start from the previous groups, one at a time, and a community goes on the wire under its stable id (ADR-2061 and ADR-2206, amendments of 2026-12-24). No frame, force or stored setting changes; what this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`a37812d82`, two more assertions in tests)

## Re-verified 2026-12-24 (`1aeb50316`, two more assertions in tests)

Only tests changed. What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`489ad61d2`, a test allows for a better grouping)

Only a test changed. What this record describes is as it was.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`07e1482a1`, searches go on until nothing is gained)

Only when a community search ends has changed, as ADR-2061 says.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2479c8201`, GPU tests do not skip unseen)

Tests only: a GPU test fails when a card is required and says so when it skips.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`8980050aa`, GPU tests run on request)

The cited tests ask for the GPU through test_device; the cited code is unchanged.

## Re-verified 2026-12-24 (`b269d7710`, messages name the page)

Drag, pin and unpin messages may name the page; it decides over the number (ADR-2169, item 13).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`65870c13f`, ended grabs and own pins)

A grab the server ended keeps its page; own pins can be taken off when the page is hidden.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`77a5d2b56`, grabs by the client's number)

A drag under way is found by the number the client used for it.

## Re-verified 2026-12-24 (`b922d77ed`, analytics follow their page)

Results carry the numbering they were worked out for; values move with their pages at a renumbering (ADR-2252, point 16).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`2ab13a515`, analytics follow their page)

Analytics are kept with the numbering they belong to and move with their pages.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d6d762b00`, main with #130)

Main merged; GPU tests ask for their device through test_device.

## Re-verified 2026-12-24 (`5f1241563`, main with #130)

Main merged; the cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d3d7875b3`, main with #129)

Main merged; the cited code holds.

## Re-verified 2026-12-24 (`e2598329d`, own pins only)

Point 13 narrowed; the cited code holds.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-24 (`d169fea35`, the second candidate)

The cited code holds.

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

## Re-verified 2026-12-24 (`fcd363ca7`, The fourth candidate)

Its parts together; no decision changed.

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

## Re-verified 2026-12-25 (`29a4bf375`, Measure a step with and without the hierarchy levels)

At the live graph size, with levels as large as those of knowledge/ on made-up nodes, off and on in turn. It
fails if the force did not separate the levels, so that a force that did nothing cannot pass for a cheap one.
It ran on the HP's GPU 0 at `4f3d8d33f`: 6.45 and 6.50 ms a step without the levels, 7.12 and 7.18 ms with
them.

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

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`execution.rs`: `clusterStrength` is used as stored, without a second clamp and without its own 0.0001 threshold; 0 is off. The hold and the release are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `execution.rs`: one side applies the community pull as stored, so it also runs between 0 and 0.0001; the other only adds a measurement.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-26 (`462254797`, feat(gpu): a level alone decides the height of its nodes)

The pull of a hierarchy level was added to the other forces, and the links drew the levels together and out
of order. sf_scatter_add_forces, the last step before the integration, now sets the vertical force of a node with
a level to that pull. Default pull 0.5 instead of 0.03 (1.0 since `aff2c40ff`). Goldens semantic_dag and semantic_production recorded anew
on the HP's RTX 6000 Ada.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`aff2c40ff`, fix(gpu): the pull of the levels is measured with the masses of the server)

Default 1.0. The most linked nodes are up to five times as heavy as the test had them, so 0.5 was too slow.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verified 2026-12-26 (`b40f8c7e8`, fix(store): older databases can be opened by two at once)

Missing columns are looked for and added under the write lock, in one transaction, by one shared function. Two openers of an older KPI or decisions file collided with 'duplicate column name'.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 12 clauses hold, 1 differ, 2 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

65 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- When two connections hold one node, the layout's driver and the card can each take another for the holder, so the pause may come while it is still held. (VC-HOLD-TWO-PEOPLE)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- 12. The moved node rejoins the layout when physics is switched back on
- Measured response: neighbours follow the hand and the graph rests about 2 s after release

**Holds**

- 1. A drag is a hold owned by the client that made it, not a pin (`src/handlers/socket_flow_handler/position_updates.rs:219-285`, `src/actors/gpu/hold_registry.rs:71-128`)
- 2. Explicit pins are separate and survive a hold's release (`src/handlers/socket_flow_handler/position_updates.rs:771-860`, `src/actors/gpu/hold_registry.rs:101-113`)
- 4. Reheat is withheld during a hold and a grab clears it; damping-only writes do not re-arm; one-shot 0.05 impulse; changed fields logged (`src/actors/gpu/force_compute_actor.rs:5248`)
- 5. While held, global_speed has a floor of 2.0 and damping is the stored value (`src/actors/gpu/force_compute_actor.rs:5186`)
- 6. Transient exception to ADR-2140; stored settings are not changed (`src/actors/gpu/force_compute_actor.rs:2612-2626`)
- 7. One snapshot stream; the drag path does not broadcast; /api/layout/status reports real values (`src/handlers/socket_flow_handler/position_updates.rs:680-692`, `src/handlers/layout_handler.rs:264-298`)
- 8. Elastic overlay with Verlet integration while held; prev_force cleared on the change (`src/utils/unified_gpu_compute/execution.rs:757-784`, `crates/visionclaw-gpu/src/cuda_sources/visionclaw_unified.cu:440-477`)
- 9. Gain of 20 on spring_k and max_force while held; springs end at release; fresh snapshot per grab (`src/utils/unified_gpu_compute/mod.rs:65`, `execution.rs:1238-1241`)
- 10. Constraints still apply during a hold and are uploaded only on change (`src/actors/gpu/force_compute_actor.rs:2263-2300`, `src/utils/unified_gpu_compute/memory.rs:677-702`)
- 11. The hand leads: lead share 0.3 fading by 64/links, mask 2 for held and 1 for pinned, stiffness unchanged (`src/utils/unified_gpu_compute/mod.rs:70`, `force_compute_actor.rs:866-874`)
- 12. With physics off, a held node may still be moved and all others stay still (items 3 to 9 also apply during an initial layout, per ADR-2241) (`src/actors/gpu/force_compute_actor.rs:66`, `src/actors/physics_orchestrator_actor.rs:1272`)
- 13. A message may name the page: the name decides, page_in_graph refusal, a drag keeps its page, own pins can be released (`src/handlers/socket_flow_handler/position_updates.rs:136-187`, `own_pins.rs`)

## What the engine keeps, 2026-12-26 at `1e686a662`

`src/actors/gpu/force_compute_actor.rs` saves the layout when the first layout ends, and `physics_orchestrator_actor.rs` lost its copy of the constraint sets, which nobody filled. Read again: holds, pins, the reheat and the floors while held (1, 2, 4 to 10) use none of that. Clause 10 rests on `UpdateConstraints` and the ontology buffer, which stay. They hold; the point under **Differs** stands.

## Small repairs, 2026-12-26 at `6de248a30`

`src/actors/physics_orchestrator_actor.rs` changed: `held_nodes` is now a set of holder and node, so a node that two people hold counts as held until both have let go (decision 3: the graph steps while anything is held, by any client). It was a set of nodes, and the first release took the node out, which the external review note of 2026-11-02 above describes. That point is settled. The holds on the device were already kept by owner. A test covers it: `a_node_two_people_hold_is_held_until_both_let_go`. The clauses hold.

The two notes above met in a merge. Both changes were read together: the hold count is separate from the constraint sets and from the save at the end of the first layout. `verified_commit` names the merge.

## After the review, 2026-12-26 at `f10325026`

Decision 3 again. With holds counted by holder and node, a release that was never sent would have kept its node held in the orchestrator until a restart: a drag that ends just before its socket closes is already off the connection's list, and the future that sends its release is dropped with the actor. The review found it. A closed connection now sends `ReleaseHolder` to the orchestrator too, as the GPU actor always had it, and every hold of that holder goes; a test drives it through the supervisor. Clause 1 (a hold belongs to its client and ends with it) now holds in both actors. The others rest on code that did not change.

## One writer for the constraints on the card, 2026-12-26 at `d244bb982`

`force_compute_actor.rs` changed in one error text. Holds, pins and releases are untouched. The clauses hold.

## Re-verified 2026-12-25 (`0c1ec6d03`, repulsion by domain as stored numbers)

The factors by domain act on the classic repulsion alone; the hold, its springs and its force gain are untouched. A change of the new numbers wakes the layout like any other.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`visionclaw_unified.cu` and `execution.rs` read the repulsion by domain from stored numbers, and both physics actors compare these when settings change; the hold's springs, gain, lead share and speed floor, and the handling of holds and pins, did not change. The log of changed settings names the new numbers too (`changed_gpu_fields`, with a test). The clauses hold; speeds were not measured again.
