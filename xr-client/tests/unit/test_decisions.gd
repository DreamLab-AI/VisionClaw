extends "res://tests/unit/xr_rig.gd"

# An approval is given by two presses meant for it, made by somebody who can read the card
# (ADR-2033, ADR-2263). The real GraphScene and panel, driven by scripted controllers.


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
