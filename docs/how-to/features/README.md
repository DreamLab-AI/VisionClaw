---
title: Feature Guides
description: Task-oriented guides for VisionClaw's desktop and immersive XR visualisation, exploration, physics, collaboration, ontology, auth, and voice capabilities.
category: how-to
---

# Feature Guides

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

Task-oriented guides for VisionClaw's client and graph features. For the unified overview of the spatial visualisation stack across desktop and XR, start at [VisionClaw Visualisation System](../../visualisation/README.md).

## Visualisation, layout, exploration & collaboration

| Guide | What it covers |
|---|---|
| [Layouts, Forces, Layering & GPU DAG](layout-forces-and-gpu-dag.md) | 8 layout modes, Spheres / Floors / Semantic DAG Levels, LinLog vs Hooke, domain repulsion, semantic forces, Rest When Settled, and layout persistence |
| [Visual Encoding, Colour & Clustering](visual-encoding-colour-and-clustering.md) | Columnar node table (`Colour By` / `Size By`), own-colour glow, auto-Leiden grouping, community core hulls, bridges, grounded labels, and client-side BFS hop distances |
| [Explore, Filtering & Sorting](filtering-nodes.md) | Highlight-mask grey-out, Explore drawer (Search, sortable `ResultsTable`, CSV export, Timeline, Histogram, Category), interactive Legend & relation dimming, `nodeFilter`, colleague filter toast |
| [Interaction, Pinning, Views & Collaboration](interaction-pinning-and-collaboration.md) | Single & dual-node drag-holds vs explicit pins, multiple views on the same spatial data (3-body triangle, XR volumes/portals, splats, Solid Pod saved views, visibility-scoped shares), and desktop + headset shared rooms |
| [Immersive XR Controls](immersive-controls.md) | Godot 4.8-beta2 OpenXR bindings, dual-node grabs vs both-grip manipulation, Quest bare-hand gestures, gesture & two-press guards, Hold-to-Talk, and the Six Places HUD |
| [Command Palette](command-palette.md) | `Ctrl/Cmd+K` fuzzy search over ~244 settings, splats, actions, and custom registration |
| [Pathfinding & Hop Distance](intelligent-pathfinding.md) | Client-side BFS hop distances & shortest paths (`PathLine`), GPU SSSP API, and backend semantic traversal routes |
| [Discovery, Search & Insight Intents](discovery-search.md) | Explore search, Ask-box deterministic insight intents, Memory Explorer semantic search, and `/api/ontology-agent/discover` |
| [Building Graph Queries](natural-language-queries.md) | XR visual triple-pattern query builder (`POST /api/graph/query/pattern`), desktop expansion & SPARQL, and legacy translation routes |
| [Hierarchy Integration (Retired)](hierarchy-integration.md) | Retirement notice pointing to current Ontology browser and `Layout › Hierarchy` controls |
| [Onboarding](onboarding.md) | Welcome tour status (currently disabled) and programmatic hooks |

## Auth, corpus, ontology & voice

| Guide | What it covers |
|---|---|
| [Auth & User Settings](auth-user-settings.md) | Server-side authentication middleware and per-user settings lookup |
| [Nostr Authentication](nostr-auth.md) | NIP-07/NIP-98 browser-extension authentication |
| [Local File Sync Strategy](local-file-sync-strategy.md) | Two-pass parser, visibility classification, and Pod-first graph-commit saga |
| [Ontology Parser](ontology-parser.md) | OWL 2 parsing and vault Markdown conventions |
| [Voice Integration](voice-integration.md) | STT/TTS voice pipeline configuration |
| [Voice Routing](voice-routing.md) | Voice routing architecture and push-to-talk configuration |

## See also

- [VisionClaw Visualisation System](../../visualisation/README.md) · [Desktop Navigation Guide](../navigation-guide.md) · [Quest 3 & Desktop-VR Setup](../xr-quest3-setup.md)
- [Explanation](../../explanation/README.md) · [Reference](../../reference/README.md)
- [VisionFlow Estate Visualisation Overview (`ET-18`)](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/estate-today/18-visionclaw-visualisation.md)
