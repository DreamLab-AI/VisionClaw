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
relates: [ADR-2110, ADR-2174, ADR-2206, ADR-2260, ADR-2275, ADR-2276, ADR-2278]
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
and published results are mixed. In one study of 20 people, a 3D layout in a headset gave more accurate
path-finding than a 2D layout on a screen, but the screen was faster and better for remembering places. In others,
people asked to judge similarity went mostly by the length of the links. So a layout could suggest similarity
that is not there.

## Decision
1. **The question** is whether a person with VisionClaw makes more valid finds, for the same time, than with
   search and text alone. Finds are judged as in ADR-2276, by someone who does not know the condition.
2. **First study, at a desk, three conditions:** search and tables alone; the same with the graph in its normal
   layout; the same with a decoy: the same picture with the positions swapped at random between nodes, so that
   its outline, clusters and density are identical and mean nothing. All nodes have one size, shape and colour.
   Links are drawn only for the selected node, and are the real ones in both, so nobody is shown a false link.
   Both layouts are held still, without hulls or community names; this isolates position. If the real layout is
   shown to be no better than the decoy, a follow-up arm may test the full picture (hulls, community names,
   domain colours and wider context, ADR-2206) against an equally decorated decoy before the whole graph view is
   called decoration. The decoy may still be told apart, by its longer links, so people are asked at the end
   which they thought was meaningful, and results are given stratified by that answer. The consent form says
   that some views may carry no meaning.
3. **Main measure and passing rule:** valid finds per hour, analysed with a within-subject mixed-effects model
   (participant as a random effect; condition, question set and order as fixed effects). **Always reported with
   it:** false finds per hour, and how sure people were of them (confidence calibration). The layout passes only
   if, against search alone and against the decoy, the lower end of the 95% interval for the gain in valid finds
   per hour exceeds the smallest useful gain, and false finds, confident ones included, stay within a set bound.
   It counts as no better than the decoy only if the whole interval lies below the smallest useful gain.
   Anything between is reported as undecided: a small study that finds no difference has not shown that there is
   none. The outcome against search alone is reported in the same three ways. A rise in false finds beyond the
   bound fails the layout, whatever the gain. If valid finds prove too rare to compare, the measure is correct
   verdicts on a fixed set of candidates with known answers. That choice, the smallest useful gain and the bound
   are fixed before the study.
4. **Each person meets every condition**, in balanced order, with a different matched question set each time.
5. **The headset comes second, collaboration third**, and only if the study before it shows a benefit or leaves
   a stated question. The headset is compared with a desk showing the same layout, so that the device and the
   layout are not confused. Pairs in a shared room (ADR-2260, keeping ADR-2275's blind-verdict-first rule) are
   compared against nominal pairs: two people working apart, whose outputs are pooled as a deduplicated union of
   valid finds and combined false finds per person-hour.
6. **A trial with the owner checks the procedure and is never evidence.** The number of people comes from a pilot
   with several others, or from the smallest useful difference. It is a multiple of six, so that every order of the
   conditions is used equally, and is fixed before the study.
7. **People's data.** Nobody takes part without informed consent, and an ethics review is settled before
   recruiting. The form lists what is recorded (answers, timings, view movements and, in a headset, head
   movements; no voice in the first study), who holds it, for how long, and the date until which it can be
   withdrawn. Records hold a code, not a name, and are kept apart from the graph. Only public pages are used.

## Consequences
- If the real layout is shown to be no better than the decoy, position is presented as navigation, not evidence.
  If the full picture then is no better either, the same goes for the whole graph view.
- Until then, no text in the product or about it says that the graph view or the headset improves discovery.
- The study needs a session recorder, a still layout and its swapped decoy, and question sets. The recorder
  follows the measures of ADR-2110 where they fit. None is built before ADR-2276 has a method worth showing.
- It needs people other than the owner, and time from someone able to judge the finds.

## Verification
Nothing is built. Sources: [Kotlarek et al. 2020](https://arxiv.org/abs/2001.06462) for headset and screen;
[Fabrikant et al. 2004](https://user.geo.uzh.ch/sfabri/pubs/Fabrikant_etal_cagis04.pdf) and its 2014
[3D follow-up](https://people.geog.ucsb.edu/~montello/pubs/3DNetwork.pdf) for link length read as similarity.
