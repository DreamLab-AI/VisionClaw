---
title: Discovery, Search & Insight Intents
description: How to search, surface themes, bridges, hubs, outliers, and gaps in VisionClaw using the Explore drawer, Ask box insight intents, Memory Explorer, and the ontology discovery API.
category: how-to
---

# Discovery, Search & Insight Intents

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

> [!NOTE]
> The older `/api/discovery/{search,related,gaps,batch}` endpoints described in pre-2026 drafts are **not mounted** in the backend. Use the live discovery surfaces below instead.

---

## 1. Explore drawer search & crossfiltering (Desktop)

Press **`/`** (or click **Explore** in the bottom dock) to search across node `label`, `tags`, and `definition` in real time, sort results in `ResultsTable` (by Name, Type, Domain, Maturity, or Links), crossfilter with the Timeline, Histogram, and Category bars, and export matches to CSV. See [Explore, Filtering & Sorting](filtering-nodes.md).

---

## 2. Deterministic Ask-box insight intents (Desktop)

Click **Ask** in the bottom dock (`CommandInput`) to run six deterministic knowledge-engineer discovery intents directly against your loaded graph:

| What you want to find | Example prompt | What VisionClaw highlights |
|---|---|---|
| **Main themes / communities** | `"what are the main themes?"` | Summarises Leiden communities and highlights themes |
| **Cross-community bridges** | `"show bridges"` / `"what connects X and Y?"` | Highlights bridge nodes spanning community cores ([ADR-2206](../../adr/ADR-2206-community-hulls-show-cores-bridges-and-grounded-labels.md)) |
| **Hierarchy structure** | `"how is X organised?"` | Inspects class/concept hierarchy |
| **Immature notes & gaps** | `"where are the gaps?"` | Surfaces low-maturity or under-linked nodes |
| **Anomalies & outliers** | `"show outliers"` | Surfaces LOF/Z-score anomaly nodes |
| **Hubs** | `"show hubs"` | Surfaces highest-degree connector nodes |

---

## 3. RuVector semantic search in Memory Explorer

Enable the Memory cloud (**Layers (`1`) › Memory cloud**) to open the **Memory** tab in the right-hand drawer (`MemoryExplorerPanel`), which queries the live RuVector sidecar snapshot ([ADR-2133](../../adr/ADR-2133-live-memory-cloud-serves-a-stratified-sidecar-snapshot.md), [ADR-2136](../../adr/ADR-2136-the-memory-cloud-query-response-carries-the-query-point.md)), plots the query point inside the cloud, and compares HNSW/exact agreement. On headsets, open **Find › Memory**.

---

## 4. Ontology class discovery API (`POST /api/ontology-agent/discover`)

For programmatic ontology class discovery and Whelk-backed reasoning checks, use the native read-only ontology agent endpoint `POST /api/ontology-agent/discover` (documented in [MCP Tools Reference](../../reference/mcp-tools.md) and [REST API Reference](../../reference/rest-api.md)).

---

## See also

- [Explore, Filtering & Sorting](filtering-nodes.md) · [Visual Encoding, Colour & Clustering](visual-encoding-colour-and-clustering.md) · [Pathfinding & Hop Distance](intelligent-pathfinding.md)
- [VisionClaw Visualisation System](../../visualisation/README.md)
- **VisionFlow diagrams:** [VC-25 Insight, KPI & NLQ](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/25-insight-kpi-nlq-semantics.md) · [VC-34 Client Features](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/34-client-features.md) · [VC-56 Client Explore Layer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/56-client-explore-layer.md)
