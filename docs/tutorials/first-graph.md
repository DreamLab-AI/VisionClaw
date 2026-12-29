---
title: Build and Explore Your First Graph
description: Start the VisionClaw stack with launch.sh, inspect your corpus in the overview-first 3D canvas, navigate, filter, colour, cluster, and interact with live GPU physics.
category: tutorial
difficulty-level: beginner
---

# Build and Explore Your First Graph

> [VisionClaw Docs](../README.md) · [Tutorials](README.md) · [Visualisation System](../visualisation/README.md)

This tutorial walks you from starting the local VisionClaw stack to exploring a live 3D knowledge graph in your browser — navigating the overview-first canvas, filtering and sorting in the Explore drawer, switching colour encodings, inspecting community hulls, and interacting with GPU physics.

---

## Prerequisites

- Docker Engine with the Compose plugin and an NVIDIA GPU with CUDA (live physics requires CUDA; there is no CPU physics fallback)
- A configured `.env` pointing at a local Markdown-ontology corpus (see [Installation](installation.md) and [Vault Corpus Format](../VAULT-corpus-format.md))
- A modern Chromium, Firefox, or Safari browser (WebGPU preferred, automatic WebGL2 fallback)

---

## Step 1 — Launch the stack

Always start VisionClaw with the canonical launcher (`./scripts/launch.sh`), never plain `docker compose`:

```bash
cd VisionClaw
cp env.example .env   # edit corpus path and access settings
./scripts/launch.sh up dev
```

Once the services are healthy, open the desktop client at **`http://localhost:3001`** (the backend API and WebSockets run on `http://localhost:4000`).

---

## Step 2 — Read the overview-first canvas

When the graph loads, VisionClaw arranges your corpus automatically:

- **Three-body triangle ([ADR-2135](../adr/ADR-2135-graph-separation-opens-a-three-body-triangle-with-agents-at-the-centre.md)):** **Knowledge** pages sit front-left (`-60°`), **Ontology** classes sit front-right (`+60°`), the **Memory cloud** (when enabled) sits behind (`180°`), and **Agents** drift as markers at the centre `(0, 0, 0)`.
- **Overview-first framing ([ADR-2179](../adr/ADR-2179-the-desktop-knowledge-view-is-overview-first.md), [ADR-2180](../adr/ADR-2180-the-default-fit-frames-the-knowledge-body.md)):** The camera fits the **Knowledge** body by default (falling back to Ontology if Knowledge is `< 10%` of the graph). At overview distance, the largest population renders as crisp 2D coloured sprites (`4 px`) with density-scaled screen-space edges and priority-ranked labels.
- **Auto-grouping & rest-when-settled:** Eight seconds after GPU upload, the server runs **Leiden** community detection automatically ([ADR-2244](../adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md)) and draws translucent community core hulls with grounded labels ([ADR-2206](../adr/ADR-2206-community-hulls-show-cores-bridges-and-grounded-labels.md)). Once node displacement falls below the rest limit (`1.0`), GPU physics pauses automatically to save power and keep the view steady.

---

## Step 3 — Move around and inspect nodes

| Control | What it does |
|---|---|
| **Left-drag empty space** | Orbit around the graph |
| **Right-drag empty space** | Pan the camera |
| **Scroll wheel** | Zoom in — within `90` units, up to `4,096` nearest sprites upgrade to faceted 3D icosahedron gems shining in their own colour ([ADR-2273](../adr/ADR-2273-nodes-shine-in-their-own-colour.md)) |
| **Hover a node** | Upgrades it to a gem with a focal halo ring and displays its inline label + metadata |
| **Left-click a node** | Selects the node, flies the camera to frame it and its neighbours, dims unrelated nodes, and opens the right-hand **Node** tab |
| **Double-click a node** | Opens the node's public page URL in a new tab (or toggles hierarchy expansion if it has children) |
| **Right-click a node** | Opens the context menu to **Pin / Unpin** or **Expand relations** additively |

Use the **Fit** button in the bottom dock at any time to re-frame **Fit knowledge**, **Fit both graphs**, **Fit everything**, or **Fit matches**. Press **`?`** to view the complete keyboard shortcuts sheet.

---

## Step 4 — Filter, sort & colour your view

Your filtering and colour choices are **local** — they never disturb colleagues viewing the same server.

1. Press **`/`** to open the right-hand **Explore** drawer and focus the search box.
2. Type a concept name. Matching nodes stay bright while non-matching nodes **grey out** in place ([ADR-2183](../adr/ADR-2183-interactive-filters-grey-out-through-a-highlight-mask.md)).
3. Click any column header in the **Results table** (**Name**, **Type**, **Domain**, **Maturity**, **Links**) to sort, or click **Export CSV** to download the filtered subset.
4. Brush the **Timeline** or **Histogram**, or click bars in **Category** to crossfilter dynamically.
5. Click **Legend** in the bottom dock: click a category row to isolate it (Shift-click to multi-select), or click a relation type under **Relations** to dim or restore those edges.
6. Press **`3`** (**Encode › Colour & size**) to switch **Colour Scheme** (`community`, `domain`, `centrality`, `cycles`, etc.) or pick any columnar **Colour By** / **Size By** metric ([ADR-2184](../adr/ADR-2184-a-client-side-columnar-node-table-drives-visual-encoding.md)).
7. With a node selected, expand **Distance, paths and pins** in the **Node** tab and click **Colour by distance from here** or **Find a path from here** ([ADR-2240](../adr/ADR-2240-node-distance-is-counted-in-links-by-the-viewers-own-client.md)).

---

## Step 5 — Interact with live GPU physics

1. **Drag a node (left-drag > 5 px):** The server acquires a transient hold (`HoldNodes`) and pulls neighbours elastically. When you release, the node rejoins physics and settles smoothly — it does **not** pin ([ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md)).
2. **Pin a node explicitly:** Right-click the node and select **Pin** (requires Editor + power-user role; pins persist across reloads by page identity).
3. **Explore layouts & forces:** Press **`4`** (**Layout**) to try `Force directed`, `Hierarchical`, `Radial`, `Spectral`, or `Temporal`, inspect **Layout › Hierarchy** (`Spheres`, `Floors`, `Levels`), or toggle **Physics** and **Rest When Settled** in the dock or **Layout › Simulation**. Remember that Layout controls are **shared** for everyone connected to the server.

---

## Where to go next

- [VisionClaw Visualisation System](../visualisation/README.md) — full feature map across desktop and XR
- [Desktop Navigation Guide](../how-to/navigation-guide.md) — complete mouse, SpacePilot, and keyboard reference
- [Explore, Filtering & Sorting](../how-to/features/filtering-nodes.md) — crossfiltering, legend isolates, and CSV export
- [Visual Encoding, Colour & Clustering](../how-to/features/visual-encoding-colour-and-clustering.md) — columnar encoding, hulls, and client hop paths
- [Layouts, Forces, Layering & GPU DAG](../how-to/features/layout-forces-and-gpu-dag.md) — physics tuning, hierarchy shapes, and rest limits
- [Interaction, Pinning, Views & Collaboration](../how-to/features/interaction-pinning-and-collaboration.md) — dual-node XR grabs, multiple views, and shared rooms
