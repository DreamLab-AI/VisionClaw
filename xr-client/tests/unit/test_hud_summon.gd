extends "res://addons/gut/test.gd"

# The HUD starts behind the user. A long press on Menu brings it in front; a document or
# an approval gives a cue when it is out of view; nothing moves the panel by itself.

const HudIa := preload("res://scripts/hud_ia.gd")

var _tracker: XRControllerTracker


func before_each() -> void:
	_tracker = XRControllerTracker.new()
	_tracker.name = &"right_hand"
	XRServer.add_tracker(_tracker)
	_tracker.set_pose(&"aim", Transform3D(Basis.IDENTITY, Vector3(0.0, 9.0, 0.0)), Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)


func after_each() -> void:
	XRServer.remove_tracker(_tracker)


func _make_scene() -> Node3D:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	await get_tree().process_frame
	scene.set_physics_process(false)
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.global_transform = Transform3D(Basis(Vector3.UP, 0.7) * Basis(Vector3.RIGHT, -0.5), Vector3(0.3, 1.6, 0.2))
	return scene


func _step(scene: Node3D, sec: float) -> void:
	for i: int in int(ceilf(sec / 0.02)):
		scene._physics_process(0.02)


func _free(scene: Node3D) -> void:
	scene.queue_free()
	await get_tree().process_frame


func test_a_long_press_on_menu_brings_the_panel_in_front() -> void:
	var scene: Node3D = await _make_scene()
	assert_false(scene._hud_in_view(), "it starts out of view")
	var before: Transform3D = scene.hud.global_transform
	_tracker.set_input(&"menu_button", true)
	_step(scene, 0.4)
	assert_eq(scene.hud.global_transform, before, "a short press leaves it alone")
	_step(scene, 0.4)
	var cam: Node3D = scene._find_xr_camera()
	var panel: Node3D = scene.hud.get_node("HudPanel")
	assert_almost_eq(cam.global_position.distance_to(panel.global_position), 1.0, 0.05)
	assert_true(scene._hud_in_view(), "in view and facing the user")
	assert_almost_eq(panel.global_transform.basis.y.normalized().y, 1.0, 1e-3, "upright although the head is tilted")
	assert_false(scene._radial.visible, "the menu the press opened is put away")
	# Still held: it stays where it was put, so it does not follow the head.
	var placed: Transform3D = scene.hud.global_transform
	cam.global_position += Vector3(0.5, 0.0, 0.0)
	_step(scene, 1.0)
	assert_eq(scene.hud.global_transform, placed)
	await _free(scene)


func test_an_approval_out_of_view_gives_a_cue_and_moves_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var before: Transform3D = scene.hud.global_transform
	scene._handle_broker_new_case({"caseId": "c1", "title": "Deploy"})
	assert_true(scene._hud_cue.visible)
	assert_string_contains(scene._hud_cue.text, "approval")
	assert_string_contains(scene._hud_cue.text, "Hold Menu")
	assert_eq(scene.hud.global_transform, before, "the panel does not move by itself")
	scene.summon_hud()
	_step(scene, 0.02)
	assert_false(scene._hud_cue.visible, "gone once the panel is in view")
	scene._cue_hud("again")
	assert_false(scene._hud_cue.visible, "no line when the panel is already in view")
	await _free(scene)


func test_a_line_to_be_read_beside_the_panel_covers_neither_it_nor_the_voice_card() -> void:
	var scene: Node3D = await _make_scene()
	scene.summon_hud()
	scene._say_in_view("One line\nand another")
	var to_panel: Transform3D = (scene.hud.get_node("HudPanel") as Node3D).global_transform.affine_inverse()
	var half_line: float = 0.05
	assert_gt((to_panel * scene._hud_cue.global_position).y - half_line, scene.HUD_QUAD_H * 0.5)
	scene._voice._say("Title", "Words", Color.WHITE)
	_step(scene, 0.02)
	assert_gt((to_panel * scene._hud_cue.global_position).y - half_line, scene.HUD_QUAD_H * 0.5 + scene._voice.card._height_m)
	scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	_step(scene, 0.02)
	assert_almost_eq(scene._hud_cue.position.y, 0.5, 0.001, "high up without the panel")
	await _free(scene)


func test_the_cue_ages_out() -> void:
	var scene: Node3D = await _make_scene()
	scene._cue_hud("Page opened: X")
	assert_true(scene._hud_cue.visible)
	_step(scene, scene.HUD_CUE_SEC + 0.1)
	assert_false(scene._hud_cue.visible)
	await _free(scene)


func test_no_rail_button_reaches_the_page() -> void:
	var hud: Node3D = (load("res://scenes/HUD.tscn") as PackedScene).instantiate()
	add_child_autofree(hud)
	for id: String in HudIa.page_ids():
		hud.show_page(id)
		await get_tree().process_frame
		for b: Button in hud._rail_buttons.values() + hud._tab_buttons.values():
			if b.visible:
				if b in hud._rail_buttons.values():
					assert_lte(b.position.x + b.size.x, float(hud.RAIL_W), "%s: '%s' stays on the rail" % [id, b.text])
				assert_lte(b.get_theme_font("font").get_string_size(b.text, HORIZONTAL_ALIGNMENT_LEFT, -1, b.get_theme_font_size("font_size")).x, b.size.x, "'%s' is not cut" % b.text)


func test_the_help_page_tells_the_truth_about_release_and_lists_the_gestures() -> void:
	var hud: Node3D = (load("res://scenes/HUD.tscn") as PackedScene).instantiate()
	add_child_autofree(hud)
	var text: String = hud.settings_pages.help_text.text
	assert_false(text.contains("Pins the node"), "release rejoins the physics (ADR-2169)")
	for want: String in ["rejoins the physics", "link between boxes", "Move the box", "Resize the box", "Focus that box", "Go to the ring on the floor", "WHAT CAN BE SAID", "Bring this panel"]:
		assert_string_contains(text, want)
