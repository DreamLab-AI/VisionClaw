extends "res://addons/gut/test.gd"

# What is drawn over what where the wearer reads and presses (ADR-2263). A headless run draws
# nothing, so this pins the order and the depth rules; pictures were taken in software GL.

const GraphScene := preload("res://scripts/graph_scene.gd")
const HandInput := preload("res://scripts/hand_input.gd")
const VIEW_CARD_TOP := 24  # the highest priority of a card fixed to the view


func _panel(scene: String, node: String) -> MeshInstance3D:
	var surface: Node3D = (load(scene) as PackedScene).instantiate()
	add_child_autofree(surface)
	return surface.get_node(node)


func _hand_material() -> StandardMaterial3D:
	var hands := HandInput.new()
	add_child_autofree(hands)
	return hands._make_mesh(1).multimesh.mesh.surface_get_material(0)


func test_a_panel_does_not_paint_over_the_hand_or_the_ray_in_front_of_it() -> void:
	var ray: MeshInstance3D = GraphScene.make_aim_ray(5.0)
	for held: Array in [["the hand", _hand_material()], ["the aim ray", ray.material_override]]:
		var mat: StandardMaterial3D = held[1]
		assert_gt(mat.render_priority, VIEW_CARD_TOP, "%s is drawn after every panel" % held[0])
		assert_eq(mat.transparency, BaseMaterial3D.TRANSPARENCY_ALPHA, "%s: priority orders only this pass" % held[0])
		assert_false(mat.no_depth_test, "%s is still hidden by what is nearer" % held[0])
	assert_eq(_hand_material().depth_draw_mode, BaseMaterial3D.DEPTH_DRAW_ALWAYS, "a finger hides the palm behind it")
	ray.free()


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
