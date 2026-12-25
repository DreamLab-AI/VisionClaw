extends "res://addons/gut/test.gd"

# The node menu and hover work in every box, through scripted wands on the real scene.
# The graph is two knowledge and two ontology nodes, so a node exists in one box only.

const ONT := 3

var _tracker: XRControllerTracker


func before_each() -> void:
	_tracker = XRControllerTracker.new()
	_tracker.name = &"right_hand"
	XRServer.add_tracker(_tracker)


func after_each() -> void:
	XRServer.remove_tracker(_tracker)


func _seed(client: RefCounted, nodes: Array) -> void:
	var b := StreamPeerBuffer.new()
	b.big_endian = false
	b.put_u8(3)
	var topo: Array = []
	for n: Array in nodes:
		topo.append({"id": n[0], "label": "N%d" % n[0]})
		b.put_u32(int(n[0]) | int(n[1]))
		for k: int in 3:
			b.put_float((n[2] as Vector3)[k])
		for k: int in 4:
			b.put_float(0.0)
		b.put_32(-1)
		b.put_u32(0)
		b.put_float(0.0)
		b.put_u32(0)
		b.put_float(0.5)
	client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": topo, "edges": [], "timestamp": 1}))
	client.ingest(b.data_array)


func _make_scene() -> Node3D:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	_seed(scene._vc_conn.client, [
		[1, 0x40000000, Vector3(-1, -1, 0)], [2, 0x40000000, Vector3(1, 1, 0)],
		[ONT, 0x04000000, Vector3(-1, 1, 0)], [4, 0x04000000, Vector3(1, -1, 0)]])
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	scene.hud.visible = false
	_step(scene, 40)
	return scene


func _step(scene: Node3D, n: int = 1) -> void:
	for i: int in n:
		scene._vc_conn._open = false
		scene._vc_conn._connected = true
		scene._physics_process(0.016)


func _world(scene: Node3D, vid: StringName, id: int) -> Vector3:
	return scene._content_xf(vid) * scene._vc_conn.client.node_position(id)


# Aims from outside the box, half a metre in front of the node on the user's side.
func _aim_at(scene: Node3D, at: Vector3) -> void:
	var from: Vector3 = at + (Vector3(0.0, 1.5, 0.0) - at).normalized() * 0.5
	var origin: Transform3D = (scene.get_node("XROrigin3D") as Node3D).global_transform
	_tracker.set_pose(&"aim", origin.affine_inverse() * Transform3D(Basis.looking_at(at - from), from),
		Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)


func _free(scene: Node3D) -> void:
	scene.queue_free()
	await get_tree().process_frame


func test_menu_on_an_ontology_node_opens_its_node_menu_in_that_box() -> void:
	var scene: Node3D = await _make_scene()
	var at := _world(scene, &"ontology", ONT)
	_aim_at(scene, at)
	_step(scene, 2)
	_tracker.set_input(&"menu_button", true)
	_step(scene)
	assert_true(scene._radial.visible)
	assert_eq(scene._radial_node_id, ONT, "the node menu, not the teleport list")
	assert_eq(scene._radial_vol, &"ontology")
	var eye: Vector3 = scene._find_xr_camera().global_position
	assert_gt((scene._radial.global_position - eye).normalized().dot((at - eye).normalized()), 0.99, "on the way to the node in the ontology box")
	assert_lte(scene._radial.global_position.distance_to(eye), scene.MENU_FAR_M + 0.01)
	await _free(scene)


func test_an_idle_wand_hovers_a_node_without_grabbing_or_selecting() -> void:
	var scene: Node3D = await _make_scene()
	for t: Array in [[&"ontology", ONT], [&"knowledge", 2]]:
		_aim_at(scene, _world(scene, t[0], t[1]))
		_step(scene, scene.HOVER_EVERY + 1)
		assert_eq(scene._last_targeted_id, t[1], "hovered with the trigger untouched")
		assert_eq(scene._last_targeted_vol, t[0])
	assert_eq(scene._any_grab_id(), -1)
	assert_eq(scene._sel_node, -1)
	await _free(scene)


func test_hover_on_codescape_is_not_credited_to_a_visionclaw_node_with_the_same_id() -> void:
	var scene: Node3D = await _make_scene()
	# Ids are per connection: 1 and 2 are knowledge nodes on VisionClaw too.
	_seed(scene._cs_conn.client, [[1, 0, Vector3(-1, -1, 0)], [2, 0, Vector3(1, 1, 0)]])
	for i: int in 40:
		scene._cs_conn._open = false
		scene._cs_conn._connected = true
		_step(scene)
	for t: Array in [[&"codescape", scene._cs_conn], [&"knowledge", scene._vc_conn]]:
		_aim_at(scene, scene._content_xf(t[0]) * t[1].client.node_position(1))
		for i: int in scene.HOVER_EVERY + 1:
			scene._cs_conn._open = false
			scene._cs_conn._connected = true
			_step(scene)
		assert_eq(scene._last_targeted_id, 1)
		assert_eq(scene._last_targeted_vol, t[0], "the box the wand points into")
		assert_eq(scene._hover_hl_conn, t[1].conn_id, "and the highlight is on its connection")
	await _free(scene)


func test_a_hand_that_owns_something_does_not_hover() -> void:
	var scene: Node3D = await _make_scene()
	_aim_at(scene, _world(scene, &"ontology", ONT))
	scene._last_targeted_id = -1
	scene._press[1].step(1.0, true, 0.7, 0.4)
	scene._set_claim(1, "hud")
	for i: int in scene.HOVER_EVERY:
		scene._update_hover()
	assert_eq(scene._last_targeted_id, -1)
	await _free(scene)


func test_teleport_goes_to_the_box_that_draws_the_node() -> void:
	var scene: Node3D = await _make_scene()
	scene._reduced_motion = false
	scene._teleport_to_node(ONT)
	var cam: Node3D = scene._find_xr_camera()
	var origin: Node3D = scene._find_xr_origin()
	var end: Vector3 = cam.global_position + (scene._teleport_to.origin - origin.transform.origin)
	assert_almost_eq(end.distance_to(_world(scene, &"ontology", ONT)), scene.TELEPORT_FRONT_M, 0.01)
	await _free(scene)


func test_reduce_motion_teleports_by_a_cut_in_the_dark() -> void:
	var scene: Node3D = await _make_scene()
	scene._reduced_motion = true
	var origin: Node3D = scene._find_xr_origin()
	var start: Vector3 = origin.position
	scene._teleport_to_node(ONT)
	var moved_at: Array[float] = []
	for i: int in 60:
		var was: Vector3 = origin.position
		scene._tick_portals(0.02)
		scene._update_teleport(0.02)
		if origin.position != was:
			moved_at.append((scene._portals.fade_quad.material_override as StandardMaterial3D).albedo_color.a)
	assert_eq(moved_at, [1.0] as Array[float], "one move, while the view is fully dark")
	assert_ne(origin.position, start)
	assert_almost_eq(scene._find_xr_camera().global_position.distance_to(_world(scene, &"ontology", ONT)), scene.TELEPORT_FRONT_M, 0.01)
	assert_false(scene._portals.fade_quad.visible, "and the view comes back")
	await _free(scene)


func test_two_hands_do_not_turn_a_room_that_is_entered_or_changing() -> void:
	var scene: Node3D = await _make_scene()
	var left := XRControllerTracker.new()
	left.name = &"left_hand"
	XRServer.add_tracker(left)
	var place := func(l: Vector3, r: Vector3) -> void:
		left.set_pose(&"aim", Transform3D(Basis.IDENTITY, l), Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
		_tracker.set_pose(&"aim", Transform3D(Basis.IDENTITY, r), Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	# Runs the gesture alone, hands closed then moved apart and tilted.
	var gesture := func() -> bool:
		var was: Transform3D = scene._arrangement.global_transform
		place.call(Vector3(-0.2, 1.2, 0.0), Vector3(0.2, 1.2, 0.0))
		for t: XRControllerTracker in [left, _tracker]:
			t.set_input(&"grip", 1.0)
		scene._update_two_hand_manip(0.02)
		place.call(Vector3(-0.4, 1.0, 0.0), Vector3(0.4, 1.4, 0.0))
		scene._update_two_hand_manip(0.02)
		var changed: bool = not scene._arrangement.global_transform.is_equal_approx(was)
		for t: XRControllerTracker in [left, _tracker]:
			t.set_input(&"grip", 0.0)
		scene._update_two_hand_manip(0.02)
		return changed
	assert_true(scene._portals.enter(&"ontology", Vector3(0.0, 1.6, 0.0)))
	assert_true(scene._portals.is_transitioning())
	assert_false(gesture.call(), "while the room is changing")
	for i: int in 60:
		scene._tick_portals(0.02)
	assert_true(scene._portals.is_entered())
	assert_false(gesture.call(), "while entered")
	scene._portals.force_leave()
	for i: int in 60:
		scene._tick_portals(0.02)
	assert_true(gesture.call(), "back in the ring it works again")
	XRServer.remove_tracker(left)
	await _free(scene)


# Not an assertion on speed (the machine is shared): it prints the cost for the record.
func test_hover_cost_at_thirteen_thousand_nodes() -> void:
	var scene: Node3D = await _make_scene()
	var nodes: Array = []
	for i: int in 13000:
		nodes.append([i + 1, 0x40000000 if i % 2 == 0 else 0x04000000, Vector3(sin(i * 1.3), cos(i * 2.1), sin(i * 0.7)) * 50.0])
	_seed(scene._vc_conn.client, nodes)
	_step(scene, 40)
	_aim_at(scene, scene._volumes[&"ontology"].global_position)
	_step(scene, 2)
	var t0 := Time.get_ticks_usec()
	for i: int in 100:
		scene._targeted_now = false
		scene._hover_tick = -1   # every call evaluates
		scene._update_hover()
	var us: float = (Time.get_ticks_usec() - t0) / 100.0
	print("HOVER_COST %.0f us per evaluation over %d candidates" % [us, scene._grab_eval_ids.size()])
	assert_gt(scene._grab_eval_ids.size(), 12000)
	await _free(scene)
