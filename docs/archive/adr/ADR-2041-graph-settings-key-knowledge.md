---
id: ADR-2041
title: "The knowledge-graph settings key and graph-type value are `knowledge`; `logseq` is a read-only alias for one release"
date: 2026-09-02
decision_status: superseded
implementation_status: complete
activation_status: staged
supersedes: []
superseded_by: [ADR-2115]
verified_commit: ed35652a5e504542ae144176a33f78690c42772e
verified_paths: [crates/visionclaw-domain/src/config/visualisation.rs, crates/visionclaw-domain/src/config/app_settings.rs, src/config/mod.rs, src/config/path_accessible_impls.rs, src/protocols/binary_settings_protocol.rs, xr-client/scripts/graph_scene.gd, client/src/features/graph/types/graphTypes.ts, client/src/features/settings/config/settings.ts, data/settings.yaml]
owner: jjohare
review_trigger: the release after ADR-2040's tolerance ends — remove the `logseq` alias and the client migration shim
repo: visionclaw
domain: VAULT-corpus-format
lineage: legacy settings consolidation (path-accessible settings, `GraphsSettings { logseq, visionclaw }`)
---

# ADR-2041 — Graph settings key and graph-type value are `knowledge`

## Context

`GraphsSettings` (`crates/visionclaw-domain/src/config/visualisation.rs:512`,
re-exported through `src/config/mod.rs`; the same-named files under `src/config/`
were orphaned dead copies) has two members,
`logseq` and `visionclaw`; the client `GraphType` is `'logseq' | 'visionclaw'`
(`client/src/features/graph/types/graphTypes.ts:3`) with 18 literal uses and
86 `graphs.logseq` path uses; `data/settings.yaml:67` persists the key; the
server already accepts `"logseq" | "knowledge"` when resolving physics
(`crates/visionclaw-domain/src/config/app_settings.rs:159-171`). After ADR-2040 the word names a tool the system no
longer uses, and the split brain (`knowledge` server-side, `logseq`
client-side) is a standing source of confusion.

## Decision

1. The Rust field is renamed `knowledge` with `#[serde(alias = "logseq")]`
   on deserialisation; serialisation emits `knowledge`. `path_accessible_impls`
   resolves both `knowledge` and `logseq` path segments to the same field.
2. `data/settings.yaml` and every generated type (`src/bin/generate_types.rs`
   output, `client/src/types/generated/settings.ts`) use `knowledge`.
3. The client `GraphType` becomes `'knowledge' | 'visionclaw'`. A one-line
   migration in the settings store maps a persisted `graphs.logseq` object to
   `graphs.knowledge` on load and drops the old key on next save.
4. Any query-string, WebSocket, or REST value `graph_type=logseq` is accepted
   as `knowledge` for one release, then rejected with 400.

## Consequences

- Persisted user settings survive the upgrade without a manual edit.
- The alias and the client shim are debt with a named removal trigger.
- The rename touches ~100 client sites; it is mechanical and covered by the
  existing registry/shell vitest suites plus a new settings-migration test.

## Verification

2026-09-02 on the `obsidian` branch. Field renamed at its authoritative home
`crates/visionclaw-domain/src/config/visualisation.rs` with
`#[serde(alias = "logseq")]`; the orphaned dead copies
`src/config/{visualisation,app_settings}.rs` (never declared in
`src/config/mod.rs`) were deleted. One `normalise_graph_type` in the domain
crate, re-exported from `src/config/mod.rs`, plus `knowledge_graph_value`,
`graphs_map_has_knowledge`, `path_targets_knowledge_graph` as the only alias
sites. `PathRegistry` ids are registration-order counters, so renaming the
nine pre-registered path strings leaves every `path_id` byte-identical;
`canonical_path()` maps an inbound `graphs.logseq` path to the same slot.
Client: 421 sites across 39 files (incl. the generated settings manifest,
regenerated), `GraphType = 'knowledge' | 'visionclaw'`,
`migrateGraphSettingsKey` in the zustand merge hook, frozen WP5
`legacy-paths.fixture.json` kept byte-identical. XR client: `?graph=knowledge`
in `graph_scene.gd`, render-store label flipped. Evidence:
`cargo check --workspace` clean; `cargo test settings` 11 green incl. the new
`adr2041_graph_settings_key` suite (legacy key loads into `knowledge`,
re-serialisation emits only `knowledge`, both path segments resolve);
`cargo test --lib services::` 276; xr-client `render_store` 52;
client `tsc --noEmit` clean and `vitest run` 68 files / 758 tests incl. the
8-test `settingsMigration.test.ts` (EXP-V06). `activation_status: staged`
until the branch merges and a persisted `settings.yaml` is loaded by the new
binary.

## Closeout extension — 2026-09-04

CP-01/02/06/08. Owner remains jjohare with settings/client/runtime maintainers. Three Rust alias tests and eight client migration tests pass. The client prefers knowledge when both keys exist and drops logseq; binary paths canonicalise the legacy segment before registration/lookup. Complete/staged is preserved for the scoped rename implementation, not a live persisted-settings migration.

**Acceptance condition:** Verify typed settings load/save, JSON patch, persistence merge, dotted path and transport values against one compatibility matrix. Include both keys, null/wrong types, legacy-only/canonical-only, repeated migration and rollback. Confirm binary registry IDs across independently built peers and registration order; unknown graph values must be rejected by their consuming route. Bind alias removal to a named release and migrated-consumer evidence. Reopen on settings schema, registry ordering, persistence hook or retirement changes. See the [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/configuration-projection.md#knowledge-settings-migration) and [receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/graph-settings-migration.json). No real browser storage, server settings load/save, live patch or transport test ran.

## Disposition — 2026-10-02

- **Suitability:** discordant
- **Priority:** withdrawn
- **Why:** Superseded by accepted ADR-2115 ("the `logseq` settings alias is removed"), which already lists `supersedes: [ADR-2041]`. This record's one-release alias, which was its whole transitional content, has been retired by that successor.
- **Next:** None. `decision_status` set to `superseded`. The validator requires a `verified_commit`, so it is stamped `95e98ab12`. The other status fields are unchanged.

## Re-verification — 2026-10-02 at e7e6b61d8 (headset NIP-98 behind the prod nginx)

**Governed changes:** `xr-client/scripts/graph_scene.gd` changes only `_describe_write_failure`: the 401/403 text and its comment now name an Owner/Admin `XR_NOSTR_SECRET` as the remedy and mark `VISIONCLAW_DEV_MODE` as dev-only (owner decision 2026-10-02, Q1 and Q3). **Decision unaffected.** The physics writes still target `?graph=knowledge`, and no request URL or body changed. `verified_commit` moved to the landing commit. Source reading, plus the unit tests named in that commit.

## Re-verification — 2026-10-07 at b6fbe772d (XR beat clock, memory bursts, attention heat; ADR-2134)

**Governed change:** `client/src/features/settings/config/settings.ts` gains the memory explorer's embedding-cloud settings (35fd52237, merged from `feat/mce-render`). `xr-client/scripts/graph_scene.gd` gains the ADR-2134 hooks: `_ensure_beat`, the `beatClock`/`pong`/`memory_flash`/`memoryRoute` text routes, and the `beat_*`, `memory_bursts:*`, `teleport:*` and `visual_*` HUD routes. **Decision unaffected.** Neither change reads or writes a graph-type key: `knowledge` stays canonical and `logseq` stays an alias. Checked with `git diff e7e6b61d8..HEAD` on both paths (no `logseq`/`knowledge`/`graphs.` lines) and GUT on HP Godot 4.6.1 (123 pass).

## Re-verification — 2026-10-07 at 39f580e93 (merged XR parity tree)

The merge of `feat/xr-cloud` (1c03ffb2a; it carries `feat/xr-graph`) brings these into one tree with the ADR-2134 work:
- xr-cloud's memory cloud and route layers (WP6/7);
- xr-graph's palette, settings sync, hulls and node LOD (WP1/2/4).

Those branches did not move this record's `verified_commit`, so the combined state is re-verified here. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 105 integration tests, and GUT on HP Godot 4.6.1 (`--xr-mode off`) passes 149 tests.

In `graph_scene.gd` the merged changes are the parity hook, the LOD tier and the memory-cloud layer. None reads or writes a graph-type key (no `logseq`, `graph_type` or `graphs.` lines in `git diff b6fbe772d..HEAD`). **Decision unaffected.**

## Re-verification — 2026-10-07 at 944cba88c (xr-graph halo quads and edge LOD merged)

The merge of `feat/xr-graph` (944cba88c) brings in xr-graph's halo quad layer (`NodesHaloMulti`, `node_halo_quad.gdshader`), its edge LOD (near cylinders plus far camera-facing ribbons sharing `edge_flow_common.gdshaderinc`) and the avatar quaternion slerp. Suite on the merged tree: `cargo test -p visionclaw-xr-gdext` passes 344 library + 111 integration tests; GUT on HP Godot 4.6.1 (`--xr-mode off`) runs 161 tests, 158 passing and 3 GL-only tests pending headless.

`graph_scene.gd` adds the ribbon tier and the halo-quad feed. Neither reads or writes a graph-type key. **Decision unaffected.**

## Re-verification — 2026-10-07 (feat/xr-graph 4978356e5)

The merge of `feat/xr-graph` 4978356e5 (c5723490b) touches `graph_scene.gd` only by moving the `_ribbons` declaration; no settings key, sync path or HUD setting changed. **Still holds.**

## Re-verification — 2026-10-07 (integration merge)

At 8f375c132, which merges `feat/xr-graph` (f1ef384dc) and `feat/xr-pulse` into the memory-cloud-explorer integration branch. `git diff c5723490b..HEAD -- xr-client/scripts/graph_scene.gd` (+40/-14) removes the 45 Hz `_mm_phase` alternation, so both packs now run every frame (`:1407-1408`). It also adds the FrameBudget pass, `_tick_frame_budget` (`:1976`), which caps the near gem and cylinder tiers (`:1945`, `:2014`) and the hull count (`:1997`). The diff contains no `logseq`, `graph_type` or `graphs.` line. The physics writes still target `?graph=knowledge` (`:1216`, `:1241`, `:1250`). Suite on the merged tree: `cargo test -p visionclaw-xr-gdext --offline` passes 363 library + 118 integration tests across 17 integration binaries, 0 failed, including `wire_freshness_and_frame_policy.rs`. GUT was not re-run in this pass; the HUD and FrameBudget GUT receipts are those recorded on the sprint branches (f65c69e24, 5f53cba68). **Decision unaffected** (record remains superseded by ADR-2115).

At 37eb1a24b, `graph_scene.gd` changes only in a comment: the beam-refresh note no longer cites the removed 45 Hz alternation. No code changed. **Still holds.**

## Re-verification — 2026-10-07 (006332e88)

`client/src/features/settings/config/settings.ts` changed only in the comment on `cloudScale`, which now documents that 5.0 means the cloud radius equals the graph radius (`cloudFrame.ts`). The settings key, its type and its default are unchanged, so the decision holds.

## Re-verification — 2026-10-07 (35bd7c6bc)

`git diff 006332e88..HEAD -- xr-client/scripts/graph_scene.gd` is +6/-0, from 48e1bf327. It wires the memory cloud's `graph_bounds_source` to `graph_robust_bounds` (`:544`) and routes `route_stats_changed` to the HUD (`:546`). The diff contains no `logseq`, `graph_type` or `graphs.` line, and the physics writes still target `?graph=knowledge` (`:1222`, `:1247`, `:1256`). **Decision unaffected** (the record remains superseded by ADR-2115).

## Re-verification — 2026-10-07 (clippy sweep)

At f6a502e47, the `chore/clippy-sweep` branch (194ea20f0..f6a502e47) changes the governed paths for lint only: `src/config/path_accessible_impls.rs`: `clone()` on `Copy` fields removed. No decision-relevant behaviour changed. `cargo test --workspace --tests`: 3239 passed, 0 failed, 83 ignored (3260 at 194ea20f0; the 21 removed tests covered deleted dead modules outside this record). **Still holds.**

## Re-verification — 2026-10-07 at 3b3ee7779 (clippy sweep, round 2)

`chore/clippy-sweep` (merged with main at c025c1694) changes this record's governed paths only as follows:

- `src/config/path_accessible_impls.rs`: since the recorded commit: `clone()` on `Copy` values replaced by plain copies (lint-only).

None of these changes touches the decision this record makes. Every deletion had no caller in any build (debug, release, `--features redis`). `cargo clippy --workspace --all-targets -- -D warnings` is clean in debug and release; `cargo test --workspace --tests` on the merged tree: 3242 passed, 0 failed, 83 ignored. **Still holds.**

## Re-verification — 2026-10-07 (aa01c5536)

This stamp covers the merge of `chore/clippy-sweep` (299aa35bc) with `feat/xr-cloud-parity`, and the lint follow-up aa01c5536. Each branch re-verified this record against its own changes (sections above). The merge itself kept both sides; the only code it combined was test code in `client_coordinator_actor.rs`. aa01c5536 is mechanical: rustfmt, an `async-trait` patch bump, `as_chunks`, and test checks made `const`. No wire format, tag byte, settings key, pose owner, crate boundary or relay rule changed. Decision holds. Verified with `cargo test --workspace --tests` (3,244 passed), xr-client `cargo test --workspace` (516 passed) and clippy `-D warnings` clean in both.

## Re-verification — 2026-10-07 (b63d35f8a)

Merging fix/xr-held-above-route touches this record's paths only with a benchmark-only `#[func] pin_thread_to_l3` (no wire, tag, record-size or decode change) and aim-ray/priority wiring in `graph_scene.gd` (no settings key, physics write or pose-owner change). Decision holds.

## Re-verification — 2026-10-07 at 6e89f6adb (fix/broadcast-timer merge)

`data/settings.yaml` drops 15 dead `system.websocket` keys and keeps only `heartbeatInterval`/`heartbeatTimeout` (`:342-344`), which now drive the server heartbeat. `client/src/features/settings/config/settings.ts` deletes `WebSocketSettings` and `SystemSettings.websocket` and adds `PhysicsSettings.broadcastFps` (`:63`). The graph key is still `graphs.knowledge` (`settings.yaml:67`, `settings.ts:417`, `visualisation.rs:517`). No `logseq` key returned: the alias stays retired per ADR-2115, which supersedes this record's transitional half. The `knowledge` naming decision holds. Note: the gitignored `client/src/types/generated/settings.ts` in this checkout is a stale build artefact (it still lists the removed websocket fields); `npm run build` regenerates it. **Still holds.** Checked by reading `git diff <previous verified_commit> 6e89f6adb` over this record's governed paths; the test suites were not re-run for this stamp.

## Re-verification — 2026-10-07 (ADR-2135: f275173a3, 08a3e2a41, 96d9c426d)

ADR-2135 adds `_graph_separation` to `xr-client/scripts/graph_scene.gd`, read back from `graphSeparationX` in `/api/settings/physics` (the `knowledge` physics block), and uses it for the memory cloud and the agents' rest slots. No settings key or alias changed. Decision holds. Verified at 96d9c426d on f95dc554f: server `cargo test --lib` 1,565 passed, 0 failed, 6 ignored; `cargo test -p visionclaw-tri-layout` 22 + 2 doc; xr-client `cargo test --workspace` 527 passed; client vitest 1,264; clippy `-D warnings` and fmt clean on the server lib, the new crate and the xr-client workspace.

## Re-verification — 2026-10-07 at ebb9cd174
`data/settings.yaml` only changes the `system.websocket.heartbeatTimeout` default to 60000 ms. The graph settings key remains `knowledge`. Decision holds.

## Re-verification — 2026-10-07 at ed4c9db3c

The XR separation slider writes `graphSeparationX` through the existing physics PUT with `?graph=knowledge` and its one-in-flight gate (`graph_scene.gd` `_put_physics_body`); the settings key is unchanged. Decision holds.

## Re-verification — 2026-10-08 at 31bc3d3a1 (ADR-2135 amendment, ADR-2136)

The XR separation slider is gone (ADR-2135 amendment). `graph_scene.gd` no longer holds `_graph_separation` or writes `graphSeparationX`, and `graph_parity.gd` no longer reads it back. `data/settings.yaml` and `client/src/features/settings/config/settings.ts` drop the key. The physics PUT still targets `?graph=knowledge`, and a stray `graphSeparationX` in a body or a stored blob is accepted and ignored (`test_retired_graph_separation_x_loads_and_is_ignored`). Decision holds. Citations at 31bc3d3a1: `xr-client/scripts/graph_scene.gd:1237` (physics PUT, `?graph=knowledge`), `xr-client/scripts/graph_parity.gd:32` (read-back map, no separation), `crates/visionclaw-domain/src/models/simulation_params.rs:732` (retired-key test).

## Amendment — 2026-10-19

Re-verified at b4a175412. The record is superseded by ADR-2115, which removed the transitional half; the rename half holds. Governing doc `docs/VAULT-corpus-format.md` already lists the alias as deleted (line 109) and its changelog row 1.1.0 records the rename; no further doc edit was needed.

- **Holds (the rename).** `GraphsSettings.knowledge` (`crates/visionclaw-domain/src/config/visualisation.rs:512-517`); client `GraphType = 'knowledge' | 'visionclaw'` (`client/src/features/graph/types/graphTypes.ts:3`); `data/settings.yaml:66-67` persists `graphs.knowledge`; every XR physics write targets `?graph=knowledge` (`xr-client/scripts/graph_scene.gd:1406`).
- **Drifted (Decisions 1 and 4, the alias).** `#[serde(alias = "logseq")]` is gone (comment at `visualisation.rs:513-515`). `normalise_graph_type` (`crates/visionclaw-domain/src/config/graph_type.rs:13`) maps only `knowledge` and the `visionclaw` spellings; `logseq` passes through as unknown and is rejected, and `graphs_map_has_knowledge` / `path_targets_knowledge_graph` (`:25`, `:30`) test only `knowledge`. `AppSettings::get_physics` routes through it (`app_settings.rs:159-171`, moved from the cited `:159-171` body to use the helper).
- **Residual (Decision 3, client shim).** `migrateGraphSettingsKey` still maps a persisted browser `graphs.logseq` object onto `knowledge` (`client/src/store/settings/settingsHelpers.ts:362-375`), the only surviving receive-side mapping; `graphTypes.ts:7-8` states the server rejects `logseq`.
- Test counts above are historical and were not re-run.

Re-verified 2026-10-30 at c75004696: `xr-client/scripts/graph_scene.gd` gains the backend capability gate (`BackendCaps`, `_gate`, ADR-2143 A6). Every XR physics write still targets `?graph=knowledge`: `_put_physics_body` builds `/api/settings/physics?graph=knowledge` at `graph_scene.gd:1495` (now behind `_gate(PHYSICS_WRITE)` and only reachable when the backend serves it). The older `:1237` and `:1406` citations are superseded by `:1461` and `:1495`. The decision holds.

Re-verified 2026-10-30 at feb3c81a3 (merge of `xr/p1-a`, phase-1 XR; ADR-2158/2159). Source reading, no Godot run. `xr-client/scripts/graph_scene.gd` (+587/-377) replaces the single backend toggle with three volumes on two connections. Physics writes are now gated on the focused volume's connection, `_gate_for_volume(_focused_volume, BackendCaps.PHYSICS_WRITE, …)` (`graph_scene.gd:1217`, used at `:1837`), but they always go to the VisionClaw origin (`_http_base` returns `_vc_conn.http_base()`, `:1890-1893`) with the key `knowledge`: `_put_physics_body` `:1834` builds `/api/settings/physics?graph=knowledge` at `:1839`, and the doc comments are at `:1805` and `:1830`. The volume id `&"knowledge"` (`:89`) is a scene-local volume name, not a settings key. The file has no `logseq`. The older `:1461` and `:1495` citations are superseded by `:1805` and `:1839`. The recorded drift (2026-10-19 amendment) and the superseded status are unchanged. The decision holds as recorded.

Re-verified 2026-10-30 at 2a763c423 (spatial-volume UX). In `graph_scene.gd`, `reset_layout` now first restores the volume arrangement locally (`reset_volume_layout`, ring slots and default bounds) and then reaches the unchanged gated `_request_physics_reset`. The rest of the change adds trigger and grip interaction, which sends no settings or physics request. **Decision unaffected.** Physics writes still target `?graph=knowledge`, and no request URL or body changed. GUT 414/411 (3 pending) on the HP on 4.6.1 and 4.8-dev5.

Re-stamped to `b4b399760` (2026-10-31, ADR-2166 and its review follow-up; first stamped at `e49db1836`). Re-run: `git diff --stat 2a763c423cff1fc63e0db2813a64a8a29562e118 b4b39976065fe958a1a33ebda5c090dc2b770a54 -- crates/visionclaw-domain/src/config/visualisation.rs crates/visionclaw-domain/src/config/app_settings.rs src/config/mod.rs src/config/path_accessible_impls.rs src/protocols/binary_settings_protocol.rs xr-client/scripts/graph_scene.gd client/src/features/graph/types/graphTypes.ts client/src/features/settings/config/settings.ts data/settings.yaml` gives only `xr-client/scripts/graph_scene.gd | 91 +++` (91 insertions, no deletions). The additions are `SpacePortals` wiring (`_build_portals`, `enter_volume_space`, `leave_volume_space`, the `volume_enter:` and `volume_leave` actions, the budget-weights hook, a guard in `begin_box_grip` (also while the ring is being restored), the XR origin's floor passed to the walk-through enter, and a `force_leave` ahead of `reset_volume_layout`'s arrangement reset). No settings key, physics request URL or body changed: physics writes still target `?graph=knowledge`. **Decision unaffected.**

Re-stamped to `a4c07caed` (2026-10-31, ADR-2167 review fixes R11; first stamped at `b4b399760`). Re-run: `git diff --stat b4b39976065fe958a1a33ebda5c090dc2b770a54 a4c07caed3f05bc170a0096fdde878ceebbd19c1 -- crates/visionclaw-domain/src/config/visualisation.rs crates/visionclaw-domain/src/config/app_settings.rs src/config/mod.rs src/config/path_accessible_impls.rs src/protocols/binary_settings_protocol.rs xr-client/scripts/graph_scene.gd client/src/features/graph/types/graphTypes.ts client/src/features/settings/config/settings.ts data/settings.yaml` gives only `xr-client/scripts/graph_scene.gd | 4 ++++`. The four lines are in `_tick_frame_budget`: for every volume the scene now adds `v.overhead_draw_calls()` (the volume frame's own call and the handle markers') to the draw calls it hands the frame-budget pass, so the volume frames are counted at every extras tier. It reads no setting and sends no settings or physics request. **Decision unaffected.**

## Re-stamp — 2026-10-31 (ADR-2140 item 1)

**Governed change:** The file gains `PhysicsSettings.layoutMode` and a deprecation note on `QualityGatesSettings.layoutMode` (ADR-2140 item 1). Neither reads or writes a graph-type key: `graphs.knowledge` stays canonical. **Decision unaffected.** Re-run: `git diff --stat 75b72416b 93302275e -- client/src/features/settings/config/settings.ts`. Checked by reading that diff against this record's claims; server `cargo test --lib` 1721 passed, 0 failed, 9 ignored, `cargo test -p visionclaw-domain` 317 passed at `93302275e`.

Re-verified 2026-11-01 at `484d9392f` (xr/grab-client, ADR-2172). The change to `graph_scene.gd` since `93302275e` is the per-hand node-grab state (ADR-2172). No settings key, graph-type value or alias is read or written differently. The decision holds.

Re-verified 2026-11-01 at `232130a64` (xr/grab-client, ADR-2172 review fixes). The changes to `graph_scene.gd` since `484d9392f` are grab-path only: the candidate merge, per-hand double-click and catch offset, the ease and box locks, and the held-node refit exclusion. No settings key, graph-type value or alias is read or written differently. The decision holds.

## Re-verification — 2026-10-31 (`f1fa1862c`)

Re-verified 2026-11-01 after merging xr/grab-server (ADR-2169), xr/grab-client (ADR-2172), client/three-0187 and docs/splat-adr, each Opus-reviewed (R15/R16/R17). The governed-path changes are those merges: drag holds and release in the GPU actor and socket handler, the held-only global_speed floor, two-hand grab and the edge breathe in the XR client, and the ADR 2168->2172 comment renames. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1768 passed, 0 failed (GPU 1); vitest 142 files / 1468 (installed three 0.183; the 0.187 run is on client/three-0187); XR GUT 522 passing on 4.6.1 and 4.8 at the grab-client head. Re-run: `git diff 2257ee7fa..f1fa1862c -- <governed path>`.

Re-verified 2026-11-01 at `03ddc61e1` (viz/edge-tracking). The only change to `xr-client/scripts/graph_scene.gd` is one comment in `_physics_process` (the far ribbon tier is now re-transformed every frame, not half per frame). Nothing this record decides changed. Evidence: `git diff 531df5ef7..03ddc61e1 -- xr-client/scripts/graph_scene.gd` (2 lines).

## Re-verification — 2026-11-01 (`0df96bc52`)

The only change to `xr-client/scripts/graph_scene.gd` is one comment above `_tick_links` (the link layer no longer throttles itself); no graph-type key is read or written. Nothing this record claims moved. `cargo test` (xr-client/rust): 610 passed, 0 failed.

## Re-verification — 2026-11-01 at 15acb92192ebb2cd2539ee227d2c6545b244ff56

`15acb9219` changes three doc comments in `settings.ts` to name the components that replaced `BotsNode` (`applySwarmTint`, `AgentOverlay`, `AgentNameplate`). No setting key, default or type changes. The decision holds unchanged.

## Re-verification — 2026-11-01 at ef021a41d438d930559d9724006de56500388260

`ef021a41d` changes `xr-client/scripts/graph_scene.gd` for the agent done run: a `SpatialVolume` preload, two read-only helpers (`_overlay_box`, `_overlay_world_scale`), one `set_scene_edge` call in `_update_agents`, and a comment. No settings key, default or type is read or written; the `knowledge` key decision holds unchanged. (Read from the diff; the GUT suite passes as at the parent apart from the seven baseline `test_memory_search` failures.)

## Re-verification — 2026-11-01 (`abcf36db1`, branch `viz/edge-tracking`)

Re-verified after the R23 fixes. `xr-client/scripts/graph_scene.gd` changes one doc comment (`_overlay_box`: the inscribed sphere, not the box diagonal); no setting or key is touched. Every claim in this record holds. Evidence: `cargo test` in `xr-client/rust` (623 passed), server `cargo test --lib` (1781 passed, `CUDA_VISIBLE_DEVICES=1`), client vitest (1540 passed), GUT on a fresh `.so` (553 passed, 0 failed, `gut_guard` ok). Not run: the headset.

Re-verified again at `69b16867d`: A later commit adds only a `slots` argument to the `_tick_links` call in `graph_scene.gd`; no setting or key is touched. GUT on a fresh `.so`: 554 passed, 0 failed; `xr-client/rust` `cargo test`: 624 passed.

## Re-verification — 2026-11-04 (`5c94c3cbd`)

Re-verified after merging feat/splats (ADR-2170, Gaussian splat scenes). The governed-path changes since `69b16867d` are additive: `xr-client/scripts/graph_scene.gd`: the splat volume, built only when `XrPrefs.splat_scene()` is on (off by default) and kept out of VOLUME_BINDINGS, VOLUME_ORDER and GraphRoot. This record's own claims are unchanged. Evidence on the merged tree: `cargo test --lib` 1823 passed, 1 failed (`nip98_proxy_tests::prod_lan_headset_wss_authenticate_validates_through_nginx`, which reads only `nginx.*.conf` and `auth.rs`, neither touched; it fails identically at `d74b25143`); `xr-client/rust` 699 passed; XR GUT 595 of 598 passing (3 pending pixel tests); vitest 1593 passed. Re-run: `git diff 69b16867d..5c94c3cbd -- <governed path>`.

## Re-verification — 2026-11-07 (`7bd25427e`)

This record remains superseded by ADR-2115. Since `5c94c3cbd` the governed paths changed for the ADR-2180..2189 visual and menu work:
- `client/src/features/settings/config/settings.ts`: the `graphView` namespace, an edge colour for each graph mode, and the retirement of dead settings and `labelDistanceThreshold`.
- `crates/visionclaw-domain/src/config/visualisation.rs`: `enable_metadata_shape` was dropped, and a test checks that stored blobs still deserialise.
- `xr-client/scripts/graph_scene.gd`: the overview path, the filter grey-out and the HUD wiring.

None of these touch the key this record renamed. `GraphsSettings` is still `{ knowledge, visionclaw }` with no `logseq` alias (`crates/visionclaw-domain/src/config/visualisation.rs:509-517`, unchanged). The client settings type still keys `knowledge: GraphSettings` (`settings.ts:409`). XR physics writes still target `?graph=knowledge` (`graph_scene.gd:2921`). A grep of the diff for `logseq`, `graph_type`, `graphType`, `graphs.` and `graph=knowledge` finds only a removed doc comment. **Decision unaffected (superseded by ADR-2115).** Re-run: `git diff 5c94c3cbd..7bd25427e -- <verified_paths>`. Checked by reading that diff; no test was re-run for this stamp.

## Re-verification — 2026-11-10 (`7a6adcc83`, ADR-2192)

Governed-path change: `client/src/features/settings/config/settings.ts` gains `nodeFilter.maxNodes` and the three quality-gate sync switches, and loses `ontologyPhysics`/`ontologyStrength`. The settings key stays `knowledge`. **Decision unaffected.**

## Re-verification — 2026-11-10 (`f6fcca7e8`)

This record remains superseded by ADR-2115. Since `7bd25427e` `xr-client/scripts/graph_scene.gd` changed for slice 1 of the XR upgrade: the dead GDScript edge re-rank is deleted (`881b5cd43`), resume redials and a socket swap releases grabs (`4a87ce14b`), the quality toggle greys locally (`d969c2142`), and the HUD shows a build stamp (`614f0b9b6`). None touches the key this record renamed: XR physics writes still target `?graph=knowledge` (`graph_scene.gd:2900`), and a grep of the diff for `logseq`, `graph_type`, `graphType` and `graph=` finds nothing. **Decision unaffected (superseded by ADR-2115).** Re-run: `git diff 7bd25427e..f6fcca7e8 -- <verified_paths>`; `f6fcca7e8` itself only corrects two `graph_scene.gd` comments (`_topo_ids` sizes the HUD's node readout, not a draw domain). Checked by reading that diff; `scripts/xr-gate.sh` passed at `f6fcca7e8` (both XR crates' fmt, clippy and tests; headless Godot 4.8-beta2 parse check and GUT, 676 of 679 passing, 3 pending for want of a GL renderer).

## Re-verification — 2026-11-10 (`2a93efd1d`, merge of main into the XR slice-1 branch)

The merge combines main's ADR-2192 changes (the two sections above it) with the XR slice-1 changes (the section above this one). The merge resolved without a conflict in any governed source file, only in this record's own text, and neither change touches the other's lines. **Decision unaffected.** Re-run: `git diff 2a93efd1d^1 2a93efd1d -- <verified_paths>` and `git diff 2a93efd1d^2 2a93efd1d -- <verified_paths>`.

## Re-verification — 2026-11-20

Re-verified 2026-11-20 at b188b0397 (record superseded by ADR-2115; note only): `git diff 2a93efd1d..b188b0397 -- client/src/features/settings/config/settings.ts data/settings.yaml xr-client/scripts/graph_scene.gd`. `settings.ts` gains two optional `ClusterHullSettings` fields (`labelsEnabled`, `bridgesEnabled`, ADR-2206); `data/settings.yaml` gains physics keys (`hierarchyAffinity`, `weightingMode`, `repulsionMode`, `hubDamping`, `weightMin`, `weightMax`, `scalingRatio`) and `globalSpeed` 0.4 to 1.0, all below `:67` where the `knowledge` graph key this record decides is persisted; `graph_scene.gd` drops an unused constant and reflows a comment. No claim about the graph key or the graph-type value is affected.

## Re-verification — 2026-11-21 (`67318384f`)

Governed-path change since b188b0397: `client/src/features/settings/config/settings.ts` changes one doc comment on the `agentColors` field (it no longer cites the deleted `settings_handler` module). No key, type or default changed, so nothing this record states about the `knowledge` graph settings key is affected. Checked by reading the diff; no test was re-run.

## Re-verification — 2026-11-25 (stale on main, cleared)

Re-verified at `66326c866` (`git diff 67318384f..66326c866` over the governed paths). The one governed change since `67318384f` is `app_settings.rs:261`: `to_camel_case(field)` became `to_camel_case(&field)`, a type adjustment for the `validator` 0.20 bump. `get_physics` still routes through `normalise_graph_type` (`:159-171`) and no settings key, route or default changed. This record is superseded; nothing it records is affected.

## Re-verification — 2026-12-21 (`ed35652a5`)

Governed change in `66326c866..ed35652a5`, branch `feat/adr-followups-c-2026-12-21`. `xr-client`: buttons take their press mode from `XRTheme.press_fire`, five scene buttons carry `action_mode = 0`, and the hand that clicked the radial menu stays claimed until its trigger is released (ADR-2033).

No settings key or graph-type value is involved. The decision holds.

## Archived — 2026-12-21

Superseded by ADR-2115, which removed the `logseq` read alias this record introduced; the key is `knowledge`. The truth now lives in: [ADR-2115](../../adr/ADR-2115-github-sync-is-optional-and-off.md). The text above is unchanged. This is the coordinator's recommendation, applied under the owner's general instruction; the owner may reverse it.

## Re-verification — 2026-12-22 (`a12e720ee`)

Governed change on branch `feat/adr-followups-b-2026-12-21` (w42), from `57e2960d6`: `xr-client/scripts/graph_scene.gd` (`a12e720ee`): `_on_graph_text` gains one arm, which shows the message of a `layoutWriteRefused` frame in the HUD's notice strip. The settings key is untouched. Read only: no Godot binary was available to run the headset tests.

**The decision holds.** Checked by reading the diff and by the runs recorded in ADR-2221's amendment of 2026-12-22.
