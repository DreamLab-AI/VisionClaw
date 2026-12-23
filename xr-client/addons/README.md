# Godot Addons

Install via Godot AssetLib at first project open. Pinned versions:

| Addon | Version | Source |
|---|---|---|
| GUT (Godot Unit Test) — **vendored** in `addons/gut/` | 9.6.1 (upstream tag `v9.6.1`, commit `c80954f47bed74a0a2c471d472c0389f98e0a8f6`, branch `main` = the Godot 4.6 line; MIT, `gut/LICENSE.md`) | https://github.com/bitwes/Gut |
| Godot OpenXR Vendors | 3.0.x | https://github.com/GodotVR/godot_openxr_vendors |
| Godot OpenXR Loaders (Khronos + Meta + Pico) | bundled with Vendors plugin | (same) |

GUT is committed so the suite runs against the pinned version on the runtime
actually used: Godot 4.8-beta2, the one engine since 2026-11-10, where GUT 9.6.1
parses and runs clean (679 tests, 676 pass, 3 pending for want of GL, headless). Pick the GUT line for the engine: 9.6.x (`main`)
targets Godot 4.6, 9.7.x (`godot_4_7`) targets Godot 4.7. GUT 9.3.x fails to
compile on Godot ≥ 4.5 (its `Logger` shadows the engine's new native class), and
9.7.1 logs Parse Errors on 4.6.1 (`godot_singletons.gd:5` names the 4.7-only
`AccessibilityServer`; `stub_params.gd:16` returns null as `StringName`), so
GUT 9.7.1 was replaced by 9.6.1 on 2026-10-07. Update it only by replacing
`addons/gut/` wholesale from an upstream release tag and recording the tag and
commit above. Then re-apply the local patch below if upstream still lacks it. The other addons are not committed; CI runs `godot --headless --import` first
which populates `addons/` from AssetLib. After install, the directory contains:

```
addons/
  godot_openxr_vendors/
    plugin.cfg
    config/
    extension/
```

## Local patches to GUT

| File | Change | Why |
|---|---|---|
| `gut/signal_watcher.gd`, `clear()` | `for obj in _watched_signals.keys():` instead of `for obj in _watched_signals:` | On Godot 4.8-beta2, iterating a Dictionary that holds two freed-object keys can go on for ever (seen when the second object was allocated after the first was freed). A test that watched and freed two objects then hung the whole suite until the CI time limit. Not yet reported upstream. |

LiveKit Android AAR (PRD-008 §5.5) lands here in a follow-up sprint.
