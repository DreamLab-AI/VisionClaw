---
id: ADR-2243
title: The desktop overview adapts to the size and shape of the graph it is given
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: f3e9547b71c4db232620aab61488961b007fe5d9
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
1. **Edge alpha follows density.** The overview alpha is scaled so the lit edges cover at most about a third of the area they lie in, body by body, with a floor. It strengthens with zoom. Links greyed by a filter, a selection or the relation legend are not counted with the lit ones; their own opacity is scaled by the density of the whole set. Only the links of the selected or hovered node come to full strength, as lines and as tubes, and the selected node's tubes are never fainter than 0.6. Edge Opacity keeps its meaning: at or below the default it scales this; raised to the top of the slider it draws as before. The one-minute cycle interpolates to a minimum alpha of 0.05 before density scaling. Lines already below that floor keep their opacity. Applying density last preserves the cycle in crowded views. No new setting.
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

## Amended 2026-12-24 (`a53af14d4`, the ring always finds the selection)

Point 2 said the selected node has a ring in front of everything. It had none with glow switched off, nor when it was in a population drawn as gems (ontology or agents beside a larger knowledge body), because the ring rode on the sprite population's glow. The ring is now planned apart from the glow (`haloPlan.ts`): the selected and the hovered node have it in every population and under every `nodes.bloomScope`. `off` still removes every glow. A node no population draws has no ring. Checked by `haloPlan.test.ts` and software-rendered captures; not on a real GPU.

Point 6 also covers the Agents and shared-room panels: they are marked as covering the canvas, so labels and a framed selection stay out from under them.

## Last check

**Checked clause by clause on 2026-12-26 at `2092e3cfe`.** **Every clause in force holds in the source.** 17 clauses hold, 0 differ, 0 cannot be shown from the source, 1 were replaced by later amendments. One reader looked each up in the code and a second tried to refute it. No test was run and no server started for this.

**Holds**

- 1: overview alpha scaled so lit edges cover about a third of their area, body by body, with a floor; strengthens with zoom (`client/src/features/graph/overview/edgeDensity.ts`, `OverviewLayer.tsx:151-160`)
- 1: greyed links are not counted with the lit ones; their opacity is scaled by the density of the whole set (`OverviewLayer.tsx:44-51`, `OverviewEdgeLines.tsx:182`)
- 1: only links of the selected or hovered node reach full strength, as lines and tubes; selected tubes never fainter than 0.6 (`client/src/rendering/materials/OverviewEdgeMaterial.ts:200`, `overview/nodePositionTexture.ts:104`)
- 1: Edge Opacity scales this at or below the default and draws as before at the top of the slider (`overview/edgeDensity.ts`, `client/src/api/settings/defaults.ts:164`)
- 1: the opacity floor applies before density scaling (`overview/edgeStyle.ts:93-103`, `OverviewEdgeMaterial.ts:210`)
- 2: with a selection, every node that is not selected, a neighbour, hovered or a search hit is drawn greyed, unlabelled; not a filter (`state/highlightMask.ts:40`, `overview/highlightVisual.ts`)
- 2 as amended 2026-12-24: selected and hovered nodes have a ring in front of everything, in every population and under every bloomScope (`overview/haloPlan.ts`, `client/src/rendering/materials/OverviewNodeMaterial.ts:135-139`)
- 2: past forty emphasised nodes only the selected one glows (`overview/highlightVisual.ts:29`, `haloPlan.ts:44`)
- 3: camera frames the node and its neighbours (nearest nine tenths of a hub's) in the uncovered canvas, along the view direction, again if panels change within four seconds (`hooks/useGraphSelection.ts:195-229`, `utils/sceneFitBounds.ts:453`)
- 4: the knowledge body keeps the frame while it holds at least a tenth of the rows, otherwise the ontology body (`utils/sceneFitBounds.ts:97`)
- 5: the fit frames all points but strays beyond 1.25 box sizes outside the 5th-95th percentile box, with label room; follows panels and growth for twenty seconds; press, wheel or camera move ends it (`utils/sceneFitBounds.ts`, `hooks/useCameraAutoFit.ts`)
- 6: no label crosses the view edge or lies under a panel, except the selected or hovered node's **But:** nor of a node on a shown path. (`overview/labelBudget.ts:207-214`, `components/InstancedLabels.tsx:653`)
- 6 as extended: the Agents and shared-room panels count as covering the canvas (`client/src/features/control-center/primitives/CornerPanel.tsx:54`, `control-center/agents/AgentOpsSurface.tsx`)
- 7: a visitor who cannot use the memory cloud is shown Explore rather than Memory (`client/src/features/control-center/drawer/RightDrawer.tsx:158-160`)
- 7: every corpus domain has its own colour on desktop and XR (`client/src/features/graph/utils/domainColors.ts:4-24`, `xr-client/rust/src/domain_palette.rs`)
- 7: long legend lists fold behind a button showing the remaining colours and naming them (`client/src/features/graph/explore/GraphLegend.tsx`)
- Consequence: added colours keep CIEDE2000 7.5 or more in normal, protan and deutan; tritan minimum 5.4 (supply chains and finance); robotics and infrastructure 4.5 in deutan (`domainColors.ts`, `colourScience.ts`)

**Read since.** Only what had changed in the cited files was read, not every clause again.

- **`3cf4f3c14`, what a page rests on (read on 2026-12-30).** `useGraphSelection.ts` gains one call, which answers a question asked in the node panel. Framing and greying are untouched. The clauses hold as before.

**Kept from earlier checks.** Each point is as it was written on its day; line numbers, "above" and "at HEAD" are of that commit, and a later line, an amendment or the check above may have settled it.

- **2026-12-23, `a034ffa42`.** Main's shown path (`HIGHLIGHT_PATH`) and this record's receding nodes had both taken bit 5 of the highlight mask; receding now uses bit 6. A node on a shown path is emphasised like a neighbour: it never recedes, keeps its name, and glows even past forty emphasised nodes. It has no ring.
- **2026-12-24, `ba67ad362`.** `useCameraAutoFit.ts`: point 5 gains one case (ADR-2251). When nodes are moved to a later snapshot and the camera is still where the last fit left it, with no press or wheel since, it is framed again and follows for another twenty seconds. A press, the wheel or any other camera move still ends it. Checked by `useCameraAutoFit.test.ts`; the `xr-client` palette parity test was not run again, as no colour changed.
- **2026-12-24, `b00727da4`.** `useGraphSelection.ts`: the selection follows its page when a new graph numbers it differently, without moving the camera; if the page has gone and another has its number, nothing is selected. What a selection looks like and how it is framed are unchanged.
- **2026-12-24, `3ad9e187a`.** `useGraphSelection.ts`: a page that the server no longer gives is deselected, one that a filter may hide stays chosen without its name, and search hits are found again in a new graph. What the overview draws and how it fits is the same.
- **2026-12-25, `9fa6e55b4`.** The overview lines have an opacity of their own (`graphView.overviewEdges.opacity`, 0 to 1), filled from the old curve; the density rule is worked out for its shipped value, as before. The fit reads the cloud's `radiusInGraphs`.
- **2026-12-25, `2175efee9`.** The glow was a fixed blue or violet, dimmed by quality, age and authority; it hid the colour scale. Gem Glow and Gem Pulse act now, four controls without effect are gone, and Gem IOR is called Edge Reflection, since it acts on edges alone (ADR-2273).

**Earlier wording.** This entry replaced 10 sections on 2026-12-26; 7 of them said that they were not checked clause by clause or against the decision. Their full text, with test counts and moved line numbers, is in `git show 82fceb5d2:docs/adr/ADR-2243-the-desktop-overview-adapts-to-the-graph-it-is-given.md`; a pointer elsewhere in this record to a re-verification means that text.
