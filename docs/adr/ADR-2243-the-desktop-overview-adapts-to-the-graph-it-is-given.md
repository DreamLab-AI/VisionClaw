---
id: ADR-2243
title: The desktop overview adapts to the size and shape of the graph it is given
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 793521f42c44143a85343153ad7c4d1c02988466
verified_paths: [client/src/features/graph/overview/edgeDensity.ts, client/src/features/graph/overview/nodePositionTexture.ts, client/src/features/graph/overview/OverviewNodes.tsx, client/src/features/graph/overview/haloPlan.ts, client/src/features/graph/overview/tubeSelect.ts, client/src/rendering/materials/OverviewEdgeMaterial.ts, client/src/features/graph/utils/sceneFitBounds.ts, client/src/features/graph/hooks/useCameraAutoFit.ts, client/src/features/graph/hooks/useGraphSelection.ts, client/src/features/graph/state/highlightMask.ts]
relates: [ADR-2180, ADR-2181, ADR-2182, ADR-2183, ADR-2184, ADR-2186, ADR-2189]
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
1. **Edge alpha follows density.** The overview alpha is scaled so the lit edges cover at most about a third of the area they lie in, body by body, with a floor. It strengthens with zoom. Links greyed by a filter, a selection or the relation legend are not counted with the lit ones; their own opacity is scaled by the density of the whole set. Only the links of the selected or hovered node come to full strength, as lines and as tubes, and the selected node's tubes are never fainter than 0.6. Edge Opacity keeps its meaning: at or below the default it scales this; raised to the top of the slider it draws as before. The breathe takes no line below alpha 0.05. No new setting.
2. **A selection makes the rest recede.** While a node is selected, every node that is not selected, a neighbour, hovered or a search hit is drawn at the grey-out level, without a label (amends ADR-2183 D3). It is not a filter: counts and "hide filtered" do not change. The selected node has a ring in front of everything. Past forty emphasised nodes only the selected one glows.
3. **A selection is framed with its neighbourhood.** The camera shows the node and its neighbours (the nearest nine tenths of a hub's) in the part of the canvas no panel covers, along the current view direction, and again if the panels change within four seconds.
4. **The focus body is the one that holds the graph.** The knowledge body keeps the frame while it holds at least a tenth of the rows; otherwise the ontology body does (amends ADR-2180 D1).
5. **The focus fit frames the points**, all but strays more than 1.25 box sizes outside the 5th to 95th percentile box, with room for labels. For twenty seconds it follows the panels and a growing graph. A press on the canvas, the wheel, or any other camera move ends that.
6. **Labels that cannot be read are not drawn**: none crosses the edge of the view or lies under a panel, except the selected or hovered node's (amends ADR-2186 D1).
7. **Panels and colour.** A visitor who cannot use the memory cloud is shown Explore rather than Memory (amends ADR-2189 §3). Every corpus domain has its own colour on desktop and XR. Long legend lists fold behind a button that shows the remaining colours and names them (amends ADR-2184 D4).

## Consequences
Lines are faint on large graphs, by intent. Framing a tall layout whole makes its dense core smaller in the first view. The ring is drawn whatever `nodes.bloomScope` says (amended 2026-12-24, below).

Nineteen hues cannot all stay apart for every colour-vision type. In normal, protan and deutan vision the added colours keep CIEDE2000 7.5 or more from every other; in tritan vision the least distance is 5.4 (supply chains and finance). The nine older colours are unchanged, and robotics and infrastructure are 4.5 apart in deutan vision.

## Verification
`npx vitest run` (edgeDensity, litEdges, edgeStyle, highlightMask, sceneFitBounds, useCameraAutoFit, useGraphSelection, labelBudget, GraphLegend, RightDrawer, domainColors); `cargo test --test domain_palette_parity` in `xr-client/rust`.

## Re-verified 2026-12-23 (`a034ffa42`, the revamp branches on main)

Main's shown path (`HIGHLIGHT_PATH`) and this record's receding nodes had both taken bit 5 of the highlight mask; receding now uses bit 6. A node on a shown path is emphasised like a neighbour: it never recedes, keeps its name, and glows even past forty emphasised nodes. It has no ring.

**The decision holds.** Checked by reading the merged tree; the client suite passed (2,490 tests).

## Re-verified 2026-12-24 (`ba67ad362`, positions-only repeats)

`useCameraAutoFit.ts`: point 5 gains one case (ADR-2251). When nodes are moved to a later snapshot and the camera is still where the last fit left it, with no press or wheel since, it is framed again and follows for another twenty seconds. A press, the wheel or any other camera move still ends it. Checked by `useCameraAutoFit.test.ts`; the `xr-client` palette parity test was not run again, as no colour changed.

## Amended 2026-12-24 (`a53af14d4`, the ring always finds the selection)

Point 2 said the selected node has a ring in front of everything. It had none with glow switched off, nor when it was in a population drawn as gems (ontology or agents beside a larger knowledge body), because the ring rode on the sprite population's glow. The ring is now planned apart from the glow (`haloPlan.ts`): the selected and the hovered node have it in every population and under every `nodes.bloomScope`. `off` still removes every glow. A node no population draws has no ring. Checked by `haloPlan.test.ts` and software-rendered captures; not on a real GPU.

Point 6 also covers the Agents and shared-room panels: they are marked as covering the canvas, so labels and a framed selection stay out from under them.

## Re-verified 2026-12-24 (`628f51b63`)

`OverviewNodes.tsx`: the ring and glow are also planned again when the members of a population change at the same count (before, only a new count was seen), and nothing is allocated per frame to find that out. What has a ring or a glow is unchanged. **The decision holds.** Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`b00727da4`, the desktop after a reconnect)

`useGraphSelection.ts`: the selection follows its page when a new graph numbers it differently, without moving the camera; if the page has gone and another has its number, nothing is selected. What a selection looks like and how it is framed are unchanged.

**The decision holds.** Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-24 (`3ad9e187a`, sign-out and withdrawn pages)

`useGraphSelection.ts`: a page that the server no longer gives is deselected, one that a filter may hide stays chosen without its name, and search hits are found again in a new graph. What the overview draws and how it fits is the same.

**The decision holds.** Checked by reading the diff; the client suite passed.

## Re-verified 2026-12-25 (`9fa6e55b4`, one value per setting)

The overview lines have an opacity of their own (`graphView.overviewEdges.opacity`, 0 to 1), filled from the old curve; the density rule is worked out for its shipped value, as before. The fit reads the cloud's `radiusInGraphs`.

**The decision holds.** Checked by reading the diff.

## Re-verified 2026-12-25 (`2175efee9`, feat(client): page and ontology nodes shine in their own colour)

The glow was a fixed blue or violet, dimmed by quality, age and authority; it hid the colour
scale. Gem Glow and Gem Pulse act now, four controls without effect are gone, and Gem IOR is
called Edge Reflection, since it acts on edges alone (ADR-2273).

**The decision holds.**

## Re-verified 2026-12-25 (`3519d59f4`, feat(client): Fit frames what a filter leaves)

While a clause of Explore is active the dock's button reads Fit matches and frames the nodes that pass.

**The decision holds.**

## Re-verified 2026-12-26 (`793521f42`, fix(client): Fit matches frames the rows the Explore panel counts)

From the review of 216e4ed8a: the camera followed a changed filter, a shown path or an all-passing clause
left the button without effect, and the tests did not notice an inverted mask.

**The decision holds.**
