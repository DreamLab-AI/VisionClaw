extends "res://addons/gut/test.gd"
const Source := preload("res://scripts/connection_volume_source.gd")
const VolumePicker := preload("res://scripts/volume_picker.gd")

# Node size per volume: from its box and drawn node count, so a dense graph shows
# separate nodes, with one value for drawing, picking and the marks around a node.


class CountingConn:
	extends Node
	var conn_id := &"c"
	var client: RefCounted = null
	var generation := 1
	var n := 0
	func node_ids_for_mask(_m: int) -> PackedInt32Array:
		var out := PackedInt32Array()
		out.resize(n)
		return out


func test_the_radius_follows_box_and_count_between_its_limits() -> void:
	assert_almost_eq(Source.radius_for(Vector3.ONE, 1), 0.03, 1e-6, "a sparse graph keeps the old 3 cm")
	assert_almost_eq(Source.radius_for(Vector3.ONE, 80), 0.03, 1e-3)
	var last := 1.0
	for n: int in [600, 4000, 9604, 20000]:
		var r: float = Source.radius_for(Vector3.ONE, n)
		assert_lt(r, last, "%d nodes: smaller than fewer nodes" % n)
		assert_lt(r * 1.9 * 2.0, 0.8 * pow(float(n), -1.0 / 3.0), "%d: even the largest node is narrower than the mean spacing" % n)
		last = r
	assert_almost_eq(Source.radius_for(Vector3.ONE, 100000000), 0.004, 1e-6, "never below 4 mm")
	assert_almost_eq(Source.radius_for(Vector3(2.0, 1.0, 3.0), 4000), Source.radius_for(Vector3.ONE, 4000), 1e-9, "the shortest side decides")
	assert_almost_eq(Source.radius_for(Vector3.ONE * 2.0, 4000), 2.0 * Source.radius_for(Vector3.ONE, 4000), 1e-6, "a resized box scales it")


func test_the_radius_moves_only_on_a_real_change() -> void:
	var c: CountingConn = autofree(CountingConn.new())
	var src = Source.new(c, 1)
	c.n = 4000
	src.update_node_radius(Vector3.ONE, 1.0)
	var r0: float = src.base_radius
	assert_almost_eq(r0, Source.radius_for(Vector3.ONE, 4000), 1e-9, "the first count sets it")
	for n: int in [4100, 4400, 3700]:
		src.counts = {"impostors": n}
		src.update_node_radius(Vector3.ONE, 1.0)
		assert_eq(src.base_radius, r0, "%d nodes is within 10 %%" % n)
	src.counts = {"impostors": 9000}
	src.update_node_radius(Vector3.ONE, 1.0)
	assert_lt(src.base_radius, r0)
	src.update_node_radius(Vector3.ONE, 2.0)
	assert_almost_eq(src.node_radius, src.base_radius * 2.0, 1e-9, "the HUD factor multiplies it")


# --- picking reads the same radius ------------------------------------------------

class PickClient:
	extends RefCounted
	func get_render_ids_for_slot(_s: int) -> PackedInt32Array: return PackedInt32Array([1])
	func get_render_positions_for_slot(_s: int) -> PackedVector3Array: return PackedVector3Array([Vector3(0.0, 0.0, -0.4)])

class PickSource:
	extends RefCounted
	var conn := CountingConn.new()
	var slot := 0
	var node_radius := 0.0
	func _init() -> void: conn.client = PickClient.new()
	func _notification(what: int) -> void:
		if what == NOTIFICATION_PREDELETE: conn.free()

class PickVolume:
	extends RefCounted
	func world_from_content(p: Vector3) -> Vector3: return p


func test_a_near_sphere_is_hit_anywhere_on_it() -> void:
	var src := PickSource.new()
	var vols := {&"v": PickVolume.new()}
	# 2 cm off the centre at 0.4 m: 2.9 degrees, outside the 1.5 degree cone.
	var dir := Vector3(0.02, 0.0, -0.4)
	assert_eq(VolumePicker.pick(Vector3.ZERO, dir, vols, {&"v": src}), {}, "the cone alone misses")
	src.node_radius = 0.03
	assert_eq(int(VolumePicker.pick(Vector3.ZERO, dir, vols, {&"v": src}).get("node_id", -1)), 1, "the ray is inside the drawn sphere")
	src.node_radius = 0.008
	assert_eq(VolumePicker.pick(Vector3.ZERO, dir, vols, {&"v": src}), {}, "a small node is not hit from beside it")


func test_marks_and_the_grab_tube_scale_with_the_volume() -> void:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	scene._sources[&"ontology"].node_radius = 0.006
	scene._sources[&"knowledge"].node_radius = 0.03
	assert_almost_eq(scene._mark_scale(&"ontology"), 0.2, 1e-6)
	scene._last_targeted_id = 7
	scene._last_targeted_vol = &"knowledge"
	assert_almost_eq(scene.focus_ring_scale(7), 1.0, 1e-6)
	scene._last_targeted_vol = &"ontology"
	assert_almost_eq(scene.focus_ring_scale(7), scene.FOCUS_RING_MIN_SCALE, 1e-6, "small, but still visible")
	scene.queue_free()
	await get_tree().process_frame


# --- community colouring before any run --------------------------------------------

func test_choosing_community_colour_without_communities_says_so() -> void:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	scene._vc_conn.client.set_color_mode(1)
	scene._say_when_no_communities()
	assert_string_contains(scene.hud._notice_text, "none computed, or only one")
	scene.hud.flash_notice("")
	scene._vc_conn.client.set_color_mode(0)
	scene._say_when_no_communities()
	assert_eq(scene.hud._notice_text, "", "only in the Community mode")
	scene.queue_free()
	await get_tree().process_frame
