extends "res://tests/unit/xr_rig.gd"

# The size of the room one stands in is one stored setting (ADR-2271): both ends of its range, the
# default, who sets it, and what has to keep up with it. The scene is the real GraphScene.

const RoomSize := preload("res://scripts/room_size.gd")
const XrPrefs := preload("res://scripts/xr_prefs.gd")
const HEAD := Vector3(0.0, 1.6, 0.0)
const PREFS := "user://test_room_size.cfg"


func before_each() -> void:
	super.before_each()
	XrPrefs.path_override = PREFS
	DirAccess.remove_absolute(PREFS)


func after_each() -> void:
	DirAccess.remove_absolute(PREFS)
	XrPrefs.path_override = ""
	super.after_each()


func _in_scene() -> Node3D:
	var scene: Node3D = await _make_scene()
	_seed(scene)
	scene._start.settle()
	scene.hud.visible = false
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.transform = Transform3D(Basis.IDENTITY, HEAD)
	return scene


func _enter(scene: Node3D, vid: StringName = &"knowledge") -> void:
	assert_true(scene.enter_volume_space(vid))
	_step(scene, 60)
	assert_false(scene._portals.is_transitioning())


func _at(width: float) -> Node3D:
	var scene: Node3D = await _in_scene()
	scene.set_server_room_width(width)
	_enter(scene)
	return scene


# Both grips closed, the hands moved from `from` to `to` metres apart about one point, opened.
func _pull(scene: Node3D, from: float, to: float) -> void:
	var mid := Vector3(0.0, 1.2, -0.3)
	for span: float in [from, from]:
		_hands(scene, mid, span)
		_step(scene)
		for h: int in 2:
			_grip(h, 1.0)
	_step(scene, 2)
	_hands(scene, mid, to)
	_step(scene, 2)
	for h: int in 2:
		_grip(h, 0.0)
	_step(scene, 2)


func _hands(scene: Node3D, mid: Vector3, span: float) -> void:
	for h: int in 2:
		var at := mid + Vector3(span * (0.5 if h == RIGHT else -0.5), 0.0, 0.0)
		_aim(scene, h, at, at + Vector3(0.0, 9.0, -1.0))


# The room's extents in the world.
func _size(scene: Node3D) -> Vector3:
	var v: Node3D = scene._volumes[scene._entered_volume()]
	return v.global_basis.get_scale() * v.bounds


# --- the setting ----------------------------------------------------------------

func test_the_setting_takes_both_ends_and_nothing_past_them() -> void:
	assert_eq(RoomSize.default_width(), 60.0)
	for good: Variant in [6, 6.0, 60, 66.0]:
		assert_eq(RoomSize.usable(good), float(good))
	for bad: Variant in [5.9, 66.1, 0, -60, INF, NAN, "60", null, true, {}]:
		assert_eq(RoomSize.usable(bad), 0.0, str(bad))
	assert_eq(RoomSize.in_visual({"headset": {"roomWidthM": 12}}), 12.0)
	for body: Variant in [null, [], {}, {"headset": 60}, {"headset": {}}, {"headset": {"roomWidthM": 600}}]:
		assert_eq(RoomSize.in_visual(body), 0.0, str(body))


func test_the_steps_end_at_the_ends() -> void:
	assert_eq(RoomSize.stepped(60.0, 1), 66.0)
	assert_eq(RoomSize.stepped(60.0, -1), 54.0)
	assert_eq(RoomSize.stepped(66.0, 1), 66.0)
	assert_eq(RoomSize.stepped(6.0, -1), 6.0)
	assert_eq(RoomSize.stepped(50.0, 1), 54.0, "a value between two steps goes to the next one")
	assert_eq(RoomSize.stepped(50.0, -1), 48.0)


func test_a_room_has_the_size_set() -> void:
	for width: float in [6.0, 60.0, 66.0]:
		var scene: Node3D = await _at(width)
		assert_true(_size(scene).is_equal_approx(Vector3(width, width * 0.5, width)), "%.0f m" % width)
		var v: Node3D = scene._volumes[&"knowledge"]
		assert_almost_eq(Vector2(v.global_position.x, v.global_position.z).length(), 0.0, 0.001, "the wearer in the middle")
		assert_almost_eq(v.global_position.y, 1.5, 0.001, "its middle at %.0f m" % width)
		await _free(scene)


func test_without_a_stored_size_a_room_has_the_default() -> void:
	var scene: Node3D = await _at(0.0)
	assert_almost_eq(_size(scene).x, 60.0, 0.001)
	assert_eq(scene.hud.show_pages.room_value.text, "60 m")
	await _free(scene)


func test_the_scanned_scene_has_a_size_of_its_own() -> void:
	var scene: Node3D = await _in_scene()
	var v: Node3D = scene._volumes[&"ontology"]
	v.room_bounds = Vector3(6.0, 3.0, 6.0)
	_enter(scene, &"ontology")
	assert_almost_eq(_size(scene).x, 6.0, 0.001)
	scene._on_hud_control("room_size_plus")
	_step(scene, 60)
	assert_almost_eq(_size(scene).x, 6.0, 0.001, "the wearer's size is the graph's")
	await _free(scene)


# --- whose it is -------------------------------------------------------------------

func test_a_size_of_ones_own_stays_when_the_shared_one_changes() -> void:
	var scene: Node3D = await _in_scene()
	scene.set_server_room_width(30.0)
	assert_eq(scene._portals.room_width, 30.0)
	scene._on_hud_control("room_size_minus")
	assert_eq(scene._portals.room_width, 24.0)
	assert_eq(scene.hud.show_pages.room_value.text, "24 m")
	scene.set_server_room_width(48.0)
	assert_eq(scene._portals.room_width, 24.0, "one's own")
	var again: Node3D = await _in_scene()
	assert_eq(again._portals.room_width, 24.0, "and after a restart, before the server answers")
	await _free(again)
	await _free(scene)


func test_back_at_the_shared_size_one_follows_it_again() -> void:
	var scene: Node3D = await _in_scene()
	scene.set_server_room_width(30.0)
	scene._on_hud_control("room_size_plus")
	scene._on_hud_control("room_size_minus")
	scene.set_server_room_width(48.0)
	assert_eq(scene._portals.room_width, 48.0)
	await _free(scene)


func test_the_shared_size_is_read_and_read_again_when_somebody_changes_it() -> void:
	var scene: Node3D = await _in_scene()
	var parity: Node = scene._parity
	var read := func(code: int, text: String) -> void:
		parity._on_visual_get_completed(HTTPRequest.RESULT_SUCCESS, code, PackedStringArray(), text.to_utf8_buffer())
	read.call(200, '{"glow":{},"headset":{"roomWidthM":42}}')
	assert_eq(scene._portals.room_width, 42.0)
	read.call(500, "{}")
	assert_eq(scene._portals.room_width, 42.0, "a server that fails after it was read leaves it")
	assert_true(parity._visual_wanted, "and is asked again")
	read.call(200, '{"headset":{"roomWidthM":6000}}')
	assert_eq(scene._portals.room_width, 60.0, "a value nobody can use counts as none")
	parity._visual_wanted = false
	parity.route_text('{"type":"settingsUpdated","category":"visual","updatedBy":"x","timestamp":9000000000000}', "settingsUpdated")
	assert_true(parity._visual_wanted)
	await _free(scene)


func test_another_server_is_asked_for_its_size() -> void:
	var scene: Node3D = await _in_scene()
	var parity: Node = scene._parity
	parity._on_visual_get_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(),
			'{"headset":{"roomWidthM":42}}'.to_utf8_buffer())
	parity._visual_wanted = false
	parity._visual_inflight = true  # the old server's answer is still under way
	parity._visual_retry_in = 5.0
	scene.use_server()
	assert_true(parity._visual_wanted)
	assert_false(parity._visual_inflight)
	assert_eq(parity._visual_retry_in, 0.0)
	await _free(scene)


# --- how far out the others can see one ------------------------------------------------

func test_every_corner_of_a_room_is_one_the_others_can_see() -> void:
	var widest: float = RoomSize.field()["max"]
	for turn: int in 8:
		assert_true(RoomSize.is_shared(Basis(Vector3.UP, turn * PI / 8.0) * Vector3(widest * 0.5, 1.6, widest * 0.5)))
	assert_false(RoomSize.is_shared(Vector3(0.0, 1.6, -49.6)))


func test_out_of_the_others_sight_one_is_told_once() -> void:
	var scene: Node3D = await _in_scene()
	var cue := func() -> String: return scene._hud_cue.text if scene._hud_cue != null and scene._hud_cue.visible else ""
	scene._tell_when_out_of_sight(Vector3(60.0, 1.6, 0.0))
	assert_false("too far out" in cue.call(), "nobody is there to see")
	scene._tell_when_out_of_sight(Vector3.ZERO)
	var other := Node3D.new()
	scene._avatars["x"] = other
	scene._tell_when_out_of_sight(Vector3(60.0, 1.6, 0.0))
	assert_string_contains(cue.call(), "too far out")
	scene._hud_cue.visible = false
	scene._tell_when_out_of_sight(Vector3(61.0, 1.6, 0.0))
	assert_eq(cue.call(), "", "once")
	var later := Node3D.new()
	scene._avatars["y"] = later
	scene._tell_when_out_of_sight(Vector3(61.0, 1.6, 0.0))
	assert_string_contains(cue.call(), "too far out", "somebody came who cannot see it either")
	scene._hud_cue.visible = false
	scene._avatars.erase("x")
	scene._tell_when_out_of_sight(Vector3(61.0, 1.6, 0.0))
	assert_eq(cue.call(), "", "not when somebody goes")
	scene._avatars.erase("y")
	other.free()
	later.free()
	await _free(scene)


# --- while one is inside --------------------------------------------------------------

func test_a_change_inside_a_room_lands_in_the_dark() -> void:
	var scene: Node3D = await _at(60.0)
	var v: Node3D = scene._volumes[&"knowledge"]
	scene._on_hud_control("room_size_minus")
	var changed_at: float = -1.0
	for i: int in 60:
		_step(scene)
		if changed_at < 0.0 and not is_equal_approx(v.bounds.x, 60.0):
			changed_at = scene._portals.fade_alpha()
	assert_almost_eq(changed_at, 1.0, 0.001, "nothing changes size in sight")
	assert_almost_eq(_size(scene).x, 54.0, 0.001)
	assert_false(scene._portals.is_transitioning())
	assert_eq(scene._entered_volume(), &"knowledge")
	await _free(scene)


func test_a_new_size_makes_the_hands_let_go() -> void:
	var scene: Node3D = await _at(60.0)
	_hands(scene, Vector3(0.0, 1.2, -0.3), 0.4)
	_step(scene)
	for h: int in 2:
		_grip(h, 1.0)
	_step(scene, 2)
	assert_true(scene._two_hand_active, "precondition")
	scene.set_server_room_width(30.0)
	assert_false(scene._two_hand_active, "both grips")
	for h: int in 2:
		_grip(h, 0.0)
	_step(scene, 60)
	assert_almost_eq(_size(scene).x, 30.0, 0.001)
	var at: Vector3 = scene._content_xf(&"knowledge") * scene._vc_conn.client.node_position(5)
	assert_true(scene._begin_grab(1, &"knowledge", 5, HEAD, Basis.looking_at(at - HEAD)), "precondition")
	scene.set_server_room_width(30.0)
	assert_ne(scene._any_grab_id(), -1, "the size it has already changes nothing")
	scene.set_server_room_width(60.0)
	assert_eq(scene._any_grab_id(), -1, "a node in hand")
	await _free(scene)


func test_a_new_size_replaces_what_the_hands_did() -> void:
	var scene: Node3D = await _at(60.0)
	_pull(scene, 0.4, 0.2)
	assert_almost_eq(_size(scene).x, 30.0, 0.5, "precondition")
	scene._on_hud_control("room_size_plus")
	_step(scene, 60)
	assert_almost_eq(_size(scene).x, 66.0, 0.001, "the size asked for is the size seen")
	await _free(scene)


func test_fit_view_gives_back_the_size_set() -> void:
	for width: float in [6.0, 60.0, 66.0]:
		var scene: Node3D = await _at(width)
		_pull(scene, 0.4, 0.2)
		assert_almost_eq(_size(scene).x, width * 0.5, width * 0.01, "precondition")
		scene._on_hud_control("fit_view")
		_step(scene, 60)
		assert_almost_eq(_size(scene).x, width, 0.001, "%.0f m" % width)
		await _free(scene)


func test_back_does_not_put_an_old_scale_on_a_new_size() -> void:
	var scene: Node3D = await _at(60.0)
	_pull(scene, 0.4, 0.2)
	scene._on_hud_control("fit_view")
	_step(scene, 60)
	assert_eq(scene._back_undoes(), "fitting the view", "precondition")
	scene._on_hud_control("room_size_plus")
	_step(scene, 60)
	assert_ne(scene._back_undoes(), "fitting the view")
	await _free(scene)


func test_a_size_chosen_while_back_is_still_in_the_dark_is_the_size_seen() -> void:
	var scene: Node3D = await _at(60.0)
	_pull(scene, 0.4, 0.2)
	scene._on_hud_control("fit_view")
	_step(scene, 60)
	assert_eq(scene.go_back(), "")
	scene._on_hud_control("room_size_plus")
	_step(scene, 90)
	assert_almost_eq(_size(scene).x, 66.0, 0.001, "and not as the hands had it once")
	await _free(scene)


# --- both grips ------------------------------------------------------------------------

func test_every_room_can_be_made_a_model_on_a_table_within_reach() -> void:
	for width: float in [6.0, 60.0, 66.0]:
		var scene: Node3D = await _at(width)
		for i: int in 6:
			_pull(scene, 1.2, 0.1)
		assert_almost_eq(_size(scene).x, 0.3, 0.01, "%.0f m: the smallest" % width)
		var v: Node3D = scene._volumes[&"knowledge"]
		assert_lt(v.global_position.distance_to(HEAD), 2.5, "%.0f m: near the wearer" % width)
		for i: int in 8:
			_pull(scene, 0.1, 1.2)
		assert_almost_eq(_size(scene).x, 300.0, 1.0, "%.0f m: the largest" % width)
		await _free(scene)


# --- names, and getting about -------------------------------------------------------------

# With the wearer `metres` from a named node and facing it: [size of its letters to the eye,
# opacity], or [] if it has no title.
func _name_ahead(scene: Node3D, metres: float) -> Array:
	scene._vc_conn.client.ingest_text(JSON.stringify(
			{"type": "initialGraphLoad", "nodes": [{"id": 5, "label": "Named"}], "edges": []}))
	var node: Vector3 = scene._content_xf(&"knowledge") * scene._sources[&"knowledge"].position_of(5)
	scene._find_xr_camera().global_position = node + Vector3(0.0, 0.0, metres)
	scene._update_proximity_labels()
	for anchor: Node3D in scene._label_pool:
		var title: Label3D = anchor.get_node("Title")
		if anchor.visible and title.text == "Named":
			return [title.font_size * title.pixel_size / metres, title.modulate.a]
	return []


func test_a_name_in_a_large_room_is_as_large_to_the_eye_as_in_the_smallest() -> void:
	var small: Node3D = await _at(6.0)
	var near: Array = _name_ahead(small, 1.0)
	assert_almost_eq(near[0], 0.0192, 1.0e-4)
	assert_eq(near[1], 1.0)
	assert_eq(_name_ahead(small, 1.6), [], "the smallest room is as it was")
	await _free(small)
	var large: Node3D = await _at(60.0)
	for metres: float in [2.0, 5.0, 10.0]:
		var far: Array = _name_ahead(large, metres)
		assert_almost_eq(far[0], near[0], 1.0e-4, "%.0f m" % metres)
		assert_eq(far[1], 1.0)
	assert_lt(_name_ahead(large, 14.0)[1], 0.3, "it fades as it did at 1.4 m")
	assert_eq(_name_ahead(large, 15.5), [])
	assert_almost_eq(float(_name_ahead(large, 0.8)[0]) * 0.8, 0.0192, 1.0e-4, "a near one is no larger")
	await _free(large)


func test_the_wearers_text_size_holds_in_every_room() -> void:
	for width: float in [6.0, 60.0]:
		var scene: Node3D = await _at(width)
		scene._label_text_scale = 1.0
		assert_almost_eq(_name_ahead(scene, 1.0)[0], 0.0192, 1.0e-4)
		scene._on_hud_control("label_text_plus")
		assert_almost_eq(_name_ahead(scene, 1.0)[0], 0.0240, 1.0e-4, "%.0f m" % width)
		await _free(scene)


func test_a_room_pulled_large_by_hand_has_its_names_too() -> void:
	var scene: Node3D = await _at(6.0)
	for i: int in 2:
		_pull(scene, 0.2, 0.2 * sqrt(10.0))
	assert_almost_eq(_size(scene).x, 60.0, 1.0, "precondition")
	assert_almost_eq(_name_ahead(scene, 9.0)[0], 0.0192, 1.0e-4)
	await _free(scene)


func test_outside_a_room_names_flight_and_teleports_are_as_ever() -> void:
	var scene: Node3D = await _in_scene()
	assert_eq(scene._room_width_now(), 0.0)
	assert_eq(RoomSize.grown(0.0), 1.0)
	assert_eq(RoomSize.flight(0.0, 1.0), 1.5)
	assert_eq(RoomSize.hop_reach(0.0), 6.0)
	assert_eq(RoomSize.veil(0.0), 90.0)
	await _free(scene)


func test_a_full_push_crosses_every_room_in_the_same_time_and_a_light_one_stays_slow() -> void:
	for width: float in [6.0, 30.0, 60.0, 66.0]:
		assert_almost_eq(width / RoomSize.flight(width, 1.0), 4.0, 1.0e-4, "%.0f m" % width)
	assert_lt(RoomSize.flight(60.0, 0.2), 2.1)
	assert_eq(RoomSize.flight(300.0, 1.0), 16.5, "the others can still be shown it")
	for spec: Array in [[6.0, 1.5], [60.0, 15.0]]:
		var scene: Node3D = await _at(spec[0])
		var origin: Node3D = scene.get_node("XROrigin3D")
		var from: Vector3 = origin.global_position
		(_trackers[LEFT] as XRControllerTracker).set_input(&"primary", Vector2(0.0, 1.0))
		_aim(scene, LEFT, Vector3(0.0, 1.2, 0.0), Vector3(0.0, 9.0, 0.5))
		scene._fly(0.1)
		assert_almost_eq(origin.global_position.distance_to(from), float(spec[1]) * 0.1, 0.001, "%.0f m" % spec[0])
		(_trackers[LEFT] as XRControllerTracker).set_input(&"primary", Vector2.ZERO)
		await _free(scene)


func test_a_push_into_the_corner_is_no_faster() -> void:
	var scene: Node3D = await _at(60.0)
	var origin: Node3D = scene.get_node("XROrigin3D")
	var from: Vector3 = origin.global_position
	_aim(scene, LEFT, Vector3(0.0, 1.2, 0.0), Vector3(0.0, 9.0, 0.5))
	(_trackers[LEFT] as XRControllerTracker).set_input(&"primary", Vector2(1.0, 1.0))
	assert_almost_eq(scene._fly(0.1), 15.0, 0.001)
	assert_almost_eq(origin.global_position.distance_to(from), 1.5, 0.001)
	(_trackers[LEFT] as XRControllerTracker).set_input(&"primary", Vector2.ZERO)
	await _free(scene)


func test_a_hand_that_is_lost_with_its_stick_pushed_flies_nobody() -> void:
	var scene: Node3D = await _at(60.0)
	var origin: Node3D = scene.get_node("XROrigin3D")
	_aim(scene, LEFT, Vector3(0.0, 1.2, 0.0), Vector3(0.0, 9.0, 0.5))
	var hand: XRControllerTracker = _trackers[LEFT]
	hand.set_input(&"primary", Vector2(0.0, 1.0))
	assert_almost_eq(scene._fly(0.1), 15.0, 0.001, "precondition")
	var from: Vector3 = origin.global_position
	_lose(LEFT)
	assert_true(scene.left_controller.get_is_active(), "the controller still counts as there")
	assert_eq(scene.left_controller.get_vector2("primary"), Vector2(0.0, 1.0), "and its push stands")
	assert_eq(scene._fly(0.1), 0.0)
	assert_eq(origin.global_position, from)
	_aim(scene, LEFT, Vector3(0.0, 1.2, 0.0), Vector3(0.0, 9.0, 0.5))
	assert_almost_eq(scene._fly(0.1), 15.0, 0.001, "found again, it flies on")
	hand.set_input(&"primary", Vector2.ZERO)
	await _free(scene)


func test_the_edge_of_the_view_darkens_only_in_fast_flight() -> void:
	for spec: Array in [[6.0, false], [60.0, true]]:
		var scene: Node3D = await _at(spec[0])
		var dark := func() -> bool: return scene._tunnel.quad != null and scene._tunnel.quad.visible
		_aim(scene, LEFT, Vector3(0.0, 1.2, 0.0), Vector3(0.0, 9.0, 0.5))
		(_trackers[LEFT] as XRControllerTracker).set_input(&"primary", Vector2(0.0, 1.0))
		scene._update_locomotion(0.016)
		assert_lt(scene._tunnel.strength, 0.1, "never at once")
		for i: int in 20:
			scene._update_locomotion(0.016)
		assert_eq(dark.call(), spec[1], "%.0f m" % spec[0])
		(_trackers[LEFT] as XRControllerTracker).set_input(&"primary", Vector2.ZERO)
		for i: int in 20:
			scene._update_locomotion(0.016)
		assert_false(dark.call(), "gone when one stands")
		await _free(scene)


func test_a_teleport_and_the_veil_reach_as_far_as_the_room_asks() -> void:
	var scene: Node3D = await _at(60.0)
	assert_almost_eq(RoomSize.hop_reach(scene._room_width_now()), 60.0, 0.01)
	var aim := Transform3D(Basis(Vector3.RIGHT, deg_to_rad(-5.0)), Vector3(0.0, 1.2, 0.0))
	assert_true(scene._stick._floor_point(aim, 0.0, RoomSize.hop_reach(scene._room_width_now())).is_finite(), "14 m off")
	assert_eq(scene._room._reach_m, RoomSize.veil(scene._room_corner()))
	assert_gt(scene._room._reach_m, scene._room_corner())
	await _free(scene)


func test_a_new_server_that_cannot_be_read_does_not_leave_the_old_ones_size() -> void:
	var scene: Node3D = await _in_scene()
	var parity: Node = scene._parity
	var read := func(result: int, code: int, text: String) -> void:
		parity._on_visual_get_completed(result, code, PackedStringArray(), text.to_utf8_buffer())
	var ok: int = HTTPRequest.RESULT_SUCCESS
	for failed: Array in [[HTTPRequest.RESULT_CANT_CONNECT, 0, ""], [ok, 401, "Authentication required"], [ok, 200, "{not json"]]:
		read.call(ok, 200, '{"headset":{"roomWidthM":42}}')
		assert_eq(scene._portals.room_width, 42.0)
		parity.on_backend_switched()
		read.callv(failed)
		assert_eq(scene._portals.room_width, RoomSize.default_width(), str(failed))
		assert_true(parity._visual_wanted, "and it is asked again")
	XrPrefs.set_number(XrPrefs.KEY_ROOM_WIDTH, 12.0)
	parity.on_backend_switched()
	read.call(ok, 500, "")
	assert_eq(scene._portals.room_width, 12.0, "one's own size is one's own on every server")
	await _free(scene)


# The stick forward with the wand at `from`, aimed at the floor `ahead` metres before the head;
# then let go. Where the wearer has gone, along the floor.
func _hop(scene: Node3D, ahead: float) -> Vector3:
	var origin: Node3D = scene.get_node("XROrigin3D")
	var head: Vector3 = scene._find_xr_camera().global_position
	var from := Vector3(head.x, 1.2, head.z)
	(_trackers[RIGHT] as XRControllerTracker).profile = "/interaction_profiles/oculus/touch_controller"
	_aim(scene, RIGHT, from, Vector3(head.x, 0.0, head.z - ahead))
	(_trackers[RIGHT] as XRControllerTracker).set_input(&"primary", Vector2(0.0, 1.0))
	scene._update_stick()
	(_trackers[RIGHT] as XRControllerTracker).set_input(&"primary", Vector2.ZERO)
	scene._update_stick()
	_step(scene, 60)  # through the dark
	assert_false(scene._portals.is_transitioning())
	assert_eq(origin.global_position.y, 0.0, "the height never changes")
	return scene._find_xr_camera().global_position - head


func test_a_teleport_goes_from_wall_to_wall_and_not_through_one() -> void:
	var scene: Node3D = await _at(60.0)
	assert_almost_eq(_hop(scene, 29.0).z, -29.0, 0.1, "to the wall ahead, beyond what 3 degrees would reach")
	assert_almost_eq(_hop(scene, 2.0).z, 0.0, 0.001, "but not through it")
	var origin: Node3D = scene.get_node("XROrigin3D")
	origin.global_position.z += 58.0
	assert_almost_eq(_hop(scene, 58.0).z, -58.0, 0.2, "from one wall to the other")
	assert_almost_eq(_hop(scene, 1000.0).z, 0.0, 0.001)
	origin.global_position.z -= 10.0
	assert_false(scene._portals.within_walls(scene._find_xr_camera().global_position), "precondition: flown out")
	origin.rotation.y = 0.0
	assert_almost_eq(_hop(scene, 5.0).z, -5.0, 0.1, "outside, no wall keeps one from going about")
	await _free(scene)


# --- as after pulling the smallest room to ten times by hand ----------------------------

# What the eye gets from a room: how large its things are, in metres of the world.
func _look(scene: Node3D) -> Dictionary:
	_step(scene, 4)
	var out := {"room": _size(scene).x}
	for vid: StringName in scene._sources:
		var src: Object = scene._sources[vid]
		var v: Node3D = scene._volumes[vid]
		if src != null and "node_radius" in src:
			src.update_node_radius(v.bounds * v.global_basis.get_scale().x, 1.0)
			out["radius %s" % vid] = src.node_radius
		if vid != scene._entered_volume():
			out["portal %s" % vid] = v.bounds.x * v.global_basis.get_scale().x
	return out


func test_the_default_looks_as_the_smallest_pulled_to_ten_times() -> void:
	var by_hand: Node3D = await _at(6.0)
	for i: int in 2:
		_pull(by_hand, 0.2, 0.2 * sqrt(10.0))
	var hand: Dictionary = _look(by_hand)
	var set_so: Node3D = await _at(60.0)
	var now: Dictionary = _look(set_so)
	assert_almost_eq(hand["room"], 60.0, 0.1, "precondition")
	assert_gt(hand.size(), 4)
	for what: String in hand:
		assert_almost_eq(now[what], hand[what], absf(hand[what]) * 0.01, what)
	var middle: float = by_hand._volumes[&"knowledge"].global_position.y
	assert_almost_eq(set_so._volumes[&"knowledge"].global_position.y, middle, 0.5, "as much of it below the floor")
	await _free(by_hand)
	await _free(set_so)


# --- what has to keep up with the room ----------------------------------------------------

func test_portals_stand_outside_the_room_and_apart_at_every_size() -> void:
	for width: float in [6.0, 60.0, 66.0]:
		var scene: Node3D = await _at(width)
		var P: Script = scene._portals.get_script()
		var room: Node3D = scene._volumes[&"knowledge"]
		var ids: Array = scene._portals.portal_ids()
		assert_eq(ids.size(), 2)
		for id: StringName in ids:
			var q: Node3D = scene._volumes[id]
			var extents: Vector3 = q.bounds * q.basis.get_scale()
			assert_almost_eq(extents.x / width, q.bounds.x / 6.0, 0.001, "%.0f m: seen as large as ever" % width)
			assert_false(P.boxes_intersect(room.transform, room.bounds, q.transform, extents))
		var a: Node3D = scene._volumes[ids[0]]
		var b: Node3D = scene._volumes[ids[1]]
		assert_false(P.boxes_intersect(a.transform, a.bounds * a.basis.get_scale(), b.transform, b.bounds * b.basis.get_scale()))
		await _free(scene)


func test_leaving_puts_the_boxes_back_to_their_own_size() -> void:
	var scene: Node3D = await _in_scene()
	var was := {}
	for vid: StringName in scene._volumes:
		was[vid] = [scene._volumes[vid].transform, scene._volumes[vid].bounds]
	_enter(scene)
	assert_true(scene.leave_volume_space())
	_step(scene, 60)
	for vid: StringName in was:
		assert_true(scene._volumes[vid].transform.is_equal_approx(was[vid][0]), vid)
		assert_true(scene._volumes[vid].bounds.is_equal_approx(was[vid][1]), vid)
	assert_eq(scene._room_corner(), 0.0)
	await _free(scene)


func test_a_portal_can_be_pointed_at_from_the_middle_of_every_room() -> void:
	for width: float in [6.0, 60.0, 66.0]:
		var scene: Node3D = await _at(width)
		for id: StringName in scene._portals.portal_ids():
			var at: Vector3 = scene._volumes[id].global_position
			assert_eq(scene._pick_frame(HEAD, at - HEAD).get("volume", &""), id, "%.0f m" % width)
		await _free(scene)


func test_the_rays_reach_from_corner_to_corner_and_never_less_than_before() -> void:
	assert_eq(RoomSize.ray_reach(0.0), 30.0)
	var small: Node3D = await _at(6.0)
	assert_eq(RoomSize.ray_reach(small._room_corner()), 30.0)
	var large: Node3D = await _at(60.0)
	assert_almost_eq(RoomSize.ray_reach(large._room_corner()), 90.0, 0.01)
	assert_almost_eq(RoomSize.hold_reach(large._room_corner()), 90.0, 0.01)
	_pull(large, 1.0, 0.1)
	assert_eq(RoomSize.ray_reach(large._room_corner()), 30.0, "made small by hand")
	await _free(small)
	await _free(large)


func test_a_large_room_opens_in_the_dark_whatever_the_motion_setting() -> void:
	for spec: Array in [[6.0, false], [60.0, true]]:
		var scene: Node3D = await _in_scene()
		scene.set_server_room_width(spec[0])
		scene._portals.reduced_motion = false
		assert_true(scene.enter_volume_space(&"knowledge"))
		assert_eq(scene._portals.is_transitioning(), spec[1], "%.0f m" % spec[0])
		await _free(scene)


func test_a_node_at_the_far_wall_is_picked_and_held_where_it_is() -> void:
	var scene: Node3D = await _at(66.0)
	_step(scene, 60)
	var client: RefCounted = scene._vc_conn.client
	var far: int = -1
	var at := Vector3.ZERO
	for id: int in [5, 6, 7, 8]:
		var w: Vector3 = scene._content_xf(&"knowledge") * client.node_position(id)
		if scene._pick_volume_node(HEAD, w - HEAD).get("node_id", -1) == id and w.distance_to(HEAD) > at.distance_to(HEAD):
			far = id
			at = w
	assert_gt(at.distance_to(HEAD), 30.0, "a node further off than the rays reached before")
	assert_true(scene._begin_grab(1, &"knowledge", far, HEAD, Basis.looking_at(at - HEAD)))
	assert_almost_eq(scene._grab_dist[1], at.distance_to(HEAD), 0.01, "and it does not leap to the hand")
	await _free(scene)
