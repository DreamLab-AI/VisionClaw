extends "res://addons/gut/test.gd"

# The wires between parts that are each tested alone: cut one and a test here fails.

const Refusal := preload("res://scripts/refusal.gd")
const NodeLod := preload("res://scripts/node_lod.gd")
const RoomSize := preload("res://scripts/room_size.gd")


# The room's own refusal says the same thing over it, so it is held back to hear the start's.
class NoRoom:
	extends "res://scripts/graph_scene.gd"
	func _connect_presence() -> void:
		pass


class Linked extends Node:
	func is_connected_now() -> bool:
		return true


class Source extends RefCounted:
	var sort_box := AABB(Vector3(1, 2, 3), Vector3(4, 5, 6))
	var node_radius: float = 0.01
	func update_node_radius(_bounds: Vector3, _factor: float) -> void: pass
	func pack(_c: Vector3, _n: float, _e: float, _g: int, _y: int, _near: float, _edge: float) -> void: pass
	func clear_instances() -> void: pass
	func dropped_edges() -> int: return 0
	func drawn_edges() -> int: return 0


class AllLinked:
	extends "res://scripts/graph_scene.gd"
	var linked: Node = null
	func _conn_for_volume(_vid: StringName) -> Node:
		return linked
	func _update_edge_readout() -> void:
		pass


class Room extends RefCounted:
	var told: Array = []
	func set_participant_state(_sel: int, held: PackedInt32Array, _head: Vector3, _has: bool) -> void:
		told.append(held)
	func close() -> void: pass


class Reach extends RefCounted:
	var metres: float = -1.0
	func set_max_distance(d: float) -> void: metres = d


var _was_env: String = ""
var _was_standalone: bool = false
var _scene: Node3D = null


func before_each() -> void:
	_was_env = OS.get_environment("XR_NOSTR_SECRET")
	_was_standalone = Refusal.standalone
	OS.set_environment("XR_NOSTR_SECRET", "")


func after_each() -> void:
	OS.set_environment("XR_NOSTR_SECRET", _was_env)
	Refusal.standalone = _was_standalone
	Refusal.key_fault = ""
	if _scene != null:
		_scene.queue_free()
		_scene = null
		await get_tree().process_frame


func _make_scene() -> Node3D:
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(_scene)
	await get_tree().process_frame
	return _scene


func test_a_headset_without_a_key_is_told_as_it_starts() -> void:
	Refusal.standalone = true
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	_scene.set_script(NoRoom)
	add_child(_scene)
	await get_tree().process_frame
	var scene: Node3D = _scene
	assert_eq(scene.hud._notice_text, Refusal.NO_KEY)


func test_the_room_is_told_at_once_when_the_headset_comes_off() -> void:
	var scene: Node3D = await _make_scene()
	var room := Room.new()
	scene._presence_client = room
	scene._state_wait = 60.0
	scene._on_worn(false)
	assert_eq(room.told.size(), 1, "not at the next turn of the clock")
	if not room.told.is_empty():
		assert_eq(room.told[0], PackedInt32Array(), "holding nothing")


func test_the_low_cost_switch_takes_the_drawn_halos_off() -> void:
	var scene: Node3D = await _make_scene()
	var env: Node = scene.get_node("SpatialEnvironment")
	env.set_visual_comfort(true, true)
	assert_true(bool(scene.nodes_halo_multi.get_meta(NodeLod.HALOS_OFF, false)))
	env.set_visual_comfort(true, false)
	assert_false(bool(scene.nodes_halo_multi.get_meta(NodeLod.HALOS_OFF, true)))


func test_the_rooms_reach_is_given_to_the_choosing_of_agents() -> void:
	var scene: Node3D = await _make_scene()
	var reach := Reach.new()
	scene._selection = reach
	scene._reach_across_the_room()
	assert_eq(reach.metres, RoomSize.ray_reach(scene._room_corner()))


func test_motion_shows_what_the_server_holds() -> void:
	var scene: Node3D = await _make_scene()
	var parity: Node = scene._parity
	parity.apply_physics_body('{"globalSpeed":1.0,"damping":0.9,"temperature":0.25,"adaptiveSpeed":true}')
	assert_eq(scene._temperature, 0.25)
	assert_eq(scene.hud.layout_pages.motion_value.text, "49%")
	parity.apply_physics_body('{"adaptiveSpeed":false,"damping":0.815}')
	assert_eq(scene.hud.layout_pages.motion_value.text, "50%", "the damping sets the pace now")


func test_rest_when_settled_shows_what_the_server_holds_and_asks_for_the_other() -> void:
	var scene: Node3D = await _make_scene()
	var button: Button = scene.hud.layout_pages.rest
	assert_true(button.on, "on until the server says otherwise")
	scene._parity.apply_physics_body('{"autoPause":{"enabled":true,"pauseOnEquilibrium":false}}')
	assert_false(button.on)
	scene._parity.apply_physics_body('{"repelK":100.0}')
	assert_false(button.on, "an answer without it changes nothing")
	var asked: Array[String] = []
	scene.hud.control_pressed.connect(func(action: String) -> void: asked.append(action))
	button.pressed.emit()
	assert_eq(asked, ["rest_toggle"] as Array[String])


func test_motions_buttons_ask_for_motion() -> void:
	var scene: Node3D = await _make_scene()
	var row: Node = scene.hud.find_child("MotionRow", true, false)
	var asked: Array[String] = []
	scene.hud.control_pressed.connect(func(action: String) -> void: asked.append(action))
	for b: Node in row.find_children("*", "Button", true, false):
		(b as Button).pressed.emit()
	assert_eq(asked, ["motion_minus", "motion_plus"] as Array[String])



func test_the_work_beams_are_sorted_with_the_graph_they_stand_in() -> void:
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	_scene.set_script(AllLinked)
	add_child(_scene)
	await get_tree().process_frame
	_scene.set_physics_process(false)
	_scene.linked = Linked.new()
	_scene.add_child(_scene.linked)
	(_scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	var graph := Source.new()
	_scene._sources = {_scene.OVERLAY_VOLUME: graph}
	_scene._pack_volumes()
	assert_true(_scene.agent_multi.sorting_use_aabb_center)
	assert_eq(_scene.agent_multi.custom_aabb, graph.sort_box)


func test_a_developer_without_a_key_is_told_so_where_the_people_would_be() -> void:
	Refusal.standalone = false
	var scene: Node3D = await _make_scene()
	var pages: RefCounted = scene.hud.room_pages
	scene._nostr_secret_hex = ""
	scene._connect_presence()
	scene.hud._on_connection_status(true)
	assert_string_contains(pages.people.text, "no key of its own")
	assert_string_contains(pages.people.text, "XR_NOSTR_SECRET")
	scene.hud.set_room_barred("")
	assert_string_contains(pages.people.text, "The room does not answer", "with a key, the room is the matter")


# An agent setting off can stand metres outside a small graph's box.
func test_a_beam_is_not_culled_metres_outside_its_graph() -> void:
	var scene: Node3D = await _make_scene()
	scene.set_physics_process(false)
	var sorted_by := AABB(Vector3(1, 2, 3), Vector3(4, 5, 6))
	scene.agent_multi.custom_aabb = sorted_by
	var seen: Array[float] = []
	for size: float in [1.0, 0.25]:
		scene._arrangement.scale = Vector3.ONE * size
		scene._tick_volumes(0.0)
		assert_almost_eq(scene.agent_multi.extra_cull_margin * scene._graph_scale, 3.0, 1e-4, "3 m at any scale")
		seen.append(scene.agent_multi.extra_cull_margin)
	assert_gt(seen[1], seen[0] * 3.0, "and it follows the scale")
	assert_eq(scene.agent_multi.custom_aabb, sorted_by, "the box it is sorted by is left alone")


class Pinned extends RefCounted:
	var asked: int = 0
	func pin_thread_to_l3() -> PackedInt32Array:
		asked += 1
		return PackedInt32Array([2, 3])


# A main thread left to wander between groups of cores drops frames with the graph at rest.
func test_the_scene_keeps_its_main_thread_near_one_cache() -> void:
	var scene: Node3D = NoRoom.new()
	autofree(scene)
	var client := Pinned.new()
	scene._binary_client = client
	scene._stay_near_the_cache()
	assert_eq(client.asked, 1)
	assert_eq(scene._own_cpus, PackedInt32Array([2, 3]))
	scene._binary_client = null
	scene._stay_near_the_cache()
	assert_eq(scene._own_cpus, PackedInt32Array([2, 3]), "without a client nothing is asked")


func test_the_scene_asks_for_it_as_it_starts() -> void:
	var ready: String = FileAccess.get_file_as_string("res://scripts/graph_scene.gd").get_slice("func _ready() -> void:", 1).get_slice("\nfunc ", 0)
	var built: int = ready.find("\t_build_connections()")
	assert_gt(built, -1)
	assert_gt(ready.find("\t_stay_near_the_cache()"), built, "after the client that does it is made")
