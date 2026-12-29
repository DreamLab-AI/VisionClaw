---
title: What is VisionClaw?
description: A friendly tour of VisionClaw — what it does, how the pieces fit together, and where your notes go on their way to becoming a live 3D knowledge graph across desktop and XR.
category: tutorial
difficulty-level: beginner
---

# What is VisionClaw?

> [VisionClaw Docs](../README.md) · [Tutorials](README.md) · [Visualisation System](../visualisation/README.md)

VisionClaw turns an authored Markdown-ontology corpus into a spatial knowledge graph you can explore together. You point it at a local Obsidian vault (or an optional configured GitHub source), it reasons over the ontology, lays the graph out on a CUDA GPU, and streams live positions to both desktop browsers and Meta Quest 3 / OpenXR headsets. Teams of specialist AI agents can read the graph, show live activity, and propose governed changes alongside you.

This page is a conceptual tour with no commands. By the end you will understand what each part does and where your data flows before stepping into [Installation](installation.md) and [Build and Explore Your First Graph](first-graph.md).

---

## The five-minute mental model

VisionClaw is one stack with four jobs:

1. **Ingest.** It compiles your authored Markdown vault (`public: true` / `visibility: public` frontmatter) into nodes and typed relations.
2. **Reason.** An OWL 2 EL ontology gives the graph formal meaning, and Whelk-rs checks consistency and materialises inferred relationships.
3. **Lay out.** A CUDA GPU physics engine arranges the graph in 3D, clusters related themes automatically, and rests once the layout settles.
4. **Explore & collaborate.** You inspect, filter, colour, sort, and walk through the graph in a browser or an immersive XR headset — sharing one room with colleagues while keeping your own camera and visual lenses independent.

Everything runs on your own infrastructure with an embedded Oxigraph RDF triple store and domain-scoped SQLite files. There is no external graph database.

---

## Following a note through the system

```mermaid
flowchart LR
  Notes["Authored Vault<br/>(Markdown + YAML frontmatter)"]
  Ingest["CorpusSource<br/>(local vault default)"]
  Store["Oxigraph<br/>RDF triple store"]
  Onto["Whelk-rs<br/>OWL 2 EL reasoner"]
  GPU["CUDA GPU Engine<br/>(56 kernels, 6 .cu files)"]
  Wire["Binary WebSocket V5<br/>(52 B V3 records, ack chunks)"]
  Client["Desktop Browser<br/>(React + Three.js WebGPU/WebGL2)"]
  XR["Immersive XR<br/>(Godot 4.8-beta2 + OpenXR)"]
  Agents["AI Agents<br/>(MCP + 0x23 activity)"]

  Notes --> Ingest --> Store
  Store --> Onto
  Onto -->|"inferred edges"| Store
  Store --> GPU
  GPU -->|"positions + analytics"| Wire
  Wire --> Client
  Wire --> XR
  Agents -->|"read & propose"| Store
```

Walk it left to right:

- **Ingest:** A vault page whose frontmatter marks it public is compiled via the shared Ontomark toolchain (`CorpusSource`, local vault by default; GitHub sync is optional and off under [ADR-2115](../adr/ADR-2115-github-sync-is-optional-and-off.md)).
- **Store & reason:** Pages and links land in the embedded **Oxigraph** RDF triple store (W3C SPARQL 1.1). **Whelk-rs** classifies the OWL 2 EL ontology and writes inferred edges with provenance. SQLite holds settings, proposals, and operational state.
- **Lay out & cluster:** The **CUDA GPU** solves force-directed, hierarchical, radial, and semantic DAG layouts, automatically runs **Leiden** community detection 8 seconds after load ([ADR-2244](../adr/ADR-2244-a-loaded-graph-is-grouped-once-without-asking.md)), saves the settled layout across restarts ([ADR-2252](../adr/ADR-2252-the-layout-survives-a-restart.md)), and pauses automatically when settled.
- **Stream & render:** Both the **desktop browser** and the **Godot OpenXR headset client** connect directly to the backend over the frozen **V5 binary stream** (52-byte V3 records delivered in per-client acknowledged chunks, [ADR-2141](../adr/ADR-2141-positions-are-streamed-per-client-until-acknowledged.md)). *(On desktop, the Memory Explorer can also relay beat-clock and route events to your own headset session under [ADR-2134](../adr/ADR-2134-relay-the-memory-explorer-beat-clock-and-route-to-the-same-users-sessions.md).)*

---

## What you actually see

Open the desktop client at `http://localhost:3001` (or put on an XR headset) and you see an **overview-first** spatial workspace:

- **Three-body triangle ([ADR-2135](../adr/ADR-2135-graph-separation-opens-a-three-body-triangle-with-agents-at-the-centre.md)):** **Knowledge** pages sit front-left (`-60°`), **Ontology** classes sit front-right (`+60°`), the **Memory cloud** (when enabled) sits behind (`180°`), and **Agents** drift as activity markers at the centre `(0, 0, 0)`. In XR, these become enterable **Spatial Volumes** and live portals alongside an optional **Codescape** code-graph volume and Gaussian splat scenes.
- **Overview sprites to close-zoom gems ([ADR-2182](../adr/ADR-2182-overview-nodes-are-sized-sprites-and-gems-are-close-zoom-lod.md), [ADR-2273](../adr/ADR-2273-nodes-shine-in-their-own-colour.md)):** At overview distance, the largest population renders as crisp 2D coloured sprites (`4 px` on desktop, `3 px` impostors in XR) with density-scaled screen-space edges and community core hulls. Zoom in and nearby nodes upgrade smoothly to faceted 3D icosahedron gems shining in their own colour.
- **Steady when settled, responsive to your hand:** Physics runs until net displacement falls below the rest limit, then pauses cleanly. Dragging a node (or grabbing two nodes at once with both hands in XR) wakes the simulation so neighbours respond elastically, then settles again once you let go ([ADR-2169](../adr/ADR-2169-a-drag-is-a-hold-the-released-node-rejoins-the-simulation-and-the-graph-settles.md)).

---

## Under the hood

| Layer | What it is |
|---|---|
| **Backend** | Rust + Actix hexagonal core with 44 hexser handlers (19 directive + 25 query), 7 ports, 10 adapters, and embedded Oxigraph + domain-scoped SQLite. |
| **Ontology** | Whelk-rs OWL 2 EL reasoning, SHACL-lite / JSON-LD validation, PROV-O provenance, `rdfs-certificate` derivation checks, and 7 read-only ontology agent tools (`discover`, `read`, `query`, `traverse`, `validate`, `check`, `status`). |
| **GPU physics & analytics** | 56 CUDA `__global__` kernels across 6 `.cu` files (3,845 LOC). GPU compute is mandatory for live physics (no CPU physics fallback); Leiden/Louvain communities and Tarjan directed cycles run on the host CPU. |
| **Desktop client** | React + Three.js `WebGPURenderer` (with WebGL2 fallback), 15 feature modules, columnar node table, Explore crossfiltering, 7-section Control Centre, and `RoomMarks` collaboration. |
| **Immersive XR client** | Native Godot 4.8-beta2 + `godot-rust` + OpenXR (`gl_compatibility`, no post-process bloom), Six Places HUD, bare-hand gestures on Quest, enterable 6–66 m spatial volumes, and shared metric room presence. |
| **Wire protocol** | Full-snapshot V5 (`0x05`) envelopes carrying frozen 52-byte V3 records in per-client acknowledged chunks (V4 delta encoding is retired). |

Root VisionClaw application code is licensed under **AGPL-3.0-only** ([LICENSE](../../LICENSE)); extracted crates and submodules carry their own licences.

---

## Where to go next

1. **[Installation](installation.md)** — set up Docker, CUDA, and your corpus configuration.
2. **[Build and Explore Your First Graph](first-graph.md)** — launch the stack and explore the 3D canvas hands-on.
3. **[VisionClaw Visualisation System](../visualisation/README.md)** — full interactive map of desktop & XR visualisation features and VisionFlow diagrams.

---

## See also

- [System Overview](../explanation/system-overview.md) · [Physics & GPU Engine](../explanation/physics-gpu-engine.md) · [Client Architecture](../explanation/client-architecture.md) · [XR Architecture](../explanation/xr-architecture.md)
- [VisionFlow Estate Visualisation Overview (`ET-18`)](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/estate-today/18-visionclaw-visualisation.md)
