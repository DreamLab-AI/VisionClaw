extends GutTest
## The headset's layout buttons read ranges, steps and defaults from the server's table.

const PhysicsFields := preload("res://scripts/physics_fields.gd")
const GraphScene := preload("res://scripts/graph_scene.gd")

const USED: Array[String] = ["repelK", "restLength", "scalingRatio", "dagBiasK", "dagLevelDistance", "planeBiasK", "planeSpacing"]


func test_every_field_a_button_writes_is_in_the_table() -> void:
	for path: String in USED:
		var r: Dictionary = PhysicsFields.row(path)
		assert_false(r.is_empty(), path)
		assert_true(r.has("min") and r.has("max") and r.has("step"), path)
		assert_between(PhysicsFields.default_of(path), float(r["min"]), float(r["max"]), path)


func test_the_copy_is_the_one_the_desktop_reads() -> void:
	var repo: String = ProjectSettings.globalize_path("res://").path_join("..")
	var desktop: String = FileAccess.get_file_as_string(repo.path_join("client/src/features/control-center/registry/physicsFields.json"))
	if desktop.is_empty():
		pending("needs the whole repository beside xr-client")
		return
	assert_eq(FileAccess.get_file_as_string(PhysicsFields.DOC_PATH), desktop)


func test_a_press_moves_one_slider_step_and_stops_at_the_ends() -> void:
	var r: Dictionary = PhysicsFields.row("dagLevelDistance")
	assert_almost_eq(PhysicsFields.stepped("dagLevelDistance", 80.0, 1), 80.0 + float(r["step"]), 0.001)
	assert_almost_eq(PhysicsFields.stepped("dagLevelDistance", float(r["max"]), 1), float(r["max"]), 0.001)
	assert_almost_eq(PhysicsFields.stepped("dagLevelDistance", float(r["min"]), -1), float(r["min"]), 0.001)


func test_a_stored_value_beyond_the_slider_is_not_thrown_back() -> void:
	var step: float = float(PhysicsFields.row("planeSpacing")["step"])
	assert_almost_eq(PhysicsFields.stepped("planeSpacing", 640.0, -1), 640.0 - step, 0.001)
	assert_almost_eq(PhysicsFields.stepped("planeSpacing", 640.0, 1), 640.0, 0.001)


func test_every_layout_mode_of_the_server_has_a_name_on_the_button() -> void:
	var modes: Array[String] = PhysicsFields.layout_modes()
	assert_gt(modes.size(), 0)
	for m: String in modes:
		assert_true(GraphScene.LAYOUT_MODE_LABELS.has(m), m)
	assert_eq(GraphScene.LAYOUT_MODE_LABELS.size(), modes.size())


func test_spread_in_linlog_mode_walks_the_desktop_dial() -> void:
	var up: Dictionary = PhysicsFields.spread_step(PhysicsFields.default_of("scalingRatio"), 1)
	# macros.ts at t = 0.6: 0.01 * 100^0.6 and 0.4 - 0.6 * 0.3
	assert_almost_eq(float(up["scalingRatio"]), 0.1585, 0.0001)
	assert_almost_eq(float(up["centerGravityK"]), 0.22, 0.0001)
	var back: Dictionary = PhysicsFields.spread_step(float(up["scalingRatio"]), -1)
	assert_almost_eq(float(back["scalingRatio"]), 0.1, 0.0002)
	assert_almost_eq(float(PhysicsFields.spread_step(1.0, 1)["scalingRatio"]), 1.0, 0.0001, "the dial's end")
	assert_almost_eq(float(PhysicsFields.spread_step(0.01, -1)["scalingRatio"]), 0.01, 0.0001)
	assert_almost_eq(float(PhysicsFields.spread_step(20.0, 1)["scalingRatio"]), 20.0, 0.01, "stored beyond it: not thrown back")
	assert_lt(float(PhysicsFields.spread_step(20.0, -1)["scalingRatio"]), 20.0)


func test_a_spread_press_writes_what_acts_in_the_mode() -> void:
	for lin_log: bool in [true, false]:
		var scene: SpreadScene = SpreadScene.new()
		scene._lin_log = lin_log
		scene._request_spread(1.2, 1.15)
		var keys: Array = scene.sent.keys()
		keys.sort()
		assert_eq(keys, ["centerGravityK", "scalingRatio"] if lin_log else ["repelK", "restLength"])
		assert_gt(float(scene.sent["scalingRatio" if lin_log else "repelK"]), PhysicsFields.default_of("scalingRatio" if lin_log else "repelK"))
		scene.free()


## The panel shows whole numbers; the buttons go on from the stored one.
func test_a_press_starts_from_the_stored_number_not_the_shown_one() -> void:
	var scene: SpreadScene = SpreadScene.new()
	scene._lin_log = false
	scene._repel_k = 135.26
	scene._rest_length = 221.57
	scene._request_spread(1.2, 1.15)
	assert_almost_eq(float(scene.sent["repelK"]), 162.312, 0.001)
	assert_almost_eq(float(scene.sent["restLength"]), 254.8055, 0.001)
	scene._dag_level_distance = 83.46
	scene._request_shells(1)
	assert_almost_eq(float(scene.sent["dagLevelDistance"]), 93.46, 0.001)
	scene._plane_spacing = 41.37
	scene._request_plane_gap(-1)
	assert_almost_eq(float(scene.sent["planeSpacing"]), 31.37, 0.001)
	# A stored 0 that the layout mode fills: from the 60 that acts and is shown, not from 0.
	scene._dag_level_distance = 0.0
	scene._layout_mode_idx = PhysicsFields.layout_modes().find("radial")
	scene._request_shells(1)
	assert_almost_eq(float(scene.sent["dagLevelDistance"]), 70.0, 0.001)
	scene.free()


class SpreadScene:
	extends "res://scripts/graph_scene.gd"
	var sent: Dictionary = {}

	func _put_physics_body(body: Dictionary) -> bool:
		sent = body
		return true


func test_a_stored_zero_shows_what_acts_in_the_mode() -> void:
	assert_almost_eq(PhysicsFields.acting("dagLevelDistance", 0.0, "radial"), 60.0, 0.001)
	assert_almost_eq(PhysicsFields.acting("dagLevelDistance", 0.0, "forceDirected"), 0.0, 0.001)
	assert_almost_eq(PhysicsFields.acting("dagLevelDistance", 35.0, "radial"), 35.0, 0.001)
