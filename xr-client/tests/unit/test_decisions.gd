extends "res://tests/unit/xr_rig.gd"

# An approval is given by two presses meant for it, made by somebody who can read the card
# (ADR-2033, ADR-2263). The real GraphScene and panel, driven by scripted controllers.


# A case open before the wearer, with its buttons and the decisions submitted.
func _case(scene: Node3D) -> Dictionary:
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).position = Vector3(0.0, 1.6, 0.0)
	scene.summon_hud()
	var decided := []
	scene.hud.decision_submitted.connect(func(id: String, what: String) -> void: decided.append([id, what]))
	var c: Array = await _open_case(scene)
	return {"approve": c[0], "decided": decided}


func _read(scene: Node3D) -> void:
	scene.hud.decisions._card_shown_ms -= scene.hud.decisions.CARD_SETTLE_MS


func _press_on(scene: Node3D, c: Control) -> void:
	_aim_hud(scene, RIGHT, c)
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	_trigger(RIGHT, 0.0)
	_step(scene, 2)


func test_two_deliberate_presses_decide() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	_press_on(scene, c["approve"])
	assert_eq(c["decided"], [], "one press asks")
	scene.hud.decisions._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	_press_on(scene, c["approve"])
	assert_eq(c["decided"], [["case-1", "approve"]])
	await _free(scene)


func test_presses_meant_for_what_was_there_before_the_card_do_not_decide() -> void:
	# Typing on the panel's keyboard, say, when a case opens under the ray.
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	var b: Button = c["approve"]
	for i: int in 4:  # 0.35 s apart, from the moment it opens
		b.pressed.emit()
		scene.hud.decisions._card_shown_ms -= 350
		scene.hud.decisions._confirm_armed_ms -= 350
		if i == 0:
			assert_eq(scene.hud.decisions._confirm_outcome, "", "the first is not even counted")
	for i: int in 4:
		b.pressed.emit()
		scene.hud.decisions._confirm_armed_ms -= 350
	assert_eq(c["decided"], [], "no run of quick presses adds up to a decision")
	await _free(scene)


func test_a_card_uncovered_under_a_pressing_ray_waits_to_be_read() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	for how: String in ["page", "keyboard"]:
		_read(scene)
		if how == "page":
			scene.hud.document_panel.visible = true
			scene.hud._refresh_overlay_shield()
			scene.hud.hide_document()
		else:
			scene.hud.decisions.open_reasoning_keyboard()
			scene.hud.decisions._keyboard.press("cancel")
		c["approve"].pressed.emit()
		assert_eq(scene.hud.decisions._confirm_outcome, "", how)
	await _free(scene)


func test_nobody_approves_what_is_out_of_their_sight() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.rotation.y = PI  # the panel is now behind the wearer
	for i: int in 2:
		_press_on(scene, c["approve"])
		scene.hud.decisions._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	assert_eq(c["decided"], [])
	assert_eq(scene.hud.decisions._confirm_outcome, "", "not even the first press counts")
	cam.rotation.y = 0.0
	_press_on(scene, c["approve"])
	assert_eq(scene.hud.decisions._confirm_outcome, "approve", "before them again, it does")
	scene.hud.decisions._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	cam.rotation.y = PI
	_press_on(scene, c["approve"])
	assert_eq(c["decided"], [], "nor the second, once they have turned away")
	await _free(scene)


func test_nobody_approves_a_card_whose_back_is_to_them() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.global_position = panel.global_position - _hud_normal(scene)
	cam.look_at(panel.global_position, Vector3.UP)
	c["approve"].pressed.emit()
	assert_eq(scene.hud.decisions._confirm_outcome, "", "looked at, but only from behind")
	await _free(scene)


func test_nobody_approves_a_card_the_node_menu_covers() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	# Over the summary, leaving the buttons clear.
	var panel: Node3D = scene.hud.get_node("HudPanel")
	scene._radial.open([{"label": "One", "action": "none"}], panel.global_position + Vector3.UP * 0.3 - panel.global_transform.basis.z * 0.2)
	for i: int in 2:
		_press_on(scene, c["approve"])
		scene.hud.decisions._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	assert_eq(c["decided"], [])
	assert_true(scene._radial.visible, "precondition: the presses missed the menu")
	await get_tree().process_frame
	await get_tree().process_frame
	assert_string_contains(scene.hud.decisions._notice.text, "node menu", "and the card says why")
	assert_true(scene.hud.decisions._notice.is_visible_in_tree())
	await _free(scene)


func test_nobody_approves_while_the_view_is_dark() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	_step(scene, 2)
	assert_true(scene._portals.enter(&"ontology", Vector3(0.0, 1.6, 0.0)))
	assert_true(scene._portals.is_transitioning(), "precondition")
	c["approve"].pressed.emit()
	assert_eq(scene.hud.decisions._confirm_outcome, "")
	await _free(scene)


func test_a_press_that_does_not_count_forgets_the_one_before_it() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	c["approve"].pressed.emit()
	assert_eq(scene.hud.decisions._confirm_outcome, "approve", "precondition")
	scene.hud.decisions._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.rotation.y = PI
	c["approve"].pressed.emit()
	cam.rotation.y = 0.0
	c["approve"].pressed.emit()
	assert_eq(c["decided"], [], "two presses again, once they look back")
	await _free(scene)


func test_a_panel_seen_from_behind_takes_no_press() -> void:
	# Its back is not drawn, so a press there was for something else.
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	var p := _hud_point(scene, c[0])
	_aim(scene, RIGHT, p - _hud_normal(scene) * 0.8, p)
	_step(scene, 2)
	assert_false(scene._ray_on_panel(scene.right_controller))
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	assert_eq(c[1].size(), 0)
	await _free(scene)


func test_a_double_click_is_never_both_presses() -> void:
	var scene: Node3D = await _make_scene()
	assert_gt(scene.hud.CONFIRM_MIN_GAP_MS, int(GraphScene.DOUBLE_CLICK_SEC * 1000.0))
	assert_gt(preload("res://scripts/connection_panel.gd").CONFIRM_MIN_GAP_MS, int(GraphScene.DOUBLE_CLICK_SEC * 1000.0))
	await _free(scene)


# --- Reset layout -----------------------------------------------------------------------

func _shared(scene: Node3D, text: String) -> Button:
	for b: Node in scene.hud.find_children("*", "Button", true, false):
		if (b as Button).text.begins_with(text):
			return b
	return null


func test_quick_presses_on_reset_layout_do_not_add_up() -> void:
	var scene: Node3D = await _make_scene()
	var said := []
	scene.hud.control_pressed.connect(func(a: String) -> void: said.append(a))
	var b := _shared(scene, "Reset layout")
	for i: int in 4:
		b.pressed.emit()
		scene.hud._shared_armed_ms -= 350
	assert_eq(said, [])
	scene.hud._shared_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	b.pressed.emit()
	assert_eq(said, ["reset_layout"], "after a pause it is a second press")
	await _free(scene)


func test_leaving_the_page_forgets_the_first_press() -> void:
	var scene: Node3D = await _make_scene()
	var said := []
	scene.hud.control_pressed.connect(func(a: String) -> void: said.append(a))
	var b := _shared(scene, "Reset layout")
	for how: String in ["page", "case"]:
		b.pressed.emit()
		assert_string_contains(b.text, "Press again")
		if how == "page":
			scene.hud.show_page("shape")
		else:
			scene.hud.show_case("case-9", "x")
		assert_string_starts_with(b.text, "Reset layout", how)
		scene.hud._shared_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	assert_eq(said, [])
	await _free(scene)


func test_the_first_of_two_presses_lapses_by_itself() -> void:
	var scene: Node3D = await _make_scene()
	var b := _shared(scene, "Reset layout")
	b.pressed.emit()
	assert_string_contains(b.text, "Press again")
	await _run_out(scene.hud._shared_timer)
	assert_string_starts_with(b.text, "Reset layout")
	var c: Dictionary = await _case(scene)
	_read(scene)
	c["approve"].pressed.emit()
	assert_eq(scene.hud.decisions._confirm_outcome, "approve")
	await _run_out(scene.hud.decisions._confirm_timer)
	assert_eq(scene.hud.decisions._confirm_outcome, "")
	await _free(scene)


func _run_out(t: Timer) -> void:
	assert_false(t.is_stopped())
	assert_between(t.time_left, 1.0, 6.0)
	t.start(0.01)
	await get_tree().create_timer(0.1).timeout


# -- Agents' results in the forum (ADR-2262, decision 14) --

const RESULT: Dictionary = {"request": "r1", "from": "Mira", "title": "Tidy up", "text": "the garden notes",
		"column": "Review", "result": "https://pod.example/p.md#sha256=0f", "run": "https://pod.example/run/1", "shown": "S1"}


func _list(scene: Node3D, rows: Array, more: Dictionary = {}) -> void:
	var body: Dictionary = {"set_up": true, "results": rows}
	body.merge(more)
	if scene.hud.decisions.results._base == "":
		scene.hud.decisions.results._base = "https://h"
	scene.hud.decisions.results.on_list(true, 200, JSON.stringify(body))


func _with(changes: Dictionary) -> Dictionary:
	var r: Dictionary = RESULT.duplicate()
	r.merge(changes, true)
	return r


# The answer of the server to the decision under way.
func _answer(scene: Node3D, state: Dictionary) -> void:
	scene.hud.decisions._on_decide_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(),
			JSON.stringify(state).to_utf8_buffer())


func test_a_result_waits_in_the_list_and_opens_only_when_asked() -> void:
	var scene: Node3D = await _make_scene()
	var d: Node = scene.hud.decisions
	_list(scene, [RESULT])
	assert_false(d.is_open(), "it does not open by itself")
	assert_eq(d.cases, {"result:r1": "Mira: Tidy up"})
	scene.hud.open_case("result:r1")
	assert_eq(d._title.text, "A result from Mira waits for you")
	for part: String in ["Tidy up", "the garden notes", "Goes to: Review", str(RESULT["result"]), str(RESULT["run"])]:
		assert_string_contains(d._summary.text, part)
	assert_eq(d.cases, {"result:r1": "Mira: Tidy up"}, "the list keeps its short line")
	# A list that could not be read changes nothing; one without it ends it.
	d.results.on_list(false, 0, "")
	_list(scene, [], {"code": "forum_unreachable"})
	assert_true(d.is_open() and d.cases.size() == 1)
	_list(scene, [])
	assert_true(not d.is_open() and d.cases.is_empty())
	await _free(scene)


func test_results_are_asked_for_only_while_the_server_is_connected() -> void:
	var scene: Node3D = await _make_scene()
	var r: Node = scene.hud.decisions.results
	scene.hud._on_connection_status(false)
	r.configure("http://127.0.0.1:9", RefCounted.new())
	assert_true(r._timer.is_stopped(), "it may be a server nobody trusts yet")
	scene.hud._on_connection_status(true)
	assert_false(r._timer.is_stopped())
	scene.hud._on_connection_status(false)
	assert_true(r._timer.is_stopped())
	r.ask()
	assert_eq(r._http.get_http_client_status(), HTTPClient.STATUS_DISCONNECTED, "nor after a decision")
	await _free(scene)


func test_a_result_is_read_but_not_decided_without_encryption() -> void:
	var scene: Node3D = await _make_scene()
	var d: Node = scene.hud.decisions
	await _case(scene)
	for base: String in ["http://192.0.2.7:3001", "https://h"]:
		d.results._base = base
		_list(scene, [RESULT])
		scene.hud.open_case("result:r1")
		assert_string_contains(d._summary.text, "the garden notes")
		assert_eq(d._notice.text.contains("others on the network may read this result"), base.begins_with("http:"), base)
		for button: Button in [d._approve, d._deny]:
			_read(scene)
			button.pressed.emit()
			assert_eq(button.visible, base.begins_with("https:"), base)
			assert_eq(d._confirm_outcome != "", base.begins_with("https:"), base)
		d.put_off()
	await _free(scene)


func test_an_approval_names_what_was_on_the_card() -> void:
	var scene: Node3D = await _make_scene()
	var d: Node = scene.hud.decisions
	d._http_base = "http://h"
	d.results._base = "https://h"
	_list(scene, [RESULT])
	scene.hud.open_case("result:r1")
	d.set_decision_reasoning("reads well")
	# Another list arrives while the card is read.
	_list(scene, [_with({"column": "Publish", "shown": "S2"})])
	assert_eq(d.decision_request("result:r1", "approve"), ["https://h/api/broker/results/r1/signer-decisions",
			{"action": "approve", "reasoning": "reads well", "shown": "S1"}])
	scene.hud.open_case("result:r1")
	assert_eq(d.decision_request("result:r1", "approve")[1]["shown"], "S2")
	assert_string_contains(d._summary.text, "Goes to: Publish")
	assert_eq(d.decision_request("case-1", "reject"), ["http://h/api/broker/cases/case-1/signer-decisions",
			{"action": "reject", "reasoning": "reads well"}], "other cases go where they went")
	await _free(scene)


func test_what_cannot_be_read_in_full_is_not_approved_here() -> void:
	var scene: Node3D = await _make_scene()
	await _case(scene)
	var d: Node = scene.hud.decisions
	d.results._base = "https://h"
	_list(scene, [_with({"text": "all of the notes ".repeat(80)})])
	scene.hud.open_case("result:r1")
	assert_string_contains(d._summary.text, "Too long to read here")
	_read(scene)
	d._approve.pressed.emit()
	assert_eq(d._confirm_outcome, "")
	assert_string_contains(scene.hud._notice_text, "too long to read here")
	d._deny.pressed.emit()
	assert_eq(d._confirm_outcome, "reject", "it can still be denied")
	await _free(scene)


func test_approved_is_said_only_when_the_forum_has_it() -> void:
	var scene: Node3D = await _make_scene()
	var d: Node = scene.hud.decisions
	_list(scene, [RESULT])
	for told: Array in [
			[{"state": "kept", "error": "The forum did not answer."}, true, "Signed, but not in the forum yet"],
			[{"state": "refused", "error": "Your signer declined."}, true, "Refused: Your signer declined."],
			[{"state": "decided_in_forum", "outcome": "rejected"}, false, "already rejected this in the forum"],
			[{"state": "recorded", "outcome": "approved"}, false, "Approved. The forum has your decision."]]:
		_list(scene, [RESULT])
		scene.hud.open_case("result:r1")
		d.set_decision_reasoning("reads well")
		d._pending_case_id = "result:r1"
		d._last_outcome = "approve"
		_answer(scene, told[0])
		var said: String = d.signer_state_notice(200, JSON.stringify(told[0]))
		assert_string_contains(said, told[2])
		assert_eq(d.cases.has("result:r1"), told[1], str(told[0]))
		assert_eq(said.contains("Approved"), told[0]["state"] == "recorded")
		if told[0]["state"] == "kept":
			assert_eq(d._decision_reasoning, "reads well", "so that the same is sent again")
	await _free(scene)


func test_a_decision_signed_before_is_offered_again_as_it_was() -> void:
	# The headset was off meanwhile.
	var scene: Node3D = await _make_scene()
	var d: Node = scene.hud.decisions
	d.results._base = "https://h"
	_list(scene, [_with({"signed": {"action": "reject", "reasoning": "too short"}})])
	scene.hud.open_case("result:r1")
	scene.hud._process(0.0)
	assert_string_contains(d._notice.text, "Press Deny to send the same again")
	assert_eq(d.decision_request("result:r1", "reject")[1]["reasoning"], "too short")
	await _free(scene)


func test_all_of_a_result_that_can_be_approved_is_on_the_panel() -> void:
	var scene: Node3D = await _make_scene()
	await _case(scene)
	var d: Node = scene.hud.decisions
	d.results._base = "https://h"
	var panel: Control = d._panel
	var small: Rect2 = panel.get_global_rect()
	var readable: int = 0
	for words: int in [1, 20, 40, 60, 80, 100, 140, 200]:
		_list(scene, [_with({"text": "compare notes ".repeat(words), "result": "https://pod.example/p.md#sha256=" + "0f".repeat(32)})])
		scene.hud.open_case("result:r1")
		d.set_decision_reasoning("it is right because ".repeat(20))
		for i: int in 3:
			await get_tree().process_frame
		var all: Rect2 = panel.get_parent_control().get_global_rect()
		assert_true(all.encloses(panel.get_global_rect()), "%d words: %s in %s" % [words, panel.get_global_rect(), all])
		assert_eq(d._summary.get_visible_line_count(), d._summary.get_line_count(), "%d words" % words)
		readable += int(d.results.can_be_read("result:r1"))
	assert_between(readable, 1, 7, "some fit and some do not")
	# The longest task that can be spoken, 400 characters, comes back readable.
	var spoken: String = "compare every page about gates with its sources ".repeat(9).left(400)
	_list(scene, [_with({"title": spoken.left(80) + "…", "text": spoken,
			"result": "https://pods.example/atlas/results/violet-gate.md#sha256=" + "0f".repeat(32)})])
	assert_true(d.results.can_be_read("result:r1"), d.results.body("result:r1"))
	scene.hud.show_case("case-1", "approve me")
	for i: int in 3:
		await get_tree().process_frame
	assert_eq(panel.get_global_rect(), small, "another case has its own place again")
	await _free(scene)
