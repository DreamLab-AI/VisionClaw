---
id: ADR-2284
title: Choose edge budgets and hide filtered nodes in Godot
date: 2026-12-30
decision_status: accepted
implementation_status: complete
activation_status: live
supersedes: []
superseded_by: []
verified_commit: 072584cd53103f95303c04e3cdfe9b879315265c
relates: [ADR-2183, ADR-2188, ADR-2189]
owner: jjohare
review_trigger: "A change to edge rendering cost or the supported headset frame budget"
repo: visionclaw
domain: XR-client
evidence_class: source+test+deployment+runtime
acceptance_boundary: "Build e2275216e reached focused OpenXR. A synthetic graph packed all 170 000 edges. Sustained headset frame rate above the default remains unverified."
---

# ADR-2284 — Choose edge budgets and hide filtered nodes in Godot

## Context
The percentage control could request every edge while the renderer stopped at 20 000.
Greying low-scoring pages kept their full drawing cost.

## Decision
Replace the fixed ADR-2188 D2 ceiling with a per-volume choice of 5 000, 10 000,
20 000 (default), 40 000, 80 000 or All. Save desktop and headset choices separately.
Keep the strongest eligible edges first and report omissions against the original total.

Keep greying as the default. Allow explicit local removal of filtered nodes and
their incident edges before ranking. Count drawn nodes across visible volumes.

## Consequences
A larger budget can exceed the baseline triangle target and reduce frame rate.
Hiding is reversible and does not change the server graph. The score threshold
starts at 0.40. Unscored nodes pass the score check. The headset quality preset
also filters linked pages.
