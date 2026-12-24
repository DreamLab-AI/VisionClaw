extends "res://addons/gut/test.gd"

# What is drawn over what where the wearer reads and presses (ADR-2263). A headless run draws
# nothing, so this pins the order and the depth rules; pictures were taken in software GL.

const GraphScene := preload("res://scripts/graph_scene.gd")
const HeldView := preload("res://scripts/held_view.gd")
const VIEW_CARD_TOP := 24  # the highest priority of a card fixed to the view


func _panel(scene: String, node: String) -> MeshInstance3D:
	var surface: Node3D = (load(scene) as PackedScene).instantiate()
	add_child_autofree(surface)
	return surface.get_node(node)


func test_a_panel_does_not_paint_over_the_hand_or_the_ray_in_front_of_it() -> void:
	var view: MultiMeshInstance3D = autofree(HeldView.new())
	var mat: ShaderMaterial = view.multimesh.mesh.surface_get_material(0)
	assert_gt(mat.render_priority, VIEW_CARD_TOP, "drawn after every panel")
	assert_string_contains(mat.shader.code, "ALPHA = 1.0;", "priority orders only the see-through pass")
	assert_false(mat.shader.code.contains("depth_test_disabled"), "still hidden by what is nearer")
	assert_string_contains(mat.shader.code, "depth_draw_always", "a finger hides the palm behind it")


func test_both_hands_and_both_rays_are_one_draw_call() -> void:
	var view: MultiMeshInstance3D = autofree(HeldView.new())
	assert_eq(view.draw_calls(), 0)
	var bones := PackedFloat32Array()
	bones.resize(HeldView.BONES * 12)
	for hand: int in 2:
		view.show_hand(hand, bones, Color.WHITE)
		view.show_ray(hand, Transform3D(Basis.IDENTITY, Vector3(hand, 1.0, 0.0)), 5.0, Color.CYAN)
	view.flush()
	assert_eq(view.draw_calls(), 1)
	assert_eq(view.multimesh.instance_count, 2 * HeldView.BONES + 2)
	# The ray runs from its hand along -Z.
	var f: PackedFloat32Array = view._rays[1]
	var ray := Transform3D(Vector3(f[0], f[4], f[8]), Vector3(f[1], f[5], f[9]), Vector3(f[2], f[6], f[10]), Vector3(f[3], f[7], f[11]))
	var ends: Array = [ray * Vector3.UP, ray * Vector3.DOWN]
	ends.sort_custom(func(a: Vector3, b: Vector3) -> bool: return a.z > b.z)
	assert_almost_eq(ends[0], Vector3(1.0, 1.0, 0.0), Vector3.ONE * 1e-4)
	assert_almost_eq(ends[1], Vector3(1.0, 1.0, -5.0), Vector3.ONE * 1e-4)
	assert_gt(ray.basis.determinant(), 0.0, "not inside out")
	view.hide_hand(0)
	view.hide_ray(0)
	view.flush()
	assert_eq(view.multimesh.instance_count, HeldView.BONES + 1)


func test_a_panel_leaves_its_depth_so_that_what_is_behind_it_stays_behind() -> void:
	# Skipping the depth test also skips writing depth: without the two passes the far half of
	# the ray, and a hand behind the panel, would be drawn on its face.
	for path: Array in [["res://scenes/HUD.tscn", "HudPanel"], ["res://scenes/RadialMenu.tscn", "MenuPanel"]]:
		var mat: Material = _panel(path[0], path[1]).material_override
		var nearer := false
		var farther := false
		var stamp := mat.next_pass as ShaderMaterial
		while stamp != null:
			assert_eq(stamp.render_priority, mat.render_priority, path[1])
			var mode: String = stamp.shader.code
			assert_string_contains(mode, "depth_draw_always")
			assert_string_contains(mode, "ALPHA = 0.0")
			if mode.contains("depth_test_inverted"):
				farther = true
			else:
				nearer = true
			stamp = stamp.next_pass as ShaderMaterial
		assert_true(nearer and farther, "%s: both where a node is behind it and where one is in front" % path[1])


func test_the_node_menu_is_drawn_over_the_panel_whose_presses_it_takes() -> void:
	var menu := _panel("res://scenes/RadialMenu.tscn", "MenuPanel")
	var panel := _panel("res://scenes/HUD.tscn", "HudPanel")
	assert_eq(menu.material_override.render_priority, panel.material_override.render_priority, "precondition: sorted by depth")
	assert_gt(menu.sorting_offset - panel.sorting_offset, GraphScene.RAY_LENGTH, "over it, however far behind it stands")
