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
	scene.hud._card_shown_ms -= scene.hud.CARD_SETTLE_MS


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
	scene.hud._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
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
		scene.hud._card_shown_ms -= 350
		scene.hud._confirm_armed_ms -= 350
		if i == 0:
			assert_eq(scene.hud._confirm_outcome, "", "the first is not even counted")
	for i: int in 4:
		b.pressed.emit()
		scene.hud._confirm_armed_ms -= 350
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
			scene.hud.open_reasoning_keyboard()
			scene.hud._on_reasoning_key("cancel")
		c["approve"].pressed.emit()
		assert_eq(scene.hud._confirm_outcome, "", how)
	await _free(scene)


func test_nobody_approves_what_is_out_of_their_sight() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.rotation.y = PI  # the panel is now behind the wearer
	for i: int in 2:
		_press_on(scene, c["approve"])
		scene.hud._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	assert_eq(c["decided"], [])
	assert_eq(scene.hud._confirm_outcome, "", "not even the first press counts")
	cam.rotation.y = 0.0
	_press_on(scene, c["approve"])
	assert_eq(scene.hud._confirm_outcome, "approve", "before them again, it does")
	scene.hud._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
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
	assert_eq(scene.hud._confirm_outcome, "", "looked at, but only from behind")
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
		scene.hud._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	assert_eq(c["decided"], [])
	assert_true(scene._radial.visible, "precondition: the presses missed the menu")
	await get_tree().process_frame
	await get_tree().process_frame
	assert_string_contains(scene.hud.attribution_notice.text, "node menu", "and the card says why")
	assert_true(scene.hud.attribution_notice.is_visible_in_tree())
	await _free(scene)


func test_nobody_approves_while_the_view_is_dark() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	_step(scene, 2)
	assert_true(scene._portals.enter(&"ontology", Vector3(0.0, 1.6, 0.0)))
	assert_true(scene._portals.is_transitioning(), "precondition")
	c["approve"].pressed.emit()
	assert_eq(scene.hud._confirm_outcome, "")
	await _free(scene)


func test_a_press_that_does_not_count_forgets_the_one_before_it() -> void:
	var scene: Node3D = await _make_scene()
	var c: Dictionary = await _case(scene)
	_read(scene)
	c["approve"].pressed.emit()
	assert_eq(scene.hud._confirm_outcome, "approve", "precondition")
	scene.hud._confirm_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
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


# --- Reset Layout and Unpin All ---------------------------------------------------------

func _shared(scene: Node3D, text: String) -> Button:
	for b: Node in scene.hud.find_children("*", "Button", true, false):
		if (b as Button).text.begins_with(text):
			return b
	return null


func test_quick_presses_on_reset_layout_do_not_add_up() -> void:
	var scene: Node3D = await _make_scene()
	var said := []
	scene.hud.control_pressed.connect(func(a: String) -> void: said.append(a))
	var b := _shared(scene, "Reset Layout")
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
	var b := _shared(scene, "Reset Layout")
	for how: String in ["page", "case"]:
		b.pressed.emit()
		assert_string_contains(b.text, "Press again")
		if how == "page":
			scene.hud._show_tab("pins")
		else:
			scene.hud.show_case("case-9", "x")
		assert_string_starts_with(b.text, "Reset Layout", how)
		scene.hud._shared_armed_ms -= scene.hud.CONFIRM_MIN_GAP_MS
	assert_eq(said, [])
	await _free(scene)


func test_the_count_on_unpin_all_is_right_after_the_first_press_lapses() -> void:
	var scene: Node3D = await _make_scene()
	scene.hud.set_control_states(false, false, 3)
	var b: Button = scene.hud._unpin_all_button
	b.pressed.emit()
	scene.hud.set_control_states(false, false, 1)
	assert_string_contains(b.text, "Press again")
	scene.hud._disarm_shared()
	assert_eq(b.text, "Unpin All (1)")
	await _free(scene)


func test_the_first_of_two_presses_lapses_by_itself() -> void:
	var scene: Node3D = await _make_scene()
	var b := _shared(scene, "Reset Layout")
	b.pressed.emit()
	assert_string_contains(b.text, "Press again")
	await _run_out(scene.hud._shared_timer)
	assert_string_starts_with(b.text, "Reset Layout")
	var c: Dictionary = await _case(scene)
	_read(scene)
	c["approve"].pressed.emit()
	assert_eq(scene.hud._confirm_outcome, "approve")
	await _run_out(scene.hud._confirm_timer)
	assert_eq(scene.hud._confirm_outcome, "")
	await _free(scene)


func _run_out(t: Timer) -> void:
	assert_false(t.is_stopped())
	assert_between(t.time_left, 1.0, 6.0)
	t.start(0.01)
	await get_tree().create_timer(0.1).timeout
