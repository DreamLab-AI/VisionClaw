extends "res://addons/gut/test.gd"
const GraphScene := preload("res://scripts/graph_scene.gd")
const FakeHand := preload("res://tests/fixtures/fake_hand.gd")

# Bare hands through the real GraphScene frame loop (ADR-2242): synthetic joints in, the
# same presses, grabs and panels as a controller out. No XR runtime, no headset.

const LEFT := 0
const RIGHT := 1
const DT := 1.0 / 90.0
class SentPose:
	extends RefCounted
	var right := Vector3.INF

	func poll() -> void:
		pass

	func send_pose(_h: Vector3, _hr: Quaternion, _l: Vector3, _lr: Quaternion, r: Vector3, _rr: Quaternion,
			_hl: bool, _hr2: bool) -> void:
		right = r


class Arbiter:
	extends RefCounted
	var hands_free: Array = []

	func begin_frame() -> void:
		pass

	func push_controller(_a, _b, _c, _d, _e, _f) -> void:
		pass

	func set_gaze(_a, _b) -> void:
		pass

	func set_candidates(_a, _b, _c) -> void:
		pass

	func consume_press(_a) -> void:
		pass

	func tick(free: bool, _t, _d) -> void:
		hands_free.append(free)


const FAR := Vector3(0.0, 9.0, -20.0)  # above everything

var _hands: Array = []
var _wands: Array = []
var _head := Transform3D(Basis.IDENTITY, Vector3(0.0, 1.6, 0.0))


func before_each() -> void:
	_head = Transform3D(Basis.IDENTITY, Vector3(0.0, 1.6, 0.0))
	_hands = [FakeHand.new(LEFT), FakeHand.new(RIGHT)]
	_wands = []


func after_each() -> void:
	for h: RefCounted in _hands:
		h.remove()
	for w: XRControllerTracker in _wands:
		XRServer.remove_tracker(w)


func _make_scene() -> Node3D:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)  # the tests step it
	for conn: Node in scene._conns.values():
		conn.close()  # as in xr_rig.gd: a late refusal would let go of what a hand holds
	scene._start.settle()
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true  # as in a session; the suite's own scene is not GraphScene
	cam.transform = _head
	return scene


func _free(scene: Node3D) -> void:
	scene.queue_free()
	await get_tree().process_frame


func _step(scene: Node3D, n: int = 1) -> void:
	for i: int in n:
		scene._vc_conn._open = false
		scene._vc_conn._connected = true
		scene._physics_process(DT)


# Shows `shape` pointed at `at` for `n` frames.
func _point(scene: Node3D, hand: int, shape: String, at: Vector3, n: int = 15) -> void:
	_hands[hand].point_at(shape, at, _head)
	_step(scene, n)


func _wand(hand: int) -> XRControllerTracker:
	var t := XRControllerTracker.new()
	t.name = [&"left_hand", &"right_hand"][hand]
	t.profile = "/interaction_profiles/oculus/touch_controller"
	XRServer.add_tracker(t)
	_wands.append(t)
	return t


func _hold_wand(t: XRControllerTracker, from: Vector3, at: Vector3) -> void:
	t.set_pose(&"aim", Transform3D(Basis.looking_at(at - from), from), Vector3.ZERO, Vector3.ZERO,
		XRPose.XR_TRACKING_CONFIDENCE_HIGH)


# Knowledge node 5, drawn; returns its world point.
func _seed(scene: Node3D) -> Vector3:
	var b := PackedByteArray([3])
	for sp: Array in [[5, Vector3(3.0, 2.0, -1.5)], [6, Vector3(-3.0, 2.0, 1.5)]]:
		var rec := PackedByteArray()
		rec.resize(52)
		rec.encode_u32(0, 0x40000000 | int(sp[0]))
		for k: int in 3:
			rec.encode_float(4 + 4 * k, (sp[1] as Vector3)[k])
		b.append_array(rec)
	scene._vc_conn.client.ingest(b)
	for vid: StringName in scene._sources:
		scene._sources[vid].invalidate()
	_step(scene, 40)
	return scene._content_xf(&"knowledge") * scene._vc_conn.node_position(5)


# The case panel in front of the user, with its Approve button and a count of presses.
func _open_case(scene: Node3D) -> Array:
	scene.summon_hud()
	scene.hud.show_case("case-1", "approve me")
	await get_tree().process_frame
	await get_tree().process_frame
	var b: Button = scene.hud.get_node("HudViewport/HudControl/InterventionPanel/IVBox/Buttons/ApproveButton")
	var presses := []
	b.pressed.connect(func() -> void: presses.append(1))
	return [b, presses]


func _hud_point(scene: Node3D, c: Control) -> Vector3:
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var uv: Vector2 = c.get_global_rect().get_center() / Vector2((scene.hud.get_node("HudViewport") as SubViewport).size)
	return panel.global_transform * Vector3((uv.x - 0.5) * GraphScene.HUD_QUAD_W, (0.5 - uv.y) * GraphScene.HUD_QUAD_H, 0.0)


# --- select, grab, release -------------------------------------------------------------

func test_a_pinch_on_a_node_grabs_it_and_opening_lets_go() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	for hand: int in [LEFT, RIGHT]:
		_point(scene, hand, "open", at)
		assert_eq(scene._grab_id[hand], -1, "pointing holds nothing")
		assert_eq(scene._last_targeted_id, 5, "but hovers")
		_point(scene, hand, "pinch", at)
		assert_eq(scene._grab_id[hand], 5)
		assert_eq(scene._sel_node, 5)
		_point(scene, hand, "open", at)
		assert_eq(scene._grab_id[hand], -1)
		_hands[hand].lose()
		_step(scene, 40)  # and past the double-pinch window of the next hand
	await _free(scene)


func test_a_hand_lost_while_holding_a_node_releases_it() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_point(scene, RIGHT, "open", at)
	_point(scene, RIGHT, "pinch", at)
	assert_eq(scene._grab_id[RIGHT], 5, "precondition")
	_hands[RIGHT].lose()
	_step(scene, 5)
	assert_eq(scene._grab_id[RIGHT], 5, "a blink of the tracking does not drop it")
	_step(scene, 20)
	assert_eq(scene._grab_id[RIGHT], -1, "a hand that is gone holds nothing")
	assert_false(scene.right_controller.get_is_active())
	_point(scene, RIGHT, "pinch", at, 30)
	assert_eq(scene._grab_id[RIGHT], -1, "back in sight still pinched is not a new press")
	await _free(scene)


func test_picking_up_a_controller_while_a_hand_holds_a_node_releases_it() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_point(scene, RIGHT, "open", at)
	_point(scene, RIGHT, "pinch", at)
	assert_eq(scene._grab_id[RIGHT], 5, "precondition")
	var wand := _wand(RIGHT)
	wand.set_input(&"trigger", 1.0)
	_hold_wand(wand, Vector3(0.0, 1.4, 0.0), at)
	_step(scene, 1)
	assert_eq(scene._grab_id[RIGHT], -1, "released on the frame of the change")
	_step(scene, 10)
	assert_eq(scene.right_controller.tracker, &"right_hand")
	assert_true(scene.right_controller.get_is_active())
	assert_eq(scene._grab_id[RIGHT], -1, "and a trigger already pulled is no press")
	await _free(scene)


func test_putting_a_controller_down_while_it_holds_a_node_releases_it() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	var wand := _wand(RIGHT)
	_hands[RIGHT].point_at("pinch", at, _head)  # fingers seen round the controller
	_hold_wand(wand, Vector3(0.0, 1.4, 0.0), at)
	_step(scene, 3)
	assert_eq(scene.right_controller.tracker, &"right_hand", "the controller is in charge")
	wand.set_input(&"trigger", 1.0)
	_step(scene, 2)
	assert_eq(scene._grab_id[RIGHT], 5, "precondition")
	wand.invalidate_pose(&"aim")
	_step(scene, 60)
	assert_true(scene._hands.is_hand(RIGHT))
	assert_eq(scene._grab_id[RIGHT], -1)
	await _free(scene)


func test_controllers_are_untouched_when_no_hand_is_tracked() -> void:
	var scene: Node3D = await _make_scene()
	var wand := _wand(LEFT)
	_hold_wand(wand, Vector3(0.0, 1.4, 0.0), FAR)
	_step(scene, 60)
	wand.invalidate_pose(&"aim")
	_step(scene, 60)
	assert_eq(scene.left_controller.tracker, &"left_hand")
	assert_false(scene._hands.any_hand())
	assert_false(scene._hands.hand_shown(LEFT))
	await _free(scene)


func test_fingers_inferred_from_a_controller_are_not_a_bare_hand() -> void:
	var scene: Node3D = await _make_scene()
	_hands[LEFT].point_at("open", FAR, _head)
	_hands[LEFT].tracker.hand_tracking_source = XRHandTracker.HAND_TRACKING_SOURCE_CONTROLLER
	_step(scene, 60)
	assert_false(scene._hands.is_hand(LEFT))
	await _free(scene)


# --- grips -----------------------------------------------------------------------------

func test_two_fists_scale_the_arrangement() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, LEFT, "open", FAR)
	_point(scene, RIGHT, "open", FAR)
	_hands[LEFT].point_at("fist", FAR, _head)
	_point(scene, RIGHT, "fist", FAR)
	assert_true(scene._two_hand_active)
	var before: float = scene._arrangement.global_transform.basis.get_scale().x
	for i: int in 20:
		var out: float = 0.01 * i
		_hands[LEFT].point_at("fist", FAR + Vector3(-out * 50.0, 0.0, 0.0), _head)
		_hands[RIGHT].point_at("fist", FAR + Vector3(out * 50.0, 0.0, 0.0), _head)
		_step(scene)
	assert_gt(scene._arrangement.global_transform.basis.get_scale().x, before * 1.1)
	_hands[LEFT].lose()
	_step(scene, 30)
	assert_false(scene._two_hand_active, "one hand gone ends it")
	await _free(scene)


func test_two_fists_turn_and_scale_the_room_one_is_in() -> void:
	var scene: Node3D = await _make_scene()
	scene._portals.offline_check = Callable()
	assert_true(scene._portals.enter(&"ontology", _head.origin))
	_point(scene, LEFT, "open", FAR)
	_point(scene, RIGHT, "open", FAR)
	assert_false(scene._portals.is_transitioning(), "precondition")
	_hands[LEFT].point_at("fist", FAR, _head)
	_point(scene, RIGHT, "fist", FAR)
	assert_true(scene._two_hand_active)
	for i: int in 20:
		_hands[LEFT].point_at("fist", FAR + Vector3(-0.5 * i, 0.0, 0.0), _head)
		_hands[RIGHT].point_at("fist", FAR + Vector3(0.5 * i, 0.0, 0.0), _head)
		_step(scene)
	var by_hand: Transform3D = scene._arrangement.transform
	assert_gt(by_hand.basis.get_scale().x, 1.1)
	scene.leave_volume_space()
	_step(scene, 60)
	assert_eq(scene._arrangement.transform, Transform3D.IDENTITY)
	scene._portals.enter(&"ontology", _head.origin)
	_hands[LEFT].point_at("open", FAR, _head)
	_hands[RIGHT].point_at("open", FAR, _head)
	_step(scene, 60)
	assert_true(scene._arrangement.transform.is_equal_approx(by_hand), "found as the fists left it")
	await _free(scene)


func test_a_fist_beside_the_panel_carries_it_and_a_lost_hand_leaves_it() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, RIGHT, "open", FAR)
	scene.summon_hud()
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var at: Vector3 = panel.global_position + Vector3(0.2, -0.05, 0.15)
	_hands[RIGHT].show("open", Transform3D(Basis.IDENTITY, at))
	_step(scene, 10)
	_hands[RIGHT].show("fist", Transform3D(Basis.IDENTITY, at))
	_step(scene, 15)
	assert_eq(scene._hud_grab_controller, scene.right_controller)
	var before: Vector3 = panel.global_position
	for i: int in 20:
		_hands[RIGHT].show("fist", Transform3D(Basis.IDENTITY, at + Vector3(0.01 * i, 0.0, 0.0)))
		_step(scene)
	assert_gt(panel.global_position.distance_to(before), 0.1)
	_hands[RIGHT].lose()
	_step(scene, 30)
	assert_null(scene._hud_grab_controller)
	await _free(scene)


# --- panels ----------------------------------------------------------------------------

func test_point_and_pinch_presses_a_button_once() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	_point(scene, RIGHT, "open", _hud_point(scene, c[0]))
	_point(scene, RIGHT, "pinch", _hud_point(scene, c[0]), 40)
	assert_eq(c[1].size(), 1)
	await _free(scene)


func test_a_fingertip_presses_a_button_once_with_either_hand() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, RIGHT, "open", FAR)
	_point(scene, LEFT, "open", FAR)
	var c: Array = await _open_case(scene)
	var normal: Vector3 = (scene.hud.get_node("HudPanel") as Node3D).global_basis.z.normalized()
	for hand: int in [RIGHT, LEFT]:
		c[1].clear()
		var at: Vector3 = _hud_point(scene, c[0])
		_hands[1 - hand].lose()
		for depth: float in [0.08, 0.06, 0.04, 0.02, 0.01, 0.0, -0.01, -0.02, -0.02, 0.0, 0.01]:
			_hands[hand].finger_at(at + normal * depth, -normal)
			_step(scene, 2)
		assert_eq(c[1].size(), 1, "one push, one press")
		assert_false(scene._hands.shows_ray(hand), "no ray while the finger is there")
		for depth: float in [0.03, 0.08, 0.15, 0.2]:
			_hands[hand].finger_at(at + normal * depth, -normal)
			_step(scene, 2)
		assert_eq(c[1].size(), 1)
		assert_true(scene._hands.shows_ray(hand))
	await _free(scene)


func test_a_fingertip_presses_the_open_menu_even_where_the_panel_is_behind_it() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, RIGHT, "open", FAR)
	scene.summon_hud()
	var fired := []
	scene._radial.item_selected.connect(func(a: String) -> void: fired.append(a))
	var at := Vector3(0.0, 1.5, -0.45)
	scene._radial.open([{"label": "One", "action": "noop"}], at)
	scene._radial.look_at(_head.origin, Vector3.UP)
	scene._radial.rotate_object_local(Vector3.UP, PI)
	await get_tree().process_frame
	var normal: Vector3 = (scene._radial.get_node("MenuPanel") as Node3D).global_basis.z.normalized()
	for depth: float in [0.08, 0.05, 0.03, 0.01, -0.01]:
		_hands[RIGHT].finger_at(at + normal * depth, -normal)
		_step(scene, 2)
	assert_eq(fired, ["noop"])
	await _free(scene)


func test_an_open_palm_brings_the_panel_within_reach() -> void:
	var scene: Node3D = await _make_scene()
	for hand: int in [LEFT, RIGHT]:
		_point(scene, hand, "open", FAR)
		scene.hud.global_position = Vector3(5.0, 1.0, 5.0)
		_hands[hand].palm_to_face("open", _head)
		_step(scene, 30)
		assert_gt(scene.hud.global_position.x, 4.0, "not at a glimpse")
		var hint: Label3D = scene._hands.get_node("PalmHint")
		assert_true(hint.visible)
		assert_string_contains(hint.text, "●")
		for sign: String in hint.text.replace("\n", ""):
			assert_true(hint.font != null and hint.font.has_char(sign.unicode_at(0)), "“%s” costs no other font" % sign)
		assert_true(hint.no_depth_test and hint.render_priority > 20, "readable over nodes and the panel")
		_step(scene, 60)
		var panel: Node3D = scene.hud.get_node("HudPanel")
		assert_almost_eq(panel.global_position.distance_to(_head.origin), 0.46, 0.02)
		assert_almost_eq(panel.global_basis.get_scale().x, GraphScene.HUD_TOUCH_SCALE, 0.001)
		_hands[hand].lose()
		_step(scene, 30)
	await _free(scene)


func test_the_panel_is_full_size_again_for_controllers() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, RIGHT, "open", FAR)
	scene.summon_hud()
	var wand := _wand(RIGHT)
	_hold_wand(wand, Vector3(0.0, 1.4, 0.0), FAR)
	_step(scene, 3)
	scene.summon_hud()
	assert_almost_eq((scene.hud.get_node("HudPanel") as Node3D).global_basis.get_scale().x, 1.0, 0.001)
	await _free(scene)


func test_a_middle_finger_pinch_opens_the_node_menu_and_held_brings_the_panel() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_point(scene, RIGHT, "open", at)
	_point(scene, RIGHT, "middle", at, 20)
	assert_true(scene._radial.visible)
	assert_eq(scene._radial_node_id, 5)
	scene.hud.global_position = Vector3(5.0, 1.0, 5.0)
	_point(scene, RIGHT, "middle", at, 60)
	assert_false(scene._radial.visible)
	assert_lt(scene.hud.global_position.x, 4.0)
	await _free(scene)


# --- moving about ------------------------------------------------------------------------

func test_a_pinch_at_the_floor_teleports_on_release() -> void:
	var scene: Node3D = await _make_scene()
	var origin: Node3D = scene.get_node("XROrigin3D")
	var floor_at := Vector3(-0.4, 0.0, 2.0)
	_head = Transform3D(Basis(Vector3.UP, PI), _head.origin)  # away from the volumes
	(scene.get_node("XROrigin3D/XRCamera3D") as Node3D).transform = _head
	_point(scene, RIGHT, "open", floor_at)
	_point(scene, RIGHT, "pinch", floor_at, 60)
	assert_true(scene._travel_marker.visible)
	assert_lt(scene._travel_marker.global_position.distance_to(floor_at), 0.1)
	assert_true(origin.transform.is_equal_approx(Transform3D.IDENTITY), "not before release")
	_point(scene, RIGHT, "open", floor_at, 60)
	var cam: Vector3 = (scene.get_node("XROrigin3D/XRCamera3D") as Node3D).global_position
	assert_lt(Vector2(cam.x, cam.z).distance_to(Vector2(floor_at.x, floor_at.z)), 0.1)
	assert_almost_eq(cam.y, 1.6, 0.001, "height is kept")
	assert_false(scene._travel_marker.visible)
	var there: Transform3D = origin.transform
	_point(scene, RIGHT, "pinch", floor_at, 60)
	_hands[RIGHT].lose()
	_step(scene, 60)
	assert_true(origin.transform.is_equal_approx(there), "a hand that vanished goes nowhere")
	assert_false(scene._travel_marker.visible)
	await _free(scene)


func test_in_a_large_room_a_pinch_at_the_floor_goes_further() -> void:
	var scene: Node3D = await _make_scene()
	_seed(scene)
	scene.set_server_room_width(60.0)
	assert_true(scene.enter_volume_space(&"knowledge"))
	_step(scene, 90)
	_head = Transform3D(Basis(Vector3.UP, PI), _head.origin)
	(scene.get_node("XROrigin3D/XRCamera3D") as Node3D).transform = _head
	var floor_at := Vector3(-0.4, 0.0, 10.0)
	_point(scene, RIGHT, "open", floor_at)
	_point(scene, RIGHT, "pinch", floor_at, 60)
	assert_true(scene._travel_marker != null and scene._travel_marker.visible)
	if scene._travel_marker != null:
		assert_lt(scene._travel_marker.global_position.distance_to(floor_at), 1.0)
	# On to the wall, 30 m off, where the ray is flatter than 3 degrees, and never past it.
	var furthest: float = 0.0
	for ahead: int in range(20, 50, 2):
		_point(scene, RIGHT, "pinch", Vector3(-0.4, 0.0, ahead), 30)
		if scene._travel_marker.visible:
			furthest = maxf(furthest, scene._travel_marker.global_position.z)
	assert_between(furthest, 25.0, 30.0)
	assert_false(scene._travel_marker.visible, "beyond the wall")
	assert_true(scene._hands.travel_target(RIGHT).is_finite(), "though the hand itself reaches that far")
	var origin: Node3D = scene.get_node("XROrigin3D")
	_point(scene, RIGHT, "open", Vector3(-0.4, 0.0, 48.0), 60)
	assert_eq(origin.global_position, Vector3.ZERO, "and there nobody goes")
	_point(scene, RIGHT, "pinch", floor_at, 60)
	_point(scene, RIGHT, "open", floor_at, 60)
	assert_gt(origin.global_position.z, 8.0)
	assert_eq(origin.global_position.y, 0.0, "the height never changes")
	await _free(scene)


func test_a_pinch_pulled_sideways_turns_about_the_head() -> void:
	var scene: Node3D = await _make_scene()
	var cam: Node3D = scene.get_node("XROrigin3D/XRCamera3D")
	_point(scene, LEFT, "open", FAR)
	_point(scene, LEFT, "pinch", FAR)
	var was: Vector3 = cam.global_position
	var at := Transform3D(Basis.IDENTITY, Vector3(-0.17, 1.4, -0.4))
	_hands[LEFT].show("pinch", at)
	_step(scene, 20)
	var yaw: float = cam.global_rotation.y
	for i: int in 20:
		_hands[LEFT].show("pinch", at.translated(Vector3(0.0075 * i, 0.0, 0.0)))
		_step(scene)
	_step(scene, 10)
	assert_almost_eq(rad_to_deg(angle_difference(yaw, cam.global_rotation.y)), -GraphScene.HAND_TURN_DEG, 0.1, "to the right")
	assert_lt(cam.global_position.distance_to(was), 0.001)
	await _free(scene)


# --- conflicts and interruptions ----------------------------------------------------------

func test_others_see_a_bare_hand_where_it_is_while_it_touches_a_panel() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, RIGHT, "open", FAR)
	scene.summon_hud()
	scene.hud.show_page("help")  # text under the finger: a press here changes no setting
	await get_tree().process_frame
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var normal: Vector3 = panel.global_basis.z.normalized()
	var sent := SentPose.new()
	scene._presence_client = sent
	_hands[RIGHT].finger_at(panel.global_position + normal * 0.05, -normal)
	_step(scene, 30)
	_hands[RIGHT].finger_at(panel.global_position + normal * 0.004, -normal)
	_step(scene, 60)
	var knuckle: Vector3 = _hands[RIGHT].tracker.get_hand_joint_transform(7).origin
	var room: Transform3D = scene.peers_root.global_transform.affine_inverse()
	assert_lt(sent.right.distance_to(room * knuckle), 0.01, "not at the touch ray's start")
	scene._presence_client = null
	await _free(scene)


func test_two_fists_scale_even_with_the_panel_summoned_to_hand() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, LEFT, "open", FAR)
	_point(scene, RIGHT, "open", FAR)
	scene.summon_hud()
	var at := [Transform3D(Basis.IDENTITY, Vector3(-0.2, 1.3, -0.3)), Transform3D(Basis.IDENTITY, Vector3(0.2, 1.3, -0.3))]
	for shape: String in ["open", "fist"]:
		for hand: int in [LEFT, RIGHT]:
			_hands[hand].show(shape, at[hand])
		_step(scene, 30)
	assert_null(scene._hud_grab_controller, "not the panel")
	assert_true(scene._two_hand_active)
	await _free(scene)


func test_a_pinch_that_just_misses_a_panel_or_menu_moves_nobody() -> void:
	var scene: Node3D = await _make_scene()
	_head = Transform3D(Basis(Vector3.UP, PI), _head.origin)  # nothing but floor that way
	(scene.get_node("XROrigin3D/XRCamera3D") as Node3D).transform = _head
	_point(scene, RIGHT, "open", Vector3(0.0, 1.0, 3.0))
	scene.summon_hud()
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var below: Vector3 = panel.global_transform * Vector3(0.0, -GraphScene.HUD_QUAD_H * 0.5 - 0.06, 0.0)
	for shape: String in ["open", "pinch"]:
		_hands[RIGHT].point_at(shape, below, _head, 0.2)  # well short of the panel
		_step(scene, 40)
	assert_false(scene._ray_on_panel(scene.right_controller), "precondition: it does miss")
	assert_true(scene._press[RIGHT].down, "precondition: pinched")
	assert_false(scene._hands.travelling(RIGHT), "a near miss of the panel")
	_hands[RIGHT].point_at("open", below, _head, 0.2)
	_step(scene, 15)
	scene.hud.global_position = Vector3(5.0, 1.0, 5.0)
	scene._radial.open([{"label": "One", "action": "noop"}], Vector3(0.0, 1.5, 0.6))
	var floor_at := Vector3(-0.9, 0.0, 1.2)
	_point(scene, RIGHT, "open", floor_at)
	_point(scene, RIGHT, "pinch", floor_at, 40)
	assert_false(scene._hands.travelling(RIGHT), "the open menu is modal")
	await _free(scene)


func test_moving_by_hand_ends_a_glide_that_would_overwrite_it() -> void:
	var scene: Node3D = await _make_scene()
	scene._teleport_active = true
	scene._snap_turn(1)
	assert_false(scene._teleport_active, "turn")
	scene._teleport_active = true
	scene._travel_to(Vector3(0.5, 0.0, 0.5))
	for i: int in 120:
		scene._tick_portals(DT)
	assert_false(scene._teleport_active, "teleport")
	await _free(scene)


func test_bare_hands_lowered_out_of_sight_do_not_start_gaze_selection() -> void:
	var scene: Node3D = await _make_scene()
	scene.spawn_agent("agent_1", "Planner", "did:nostr:" + "a".repeat(64), false)
	var arbiter := Arbiter.new()
	scene._selection = arbiter
	_point(scene, RIGHT, "open", FAR)
	_hands[RIGHT].lose()
	_step(scene, 40)
	assert_false(arbiter.hands_free.is_empty())
	assert_false(arbiter.hands_free.has(true))
	await _free(scene)


func test_a_palm_does_not_pull_the_panel_out_of_the_hand_carrying_it() -> void:
	var scene: Node3D = await _make_scene()
	_point(scene, RIGHT, "open", FAR)
	_point(scene, LEFT, "open", FAR)
	scene.summon_hud()
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var at := Transform3D(Basis.IDENTITY, panel.global_position + Vector3(0.1, -0.05, 0.05))
	_hands[RIGHT].show("open", at)
	_step(scene, 10)
	_hands[RIGHT].show("fist", at)
	_step(scene, 15)
	assert_eq(scene._hud_grab_controller, scene.right_controller, "precondition")
	_hands[LEFT].palm_to_face("open", _head)
	_step(scene, 90)
	assert_eq(scene._hud_grab_controller, scene.right_controller)
	await _free(scene)


func test_the_headset_menu_takes_the_hands_away_until_focus_returns() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	for how: String in ["focus", "pause"]:
		_point(scene, RIGHT, "open", at)
		_point(scene, RIGHT, "pinch", at)
		assert_eq(scene._grab_id[RIGHT], 5, "precondition")
		if how == "focus":
			scene._set_hands_focus(false)
		else:
			scene._notification(MainLoop.NOTIFICATION_APPLICATION_PAUSED)
		_step(scene, 2)
		assert_eq(scene._grab_id[RIGHT], -1, "%s: nothing stays held" % how)
		assert_false(scene._hands.hand_shown(RIGHT), "%s: nothing is drawn" % how)
		_point(scene, RIGHT, "open", at)
		_point(scene, RIGHT, "pinch", at, 30)
		assert_eq(scene._grab_id[RIGHT], -1, "%s: pinches meant for the system menu" % how)
		if how == "focus":
			scene._set_hands_focus(true)
		else:
			scene._notification(MainLoop.NOTIFICATION_APPLICATION_RESUMED)
		_step(scene, 30)
		assert_eq(scene._grab_id[RIGHT], -1, "%s: still pinched on return is not a press" % how)
		_hands[RIGHT].lose()
		_step(scene, 60)
		scene._dc_last_id[RIGHT] = -1  # the next round's pinch is not a double pinch
	await _free(scene)


# --- what the user is told ------------------------------------------------------------------

func test_help_and_cues_name_what_is_in_use() -> void:
	var scene: Node3D = await _make_scene()
	assert_string_contains(scene.hud.settings_pages.help_text.text, "Trigger on a node")
	_point(scene, RIGHT, "open", FAR)
	assert_string_contains(scene.hud.settings_pages.help_text.text, "Pinch on a node")
	assert_string_contains(scene.hud.settings_pages.help_text.text, "Pinch and hold at the floor", "a quick pinch goes nowhere")
	assert_string_contains(scene.hud.settings_pages.help_text.text, "Fist on the panel itself")
	assert_string_contains(scene.hud.settings_pages.help_text.text, "Need your hand raised")
	assert_false(scene.hud.settings_pages.help_text.text.contains("rigger"), "no buttons a hand does not have")
	assert_true(scene._hands.hand_shown(RIGHT))
	scene.summon_hud()
	_step(scene)
	assert_true(scene._hud_cue.visible, "the hint stays although the panel is in view")
	assert_string_contains(scene._hud_cue.text, "pinch")
	scene.hud.global_position = Vector3(5.0, 1.0, 5.0)
	scene._cue_hud("An approval is waiting")
	assert_string_contains(scene._hud_cue.text, "open palm")
	_hold_wand(_wand(RIGHT), Vector3(0.0, 1.4, 0.0), FAR)
	_step(scene, 3)
	assert_string_contains(scene.hud.settings_pages.help_text.text, "Trigger on a node")
	assert_false(scene._hands.hand_shown(RIGHT))
	await _free(scene)


func test_a_lost_hand_leaves_the_one_draw() -> void:
	var view: MultiMeshInstance3D = add_child_autofree(preload("res://scripts/held_view.gd").new())
	var bones := PackedFloat32Array()
	bones.resize(23 * 12)
	view.show_hand(LEFT, bones, Color.WHITE)
	view.show_hand(RIGHT, bones, Color.WHITE)
	view.flush()
	assert_eq(view.multimesh.instance_count, 46)
	view.hide_hand(LEFT)
	view.flush()
	assert_eq(view.multimesh.instance_count, 23, "the left hand is no longer drawn")
	view.hide_hand(RIGHT)
	view.flush()
	assert_eq(view.multimesh.instance_count, 0)
