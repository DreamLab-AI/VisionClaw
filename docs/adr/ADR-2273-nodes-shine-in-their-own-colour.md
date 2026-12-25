---
id: ADR-2273
title: Page and ontology nodes shine in their own colour
date: 2026-12-25
decision_status: accepted
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit: 963349ad4c5110f78d421c310a1b63c6bcec6e92
verified_paths: []
relates: [ADR-2182, ADR-2272, ADR-2238]
owner: jjohare
review_trigger: "A colour scheme that is hard to read on a node; three changing how a node material reads emissiveNode; a wish to show quality or age on the node itself."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "Unit tests of the material and pictures of 4,000 made-up nodes on the WebGL2 backend with software rendering. Not seen on a real WebGPU backend, nor on the live graph."
---

# ADR-2273 — Page and ontology nodes shine in their own colour

## Context
- Close up, a node reflects its colour and glows. The glow was a fixed blue for pages and a fixed violet for
  ontology nodes, on a bluish base. It outweighed the colour: with "colour by centrality" every ontology node was
  violet, and in the default view its community could not be told.
- Quality, age and authority dimmed the glow and thinned the node, up to 17 times. No legend or label said so. A colour
  scale is read by its lightness, so this falsified it.
- three ignores `emissiveIntensity` on a material that has an `emissiveNode`. Gem Glow and Gem Pulse, and the glow of
  ontology nodes, moved nothing.
- Transmission, clearcoat, its roughness and iridescence were set only on a physical material, which no node has.

## Decision
1. Page and ontology nodes have a white base and glow in the colour of the instance (`rendering/materials/nodeGlow.ts`,
   one function for both). The strength is the material's `emissiveIntensity`, and nothing else.
2. Nothing but the colour, the selection dimming and the touch of an agent changes how bright one node is against
   another. Quality and authority are shown by their own encodings and filters.
3. Agents keep their green, the red of an error and the pulse of their work: there the colour is the message.
4. The four controls without effect are gone. The index of refraction acts on the edges' tubes alone and is called Edge
   Reflection there, under its old key.

## Consequences
- A Gem Glow or Gem Pulse stored earlier acts for the first time. The defaults (0.375 and 0.1) were kept.
- Pages and ontology nodes need no metadata texture; only agents upload one.
- To mine: the glow by quality, age and authority is `createTslGemMaterial` and `createTslCrystalOrbMaterial` at
  `963349ad4`, with `computeRecency` in `GemNodes.tsx`; the four controls are in `registry/groups/look.ts` there.

## Verification
- `rendering/materials/__tests__/nodeGlow.test.ts`: the glow is made of the node's colour and the panel's strength, with no
  constant in it, on a white base.
- Pictures before and after, by centrality and by community, near and far, and with Gem Glow at 0 and at 1.5: before, the
  two ends look alike; now they differ.
