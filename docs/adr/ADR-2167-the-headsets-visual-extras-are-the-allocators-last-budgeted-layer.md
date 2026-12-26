---
id: ADR-2167
title: The headset's visual extras hold a bounded allowance in the allocator, tiered by measured GPU time
date: 2026-10-31
decision_status: proposed
implementation_status: partial
activation_status: staged
evidence_class: source+test
acceptance_boundary: mono desktop and headless on HP (Godot 4.6.1 and 4.8-beta2); not stereo, headset or both-eye fill rate
supersedes: []
superseded_by: []
verified_commit: 2092e3cfe26512411b16bf116094eae1c5d70052
verified_paths: [xr-client/rust/src/frame_budget.rs, xr-client/scripts/frame_budget_pass.gd, xr-client/scripts/eye_candy.gd, xr-client/scripts/emulated_volume.gd, xr-client/scripts/spatial_environment.gd, xr-client/perf/benchmark.gd, xr-client/perf/gpu_time_probe.gd]
owner: jjohare
review_trigger: A headset session that measures both eyes, or any change to the renderer, the frame budget or the comfort switches.
repo: visionclaw
domain: BASELINE-architecture
lineage: Extends ADR-2107 (shared visual language, reversible comfort) and the frame-budget allocator of docs/XR-client.md; renderer rule unchanged from ADR-2032.
---

# ADR-2167 — The headset's visual extras hold a bounded allowance in the allocator, tiered by measured GPU time

## Context

The operator asked for the headset's visual polish to use whatever GPU budget remains. PRD-008 allows 100 000 triangles and 50 draw calls; the allocator uses 95 000 and 48 after its 5 % reserve, and the graph's LOD spends every spare triangle, so benchmarks sit near 94.5k triangles and 31–34 calls. The free resources are draw calls and per-pixel work, not triangles. The renderer is `gl_compatibility` with every post-process off (glow blanks the second eye); reduced motion is the default; low-cost mode must remove every extra. A steady 90 FPS is vsync-locked and says nothing about spare GPU time.

## Decision

1. **One controller, one budget layer, a bounded allowance.** The extras (static sky, ribbon volume frames, ambient motes) live behind `eye_candy.gd`, a child of `SpatialEnvironment`. By the owner's decision of 2026-10-31, `FrameBudget.allocate_with_extras` holds back an **allowance** ahead of the graph's near detail, in this order: the hard minimums (far tiers, floors); the route, cloud, burst pool and hulls; the allowance; the gem then cylinder share. The allowance is the cost of the *requested* tier capped at tier 4, `extras_cost(min(demand, 4), frames)`, never a higher tier; the granted tier is the highest at or below it whose triangles fit and whose draw calls keep the frame at or under 48, and a tier the guard refuses reserves nothing, so a pinned lower tier or a refused tier returns its triangles to the near detail in the same allocation. The cloud, route, burst and hull caps equal `allocate`'s, and the graph loses at most `ceil(allowance / GEM_STEP)` gems (GEM_STEP 288). The allowance is 0 when the minimums overrun, or when the route, cloud, burst pool or hulls get less than they asked for; the extras are then the last claim, buying only what the graph left (the zero-cost sky when nothing is left). `XR_VISUAL_QUALITY=low` and `XR_EYE_CANDY=0` request tier 0 and reserve nothing; reduced motion leaves the motes drawn (still), so it changes neither tier nor cost. `allocate` is `allocate_with_extras` with tier 0. This replaces the earlier rule that graph caps are exactly `allocate`'s.
2. **Tiers by triangle cost:** 0 off; 1 static sky (0 triangles, 0 calls); 2 ribbon frames (24 triangles a frame; no call of their own, because the ribbon replaces the 1 px line in the frame's existing call, which the scene counts); 3 and 4 a 128- or 512-mote MultiMesh (one call). The scene counts every volume frame's call (`GraphScene._tick_frame_budget` adds `overhead_draw_calls()` per volume), so the extras never count one twice. The controller draws only the grant and reports what it drew, and the pass subtracts it from the measured `other_tris`.
3. **Tier steps on measured headroom.** The controller probes `viewport_get_measured_render_time_gpu` at start-up and steps on GPU ms (drop above 8 ms p95 at once, climb below 5.5 ms after 8 s, hold-off doubling after a reversal); the governor never requests below tier 1, because the sky costs nothing and swapping it flips the background in both eyes. GPU time is chosen only if most probe frames read nonzero, and in GPU mode about 2 s of consecutive zero readings fall back to frame-time p95 (ceiling tier 2, 20 s hold).
4. **Comfort.** The extras look right with reduced motion on (static sky, static ribbons, still motes); motion is added only when it is off. `XR_VISUAL_QUALITY=low` turns every extra off. The Environment is copied on write.
5. **Portal weights.** `FrameBudgetPass.set_volume_weights` weights the near-cap split by `drawn × weight`; empty or equal weights give the unweighted split exactly, and the `GEM_MIN` floor holds.

## Consequences

The extras draw 72 triangles at tier 2, 200 at tier 3 and 584 at tier 4 with three volumes, and nothing at tiers 0–1. The graph loses slightly more near detail than that, because gems and cylinders are bought in whole steps (288 and 30 triangles): 90, 210 and 606 near triangles at the production shape. Before the allowance the leftover at production density was under one near-detail step, so only the sky showed (measured: tier 1 at 13 164 nodes, tier 4 on the 1k fixture). With it, the allocator at the benchmark's production shape (13 164 nodes, `other_tris` 2 182, 6 000 cloud rows, a 13-row route) grants the requested tier: gems 35, 35, 35, 35, 33 and cylinders 7, 7, 4, 0, 6 for tiers 0–4, so tier 4 costs two gems (the allocator's output with three volume frames, not re-measured in the renderer). Tiers 2 and 3 are paid for in cylinder edges (7 down to 4 and to 0) with the gem cap unchanged; the cylinder cap takes what is left after the gem step and can move either way. **Owner decision (R12 F1, 2026-10-31): accepted as built.** At tier 3, which the governor settles at whenever tier 4 does not fit, every near edge is a ribbon. The alternatives were a cylinder floor ahead of the allowance, or paying in gems first (gems 34/34/32 for cylinders 14/10/16). R12 showed that, with gems held fixed, no cheaper ordering exists. The sky is the one extra that costs pixels rather than geometry. Volume frames are one call each, not one for all volumes. The frames' calls were never counted before the review fixes (`overhead_draw_calls` was read by no production code); the scene now counts them at every tier, and tier 2 adds none. At tiers 0–1 that makes the counted calls match the renderer's (two more than before on the benchmark's two frames). Stereo behaviour of the sky shader, the existence of the GPU timer on the XR viewport and fill rate in both eyes are unverified until a headset session.

## Verification

GPU timer: `perf/gpu_time_probe.gd` on the HP, windowed, XR off, Godot 4.6.1 and 4.8-beta2: nonzero and load-following (0.019 → 0.43 ms). Allocator: 28 `frame_budget` Rust tests (`cargo test --lib frame_budget`), including the allowance's bound swept over 32 node counts, the production-shape grant, the call-guard return and the zero-under-pressure cases. The pass-level GUT test `test_extras_cost_the_graph_only_their_allowance` and `test_low_cost_withdraws_the_request_at_once_so_no_allowance_is_held` (low cost sets the demand to 0 in `set_comfort`, not at the next pass tick, so a stale request holds nothing back) are new. GUT on `6f5e7ad48`, 4.6.1 and 4.8-beta2: 503 tests, 500 passing, 0 failing, 3 pending, `gut_guard` 48/48. Scene: GUT on the review-fix commit, 4.6.1 and 4.8-beta2 each 499 of 502 passing (3 pending, pre-existing), 0 failing, `gut_guard` 48/48. Benchmark (`XR_BENCH_CANDY`): see `docs/XR-client.md` "Visual extras and the budget layer" and the implementer's report; 13 164 nodes stays at or under 48 calls and 100k triangles at every tier. Mono desktop only.

## Review follow-up (R11, 2026-10-31)

Re-stamped to `a4c07caed`. Re-run: `git diff --stat 3fffb8a20bd767e0ca033dfb58436516de913889 a4c07caed3f05bc170a0096fdde878ceebbd19c1 -- xr-client/rust/src/frame_budget.rs xr-client/scripts/frame_budget_pass.gd xr-client/scripts/eye_candy.gd xr-client/scripts/emulated_volume.gd xr-client/scripts/spatial_environment.gd xr-client/perf/benchmark.gd xr-client/perf/gpu_time_probe.gd` gives `benchmark.gd | 6`, `frame_budget.rs | 22`, `eye_candy.gd | 101`, `frame_budget_pass.gd | 15` (97 insertions, 47 deletions) and nothing else. Fixed: the governor floor is tier 1 (F1); the tier-cost test measures the built scene and the fallback table has a parity test (F2); the GPU-mode governor leaves a dead timer for frame time (F3); the volume frames' draw calls are counted by the scene and `extras_cost` no longer charges them (F4); one cached cost table, the dead `_extras_calls` removed, the demand clamped to the top tier (F6, F7a, F7c). **Benchmark numbers are not re-measured:** the allocator-calls column in `docs/XR-client.md` predates the hook.

**Owner decision (F5, 2026-10-31): left as is.** The portal weights are almost inert at production density. The `GEM_MIN` floor (16) is dealt to every visible volume before any weighting, and the gem cap there is 35 (7 cylinders): with two visible volumes only 3 gems are weighted (about 19 against 16 for weights 1.0 and 0.15), and with three visible volumes the floors (48) exceed the cap, so the split is unweighted and the weights do nothing; the cylinder cap is below any floor. ADR-2166's "XE's weights are what keep the portals from taking budget" holds at the 1k fixture (gem cap 80) only. The owner chose on 2026-10-31 to leave the weighting and the floors unchanged (the two options considered were: the floor applies only to volumes with weight 1.0, the others flooring at `GEM_MIN/4`; or the portals are left out of the near split while one is entered). The same decision approved the extras allowance, which supersedes the earlier "extras never change the other caps" rule; see Decision 1 and the amendment below.

## Amendment: bounded extras allowance (owner decision, 2026-10-31)

The owner approved reserving up to tier 4 (ribbons plus 512 motes) ahead of the graph's near detail, so the extras show at production density, and left the portal weighting alone (R11 F5). Decision 1 is rewritten above; the rest of the record stands. `FrameCaps` gains `extras_allowance` (also in the GDScript caps dictionary and the pass's defaults), the triangles held back; it is 0 under pressure. The benchmark calls `allocate_with_extras` itself and calibrates `other_tris` before any extra is applied (2 182 at tier 0 and at tier 4 in the XE run), so the allowance is not charged twice and its allocator-against-measured parity needs no change; the renderer columns of `docs/XR-client.md` are not re-measured and say so.

Re-stamped to `6f5e7ad48` (2026-10-31, this amendment; previous stamp `a4c07caed`). Re-run: `git diff --stat a4c07caed3f05bc170a0096fdde878ceebbd19c1 6f5e7ad481fef9e7b4e527bf8d1e7107d866d9ec -- xr-client/rust/src/frame_budget.rs xr-client/scripts/frame_budget_pass.gd xr-client/scripts/eye_candy.gd xr-client/scripts/emulated_volume.gd xr-client/scripts/spatial_environment.gd xr-client/perf/benchmark.gd xr-client/perf/gpu_time_probe.gd` gives `eye_candy.gd | 11`, `frame_budget.rs | 271`, `frame_budget_pass.gd | 10` (242 insertions, 50 deletions) and nothing else. `evidence_class` and `acceptance_boundary` are unchanged: mono desktop and headless only.

## Amendment: separate splat account (owner decision, 2026-11-04, ADR-2170 Decision 7)

The owner accepted a splat account beside the extras allowance. `FrameCaps` gains `splat_tris` and the other splat fields. Splat triangles sit outside `TRI_LIMIT`, `tris_total` and `over_budget`. Splat draw calls (at most 1 per visible splat volume, 2 volumes) are reserved from the 48 before the extras are priced, so extras cannot take them. With no splat demand the allocation is identical: a sweep test asserts every non-splat field matches. The splat tier is stepped with this record's thresholds by its own governor (`splat_governor.rs`), whose frame-time fallback ceiling is tier 2. This also amends PRD-008's 100k-triangle budget for splat scenes; PRD-008 is archived, and the governing text is `docs/XR-client.md`.

## Re-verification — 2026-10-31 (`ca35fd9db`)

The only governed-path change since 6f5e7ad48 is the test module of `xr-client/rust/src/frame_budget.rs` (R12 F3: two pressure sweep tests). Allocator code is unchanged. `cargo test --lib frame_budget` in `xr-client/rust`: 30 passed; removing the route or burst pressure term fails exactly the matching new test. Evidence: `git diff 6f5e7ad48..ca35fd9db -- xr-client/rust/src/frame_budget.rs`.

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). The only change to `spatial_environment.gd` since `ca35fd9db` is the focus marker following the first held node in that node's volume frame (ADR-2172). The extras allocator, its budget and its tiers are untouched. The decision holds.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `f1fa1862c` are additive: `xr-client/rust/src/frame_budget.rs`: the ADR-2170 splat account (`allocate_with_splats`); `allocate_with_extras` delegates with an empty splat demand and a sweep test asserts identical output; `xr-client/scripts/frame_budget_pass.gd`: `set_splat_applied`, which subtracts applied splat primitives from `other_tris` as extras already are. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff f1fa1862c..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

Governed-path change since `5c94c3cbd`: `xr-client/scripts/spatial_environment.gd` (`75c94eeda`, ADR-2189 review). The comfort pair passed to `set_visual_comfort` (`:128`), and from there to `_eye_candy.set_comfort` (`:165`), is now resolved in this order:
1. an explicit `XR_REDUCED_MOTION` or `XR_VISUAL_QUALITY`;
2. otherwise the operator's stored HUD choice (`XrPrefs.KEY_REDUCED_MOTION`, `KEY_LOW_COST`);
3. otherwise reduced motion on and full visuals (`:76-87`).

HUD toggles persist the choice (`:192-198`). Decision 4 still holds: `XR_VISUAL_QUALITY=low` still turns every extra off, and the defaults are unchanged. A stored low-cost choice now also turns them off when no environment value is set. The allocator, tiers and governor are untouched. **Decision unaffected; status stays `proposed`/`partial`/`staged`.** Re-run: `git diff 5c94c3cbd..7bd25427e -- xr-client/scripts/spatial_environment.gd`. Checked by reading that diff; GUT was not re-run for this stamp.

## Re-verification — 2026-11-10 (`eba81532a`)

Governed-path change since `7bd25427e`: `xr-client/rust/src/frame_budget.rs` changed by `cargo fmt` only (`05a057268`): rustfmt applied to the file at `7bd25427e` reproduces it byte for byte. No budget, layer or allocator logic changed. **Decision unaffected.** Re-run: `git diff 7bd25427e..eba81532a -- <verified_paths>`. Checked by reading that diff; `scripts/xr-gate.sh` passed at `eba81532a` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-12-23 (`3cfb03d1c`)

The XR branch `revamp/xr-legible-hands` changes governed files:

- `xr-client/scripts/spatial_environment.gd`: only the size of the focus bracket, which is not one of the extras.

**Not checked clause by clause** (corrected 2026-12-26). The tiers, the allowance and the motes are untouched. The extras' cost does not depend on the new node radius, which changes no triangle count.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`xr-client/scripts/spatial_environment.gd`: with no environment value and no stored choice, low-cost visuals are on **on Android only**, which turns the extras off there until somebody measures a Quest. The order of the three sources, the allocator, the tiers and the governor are untouched, and so is the default on a desktop.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`spatial_environment.gd`: while the real room shows, the drawn floor is hidden and links are stronger; otherwise the values are as before. The extras and their budget are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

`eye_candy.gd` lost a signal nobody heard and a variable never read. Tiers, prices and the allowance are unchanged. The scene now counts one more draw call, the batched text, against the 48.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`spatial_environment.gd`: only the links' breathing changed. `benchmark.gd` follows the hands and rays into their one draw call. Tiers, prices and the allowance are unchanged. Hands and both rays now cost the 48 calls one, not up to four.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`shipping_scene.gd` measures every view again with a crowd, and `benchmark.gd` draws its two people through `crowd_view.gd`. The allocator is told the bodies' draw calls, which it did not count before. Its order and the extras are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`b7f975fce`, review of the crowd branch)

`frame_budget.rs`: a far node costs one triangle instead of two, so a gem's step is 289 and not 288, and the caps carry `tris_minimum`. At the production density of 13 164 nodes all 80 gems now fit where the text says 35; the tests that need a full budget use twice the nodes. `frame_budget_pass.gd`: hulls that are asked for are passed on, not only those on show. The allowance and its order are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

`benchmark.gd` opens the panel's pages by their new ids and allows frames for all nineteen. Budgets and layers are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff. The benchmark was not run.

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**Holds as far as the source can show.** 21 clauses hold, 0 differ, 2 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

8 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Not shown**

- Measured: the GPU timer reads nonzero and follows load on the HP
- Measured: 13 164 nodes stay within 48 calls and 100k triangles at every tier

**Holds**

- The extras live behind eye_candy.gd, a child of SpatialEnvironment (`xr-client/scripts/spatial_environment.gd:77-79`)
- Order: minimums, route, cloud, burst, hulls, splat calls, extras allowance, gems, cylinders (`xr-client/rust/src/frame_budget.rs:378`)
- The allowance is the cost of the requested tier, capped at tier 4; a refused tier reserves nothing (`frame_budget.rs:181`)
- Extras never add a call past 48; tiers 1-2 cost none, so they stay granted when other layers exceed 48 (`frame_budget.rs`)
- Extras leave the cloud, route, burst and hull caps equal to allocate's (`frame_budget.rs:378`)
- The graph loses at most ceil(allowance / GEM_STEP) gems, with GEM_STEP 289 (`xr-client/rust/src/lod.rs:160-168`, `frame_budget.rs:1668`)
- The allowance is 0 on a minimum overrun or when route, cloud, burst or hulls are short (`frame_budget.rs`)
- Tiers: 0 off; 1 sky, free; 2 ribbons, 24 triangles a frame, no call; 3 and 4 add 128 or 512 motes, one call (`frame_budget.rs:181`, `xr-client/scripts/emulated_volume.gd:202`)
- The scene counts each volume frame's draw call, so the extras do not count it twice (`xr-client/scripts/graph_scene.gd:4757-4773`, `emulated_volume.gd:161`)
- The controller draws only the grant, except in a preview with no budget pass, where it draws the request (`xr-client/scripts/eye_candy.gd`)
- The pass subtracts the applied extras from the measured other_tris (`xr-client/scripts/frame_budget_pass.gd:129`)
- GPU mode drops above 8 ms p95 at once, climbs below 5.5 ms after 8 s, and doubles the hold-off on reversal (`eye_candy.gd`)
- The governor never goes below tier 1, except under low cost or when XR_EYE_CANDY switches extras off (`eye_candy.gd`)
- GPU time needs a mostly nonzero probe; about 2 s of zeros falls back to frame time (tier 2, 20 s hold) (`eye_candy.gd`)
- With reduced motion the sky, ribbons and motes are still; only the motes move when it is off (`ambient_mote.gdshader:38-42`, `eye_candy.gd`)
- XR_VISUAL_QUALITY=low turns every extra off, as does a stored low-cost choice or the Android default (`spatial_environment.gd:83-92`, `eye_candy.gd`)
- The Environment is copied before the extras change it (`eye_candy.gd`)
- Portal weights split the near cap by drawn x weight; empty or equal weights give the unweighted split (`frame_budget.rs:646`, `frame_budget_pass.gd:182-194`)
- The GEM_MIN floor holds in the split unless the volumes' floors together exceed the gem cap (`frame_budget.rs:646`)
- Splat triangles stay outside the limit; at most 2 splat calls are reserved before extras are priced (`frame_budget.rs:378`)
- The splat tier has its own governor with the same thresholds and a frame-time ceiling of tier 2 (`xr-client/rust/src/splat_governor.rs`)
