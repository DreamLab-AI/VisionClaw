---
title: Explore, Filtering, Sorting & Crossfiltering
description: How to filter, sort, search, and crossfilter VisionClaw graphs using the client-side highlight mask, Explore drawer widgets, interactive Legend, relation dimming, and optional removal gates.
category: how-to
---

# Explore, Filtering, Sorting & Crossfiltering

> [VisionClaw Docs](../../README.md) · [Visualisation System](../../visualisation/README.md) · [How-To Guides](../README.md) · Features

VisionClaw's desktop exploration layer follows an **overview-first, grey-out-by-default** contract ([ADR-2183](../../adr/ADR-2183-interactive-filters-grey-out-through-a-highlight-mask.md), [ADR-2185](../../adr/ADR-2185-linked-timeline-histogram-and-search-widgets-write-the-highlight-mask.md)). Interactive filters keep the whole graph in place for spatial context and dim non-matching nodes through a per-node **highlight mask**, rather than popping nodes out of the layout or interrupting colleagues.

- **Desktop path:** Press `/` (or click **Explore** in the bottom dock) to open the right-hand **Explore** drawer; press `2` for **Explore › Filters** settings; click **Legend** in the dock for legend click-to-filter and relation dimming.
- **XR path:** Open **Show › Colours** for the quality filter (`< 0.4` greyed via Rust `HighlightMask`), **Show › In view** for population toggles, and **Find** (`By name`, `Memory`, `Query`) for search and pattern queries.

---

## How crossfiltering and the highlight mask work

```mermaid
flowchart LR
    subgraph SOURCES["Filter & Emphasis Sources"]
        S1["Explore Search (200 ms debounce)"]
        S2["Timeline Brush (36 bins: last_commit / last_modified)"]
        S3["Histogram Brush (20 bins: any numeric column)"]
        S4["Category Multi-Select (domain, community, type, ...)"]
        S5["GraphLegend Click / Shift-Click & Relation Dimming"]
        S6["nodeFilter Settings (quality, authority, minConnections, minMaturity)"]
        S7["Canvas Selection (node + neighbours)"]
    end

    SOURCES --> MASK["Per-Node highlightMask<br/>SELECTED · HOVERED · SEARCH_HIT · FILTERED_OUT<br/>FOCUS_NEIGHBOUR · PATH · RECEDED"]
    MASK -->|"Default (hideFiltered = false)"| GREY["Grey Out Non-Matching Nodes<br/>greyoutOpacity 0.1, greyoutMix 0.65<br/>Kept as sprites, sink in depth, no labels"]
    MASK -->|"Opt-in (hideFiltered = true)"| HIDE["Hide Filtered Nodes Locally<br/>Explore > Filters > Hide filtered nodes"]
    MASK --> TABLE["Sortable ResultsTable (5 columns)<br/>Virtualised grid + RFC 4180 CSV export"]
    S7 -.->|"Bidirectional crossfilter"| S2
    S7 -.->|"Scopes bar charts (not ResultsTable)"| S3
    S7 -.-> S4
```

---

## Using the Explore drawer (`/` hotkey)

Press `/` to open the right-hand **Explore** tab and jump directly into the search input. The header shows **`lit of eligible`** matching nodes and a **Clear filters (N)** button whenever any filter is active.

### 1. Text search and sortable Results table

- **Search:** Matches across `label`, `tags`, and `definition` (200 ms debounce). Press `ArrowDown` to move focus straight into the results table; press `Esc` to clear.
- **Sortable `ResultsTable`:** A virtualised, keyboard-navigable grid (`↑`/`↓`, `PageUp`/`PageDown`, `Home`/`End`, `Enter` to fly to and select). Click column headers to sort ascending or descending by:
  - **Name** (`label`)
  - **Type** (`type`)
  - **Domain** (`domain`)
  - **Maturity** (`maturity`)
  - **Links** (`degree`, **default descending** so hubs appear at the top)
- **Export CSV:** Downloads the currently filtered rows as an RFC 4180 UTF-8 BOM CSV (`id, label, type, domain, community, links, maturity, quality_score`) with spreadsheet formula-injection neutralisation.
- **Returning from a node:** Clicking a result opens the **Node** tab; click **Back to results** at the top of the drawer to return to your filtered list.

### 2. Linked crossfilter widgets

Every widget below reads the same 25-column (+ derived `degree`) client node table and writes its own clause into `highlightMask`:

- **Timeline widget:** 36-bin brushable bar chart over `last_commit` (or `last_modified`, displaying an explicit *"No time data"* notice if absent). Click, drag, Shift-click, or use keyboard arrows to brush a contiguous time range; press `Esc` or click the single selected bin to clear.
- **Histogram widget:** 20-bin brushable bar chart with a column picker covering every populated numeric column (`centrality`, `anomaly`, `quality_score`, `wikilink_count`, `file_size`, `change_count`, `degree`).
- **Category widget:** Horizontal bar chart over categorical and boolean columns (defaults to `domain`; shows grounded server community names when set to `community`). Click rows to toggle multi-select; starts at 12 rows with **+N more** (+50) and **Show fewer**.
- **Bidirectional canvas selection:** Selecting a node on the 3D canvas scopes the Timeline, Histogram, and Category bars to that node and its neighbours (with a banner in the Explore header), while leaving `ResultsTable` unfiltered by selection so you can keep stepping through matches.

---

## Filtering from the interactive Legend

Click **Legend** in the bottom dock (`GraphLegend`, bottom-right — automatically shifts clear of the right drawer and corner chips):

- **Hover / focus a categorical swatch:** Previews matching nodes on the canvas (`HIGHLIGHT_SEARCH_HIT`).
- **Click a row:** Isolates that category via grey-out (`filter:explore:legend`).
- **Shift-click additional rows:** Multi-selects several categories at once. Lists fold past 5 swatches while keeping active picks pinned and displaying a colour strip.
- **Relations section:** Lists edge types present in the graph (folds past 3). Click any relation type to dim or restore its overview edges (`relationVisibility`) without hiding nodes.

---

## Quality, authority, maturity & connectivity filters (`Explore › Filters`)

Open Settings section `2` (**Explore › Filters**) to configure structured `nodeFilter` rules:

| Setting | Default | Behaviour |
|---|---|---|
| `nodeFilter.enabled` | `false` | Master switch for structured filter predicates |
| `nodeFilter.filterByQuality` / `qualityThreshold` | `true` / `0.4` | Keeps nodes with `quality_score >= threshold` |
| `nodeFilter.filterByAuthority` / `authorityThreshold` | `false` / `0.5` | Keeps nodes with `authority_score >= threshold` |
| `nodeFilter.filterMode` | `'or'` | `'or'` or `'and'` — **only enabled predicates combine** |
| `nodeFilter.minConnections` | `0` | Minimum node degree (links) |
| `nodeFilter.minMaturity` | `'off'` | Minimum maturity stage |
| `nodeFilter.includeLinkedPages` | `false` | When `false`, excludes unauthored `linked_page` stubs (mirrors server scope) |

> [!IMPORTANT]
> **Unscored nodes are neutral:** Nodes without a stored quality or authority score pass the corresponding predicate cleanly — they are **not** assigned a synthetic `0.5` score.

### Grey-out versus removal

Interactive filters grey out non-matching nodes (`greyoutOpacity: 0.1`, `greyoutMix: 0.65`) and drop their labels while keeping spatial structure visible. Two explicit opt-ins remove filtered nodes instead:

1. **Client-side removal (`Explore › Filters › Hide filtered nodes`, `visualisation.graphView.explore.hideFiltered`, default `false`):** Hides any node currently greyed out by any Explore, Legend, or `nodeFilter` rule.
2. **Server-side removal (`nodeFilter.serverRemove`, default `false`, plus `nodeFilter.maxNodes`, default `0` = no cap):** Opts the desktop client into server-side thinning (`src/actors/client_filter.rs`), keeping the highest-quality authored pages first (unscored last), then highest degree.

### Colleague filter safety (`sharedFilterOffer`)

If a colleague updates shared `nodeFilter` settings, VisionClaw does **not** alter your canvas behind your back. A 30-second toast appears (*"A colleague changed the shared filter — Your view has not changed"*) with an **Apply** button if you choose to adopt it.

---

## See also

- **Next guides:** [Visual Encoding, Colour & Clustering](visual-encoding-colour-and-clustering.md) · [Desktop Navigation Guide](../navigation-guide.md) · [Layouts, Forces, Layering & GPU DAG](layout-forces-and-gpu-dag.md)
- **Deep dives:** [Client Architecture](../../explanation/client-architecture.md) · [Control Centre](../../explanation/control-center.md)
- **Visualisation Hub:** [VisionClaw Visualisation System](../../visualisation/README.md)
- **VisionFlow diagrams:** [VC-56 Client Explore Layer](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/56-client-explore-layer.md) · [VC-61 Reasoner & Node Thinning Switches](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/61-reasoner-and-node-thinning-switches.md) · [VC-70 Overview Adaptation, Hulls & Hops](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/diagrams/visionclaw/70-overview-adaptation-hulls-and-hops.md)
