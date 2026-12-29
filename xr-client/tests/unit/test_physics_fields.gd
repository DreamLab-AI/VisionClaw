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


const OWNER: Dictionary = {"scalingRatio": 0.1, "centerGravityK": 0.13, "repelK": 135.26, "restLength": 221.57}


func _pressed(n: Dictionary, lin_log: bool, direction: int, trail: Array = []) -> Dictionary:
	var out: Dictionary = n.duplicate()
	out.merge(PhysicsFields.spread_press(n, lin_log, direction, trail), true)
	return out


# What the server keeps and serves again.
func _kept(n: Dictionary) -> Dictionary:
	var out: Dictionary = {}
	for k: String in n:
		out[k] = PackedFloat32Array([n[k]])[0]
	return out


func test_a_spread_press_and_its_opposite_leave_the_stored_numbers() -> void:
	for lin_log: bool in [true, false]:
		for d: int in [1, -1]:
			var trail: Array = []
			var there: Dictionary = _pressed(OWNER, lin_log, d, trail)
			assert_ne(there, OWNER)
			assert_eq(_pressed(there, lin_log, -d, trail), OWNER)
			# read again from the server after every press
			var n: Dictionary = _kept(OWNER)
			for way: int in [d, d, -d, -d]:
				n = _kept(_pressed(n, lin_log, way, trail))
			assert_eq(n, _kept(OWNER))
			# without the memory (another device) to the sixth figure
			var elsewhere: Dictionary = _pressed(_kept(there), lin_log, -d)
			for k: String in OWNER:
				assert_almost_eq(float(elsewhere[k]) / float(OWNER[k]), 1.0, 1e-6, k)


func test_a_spread_press_starts_from_what_somebody_else_has_stored_since() -> void:
	var trail: Array = []
	var there: Dictionary = _pressed(OWNER, true, 1, trail)
	there["centerGravityK"] = 0.3
	assert_almost_eq(float(_pressed(there, true, -1, trail)["centerGravityK"]), 0.3 * pow(4.0, 0.1), 1e-6)


func test_a_spread_press_is_a_tenth_of_the_desktops_dial() -> void:
	var up: Dictionary = PhysicsFields.spread_press(OWNER, true, 1)
	assert_almost_eq(float(up["scalingRatio"]), 0.1 * pow(100.0, 0.1), 1e-6)
	assert_almost_eq(float(up["centerGravityK"]), 0.13 * pow(0.25, 0.1), 1e-6)
	assert_eq(up.size(), 2, "nothing that does not act in this mode")
	up = PhysicsFields.spread_press(OWNER, false, 1)
	assert_almost_eq(float(up["repelK"]), 135.26 * pow(10.0, 0.1), 1e-3)
	assert_almost_eq(float(up["restLength"]), 221.57 * pow(6.0, 0.1), 1e-3)
	assert_eq(up.size(), 3)


func test_at_an_end_a_spread_press_is_refused_for_all_of_them() -> void:
	var n: Dictionary = OWNER.duplicate()
	n["scalingRatio"] = 0.8
	assert_eq(PhysicsFields.spread_press(n, true, 1), {})
	n["centerGravityK"] = 0.95
	assert_eq(PhysicsFields.spread_press(n, true, -1), {})
	n = OWNER.duplicate()
	n["restLength"] = 390.0
	assert_eq(PhysicsFields.spread_press(n, false, 1), {})
	n = OWNER.duplicate()
	for i: int in 5:
		n = _pressed(n, true, 1)
	assert_almost_eq(float(n["scalingRatio"]), 1.0, 1e-9, "the end itself is reached")
	n["scalingRatio"] = 20.0
	assert_eq(PhysicsFields.spread_press(n, true, 1), {}, "stored beyond it")
	assert_lt(float(PhysicsFields.spread_press(n, true, -1)["scalingRatio"]), 20.0)
	n["repelK"] = 0.0
	assert_eq(PhysicsFields.spread_press(n, false, 1), {}, "0 has no ratio")


func test_the_spread_buttons_write_from_the_stored_numbers() -> void:
	var scene: SpreadScene = SpreadScene.new()
	scene._request_spread(1)
	assert_eq(scene.sent, {}, "nothing read from the server yet")
	scene._center_gravity_k = 0.13
	scene._request_spread(1)
	assert_eq(scene.sent, PhysicsFields.spread_press(OWNER, true, 1))
	scene._on_physics_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(), PackedByteArray())
	scene._request_spread(-1)
	assert_eq(scene.sent, {"scalingRatio": 0.1, "centerGravityK": 0.13})
	scene.sent = {}
	scene._scaling_ratio = 0.9
	scene._request_spread(1)
	assert_eq(scene.sent, {}, "refused at the end")
	scene.free()


func test_a_press_on_spheres_never_weakens_those_of_the_mode() -> void:
	var scene: SpreadScene = SpreadScene.new()
	scene._layout_mode_idx = PhysicsFields.layout_modes().find("radial")
	scene._request_hierarchy_toggle()
	assert_eq(scene.sent, {})
	scene._layout_mode_idx = 0
	scene._request_hierarchy_toggle()
	assert_almost_eq(float(scene.sent["dagBiasK"]), PhysicsFields.on_value("dagBiasK"), 1e-6)
	scene.free()


func test_a_press_on_rest_when_settled_changes_that_one_switch() -> void:
	var scene: SpreadScene = SpreadScene.new()
	scene._on_hud_control("rest_toggle")
	assert_eq(scene.sent, {"autoPause": {"pauseOnEquilibrium": false}})
	assert_true(scene._rest_when_settled, "not before the server has taken it")
	scene._on_physics_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(), PackedByteArray())
	assert_false(scene._rest_when_settled)
	scene._on_hud_control("rest_toggle")
	assert_eq(scene.sent, {"autoPause": {"pauseOnEquilibrium": true}})
	scene.free()


## The panel shows whole numbers; the buttons go on from the stored one.
func test_a_press_starts_from_the_stored_number_not_the_shown_one() -> void:
	var scene: SpreadScene = SpreadScene.new()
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


# ADR-2263: Motion takes one press because pressing back puts exactly what was there.
func _motion_scene(adaptive: bool) -> SpreadScene:
	var scene: SpreadScene = SpreadScene.new()
	scene._adaptive_speed = adaptive
	scene._global_speed = 1.0
	scene._damping = 0.9
	scene._temperature = 0.0
	return scene


func _press_motion(scene: SpreadScene, direction: int) -> Dictionary:
	scene.sent = {}
	scene._request_motion(direction)
	var sent: Dictionary = scene.sent
	scene._on_physics_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(), PackedByteArray())
	return sent


func test_motion_pressed_and_pressed_back_puts_the_very_numbers_back() -> void:
	for adaptive: bool in [true, false]:
		for first: int in [1, -1]:
			var scene := _motion_scene(adaptive)
			var sent := _press_motion(scene, first)
			assert_false(sent.is_empty())
			_press_motion(scene, -first)
			assert_eq([scene._global_speed, scene._damping, scene._temperature], [1.0, 0.9, 0.0],
				"adaptive %s, %+d and back" % [adaptive, first])
			scene.free()


const MOTION_NAMES: Array[String] = ["globalSpeed", "damping", "temperature"]


## The desktop loads the same file (`motionDial.parity.test.ts`).
func test_motion_matches_the_shared_parity_fixture() -> void:
	var path: String = ProjectSettings.globalize_path("res://").path_join("../tests/motion-dial-parity.json")
	var doc: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(path))
	assert_eq(doc["presses"].size(), 8, "the fixture is read")
	for row: Dictionary in doc["presses"]:
		var stored := {}
		for i: int in 3:
			stored[MOTION_NAMES[i]] = float(row["stored"][i])
		var got: Dictionary = PhysicsFields.motion_press(stored, row["adaptive"], int(row["direction"]))
		assert_eq(got.size(), row["writes"].size(), str(row))
		for i: int in row["writes"].size():
			assert_almost_eq(float(got.get(MOTION_NAMES[i], NAN)), float(row["writes"][i]), 1e-6, str(row))
	for row: Dictionary in doc["reads"]:
		var at: float = PhysicsFields.motion_at(row["adaptive"], row["stored"][0], row["stored"][1])
		assert_almost_eq(at, float(row["at"]), 1e-9, str(row))


func test_motion_after_somebody_elses_change_starts_from_their_numbers() -> void:
	var scene := _motion_scene(true)
	_press_motion(scene, 1)
	scene._global_speed = 3.0
	var sent := _press_motion(scene, -1)
	assert_almost_eq(float(sent["globalSpeed"]), 2.805, 1e-9)
	scene.free()


func test_the_motion_buttons_on_the_panel_move_it_each_way() -> void:
	for pair: Array in [["motion_plus", 1.195], ["motion_minus", 0.805]]:
		var scene := _motion_scene(true)
		scene._on_hud_control(pair[0])
		assert_almost_eq(float(scene.sent.get("globalSpeed", NAN)), float(pair[1]), 1e-9, pair[0])
		scene.free()
