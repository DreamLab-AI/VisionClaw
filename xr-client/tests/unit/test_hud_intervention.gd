extends "res://addons/gut/test.gd"
const HeldPress := preload("res://tests/unit/held_press.gd")

# M2 in-headset intervention affordance tests (PRD-023 WP-9 / COM-18). Exercises
# the case panel, the ambient ACSP indicator, the approve/deny decision intent,
# and the gaze-dwell reticle. The signed decide POST itself is Rust-signed and
# NIP-98-authenticated; its live server acceptance + CANARY-VC-COM18-INTERV fire
# are pending-live-session (no server + no godot binary in this container).


func _make_hud() -> Node3D:
	var packed: PackedScene = load("res://scenes/HUD.tscn")
	var hud: Node3D = packed.instantiate()
	add_child(hud)
	await get_tree().process_frame
	return hud


func test_intervention_panel_hidden_by_default():
	var hud: Node3D = await _make_hud()
	var panel: PanelContainer = hud.get_node("HudViewport/HudControl/InterventionPanel")
	assert_false(panel.visible, "no case → no intervention panel")
	hud.queue_free()
	await get_tree().process_frame


func test_show_case_reveals_panel_with_case_id():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-42", "Merge ontology enrichment for Foo")
	var panel: PanelContainer = hud.get_node("HudViewport/HudControl/InterventionPanel")
	var title: Label = hud.get_node("HudViewport/HudControl/InterventionPanel/IVBox/CaseTitle")
	var summary: Label = hud.get_node("HudViewport/HudControl/InterventionPanel/IVBox/CaseSummary")
	assert_true(panel.visible, "a queued case reveals the panel")
	assert_string_contains(title.text, "your decision")
	assert_string_contains(title.get_meta("hint"), "case-42", "its id is what pointing at it says")
	assert_true(summary.text.contains("Foo"), "panel shows the case summary")
	hud.queue_free()
	await get_tree().process_frame


func test_later_hides_the_card_and_decides_nothing():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-1", "x")
	hud.decisions.put_off()
	var panel: PanelContainer = hud.get_node("HudViewport/HudControl/InterventionPanel")
	assert_false(panel.visible, "clearing a case hides the panel")
	hud.queue_free()
	await get_tree().process_frame


func test_approve_emits_decision_intent():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-7", "approve me")
	watch_signals(hud)
	hud.decisions._submit_decision("approve")
	assert_signal_emitted_with_parameters(hud, "decision_submitted", ["case-7", "approve"])
	hud.queue_free()
	await get_tree().process_frame


func test_deny_emits_reject_intent():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-8", "deny me")
	watch_signals(hud)
	hud.decisions._submit_decision("reject")
	assert_signal_emitted_with_parameters(hud, "decision_submitted", ["case-8", "reject"])
	hud.queue_free()
	await get_tree().process_frame


# A press fires the moment the trigger is pulled (ADR-2033), so a slipped ray must
# not decide a case: the first press arms the button, the second decides.

func _buttons(hud: Node3D) -> Array[Button]:
	var row: Node = hud.get_node("HudViewport/HudControl/InterventionPanel/IVBox/Buttons")
	return [row.get_node("ApproveButton") as Button, row.get_node("DenyButton") as Button]


# Shows a case that has been up long enough to be read.
func _show(hud: Node3D, case_id: String, summary: String) -> void:
	hud.show_case(case_id, summary)
	hud.decisions._card_shown_ms -= hud.decisions.CARD_SETTLE_MS


# Make the armed press old enough to be answered by a deliberate second one.
func _settle(hud: Node3D) -> void:
	HeldPress.of(hud.decisions._confirm).seen()


func test_one_press_on_approve_decides_nothing_and_the_second_decides():
	await _check_two_presses_decide(0, "approve")


func test_one_press_on_deny_decides_nothing_and_the_second_decides():
	await _check_two_presses_decide(1, "reject")


# One watched HUD per test: a GUT without our signal_watcher.gd patch
# (addons/README.md) never returns from a test that watched and freed two.
func _check_two_presses_decide(index: int, outcome: String) -> void:
	var hud: Node3D = await _make_hud()
	var b: Button = _buttons(hud)[index]
	var plain: String = b.text
	_show(hud, "case-20", "x")
	watch_signals(hud)
	b.pressed.emit()
	assert_signal_not_emitted(hud, "decision_submitted", "%s: one press decides nothing" % plain)
	assert_ne(b.text, plain, "%s: the button asks for the second press" % plain)
	_settle(hud)
	b.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "decision_submitted", ["case-20", outcome])
	assert_signal_emit_count(hud, "decision_submitted", 1)
	assert_eq(b.text, plain, "%s: the button is plain again" % plain)
	hud.queue_free()
	await get_tree().process_frame


func test_a_bounce_of_the_trigger_is_not_a_second_press():
	var hud: Node3D = await _make_hud()
	_show(hud, "case-21", "x")
	watch_signals(hud)
	_buttons(hud)[0].pressed.emit()
	_buttons(hud)[0].pressed.emit()
	assert_signal_not_emitted(hud, "decision_submitted", "two presses at once are one press")
	hud.queue_free()
	await get_tree().process_frame


func test_the_other_button_starts_its_own_confirmation():
	var hud: Node3D = await _make_hud()
	_show(hud, "case-22", "x")
	watch_signals(hud)
	var b: Array[Button] = _buttons(hud)
	b[0].pressed.emit()
	_settle(hud)
	b[1].pressed.emit()
	assert_signal_not_emitted(hud, "decision_submitted", "approve then deny decides nothing")
	assert_eq(b[0].text, "Approve", "approve is no longer armed")
	hud.queue_free()
	await get_tree().process_frame


# The case can be swapped under the pointer between the two presses.
func test_another_case_disarms_the_confirmation():
	await _check_a_changed_case_disarms("case-24", "x")


func test_another_summary_disarms_the_confirmation():
	await _check_a_changed_case_disarms("case-23", "another summary")


# One HUD per test, for the reason given at _check_two_presses_decide.
func _check_a_changed_case_disarms(case_id: String, summary: String) -> void:
	var hud: Node3D = await _make_hud()
	_show(hud, "case-23", "x")
	watch_signals(hud)
	_buttons(hud)[0].pressed.emit()
	_settle(hud)
	_show(hud, case_id, summary)
	_buttons(hud)[0].pressed.emit()
	assert_signal_not_emitted(hud, "decision_submitted", "the new content needs its own two presses")
	hud.queue_free()
	await get_tree().process_frame


func test_the_same_case_shown_again_keeps_the_confirmation():
	var hud: Node3D = await _make_hud()
	_show(hud, "case-25", "x")
	watch_signals(hud)
	_buttons(hud)[0].pressed.emit()
	_settle(hud)
	_show(hud, "case-25", "x")
	_buttons(hud)[0].pressed.emit()
	assert_signal_emitted_with_parameters(hud, "decision_submitted", ["case-25", "approve"])
	hud.queue_free()
	await get_tree().process_frame


func test_an_unanswered_confirmation_lapses():
	var hud: Node3D = await _make_hud()
	_show(hud, "case-26", "x")
	watch_signals(hud)
	_buttons(hud)[0].pressed.emit()
	_settle(hud)
	hud.decisions._confirm.timeout.emit()
	assert_eq(_buttons(hud)[0].text, "Approve", "the button is plain again")
	_buttons(hud)[0].pressed.emit()
	assert_signal_not_emitted(hud, "decision_submitted", "a late press starts again")
	hud.queue_free()
	await get_tree().process_frame


func test_decision_without_case_is_a_noop():
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	hud.decisions._submit_decision("approve")  # no case selected
	assert_signal_not_emitted(hud, "decision_submitted", "no case → no decision")
	hud.queue_free()
	await get_tree().process_frame


func test_dwell_reticle_reflects_charge():
	var hud: Node3D = await _make_hud()
	var reticle: Control = hud.get_node("HudViewport/HudControl/DwellReticle")
	assert_false(reticle.visible, "reticle hidden at zero charge")
	hud.set_dwell_charge(0.5)
	assert_true(reticle.visible, "reticle shows while charging")
	assert_almost_eq(reticle._charge, 0.5, 0.001, "reticle mirrors the dwell charge ratio")
	hud.set_dwell_charge(0.0)
	assert_false(reticle.visible, "reticle hides when the charge clears")
	hud.queue_free()
	await get_tree().process_frame


# NIP-46 (owner ruling 2026-12-20): the headset holds only a device key. A
# decision made here asks the human's own paired signer to sign it; the panel
# says so, the request claims no identity and carries only the human's own
# reasoning, and every state the server reports is shown honestly.

func test_panel_says_decisions_are_signed_by_your_own_signer():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-9", "x")
	var notice: Label = hud.get_node("HudViewport/HudControl/InterventionPanel/IVBox/AttributionNotice")
	assert_true(notice.visible, "the signing notice shows with the case")
	assert_eq(notice.text, hud.decisions.HEADSET_DECISION_NOTICE)
	assert_true(notice.text.contains("your own signer"), "says the human's signer signs")
	assert_true(notice.text.contains("never reaches this headset"), "says the key stays on the signer")
	hud.queue_free()
	await get_tree().process_frame


func test_signer_decision_body_claims_no_identity_and_carries_only_the_humans_reasoning():
	var hud: Node3D = await _make_hud()
	assert_eq(hud.decisions.signer_decision_body("approve", ""), {"action": "approve", "reasoning": ""},
		"no pubkey, no template reasoning")
	hud.decisions.set_decision_reasoning("I read the cited notes.")
	assert_eq(hud.decisions._decision_reasoning, "I read the cited notes.")
	hud.queue_free()
	await get_tree().process_frame


func test_reasoning_keyboard_submission_reaches_the_decision_reasoning():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-9", "reason about me")
	hud.decisions.open_reasoning_keyboard()
	assert_true(hud.decisions._keyboard.visible, "the keyboard opens inside the panel")
	for k: String in ["o", "k", "space", "n", "o", "w"]:
		hud.decisions._keyboard.press(k)
	assert_eq(hud.decisions._decision_reasoning, "", "nothing is set until Done")
	hud.decisions._keyboard.press("enter")
	assert_eq(hud.decisions._decision_reasoning, "ok now")
	assert_eq(hud.decisions.signer_decision_body("approve", hud.decisions._decision_reasoning)["reasoning"], "ok now")
	assert_false(hud.decisions._keyboard.visible, "Done closes the keyboard")
	assert_true(hud.decisions._reasoning_label.text.contains("ok now"), "the panel shows the reasoning")
	hud.queue_free()
	await get_tree().process_frame


func test_reasoning_keyboard_cancel_keeps_the_previous_reasoning():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-10", "x")
	hud.decisions.set_decision_reasoning("kept")
	hud.decisions.open_reasoning_keyboard()
	hud.decisions._keyboard.press("backspace")
	hud.decisions._keyboard.press("cancel")
	assert_eq(hud.decisions._decision_reasoning, "kept")
	assert_false(hud.decisions._keyboard.visible)
	hud.queue_free()
	await get_tree().process_frame


func test_reasoning_written_for_one_case_is_not_sent_with_another():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-13", "x")
	hud.decisions.set_decision_reasoning("about thirteen")
	hud.show_case("case-13", "x, amended")
	assert_eq(hud.decisions._decision_reasoning, "about thirteen", "the same case keeps it")
	hud.decisions.open_reasoning_keyboard()
	hud.show_case("case-14", "y")
	assert_eq(hud.decisions._decision_reasoning, "")
	assert_false(hud.decisions._keyboard.visible, "nor does a half-typed one go on")
	assert_true(hud.decisions._reasoning_label.text.contains("No reasoning written"))
	hud.queue_free()
	await get_tree().process_frame


func test_reasoning_label_says_when_none_is_set_and_clears_after_a_decision():
	var hud: Node3D = await _make_hud()
	hud.show_case("case-11", "x")
	assert_true(hud.decisions._reasoning_label.text.contains("No reasoning written"))
	hud.decisions.set_decision_reasoning("because")
	assert_true(hud.decisions._reasoning_label.text.contains("because"))
	hud.decisions._pending_case_id = "case-11"
	hud.decisions._finish_signer_decision(true)
	assert_eq(hud.decisions._decision_reasoning, "", "reasoning is cleared once the decision ends")
	assert_true(hud.decisions._reasoning_label.text.contains("No reasoning written"))
	hud.queue_free()
	await get_tree().process_frame


func test_reasoning_keyboard_does_not_open_without_a_case_and_later_closes_it():
	var hud: Node3D = await _make_hud()
	hud.decisions.open_reasoning_keyboard()
	assert_false(hud.decisions._keyboard.visible, "no case, no keyboard")
	hud.show_case("case-12", "x")
	hud.decisions.open_reasoning_keyboard()
	hud.decisions.put_off()
	assert_false(hud.decisions._keyboard.visible)
	assert_false(hud.decisions._keyboard.visible)
	hud.queue_free()
	await get_tree().process_frame


func test_signer_states_are_shown_honestly():
	var hud: Node3D = await _make_hud()
	var awaiting := '{"state":"awaiting_signer","request_id":"r1"}'
	assert_true(hud.decisions.signer_state_notice(202, awaiting).contains("Awaiting your signer"))
	assert_false(hud.decisions.signer_state_is_final(202, awaiting), "awaiting keeps polling")
	var applied := '{"state":"applied","attributed":true,"approver_label":"human"}'
	assert_true(hud.decisions.signer_state_notice(200, applied).contains("applied"))
	assert_true(hud.decisions.signer_state_is_final(200, applied))
	assert_true(hud.decisions.signer_state_notice(200, '{"state":"refused","code":"decision_signer_not_approver","error":"not on the roster"}').contains("not on the roster"))
	assert_true(hud.decisions.signer_state_notice(200, '{"state":"timed_out"}').contains("stays open"))
	assert_true(hud.decisions.signer_state_notice(403, '{"code":"device_not_paired"}').contains("not paired"))
	assert_true(hud.decisions.signer_state_notice(422, '{"code":"rationale_required"}').contains("rationale"))
	assert_true(hud.decisions.signer_state_is_final(403, ""), "an error ends the request")
	hud.queue_free()
	await get_tree().process_frame


func test_a_pairing_code_is_shown_with_the_device_key():
	var hud: Node3D = await _make_hud()
	var ok := '{"device_pubkey":"ab","device_code":"ABCD2345","expires_in_secs":300}'
	var notice: String = hud.decisions.pairing_code_notice(201, ok)
	assert_true(notice.contains("ABCD-2345"), notice)
	assert_true(notice.contains("5 minutes"), notice)
	assert_true(hud.decisions.pairing_code_notice(401, "").contains("Could not get a pairing code"))
	assert_true(hud.decisions.pairing_code_notice(201, "{}").contains("Could not get a pairing code"))
	hud.queue_free()
	await get_tree().process_frame


# The panel holds more rows than its slot in the scene: a long summary must push it
# up, never push the buttons off the bottom of the HUD.
func test_approve_and_deny_stay_on_the_hud() -> void:
	var hud: Node3D = await _make_hud()
	var screen := Rect2(Vector2.ZERO, Vector2((hud.get_node("HudViewport") as SubViewport).size))
	for summary: String in ["x", "Merge two duplicate concepts, keeping the older page and its links. ".repeat(4)]:
		hud.show_case("case-30", summary)
		await get_tree().process_frame
		await get_tree().process_frame
		for b: Button in _buttons(hud):
			assert_true(screen.encloses(b.get_global_rect()), "%s at %s is inside %s" % [b.name, b.get_global_rect(), screen])
	hud.queue_free()
	await get_tree().process_frame
