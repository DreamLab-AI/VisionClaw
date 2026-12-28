---
id: ADR-2277
title: Whether the picture helps people discover is tested against a meaningless layout
date: 2026-12-28
decision_status: proposed
implementation_status: none
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
relates: [ADR-2110, ADR-2174, ADR-2260, ADR-2275, ADR-2276]
owner: jjohare
review_trigger: "A method passes ADR-2276, or the owner agrees to recruit participants."
repo: visionclaw
domain: BASELINE-architecture
evidence_class:
acceptance_boundary:
---

# ADR-2277 — Whether the picture helps people discover is tested against a meaningless layout

## Context
VisionClaw assumes that seeing and walking through the graph helps people understand it. That is untested here,
and published results are mixed. In one study of 20 people, a headset gave more accurate path-finding, while a
flat screen was better for remembering places. In others, people read the length of links as similarity,
whatever the layout meant. So a layout can also create false findings.

## Decision
1. **The question** is whether a person with VisionClaw makes more valid finds, for the same time, than with
   search and text alone. Finds are judged as in ADR-2276, by someone who does not know the condition.
2. **First study, at a desk, three conditions:** search and tables; the graph in its normal layout; the same graph
   with positions swapped between nodes and then held still. The swapped layout looks alike and means nothing.
   Colours and labels are the same in both, and participants are told beforehand that some layouts may carry no
   meaning.
3. **Main measure:** valid finds per hour. **Always reported with it:** false finds, and how sure people were of
   them. A layout that raises both is not an improvement.
4. **Each person meets every condition**, in balanced order, with a different matched question set each time.
5. **The headset comes second, collaboration third**, and only if the study before it shows a benefit or leaves
   a stated question. The headset is compared with a desk showing the same layout, so that the device and the
   layout are not confused. Pairs are compared with two people working apart.
6. **A trial with the owner checks the procedure and is never reported as evidence.** Its spread sets the number
   of people needed, and that number is fixed before the study.
7. **People's data.** Nobody takes part without informed consent. An ethics review is settled before recruiting.
   Records hold a code instead of a name, are kept apart from the graph, and are deleted on request.
   Only public pages are used.

## Consequences
- If the swapped layout does as well, the layout is presented as decoration and navigation, not as evidence.
- Until then, no text in the product or about it says that the graph view or the headset improves discovery.
- The study needs a session recorder, a swapped-layout mode and question sets. The recorder follows the measures
  of ADR-2110 where they fit. None is built before ADR-2276 has a method worth showing.
- It needs people other than the owner, and time from someone able to judge the finds.

## Verification
Nothing is built. Sources: [Kotlarek et al. 2020](https://arxiv.org/abs/2001.06462) for headset and screen;
[Fabrikant et al. 2004](https://user.geo.uzh.ch/sfabri/pubs/Fabrikant_etal_cagis04.pdf) and its
[3D follow-up](https://people.geog.ucsb.edu/~montello/pubs/3DNetwork.pdf) for link length read as similarity.
