extends "res://addons/gut/test.gd"

# What the others in the room point at, and what this headset says of its own user (ADR-2260).

const RoomMarks := preload("res://scripts/room_marks.gd")
const PersonLook := preload("res://scripts/person_look.gd")
const ADA := "did:nostr:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
const BOB := "did:nostr:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb1234"


class StateSink:
	extends RefCounted
	var said: Array = []

	func set_participant_state(selected: int, held: PackedInt32Array, head: Vector3, has_head: bool) -> void:
		said.append([selected, held, head, has_head])


# Stands in for the VisionClaw connection: every node is a knowledge node.
class KnownNodes:
	extends Node

	func class_of(_id: int) -> int:
		return 0

	func node_position(_id: int) -> Vector3:
		return Vector3.ZERO


# The desktop client's tests read the same file, so a person has one colour everywhere.
func test_a_key_has_the_colour_it_has_on_the_desktop() -> void:
	var looks: Array = JSON.parse_string(FileAccess.get_file_as_string("res://tests/fixtures/person_looks.json"))
	assert_eq(looks.size(), 8)
	for look: Dictionary in looks:
		assert_eq("#" + PersonLook.COLOURS[PersonLook.of_key(look["did"]).x].to_html(false), look["colour"])


func test_each_node_is_marked_once_for_each_person() -> void:
	var marks: Array[Dictionary] = RoomMarks.marks_of([
		{"did": ADA, "name": "Ada", "surface": "desk", "selected": 7.0, "held": [7.0]},
		{"did": BOB, "name": "", "surface": "desk", "selected": 7.0},
		{"did": BOB, "name": "Bob", "surface": "headset"},
	])
	assert_eq(marks.size(), 2)
	assert_eq([marks[0]["node"], marks[0]["held"], marks[0]["name"], marks[0]["slot"]], [7, true, "Ada", 0])
	assert_eq([marks[1]["node"], marks[1]["held"], marks[1]["name"], marks[1]["slot"]], [7, false, "Desk user 1234", 1])
	assert_eq(RoomMarks.marks_of([]).size(), 0)


func test_marks_follow_their_nodes_and_hide_with_them() -> void:
	var room: Node3D = add_child_autofree(RoomMarks.new())
	room.show_people([
		{"did": ADA, "name": "Ada", "surface": "desk", "selected": 7},
		{"did": BOB, "name": "Bob", "surface": "headset", "selected": 8},
	])
	room.follow(func(node: int) -> Array: return [Vector3(1, 2, 3), 0.03] if node == 7 else [])
	var balls: MultiMesh = room.get_node("Balls").multimesh
	assert_eq(balls.visible_instance_count, 2)
	# The balls' own transforms cannot be read back without a renderer; the names share their place.
	assert_true(room._names[0].visible)
	assert_almost_eq(room._names[0].position, Vector3(1, 2.0 + RoomMarks.ball_radius(0.03, 0) + RoomMarks.LIFT_M, 3), Vector3.ONE * 1e-4, "over the node")
	assert_false(room._names[1].visible, "not drawn here")
	room.show_people([])
	assert_eq(balls.visible_instance_count, 0)
	assert_false(room._names[0].visible)


func test_every_name_stands_out_from_its_colour() -> void:
	for colour: Color in PersonLook.COLOURS:
		assert_gt(absf(RoomMarks.ink_on(colour).get_luminance() - colour.get_luminance()), 0.35, colour.to_html())


func test_a_mark_is_wider_than_its_node() -> void:
	for radius: float in [0.002, 0.01, 0.06]:
		assert_gt(RoomMarks.ball_radius(radius, 0), radius)
		assert_gt(RoomMarks.ball_radius(radius, 1), RoomMarks.ball_radius(radius, 0), "two on one node")


func test_a_mark_is_close_enough_to_its_node_to_leave_the_neighbours_in_view() -> void:
	for radius: float in [0.02, 0.06]:
		assert_lte(RoomMarks.ball_radius(radius, 0), radius * 1.25)


func test_two_people_of_one_name_are_told_apart_in_words() -> void:
	var marks: Array[Dictionary] = RoomMarks.marks_of([
		{"did": ADA, "name": "Sam", "surface": "desk", "selected": 7},
		{"did": BOB, "name": "Sam", "surface": "desk", "selected": 7},
	])
	assert_eq([marks[0]["name"], marks[1]["name"]], ["Sam aaaa", "Sam 1234"])
	# One person at a desk and in a headset is not two.
	marks = RoomMarks.marks_of([
		{"did": ADA, "name": "Sam", "surface": "desk", "selected": 7},
		{"did": ADA, "name": "Sam", "surface": "headset", "selected": 8},
	])
	assert_eq([marks[0]["name"], marks[1]["name"]], ["Sam", "Sam"])


func test_names_on_one_node_do_not_cover_each_other() -> void:
	var room: Node3D = add_child_autofree(RoomMarks.new())
	room.show_people([
		{"did": ADA, "name": "Ada", "surface": "desk", "selected": 7},
		{"did": BOB, "name": "Bob", "surface": "desk", "selected": 7},
	])
	room.follow(func(_node: int) -> Array: return [Vector3.ZERO, 0.03])
	var first: Label3D = room._names[0]
	var line: float = (first.font_size + first.outline_size) * first.pixel_size
	assert_gte(room._names[1].position.y - first.position.y, line)


func test_a_node_type_that_is_switched_off_carries_no_mark() -> void:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child_autofree(scene)
	scene._presence_client.close()
	var graph := KnownNodes.new()
	autofree(graph)
	scene._vc_conn = graph
	assert_eq(scene._mark_place(7).size(), 2)
	scene._apply_type_toggle("knowledge:0")
	assert_eq(scene._mark_place(7), [])
	scene._apply_type_toggle("knowledge:1")
	assert_eq(scene._mark_place(7).size(), 2)


# The scene dials a server that is not there, and the refusal, which comes when the other thread
# gets to it, takes every avatar away. Held still, the scene never hears it.
func _hold(scene: Node3D) -> void:
	scene.set_physics_process(false)


func test_the_scene_shows_who_is_at_a_desk_and_forgets_them_with_the_connection() -> void:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child_autofree(scene)
	_hold(scene)
	var hud: Node = scene.hud
	hud._on_connection_status(true)
	scene._presence_client.emit_signal("participants_changed", JSON.stringify([
		{"did": ADA, "name": "Ada", "surface": "desk", "selected": 7},
		{"did": BOB, "name": "Bob", "surface": "headset"},
	]))
	assert_eq(scene._room_marks.marks.size(), 1)
	assert_string_contains(hud.people_line(), "Ada")
	assert_string_contains(hud.people_line(), "Bob, in a headset")
	scene._presence_client.emit_signal("connection_changed", false)
	assert_eq(scene._room_marks.marks.size(), 0)
	assert_false("Ada" in hud.people_line(), hud.people_line())


func test_joining_again_starts_with_nobody() -> void:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child_autofree(scene)
	scene._on_participants_changed(JSON.stringify([{"did": ADA, "name": "Ada", "surface": "desk", "selected": 7}]))
	# A closed loopback port: only what the scene forgets before it dials is in question.
	scene._presence_ws_url = "ws://127.0.0.1:1/ws/presence"
	scene._connect_presence()
	assert_eq(scene._room_marks.marks.size(), 0)
	assert_false("Ada" in scene.hud.people_line())


func test_only_nodes_of_the_knowledge_graph_are_shared() -> void:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child_autofree(scene)
	scene._presence_client.close()
	var sink := StateSink.new()
	scene._presence_client = sink
	scene._sel_conn = &"visionclaw"
	scene._sel_node = 7
	scene._grab_id[0] = 7
	scene._grab_vol[0] = &"knowledge"
	scene._grab_id[1] = 9
	scene._grab_vol[1] = &"codescape"
	scene._share_state(1.0)
	assert_eq(sink.said[-1][0], 7)
	assert_eq(sink.said[-1][1], PackedInt32Array([7]))
	# A code file's id would name some other node of the graph.
	scene._sel_conn = &"codescape"
	scene._share_state(1.0)
	assert_eq(sink.said[-1][0], -1)
	var before: int = sink.said.size()
	scene._share_state(0.001)
	assert_eq(sink.said.size(), before, "a few times a second is enough")
	scene._grab_id[0] = -1
	scene._grab_id[1] = -1


# Where the head is goes out in the graph's own coordinates, whatever size and place this user has
# given the graph.
func test_the_head_is_placed_in_the_graph() -> void:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child_autofree(scene)
	scene._presence_client.close()
	var sink := StateSink.new()
	scene._presence_client = sink
	await get_tree().process_frame
	scene.get_node("XROrigin3D/XRCamera3D").make_current()
	scene._share_state(1.0)
	var said: Array = sink.said[-1]
	assert_true(said[3], "a graph volume is shown")
	var cam: Node3D = scene._find_xr_camera()
	var back: Array = [&"knowledge", &"ontology"].map(func(vid: StringName) -> float:
		return (scene._content_xf(vid) * (said[2] as Vector3)).distance_to(cam.global_position))
	assert_lt(back.min(), 0.01)
