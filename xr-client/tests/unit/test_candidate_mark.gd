extends "res://tests/unit/xr_rig.gd"
const FakeHand := preload("res://tests/fixtures/fake_hand.gd")
const HeldPress := preload("res://tests/unit/held_press.gd")

# The mark of an open question (ADR-2282, point 5) in the real GraphScene: on the nodes that are
# drawn, part of no graph, and at rest unless one of them moves.

var _scene: Node3D
var _mark: MultiMeshInstance3D
var _client: Node


func _start() -> void:
	_scene = await _make_scene()
	_mark = _scene.get_node("CandidateMark")
	_client = _scene.hud.candidates.client
	_seed(_scene)
	_scene._vc_conn.client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": [
		{"id": 5, "label": "Copper Kettle", "metadata_id": "Copper Kettle"},
		{"id": 6, "label": "Moss Teapot", "metadata_id": "Moss Teapot"},
		{"id": 7, "label": "Copper Kettle", "metadata_id": "Copper Kettle"},
	], "edges": []}))
	_step(_scene, 40)


# What the scene's children do in a frame.
func _frame(n: int = 1) -> void:
	for i: int in n:
		_step(_scene)
		if _mark.is_physics_processing():
			_mark._physics_process(0.016)


# Opens the question of the fixture, as if the server had answered.
func _ask() -> void:
	var replies: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(
			ProjectSettings.globalize_path("res://").path_join("../tests/candidate-replies.json")))
	_client.configure("http://127.0.0.1:9", NostrAuth.create("01".repeat(32)))
	_client.set_connected(true)
	_say(replies["list"][0])
	_client.open()
	_say(replies["blind"][0])
	assert_true(_client.question_open())


func _say(reply: Dictionary) -> void:
	# Godot reads every number as a float, and the server writes whole ones without a point.
	var text: String = JSON.stringify(reply).replace(".0,", ",").replace(".0}", "}")
	_client._answered(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(), text.to_utf8_buffer())


# Places of the glyphs of a kind: 0 rings, 1 dots, 2 question marks.
func _glyphs(kind: int) -> Array[Vector3]:
	var out: Array[Vector3] = []
	var b: PackedFloat32Array = _mark.multimesh.buffer
	for i: int in b.size() / 16:
		if int(b[i * 16 + 12]) == kind:
			out.append(Vector3(b[i * 16 + 3], b[i * 16 + 7], b[i * 16 + 11]))
	return out


func test_the_pages_of_the_open_question_are_marked_where_they_are_drawn() -> void:
	await _start()
	assert_false(_mark.visible)
	assert_false(_mark.is_physics_processing(), "without a question it does not run")
	var nodes: PackedInt32Array = _scene._sources[&"knowledge"].content_ids()
	var edges: PackedInt32Array = _scene._vc_conn.client.get_edges()
	_ask()
	_frame()
	assert_true(_mark.visible)
	var rings: Array[Vector3] = _glyphs(0)
	assert_eq(rings.size(), 3, "one page is drawn in two boxes")
	for at: Vector3 in [_scene._content_xf(&"knowledge") * _scene._vc_conn.node_position(5),
			_scene._content_xf(&"knowledge") * _scene._vc_conn.node_position(6),
			_scene._content_xf(&"ontology") * _scene._vc_conn.node_position(7)]:
		assert_true(rings.any(func(r: Vector3) -> bool: return r.distance_to(at) < 0.001), "a ring at %s" % at)
	assert_eq(_glyphs(2).size(), 1)
	for r: Vector3 in rings:
		assert_true(_mark.custom_aabb.has_point(r))
	assert_eq(_scene._sources[&"knowledge"].content_ids(), nodes, "no node came")
	assert_eq(_scene._vc_conn.client.get_edges(), edges, "nor a link")
	assert_eq(_mark.find_children("*", "CollisionObject3D", true, false), [], "nothing to point at")
	_client.close()
	assert_false(_mark.visible)
	assert_false(_mark.is_physics_processing())
	await _free(_scene)


func test_it_is_placed_again_only_when_something_moved() -> void:
	await _start()
	_frame(30)
	assert_eq(_client.times_placed(), 0)
	_ask()
	_frame()
	assert_eq(_client.times_placed(), 1)
	var at: Vector3 = (_scene._volumes[&"knowledge"] as Node3D).position
	_frame(60)
	assert_eq(_client.times_placed(), 1, "sixty frames and nothing to do")
	(_scene._volumes[&"knowledge"] as Node3D).position = at + Vector3(0.0, 0.1, 0.0)
	_frame()
	assert_gt(_client.times_placed(), 1, "the box was carried")
	await _free(_scene)


func test_a_box_that_is_hidden_has_no_mark() -> void:
	await _start()
	_ask()
	_frame()
	_scene._volumes[&"knowledge"].visible_state = false
	_frame()
	assert_eq(_glyphs(0).size(), 1, "the page in the ontology's box")
	assert_eq(_glyphs(2).size(), 0, "and nothing between it and what is not shown")
	assert_eq(_client.marked_words(), "Ringed in the graph: 1 of its 2 pages.")
	assert_string_contains(_scene.hud.candidates.note.text, "1 of its 2 pages")
	await _free(_scene)


func test_it_goes_with_the_connection() -> void:
	await _start()
	_ask()
	_frame()
	_client.set_connected(false)
	assert_false(_mark.visible)
	assert_false(_mark.is_physics_processing())
	await _free(_scene)


# What the room is told and what it says, through the scene (ADR-2282, point 7).
func test_the_room_is_told_through_the_scene_and_its_questions_are_marked() -> void:
	await _start()
	var urn: String = _scene._room_urn
	_scene._on_roster_complete()
	_ask()
	_frame()
	var page: Node = _scene.hud.candidates
	assert_eq(page.room.text, "Show in the room", urn)
	page.room.pressed.emit()
	assert_ne(_client.shown_question(), "")
	_scene._on_presence_connection_changed(false)
	assert_eq(_client.shown_question(), "", "a lost connection takes it back")
	assert_false(page.room.visible)
	_client.close()
	assert_false(_mark.visible)

	_scene._on_roster_complete()
	var replies: Dictionary = JSON.parse_string(FileAccess.get_file_as_string(
			ProjectSettings.globalize_path("res://").path_join("../tests/candidate-replies.json")))
	var theirs: Dictionary = replies["blind"][0]
	_scene._on_participants_changed(JSON.stringify([{"did": "did:nostr:" + "b".repeat(64),
			"name": "Ben", "surface": "desk", "candidate": theirs["id"]}]))
	_client._ask_for_theirs()
	var text: String = JSON.stringify(theirs).replace(".0,", ",").replace(".0}", "}")
	_client._room_answered(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(), text.to_utf8_buffer())
	_frame()
	assert_true(_mark.visible, "somebody else's is marked while none is open here")
	assert_eq(_glyphs(2).size(), 1)
	_scene._on_participants_changed("[]")
	assert_false(_mark.visible)
	assert_false(_mark.is_physics_processing())
	await _free(_scene)


func test_it_is_drawn_over_the_titles_and_under_what_is_held() -> void:
	const TextBatch := preload("res://scripts/text_batch.gd")
	await _start()
	var order: int = (_mark.material_override as Material).render_priority
	assert_gt(order, TextBatch.PRIORITY)
	assert_gt(order, TextBatch.PRIORITY_OVER_ROUTE)
	assert_lt(order, _scene.HELD_RENDER_PRIORITY)
	await _free(_scene)


# --- the page, by a ray and by a bare hand (ADR-2242) ---------------------------------------

# Rest, then a press on `c`, then rest.
func _press_with(how: String, hand: RefCounted, c: Control) -> void:
	if how == "controller":
		_aim_hud(_scene, RIGHT, c)
		_step(_scene, 2)
		_trigger(RIGHT, 0.9)
		_step(_scene, 2)
		_trigger(RIGHT, 0.0)
		_step(_scene, 2)
		return
	var head: Transform3D = (_scene.get_node("XROrigin3D/XRCamera3D") as Node3D).global_transform
	for shape: String in ["open", "pinch", "open"]:
		hand.point_at(shape, _hud_point(_scene, c), head)
		_step(_scene, 40)


func test_a_controller_and_a_bare_hand_give_the_same_two_presses() -> void:
	for how: String in ["controller", "hand"]:
		_scene = await _make_scene()
		_scene._start.settle()
		_client = _scene.hud.candidates.client
		var cam: XRCamera3D = _scene.get_node("XROrigin3D/XRCamera3D")
		cam.current = true
		cam.position = Vector3(0.0, 1.6, 0.0)
		var hand: RefCounted = null
		if how == "hand":
			for t: XRControllerTracker in _trackers:
				XRServer.remove_tracker(t)
			hand = FakeHand.new(RIGHT)
		_ask()
		_scene.summon_hud()
		_scene.hud.show_page("questions")
		_step(_scene, 40)
		await get_tree().process_frame
		await get_tree().process_frame
		var page: Node = _scene.hud.candidates
		page.shown_ms -= page.SETTLE_MS
		_press_with(how, hand, page.verdicts["cannot-tell"])
		assert_eq(page.second.what, "cannot-tell", "%s: the first press asks" % how)
		assert_eq(_client.view()["state"], "blind", how)
		HeldPress.of(page.second).seen()
		_press_with(how, hand, page.verdicts["cannot-tell"])
		assert_eq(_client.view()["state"], "pending", "%s: the second gives it" % how)
		if hand != null:
			hand.remove()
			for t: XRControllerTracker in _trackers:
				XRServer.add_tracker(t)
		await _free(_scene)
