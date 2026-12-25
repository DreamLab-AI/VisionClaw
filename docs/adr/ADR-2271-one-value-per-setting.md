---
id: ADR-2271
title: A setting is one stored value, applied as stored, with its range stated once
date: 2026-12-25
decision_status: proposed
implementation_status: partial
activation_status: inactive
supersedes: []
superseded_by: []
verified_commit:
verified_paths: []
owner: jjohare
review_trigger: a new scale, cap or fallback between a stored setting and its effect, or a second place that states a range
repo: visionclaw
evidence_class:
acceptance_boundary:
---

# ADR-2271 — A setting is one stored value, applied as stored, with its range stated once

## Context
ADR-2140 took the scale factors out of the physics forces. The owner asks for the same everywhere
(2026-12-25): no scale or factor in code; the stored setting, its range and default, and every panel
that shows it are adjusted instead. An inventory found the ranges of the physics settings stated in
up to five places that disagreed (server check, a second server schema, desktop panel, headset,
desktop store), defaults typed twice, and visual settings multiplied on their way to the screen.

## Decision
This amends ADR-2140 and extends its first decision to all settings.

1. **Range, step and default are stated once.** For physics that is `physics_fields::PHYSICS_FIELDS`
   (and `semantic_config::FIELDS`). The server's check walks the table; the JSON emitted from it is
   what the desktop panel, the desktop's defaults and the headset read. No other place types them in.
2. **A panel offers all of a bounded range; the server is never made narrower** than what an existing
   document may hold. Where the server never had a bound it still has none, and the slider's range is
   only what is offered. A stored value beyond the slider stays, and a headset press does not throw it
   back.
3. **A log track places the thumb only.** Ranges of several decades (gravity, cooling rate, max force,
   max velocity, scaling ratio) are spread by ratio. The number shown is the number stored.

## Consequences
A new physics number needs one row; tests fail when a panel's copy, the reference page or the client's
defaults depart from it. Widened sliders reach values that were only possible through the API.

## Verification
`cargo test -p visionclaw-domain physics_fields`, `cargo test --lib settings_routes`, the registry's
Vitest suite (`physicsSettings.test.ts`) and `test_physics_fields.gd`.
