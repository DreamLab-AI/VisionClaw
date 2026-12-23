---
id: ADR-2240
title: Node distance is counted in links, by the viewer's own client
date: 2026-12-23
decision_status: proposed
implementation_status: complete
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2183, ADR-2185, ADR-2238]
owner: jjohare
review_trigger: "The client stops holding every node and link its user may see, or a relation gains a distance of its own."
repo: visionclaw
domain: BASELINE-architecture
evidence_class: source+test
acceptance_boundary: "Client unit tests, and software-rendered screenshots of a synthetic 4,000-node graph. Not seen on a GPU, on the live graph or against a running server."
---

# ADR-2240 — Node distance is counted in links, by the viewer's own client

## Context
No screen offered "how far is this from that, and by what route?". The server routes could answer it, and
the client had an unmounted panel for it. Both add up edge weights, but a weight says how strongly two nodes
are joined, so strongly joined nodes came out furthest apart. The default community colours also hid the
result on ontology nodes.

## Decision
1. Distance is the number of links, followed in either direction. Edge weight is not used.
2. The client works it out over the graph it was sent, which is already limited to what its user may see.
   Nothing is sent, stored or shared with other viewers.
3. Of equally short paths, the one through the least-linked nodes is shown, so a hub is named only when there
   is no other way as short.
4. The node panel offers "Colour by distance from here" and "Find a path from here". Both show only while a
   node is selected, because the panel explains the colours and holds the clear button.
5. A shown path greys everything else through the highlight mask. That grey is not a filter: it hides
   nothing and changes no filter count. Path nodes stand out even where a filter greys them.

## Consequences
- The server's path routes keep their shapes. The desktop client does not call them.
- Paths can cross nodes the user's filters grey out or hide; the panel says so.
- The `sssp` colour scheme stays a stored value. Without a chosen node it colours by type.
- Retired here, to be read at commit `c108c4b97` with `git show c108c4b97:<path>`: the weighted distance store
  with its Dijkstra, Bellman-Ford and result cache (`client/src/features/analytics/store/analyticsStore.ts`),
  its panel (`client/src/features/analytics/components/ShortestPathControls.tsx`), and the unused
  `getNodeColor` in `client/src/features/graph/hooks/useGraphNodeColors.ts`.

## Verification
`client/src/features/graph/paths/__tests__/`: link counts against random graphs, hub avoidance, the panel, the
mask and the drawn line. On a random graph of 9,909 nodes and 179,996 links, distances took up to 70 ms and a
path up to 25 ms.
