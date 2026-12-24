extends "res://tests/unit/xr_rig.gd"

# What the wand shows as hovered, what its press selects, what the node menu opens on and what
# a drag takes are one and the same node, at any distance and however crowded the graph is
# (ADR-2263).

const EYE := Vector3(0.0, 1.4, 0.0)


# A crowd: sixty more nodes in each of two volumes.
func _crowd(scene: Node3D) -> void:
	var b := PackedByteArray([3])
	for i: int in 120:
		var rec := PackedByteArray()
		rec.resize(52)
		rec.encode_u32(0, (0x40000000 if i % 2 == 0 else 0x04000000) | (100 + i))
		var p := Vector3(sin(i * 1.3), cos(i * 2.1), sin(i * 0.7 + 1.0)) * 4.0
		for k: int in 3:
			rec.encode_float(4 + 4 * k, p[k])
		b.append_array(rec)
	scene._vc_conn.client.ingest(b)
	for vid: StringName in scene._sources:
		scene._sources[vid].invalidate()
	_step(scene, 40)


func _place(scene: Node3D, id: int) -> Vector3:
	return scene._content_xf(&"knowledge" if id % 2 == 0 else &"ontology") * scene._vc_conn.node_position(id)


# [hovered, picked (by a press or for the node menu), selected, dragged] for one press of the right hand from `from` at `at`; -1 for none.
func _press(scene: Node3D, from: Vector3, at: Vector3) -> Array:
	scene._last_targeted_id = -1
	scene._sel_node = -1
	scene._dc_last_id[RIGHT] = -1
	_trigger(RIGHT, 0.0)
	_aim(scene, RIGHT, from, at)
	_step(scene, scene.HOVER_EVERY + 1)
	var w: Node3D = scene.right_controller
	var out: Array = [scene._last_targeted_id,
			int(scene._pick_volume_node(w.global_position, -w.global_transform.basis.z).get("node_id", -1))]
	_trigger(RIGHT, 0.9)
	_step(scene, 1)
	out.append(scene._sel_node)
	out.append(scene._grab_id[RIGHT])
	_trigger(RIGHT, 0.0)
	_step(scene, 1)
	return out


func test_hover_select_and_drag_agree_in_a_crowd() -> void:
	var scene: Node3D = await _make_scene()
	_seed(scene)
	_crowd(scene)
	scene.hud.visible = false
	scene.hud.global_position = Vector3(0.0, -50.0, 0.0)  # out of the way of the rays
	_trigger(LEFT, 0.0)
	var hits: int = 0
	var apart: Array = []
	for i: int in 150:
		# Past one node, closely, at another: both are within reach of the ray.
		var near: Vector3 = _place(scene, 100 + i % 120)
		var target: Vector3 = _place(scene, 100 + (i * 7 + 2) % 120)
		if near.distance_to(target) < 0.2:
			continue
		var away: Vector3 = (near - target).normalized()
		var side: Vector3 = away.cross(Vector3.UP).normalized() * 0.03 * sin(i * 5.3)
		var got: Array = _press(scene, near + away * (0.5 + 0.03 * (i % 90)) + side, target)
		if got[1] != -1:
			hits += 1
		if got.count(got[0]) != 4:
			apart.append(got)
	assert_gt(hits, 60, "precondition: enough of the rays hit something")
	assert_eq(apart, [], "[hovered, picked, selected, dragged]")
	await _free(scene)


func test_a_far_node_is_hovered_and_dragged_as_easily_as_it_is_selected() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	scene.hud.global_position = Vector3(0.0, -50.0, 0.0)
	var from: Vector3 = at[5] + (EYE - at[5]).normalized() * 3.0
	var side: Vector3 = (at[5] - from).cross(Vector3.UP).normalized() * 0.07  # 1.3 degrees
	assert_eq(_press(scene, from, at[5] + side), [5, 5, 5, 5])
	assert_eq(_press(scene, from, at[5] + side * 1.3), [-1, -1, -1, -1], "1.7 degrees is a miss for all")
	await _free(scene)


func test_the_node_menu_opens_on_the_hovered_node() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	scene.hud.global_position = Vector3(0.0, -50.0, 0.0)
	var from: Vector3 = at[5] + (EYE - at[5]).normalized() * 0.5
	# Beside the node, outside the cone but inside its tube.
	_aim(scene, RIGHT, from, at[5] + (at[5] - from).cross(Vector3.UP).normalized() * (scene._node_radius(&"knowledge") + 0.01))
	_step(scene, scene.HOVER_EVERY + 1)
	assert_eq(scene._last_targeted_id, 5)
	scene._open_radial_on_target(scene.right_controller)
	assert_eq(scene._radial_node_id, 5)
	await _free(scene)


# Selecting a node the other hand holds while the drag took its neighbour would be two answers.
func test_a_node_in_the_other_hand_is_passed_over() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	scene.hud.global_position = Vector3(0.0, -50.0, 0.0)
	assert_eq(int(scene._pick_volume_node(EYE, at[5] - EYE)["node_id"]), 5)
	scene._grab_id[LEFT] = 5
	assert_eq(scene._pick_volume_node(EYE, at[5] - EYE), {})
	scene._grab_id[LEFT] = -1
	await _free(scene)


func test_inside_a_room_its_own_nodes_come_first() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	scene.hud.global_position = Vector3(0.0, -50.0, 0.0)
	# From beyond the one node along the line to the other, so both are straight ahead.
	for pair: Array in [[5, 7, &"ontology"], [7, 5, &"knowledge"]]:
		var dir: Vector3 = (at[pair[1]] - at[pair[0]]).normalized()
		var from: Vector3 = at[pair[0]] - dir * 0.5
		assert_eq(int(scene._pick_volume_node(from, dir)["node_id"]), pair[0], "in the ring, the nearer")
		scene._portals._entered = pair[2]
		var hit: Dictionary = scene._pick_volume_node(from, dir)
		assert_eq([int(hit["node_id"]), hit["volume"]], [pair[1], pair[2]])
		scene._portals._entered = &""
	await _free(scene)
