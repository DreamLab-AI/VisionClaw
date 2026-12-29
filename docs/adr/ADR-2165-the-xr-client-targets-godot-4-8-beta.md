---
id: ADR-2165
title: The XR client targets Godot 4.8 (beta) as its only engine
date: 2026-10-30
decision_status: accepted
implementation_status: partial
activation_status: staged
supersedes: []
superseded_by: []
verified_commit: 9bb6e66ef3822ab460155f52a7acb919da2e7b21
verified_paths: [xr-client/visionclaw_xr_gdext.gdextension, xr-client/rust/Cargo.toml]
owner: jjohare
review_trigger: the Invariant 1 headset re-test on 4.8 (pass or fail); Godot 4.8-beta3, RC or stable; a godot-rust release with an api-4-8 feature; the Quest/Android XR export being unfrozen
repo: visionclaw
domain: XR-client
depends_on: [ADR-136, ADR-137]
relates: [ADR-2158, ADR-2159]
---

# ADR-2165 — The XR client targets Godot 4.8 (beta) as its only engine

## Context
- The client runs Godot 4.6.1-stable under the Compatibility renderer on SteamVR/Linux/NVIDIA 580 (`docs/XR-client.md` Invariant 1). `project.godot` still carries the 4.3-era `config/features` metadata, which is tied to the WP0 Quest renderer decision.
- ADR-2158's native spatial-volume arm needs Godot ≥ 4.8 (`OpenXRSpatialContainerExtension`, PRs #123124/#123736). The operator accepted a beta engine: "happy with updating to a beta… this is all cutting edge".
- Godot 4.8-beta2 was published 2026-10-29 (godot-builds tag `4.8-beta2`, engine commit `cafc17a192acf67903910a68aeb3c076c0907a4b`; the godot repo has no tag for it).
- 4.8 includes PR #116424 (multi-layer projection camera). It deprecates `XRInterface.get_transform_for_view`/`get_projection_for_view`, which breaks `XRInterfaceExtension` implementations. It also samples the XR camera pose earlier in the frame. That is a change to the multiview render path, so Invariant 1 re-opens.
- gdext: the crate pins `godot = "0.2"` (0.2.4, API 4.3). The latest crates.io release, 0.5.5, offers features only up to `api-4-7`.

## Decision
1. **Target.** The XR client's target engine is **Godot 4.8-beta2** (Linux x86_64 editor build, HP `~/godot48b2/Godot_v4.8-beta2_linux.x86_64`). Later 4.8 betas, RCs and the stable release replace it after the same gates.
2. **Hard cutover, one engine.** By the operator's decision (2026-10-30), the live headset client runs 4.8-beta2. 4.6.1-stable was first kept as a rollback; since 2026-11-10 it is no longer a rollback or a comparison baseline, and the folder the rollback ran from (`~/mce-xr/live`) was removed on 2026-11-06. The client runs from a folder per commit, `~/mce-xr/vc-<sha>/xr-client` (`docs/XR-client.md`). `activation_status` becomes `live` once both eyes are confirmed.
3. **gdext unchanged.** Keep `godot = "0.2"` and `compatibility_minimum = "4.3"`. GDExtension is forward compatible and the library loads under 4.8. Bump only when an API we need is missing or loading fails. No current release binds the 4.8 API, so 4.8-only classes (spatial containers) are reached from GDScript, as ADR-2158 already states.
4. **Engine churn is committed separately** from code fixes. `project.godot` `config/features` is not re-pinned by this ADR. The headless import leaves it byte-identical, and an editor re-save would also flip the renderer tag, which is the WP0 decision.
5. **No OpenXR Vendors plugin** is added for desktop OpenXR. The Quest/Android XR export, still frozen, will need it. Version 5.2 is the line that adds 4.8 spatial-container export.

## Consequences
- **Spatial containers become reachable from the code.** ADR-2158's `NativeMainVolume` can be written against real 4.8 API. Settings: `xr/openxr/extensions/spatial_container/enabled` (bool, default false), `…/bounds_mode` (int enum Bounded=0 / Immersive=1, default `"0"`), `…/bounds` (Vector3 metres, default 0.5³). API: the singleton `OpenXRSpatialContainerExtension` and `OpenXRSpatialContainerState.BoundsMode`.
- **Fallback is silent.** Without both `XR_EXT_spatial_container` and `XR_EXT_spatial_container_self_rendering`, `is_enabled()` is false and the session runs normally on the ordinary play space. A verbose-only log line is the only sign. No runtime on our hardware has the extension: not SteamVR build 25998080, and not Monado `main` at `aadd2a52` (headers only).
- **Beta risk.** The live client now runs a beta. Engine regressions may appear between betas, and each beta bump repeats the gates in Verification.
- **Upgrades still owed:** GUT stays on its 4.6 line (9.6.1), which parses and runs cleanly on 4.8-beta2. The Quest renderer decision and `config/features` remain open (WP0).
- **Cost.** A second engine on HP, and a headset session to close the gate.

## Verification
Established at `verified_commit` (main, the tree synced to HP `~/mce-xr/godot48/`), 2026-10-30:
- **Install: PASS.** `Godot_v4.8-beta2_linux.x86_64.zip`'s SHA-512 matches the release `SHA512-SUMS.txt`. `--version` returns `4.8.beta2.official.cafc17a19`.
- **Headless load: PASS.** `--headless --editor --import --quit` exits 0, and `--headless --xr-mode off --quit` exits 0. Its error lines are the same as 4.6.1's (the expected `XRBoot: OpenXR initialise() returned false` under `--xr-mode off`), plus a GameMode-daemon warning. gdext logs `Initialize godot-rust (API v4.3.stable.official, runtime v4.8.beta2.official)`.
- **GUT: PASS.** On both 4.6.1 and 4.8-beta2: 33/33 scripts (`tests/gut_guard.sh` clean), 257/257 tests, 1936 asserts. The warning/error histogram is identical. Reports are in HP `~/mce-xr/godot48/xr-client/tests/report/{base461,b48}/`.
- **Rust: PASS.** `cargo test -p visionclaw-xr-gdext`: 544 passed, 0 failed. This is a control only, because the crate is unchanged.
- **Desktop GL render, XR off: PASS** (not proof of stereo). `tests/spatial_visual_fixture.tscn` under `--rendering-driver opengl3`, 1200×900. The 4.8 capture shows the production graph (nodes, edges, halos, grid). Against 4.6.1: about 3 of 1.08 M pixels differ, 0 at 3 % fuzz, PSNR 77 dB.
- **Desktop frame time: PASS.** `perf/run_benchmark.gd -- duration=20` via `tools/capture.sh`, 13 164 nodes, alternating 4.6.1/4.8/4.6.1/4.8:
  - mean FPS 433.7/424.8/438.3/423.7, about 2.6 % slower on 4.8;
  - p50 frame 2.29/2.35/2.27/2.35 ms;
  - p99 2.469 ms on all four runs (quantised to 1/405 fps);
  - 34 draw calls and 94 574 triangles max, identical, and all budgets pass.
  
  Evidence is in HP `~/mce-xr/godot48/xr-client/tests/report/ab/`.
- **API break check (static).** No `XRInterfaceExtension` subclass exists, and no `*_for_view` calls, in `xr-client/` GDScript or Rust. No code fix was needed.
- **Headset (Invariant 1): PARTIAL, second eye awaiting the operator.** On 2026-10-30, with the operator's approval, the live 4.6.1 client (pid 7926) was stopped at 14:47:48Z. The 4.8-beta2 client was then started at 14:47:53Z from `~/mce-xr/godot48` with the same environment (pid 793085, `live-144753.log`).
  - **Observed:** the OpenXR session goes IDLE→READY→SYNCHRONIZED→VISIBLE→FOCUSED and holds a steady 90 FPS / 11.11 mspf, the same as the 4.6.1 session's `--print-fps`. The graph streams in (4574 nodes, 7885 edges). The Godot window, which mirrors the left eye, shows the graph, labels and HUD under Compatibility.
  - **Not observed:** the right eye, Invariant 1's known failure. Nobody was wearing the HMD; SteamVR reported "Standing by" and throttled the app to about 5 FPS with no session-state change, as the 4.6.1 log also shows.
  - **New in 4.8:** one `Viewport marked with use_xr but current camera is not an XRCamera3D` warning, followed by a GLES3 `rb->get_view_count() != p_camera_data->view_count` error (`rasterizer_scene_gles3.cpp:2444`). It fires once, at the XRBoot→GraphScene switch before SYNCHRONIZED, and drops that one frame. The 4.6.1 log has neither.
  - `implementation_status` stays `partial` and `activation_status` stays `staged` until both eyes are confirmed in the headset.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **The code differs from this record in the points below.** 7 clauses hold, 4 differ, 2 cannot be shown from the source. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Differs**

- 4.6.1 is no longer a rollback; since 2026-11-10 4.8-beta2 is the only engine. XR-client says both. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- The folder the rollback was to run from was removed on 2026-11-06. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- The headset runs a folder per commit, not the one named here. (VC-RECORDS-WORDING) **Wording corrected on 2026-12-28.**
- The Quest export is set up without the Vendors plugin (ADR-2242, proposed). Passthrough on a Quest still needs it. (VC-RECORDS-PROPOSED-BUT-BUILT)

The decision is not changed by this note. The ids are rows of the open-work register.

**Not shown**

- Later 4.8 betas, RCs and stable replace beta2 only after the same gates
- The unchanged gdext library loads under Godot 4.8

**Holds**

- The client's target engine is Godot 4.8-beta2, Linux x86_64 editor build (`scripts/xr-gate.sh:32-34`, `.github/workflows/xr-godot-ci.yml:52-54`)
- activation_status becomes live only once both eyes are confirmed in the headset (`docs/XR-client.md:180`)
- gdext stays at godot = "0.2" with compatibility_minimum = "4.3" (`xr-client/rust/Cargo.toml:21`)
- 4.8-only spatial-container classes are reached from GDScript by name, not through gdext (`xr-client/scripts/native_container_shim.gd:20-22`)
- Engine changes are committed separately from code fixes (`docs/XR-client.md`)
- project.godot config/features is not re-pinned and keeps its 4.3 value (by search)
- No OpenXR Vendors plugin is added for desktop OpenXR (by search)

**Read since, on 2026-12-28 unless a line says otherwise.** Only what had changed in the cited files was read, not every clause again. What a line says of a commit holds for that commit.

- **`7e3f4b48e`, one dependency moved (read 2026-12-28).** `xr-client/rust/Cargo.toml` moves `nostr` 0.43 from the test dependencies to the dependencies. `godot = "0.2"` is unchanged, and the `.gdextension` file did not change. The clauses that held still hold.
- **`9bb6e66ef`, one path dependency (read on 2026-12-29).** `xr-client/rust/Cargo.toml` adds the workspace's `visionclaw-candidate`, for the questions page (ADR-2282, proposed). `godot = "0.2"` is unchanged, and the `.gdextension` file did not change. The clauses that held still hold.

**Earlier wording.** This entry replaced 4 sections on 2026-12-26; 1 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2165-the-xr-client-targets-godot-4-8-beta.md`; a pointer elsewhere in this record to a re-verification means that text.
