# VisionClaw XR — Godot OpenXR client

Godot + godot-rust (gdext) + OpenXR client per
[PRD-008](../docs/archive/prd/PRD-008-xr-godot-replacement.md) and
[ADR-071](../docs/archive/adr/ADR-071-godot-rust-xr-replacement.md).

**Two run targets, one codebase:**
- **Quest 3 native APK** — the sole *ship* target. The Rust library builds for it and the
  export runs as far as Gradle; no APK has been built yet (see below).
- **Desktop OpenXR (SteamVR / VIVE Pro)** — the close-out *validation* target
  per [ADR-136](../docs/archive/adr/ADR-136-desktop-openxr-vive-validation-target.md).
  This is the path that has **actually rendered on a headset** — see
  "VIVE Pro desktop-OpenXR bring-up (2026-08-22)" below.

> **Version note.** The project was authored against Godot 4.3; the first
> working on-headset render (2026-08-22) was achieved on **Godot 4.6.1-stable**
> using the **Compatibility (OpenGL 3) renderer**. Where this README still says
> "4.3", read it as "the pinned editor of the day"; the *runtime* facts that
> matter for a headset session are in the VIVE bring-up section.
>
> **Godot 4.8 (beta) target, 2026-10-30 ([ADR-2165](../docs/adr/ADR-2165-the-xr-client-targets-godot-4-8-beta.md)).**
> The client targets **Godot 4.8-beta2** (`4.8.beta2.official.cafc17a19`, installed
> on HP at `~/godot48b2/`). **Since 2026-11-10 it is the one engine** (operator
> decision: splats and spatial zones need it, and it runs well on the headset):
> the gate, headless runs and CI target exactly 4.8-beta2, and 4.6.1 is no longer
> a rollback or a comparison baseline. The existing gdext crate (`godot` 0.2.4,
> API 4.3) loads unchanged under 4.8-beta2 (`Initialize godot-rust (API
> v4.3.stable.official, runtime v4.8.beta2.official)`), and GUT matches 4.6.1
> exactly (33/33 scripts, 257/257 tests, 1936 asserts). The on-headset
> Invariant 1 re-test status is recorded in `docs/XR-client.md` and ADR-2165.
> The live headset client runs 4.8-beta2 (hard cutover, 2026-10-30). Run a session with
> `GODOT=~/godot48b2/Godot_v4.8-beta2_linux.x86_64 XR_BACKEND_WS=ws://<backend-host>:4000 tools/live.sh`.

## Visual experience and comfort

The shared instrument theme, spatial grid, restrained graph materials and reversible
comfort controls are documented in [ADR-2107](../docs/adr/ADR-2107-compatible-xr-visual-experience.md).
Reduced motion is on by default. Use the Help tab to change motion and low-cost
rendering, or set `XR_REDUCED_MOTION=0` / `XR_VISUAL_QUALITY=low` before launch.
These settings apply to the running scene; the desktop captures do not certify
headset comfort or Quest frame budgets.

Run the offline production-material fixture with
`godot --path xr-client --rendering-method gl_compatibility --xr-mode off res://tests/spatial_visual_fixture.tscn`.
Set `XR_VISUAL_CAPTURE` to choose its PNG output. Build the current native extension
first; an old copied library can expose incompatible method signatures.

## Layout

```
xr-client/
├── project.godot                       Godot 4.3 project root
├── export_presets.cfg                  Quest 3 arm64 Android preset
├── visionclaw_xr_gdext.gdextension     Manifest binding the Rust .so
├── icon.svg                            Project icon
├── android-export-template-config.txt  OpenXR loader notes
├── permissions-required.md             Android permission justification
├── scenes/
│   ├── XRBoot.tscn                     Boot: OpenXR init + capability probe
│   ├── GraphScene.tscn                 Graph rendering + PeersRoot (other people, in the room frame)
│   ├── HUD.tscn                        Settings / room controls / debug
│   └── Avatar.tscn                     Per-remote-presence template
├── scripts/                            GDScript wiring (no business logic)
├── materials/                          gem / crystal_orb / agent_capsule
├── addons/                             GUT 9.6.1 (vendored test runner); no OpenXR Vendors plugin
└── rust/                               gdext crate (see ./rust/Cargo.toml)
```

## Build prerequisites

| Tool | Version | Notes |
|---|---|---|
| Godot | 4.8-beta2, the one engine (ADR-2165; single engine since 2026-11-10) | Editor build for desktop OpenXR; Android export templates for the Quest build |
| Godot OpenXR Vendors plugin | not installed | Neither SteamVR nor the Quest export needs it (ADR-2242). 5.2 adds 4.8 spatial-container export (minimum for 4.8 unverified) |
| Rust toolchain | stable 1.82+ | `rust-toolchain.toml` not pinned in this dir; uses workspace default |
| Android target | `aarch64-linux-android` | `rustup target add aarch64-linux-android` |
| Android NDK, SDK packages | see `android-export-template-config.txt` | Found by running the export |
| `cargo-ndk` | latest | `cargo install cargo-ndk` |
| JDK | 17 | Android Gradle plugin requirement |

## Build steps (manual)

```bash
# 1. Build the gdext .so for the host OS. The editor and the desktop-OpenXR run
#    load target/debug (the .gdextension debug entry); the dev profile is
#    optimised (Cargo.toml [profile.dev]) so this is also the headset build.
cd xr-client/rust && cargo build -p visionclaw-xr-gdext && cd ../..

# 2. Build for Quest 3 (arm64 Android)
cd xr-client/rust
RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" \
  cargo ndk -t aarch64-linux-android -P 29 build -p visionclaw-xr-gdext
cd ..

# 3. Import, then export a debug APK (SDK, templates and keystore:
#    android-export-template-config.txt)
godot --headless --editor --xr-mode off --path . --import --quit
mkdir -p export
godot --headless --path . --install-android-build-template \
  --export-debug "Quest 3 arm64" export/visionclaw-xr.apk

# 4. Side-load to Quest 3 (developer mode + USB debugging)
adb install -r export/visionclaw-xr.apk
adb shell am start -n uk.xrsystems.visionclaw.xr/com.godot.game.GodotAppLauncher
```

> **No APK has been built yet.** On 2026-12-23 the arm64 library built (cargo with the
> NDK r27d linker, not through cargo-ndk), and step 3 packed the project, wrote the manifest
> and stopped at Gradle: the build host has no Android SDK packages. Every headset session so far used the desktop OpenXR path below.

### Settings of a standalone headset

Started without a server, the headset opens a panel for its address (later: System ›
Connection › Server…). For a self-signed server it shows the certificate's SHA-256
fingerprint: compare it with the server's own, then confirm it (ADR-2246). On the server:

```bash
openssl x509 -in <certificate.pem> -noout -fingerprint -sha256
```

An Android app has no environment, so for server addresses, room and display name the app
reads `user://headset.cfg`: the variable names in lower case without `XR_`
(`scripts/headset_config.gd`). With a debug APK:

```bash
printf '[headset]\nbackend_ws="ws://<backend-host>:4000"\ndisplay_name="<name>"\n' > headset.cfg
adb push headset.cfg /data/local/tmp/
adb shell run-as uk.xrsystems.visionclaw.xr cp /data/local/tmp/headset.cfg files/headset.cfg
```

The signing key is made on the headset the first time and stays in the app's private
storage; the APK never contains one. The key has no role until the owner gives it one or
pairs the headset; the headset shows the key to approve. Use `https://` or `wss://`: a
`ws://` address to another machine works, unencrypted, and the headset says so.

"See the room" (System › Headset) stays grey on a Quest until the Godot OpenXR Vendors
plugin (5.2.1 was tried, in an import only) is in `addons/` and enabled in the export preset.
`project.godot` already asks it for passthrough on Android.

### Bare hands

Hands and controllers can be swapped at any time; a held controller wins. The Help page
lists the gestures when hands are in use, and the controller bindings otherwise. Details:
[ADR-2242](../docs/adr/ADR-2242-bare-hands-drive-the-controller-path-on-the-quest.md).

## Desktop OpenXR run (VIVE Pro / SteamVR — the working headset path)

The canonical, verified way to get the client onto a real headset today is
**not** the APK — it is the Godot Compatibility renderer on native X11 driving
SteamVR:

```bash
# Prereqs on the render host (the test workstation, CachyOS):
#   - Godot 4.8-beta2, Compatibility renderer
#   - SteamVR running, VIVE Pro tracked (lighthouses up)
#   - NVIDIA 580 open driver (nvidia-580xx-open-dkms, PINNED — see constraints)
#   - ~/.config/openxr/1/active_runtime.json → SteamVR

XR_BACKEND_WS=ws://<backend-host>:4000 \
XR_NOSTR_SECRET=<hex-secret> \
godot --path xr-client \
      --rendering-driver opengl3 \
      --display-driver x11 \
      res://scenes/XRBoot.tscn
```

**Launch with `tools/live.sh`** (detached, `RUNNING` file with pid and log) or
`tools/capture.sh <script.gd> [-- args]` (windowed, XR off, for `tests/visual/*`
and `perf/benchmark.gd`). Both run `tools/gdext-fresh.sh` first. The Godot
*editor* binary always loads the `.gdextension` `linux.debug.x86_64` entry
(`rust/target/debug/…`), so a `cargo build --release` alone leaves the client
on stale Rust. The guard builds the profile that entry names, pins
`CARGO_TARGET_DIR` to it, and refuses to launch (exit 3) while the library is
older than `rust/src`, the manifests or any path dependency's source. Tests:
`bash tests/tools/test_gdext_fresh.sh`.

- `XR_BACKEND_WS` — presence/graph WebSocket base, e.g. `ws://<backend-host>:4000` or `wss://<host>:3001`.
  On the render host it is pinned in `live.env` (below), never in a tracked file.
- `XR_NOSTR_SECRET` — hex Nostr secret key. **Required** — besides the presence
  challenge/response handshake it signs the NIP-98 `authenticate` on the graph
  socket that gates node drag/pin (server-authoritative drag). Without it, presence
  won't join and drags are rejected. Any BIP-340 key works in dev
  (`graph_scene.gd:288` → `NostrAuth.create(OS.get_environment("XR_NOSTR_SECRET"))`;
  `transport.rs:75`).

### Versioned export and deploy (render host)

What runs on the headset host is an export of one commit, never a working
tree, so the operator can always tell what is deployed:

1. **Check** (here, before exporting): `scripts/xr-gate.sh` from the repository
   root with `GODOT` naming a 4.8-beta2 binary (`scripts/xr-gate.sh --fetch-godot DIR`
   downloads and SHA-512-checks one). Every step must read PASS; a SKIPPED step
   was not checked.
2. **Export** the commit: `xr-client/tools/export.sh <ref> <dest-root>` writes
   `<dest-root>/vc-<sha9>/` with `xr-client/` and the path-dependency crates
   exactly as committed (`git archive`), plus `xr-client/build_stamp.json`
   (`sha`, `ref`, `exported_at` in UTC). An existing export is never overwritten.
   Copy that directory to the host's export root (for example `~/mce-xr/`).
3. **Pin the backend once** on the host: copy `tools/live.env.example` to
   `live.env` in the export root (beside the `vc-<sha9>/` directories, so one
   file serves every export; `live.sh` also checks `LIVE_DIR`) and set `XR_BACKEND_WS` (and `XR_CODESCAPE_WS` if Codescape is reached
   through another port). This file is the single place the deployed build's
   backend URL is pinned; it stays out of git and out of the export.
4. **Launch**: `cd <export-root>/vc-<sha9>/xr-client && GODOT=<godot-4.8-beta2> tools/live.sh`.
   It builds the debug library with the tracked `Cargo.lock` (`--locked`), refuses
   a stale library, starts Godot detached and writes `RUNNING` with the pid, the
   log, the backend and the exported commit (`build=`).
5. **Confirm on the headset**: the HUD Session header reads
   `build <sha9> · exported <time> · lib <time> · <backend>`. A tree that was not
   exported reads `build unstamped (not an export)`.

Rollback is launching the previous `vc-<sha9>` directory the same way.

### Render constraints (learned the hard way, 2026-08-22)

These are not preferences — each one is a workaround for a concrete failure
observed bringing up the VIVE Pro:

| Constraint | Why |
|---|---|
| **Compatibility (OpenGL 3) renderer is mandatory** (`--rendering-driver opengl3`) | The RenderingDevice / Vulkan **multiview tonemapper is broken on SteamVR + Linux + NVIDIA** — the stereo submission fails. Compatibility is the only renderer that submits both eyes. |
| **Glow OFF** | Godot's glow post-process breaks Compatibility XR multiview submission (blank/black second eye). Disabled in `WorldEnvironment`. |
| **NVIDIA 580, not 610** (`nvidia-580xx-open-dkms`, pinned) | The 610 driver fails to render the GL multiview **second eye**; 580 open renders both eyes correctly. Pin the driver. |
| **Native X11** (`--display-driver x11`) | SteamVR's Linux compositor path; Wayland was not brought up. |

## Test the gdext crate (headless)

```bash
cargo test -p visionclaw-xr-gdext
```

The headless suite is the files under `rust/tests/` and each module's own unit tests.
No Quest, no Godot runtime and no outside network: a few tests start a server on this
machine.

## gdext-registered classes

Read by `scripts/graph_scene.gd`; the registration lives in
`rust/src/lib.rs`. Each class is a `RefCounted` constructed via
`ClassName.create()` from GDScript:

| Class | Module | Signals |
|---|---|---|
| `BinaryProtocolClient` | `binary_protocol.rs` (+ `render_store.rs`) | `connection_changed(connected)`, `connection_failed(problem)`, `stream_live`, `topology_updated(edge_count)`, `text_message(json)` — also fronts the Rust **`RenderStore`** render offload via `#[func]` adapters (`build_node_buffer`, `faded_node_buffer`, `set_labelled`, `build_edge_buffer`, `hunt`); decodes Protocol V3 **and** the V5 wrapper (`0x05` + 8-byte broadcast seq). Desktop-parity adapters (2026-10-07): `set_color_mode`/`get_color_mode` (domain default), `handle_settings_text`, `poll_graph_refetch`, `parse_physics_view`, `set_own_pubkey`, `build_hull_mesh`, `hull_mesh_from_points`, `ingest_text` — see `docs/XR-client.md` §Desktop parity |
| `PresenceClientNode` | `presence.rs` | `roster_reset()`, `roster_complete()`, `avatar_joined(did, display_name, avatar_id)`, `avatar_left(avatar_id)`, `avatar_pose_updated(avatar_id, head_pos, head_rot, has_left, has_right, left_pos, left_rot, right_pos, right_rot)`, `participants_changed(participants)`, `presence_kicked(code, reason)`, `connection_changed(connected)`, `connection_failed(problem)` |
| `XrInteraction` | `interaction.rs` | `node_targeted(node_id, distance)`, `node_grabbed(node_id, position)` |
| `LodPolicy` | `lod.rs` | (no signals; `should_recompute()` + `classify_distance()` getters) |
| `SpatialVoiceRouter` | `webrtc_audio.rs` | (no signals; `attach_track`, `detach_track`, `update_listener`) |
| `AgentAvatarNode` | `avatar_state.rs` | `activity_changed` — copresence activity state machine + gaze-attention |
| `ProxemicsSolver` | `proxemics.rs` | (no signals; Hall's-zones arc placement) |
| `GazeTracker` | `gaze.rs` | (no signals; unified head/eye gaze ray + one-euro smoothing) |
| `SelectionArbiterNode` | `selection.rs` | `selection_made(node_id: u32, did_nostr: GString, resolver: i32)` — controller-ray / pinch / gaze-dwell arbiter |
| `NostrAuth` | `signer.rs` | (no signals; signs NIP-98 events, the room sign-in among them) |

All classes are `#[class(no_init, base = RefCounted)]` — constructed from
GDScript via `ClassName.create()`.

> **Interaction note (2026-08-22 bring-up).** `XrInteraction` grab now does a
> literal ray/sphere intersection with `TARGET_RADIUS` tightened `1.0 → 0.05`
> and a best-aligned pick, casting in **world space** (previously it tested a
> world-space ray against server coordinates, so grabs missed). Locomotion is
> trackpad-driven; the HUD is a world-anchored, wand-grabbable panel (grip to
> move). Controllers bind via `openxr_action_map.tres` to
> `htc/vive_controller` with `pose="aim"`.

## VIVE Pro desktop-OpenXR bring-up (2026-08-22)

First working **on-headset render** of the Godot XR client in project history —
branch `xr-vive-runtime`. Stack: **Godot 4.6.1-stable Compatibility renderer +
NVIDIA 580 open + native X11 + SteamVR** on the test workstation, VIVE Pro.

**What rendered / worked in the headset:**
- **Both eyes** — stereo submission via the Compatibility renderer (the RD/Vulkan
  multiview tonemapper is broken on SteamVR/Linux/NVIDIA; glow off; NVIDIA 580
  for the GL multiview second eye).
- **Dual-wand grab** — world-space raycast, literal ray/sphere pick
  (`TARGET_RADIUS` 1.0→0.05). **Right wand confirmed**; left wand still WIP.
- **Trackpad locomotion**.
- **Movable HUD** — world-anchored, grip-to-move on either wand.
- **Graph render** — top-5% node cap (**640 nodes**), per-node hue fallback,
  **adaptive fit** (GraphRoot scales/recentres the streamed graph into a
  room-sized volume, re-measured **each frame** so it tracks physics spread).
- **Client-side optimistic position hunting** — `_node_targets` eased into
  `_node_positions`, matching the desktop "GPU settles fast, clients hunt" model.
- **Edges** — the backend `initialGraphLoad` node limit was raised **200 → 3000**
  so edges actually reach the client (edge count **49 → 7558**); client renders
  edges only between displayed nodes, with robust src→tgt orientation.

**Backend changes that made the graph live:**
- **Continuous settle** default (was a FastSettle latch that froze the graph
  once converged → positions stopped streaming).
- **`PinNodePositions` GPU injection** on grab — a dragged node perturbs its
  neighbours' springs; grab re-arm on release.
- `wire.rs` decode-panic guard on truncated frames.
- Physics is live-tunable via `PUT /api/settings/physics`, signed with the
  headset's own key (NIP-98).

**Still pending / WIP (honest):**
- **Canary fires NOT done** — `CANARY-VC-M1-HUD`, `CANARY-VC-M4-RAY`,
  `CANARY-VC-COM18-INTERV` remain **armed, unfired**. On-device render was
  achieved; the canary predicates have not yet been observed firing, so the
  P2-M* tiers are **not** promoted to `integrated`.
- **Edge tracking** — edges render but per-frame tracking of moving endpoints
  needs follow-up.
- **Adaptive-fit-on-grab** — fit interaction during an active grab is unfinished.
- **Left wand** — only the right wand grab is confirmed.
- **Glow parity** — glow is off (Compat XR constraint); visual parity with the
  desktop client is outstanding.
- Debug prints retained in the client (WIP branch).

## VIVE render hardening (2026-08-30, branch `xr-vive-hardening`)

The 2026-08-22 section above rendered a **capped subset** (640 nodes) with per-frame
GDScript hot loops that collapsed at density. This branch made it full-density and
production-shaped — decision record in
[ADR-137](../docs/archive/adr/ADR-137-xr-render-offload-and-runtime-quality-dials.md).

**Architecture — render offload.** The per-frame position-hunt and MultiMesh buffer
packing moved from GDScript into a pure Rust `RenderStore` (`rust/src/render_store.rs`),
fronted by `BinaryProtocolClient`. GDScript now calls `build_node_buffer(ids, comp,
0.7, 1.9)` / `build_edge_buffer(pairs, radius)` / `hunt(...)` and hands the returned
`PackedFloat32Array` straight to the MultiMesh (layout: 12 transform + 4 colour + 4
custom floats/node, matching `GraphScene.tscn`'s `use_colors`/`use_custom_data` flags).
Node colour and the edge `scaled_local` basis are computed Rust-side. **Result:**
13,164 nodes / 145,692 edges at **90 fps** (was ~11 fps in GDScript; GDScript held
90 fps only to ~3k).

**Drawing fewer or more edges.** In Show → Labels & size → Edge budget,
choose 5 000, 10 000, 20 000 (default), 40 000, 80 000 or All per box.
Godot saves desktop and HMD choices separately. The strongest eligible edges
come first. Larger choices may reduce frame rate. The HUD counts omitted edges
against the whole box, including edges with a hidden endpoint.

**Drawing fewer nodes.** Under Show → Colours, enable Quality filter and
Hide filtered nodes. Raise Minimum quality from 0.40 to exclude more scored
pages. Pages without scores pass the score check. The Godot preset also
filters linked pages. Turn off Hide filtered nodes to restore context in grey.
The node count covers visible boxes. These controls leave the stored graph intact.

**Layout is full-3D by default.** `axisCompressionZ` removed; dual-disc flatten is
opt-in (`enableDualDiscLayout` default OFF). The sanitiser hard-rejects out-of-bounds
records instead of clamping (no more edge-fan-on-clamp).

**Controls (VR).**
- **Wand-ray pointer** — the first working VR button input; a laser from the wand
  drives the world-space HUD buttons (`RAY_IDLE_COLOR` cyan when tracking).
- **Operator control panel** on the HUD: Reset Layout, Spread ±, Edges ±, NodeSize ±
  (`hud.gd` `ControlsGrid`), live status line. A **Key** tab holds the colour
  swatch legend (community hue, anomaly, query marks, agent status, edge tints,
  wand/panel states). Server-routed buttons (View 3D/Flat, Hierarchy, Radial,
  Layout Mode, Reset) need the backend armed with `VISIONCLAW_DEV_MODE=1` (off by
  default, ADR-2039) or a power-user `XR_NOSTR_SECRET`; a
  rejected write now flashes its reason + remedy in the HUD bottom strip.
- **Grab / drag** — ray/sphere pick, keep-distance; server-authoritative (NIP-98
  signed, needs `XR_NOSTR_SECRET`).
- **Double-click a node** → narrativegoldmine page card in the HUD document panel
  (`hud.gd`, `NG_PAGE_BASE`; two grabs of the same node within `DOUBLE_CLICK_SEC`).
- **Node labels** — a priority-ranked budget (ADR-2188 D5): pooled `Label3D`, 4 Hz,
  held / selected / hovered pinned, then up to 8 more ranked by centrality and degree
  among the candidates in view within 1.5 m (`rust/src/title_pick.rs`; the numbers the
  panel changes are in `scripts/label_budget.gd`). Greyed-out nodes get none.

**XR-safe eye candy** (no post-process — Compat/multiview constraint): fresnel-halo
`next_pass` (`materials/node_halo.gdshader`), TIME-driven additive edge-flow shader
(`materials/edge_flow.gdshader`), centrality-driven node size tells.

**Still WIP:** copresence canaries unfired; Quest APK not built; per-frame edge-endpoint
tracking of moving nodes and adaptive-fit-during-grab are follow-ups; glow parity
still sacrificed on Compat.

## Immersive interaction — Graph2VR-class controls (2026-08-30)

Wave-1 (commit `92b2d9588`), the pinch-manipulation commit (`f7113226a`), the GPU
pin/DAG/force-channel commit (`82abb6776`, [ADR-138](../docs/archive/adr/ADR-138-gpu-force-channel-registry.md)),
and the flagship working tree together add a full linked-data interaction
vocabulary. Provenance and licence governance for the mined features:
[ADR-139](../docs/archive/adr/ADR-139-immersive-interaction-adoption-programme.md).

**Controls (VR).**
- **A / X face button → node radial menu.** Opens `RadialMenu`
  (`scripts/radial_menu.gd`, `scenes/RadialMenu.tscn`) at the targeted node's
  render position — arc-wedge items with an overflow slider when there are more
  than a windowful, latch-safe close. Items are context-dependent (expand by
  predicate, mark as variable, use as anchor, join, clear). Grip stays HUD-grab;
  trigger stays grab/click — the face button was the free input.
- **Both-grips pinch manipulation.** Holding **both grips** scales / rotates /
  translates the whole graph about the middle of its open boxes
  (`graph_scene.gd::_update_two_hand_manip`) — a Graph2VR-style two-hand transform.
  On a Vive wand that is all four side buttons; bare hands close two fists. It works in
  the ring view and inside a room (a volume one has entered, the scanned scene and the
  merged space). A room is found again as it was left until the client is closed or uses
  another server, and the ring is not changed by it. Grips that were closed through a change
  of space, or while the headset was off, must open before they take anything again. **Fit view** puts the room, or the ring, back to its own size
  and place, and **Back** undoes that. Other people do not see the room turn, and stay
  life-size where they stand. One grip moves a box in the ring view only.
  A reference-frame reset avoids rotational drift. (This is why the fold-ladder
  gesture is *not* both-grips — see the fold PRD §5.)
- **Drag pins a node; Unpin All clears them.** A wand grab-drag now pins the node
  **server-authoritatively** on release (`fx/fy/fz` held in the GPU integrator;
  the node still exerts forces). Drag-timeout and disconnect send an explicit
  `nodeUnpin` so no stale anchors linger. The HUD **Unpin All** button clears every
  pin in the view. Pin bookkeeping is gated on the server's `nodeUnpinAck`.
- **HUD Hierarchy / Shells± / 3D-Flat buttons** (`hud.gd` `ControlsGrid2`,
  staged commit-on-2xx, NIP-98 auth with dev fallback):
  - **Hierarchy** toggles the DAG radial rank-bias layout (`dagBiasK` / `dagLevelDistance`).
  - **Shells ±** steps the layout's shell separation.
  - **3D-Flat** toggles the dual-disc flatten (`enableDualDiscLayout`); `1.0 = fully 3D`.
- **Search**: by voice, `find_named` looks a spoken name up among the labels the server sent
  (ADR-2262). There is no typed name search.
- **Variable marking `?vN`** (flagship query builder, `scripts/query_builder.gd`):
  the radial *Mark as variable* action recolours a node and badges it `?v1`,
  `?v2`, … (cyan/magenta query palette, shader rim glow). The marked pattern is a
  graph query executed server-side; see the visual-query-builder PRD.
- **Fold ladder `[Fold +]/[Fold −]`** (in build) — steps the density ladder
  ∅→L1→L2→L3; see the fold-ladder PRD.

> **Drag routing fix (shipped in `92b2d9588`).** Drag/pin was silently dead:
> the client emitted **snake_case** drag messages while the server routes
> **camelCase**. The client now emits `nodeDragStart` / `nodeDragUpdate` /
> `nodeDragEnd` (with a routing-literal test), so server-authoritative drag/pin
> actually works.

**Pinning semantics.** A pin is an operator assertion that survives layout
resettles: the integrator early-outs the pinned node's *position* update but keeps
it in the force calculation, so its neighbours still respond to it. A drag is a
hold, not a pin: releasing the node returns it to the simulation (ADR-2169), and a
drag-timeout or disconnect also releases it. Pins are set and cleared only by explicit
`nodePin`/`nodeUnpin`,
and are **per-view** on the wire but server-authoritative in effect. The fold
ladder honours pins — a pinned node is never folded away; it is promoted to its
group's representative.

**New backend endpoints the client speaks** (all under `/api/graph`, camelCase,
`NODE_ID_MASK` on wire ids, `RateLimit::per_minute(120)` on the POSTs):

| Endpoint | Method | Purpose |
|----------|--------|---------|
| `/api/graph/node/{id}/relations` | GET | Predicate counts for a node — populates the expand radial before fan-out |
| `/api/graph/node/{id}/expand` | POST | Bounded top-k neighbourhood expansion along a chosen predicate/direction |
| `/api/graph/fold?level=<0..3>` | GET | Fold plan (hidden ids + collapse groups) for the density ladder; optional `graph_type` / `pinned` |
| `/api/graph/query/pattern` | POST | Visual-query pattern match over the live typed graph; `countOnly` for the live preview |

## Cross-references

- **Mining provenance & governance**: [ADR-139](../docs/archive/adr/ADR-139-immersive-interaction-adoption-programme.md)
- **Fold ladder**: [PRD-fold-ladder-hierarchical-density](../docs/archive/prd/PRD-fold-ladder-hierarchical-density.md)
- **Visual query builder**: [prd-visual-query-builder-semantic-planes](../docs/archive/prd/prd-visual-query-builder-semantic-planes.md)
- **Wire format**: [`crates/visionclaw-xr-presence/src/wire.rs`](../crates/visionclaw-xr-presence/src/wire.rs) — opcode 0x43 single source of truth
- **Bounded context**: [`docs/ddd-xr-godot-context.md`](../docs/archive/ddd/ddd-xr-godot-context.md) BC22
- **Threat model**: [`docs/XR-client.md`](../docs/XR-client.md) (governing doc; the retired threat-model note is on the `archive/visionclaw-docs/` shelf)
- **Architecture**: [`docs/explanation/xr-architecture.md`](../docs/explanation/xr-architecture.md)
