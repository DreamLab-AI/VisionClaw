extends "res://addons/gut/test.gd"

# Thumbstick turning and teleporting (ADR-2246), and that a Vive trackpad does neither.

const StickTravel := preload("res://scripts/stick_travel.gd")

var _tracker: XRControllerTracker


func before_each() -> void:
	_tracker = XRControllerTracker.new()
	_tracker.name = &"right_hand"
	XRServer.add_tracker(_tracker)


func after_each() -> void:
	XRServer.remove_tracker(_tracker)


func _make(profile: String) -> Node3D:
	_tracker.profile = profile
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child_autofree(scene)
	await get_tree().process_frame
	await get_tree().process_frame
	scene.set_physics_process(false)
	scene._start.settle()
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.transform = Transform3D(Basis.IDENTITY, Vector3(0.0, 1.6, 0.0))
	# Pointing at the floor, a good metre ahead.
	_tracker.set_pose(&"aim", Transform3D(Basis(Vector3.RIGHT, deg_to_rad(-45.0)), Vector3(0.2, 1.2, 0.0)),
			Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	return scene


func _push(scene: Node3D, stick: Vector2, frames: int = 3) -> void:
	_tracker.set_input(&"primary", stick)
	for i: int in frames:
		scene._physics_process(0.011)


func _yaw(scene: Node3D) -> float:
	return rad_to_deg(scene.get_node("XROrigin3D").global_basis.get_euler().y)


func test_one_push_sideways_is_one_turn() -> void:
	var scene: Node3D = await _make("/interaction_profiles/oculus/touch_controller")
	var head: Vector3 = scene.get_node("XROrigin3D/XRCamera3D").global_position
	_push(scene, Vector2(0.9, 0.1), 40)
	assert_almost_eq(_yaw(scene), -30.0, 0.1, "held, it turns once")
	_push(scene, Vector2(0.5, 0.0))
	_push(scene, Vector2(0.9, 0.0))
	assert_almost_eq(_yaw(scene), -30.0, 0.1, "it must come to rest first")
	_push(scene, Vector2.ZERO)
	_push(scene, Vector2(-0.9, 0.0))
	assert_almost_eq(_yaw(scene), 0.0, 0.1)
	assert_almost_eq(scene.get_node("XROrigin3D/XRCamera3D").global_position.distance_to(head), 0.0, 1e-3, "about the head")


func test_forward_aims_and_letting_go_teleports() -> void:
	var scene: Node3D = await _make("/interaction_profiles/oculus/touch_controller")
	var cam: Node3D = scene.get_node("XROrigin3D/XRCamera3D")
	_push(scene, Vector2(0.0, 0.9))
	assert_true(scene._travel_marker.visible)
	var to: Vector3 = scene._stick.target
	assert_almost_eq(to.distance_to(Vector3(0.2, 0.0, -1.2)), 0.0, 0.01)
	assert_almost_eq(cam.global_position.z, 0.0, 1e-3, "not yet")
	_push(scene, Vector2.ZERO)
	_push(scene, Vector2.ZERO, 120)  # it happens in the dark
	assert_almost_eq(Vector2(cam.global_position.x, cam.global_position.z).distance_to(Vector2(to.x, to.z)), 0.0, 0.02)
	scene._physics_process(0.011)
	assert_false(scene._travel_marker.visible)


func test_in_a_large_room_a_push_forward_aims_further() -> void:
	var scene: Node3D = await _make("/interaction_profiles/oculus/touch_controller")
	_tracker.set_pose(&"aim", Transform3D(Basis(Vector3.RIGHT, deg_to_rad(-6.0)), Vector3(0.0, 1.2, 0.0)),
			Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	_push(scene, Vector2(0.0, 0.9))
	assert_false(scene._stick.target.is_finite(), "11 m off, outside a room")
	_push(scene, Vector2.ZERO)
	scene.set_server_room_width(60.0)
	scene._vc_conn._connected = true
	assert_true(scene.enter_volume_space(&"knowledge"))
	_tracker.set_input(&"primary", Vector2(0.0, 0.9))
	scene._update_stick()
	assert_almost_eq(scene._stick.target.length(), 11.4, 0.1)


func test_a_vive_trackpad_flies_as_before_and_never_turns() -> void:
	var scene: Node3D = await _make("/interaction_profiles/htc/vive_controller")
	_push(scene, Vector2(0.95, 0.0), 20)
	assert_almost_eq(_yaw(scene), 0.0, 1e-3)
	assert_gt(scene.get_node("XROrigin3D").global_position.x, 0.2, "sideways is still strafing")
	_push(scene, Vector2(0.0, 0.95), 5)
	assert_false(scene._stick.target.is_finite())


func test_nothing_turns_while_a_hand_holds_something() -> void:
	var scene: Node3D = await _make("/interaction_profiles/oculus/touch_controller")
	scene._two_hand_active = true
	scene._update_stick()
	_tracker.set_input(&"primary", Vector2(0.9, 0.0))
	scene._update_stick()
	assert_almost_eq(_yaw(scene), 0.0, 1e-3)


func test_a_stick_held_through_a_grab_does_nothing_on_release() -> void:
	var scene: Node3D = await _make("/interaction_profiles/oculus/touch_controller")
	scene._two_hand_active = true
	_tracker.set_input(&"primary", Vector2(0.9, 0.0))
	scene._update_stick()
	scene._two_hand_active = false
	scene._update_stick()
	assert_almost_eq(_yaw(scene), 0.0, 1e-3)
	_push(scene, Vector2.ZERO)
	_push(scene, Vector2(0.9, 0.0))
	assert_almost_eq(_yaw(scene), -30.0, 0.1)


func test_a_stick_pushed_while_pointing_at_the_panel_goes_nowhere() -> void:
	var scene: Node3D = await _make("/interaction_profiles/oculus/touch_controller")
	var quad: Node3D = scene.hud.get_node("HudPanel")
	scene.hud.visible = true
	quad.global_transform = Transform3D(Basis.IDENTITY, Vector3(0.2, 1.2, -1.0))
	_tracker.set_pose(&"aim", Transform3D(Basis.IDENTITY, Vector3(0.2, 1.2, 0.0)),
			Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	_push(scene, Vector2(0.9, 0.0))
	assert_almost_eq(_yaw(scene), 0.0, 1e-3)


func test_losing_the_headset_while_aiming_goes_nowhere() -> void:
	var scene: Node3D = await _make("/interaction_profiles/oculus/touch_controller")
	var origin: Node3D = scene.get_node("XROrigin3D")
	_push(scene, Vector2(0.0, 0.9))
	assert_true(scene._stick.target.is_finite())
	scene._xr_focused = false
	_push(scene, Vector2.ZERO, 120)
	assert_eq(origin.global_position, Vector3.ZERO)
	scene._xr_focused = true
	_push(scene, Vector2(0.0, 0.9))
	_tracker.invalidate_pose(&"aim")
	_push(scene, Vector2.ZERO, 120)
	assert_eq(origin.global_position, Vector3.ZERO, "nor when the controller is lost")


func test_a_stick_must_be_pushed_well_over_and_rest_near_the_middle() -> void:
	var stick := StickTravel.new()
	var aim := Transform3D(Basis(Vector3.RIGHT, deg_to_rad(-45.0)), Vector3(0.0, 1.2, 0.0))
	assert_eq(stick.step(Vector2(0.5, 0.0), aim, 0.0, 6.0), {}, "half way is not a push")
	assert_eq(stick.step(Vector2(0.8, 0.0), aim, 0.0, 6.0), {"turn": 1})
	stick.step(Vector2(0.25, 0.0), aim, 0.0, 6.0)
	assert_eq(stick.step(Vector2(0.8, 0.0), aim, 0.0, 6.0), {"turn": 1}, "0.25 is rest")
	stick.stop()
	stick.step(Vector2(0.6, 0.8), aim, 0.0, 6.0)
	assert_true(stick.target.is_finite(), "more forward than sideways aims")
	stick.stop()
	stick.step(Vector2(0.0, -0.9), aim, 0.0, 6.0)
	assert_false(stick.target.is_finite(), "backwards aims at nothing")
	stick.step(Vector2(0.0, 0.9), aim, 0.0, 6.0)
	assert_false(stick.target.is_finite(), "nor does rolling on from there")
	stick.stop()
	stick.step(Vector2(0.9, 0.0), aim, 0.0, 6.0)
	stick.step(Vector2(0.0, 0.9), aim, 0.0, 6.0)
	assert_false(stick.target.is_finite(), "a turn does not become an aim")


func test_how_far_a_teleport_reaches() -> void:
	var at := func(height: float, pitch: float) -> Vector3:
		return StickTravel._floor_point(Transform3D(Basis(Vector3.RIGHT, deg_to_rad(pitch)), Vector3(0.0, height, 0.0)), 0.0, 6.0)
	assert_true((at.call(1.0, -11.0) as Vector3).is_finite(), "about five metres")
	assert_false((at.call(1.0, -8.0) as Vector3).is_finite(), "about seven")
	assert_false((at.call(0.1, -2.0) as Vector3).is_finite(), "too flat to aim with, however near")
	assert_false(StickTravel._floor_point(Transform3D(Basis(Vector3.RIGHT, deg_to_rad(-0.2)), Vector3(0.0, 0.1, 0.0)), 0.0, 60.0).is_finite(),
			"in a large room too, only ten times flatter")
	assert_false((at.call(-0.5, -45.0) as Vector3).is_finite(), "from under the floor")


func test_the_list_is_the_controllers_whose_main_input_is_a_stick() -> void:
	var sticks: Array[String] = []
	var map: OpenXRActionMap = load("res://openxr_action_map.tres")
	for p: OpenXRInteractionProfile in map.interaction_profiles:
		for b: OpenXRIPBinding in p.bindings:
			if b.action.resource_name == "primary" and b.binding_path == "/user/hand/right/input/thumbstick":
				sticks.append(p.interaction_profile_path)
	sticks.sort()
	var listed: Array[String] = StickTravel.THUMBSTICKS.duplicate()
	listed.sort()
	assert_eq(listed, sticks)


func test_a_ray_at_the_ceiling_or_far_away_is_no_place_to_go() -> void:
	var up := Transform3D(Basis(Vector3.RIGHT, 0.5), Vector3(0.0, 1.0, 0.0))
	assert_false(StickTravel._floor_point(up, 0.0, 6.0).is_finite())
	var far := Transform3D(Basis(Vector3.RIGHT, deg_to_rad(-5.0)), Vector3(0.0, 1.2, 0.0))
	assert_false(StickTravel._floor_point(far, 0.0, 6.0).is_finite())
