---
title: Desktop Navigation, Camera & Shortcuts Guide
description: How to navigate VisionClaw's 3D desktop canvas — mouse controls, Fit scopes, the three-body layout, keyboard shortcuts, the bottom glass dock, Ask box, and SpacePilot 6DOF input.
category: how-to
---

# Desktop Navigation, Camera & Shortcuts Guide

> [VisionClaw Docs](../README.md) · [Visualisation System](../visualisation/README.md) · [How-To Guides](README.md)

This guide covers every verified mouse action, camera target, keyboard shortcut, and hardware input on VisionClaw's desktop browser client (`client/`). For immersive headset controls, see [Immersive XR Controls](features/immersive-controls.md).

---

## Desktop workspace layout

```mermaid
flowchart TB
    subgraph CANVAS["3D Spatial Canvas (WebGPURenderer / WebGL2)"]
        TOP["Top-Centre Chips<br/>PopulationChip & OverviewEdgeNotice"]
        BODIES["Three-Body Separated Triangle (SEPARATION = 190)<br/>Knowledge (-60 deg) · Ontology (+60 deg) · Memory (180 deg) · Agents (0,0,0)"]
        MARKS["Live Overlays<br/>ClusterHulls, RoomMarks (colleague rings & visors), PathLine, SplatScene"]
    end

    LEFT["Left Slide-Out Settings Panel (Keys 1-7)<br/>Drag-resizable 320-900 px · 7 sections · Global search"] --- CANVAS
    CANVAS --- RIGHT["Right Tabbed Drawer<br/>Explore (Key /) · Memory · Node Detail"]
    BL["Bottom-Left Chips<br/>Agents · Governance (ACSP) · Headset Signer · People & roles"] --- DOCK
    DOCK["Bottom-Centre Glass Dock (Ctrl/Cmd+.)<br/>5 Dials (Spread, Motion, Glow, Labels, Atmosphere)<br/>Physics · Reset · Fit · Legend · Explore · 1-7 · Ask · More"] --- BR["Bottom-Right Chips<br/>Room · KPIs · Status & SpacePilot · GraphLegend"]
```

---

## Mouse and pointer controls

| Action | Effect |
|---|---|
| **Left-drag on empty space** | Orbit (rotate) camera around the current target |
| **Right-drag on empty space** | Pan camera target |
| **Scroll wheel** | Zoom in and out; zooming within `90` world units upgrades up to `4,096` nearest overview sprites to 3D faceted gems ([ADR-2182](../adr/ADR-2182-overview-nodes-are-sized-sprites-and-gems-are-close-zoom-lod.md)) |
| **Hover over a node** | Upgrades the node to a close-zoom gem with a focal halo ring and shows its inline label with metadata lines |
| **Left-click a node** | Selects the node, smoothly flies the camera to frame the node and its ungreyed neighbours clear of open panels, dims non-neighbours, and opens the right-hand **Node** tab |
| **Double-click a node** | Opens the node's public page URL in a new browser tab (or toggles hierarchy expansion if it has children) |
| **Left-drag a node (> 5 px)** | Temporarily holds and drags the node in the live GPU physics simulation (`nodeDragStart` / `nodeDragUpdate` / `nodeDragEnd`). Letting go returns it to physics; it does **not** pin |
| **Right-click a node** | Opens `NodeContextMenu` to **Pin / Unpin / Unpin all** or **Expand relations** additively by predicate |

> [!NOTE]
> **Graphics device recovery (`KeepView`):** If your browser loses and recreates the WebGPU/WebGL2 context, `KeepView` automatically preserves your camera position, orbit target, and selected node across the canvas remount.

---

## Keyboard shortcuts

Every bound shortcut in the desktop client is listed below (press `?` at any time to open the in-app **Keyboard shortcuts** sheet):

| Shortcut | Action |
|---|---|
| `1` – `7` | Open Settings section 1–7 (`1` Layers, `2` Explore, `3` Encode, `4` Layout, `5` Look, `6` Agents & Governance, `7` System) |
| `/` | Open the right-hand **Explore** drawer and focus the search input |
| `?` | Open the Keyboard Shortcuts sheet |
| `Esc` | Layered dismiss: closes active popover/menu → focused corner panel → Settings panel → Right drawer → Ask box |
| `Ctrl + .` / `Cmd + .` | Collapse or expand the bottom glass dock |
| `Ctrl + K` / `Cmd + K` | Toggle the **Command Palette** (fuzzy search across all ~244 settings, splats, and actions) |
| `Ctrl + Shift + D` / `Cmd + Shift + D` | Toggle the **Debug Control Panel** |
| `T` *(Memory Explorer audio only)* | Tap tempo inside Memory Explorer `SoundControls` |
| `↑` / `↓` / `PageUp` / `PageDown` / `Home` / `End` / `Enter` | Navigate and select rows inside the **Explore** results table (`ArrowDown` from Search enters the table) |

*(Keys such as `Space`, `R`, `F`, `G`, `H`, `WASD`, and `Ctrl+Z` are not bound.)*

---

## Smart Fit targets & three-body framing

VisionClaw arranges Knowledge (`-60°`), Ontology (`+60°`), and the Memory Cloud (`180°`) on a separated equilateral triangle (`SEPARATION = 190`) with Agents at the centre `(0, 0, 0)` ([ADR-2135](../adr/ADR-2135-graph-separation-opens-a-three-body-triangle-with-agents-at-the-centre.md)).

Click **Fit** in the bottom dock (or open its dropdown) to frame cleanly inside the unoccluded viewport area clear of open drawers and the legend ([ADR-2180](../adr/ADR-2180-the-default-fit-frames-the-knowledge-body.md), [ADR-2243](../adr/ADR-2243-the-desktop-overview-adapts-to-the-graph-it-is-given.md)):

- **Fit knowledge** *(default)*: Frames the 5th–95th percentile extent of the Knowledge body (automatically falling back to the Ontology body if Knowledge makes up `< 10%` of the graph).
- **Fit both graphs**: Frames Knowledge and Ontology together.
- **Fit everything**: Frames both graphs plus the Memory cloud (refitting automatically after the cloud settles).
- **Fit matches**: One-shot fit onto currently ungreyed nodes whenever Explore or Legend filters are active.

---

## Bottom glass dock, Ask box & Status flyout

- **Five L1 dials (`MacroBar`):**
  - **Shared layout dials:** `Spread` and `Motion` (adjusts `globalSpeed` when Adaptive Speed is on, or `damping` when off).
  - **Server-saved view dials:** `Glow`, `Labels`, and `Atmosphere`. On compact viewports, the five dials fold into a single **Dials** button.
- **Quick dock controls:** `Physics` toggle, `Reset layout` (two-step confirmation; shared), `Fit` dropdown, `Legend` toggle, `Explore` toggle (shows active filter count badge), section buttons `1`–`7`, `Ask`, and `More` (links to **Codescape** and **Keyboard shortcuts**).
- **Ask box (`CommandInput`):** Accepts deterministic local commands (filtering, layout, grouping, search, `save view <name>`, `load view <name>`, `list views`), six knowledge-engineer insight intents (`what are the main themes?`, `bridges`, `hierarchy`, `where are the gaps?`, `outliers`, `hubs`), and natural-language settings commands.
- **Status flyout (bottom-right):** Displays live WebSocket/graph/agent connection health, FPS, node populations, ontology rigour, **both** the server's authoritative `Physics` settlement state (`GET /api/graph/settlement`) and inferred `Layout` motion, Settings-sync toggle, and **SpacePilot** connect.

---

## 3Dconnexion SpacePilot (6DOF WebHID)

In Chrome or Edge over HTTPS or `localhost`, connect a 3Dconnexion SpacePilot from the bottom-right **Status** flyout (`SpacePilotSimpleIntegration`):

- Pushing, pulling, and twisting the 6DOF cap flies and rotates smoothly around the scene.
- Press hardware button `[1]` to reset the orbit target to the origin.

---

## See also

- **Next guides:** [Explore, Filtering & Sorting](features/filtering-nodes.md) · [Visual Encoding, Colour & Clustering](features/visual-encoding-colour-and-clustering.md) · [Layouts, Forces, Layering & GPU DAG](features/layout-forces-and-gpu-dag.md) · [Interaction, Pinning, Views & Collaboration](features/interaction-pinning-and-collaboration.md) · [Command Palette](features/command-palette.md) · [Immersive XR Controls](features/immersive-controls.md)
- **Deep dives:** [Client Architecture](../explanation/client-architecture.md) · [Control Centre](../explanation/control-center.md)
- **Visualisation Hub:** [VisionClaw Visualisation System](../visualisation/README.md)
- **VisionFlow diagrams:** [VC-31 Client Render Pipeline](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/31-client-graph-render-pipeline.md) · [VC-37 Desktop Input & SpacePilot](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/37-browser-xr-and-desktop-input.md) · [VC-57 Control Centre IA & Drawer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/57-control-centre-ia-and-drawer.md)
