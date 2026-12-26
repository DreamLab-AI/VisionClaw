extends "res://tests/unit/xr_rig.gd"
const HeldPress := preload("res://tests/unit/held_press.gd")

# Guards against doing something to the shared graph, or to a decision, that the wearer did
# not mean: the real GraphScene driven by scripted XR trackers.


## Records what the scene would tell the server about a drag.
class DragSpy:
	extends RefCounted
	var calls: Array = []
	var pos: Dictionary = {}
	var real: RefCounted = null

	# The volumes read their ids again every 0.25 s: with no answer here, a slow run
	# would lose its nodes half way through a test.
	func node_ids_for_mask(mask: int) -> PackedInt32Array: return real.node_ids_for_mask(mask)
	func send_drag_start(id: int, p: Vector3) -> void: calls.append(["start", id, p])
	func send_drag_update(id: int, p: Vector3) -> void: calls.append(["update", id, p])
	func send_drag_end(id: int) -> void: calls.append(["end", id])
	func node_position(id: int) -> Vector3: return pos.get(id, Vector3.ZERO)
	func label_of(_id: int) -> String: return ""
	func class_of(id: int) -> int: return 0 if id < 7 else 1

	func kinds() -> Array:
		return calls.map(func(c: Array) -> String: return c[0])


# Seeds the two nodes, then hands the drag messages to a spy. Step with `_tick`, which
# runs only the interaction, so the spy need not be a whole client.
func _spied(scene: Node3D) -> Array:
	var at := _seed(scene)
	var spy := DragSpy.new()
	spy.pos = {5: scene._vc_conn.node_position(5), 7: scene._vc_conn.node_position(7)}
	spy.real = scene._vc_conn.client
	scene._vc_conn.client = spy
	return [at, spy]


func _tick(scene: Node3D, n: int = 1, delta: float = 0.016) -> void:
	for i: int in n:
		scene._update_presses()
		scene._arbitrate_pointers()
		scene._update_hud_pointer()
		scene._update_volume_trigger()
		scene._update_interaction(delta)


func _click(scene: Node3D, frames: int) -> void:
	_trigger(RIGHT, 0.9)
	_tick(scene, frames)
	_trigger(RIGHT, 0.0)
	_tick(scene)


# --- a selection is not a move --------------------------------------------------------

func test_a_click_on_a_node_selects_it_and_tells_the_server_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_click(scene, 6)  # about 0.1 s
	assert_eq(scene._sel_node, 5, "selected")
	assert_eq((s[1] as DragSpy).calls, [], "and nobody else's graph was touched")
	await _free(scene)


func test_keeping_the_trigger_in_or_moving_the_node_starts_the_drag() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	var spy: DragSpy = s[1]
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)  # about half a second, held still
	assert_eq(spy.kinds().count("start"), 1, "a held trigger is a hold")
	_trigger(RIGHT, 0.0)
	_tick(scene)
	assert_eq(spy.kinds().back(), "end")
	spy.calls.clear()
	scene._dc_last_id[RIGHT] = -1
	_trigger(RIGHT, 0.9)
	_tick(scene)
	_aim_node(scene, RIGHT, (s[0][5] as Vector3) + Vector3(0.0, 0.2, 0.0))
	_tick(scene)
	assert_eq(spy.kinds().slice(0, 2), ["start", "update"], "so is carrying it at once")
	await _free(scene)


# A pull of the trigger tilts the wand by a degree or so. That is 5 cm at 3 m.
func test_a_trembling_click_on_a_far_node_moves_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	var at: Vector3 = s[0][5]
	var from: Vector3 = at + ((Vector3(0.0, 1.4, 0.0) - at) * Vector3(1, 0, 1)).normalized() * 3.5
	_aim(scene, RIGHT, from, at)
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene)
	assert_eq(scene._grab_id[RIGHT], 5, "precondition")
	for i: int in 10:
		_aim(scene, RIGHT, from, at + Vector3.UP * (0.085 if i % 2 == 0 else -0.085))  # 1.4 degrees
		_tick(scene)
	_trigger(RIGHT, 0.0)
	_tick(scene)
	assert_eq((s[1] as DragSpy).calls, [])
	_aim(scene, RIGHT, from, at)
	scene._dc_last_id[RIGHT] = -1
	_trigger(RIGHT, 0.9)
	_tick(scene)
	_aim(scene, RIGHT, from, at + Vector3.UP * 0.2)
	_tick(scene)
	assert_eq((s[1] as DragSpy).kinds().count("start"), 1, "carried well past the tremble, it goes at once")
	await _free(scene)


# --- the headset taken off, or its own menu up ------------------------------------------

class RoomSpy:
	extends RefCounted
	var held: Array = []

	func set_participant_state(_selected: int, h: PackedInt32Array, _head: Vector3, _has_head: bool) -> void:
		held.append(Array(h))


func test_losing_the_headsets_focus_or_pausing_lets_go_for_everyone_at_once() -> void:
	for how: String in ["focus", "pause"]:
		var scene: Node3D = await _make_scene()
		var spy := _hold(scene)
		var room := RoomSpy.new()
		scene._presence_client = room
		# A paused app runs no more frames, so whatever is said must be said now.
		if how == "focus":
			scene._set_hands_focus(false)
		else:
			scene._notification(NOTIFICATION_APPLICATION_PAUSED)
		assert_eq(spy.kinds().back(), "end", how)
		assert_eq(spy.kinds().count("end"), 1, how)
		assert_eq(room.held, [[]], "%s: nor does the room go on saying it is held" % how)
		if how == "focus":
			scene._set_hands_focus(true)
		else:
			scene._app_paused = false
		_tick(scene, 30)
		assert_eq(scene._grab_id[RIGHT], -1, "%s: a trigger still in is no new press" % how)
		scene._presence_client = null
		await _free(scene)


# --- a controller that has lost tracking ----------------------------------------------

func test_a_controller_that_has_lost_tracking_lets_go_of_its_node() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq(scene._grab_id[RIGHT], 5, "precondition")
	_lose(RIGHT)
	_tick(scene, 12)  # about 0.2 s
	assert_eq(scene._grab_id[RIGHT], -1)
	assert_eq((s[1] as DragSpy).kinds().back(), "end")
	await _free(scene)


func test_a_blink_of_the_tracking_does_not_drop_a_deliberate_drag() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	var spy: DragSpy = s[1]
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	spy.calls.clear()
	_lose(RIGHT)
	_tick(scene, 5)  # 80 ms, as a bare hand is allowed
	assert_eq(spy.calls, [], "it stays where it was, and is still held")
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 3)
	assert_eq(spy.kinds(), ["update", "update", "update"], "and goes on, with no second start")
	_lose(RIGHT)
	_tick(scene, 2)
	_trigger(RIGHT, 0.0)
	_tick(scene)
	assert_eq(spy.kinds().back(), "end", "letting go during the blink lets go")
	assert_eq(spy.kinds().count("end"), 1)
	await _free(scene)


func test_a_blink_during_a_click_does_not_make_it_a_drag() -> void:
	var scene: Node3D = await _make_scene()
	_trigger(RIGHT, 0.0)
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 3)
	_lose(RIGHT)
	_tick(scene, 5)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 3)
	assert_eq(scene._grab_id[RIGHT], 5, "precondition")
	_trigger(RIGHT, 0.0)
	_tick(scene)
	assert_eq((s[1] as DragSpy).calls, [])
	await _free(scene)


func test_a_drag_does_not_start_while_its_controller_is_lost() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 14)  # 0.22 s
	_lose(RIGHT)
	_tick(scene, 8)  # to 0.35 s
	assert_eq((s[1] as DragSpy).calls, [])
	_tick(scene, 10)
	assert_eq(scene._grab_id[RIGHT], -1)
	assert_eq((s[1] as DragSpy).calls, [], "nor does letting go say anything")
	await _free(scene)


func test_a_controller_that_has_lost_tracking_presses_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	var at := _seed(scene)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 2)
	_lose(RIGHT)
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 3)
	assert_eq(c[1].size(), 0, "a pull on a lost wand aims at where it last was")
	assert_false(scene._hands.ray_shown(RIGHT), "and no ray is drawn there")
	_trigger(RIGHT, 0.0)
	_step(scene)
	_aim_node(scene, RIGHT, at[5])
	_step(scene, 2)
	_lose(RIGHT)
	_step(scene)
	_trigger(RIGHT, 0.9)
	_step(scene, 3)
	assert_eq(scene._grab_id[RIGHT], -1)
	assert_ne(scene._sel_node, 5)
	await _free(scene)


# Pulled while nobody could see where it pointed: finding the controller again is no press.
func test_a_trigger_pulled_while_the_controller_was_lost_is_no_press_when_it_is_found() -> void:
	var scene: Node3D = await _make_scene()
	_trigger(RIGHT, 0.0)
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_lose(RIGHT)
	_tick(scene)
	_trigger(RIGHT, 0.9)
	_tick(scene, 3)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 30)
	assert_eq(scene._sel_node, -1)
	assert_eq((s[1] as DragSpy).calls, [])
	_trigger(RIGHT, 0.0)
	_tick(scene)
	_trigger(RIGHT, 0.9)
	_tick(scene)
	assert_eq(scene._sel_node, 5, "the next pull is one")
	await _free(scene)


func test_a_controller_that_has_lost_tracking_ends_two_hands_and_the_menu() -> void:
	var scene: Node3D = await _make_scene()
	_seed(scene)
	_aim(scene, LEFT, Vector3(-0.3, 1.2, 0.0), Vector3(-0.3, 1.2, -5.0))
	_aim(scene, RIGHT, Vector3(0.3, 1.2, 0.0), Vector3(0.3, 1.2, -5.0))
	_step(scene, 2)
	_grip(LEFT, 1.0)
	_grip(RIGHT, 1.0)
	_step(scene, 2)
	assert_true(scene._two_hand_active, "precondition")
	_lose(LEFT)
	_step(scene)
	assert_false(scene._two_hand_active)
	_grip(LEFT, 0.0)
	_grip(RIGHT, 0.0)
	(_trackers[LEFT] as XRControllerTracker).set_input(&"menu_button", true)
	_step(scene, 2)
	assert_false(scene._radial.visible, "Menu on a lost wand opens nothing where it last pointed")
	await _free(scene)


func test_others_are_not_shown_a_hand_that_has_lost_tracking() -> void:
	var scene: Node3D = await _make_scene()
	var sent := SentHands.new()
	scene._presence_client = sent
	_aim_off(scene, RIGHT)
	_aim_off(scene, LEFT)
	_step(scene, 2)
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	scene._start.state = GraphScene.StartSpot.State.SETTLED
	scene._send_own_pose()
	assert_eq(sent.has, [true, true], "precondition")
	_lose(RIGHT)
	_step(scene)
	scene._send_own_pose()
	assert_eq(sent.has, [true, false])
	scene._presence_client = null
	await _free(scene)


class SentHands:
	extends RefCounted
	var has: Array = []

	func send_pose(_hp: Vector3, _hr: Quaternion, _lp: Vector3, _lr: Quaternion, _rp: Vector3, _rr: Quaternion, l: bool, r: bool) -> void:
		has = [l, r]


# --- another person's hold -------------------------------------------------------------

func test_a_node_another_person_holds_is_not_taken_from_them() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	scene._show_participants([{"did": "did:nostr:aa", "name": "Ada", "surface": "desk", "held": [5]}])
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq((s[1] as DragSpy).calls, [], "nothing is sent")
	assert_eq(scene._grab_id[RIGHT], -1)
	assert_eq(scene._sel_node, 5, "but it can still be selected")
	assert_string_contains(scene._hud_cue.text, "Ada is moving")
	_trigger(RIGHT, 0.0)
	_tick(scene)
	scene._show_participants([{"did": "did:nostr:aa", "name": "Ada", "surface": "desk", "selected": 5}])
	scene._dc_last_id[RIGHT] = -1
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq(scene._grab_id[RIGHT], 5, "a node they merely selected is free")
	await _free(scene)


func test_a_hold_that_another_takes_before_it_starts_is_given_up() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene)
	scene._show_participants([{"did": "did:nostr:aa", "name": "Ada", "surface": "desk", "held": [5]}])
	_tick(scene, 30)
	assert_eq((s[1] as DragSpy).calls, [])
	assert_eq(scene._grab_id[RIGHT], -1)
	await _free(scene)


class OwnKey:
	extends RefCounted
	func pubkey_hex() -> String: return "ab"


func test_ones_own_desk_does_not_keep_a_node_from_ones_own_hand() -> void:
	# A page left with the mouse button down, say. Nobody else is there to be fought.
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	scene._nostr_auth = OwnKey.new()
	scene._show_participants([{"did": "did:nostr:ab", "name": "Me", "surface": "desk", "held": [5]}])
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq(scene._grab_id[RIGHT], 5)
	assert_eq((s[1] as DragSpy).kinds().count("start"), 1)
	scene._nostr_auth = null
	await _free(scene)


func test_a_node_is_free_again_once_its_holder_or_the_room_is_gone() -> void:
	var holder := [{"did": "did:nostr:aa", "name": "Ada", "surface": "desk", "held": [5]}]
	for how: String in ["left", "room lost", "room refused", "other room"]:
		var scene: Node3D = await _make_scene()
		var s := _spied(scene)
		scene._show_participants(holder)
		match how:
			"left":
				scene._on_participants_changed("[]")
			"room lost":
				scene._on_presence_connection_changed(false)
			"room refused":
				scene._on_presence_kicked(4403, "no")
				scene._on_presence_connection_changed(false)
			"other room":
				scene._presence_client = RefCounted.new()
				scene._connect_presence()
				scene._presence_client = null
		_aim_node(scene, RIGHT, s[0][5])
		_tick(scene, 2)
		_trigger(RIGHT, 0.9)
		_tick(scene, 30)
		assert_eq(scene._grab_id[RIGHT], 5, how)
		_trigger(RIGHT, 0.0)
		_tick(scene)
		await _free(scene)


# --- the graph moving or going under the hand -------------------------------------------

# Holds node 5 with the right hand, past the point where the server knows.
func _hold(scene: Node3D) -> DragSpy:
	_trigger(RIGHT, 0.0)
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq(scene._grab_id[RIGHT], 5, "precondition")
	return s[1]


func _assert_let_go(scene: Node3D, spy: DragSpy, why: String) -> void:
	assert_eq(scene._grab_id[RIGHT], -1, why)
	assert_eq(spy.kinds().back(), "end", why)
	spy.calls.clear()
	_tick(scene, 3)
	assert_eq(spy.calls, [], "%s: and nothing moves it after" % why)


# Every way out of a held node tells the server once, and nothing is sent for it after.
func test_every_way_out_of_a_drag_sends_exactly_one_end() -> void:
	var ways: Dictionary = {
		"release": func(_s: Node3D) -> void: _trigger(RIGHT, 0.0),
		"tracking lost": func(s: Node3D) -> void:
			_lose(RIGHT)
			_tick(s, 20),
		"controller gone": func(_s: Node3D) -> void: XRServer.remove_tracker(_trackers[RIGHT]),
		"focus": func(s: Node3D) -> void: s._set_hands_focus(false),
		"disconnect": func(s: Node3D) -> void: s._on_conn_connected_changed(&"visionclaw", false),
		"refused": func(s: Node3D) -> void: s._on_graph_text(JSON.stringify({"type": "layoutWriteRefused",
				"data": {"action": "nodeDragUpdate", "nodeId": 5, "requires": "page_in_graph", "message": "Gone."}})),
		"new ids": func(s: Node3D) -> void: s._on_conn_topology_changed(&"visionclaw", 2),
		"room change": func(s: Node3D) -> void: s._on_portal_entered_changed(&"ontology"),
		"twice at once": func(s: Node3D) -> void:
			_trigger(RIGHT, 0.0)
			s._on_conn_topology_changed(&"visionclaw", 2)
			s._release_grab(),
	}
	for way: String in ways:
		var scene: Node3D = await _make_scene()
		var spy: DragSpy = _hold(scene)
		ways[way].call(scene)
		_tick(scene, 3)
		assert_eq(spy.kinds().count("start"), 1, way)
		assert_eq(spy.kinds().count("end"), 1, way)
		assert_eq(spy.kinds().back(), "end", way)
		await _free(scene)
		if way == "controller gone":
			XRServer.add_tracker(_trackers[RIGHT])


# The hand that held the node when the connection went is still closed, and then pulls again.
func test_nothing_is_taken_while_the_connection_is_lost() -> void:
	var scene: Node3D = await _make_scene()
	var spy: DragSpy = _hold(scene)
	scene._vc_conn._set_connected(false)
	assert_eq(scene._any_grab_id(), -1, "let go at once")
	assert_eq(scene._held_ids(), [])
	spy.calls.clear()
	_tick(scene, 30)
	_trigger(RIGHT, 0.0)
	_tick(scene, 3)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq(scene._any_grab_id(), -1)
	assert_eq(spy.calls, [])
	await _free(scene)


# The voice connection to a server that goes on saying it is there, and never what became of
# the words it was sent.
class MuteServer:
	extends RefCounted
	var log: Array[String] = []

	func poll() -> Array[Dictionary]: return [{"kind": "ready", "configured": true}]
	func sending() -> bool: return not "close" in log
	func open(_url: String, _secret: String) -> bool:
		log.append("open")
		return true
	func close() -> void: log.append("close")
	func cancel() -> void: log.append("cancel")


class RoomLink:
	extends RefCounted
	var log: Array[String] = []

	func close() -> void: log.append("close")
	func join(_url: String, _room: String, _name: String, _secret: String) -> void: log.append("join")


func test_giving_up_on_the_voice_connection_leaves_graph_room_and_hand_alone() -> void:
	var scene: Node3D = await _make_scene()
	var spy: DragSpy = _hold(scene)
	var room := RoomLink.new()
	scene._presence_client = room
	scene._vc_conn._connected = true
	scene._on_participants_changed(JSON.stringify([{"did": "did:nostr:aa", "name": "Ada", "surface": "desk", "selected": 7}]))
	var voice: Node = scene._voice
	voice.set_physics_process(false)
	var server := MuteServer.new()
	voice.link = server
	voice.state = voice.State.RECOGNISING
	var before: Array = scene._conns.values().map(func(c: Node) -> Array: return [c.generation, c._open, c.is_connected_now()])
	for tenth: int in int((voice.ANSWER_MAX_SEC + voice.CANCEL_MAX_SEC) * 10.0) + 5:
		voice.step(0.1, false)
		_tick(scene)
	assert_eq(server.log.slice(0, 2), ["cancel", "close"], "its word that it is there is no answer")
	assert_eq(scene._conns.values().map(func(c: Node) -> Array: return [c.generation, c._open, c.is_connected_now()]), before)
	assert_eq(room.log, [], "the room is not left")
	assert_eq(scene._room_marks.marks.size(), 1, "and who is there stays on show")
	assert_eq(scene._grab_id[RIGHT], 5)
	assert_false("end" in spy.kinds(), "the node is still in the hand")
	spy.calls.clear()
	_aim(scene, RIGHT, Vector3(0.0, 1.0, 0.5), Vector3(0.5, 1.5, -2.0))
	_tick(scene, 10)
	assert_true("update" in spy.kinds(), "and still follows it")
	_trigger(RIGHT, 0.0)
	_tick(scene)
	assert_eq(spy.kinds().back(), "end")
	await _free(scene)


func test_back_waits_until_the_node_is_let_go() -> void:
	var scene: Node3D = await _make_scene()
	var spy: DragSpy = _hold(scene)
	var rig: Node3D = scene.get_node("XROrigin3D")
	var here: Transform3D = rig.transform
	scene._remember_move("the last jump", here.translated(Vector3(3.0, 0.0, 0.0)))
	scene._on_hud_control("back")
	assert_eq(scene.hud._notice_text, "Let go of the node first.")
	for i: int in 100:
		scene._portals.tick(0.02)
	_tick(scene, 3)
	assert_eq(rig.transform, here)
	assert_eq(scene._grab_id[RIGHT], 5, "the node is still in the hand")
	assert_false("end" in spy.kinds())
	_trigger(RIGHT, 0.0)
	_tick(scene)
	assert_eq(scene.go_back(), "", "and the step is still there to be undone")
	await _free(scene)


# Both hands closed, moved apart and tilted, and opened again.
func _turn_with_both_hands(scene: Node3D) -> void:
	for step: Array in [[0.2, 1.2, 1.0], [0.4, 1.4, 1.0], [0.4, 1.4, 0.0]]:
		_aim(scene, LEFT, Vector3(-step[0], 2.4 - step[1], 0.0), Vector3(-step[0], 2.4 - step[1], -5.0))
		_aim(scene, RIGHT, Vector3(step[0], step[1], 0.0), Vector3(step[0], step[1], -5.0))
		for h: int in 2:
			(_trackers[h] as XRControllerTracker).set_input(&"grip", step[2])
		scene._update_two_hand_manip(0.02)


func test_back_names_what_it_undoes_after_a_hand_has_overtaken_a_step() -> void:
	for by: String in ["both hands", "one hand"]:
		var scene: Node3D = await _make_scene()
		var hint := func() -> String: return str(scene.hud._back.get_meta("hint"))
		scene._remember_move("a jump before", Transform3D.IDENTITY)
		if by == "both hands":
			_turn_with_both_hands(scene)
			scene._on_hud_control("fit_view")
			assert_string_contains(hint.call(), "fitting the view")
			_turn_with_both_hands(scene)
		else:
			scene._on_hud_control("volume_front:ontology")
			# The step moved two boxes, and is overtaken once both have been moved again.
			for vid: StringName in [&"ontology", &"codescape"]:
				assert_string_contains(hint.call(), "to the front")
				var hand := Node3D.new()
				scene.add_child(hand)
				hand.global_position = Vector3(0.0, 1.0, 0.0)
				scene.begin_box_grip(hand, {"volume": vid, "part": "frame", "handle": -1, "distance": 1.6,
						"world_pos": scene._volumes[vid].global_position})
				hand.global_position += Vector3(0.3, 0.0, 0.0)
				scene.drive_box_grip()
				scene._end_box_grip()
		assert_string_contains(hint.call(), "a jump before", by)
		await _free(scene)


func test_two_hands_on_two_nodes_each_end_their_own() -> void:
	var scene: Node3D = await _make_scene()
	for h: int in 2:
		_trigger(h, 0.0)
	var s := _spied(scene)
	var spy: DragSpy = s[1]
	_aim_node(scene, RIGHT, s[0][5])
	_aim_node(scene, LEFT, s[0][7])
	_tick(scene, 2)
	for h: int in 2:
		_trigger(h, 0.9)
	_tick(scene, 30)
	assert_eq([scene._grab_id[LEFT], scene._grab_id[RIGHT]], [7, 5], "precondition")
	_trigger(RIGHT, 0.0)
	_tick(scene, 3)
	assert_eq(spy.calls.filter(func(c: Array) -> bool: return c[0] == "end"), [["end", 5]])
	assert_eq(spy.calls.back()[1], 7, "the other hand's node is still carried")
	_lose(LEFT)
	_tick(scene, 20)
	assert_eq(spy.calls.filter(func(c: Array) -> bool: return c[0] == "end"), [["end", 5], ["end", 7]])
	assert_eq(spy.kinds().count("start"), 2)
	await _free(scene)


func test_the_room_hears_of_a_hold_only_once_it_is_a_drag() -> void:
	var scene: Node3D = await _make_scene()
	_trigger(RIGHT, 0.0)
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	var room := RoomSpy.new()
	scene._presence_client = room
	_trigger(RIGHT, 0.9)
	_tick(scene, 5)
	scene._share_state(1.0)
	_tick(scene, 25)
	scene._share_state(1.0)
	assert_eq(room.held, [[], [5]], "a click locks nobody else out")
	scene._presence_client = null
	await _free(scene)


func test_letting_go_inside_the_drag_delay_sends_nothing_at_all() -> void:
	var scene: Node3D = await _make_scene()
	_trigger(RIGHT, 0.0)
	var s := _spied(scene)
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	for way: int in 3:
		_trigger(RIGHT, 0.9)
		_tick(scene, 5)
		assert_eq(scene._grab_id[RIGHT], 5, "precondition")
		match way:
			0: _trigger(RIGHT, 0.0)
			1: scene._release_grab()
			2: scene._on_conn_topology_changed(&"visionclaw", 2)
		_trigger(RIGHT, 0.0)
		_tick(scene, 3)
		scene._dc_last_id[RIGHT] = -1
	assert_eq((s[1] as DragSpy).calls, [])
	await _free(scene)


func test_refitting_or_resetting_the_boxes_lets_go_first() -> void:
	for action: String in ["fit_view", "reset_layout"]:
		var scene: Node3D = await _make_scene()
		var spy := _hold(scene)
		scene._on_hud_control(action)
		_assert_let_go(scene, spy, action)
		await _free(scene)


func test_boxes_easing_under_the_hand_let_go() -> void:
	var scene: Node3D = await _make_scene()
	var spy := _hold(scene)
	scene._arrangement.ease_volume_to(&"knowledge", Transform3D(Basis.IDENTITY, Vector3(1, 1, 1)), 0.5)
	_tick(scene)
	_assert_let_go(scene, spy, "an ease")
	await _free(scene)


func test_switching_a_node_type_off_lets_go_of_a_held_node_of_it() -> void:
	var scene: Node3D = await _make_scene()
	var spy := _hold(scene)
	scene._apply_type_toggle("ontology:0")
	assert_eq(scene._grab_id[RIGHT], 5, "another type leaves it in hand")
	scene._apply_type_toggle("knowledge:0")
	_assert_let_go(scene, spy, "hidden type")
	scene._apply_type_toggle("knowledge:1")
	scene._apply_type_toggle("ontology:1")
	await _free(scene)


func test_folding_a_held_node_away_lets_go_of_it() -> void:
	var scene: Node3D = await _make_scene()
	var spy := _hold(scene)
	scene._on_fold_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(),
			'{"hidden":[5],"groups":[]}'.to_utf8_buffer())
	_assert_let_go(scene, spy, "folded away")
	await _free(scene)


func test_a_folded_node_carries_no_room_mark() -> void:
	var scene: Node3D = await _make_scene()
	_seed(scene)
	assert_false(scene._mark_place(5).is_empty(), "precondition: drawn, so it can be marked")
	scene._on_fold_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(),
			'{"hidden":[],"groups":[{"representativeId":6,"memberIds":[5,6]}]}'.to_utf8_buffer())
	assert_true(scene._mark_place(5).is_empty(), "folded into another")
	assert_false(scene._mark_place(6).is_empty(), "which stays markable")
	scene._on_fold_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(),
			'{"hidden":[],"groups":[]}'.to_utf8_buffer())
	assert_false(scene._mark_place(5).is_empty(), "unfolded")
	await _free(scene)


func test_nothing_teleports_while_a_node_is_held() -> void:
	var scene: Node3D = await _make_scene()
	var spy := _hold(scene)
	var origin: Node3D = scene.get_node("XROrigin3D")
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	scene._reduced_motion = false  # a glide, which the frames below would finish
	var before: Vector3 = origin.global_position
	scene._on_hud_control("teleport:7")
	for i: int in 60:
		scene._update_teleport(0.05)
	assert_eq(origin.global_position, before, "the node would be carried across the graph")
	assert_eq(scene._grab_id[RIGHT], 5)
	await _free(scene)


func test_a_box_being_moved_cannot_have_its_nodes_grabbed() -> void:
	var scene: Node3D = await _make_scene()
	var s := _spied(scene)
	scene._box_grab_vid = &"knowledge"
	scene._box_grab_ctrl = scene.left_controller
	_aim_node(scene, RIGHT, s[0][5])
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq(scene._grab_id[RIGHT], -1)
	assert_eq((s[1] as DragSpy).calls, [])
	scene._box_grab_ctrl = null
	scene._box_grab_vid = &""
	await _free(scene)


func test_the_node_menu_closes_when_its_node_ids_stop_meaning_anything() -> void:
	var scene: Node3D = await _make_scene()
	_seed(scene)
	scene._radial.open([{"label": "One", "action": "teleport:5"}], Vector3(0, 1.4, -1))
	scene._on_conn_topology_changed(&"visionclaw", 2)
	assert_false(scene._radial.visible)
	await _free(scene)


# --- what is behind the panel stays there -----------------------------------------------

# A node placed beyond the panel along the right wand's ray, and the wand pointing at both.
func _node_behind_hud(scene: Node3D, at: Dictionary) -> void:
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var n: Vector3 = panel.global_transform.basis.z.normalized()
	var to_node: Vector3 = at[5] - panel.global_position
	scene.hud.global_position += to_node - n * -0.6  # panel 0.6 m in front of the node
	var from: Vector3 = panel.global_position + n * 0.6
	_aim(scene, RIGHT, from, at[5])


func test_menu_on_the_panel_does_not_open_the_menu_of_a_node_behind_it() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_node_behind_hud(scene, at)
	_step(scene, 2)
	assert_false(scene._pick_volume_node(scene.right_controller.global_position,
			-scene.right_controller.global_transform.basis.z).is_empty(), "precondition: a node is behind")
	(_trackers[RIGHT] as XRControllerTracker).set_input(&"menu_button", true)
	_step(scene, 2)
	assert_false(scene._radial.visible)
	# Held, it still brings the panel.
	var was: Vector3 = (scene.hud.get_node("HudPanel") as Node3D).global_position
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	_step(scene, 60)
	assert_ne((scene.hud.get_node("HudPanel") as Node3D).global_position, was)
	await _free(scene)


func test_a_grip_pointed_at_the_panel_does_not_move_a_box_behind_it() -> void:
	var scene: Node3D = await _make_scene()
	var v: Node3D = scene._volumes[&"knowledge"]
	_step(scene, 2)
	var frame: Vector3 = v.global_position + Vector3(0.0, v.bounds.y * 0.5 - 0.005, v.bounds.z * 0.5 - 0.005)
	var from := Vector3(0.0, 1.4, 0.0)
	_aim(scene, RIGHT, from, frame)
	_step(scene, 2)
	assert_false(scene._pick_frame(from, frame - from).is_empty(), "precondition: the ray is on the box frame")
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var back: Vector3 = (from - frame).normalized()
	var want := Transform3D(Basis.looking_at(-back, Vector3.UP), from.lerp(frame, 0.5))
	scene.hud.global_transform = want * (scene.hud.global_transform.affine_inverse() * panel.global_transform).affine_inverse()
	_grip(RIGHT, 1.0)
	_step(scene, 20)
	assert_null(scene._box_grab_ctrl)
	await _free(scene)


# --- buttons that change the graph for everyone ------------------------------------------

func _button(root: Node, text: String) -> Button:
	for b: Node in root.find_children("*", "Button", true, false):
		if (b as Button).text.begins_with(text):
			return b
	return null


func test_reset_layout_takes_a_second_press() -> void:
	var scene: Node3D = await _make_scene()
	var said := []
	scene.hud.control_pressed.connect(func(a: String) -> void: said.append(a))
	for spec: Array in [["Reset layout", "reset_layout"]]:
		said.clear()
		var b: Button = _button(scene.hud, spec[0])
		assert_not_null(b, spec[0])
		b.pressed.emit()
		assert_eq(said, [], "%s: one press does nothing but ask" % spec[0])
		assert_string_contains(b.text, "Press again")
		b.pressed.emit()
		assert_eq(said, [], "%s: a bouncing trigger is not a second press" % spec[0])
		HeldPress.of(scene.hud._shared_press).seen(1000)
		b.pressed.emit()
		assert_eq(said, [spec[1]], "%s: the second press does it" % spec[0])
		assert_string_starts_with(b.text, spec[0])
		b.pressed.emit()
		scene.hud._shared_press.forget()
		assert_string_starts_with(b.text, spec[0], "the first press lapses")
		assert_eq(said, [spec[1]])
	await _free(scene)


# --- Reduce motion -----------------------------------------------------------------------

func test_reduce_motion_brings_a_box_forward_without_moving_it_through_the_view() -> void:
	var scene: Node3D = await _make_scene()
	scene._reduced_motion = true
	scene._on_hud_control("volume_front:ontology")
	assert_eq(scene._arrangement.occupant(0.0), &"ontology")
	assert_false(scene._arrangement.is_easing())
	scene._reduced_motion = false
	scene._on_hud_control("volume_front:knowledge")
	assert_true(scene._arrangement.is_easing(), "with motion allowed it eases")
	await _free(scene)



func test_a_press_on_a_panel_being_carried_does_not_grab_the_node_behind_it() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_node_behind_hud(scene, at)
	scene._hud_grab_controller = scene.left_controller  # it drives no pointer while carried
	_tick(scene, 2)
	_trigger(RIGHT, 0.9)
	_tick(scene, 30)
	assert_eq(scene._trigger_claim[RIGHT], "hud", "precondition: the press was the panel's")
	assert_eq(scene._grab_id[RIGHT], -1)
	scene._hud_grab_controller = null
	await _free(scene)


func test_the_panel_and_the_node_menu_are_drawn_over_every_node() -> void:
	# A node nearer than an approval card must not hide what is being approved, and a halo
	# behind it (priority 1) must not shine through it.
	var halo: int = (load("res://materials/node_halo.tres") as Material).render_priority
	for path: Array in [["res://scenes/HUD.tscn", "HudPanel"], ["res://scenes/RadialMenu.tscn", "MenuPanel"]]:
		var surface: Node3D = (load(path[0]) as PackedScene).instantiate()
		add_child_autofree(surface)
		var mat := (surface.get_node(path[1]) as MeshInstance3D).material_override as StandardMaterial3D
		assert_true(mat.no_depth_test, "%s can be covered by a nearer node" % path[1])
		assert_gt(mat.render_priority, maxi(halo, GraphScene.HELD_RENDER_PRIORITY), path[1])
		assert_lt(mat.render_priority, 127, "the comfort dim still covers it")
