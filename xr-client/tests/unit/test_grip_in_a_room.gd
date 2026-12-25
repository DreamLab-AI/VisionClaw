extends "res://tests/unit/xr_rig.gd"

# Both grips move, turn and scale the room one is in, as they do the ring (ADR-2166 item 4):
# the real GraphScene frame loop with scripted wands.

const HEAD := Vector3(0.0, 1.6, 0.0)
const STAGE := {"metres_per_unit": 2.0, "focus": Vector3(0.0, 1.0, -6.0)}
const ROOMS := ["knowledge", "ontology", "merged"]


func _in_scene() -> Node3D:
	var scene: Node3D = await _make_scene()
	_seed(scene)
	scene._start.settle()
	scene.hud.visible = false
	# The smallest room, whose portals have their own size. The others are in test_room_size.gd.
	scene.set_server_room_width(6.0)
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.transform = Transform3D(Basis.IDENTITY, HEAD)
	return scene


# "merged" is the scanned scene's space (ADR-2178), here with the knowledge box as its stage.
func _enter(scene: Node3D, room: String) -> void:
	if room == "merged":
		var stage: Dictionary = STAGE.duplicate()
		stage["content"] = AABB(Vector3(-5.0, 0.0, -8.0), Vector3(10.0, 4.0, 12.0))
		var cam: Node3D = scene._find_xr_camera()
		assert_true(scene._portals.enter_merged(&"knowledge", &"ontology", stage, 1.0, cam.global_position,
				-cam.global_basis.z, (scene.get_node("XROrigin3D") as Node3D).global_position.y))
	else:
		assert_true(scene.enter_volume_space(StringName(room)))
	_step(scene, 60)
	assert_false(scene._portals.is_transitioning())


func _leave(scene: Node3D) -> void:
	assert_true(scene.leave_volume_space())
	_step(scene, 60)


func _hands_at(scene: Node3D, l: Vector3, r: Vector3) -> void:
	_aim(scene, LEFT, l, l + Vector3(0.0, 9.0, -1.0))
	_aim(scene, RIGHT, r, r + Vector3(0.0, 9.0, -1.0))


# Both grips closed, the hands moved twice as far apart, tilted and carried, the grips opened.
func _seize(scene: Node3D, by: float = 2.0) -> void:
	_hands_at(scene, Vector3(-0.2, 1.2, -0.3), Vector3(0.2, 1.2, -0.3))
	_step(scene)
	for h: int in 2:
		_grip(h, 1.0)
	_step(scene, 2)
	var reach: Vector3 = Vector3(0.16, 0.0, 0.12) * by
	var mid := Vector3(0.1, 1.3, -0.4)
	_hands_at(scene, mid - reach, mid + reach)
	_step(scene, 2)
	for h: int in 2:
		_grip(h, 0.0)
	_step(scene, 2)


func _scale_of(scene: Node3D) -> float:
	return scene._arrangement.global_basis.get_scale().x


func _fit(scene: Node3D) -> void:
	scene._on_hud_control("fit_view")
	_step(scene, 60)


# --- the gesture -----------------------------------------------------------------------

func test_both_grips_scale_turn_and_move_every_kind_of_room() -> void:
	for room: String in ROOMS:
		var scene: Node3D = await _in_scene()
		_enter(scene, room)
		var v: Node3D = scene._volumes[scene._entered_volume()]
		var was: Transform3D = v.global_transform
		_seize(scene)
		assert_almost_eq(v.global_basis.get_scale().x, 2.0, 0.01, "%s: hands twice as far apart" % room)
		assert_almost_eq((v.global_basis.orthonormalized() * was.basis.orthonormalized().inverse()).get_euler().y,
				-atan2(0.12, 0.16), 0.01, "%s: turned as the hands turned" % room)
		assert_gt(v.global_position.distance_to(was.origin), 0.05, "%s: and carried" % room)
		for vid: StringName in scene._portals.portal_ids():
			assert_almost_eq(scene._volumes[vid].global_basis.get_scale().x, 2.0, 0.01, "%s: its portals with it" % room)
		await _free(scene)


func test_not_while_the_view_is_dark_for_a_change() -> void:
	var scene: Node3D = await _in_scene()
	scene._reduced_motion = true
	scene._portals.reduced_motion = true
	_hands_at(scene, Vector3(-0.2, 1.2, -0.3), Vector3(0.2, 1.2, -0.3))
	assert_true(scene.enter_volume_space(&"ontology"))
	for h: int in 2:
		_grip(h, 1.0)
	_step(scene, 3)
	assert_true(scene._portals.is_transitioning(), "precondition")
	assert_false(scene._two_hand_active)
	_step(scene, 60)
	assert_false(scene._two_hand_active, "nor by grips that were closed before it was there")
	_close_again(scene)
	assert_true(scene._two_hand_active)
	scene.leave_volume_space()
	_step(scene)
	assert_false(scene._two_hand_active, "and they let go of it when it goes")
	await _free(scene)


# --- about the middle of the boxes ----------------------------------------------------

# The middle of all boxes, as the boxes stand in the world.
func _middle(scene: Node3D) -> Vector3:
	var out := AABB()
	var first := true
	for v: Node3D in scene._arrangement.volumes():
		if v.is_closed or not v.visible_state:
			continue
		for i: int in 8:
			var at: Vector3 = v.transform * (AABB(-v.bounds * 0.5, v.bounds).get_endpoint(i))
			out = AABB(at, Vector3.ZERO) if first else out.expand(at)
			first = false
	return scene._arrangement.global_transform * out.get_center()


# In the wearer's own space: the hands `span` apart about one point, on a line `turn` from left to right.
func _both(scene: Node3D, span: float, turn: float) -> void:
	var rig: Transform3D = (scene.get_node("XROrigin3D") as Node3D).global_transform
	var half: Vector3 = Basis(Vector3.UP, turn) * Vector3(span * 0.5, 0.0, 0.0)
	_hands_at(scene, rig * (Vector3(0.0, 1.2, -0.3) - half), rig * (Vector3(0.0, 1.2, -0.3) + half))


func _gesture(scene: Node3D, span_to: float, turn_to: float) -> void:
	_both(scene, 0.2, 0.0)
	_step(scene)
	for h: int in 2:
		_grip(h, 1.0)
	_step(scene, 2)
	for i: int in range(1, 21):
		_both(scene, lerpf(0.2, span_to, i / 20.0), turn_to * i / 20.0)
		_step(scene)
	for h: int in 2:
		_grip(h, 0.0)
	_step(scene, 2)


func test_a_scaled_view_turns_and_scales_about_its_own_middle() -> void:
	for room: String in ["", "turned box"] + ROOMS:
		for away: float in [0.0, 3.0, 10.0]:
			var scene: Node3D = await _in_scene()
			if room == "turned box":
				scene._arrangement.move_volume(&"ontology", Transform3D(Basis.from_euler(Vector3(0.3, 0.9, 0.2)), Vector3(1.9, 1.0, 0.4)))
			(scene.get_node("XROrigin3D") as Node3D).global_position = Vector3(away, 0.0, 0.0)
			if room in ROOMS:
				_enter(scene, room)
			var head: Vector3 = scene._find_xr_camera().global_position
			var v: Node3D = scene._volumes[scene._entered_volume() if room in ROOMS else &"ontology"]
			var was: Vector3 = _middle(scene)
			_gesture(scene, 0.6, 0.0)
			assert_almost_eq(_scale_of(scene), 3.0, 0.01, "precondition")
			assert_almost_eq(_middle(scene), was, Vector3.ONE * 0.01, "'%s' from %s m: scaled where it is" % [room, away])
			var box: float = v.global_position.distance_to(head)
			_gesture(scene, 0.2, PI * 0.5)
			assert_almost_eq(_scale_of(scene), 3.0, 0.01)
			assert_almost_eq(_middle(scene), was, Vector3.ONE * 0.01, "'%s' from %s m: turned where it is" % [room, away])
			if room == "ontology":  # the review's cases: 1.7, 10.2 and 30.0 m before the pivot took the scale
				assert_almost_eq(box, 2.4, 0.1)
				assert_almost_eq(v.global_position.distance_to(head), 3.8, 0.1, "wherever the wearer came in")
			_gesture(scene, 0.1, -PI * 0.75)  # past the point where the gesture begins its frame anew
			assert_almost_eq(_middle(scene), was, Vector3.ONE * 0.02, "'%s' from %s m: and halved, turned back further" % [room, away])
			await _free(scene)


# --- grips that stay closed -------------------------------------------------------------

func _close_again(scene: Node3D) -> void:
	_grip(LEFT, 0.0)
	_step(scene, 2)
	_grip(LEFT, 1.0)
	_step(scene, 2)


# Takes the view with both grips and moves it, and keeps them closed.
func _seize_and_hold(scene: Node3D) -> void:
	_both(scene, 0.2, 0.0)
	for h: int in 2:
		_grip(h, 0.0)
	_step(scene, 2)
	for h: int in 2:
		_grip(h, 1.0)
	_step(scene, 2)
	_both(scene, 0.4, 0.3)
	_step(scene, 2)
	assert_true(scene._two_hand_active, "precondition")


func test_grips_held_through_leaving_or_changing_a_room_take_nothing() -> void:
	for how: String in ["leave", "swap", "enter without a dim", "fit", "back"]:
		var scene: Node3D = await _in_scene()
		if how != "enter without a dim":
			_enter(scene, "ontology")
		_seize_and_hold(scene)
		match how:
			"leave":
				assert_true(scene.leave_volume_space())
			"swap":
				assert_true(scene.enter_volume_space(&"knowledge"))
			"enter without a dim":
				scene._arrangement.transform = Transform3D.IDENTITY
				scene._portals.reduced_motion = false
				assert_true(scene.enter_volume_space(&"ontology"))
				assert_false(scene._portals.is_transitioning(), "precondition: it eases")
			"fit":
				scene._on_hud_control("fit_view")
			"back":
				assert_eq(scene.go_back(), "")
		_step(scene, 60)
		assert_false(scene._two_hand_active, how)
		var there: Transform3D = scene._arrangement.transform
		_both(scene, 0.8, -0.5)
		_step(scene, 5)
		assert_eq(scene._arrangement.transform, there, "%s: the hands move nothing" % how)
		_close_again(scene)
		assert_true(scene._two_hand_active, "%s: closed anew, they do" % how)
		assert_true(scene._arrangement.transform.is_equal_approx(there), "%s: from where it stands" % how)
		await _free(scene)


func test_taking_the_headset_off_or_losing_its_focus_ends_the_gesture_without_a_jump() -> void:
	for room: String in ["", "ontology"]:
		for how: String in ["focus", "pause", "off"]:
			var scene: Node3D = await _in_scene()
			if room != "":
				_enter(scene, room)
			_seize_and_hold(scene)
			var there: Transform3D = scene._arrangement.transform
			match how:
				"focus":
					scene._set_hands_focus(false)
				"pause":
					scene._notification(Node.NOTIFICATION_APPLICATION_PAUSED)
				"off":
					scene._on_worn(false)
			assert_false(scene._two_hand_active, "%s: at once, since no more frames may come" % how)
			_step(scene, 2)
			_close_again(scene)
			_both(scene, 1.0, 1.0)
			_step(scene, 2)
			assert_eq(scene._arrangement.transform, there, "%s: grips worked meanwhile move nothing" % how)
			match how:
				"focus":
					scene._set_hands_focus(true)
				"pause":
					scene._notification(Node.NOTIFICATION_APPLICATION_RESUMED)
				"off":
					scene._on_worn(true)
			_step(scene, 3)
			_both(scene, 0.3, -1.0)
			_step(scene, 3)
			assert_false(scene._two_hand_active)
			assert_eq(scene._arrangement.transform, there, "'%s' %s: where it was left" % [room, how])
			_close_again(scene)
			assert_true(scene._two_hand_active, "closed anew they take it")
			assert_true(scene._arrangement.transform.is_equal_approx(there), "without a jump")
			await _free(scene)


func test_a_wand_that_is_lost_has_not_opened_its_grip() -> void:
	for reads: float in [0.0, 1.0]:  # what a runtime gives for the grip of a wand it cannot see
		var scene: Node3D = await _in_scene()
		_enter(scene, "ontology")
		_seize_and_hold(scene)
		scene._end_two_hand()
		var there: Transform3D = scene._arrangement.transform
		for hand: int in 2:
			_lose(hand)
			_grip(hand, reads)
			_step(scene, 3)
			_grip(hand, 1.0)
			_both(scene, 0.8, -0.5)
			_step(scene, 3)
			assert_false(scene._two_hand_active, "found again with its grip closed all along")
			assert_eq(scene._arrangement.transform, there)
		_close_again(scene)
		assert_true(scene._two_hand_active, "opened in sight, it counts")
		await _free(scene)


# Both grips opened, then closed.
func _squeeze(scene: Node3D) -> void:
	for v: float in [0.0, 1.0]:
		for h: int in 2:
			_grip(h, v)
		_step(scene, 2)


func test_a_sensor_that_never_says_worn_again_does_not_keep_the_gesture_off() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	_seize_and_hold(scene)
	var there: Transform3D = scene._arrangement.transform
	scene._on_worn(false)
	_squeeze(scene)
	_both(scene, 0.9, 1.0)
	_step(scene, 3)
	assert_false(scene._two_hand_active, "the squeeze that shows somebody is there takes nothing")
	assert_eq(scene._arrangement.transform, there)
	_squeeze(scene)
	assert_true(scene._two_hand_active, "the next one does")
	assert_true(scene._arrangement.transform.is_equal_approx(there), "without a jump")
	scene._on_worn(false)
	assert_false(scene._two_hand_active, "and the sensor is still heard")
	await _free(scene)


func test_nothing_less_than_a_seen_squeeze_of_both_hands_counts_as_wearing() -> void:
	for how: String in ["one hand", "only one closes", "never opened", "one after the other", "no focus", "paused", "lost between", "off again between"]:
		var scene: Node3D = await _in_scene()
		_enter(scene, "ontology")
		_seize_and_hold(scene)
		var there: Transform3D = scene._arrangement.transform
		scene._on_worn(false)
		match how:
			"one hand":
				for i: int in 3:
					_close_again(scene)
			"only one closes":
				for closes: int in 2:
					for h: int in 2:
						_grip(h, 0.0)
					_step(scene, 2)
					_grip(closes, 1.0)
					_step(scene, 2)
				assert_false(scene._worn, how)
				_grip(LEFT, 1.0)
				scene._on_worn(false)
			"never opened":
				_step(scene, 20)
			"one after the other":
				for h: int in 2:
					_grip(h, 0.0)
					_step(scene, 2)
					_grip(h, 1.0)
					_step(scene, 2)
			"no focus":
				scene._xr_focused = false
				_squeeze(scene)
				scene._xr_focused = true
			"paused":
				scene._app_paused = true
				_squeeze(scene)
				scene._app_paused = false
			"lost between", "off again between":
				for h: int in 2:
					_grip(h, 0.0)
				_step(scene, 2)
				if how == "lost between":
					_lose(LEFT)
				else:
					scene._on_worn(false)
					for h: int in 2:
						_grip(h, 1.0)
				_step(scene, 2)
				for h: int in 2:
					_grip(h, 1.0)
				_both(scene, 0.4, 0.3)
				_step(scene, 2)
		assert_false(scene._worn, how)
		_close_again(scene)
		_both(scene, 0.9, 1.0)
		_step(scene, 3)
		assert_eq(scene._arrangement.transform, there, "%s: nothing moves" % how)
		await _free(scene)


func test_another_server_finds_every_room_at_its_own_size() -> void:
	var scene: Node3D = await _in_scene()
	for room: String in ROOMS:
		_enter(scene, room)
		_seize(scene)
		_leave(scene)
	_enter(scene, "ontology")
	_seize_and_hold(scene)
	scene.use_server()
	_step(scene, 60)
	if scene._portals.is_entered():
		_leave(scene)
	for h: int in 2:
		_grip(h, 0.0)
	_step(scene, 2)
	for room: String in ROOMS:
		_enter(scene, room)
		assert_almost_eq(_scale_of(scene), 1.0, 0.001, room)
		_leave(scene)
	# The scanned scene's room needs no server, so the wearer may still stand in one.
	scene._portals.offline_check = Callable()
	for after: float in [1.0, 0.15]:  # at rest, and while the view still clears
		_enter(scene, "ontology")
		_seize(scene)
		_leave(scene)
		assert_true(scene.enter_volume_space(&"ontology"))
		while scene._portals._phase != scene._portals.Phase.DIM_IN:
			_step(scene)
		if after == 1.0:
			_step(scene, 60)
		assert_almost_eq(_scale_of(scene), 2.0, 0.01, "precondition")
		scene._portals.forget_by_hand()
		assert_almost_eq(_scale_of(scene), 2.0, 0.01, "not in the light")
		_step(scene, 60)
		assert_true(scene._portals.is_entered())
		assert_almost_eq(_scale_of(scene), 1.0, 0.001, "put back round the wearer")
		_leave(scene)
	await _free(scene)


# --- what is open meanwhile -------------------------------------------------------------

func test_an_approval_that_opens_while_the_room_moves_stays_under_the_hand() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	scene.hud.visible = true
	scene.summon_hud()
	_seize_and_hold(scene)
	var c: Array = await _open_case(scene)
	var card: Vector3 = _hud_point(scene, c[0])
	var scaled: float = _scale_of(scene)
	_both(scene, 0.9, -0.4)
	_step(scene, 3)
	assert_gt(_scale_of(scene), scaled, "the room goes on moving")
	assert_eq(_hud_point(scene, c[0]), card, "and the card does not")
	# One hand opens and goes to the button, the other is still closed.
	_grip(RIGHT, 0.0)
	_step(scene, 2)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 3)
	assert_eq(_hud_point(scene, c[0]), card)
	assert_false(scene._two_hand_active)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	_trigger(RIGHT, 0.0)
	_step(scene, 2)
	assert_eq((c[1] as Array).size(), 1, "and it takes the press")
	assert_eq(_hud_point(scene, c[0]), card)
	await _free(scene)


func test_an_open_menu_stands_still_while_its_node_goes_with_the_room() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	var v: Node3D = scene._volumes[&"ontology"]
	var node := func() -> Vector3: return v.world_from_content(scene._vc_conn.node_position(7))
	scene._radial_node_id = 7
	scene._radial_vol = &"ontology"
	scene.open_menu([{"label": "Close", "action": "close"}], node.call(), "A node")
	_step(scene, 2)
	var menu: Transform3D = scene._radial.global_transform
	var was: Vector3 = node.call()
	_seize_and_hold(scene)
	assert_true(scene._radial.visible)
	assert_eq(scene._radial.global_transform, menu)
	assert_gt(node.call().distance_to(was), 0.1, "precondition: the node has moved")
	assert_eq(scene._room_marks.menu_node, 7, "the ring says whose menu it is")
	var ring: Vector3 = scene._mark_place(7)[0]
	assert_almost_eq(ring, node.call(), Vector3.ONE * 0.001, "and is at the node")
	await _free(scene)


func test_nothing_moves_on_by_itself_after_the_grips_open() -> void:
	for reduced: bool in [true, false]:
		var scene: Node3D = await _in_scene()
		scene._reduced_motion = reduced
		scene._portals.reduced_motion = reduced
		_enter(scene, "ontology")
		_seize(scene)
		var left_at: Transform3D = scene._volumes[&"ontology"].global_transform
		var drawn: Transform3D = scene._content_xf(&"ontology")
		for i: int in 60:
			_step(scene)
			if scene._volumes[&"ontology"].global_transform != left_at or not scene._content_xf(&"ontology").is_equal_approx(drawn):
				fail_test("reduced %s: still moving %d frames later" % [reduced, i])
				break
		assert_false(scene._portals.is_transitioning(), "nor is it dimmed")
		await _free(scene)


# --- kept, and put back ----------------------------------------------------------------

func test_a_room_is_found_as_it_was_left_and_the_ring_never_changes() -> void:
	for room: String in ROOMS:
		var scene: Node3D = await _in_scene()
		scene._arrangement.transform = Transform3D(Basis(Vector3.UP, 0.3).scaled(Vector3.ONE * 0.7), Vector3(0.2, 0.0, 0.1))
		var ring: Dictionary = scene._arrangement.snapshot()
		_enter(scene, room)
		_seize(scene)
		var v: Node3D = scene._volumes[scene._entered_volume()]
		var left_at: Transform3D = v.global_transform
		_leave(scene)
		assert_eq(scene._arrangement.snapshot(), ring, "%s: the ring as it was" % room)
		_enter(scene, room)
		assert_true(v.global_transform.is_equal_approx(left_at), "%s: as it was left" % room)
		_leave(scene)
		assert_eq(scene._arrangement.snapshot(), ring)
		await _free(scene)


func test_a_changed_room_comes_in_the_dark_where_others_ease() -> void:
	var scene: Node3D = await _in_scene()
	scene._reduced_motion = false
	scene._portals.reduced_motion = false
	assert_true(scene.enter_volume_space(&"ontology"))
	assert_false(scene._portals.is_transitioning(), "precondition: a room nobody has moved eases in")
	_step(scene, 60)
	_seize(scene)
	var left_at: Transform3D = scene._volumes[&"ontology"].global_transform
	_leave(scene)
	scene._portals.reduced_motion = false  # the comfort node has said its own by now
	assert_true(scene.enter_volume_space(&"ontology"))
	assert_true(scene._portals.is_transitioning())
	_step(scene, 60)
	assert_true(scene._volumes[&"ontology"].global_transform.is_equal_approx(left_at))
	await _free(scene)


func test_each_room_keeps_its_own() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	_seize(scene, 2.0)
	_enter(scene, "knowledge")  # through its portal, without leaving
	assert_almost_eq(_scale_of(scene), 1.0, 0.001, "not the other room's size")
	_seize(scene, 0.5)
	_enter(scene, "ontology")
	assert_almost_eq(_scale_of(scene), 2.0, 0.01)
	_leave(scene)
	_enter(scene, "merged")
	assert_almost_eq(_scale_of(scene), 1.0, 0.001, "nor has the scanned scene's space its stage's")
	_leave(scene)
	_enter(scene, "knowledge")
	assert_almost_eq(_scale_of(scene), 0.5, 0.01)
	await _free(scene)


func test_a_room_entered_from_elsewhere_stands_to_the_wearer_as_before() -> void:
	var scene: Node3D = await _in_scene()
	var rig: Node3D = scene.get_node("XROrigin3D")
	var v: Node3D = scene._volumes[&"ontology"]
	_enter(scene, "ontology")
	_seize(scene)
	var seen: Transform3D = rig.global_transform.affine_inverse() * v.global_transform
	_leave(scene)
	rig.global_transform = Transform3D(Basis(Vector3.UP, 1.1), Vector3(4.0, 0.7, -3.0))
	_enter(scene, "ontology")
	assert_true((rig.global_transform.affine_inverse() * v.global_transform).is_equal_approx(seen),
			"round the wearer, not where they once stood")
	await _free(scene)


func test_fit_puts_a_room_back_in_the_dark_and_back_undoes_that() -> void:
	for room: String in ROOMS:
		var scene: Node3D = await _in_scene()
		_enter(scene, room)
		var v: Node3D = scene._volumes[scene._entered_volume()]
		var own: Transform3D = v.global_transform
		_seize(scene)
		var by_hand: Transform3D = v.global_transform
		scene._on_hud_control("fit_view")
		assert_eq(v.global_transform, by_hand, "not in the light")
		for i: int in 60:
			_step(scene)
			if v.global_transform != by_hand:
				assert_gt(scene._portals.fade_alpha(), 0.95, "%s: moved in the dark" % room)
				break
		_step(scene, 60)
		assert_true(v.global_transform.is_equal_approx(own), "%s: its own size and place" % room)
		assert_string_contains(str(scene.hud._back.get_meta("hint")), "fitting the view")
		assert_eq(scene.go_back(), "")
		_step(scene, 60)
		assert_true(v.global_transform.is_equal_approx(by_hand), "%s: Back undoes the Fit" % room)
		_leave(scene)
		_enter(scene, room)
		assert_true(v.global_transform.is_equal_approx(by_hand), "%s: which is remembered" % room)
		_fit(scene)
		_leave(scene)
		_enter(scene, room)
		assert_true(v.global_transform.is_equal_approx(own), "%s: and so is the Fit" % room)
		scene._on_hud_control("fit_view")
		assert_false(scene._portals.is_transitioning(), "nothing to put back: no dim")
		await _free(scene)


func test_fit_while_the_room_is_changing_says_so() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	_seize(scene)
	assert_true(scene.enter_volume_space(&"knowledge"))
	scene._on_hud_control("fit_view")
	assert_string_contains(scene.hud._notice_text, "Wait")
	_step(scene, 60)
	_enter(scene, "ontology")
	assert_almost_eq(_scale_of(scene), 2.0, 0.01, "and changed nothing")
	await _free(scene)


func test_the_rings_own_size_and_limits_are_apart_from_a_rooms() -> void:
	var scene: Node3D = await _in_scene()
	_seize(scene, 2.0)
	assert_almost_eq(_scale_of(scene), 2.0, 0.01, "precondition: the ring")
	# As a new graph leaves it: the next gesture measures from the size the ring has then.
	scene._manual_transform = false
	scene._manip_session_base_scale = -1.0
	scene._arrangement.scale = Vector3.ONE * 40.0
	_seize(scene, 2.0)
	_enter(scene, "ontology")
	_seize(scene, 0.5)
	assert_almost_eq(_scale_of(scene), 0.5, 0.01, "a room is measured against its own size")
	_leave(scene)
	assert_almost_eq(_scale_of(scene), 80.0, 0.5)
	assert_almost_eq(scene._manip_session_base_scale, 40.0, 0.01)
	await _free(scene)


func test_a_step_of_the_scanned_scenes_scale_keeps_what_the_hands_did() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "merged")
	_seize(scene)
	var rig: Node3D = scene.get_node("XROrigin3D")
	rig.global_position += Vector3(1.5, 0.0, -2.0)
	var v: Node3D = scene._volumes[&"knowledge"]
	var held: Transform3D = scene._arrangement.transform
	# The scene point under the wearer, on the level of the start.
	var start: float = scene._portals._user.y
	var under := func() -> Vector3:
		var at: Vector3 = scene._arrangement.transform.affine_inverse() * scene._find_xr_camera().global_position
		at.y = start
		return (v.transform.affine_inverse() * at) / scene._portals.viewer_scale()
	var was: Vector3 = under.call()
	assert_true(scene._portals.set_merged_scale(1.41, scene._find_xr_camera().global_position))
	_step(scene, 60)
	assert_true(scene._arrangement.transform.is_equal_approx(held), "turned and scaled as before the step")
	assert_almost_eq(under.call(), was, Vector3.ONE * 0.01, "over the same point of the scene")
	_leave(scene)
	_enter(scene, "merged")
	assert_almost_eq(_scale_of(scene), 2.0, 0.01)
	await _free(scene)


# --- the rest of the room --------------------------------------------------------------

func test_hover_grab_and_going_to_a_node_work_in_a_turned_and_scaled_room() -> void:
	for by: float in [0.4, 2.5]:
		var scene: Node3D = await _in_scene()
		scene._reduced_motion = false
		_enter(scene, "ontology")
		_seize(scene, by)
		var v: Node3D = scene._volumes[&"ontology"]
		var at: Vector3 = v.world_from_content(scene._vc_conn.node_position(7))  # as drawn
		var from: Vector3 = at + (HEAD - at).normalized() * 0.5
		_aim(scene, RIGHT, from, at)
		_aim(scene, LEFT, Vector3(0.0, 1.0, 0.5), Vector3(0.0, 9.0, 0.5))
		_step(scene, 3)
		assert_eq(int(scene._pick_volume_node(from, (at - from).normalized()).get("node_id", -1)), 7, "x%s: under the ray" % by)
		_trigger(RIGHT, 0.9)
		_step(scene, 30)
		assert_eq(scene._grab_id[RIGHT], 7, "x%s: in the hand" % by)
		var to: Vector3 = at + Vector3(0.1, 0.05, 0.0)
		_aim(scene, RIGHT, from + (to - at), to)
		_step(scene, 2)
		assert_almost_eq(v.world_from_content(scene._grab_target[RIGHT]), to, Vector3.ONE * 0.01,
				"x%s: carried as far as the hand went" % by)
		_trigger(RIGHT, 0.0)
		_step(scene, 2)
		scene._teleport_to_node(7)
		_step(scene, 100)
		var node: Vector3 = scene._teleport_target(scene._find_xr_origin(), 7).origin
		assert_almost_eq(node, scene._find_xr_origin().position, Vector3.ONE * 0.02, "x%s: before the node" % by)
		await _free(scene)


func test_the_floor_and_the_panel_stay_the_wearers() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	var rig: Node3D = scene.get_node("XROrigin3D")
	var rig_was: Transform3D = rig.global_transform
	var panel_was: Transform3D = (scene.hud.get_node("HudPanel") as Node3D).global_transform
	_seize(scene)
	assert_eq(rig.global_transform, rig_was, "the room moves, not the wearer")
	assert_eq((scene.hud.get_node("HudPanel") as Node3D).global_transform, panel_was)
	scene._travel_to(Vector3(1.0, 0.0, -1.0))
	_step(scene, 60)
	var head: Vector3 = scene._find_xr_camera().global_position
	assert_almost_eq(Vector2(head.x, head.z), Vector2(1.0, -1.0), Vector2.ONE * 0.001, "to the ring on the floor")
	assert_almost_eq(rig.global_position.y, rig_was.origin.y, 0.0001, "at the same height")
	await _free(scene)


func test_one_grip_still_moves_no_box_in_a_room() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	var portal: Node3D = scene._volumes[scene._portals.portal_ids()[0]]
	var was: Transform3D = portal.global_transform
	_aim(scene, LEFT, Vector3(0.0, 1.0, 0.5), Vector3(0.0, 9.0, 0.5))
	_aim(scene, RIGHT, Vector3(0.2, 1.2, 0.0), portal.global_position)
	_step(scene)
	_grip(RIGHT, 1.0)
	_step(scene, 30)
	_aim(scene, RIGHT, Vector3(0.2, 1.2, 0.0), portal.global_position + Vector3(1.0, 0.0, 0.0))
	_step(scene, 5)
	assert_null(scene._box_grab_ctrl)
	assert_eq(portal.global_transform, was)
	_grip(LEFT, 1.0)
	_step(scene, 2)
	assert_true(scene._two_hand_active, "the second grip takes the room, however late")
	await _free(scene)


func test_a_portal_swept_over_the_head_is_not_walked_into() -> void:
	var scene: Node3D = await _in_scene()
	_enter(scene, "ontology")
	scene._portals.walkthrough_enabled = true
	_step(scene, 5)
	assert_true(scene._portals.is_walkthrough_armed(), "precondition")
	var portal: Node3D = scene._volumes[scene._portals.portal_ids()[0]]
	scene._put_space(Transform3D(Basis.IDENTITY, HEAD - portal.global_position))
	_step(scene, 60)
	assert_eq(scene._entered_volume(), &"ontology")
	scene._put_space(Transform3D.IDENTITY)
	_step(scene, 5)
	assert_true(scene._portals.is_walkthrough_armed(), "clear of it, a step into one counts again")
	await _free(scene)


# --- other people ----------------------------------------------------------------------

class Presence:
	extends RefCounted
	var sent: Array = []

	func poll() -> void:
		pass

	func send_pose(hp: Vector3, hr: Quaternion, lp: Vector3, lr: Quaternion, rp: Vector3, rr: Quaternion, l: bool, r: bool) -> void:
		sent.append([hp, hr, lp, lr, rp, rr, l, r])


func test_others_and_the_wearer_see_each_other_where_they_stand_throughout() -> void:
	for room: String in ["", "ontology"]:
		var scene: Node3D = await _in_scene()
		var presence := Presence.new()
		scene._presence_client = presence
		scene._on_avatar_joined("did:nostr:ab", "Ada", "a1")
		var ada: Node3D = scene._avatars["a1"]
		ada.apply_pose(Vector3(1.0, 1.7, -1.5), Quaternion(Vector3.UP, 0.4), true, true,
				Vector3(0.8, 1.2, -1.6), Quaternion.IDENTITY, Vector3(1.2, 1.2, -1.6), Quaternion.IDENTITY)
		var hers := func() -> Array:
			return [ada.head.global_transform, ada.left_hand.global_transform, ada.right_hand.global_transform]
		if room != "":
			_enter(scene, room)
		var l := Vector3(-0.2, 1.2, -0.3)
		var r := Vector3(0.2, 1.2, -0.3)
		_hands_at(scene, l, r)
		_step(scene, 2)
		var her_place: Array = hers.call()
		var before: Array = presence.sent.back()
		for h: int in 2:
			_grip(h, 1.0)
		_step(scene, 2)
		assert_eq(presence.sent.back(), before, "'%s': closing the hands sends nothing new" % room)
		var spread := Vector3(0.3, 0.1, 0.0)
		_hands_at(scene, l - spread, r + spread)
		_step(scene, 3)
		assert_gt(_scale_of(scene), 2.0, "precondition: it is scaled")
		var during: Array = presence.sent.back()
		assert_eq(during.slice(0, 2), before.slice(0, 2), "'%s': the head where it is" % room)
		assert_almost_eq(during[2], l - spread, Vector3.ONE * 0.001, "'%s': a hand where it is, in metres" % room)
		assert_almost_eq(during[4], r + spread, Vector3.ONE * 0.001)
		assert_eq(hers.call(), her_place, "'%s': she has not been swept along" % room)
		for h: int in 2:
			_grip(h, 0.0)
		_hands_at(scene, l, r)
		_step(scene, 3)
		assert_eq(presence.sent.back(), before, "'%s': the same afterwards" % room)
		assert_eq(hers.call(), her_place)
		scene._presence_client = null
		await _free(scene)


# --- what the panel says ---------------------------------------------------------------

func test_the_panel_says_what_both_hands_do_and_how_to_put_it_back() -> void:
	var scene: Node3D = await _in_scene()
	for bare: bool in [false, true]:
		scene.hud.set_bare_hands(bare)
		var says: String = scene.hud.settings_pages.help_text.get_parsed_text()
		assert_string_contains(says, "or the room you are in")
		assert_string_contains(says, "Back to its own size and place")
	var hint := str((scene.hud.find_child("FitButton", true, false) as Button).get_meta("hint"))
	assert_string_contains(hint, "both hands")
	assert_true(scene.hud._fits(hint, scene.hud.HINT_FONTS[0]), "whole, in the ordinary size")
	await _free(scene)
