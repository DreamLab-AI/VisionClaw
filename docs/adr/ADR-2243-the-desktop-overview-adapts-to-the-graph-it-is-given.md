---
id: ADR-2243
title: The desktop overview adapts to the size and shape of the graph it is given
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: c64d685846d936e1b6c5d0130c9d9e2ea1d52a8a
verified_paths: [client/src/features/graph/overview/edgeDensity.ts, client/src/features/graph/overview/nodePositionTexture.ts, client/src/features/graph/overview/tubeSelect.ts, client/src/rendering/materials/OverviewEdgeMaterial.ts, client/src/features/graph/utils/sceneFitBounds.ts, client/src/features/graph/hooks/useCameraAutoFit.ts]
relates: [ADR-2180, ADR-2181, ADR-2182, ADR-2189]
owner: jjohare
review_trigger: "A real-GPU look at the live graph; a layout whose knowledge body is between 1% and 10% of the graph by intent; a request for a user setting for edge density."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "Vitest unit tests and software-rendered captures of the live corpus (9,909 nodes, 20,000 of 179,996 edges drawn) with fixed positions. Not measured on a real GPU or a live server; no frame timings."
---

# ADR-2243 — The desktop overview adapts to the size and shape of the graph it is given

## Context
On the live corpus the fixed overview alpha covered about nine pixels in ten and hid node colour. Every node was in the ontology body, so ADR-2180's knowledge-body fit framed an empty vertex.

## Decision
1. **Edge alpha follows density.** The overview alpha is scaled so drawn edges cover at most about a third of the area the graph occupies on screen, with a floor. It strengthens with zoom. Only the links of the selected or hovered node come to full strength, as lines and as tubes, and the selected node's tubes are never fainter than 0.6; before, every link of every neighbour came to full strength. While a node is selected the other overview links drop to 0.35 of their alpha and no close-zoom tubes are drawn. Edge Opacity keeps its meaning: at or below the default it scales this; raised to the top of the slider it draws as before. No new setting.
2. **The focus body is the one that holds the graph.** The knowledge body keeps the frame while it holds at least a tenth of the rows; otherwise the ontology body does (amends ADR-2180 D1).
3. **The focus fit frames the points.** It uses the outline of the body's rows (1st to 99th percentile), not their bounding sphere, and reframes once when an overlay arrives, only while the camera is untouched.
4. **Panels and colour.** A visitor who cannot use the memory cloud is shown Explore rather than Memory (amends ADR-2189 §3). Every corpus domain has its own colour on desktop and XR, and its own legend row.

## Consequences
Lines are faint on large graphs, by intent. Nineteen hues cannot all stay apart for every colour-vision type: the added colours do (CIEDE2000 7.5 or more), the nine older ones are unchanged.

## Verification
`npx vitest run` (edgeDensity, sceneFitBounds, RightDrawer, domainColors, columnEncoder); `cargo test --test domain_palette_parity` in `xr-client/rust`.
