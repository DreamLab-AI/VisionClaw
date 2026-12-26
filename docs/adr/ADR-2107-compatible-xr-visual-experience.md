---
id: ADR-2107
title: A shared XR visual language with reversible comfort and rendering budgets
date: 2026-09-07
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: d40acfde3d141ee112a87db48bd6075e6cb61342
verified_paths: [xr-client/scenes/GraphScene.tscn, xr-client/scenes/HUD.tscn, xr-client/scripts/spatial_environment.gd, xr-client/scripts/xr_theme.gd, xr-client/scripts/hud.gd, xr-client/scripts/radial_menu.gd, xr-client/scripts/dwell_reticle.gd, xr-client/scripts/agent_avatar.gd, xr-client/materials/spatial_floor.gdshader, xr-client/materials/edge_flow.gdshader, xr-client/tests/spatial_visual_fixture.gd, xr-client/tests/unit/test_xr_visual_accessibility.gd]
owner: jjohare
review_trigger: Headset acceptance, a renderer change, or a change to graph instance channels and world-radius compensation.
repo: visionclaw
domain: BASELINE-architecture
lineage: Extends ADR-2004 client-runtime baseline without changing the desktop validation or Quest shipping target.
---

# ADR-2107 — A shared XR visual language with reversible comfort and rendering budgets

## Context

The user authorised a substantial visual upgrade alongside the estate closeout. The existing client has real graph instancing, world-space panels, proximity labels and interaction semantics that must survive a visual revision. Compatibility rendering remains the established desktop OpenXR path. A desktop screenshot cannot establish binocular comfort, controller usability or mobile frame budgets.

## Decision

Use one navy/cyan instrument palette across the seven-tab HUD, radial menu and dwell indicator. Shared opaque panel surfaces, larger typography, consistent spacing and explicit hover/focus outlines provide contrast without bloom. Status text and existing interaction semantics remain visible; colour does not replace them. The radial backdrop is stationary and non-interactive.

Give the graph a restrained procedural sky and shadow-free cool key/warm fill. Preserve the opaque/faded MultiMesh split, per-instance colours, centrality/fold/query channels and four edge relation styles. Reduce fixed-purple emission and oversized node halos. Antialias semantic dashes with shader derivatives, correct the reversed smoothstep and dephase optional edge pulses by instance. Do not add screen-space effects, shadow maps, external textures or a new renderer dependency.

A stationary, metre-spaced grid supplies scale independently of GraphRoot. It is transparent, writes no depth, and has maximum opacity 0.35 so translating the graph beneath the ground does not hide it behind an opaque floor. Low-cost mode removes it. A single pooled, depth-tested billboard brackets the hovered or grabbed node at its actual world position; it expires after 350 ms without a refreshed target. Its diameter follows node-size preference rather than GraphRoot scale because production node buffers already compensate that scale to preserve world radius. It does not move the camera or scan every node each frame.

Reduced motion defaults on. It stops query/edge pulsing and agent bobbing while preserving status colours and badges. Balanced quality uses 2× MSAA on desktop viewports and the restrained halo pass. MSAA stays off whenever the viewport is an XR viewport (`Viewport.use_xr`): under the Compat renderer the OpenXR multiview swapchain cannot be multisampled, and forcing it leaves both eye framebuffers incomplete (`GL_INVALID_FRAMEBUFFER_OPERATION` every frame, black headset). Verified on VIVE Pro / SteamVR 2.16.7 with Godot 4.6.1 and 4.7.2 on 2026-09-08; this keeps the `project.godot` `msaa_3d=0` invariant recorded in XR-client.md. Low-cost quality disables MSAA, node halos, edge pulses and the ground grid. Help-page controls apply these choices immediately through the scene-local environment; material duplication makes toggling reversible without modifying shared resources. `XR_REDUCED_MOTION=0` opts into motion; `XR_VISUAL_QUALITY=low` seeds low-cost mode. Preferences currently last for the running scene; environment settings provide launch defaults.

## Source and verification

The implementation is in `xr-client/scenes/{GraphScene,HUD}.tscn`, `xr-client/scripts/{spatial_environment,xr_theme,hud,radial_menu,radial_backdrop,dwell_reticle,agent_avatar}.gd` and the node/edge/floor/focus materials. `graph_scene.gd` continues to own interaction and radius compensation. The verification commit records the implemented source revision validated below.

On 2026-09-07 the current native GDExtension was rebuilt with `cargo build --locked --offline --lib`. The previously copied September 5 binary exposed an obsolete three-argument `connect_to_url`; current source and GDScript both use two arguments. Validation uses the rebuilt library, not that stale artefact.

The integrated suite passed **83 tests and 314 assertions, with no risky tests**, under Godot 4.3, GUT 9.3.1 and actual GL compatibility rendering on the GUI sidecar's X display. Six stale test node paths were corrected to the current GraphRoot spawners and reparented HUD. The deterministic production-material fixture rendered under Godot 4.6.1, exercising 48 opaque nodes, one faded node, 60 edges and all four relation styles; its comfort assertions check reversible halo/MSAA/grid changes and stopped pulses. The HUD gallery renders all seven tabs plus radial controls.

Godot 4.6.1 conflicts with GUT 9.3.1's `Logger` class; the pinned 4.3 engine therefore runs GUT. Headless font metrics differ from actual GL and are not accepted as panel-fit evidence. A 4.6.1 headless editor import crashed in the engine; actual GL rendering succeeded. Initial receipts contained unset ViewportTexture and two texture-release diagnostics at shutdown. Commit `6dd349544` removed premature serialised texture references and binds the actual viewport textures in `_ready`; the final integrated suite and gallery verify removal of the unset-texture error. The final combined software-GL suite still reports two 349,524-byte texture-release diagnostics at process shutdown despite all assertions passing. Their cause remains unresolved; this record does not claim an error-free renderer log. The earlier diagnostics remain in historical receipts.

The XR workflow retains its existing GUT job identifier and pinned Godot 4.3/GUT 9.3.1 versions. It imports global script classes first, then runs the suite on Xvfb with software GL and dummy audio so the panel-fit gate uses rendered font metrics. Android export remains a separate advisory job.

## Acceptance boundary

Implementation is partial and activation staged until a fresh headset session checks stereo compositing, near/far text readability, translated/scaled graph focus, both comfort modes and controller/dwell operation against measured frame times. Quest packaging remains subject to the existing Android toolchain and device acceptance; this revision does not certify it. No live authenticated graph workload or headset was used for the new visual captures. Desktop software-display throughput is not a headset performance measurement.

## Re-verification — 2026-09-21 at 997440cd0717d4c5f9341369571fc69fcf5a38d6

**Governed change since `3eb2ffae5`:** `xr-client/scripts/hud.gd` +1/-4 — the
Agent Demo button's tooltip was reworded and `_mk_swarm_row` no longer prefixes
a synthetic agent's name with `[demo]`. Both are ADR-2109 D5 ("the synthetic
agents play as real agents") landing in the HUD.

**Decision unaffected.** Nothing in the palette, typography, spacing,
hover/focus outlines, MSAA-off-under-XR rule, reduced-motion default, ground
grid or focus bracket changed; the edit is two lines of row text inside the
Swarm page. The acceptance boundary (implementation partial, activation staged
until a fresh headset session) is unchanged and is *not* re-asserted here.
`verified_commit` moved to the CI-repair commit.

## Re-verification — 2026-10-07 at b6fbe772d (XR beat clock, memory bursts, attention heat; ADR-2134)

**Governed change:**
- `xr-client/materials/edge_flow.gdshader` (and `node_halo.gdshader`) gain a `beat_pulse` uniform: an alpha/emission swell on the beat, set per frame on the scene-local material duplicates by `beat_pulse.gd`.
- `xr-client/scripts/hud.gd` gains a Session-page Beat row (status, Tap, Mic, Bursts), all through `_press_fire` and the `xr_theme` styles, plus a header MIC badge and Key-tab rows for beam actions and burst verbs.

**Decision holds.** There is no screen-space effect, shadow map, texture or renderer dependency, and the swell is emission only. Reduced motion stops the beat swell entirely, as it stops the travelling edge and query pulses: the uniform is held at exactly 0, and only the HUD Beat readout shows the tempo (Rust `reduced_motion_stops_the_pulse_entirely`, GUT `test_relayed_beat_clock_drives_the_shared_shader_uniforms`). An interim 0.25 cap was withdrawn before merge. Low-cost mode removes the halo pass, and with it the halo swell. Panel fit is covered by GUT `test_no_page_overflows_its_host` and `test_session_beat_row_fires_on_press_and_fits` (123 pass on HP, headless metrics; the rendered-font check stays with the Xvfb CI job).

## Re-verification — 2026-10-07 at 39f580e93 (merged XR parity tree)

The merge of `feat/xr-cloud` (1c03ffb2a; it carries `feat/xr-graph`) brings these into one tree with the ADR-2134 work:
- xr-cloud's memory cloud and route layers (WP6/7);
- xr-graph's palette, settings sync, hulls and node LOD (WP1/2/4).

Those branches did not move this record's `verified_commit`, so the combined state is re-verified here. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 105 integration tests, and GUT on HP Godot 4.6.1 (`--xr-mode off`) passes 149 tests.

`hud.gd` adds xr-graph's domain and hull key rows and xr-cloud's Memory/Cloud toggles. No `Button.new()`/`CheckButton.new()` sits outside `_press_fire`. The new materials (`memory_route.gdshader`, cluster hull, impostor) are additive or unshaded geometry: no `SCREEN_TEXTURE`, depth texture or post-process ("glow" appears only as a uniform name and in comments). The page-fit tests pass. **Decision unaffected.** Reduced motion holds the beat swell at 0 (see above).

## Re-verification — 2026-10-07 at 944cba88c (xr-graph halo quads and edge LOD merged)

The merge of `feat/xr-graph` (944cba88c) brings in xr-graph's halo quad layer (`NodesHaloMulti`, `node_halo_quad.gdshader`), its edge LOD (near cylinders plus far camera-facing ribbons sharing `edge_flow_common.gdshaderinc`) and the avatar quaternion slerp. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 111 integration tests; GUT on HP Godot 4.6.1 (`--xr-mode off`) runs 161 tests, 158 passing and 3 GL-only tests pending headless.

The halo is now an unshaded, additive camera-facing quad and the far edges are ribbons, with no screen-space effect, texture or renderer dependency. Under reduced motion `spatial_environment.gd` zeroes `query_pulse_depth` on the halo material and `pulse_energy` on the cylinders. `NodeLod.sync_edge_params` copies the cylinder parameters to the ribbons every frame, so the ribbons stop pulsing too. The beat swell lives in `edge_flow_common.gdshaderinc` and `node_halo_quad.gdshader` and is held at 0 under reduced motion. **Decision unaffected.**

## Re-verification — 2026-10-07 (integration merge)

At 8f375c132, which merges `feat/xr-graph` (f1ef384dc, carrying f65c69e24 and f08192d1c) into the memory-cloud-explorer integration branch. Governed changes since 944cba88c are in `hud.gd` (+30/-9) and `xr_theme.gd` (+10). They are draw-call work on the HUD.

- `hud.gd` attaches `hud_batching.gd` and `hud_render_on_demand.gd` to the HUD viewport (`:268-269`). It drops the page-host clip (`:412`) and throttles the FPS readout to 2 s (`:57`). It also gives the cheat-sheet headings the palette cyan.
- `xr_theme.gd` sets a bundled font, `fonts/HudSans-SemiBold.ttf` (`:15`, `:31`; Open Sans plus symbol glyphs, licences in `fonts/LICENSE-HudSans.txt`). RichText bold now uses the same face (`:58`).

**Decision holds.**
- The palette and the opaque boxes survive. `hud_batching.gd` draws each control's current-state box, including hover and focus (`:125-129`), as nine-patches from one runtime-generated atlas rather than as `StyleBoxFlat` polygons.
- A font is not a texture or a renderer dependency, and there is still no screen-space effect or shadow map.
- Status text stays text. Headings keep their capitalised labels, and colour adds emphasis without replacing them.
- MSAA is still off under XR (`spatial_environment.gd:117`).
- Removing the clip moves the guard against page overflow onto the GUT fit tests (`test_no_page_overflows_its_host`).

**Drift noted, not edited.** The Decision says "seven-tab HUD", but `TAB_ORDER` has had eight tabs since the Key tab was added before 944cba88c (`hud.gd:183`: graph … key, session, help). The palette covers all eight, so the commitment stands. The tab count in the accepted text is out of date. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext --offline` passes 363 library + 118 integration tests across 17 integration binaries, 0 failed, including `wire_freshness_and_frame_policy.rs`. GUT was not re-run in this pass; the HUD and FrameBudget GUT receipts are those recorded on the sprint branches (f65c69e24, 5f53cba68). The acceptance boundary is unchanged.

## Re-verification — 2026-10-07 (35bd7c6bc)

Governed change at 48e1bf327 (`feat/xr-cloud-parity`): `xr-client/scripts/hud.gd` +34/-1. Related ungoverned change checked in the same pass: the memory route's depth handling and framing cue (`xr-client/rust/src/memory_route.rs`, `memory_cloud_layer.gd`, `memory_route.gdshader`).

**What changed:**
- **HUD.** The HUD panel material gets `render_priority = OVERLAY_RENDER_PRIORITY` (20) (`hud.gd:158`, `:273`). The Graph page gains one `MemoryRouteStats` line (20 px font, 2 px separation) under the Memory buttons. It is hidden while there is no route (`:499`, `set_memory_route_line` `:1154`).
- **Route.** The tube, beads and rings draw with `depth_test_disabled, depth_draw_never` (`memory_route.gdshader:15`) at `ROUTE_RENDER_PRIORITY` 10 (`memory_route.rs:84`; `memory_cloud_layer.gd:175`, `:184`, `:202`). They therefore draw over the glass nodes and anything else in the scene, including controller geometry. The hover label is `no_depth_test` at 20 (`memory_cloud_layer.gd:220-221`).
- **Framing cue.** Instead of the desktop's camera fly-to, a 4.5 s cue (`CUE_SECONDS`, `memory_route.rs:96`) shows 12 guide dots running from the right controller to the answer and highlights the answer ring.

**Decision holds.**
- **No screen-space effect or new renderer dependency.** Disabling the depth test and setting draw order are pipeline state of the one multiview draw, so both eyes agree. No pass, texture or draw call is added: the dots ride the bead MultiMesh.
- **The HUD stays above the route.** `HUD.tscn` `Mat_hud` is `transparency = 1` (`:12`). That puts the panel in the transparent pass, where priority 20 sorts it after the route at 10. A Rust test pins both constants and the `hud.gd` value (`memory_route.rs:1788-1801`).
- **Comfort: the head is never moved.** The cue replaces the desktop camera move.
- **Reduced motion.** `cue_at(_, true)` drops the travelling brightness wave (`march: None`) and the ring growth (`memory_route.rs:759-770`). The dots are frame-to-frame identical and the ring only brightens (`reduced_motion_cue_holds_still_and_never_grows_the_ring`, `:1649`). The opacity fade-in and fade-out remain; they change opacity, not position. `animate` shows the route converged with no beat pulse (`:709-725`). This matches XR-client.md 0.1.12.
- **Fit.** Panel fit (Invariant 5) is recorded as 530 px ≤ 532 in XR-client.md. GUT was not re-run in this pass.

**Open comfort item, not a breach.** Because the route ignores depth, it paints over the right controller's opaque 6 mm `AimRay` (`graph_scene.gd:2163-2176`), the only controller-attached geometry the app renders. It also paints over any runtime-composited hand that sits inside the app layer. A nearer object visibly behind a farther line is a stereo occlusion/disparity conflict. Neither this record nor the XR-client Invariants (1–10) prohibit it, and the focus bracket, the only element this Decision requires to be depth-tested, is unchanged. Whether it is acceptable belongs to the existing acceptance boundary (a headset session checking stereo compositing and both comfort modes). Implementation stays partial and activation staged.

Suite at 35bd7c6bc: `cargo test --offline` in `xr-client/rust` passes 384 library + 118 integration tests, 0 failed.

## Re-verification — 2026-10-07 (b63d35f8a)

Merging fix/xr-held-above-route adds a priority layer under this record's comfort rules: memory route 10 < held aim rays 15 < HUD and radial menu 20 (`radial_menu.gd` now sets OVERLAY_RENDER_PRIORITY; a compile-time assert in `memory_route.rs` pins the order). The aim ray keeps its depth test, so it never shows through scene geometry; it only wins against the depth-ignoring route, removing the conflicting depth cue the previous re-verification raised as an open item. No head-moving behaviour, colour, MSAA or reduced-motion rule changed. Decision holds; open item closed.

## Re-verification — 2026-10-07 at ed4c9db3c

New HUD controls (the separation row on the Layout page, and Memory Search mode on the Query page) are press-fire and fit the 532 px host (Layout 529 px, memory search ≤532 px, GUT-tested); `xr_theme.gd` adds a larger slider grab only. No post-processing or renderer change. Decision holds.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

`hud.gd` loses the Layout-page separation row and gains the Memory Search keyboard. Every key is press-fire, and the keyboard page fits the 532 px host (GUT `test_the_keyboard_opens_in_place_types_and_submits_inside_532px`). Its labels use only glyphs in the HUD font (`test_hud_batching`), so the HUD stays one batch. `xr_theme.gd` only rewords a comment. Route draw order and the framing cue are unchanged. Decision holds. GUT on HP: 218/218. Citations at 31bc3d3a1: `xr-client/scripts/hud.gd:714` (`_build_memory_keyboard`), `:745` (`_keyboard_key`, press-fire, hint), `xr-client/tests/unit/test_memory_search.gd:239` (532 px fit), `xr-client/tests/unit/test_hud_batching.gd:133` (glyph check), `xr-client/scripts/xr_theme.gd:59`.

## Re-verification — 2026-10-08 at 131f06632 (Scope key, deferred-walk fix)

The memory keyboard gains a Scope key (`xr-client/scripts/hud.gd:783` `set_memory_scopes`; press-fire, hinted, clipped label), so the page height and the 532 px fit are unchanged. `hud_batching.gd:210` (`_walk_if_valid`) skips the deferred batching walk for a control freed before it runs, which removes the live-log error "Cannot convert argument 1 from Object to Object" (`test_a_control_freed_before_its_deferred_walk_logs_no_error`). The HUD still batches as before. Decision holds. GUT on HP: 222/222, guard 31/31.

## Re-verification — 2026-10-08 at 8e5ab0dc2 (ADR-2136 amendment, hit.position)

`hud.gd:883` changes only a hit row's hint text (sampled, outside the sample, unplaceable). Hits outside the sample show ☐, which is in the HUD font (the glyph guard rejected ○). The ghost marks ride the route's existing ring MultiMesh: no extra draw call, and the benchmark is unchanged (34 DC, 94,566 tris). Decision holds. GUT on HP: 222/222.

## Amendment — 2026-10-19

Re-verified at b4a175412. The visual commitments hold; one sentence of the Decision is out of date, as the 2026-10-07 integration re-verification already noted. Governing doc `docs/XR-client.md` is amended in the same change (tab order, line 192).

- **Drifted: "seven-tab HUD".** `TAB_ORDER` is now ten tabs: `graph, layout, forces, shapes, query, pins, swarm, key, session, help` (`xr-client/scripts/hud.gd:229`; pages built `:462-470`). Added since this record: Key, Forces (semantic physics group), Shapes (planes, radial shells, cycles), and Layout split (ADR-2138). The navy/cyan palette, shared `xr_theme.gd` styles and press-fire controls apply to every page, so the commitment is intact; read the Decision as "the tabbed HUD". `docs/XR-client.md:192` listed nine tabs (no Forces) and now lists ten.
- **Holds, anchors refreshed (source reading, no Godot run).** MSAA off under XR and in low-cost mode (`scripts/spatial_environment.gd:117`; `project.godot:59` `msaa_3d=0`); reduced motion defaults on, with `XR_REDUCED_MOTION=0` opting out and `XR_VISUAL_QUALITY=low` seeding low-cost (`spatial_environment.gd:67-69`); low-cost hides the floor, halo layer and edge pulses (`:106-107`, `:135-143`); hover/grab bracket expires after 350 ms (`FOCUS_TIMEOUT_MSEC`, `:7`); grid is unshaded, `depth_draw_never`, alpha clamped to 0.35 (`materials/spatial_floor.gdshader:4`, `:35`); edge shader writes no depth (`materials/edge_flow.gdshader:9`); avatar reduced-motion default true (`scripts/agent_avatar.gd:65`). Governed diff `8e5ab0dc2..b4a175412` in `hud.gd` is the new tabs and rows (Forces, Shapes, Agent Offsets, Backend toggle per ADR-2143, Supply swatch) and adds no screen-space effect, texture or renderer dependency. The acceptance boundary is unchanged: no headset session was run, implementation stays `partial` and activation `staged`.

Re-verified 2026-10-30 at c75004696: `xr-client/scripts/hud.gd` gains the backend capability table (`set_backend_capabilities`, greyed controls, hidden Forces/Swarm/Pins tabs on Codescape) and a third colour-mode face (ADR-2143 A6). The visual commitments are unchanged: controls are disabled, never hidden, except tabs; `TAB_ORDER` is still the ten tabs (`hud.gd:236`); `OVERLAY_RENDER_PRIORITY` `:192`, applied at `:319`; `_build_memory_keyboard` `:836`, `_keyboard_key` `:872`, `set_memory_scopes` `:901`, `memory_typed:` emitted at `:930`, `set_memory_route_line` `:1647`. These supersede the older `hud.gd` line numbers. The decision holds.

Re-verified 2026-10-30 at feb3c81a3 (merge of `xr/p1-a`, phase-1 XR; ADR-2158/2159/2164). Source reading, no Godot or GUT run, so panel fit is not re-asserted here. `xr-client/scenes/GraphScene.tscn` adds only `current = true` on `XRCamera3D` (`:107`), so a `use_xr` viewport has an XR camera current (the Godot 4.8 warning handled at `graph_scene.gd:624`). No renderer, MSAA or environment setting changed. `xr-client/scripts/hud.gd` (+79/-24) replaces the Session-page backend toggle with a focus button and three volume show/hide buttons in the same row (`set_volume_state` `:1641`; buttons built through `_press_fire`, with hints). It adds a `Links` toggle on the Shapes page's Cycles row (`_action_btn`, grid widened to 3) and link counts on the debug strip. `set_backend_capabilities` (`:1477`) now drops freed buttons before greying. Status stays text ("focus <name>", "off", "×"). New ungoverned render surfaces were checked against the "no screen-space effect, shadow map, texture or renderer dependency" rule. The link layer is one `unshaded, cull_disabled` MultiMesh with shadows off (`link_layer.gd:38-79`), and the emulated volume frame and handles cast no shadows (`emulated_volume.gd:70`, `:101`). Neither adds a screen texture, depth texture or post-process. Anchors at HEAD (moved): `OVERLAY_RENDER_PRIORITY` `hud.gd:192`, applied at `:328`; `TAB_ORDER` (still ten tabs) `:245`; `_build_memory_keyboard` `:850`; `_keyboard_key` `:886`; `set_memory_scopes` `:915`; `memory_typed:` emitted at `:944`; `set_memory_route_line` `:1700`. **Open item:** the Session connection row now holds five buttons (reconnect, focus, three volumes). The 532 px fit gate (`test_no_page_overflows_its_host`) was not run in this pass. The acceptance boundary is unchanged (implementation `partial`, activation `staged`). The decision holds.

Re-verified 2026-10-30 at 2a763c423 (spatial-volume UX). `hud.gd` adds a press-fire "Front" button to the Session row beside Focus (`volume_front:<id>`) and a selection line on the connection status label (`set_selection_info`). The page height is unchanged, because the button shares the existing row. `test_hud_tabs` asserts that the row's minimum width fits the panel, and the overflow test still passes. `_on_node_grabbed` now also selects the held node. The scene adds two world-space aids, both Compatibility-safe: selection markers (one MultiMesh, unshaded, alpha, `HELD_RENDER_PRIORITY`, at most 16 instances) and a billboard `Label3D`. GUT 414/411 (3 GL-only pending) on the HP on 4.6.1 and 4.8-dev5. The visual commitments hold.

Re-stamped to `e49db1836` (2026-10-31, ADR-2166, spatial volumes can be entered). Re-run: `git diff --stat 2a763c423cff1fc63e0db2813a64a8a29562e118 e49db18363bd3822016e9dde1e9eafe73322a5b8 -- xr-client/scenes/GraphScene.tscn xr-client/scenes/HUD.tscn xr-client/scripts/spatial_environment.gd xr-client/scripts/xr_theme.gd xr-client/scripts/hud.gd xr-client/scripts/radial_menu.gd xr-client/scripts/dwell_reticle.gd xr-client/scripts/agent_avatar.gd xr-client/materials/spatial_floor.gdshader xr-client/materials/edge_flow.gdshader xr-client/tests/spatial_visual_fixture.gd xr-client/tests/unit/test_xr_visual_accessibility.gd` gives only `xr-client/scripts/hud.gd | 15 +++` (an **Enter**/**Leave** press-fire button in the Session row, `set_volume_state` relabels it). The Session row now holds seven buttons (reconnect, focus, front, enter, three volumes). The overflow gate `test_hud_tabs.gd::test_no_page_overflows_its_host` passed on the HP on 4.6.1 and 4.8-dev5 (full GUT 47/47 scripts, 0 failing; no `[HUD overflow]` line in either log). Two new render surfaces were checked against the rules above. The portal membrane (`materials/portal_membrane.gdshader`) is `unshaded, blend_add, depth_draw_never, cull_disabled`, depth test on, shadows off, one MultiMesh, and samples neither the screen nor the depth texture (a unit test greps the shader for both). The reduced-motion dim is one unshaded alpha quad on the camera (`no_depth_test`, `render_priority` 127, `QuadMesh` 3 m at 0.2 m), shown for 0.24 s per transition, and nothing is sampled. Neither is a screen-space effect, shadow map, texture or renderer dependency. Headless only: stereo, fill rate and the real-renderer shader compile are not re-asserted, and the acceptance boundary is unchanged (implementation `partial`, activation `staged`). **The decision holds.**

Re-stamped to `8e92c5d5c` (2026-10-31, ADR-2167, the visual extras). Re-run: `git diff --stat e49db18363bd3822016e9dde1e9eafe73322a5b8 8e92c5d5c552164a9190424ef0cf637edc455455 -- xr-client/scenes/GraphScene.tscn xr-client/scenes/HUD.tscn xr-client/scripts/spatial_environment.gd xr-client/scripts/xr_theme.gd xr-client/scripts/hud.gd xr-client/scripts/radial_menu.gd xr-client/scripts/dwell_reticle.gd xr-client/scripts/agent_avatar.gd xr-client/materials/spatial_floor.gdshader xr-client/materials/edge_flow.gdshader xr-client/tests/spatial_visual_fixture.gd xr-client/tests/unit/test_xr_visual_accessibility.gd` gives only `xr-client/scripts/spatial_environment.gd | 16 ++++` (it builds the `EyeCandy` controller and forwards `set_visual_comfort` to it; `get_eye_candy()`). The visual commitments hold. Low-cost mode still disables MSAA, node halos, edge pulses and the ground grid, and now also every extra (tier 0, line frames, the scene's own sky); reduced motion still defaults on and the extras are static under it; MSAA stays off in XR (the line is `spatial_environment.gd:125` at `8e92c5d5c`, moved down eight lines by the controller block above it; its condition `low_cost or viewport.use_xr` is unchanged); no glow, bloom or post-process was added (`test_eye_candy.gd` greps the three new shaders and the controller for screen and depth reads, `SubViewport`, `msaa_3d` and glow). The three new materials were compiled on a real GL renderer on the HP (Godot 4.6.1, mono desktop: a benchmark at every tier and the fixture screenshot at tier 4, no shader error in the log). GUT on the merged tree on the HP: 489 of 492 passing, 3 pending, 48/48 scripts, no parse errors, on 4.6.1 and 4.8-beta2. Not re-asserted: stereo, the headset, fill rate in both eyes, and the sky shader under multiview. Implementation stays `partial` and activation `staged`.

## Re-verification — 2026-10-31 (`ecd78b6cb`)

Re-verified 2026-11-01 at `ecd78b6cb`: the only change to the governed path is `xr-client/scripts/hud.gd`, where `KEY_EDGE_FLOW` (the Key page swatch mirroring the graph's flow-edge colour) moves from cyan to gold and its label gains "breathes slowly". It changes no HUD panel palette, no tab, and nothing this record decides. Evidence: `git diff 8e92c5d5c..ecd78b6cb -- xr-client/scripts/hud.gd` (2 lines).

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). Two changes since `8e92c5d5c`. `hud.gd`: the edge key is now gold with the text "breathes slowly" (lead, 2026-11-01). `spatial_environment.gd`: the focus marker follows the first held node in that node's volume (ADR-2172). One recorded exception to the reduced-motion paragraph: the gold-edge breathe (`breathe_period` 36 s, `breathe_depth` 0.8) is a whole-edge luminance swell with nothing travelling and stays on under reduced motion by the owner's choice (2026-11-01); the travelling edge pulse, the beat swell and the query pulse still stop. The rest of the decision holds.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `f1fa1862c` are additive: `xr-client/scripts/hud.gd`: a credits line shown only when a splat scene sets one, and an Enter/Leave Splat Scene button hidden until one is loaded. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff f1fa1862c..5c94c3cbd -- <governed path>`.

## Amendment — 2026-11-07 (re-verified at `7bd25427e`)

Governed-path changes since `5c94c3cbd`:
- `xr-client/scripts/hud.gd` (+565/-97; `ac0d68913`, `858cf136f`, `d4e5da63d`, `5bd403f26`, `b33934535`, `75c94eeda`, `1351c17bb`) implements ADR-2189's information architecture. The Decision's "seven-tab HUD" is now a rail of seven sections over 13 pages (`TAB_ORDER` `:272`, `section_ids()` `:555`, `_show_section` `:1949`). Each section is still a styled tab button, and the panels still take the shared `XrTheme` palette. `test_xr_visual_accessibility.gd` now iterates `section_ids()` and `_show_section` and asserts the same outline and surface contrast. The palette and contrast decision stands; only the tab count is out of date. ADR-2189 owns the menu structure.
- `xr-client/materials/edge_flow.gdshader` (`d4e5da63d`): an edge with a greyed-out end (`INSTANCE_CUSTOM.r = 1`) draws at `grey_alpha = 0.3`. This is ADR-2188 D4's grey-out, not removal. Style codes, antialiasing and pulse dephasing are unchanged.
- `xr-client/scripts/spatial_environment.gd` (`75c94eeda`): the comfort choices persist. An explicit `XR_REDUCED_MOTION`/`XR_VISUAL_QUALITY` still wins. Otherwise the stored HUD choice applies (`XrPrefs.KEY_REDUCED_MOTION`/`KEY_LOW_COST`, `user://xr_prefs.cfg`). Otherwise the defaults apply, **reduced motion on** and full visuals (`:76-87`), and HUD toggles write the choice back (`:192-198`). The reduced-motion default holds for a fresh install.

**Decision holds, with the tab count superseded by ADR-2189; status stays `partial`/`staged`** (no new headset session). Re-run: `git diff 5c94c3cbd..7bd25427e -- <verified_paths>`. Checked by reading that diff; GUT was not re-run for this stamp.

## Re-verification — 2026-11-10 (`eba81532a`)

Governed-path change since `7bd25427e`: `xr-client/scripts/hud.gd` gains the build stamp in the Session header row (`_build_session_page` `:1568`, `set_build_info` `:2081`; `614f0b9b6`). It shares the header's row, so the page keeps its height, and it changes no colour, glow, material or comfort setting this record governs. **Decision unaffected.** Re-run: `git diff 7bd25427e..eba81532a -- <verified_paths>`. Checked by reading that diff; `scripts/xr-gate.sh` passed at `eba81532a` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-12-20 (`6a498d9a7`)

`xr-client/scripts/hud.gd` (and `scenes/HUD.tscn`) changed only in the intervention panel (`c908096d5`): an attribution notice label, a decide body carrying the outcome alone, and an outcome notice. Nothing this record governs is touched. **Decision unaffected.**

## Re-verification — 2026-12-20 (`aafb185d2`)

Governed change in `4c772288d..aafb185d2` (branch `fix/golden-thread-2026-12-20`, ADR-2233): `xr-client/scripts/hud.gd` changed only in the intervention panel: the notice now says decisions are signed by the human's own signer, the intent goes to `/api/broker/cases/{id}/signer-decisions` with the action and the human's own reasoning, and the HUD polls and shows the signer states. Nothing this record governs is touched. The decision holds.

## Re-verification — 2026-12-20 (`91313d934`)

Governed change in `51982453a..91313d934` (branch `fix/golden-thread-2026-12-20`):

- `xr-client/scripts/hud.gd` (`3d0ca99fc`) gains a reasoning line and an on-screen keyboard (a second `OnscreenKeyboard` instance) in the intervention panel, so the human can type the reasoning sent with a headset decision; nothing else in the file changes. Not run (no Godot here).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`c7a362f84`)

Governed change in `83aed36f9..c7a362f84` (branch `fix/golden-thread-2026-12-20`, fixes after an independent review):

- `xr-client/scripts/hud.gd` (`f8c55fa0f`): when the server answers `device_not_paired`, the HUD asks for a one-time pairing code with a device-signed request and shows it with the device key (ADR-2233 note of 2026-12-21); nothing visual or spatial changes. Not run (no Godot here).

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `c7a362f84..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

Palette, sizes, outlines and render order are unchanged. The decision holds.

## Re-verification — 2026-12-22 (`5b27585e1`)

Governed changes in `ed35652a5..5b27585e1`, where the finished branches of 2026-12-21 are merged:

- `xr-client/scripts/hud.gd`: Approve and Deny need a second press within six seconds (ADR-2033); the two buttons change their text while waiting. No tab, colour, layout or render setting changed.

**Not checked clause by clause** (corrected 2026-12-26). Read as a diff after the merge. At the merged code the workspace's tests gave 4455 passed and 37 failed: 35 library tests that fail by the same name at `57e2960d6` (no GPU here), one timing test that passes when run alone, and the crate-layer check (ADR-2005).

## Re-verification — 2026-12-23 (`3cfb03d1c`)

The XR branch `revamp/xr-legible-hands` changes governed files:

- `xr-client/scenes/GraphScene.tscn`: the empty `OntologyMulti` node and two unused material references are gone.
- `xr-client/scripts/hud.gd`: a wider rail with clipped labels, a Key row for community 0, corrected Help and Pins text, and a case panel that grows upwards so Approve and Deny stay on the HUD.
- `xr-client/scripts/spatial_environment.gd`: the focus bracket takes its size from the scene.

**The decision holds, with one detail changed.** The bracket's diameter used to follow the node-size preference alone. It now follows the node radius of the box it is in, which includes that preference, and never falls below 4.5 cm. It is still one depth-tested billboard at the node's own position. The palette, the opaque surfaces and the reduced-motion default are unchanged.

Checked by reading the change against the Decision, with `cargo test` in `xr-client/rust` (724 passed, 3 ignored) and headless GUT (731 of 740 passed; 6 fail on this machine's fonts, as they do without the change). No headset, real GPU or live server was used, so the acceptance boundary is unchanged.

## Re-verification — 2026-12-23 (`22ae8dbfa`, presence)

Governed change on branch `revamp/presence`: `xr-client/scenes/GraphScene.tscn`: `AvatarSpawner` moves from `GraphRoot` to a new `PeersRoot` (ADR-2237). No material, light, palette, size or render setting in the scene changed. A person nearer than 0.9 m is drawn with a transparent material while they fade; the graph's own surfaces stay opaque.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff against the Decision; no headset or live server was used.

## Re-verification 2026-12-23 (branch `revamp/quest-hands`)

`hud.gd`: the Help page and its hints follow what is in use, controllers or bare hands (ADR-2242); no control was added. The headless page-fit tests pass; they do not check the hand help, and its fit was checked by eye in software-GL captures only. `spatial_environment.gd`: with no environment value and no stored choice, low-cost visuals are now on **on Android only**; a desktop still starts with full visuals. No shader, shadow or screen effect was added.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (627 library tests passed) and headless GUT (796 of 799 passed, 3 pending for want of a GL renderer). No headset was used.

## Re-verified 2026-12-23 (`e4744face`, review of the bare-hand change)

`hud.gd`: wording of the bare-hand Help rows only. No control, material or effect changed.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (771 passed, 3 ignored) and the GUT suite under software GL (806 of 806 passed). No headset was used.

## Re-verified 2026-12-23 (`0c926d02b`, ADR-2246)

`hud.gd`: a Server… button and the server's name on the Connection page, a "See the room" switch on the Headset page, two Help rows for the thumbstick, and a way to put the connection panel over the pages. `spatial_environment.gd`: while the real room shows, the drawn floor is hidden and links are stronger; otherwise the values are as before. No bloom, shadow or screen effect was added. Passthrough uses a transparent background and one unshaded dimming sphere, only while it is on.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (792 passed, 3 ignored) and the GUT suite under software GL (827 of 827 passed). No headset was used.

## Re-verified 2026-12-24 (`ec0f1129d`, ADR-2260)

`hud.gd`: the Room row of the Session page also names the people at desks. The page keeps its height. No bloom, shadow or pulse was added.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (870 passed, 3 pending, of 873). No headset was used.

## Re-verified 2026-12-24 (`1de00147b`, ADR-2262)

`hud.gd`: the Headset page gains two voice buttons and a line of text, and the microphone badge serves two uses. They use the panel's own styles; the voice card is a small dark plate without glow.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (818 passed, 3 ignored) and the GUT suite headless (900 passed, 3 pending, of 903). No headset was used.

## Re-verified 2026-12-24 (`5c73dea65`, ADR-2263)

`hud.gd`, `HUD.tscn`, `radial_menu.gd`: two buttons take a second press, and the panel and node menu skip the depth test so no node covers them (ADR-2263). Palette, typography and surfaces are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (804 passed, 3 ignored) and the GUT suite headless (898 passed, 3 pending, of 901). No headset was used.

## Re-verified 2026-12-24 (`1c09c7041`, review of ADR-2263)

`hud.gd`, `radial_menu.gd`, `xr_theme.gd`: the panel and node menu write their own depth after they are drawn, and the wearer's hands and aim rays draw after them. The order in the note on held rays is now route 10, selection marks 15, panel and node menu 20, hands and rays 25. The panel and the menu each cost two more draw calls; there is still no screen-space pass. Two presses on a shared button are 0.6 s apart. Palette and typography are unchanged.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff, with `cargo test` in `xr-client/rust` (805 passed, 3 ignored) and the GUT suite headless (933 passed, 3 pending, of 936). No headset was used.

## Re-verified 2026-12-24 (`b1228a888`, merge of ADR-2262 with ADR-2263)

Each side was verified on its own above. In the scripts both changed, the one function touched by both is `_apply_hands_focus`: losing focus now lets go of a held node and stops a recording. The merge adds one rule: no decision counts while the voice card shows.

**Not checked clause by clause** (corrected 2026-12-26). Checked by comparing what each side changed since `df7996110`, and by the full headset suite on the merge.

## Re-verified 2026-12-24 (`c0768af8e`, headset tidy)

Two uniforms no script set and no line of the shader read left `spatial_floor.gdshader`; `agent_avatar.gd` lost four functions nothing called; `hud.gd` lost two variables that were written and never read. Nothing a wearer sees changes by it. Labels, badges and names are drawn by `text_batch.gd` in one call, in place and in the same font.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`ed69d89ac`, Mute and text near the wearer)

`agent_avatar.gd` marks its badge's task line as the one that fades when the wearer is near; that follows distance, not time, so reduced motion is untouched. `hud.gd`: the Mute button works and names what it covers, and the header's microphone badge says when it is on.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`116afaf29`, review of the headset tidy)

`hud.gd`: the Key says "No community" for community 0, and that links lose a little strength as they breathe. `radial_menu.gd` renders only when something in it changes. `spatial_environment.gd`: links lose at most a quarter as they breathe, and nothing under Reduced motion. Both are calmer than before.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`f0e9e1c2c`, silent agents)

`hud.gd`: the Key and the Swarm tab have a row and a colour for "No word". Nothing glows or moves by it.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`14e5100e0`, crowd and badges)

`agent_avatar.gd` draws nothing any more: `crowd_view.gd` draws every agent's body with the same shapes and colours, smaller when nearer than 2 m (ADR-2268). `hud.gd`: one more row in the Key. Nothing new glows or moves by itself.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`396be81c4`, script time and main with the desktop)

`agent_avatar.gd` sets its badge and pointer only when they move. It looks as it did; nothing new glows or moves by itself.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-24 (`d7320614c`, the headset's menus)

The panel has six places instead of tabs named after sections, the menu at a node has fixed places without its backdrop disc, and text is 22 px or more but for three long messages. Palette, opaque surfaces and focus outlines are as decided, the chosen tab has a bar under its word, and states are told by sign and word as well as colour (ADR-2270). A test holds all text at 4.5:1 against what it stands on. `radial_backdrop.gd`, named above, is deleted.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff and by pictures of every place through the headset's camera (software GL). No headset.

## Re-verified 2026-12-24 (`f584eb300`, titles in Rust and far shapes)

`GraphScene.tscn`: the mesh of the agents' beams lost its caps and its middle ring, which are not to be seen. No effect, shader mode or motion is added.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9ab044389`, a full room in 47 calls, and pages in layout messages)

`hud.gd`: a notice's end is timed by a clock that a test can replace. Nothing looks different.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`c149ba9b8`, both grips in a room again)

`hud.gd`: the words of the hint on Fit view. No colour, size, material or light changes.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9f5b4b73c`, spoken replies)

`hud.gd`: one line that passes the state of the new Spoken replies switch to its page. No colour, size, material or light changes.

## Re-verified 2026-12-25 (`d65fb03f0`, small truths in the headset)

`hud.gd`: two small doors for the Agents page, a line of text under its list and whether that list is open. The line has the amber of other warnings. No size, material or light changes.

## Re-verified 2026-12-25 (`d63370f06`, the size of a room is a setting)

`hud.gd` passes the words of the new Room size row to its page. No visual mapping changes.

## Re-verified 2026-12-25 (`b6c9fcde5`, the headset's pieces together)

Several branches of the headset meet here, each verified on its own above. Where they touch the same files, both changes stand and nothing of this record is altered by their meeting.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

`hud.gd` passes on whether the hierarchy's spheres act. Colours, comfort and budgets are untouched.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`e280a0d99`, merge with candidate-8)

The two branches read above are joined. `hud.gd`: one side passes on whether Spheres act, the other the switch for spoken replies.

**Not checked clause by clause** (corrected 2026-12-26). Checked by reading the diff.

## Re-verified 2026-12-25 (`2d095f242`, Ninth bundle: formatting of the joined write test, records stamped)

The one write that touches both rules, as cargo fmt wants it.

**Not checked against the decision.** Written by a script when a cited file changed (corrected 2026-12-26).

## Checked 2026-12-26 at `2092e3cfe`, clause by clause

**The code differs from this record in the points below.** 18 clauses hold, 1 differ, 0 cannot be shown from the source, 4 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

26 earlier sections above said that the decision holds without recording a check of each clause; they say so now, and what they tell of diffs and test runs stands.

Where an earlier section says, in any wording, that the decision holds or is unaffected, only the cited change was read. This section replaces it.

**Differs**

- Low-cost quality hides the halos of an empty template, not those of the volumes that are drawn. (VC-HALOS-LOW-COST)

The decision is not changed by this note. The ids are rows of the open-work register.

**Holds**

- One navy/cyan instrument palette across the HUD, radial menu and dwell indicator (was 'seven-tab HUD'; now six places, per the record's 2026-12-24 d7320614c note) (`xr-client/scripts/xr_theme.gd:5-11`, `hud.gd:146`)
- Shared opaque panel surfaces, larger type, explicit hover/focus outlines, no reliance on bloom (`xr_theme.gd`, `hud.gd:171-176`)
- Status text stays visible; colour does not replace it (amended: chosen tab has a bar, states carry sign and word, text at 4.5:1) (`xr_theme.gd`, `test_xr_visual_accessibility.gd:23-48`)
- Restrained procedural sky and shadow-free cool key / warm fill (`xr-client/scenes/GraphScene.tscn`, `eye_candy.gd`)
- Preserve opaque/faded MultiMesh split, per-instance colours, centrality/fold/query channels and four edge relation styles (`GraphScene.tscn`, `connection_volume_source.gd:32`)
- Reduce fixed-purple emission and oversized halos (by search)
- Antialias dashes with shader derivatives, correct smoothstep, dephase pulses by instance (`edge_flow.gdshader`)
- No screen-space effects, shadow maps, external textures or new renderer dependency (`splat.gdshader:44`, `batched_text.gdshader:13`)
- Stationary metre-spaced grid independent of GraphRoot, transparent, no depth write, opacity at most 0.35, removed in low-cost mode (amended: also hidden over the real room) (`spatial_floor.gdshader`, `spatial_environment.gd:56-63`)
- One pooled, depth-tested billboard brackets the hovered or grabbed node at its position and expires after 350 ms without a refreshed target (`spatial_environment.gd:7`, `focus_ring.gdshader`)
- Bracket diameter follows the node radius of its box, never below 4.5 cm (2026-12-23 amendment) (`graph_scene.gd:538`)
- The marker neither moves the camera nor scans every node each frame (`spatial_environment.gd`)
- Reduced motion defaults on and stops query/edge pulsing and agent bobbing, keeping status colours and badges (`spatial_environment.gd`, `connection_volume_source.gd:303`)
- Balanced quality uses 2x MSAA on desktop; MSAA always off when the viewport is XR; project msaa_3d=0 (`spatial_environment.gd:145`, `xr_boot.gd:18`)
- Low-cost quality disables MSAA, edge pulses and the ground grid (`spatial_environment.gd:145`)
- Comfort controls apply at once and reversibly through scene-local duplicates (`spatial_environment.gd`, `hud_settings_pages.gd:53`)
- XR_REDUCED_MOTION=0 opts into motion; XR_VISUAL_QUALITY=low seeds low cost (amended: stored choice next, then defaults; low cost defaults on on Android) (`spatial_environment.gd`)
- Draw order: route 10, selection marks 15, panel and node menu 20, hands and rays 25 (2026-12-24 amendment) (`memory_route.rs:163`, `graph_scene.gd:728`)

## Re-verified 2026-12-25 (`d238bd563`, one second press)

The second press is one script for its four places and counts from when its question was drawn; a teleport reaches across the room and stays inside it; a refused write says what is missing. Nothing this record decides is altered.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified 2026-12-25 (`6d39237a8`, tasks and results by headset)

`hud.gd`: the card of a spoken task is an overlay of the panel, and results from the forum join the list of cases. Both use the panel's colours and sizes.

**Not checked clause by clause.** Checked by reading the diff.

## Re-verified, 2026-12-26 at `d40acfde3`

`hud.gd` and `radial_menu.gd` take their second press from the shared `second_press.gd`, and a card for a spoken task can cover the panel, in the existing theme's colours. No scene, material or environment file changed. The clauses hold, with the difference listed earlier.
