---
id: ADR-2033
title: HUD buttons fire on press, not release
date: 2026-08-31
decision_status: accepted
implementation_status: partial
activation_status: live
supersedes: []
superseded_by: []
verified_commit: b00c28a0d766c8cf46cd00b100dab60ef2dd74a4
owner: jjohare
review_trigger: a controller/runtime whose trigger pull no longer jolts the pointer ray, or a switch to a non-ray HUD interaction model
repo: visionclaw
domain: XR-client
lineage: distils legacy ADR-139 (immersive interaction programme), hardened by live VIVE bring-up (commit ae9c6ac60)
---

# ADR-2033 — HUD buttons fire on press, not release

## Context

The HUD is driven by a laser pointer ray from the VIVE controller. Pulling the
trigger to click jolts the ray 20–30px off target. Godot's `BaseButton` default is
`ACTION_MODE_BUTTON_RELEASE`: the click resolves on release, by which point the ray
has often drifted outside the control, so the press is silently cancelled and the
button appears dead. Discovered and fixed during live on-headset bring-up.

## Decision

Every HUD action button, tab, and type-toggle sets
`BaseButton.ACTION_MODE_BUTTON_PRESS`, overriding Godot's release default. The click
commits on the press edge, before the trigger jolt moves the ray. This forecloses the
release-mode default for all ray-driven HUD controls; any new HUD button must set
press mode.

## Consequences

- HUD clicks register reliably on the VIVE despite trigger jolt.
- Accidental brushes over a control now fire immediately (no release-time cancel as a
  safety net) — acceptable for this HUD, but a real behavioural change.
- The rule is per-control, not global, so a future button that omits the setting
  silently regresses; the constructors `_action_btn`/`_type_toggle_btn` carry it by
  default to contain that risk.
- Governing-doc Invariant 4. See `docs/XR-client.md`.

## Verification

Re-checked at `e0f8cd896`: `xr-client/scripts/hud.gd:252` (tab buttons), `:637`
(`_action_btn`), `:647` (`_type_toggle_btn`) all set
`BaseButton.ACTION_MODE_BUTTON_PRESS`. Landed in commit ae9c6ac60.

## Closeout extension — 2026-09-04

CP-01/06/08. Owner remains jjohare with XR/interaction maintainers. Implementation is partial against the every-control rule: current hud.gd has eleven Button/CheckButton construction sites and three explicit press-mode assignments. Query Execute/Clear, swarm teleport, Join Room, Mute, Reconnect and scroll arrows omit the assignment. Existing helper/tab settings remain implemented; historical live activation is retained.

**Acceptance condition:** Inventory all dynamically and statically created ray-driven controls, establish the intended action mode and verify actual press-to-dispatch behaviour, disabled controls, drag-off, jitter and duplicate actions on the target runtime. Reopen on any control constructor or interaction-model change. See [review](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/rendered-state.md#xr-control-coverage-and-hierarchy-semantics) and [source receipt](https://github.com/DreamLab-AI/VisionFlow/blob/main/docs/estate-review/evidence/xr-decision-probe.json). No missed click or controller behaviour was reproduced.

## Acceptance progress — 2026-09-05

**Implemented — the every-control rule now holds in source.** The closeout counted
eleven `Button`/`CheckButton` construction sites in `hud.gd` against three
press-mode assignments, leaving Query Execute, Query Clear, swarm teleport, Join
Room, Mute, Reconnect and both scroll arrows on Godot's default release mode —
exactly the controls where the trigger jolt cancels a click.

A single helper is now the only place the mode is set:

```gdscript
func _press_fire(b: BaseButton) -> BaseButton:
	b.action_mode = BaseButton.ACTION_MODE_BUTTON_PRESS
	return b
```

All **eleven** sites route through it, wrapping the constructor inline
(`var b := _press_fire(Button.new()) as Button`). The three sites that already
assigned the mode were converted too, so no site sets `action_mode` directly any
more — a rule stated as "every control" cannot be maintained by hand-assignment at
each site, which is how the eight omissions arose. `CheckButton` is covered by the
`BaseButton` parameter type, so the Mute toggle fires on press like the rest.

Verified by inspection of the edited file: `Button.new()`/`CheckButton.new()`
occurrences not wrapped in `_press_fire` = **0**; `action_mode` assignments outside
the helper = **0**.

**Inventory of the eleven sites.** Tab bar; Query Execute; Query Clear; swarm
roster teleport; Join Room; Mute (`CheckButton`); Reconnect; `_action_btn` helper;
`_type_toggle_btn` helper; scroll-up arrow; scroll-down arrow.

**Tests run.** None — Godot is not installed in this environment, so GDScript
cannot be parsed or executed here. Changes were kept syntactically conservative
and self-consistent: one added function, eleven single-line constructor
substitutions, and removal of the now-redundant inline note in `_action_btn` whose
assignment the helper replaced. No control flow, signal connection or layout code
was touched.

**Governed paths changed.** `xr-client/scripts/hud.gd`.

**Open — all runtime verification.** Actual press-to-dispatch behaviour, disabled
controls, drag-off, controller jitter and duplicate-action handling still require
the target runtime and a headset; none was exercised. Implementation moves from
partial to complete **against the source-inventory half** of the rule only; the
behavioural half stays open. The receipt to fill is specified in
`docs/estate-closeout/2026-09-05/xr-export-runtime-revision-matrix.md`
(Column C, "controller input").

## Note — 2026-12-21: the radial menu and the scene-declared buttons

**The rule was right and the code was wrong.** The reason in the Context (the trigger pull moves the ray before the release) applies to any ray-driven button. Six places kept Godot's release default: every item of the node radial menu (`xr-client/scripts/radial_menu.gd`), and Approve, Deny, Close document, Scroll up and Scroll down, which `HUD.tscn` declares and `hud.gd` never set. The inventory of 2026-09-05 counted constructors in `hud.gd` only.

**Changed.** The mode is set in one place, `XRTheme.press_fire`, which the HUD helper and the radial menu call; the five scene buttons carry `action_mode = 0`. Firing on press needed three more changes in the radial menu, because a press now closes it with the trigger still down:
- the press is recorded before it is dispatched, so the menu does not stay latched when it reopens;
- a trigger already held when the menu opens selects nothing until it is released;
- the hand that clicked the menu keeps its claim until the trigger falls below 0.4, so the same pull cannot press the HUD or grab a node behind it.

**Behaviour to know about.** Approve and Deny now act the moment the trigger is pulled, with no chance to slide off and cancel. That is this record's rule; whether a decision should ask for a second press is a separate question for the owner.

**Tests.** `xr-client/rust/tests/ray_button_press_mode.rs` reads every script and scene; `xr-client/tests/unit/test_radial_menu.gd` drives the real menu scene headless. Both failed before the change. **Not tested:** anything on a headset, real trigger jitter, or the claim with tracked controllers. `implementation_status` stays `partial` for that.

## Note — 2026-12-22: Approve and Deny take a second press

**Changed.** A press on Approve or Deny in the headset's case panel no longer decides. It arms that button, which then reads "Press again to approve" (or "to deny"); a second press on the same button submits. The buttons still fire on press, so this record's rule is unchanged: the second press replaces the chance to slide off that firing on press took away.

**When the first press lapses:** after 6 seconds; when the other button is pressed (that button is armed instead); when the case or its summary on the panel changes, or the panel closes; when the reasoning keyboard opens. A second press within 0.4 seconds is ignored, as one trigger bouncing.

**The owner may reverse this.** It was a recommendation of the December review, not ruled on by the owner. To reverse it, let `_on_approve_pressed` and `_on_deny_pressed` in `xr-client/scripts/hud.gd` call `_submit_decision` directly. Either way the human still approves each decision on their own signer (ADR-2233).

**Tests.** `xr-client/tests/unit/test_hud_intervention.gd`, seven tests, headless; all seven failed before the change. **Not tested:** a headset, or whether 6 and 0.4 seconds feel right in the hand.

## Note — 2026-12-23: what counts as a press

**The rule was right, but "press" was not defined.** Each panel compared the trigger with 0.6 while the ray was on it. A trigger held in from elsewhere therefore pressed the button it was swept onto, Approve included, and a trigger resting near 0.6 pressed repeatedly.

**Changed.** A press begins when the trigger passes 0.7 and ends below 0.4, and is tracked per hand whether or not the ray is on a panel. It belongs to whatever it began on until it ends, so a button fires only if the press began on that panel, and at most once per pull. The same press then cannot grab a node or select an agent. A trigger still held after the wand loses tracking is not a new press. The radial menu's guard for a trigger held while it opens is kept.

**Also found.** Approve and Deny were drawn below the edge of the HUD and could not be reached at all; the panel now grows upwards.

**Tests.** `xr-client/tests/unit/test_press_ownership.gd` drives the whole scene with scripted trackers; `test_approve_and_deny_stay_on_the_hud` checks the buttons. Both failed before. **Not tested:** a headset, or whether 0.7 and 0.4 suit a real trigger.

## Note — 2026-12-24: two more buttons take a second press

Reset Layout and Unpin All now arm on the first press and act on the second, as Approve and Deny do, because each changes the graph for everyone and cannot be undone. They still fire on press. See ADR-2263.

**Later the same day.** A second press now counts from 0.6 seconds, not 0.4: a slow double-click passed both. A press before that starts the wait again. Approve and Deny also ignore presses until the card has been up for 0.8 seconds, and while it is out of view or covered.

## Note — 2026-12-24: Unpin All is gone, Later is new (ADR-2270, proposed)

Reset layout, Approve and Deny still take two presses. Unpin All is deleted with the list nothing filled. Later on an approval card takes one, because it only closes the card. Every button of the panel is now made in `hud_widgets.gd` or `hud_keyboard.gd` through `press_fire`; `ray_button_press_mode.rs` knows the button with a state as well.

## Note — 2026-12-25: the second press counts from what was seen

The gap of 0.6 seconds ran from the first press. After a press that made the picture stand still, a second one that nobody had meant could count before the words "Press again" were seen. It now runs from when they have been drawn for three frames. One script, `second_press.gd`, holds the rule for Approve and Deny, the buttons that act for everyone, the connection panel and the node menu, which each had a copy.
