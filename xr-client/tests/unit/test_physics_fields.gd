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
