extends "res://addons/gut/test.gd"

# Where people who have just joined begin (start_spot.gd and the scene that drives it).

const StartSpot := preload("res://scripts/start_spot.gd")
const HEAD := Vector3(0, 1.6, 0)


class PoseSink extends RefCounted:
	var sent: Array[Vector3] = []

	func poll() -> void:
		pass

	func send_pose(head_pos: Vector3, _a: Quaternion, _b: Vector3, _c: Quaternion, _d: Vector3,
			_e: Quaternion, _f: bool, _g: bool) -> bool:
		sent.append(head_pos)
		return true


func _scene(head: Vector3 = HEAD) -> Node3D:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child_autofree(scene)
	await get_tree().process_frame
	(scene.get_node("XROrigin3D/XRCamera3D") as Camera3D).current = true
	scene.get_node("XROrigin3D/XRCamera3D").position = head
	scene._presence_client = PoseSink.new()
	# Only the ticks a test makes.
	scene.set_physics_process(false)
	return scene


func _head_of(scene: Node3D) -> Vector3:
	return scene.get_node("XROrigin3D/XRCamera3D").global_position


func _hears(scene: Node3D, id: String, head: Vector3) -> void:
	scene._on_avatar_pose_updated(id, head, Quaternion.IDENTITY, false, false,
			Vector3.ZERO, Quaternion.IDENTITY, Vector3.ZERO, Quaternion.IDENTITY)


# `seconds` of physics ticks.
func _run(scene: Node3D, seconds: float) -> void:
	for i: int in ceili(seconds / 0.05):
		scene._physics_process(0.05)


func test_spots_are_clear_of_each_other_and_of_the_boxes() -> void:
	for i: int in StartSpot.SPOTS:
		for j: int in i:
			assert_gt(StartSpot.spot(i).distance_to(StartSpot.spot(j)), StartSpot.CLEAR_M + 0.05, "%d, %d" % [i, j])
		for yaw: float in StartSpot.VolumeArrangement.DEFAULT_YAWS.values():
			var box: Transform3D = StartSpot.VolumeArrangement.ring_transform(yaw)
			var local: Vector3 = box.affine_inverse() * (StartSpot.spot(i) + Vector3(0, 1.3, 0))
			assert_false(AABB(-Vector3.ONE * 0.5, Vector3.ONE).grow(0.2).has_point(local), "outside the boxes")


func test_everybody_faces_the_graph() -> void:
	for i: int in StartSpot.SPOTS:
		var at: Vector3 = StartSpot.spot(i)
		var ahead: Vector3 = Basis(Vector3.UP, StartSpot.facing(at)) * Vector3.FORWARD
		assert_gt(ahead.dot((Vector3(0, 0, -1.0667) - at).normalized()), 0.999)


func test_the_head_and_not_the_rig_lands_on_the_spot() -> void:
	var rig: Transform3D = StartSpot.rig_at(StartSpot.spot(1), Vector3(0.7, 1.6, -0.4), 0.3)
	var head: Vector3 = rig * Vector3(0.7, 1.6, -0.4)
	assert_almost_eq(head, StartSpot.spot(1) + Vector3(0, 1.9, 0), Vector3.ONE * 0.001)


func test_the_first_to_come_stays_where_they_stand() -> void:
	assert_eq(StartSpot.choose(Vector3(0.4, 1.6, 0.2), PackedVector3Array(), 0), -1)
	var scene: Node3D = await _scene()
	scene._on_roster_complete()
	_run(scene, 0.1)
	assert_eq(scene.get_node("XROrigin3D").transform, Transform3D.IDENTITY)
	assert_eq(scene._start.state, StartSpot.State.SETTLED)
	assert_false(scene._presence_client.sent.is_empty(), "and is seen at once")


# Eight headsets let in one straight after the other, none having heard a pose when it is let in.
# Each hears of the earlier ones only once they have settled.
func test_eight_who_join_at_the_same_moment_begin_apart() -> void:
	var scenes: Array[Node3D] = []
	for i: int in 8:
		var scene: Node3D = await _scene(Vector3(0.1 * (i % 3), 1.6, 0.05 * i))
		scenes.append(scene)
		for j: int in i:
			scene._on_avatar_joined("did:nostr:%d" % j, "P", "p%d" % j)
		scene._on_roster_complete()
		for j: int in range(i + 1, 8):
			scene._on_avatar_joined("did:nostr:%d" % j, "P", "p%d" % j)
	for step: int in 120:
		for i: int in 8:
			# One viewport for them all, and a scene's own camera is the current one.
			(scenes[i].get_node("XROrigin3D/XRCamera3D") as Camera3D).current = true
			scenes[i]._physics_process(0.05)
			if scenes[i]._presence_client.sent.is_empty():
				continue
			for j: int in 8:
				if j != i:
					_hears(scenes[j], "p%d" % i, scenes[i]._presence_client.sent[-1])
	for i: int in 8:
		assert_eq(scenes[i]._start.state, StartSpot.State.SETTLED)
		var sent: Array[Vector3] = scenes[i]._presence_client.sent
		assert_almost_eq(sent[0], sent[-1], Vector3.ONE * 0.001, "nobody is seen before they settle")
		for j: int in i:
			assert_gt(_head_of(scenes[i]).distance_to(_head_of(scenes[j])), StartSpot.CLEAR_M, "%d, %d" % [i, j])


# The one before is silent for both, so nobody can tell either where it is.
func test_two_behind_a_silent_member_begin_apart() -> void:
	assert_ne(StartSpot.choose(HEAD, PackedVector3Array(), 1), StartSpot.choose(HEAD, PackedVector3Array(), 2))
	var scene: Node3D = await _scene()
	scene._on_avatar_joined("did:nostr:q", "Quiet", "q")
	scene._on_roster_complete()
	_run(scene, 0.8)
	assert_true(scene._presence_client.sent.is_empty(), "waits, unseen")
	_run(scene, 1.5)
	assert_eq(scene._start.state, StartSpot.State.SETTLED, "but not for ever")
	assert_almost_eq(_head_of(scene), StartSpot.spot(1) + HEAD, Vector3.ONE * 0.01, "and leaves the first spot free")


func test_somebody_who_leaves_is_not_waited_for_and_frees_their_spot() -> void:
	var scene: Node3D = await _scene()
	scene._on_avatar_joined("did:nostr:q", "Quiet", "q")
	scene._on_roster_complete()
	_run(scene, 0.1)
	scene._on_avatar_left("q")
	_run(scene, 0.1)
	assert_eq(scene._start.state, StartSpot.State.SETTLED)
	assert_almost_eq(_head_of(scene), HEAD, Vector3.ONE * 0.001)
	assert_eq(StartSpot.choose(HEAD, PackedVector3Array([StartSpot.spot(1), StartSpot.spot(2)]), 0), -1)


func test_a_rig_the_user_has_moved_is_left_alone() -> void:
	var scene: Node3D = await _scene()
	var origin: Node3D = scene.get_node("XROrigin3D")
	origin.position = Vector3(0.2, 0, 0.1)
	scene._on_avatar_joined("did:nostr:a", "A", "a")
	scene._on_roster_complete()
	_hears(scene, "a", HEAD)
	_run(scene, 2.0)
	assert_eq(origin.position, Vector3(0.2, 0, 0.1))


func test_nothing_held_is_carried_along() -> void:
	var scene: Node3D = await _scene()
	scene._on_avatar_joined("did:nostr:a", "A", "a")
	scene._on_roster_complete()
	_hears(scene, "a", HEAD)
	scene._grab_id[1] = 7
	scene._update_start(0.05)
	assert_eq(scene._start.state, StartSpot.State.SETTLED)
	assert_eq(scene.get_node("XROrigin3D").transform, Transform3D.IDENTITY)
	scene._grab_id[1] = -1


# Once in a room: not again after a lost connection, and never after a teleport or a recentring.
func test_it_happens_once() -> void:
	var scene: Node3D = await _scene()
	var origin: Node3D = scene.get_node("XROrigin3D")
	scene._on_avatar_joined("did:nostr:a", "A", "a")
	scene._on_roster_complete()
	_hears(scene, "a", HEAD)
	_run(scene, 1.0)
	var placed: Transform3D = origin.transform
	assert_ne(placed, Transform3D.IDENTITY)
	scene.get_node("XROrigin3D/XRCamera3D").position = Vector3(0.5, 1.6, 0.5)
	scene._clear_avatars()
	scene._start.interrupted()
	scene._on_avatar_joined("did:nostr:a", "A", "a")
	scene._on_roster_complete()
	_hears(scene, "a", _head_of(scene))
	_run(scene, 1.0)
	assert_eq(origin.transform, placed, "even with somebody in the same place")
	scene._on_hud_join_requested("urn:visionclaw:room:another")
	assert_eq(scene._start.state, StartSpot.State.IDLE, "another room has other people")


func test_the_client_says_when_the_list_is_complete() -> void:
	assert_true(PresenceClientNode.create().has_signal("roster_complete"))
