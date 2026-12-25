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
	assert_true(scene._two_hand_active, "grips still held take the room once it is there")
	scene.leave_volume_space()
	_step(scene)
	assert_false(scene._two_hand_active, "and let go of it when it goes")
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
