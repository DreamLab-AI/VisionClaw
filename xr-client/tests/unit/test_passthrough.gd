extends "res://addons/gut/test.gd"

# The room behind the graph (ADR-2246): off unless chosen, offered only where the runtime can.

const Passthrough := preload("res://scripts/passthrough.gd")


func _make() -> Node3D:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child_autofree(scene)
	await get_tree().process_frame
	await get_tree().process_frame
	scene.set_physics_process(false)
	return scene


func test_only_an_alpha_blend_runtime_offers_it() -> void:
	assert_false(Passthrough.offers([XRInterface.XR_ENV_BLEND_MODE_OPAQUE]), "SteamVR with a Vive")
	assert_false(Passthrough.offers([]))
	assert_true(Passthrough.offers([XRInterface.XR_ENV_BLEND_MODE_OPAQUE, XRInterface.XR_ENV_BLEND_MODE_ALPHA_BLEND]))
	assert_eq(int(ProjectSettings.get_setting("xr/openxr/environment_blend_mode")), 0, "off at the start")


func test_where_it_is_not_offered_the_switch_is_grey_and_does_nothing() -> void:
	var scene: Node3D = await _make()
	var toggle: Button = scene.hud.settings_pages.room
	assert_true(toggle.disabled)
	assert_eq(toggle.state_text(), "— not on this headset")
	var env: Environment = scene.get_node("WorldEnvironment").environment
	scene.hud.control_pressed.emit("passthrough:1")
	assert_false(scene._room.on)
	assert_eq(env.background_mode, Environment.BG_SKY)
	assert_false(toggle.on)


func test_the_room_replaces_sky_and_floor_and_they_come_back() -> void:
	var scene: Node3D = await _make()
	var space: Node3D = scene.get_node("SpatialEnvironment")
	space.set_visual_comfort(true, false)
	var drawn_floor: Node3D = space.get_node("SpatialFloor")
	var env: Environment = scene.get_node("WorldEnvironment").environment
	var clear: bool = get_viewport().transparent_bg
	assert_true(drawn_floor.visible)
	scene._room.clear_scene(true)
	assert_eq(env.background_mode, Environment.BG_COLOR)
	var veil: MeshInstance3D = scene.get_node("XROrigin3D/XRCamera3D/RoomVeil")
	assert_true(veil.visible)
	assert_lt(veil.get_aabb().size.z * 0.5 * veil.scale.z, (veil.get_parent() as Camera3D).far, "it is not clipped away")
	assert_true(get_viewport().transparent_bg)
	assert_false(drawn_floor.visible)
	space.set_visual_comfort(true, false)
	assert_false(drawn_floor.visible, "a comfort switch does not bring it back")
	var link: ShaderMaterial = space._edge_material
	assert_gt(link.get_shader_parameter("base_alpha"), 0.5, "nor fade the links")
	scene._room.clear_scene(false)
	assert_false(veil.visible)
	assert_eq(env.background_mode, Environment.BG_SKY)
	assert_eq(get_viewport().transparent_bg, clear)
	assert_true(drawn_floor.visible)
	assert_almost_eq(float(link.get_shader_parameter("base_alpha")), 0.16, 1e-6)
	assert_almost_eq(float(link.get_shader_parameter("breathe_depth")), 0.0, 1e-6)
