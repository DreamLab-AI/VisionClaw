extends "res://addons/gut/test.gd"

# Scene-load smoke tests for the Godot 4 XR client (PRD-QE-002 S4.2).
#
# Each test loads one of the four canonical scenes and verifies it
# instantiates without errors and contains the expected child structure.
# These run headless under CI via GUT 9.3's `addons/gut/gut_cmdln.gd`
# (see `xr-client/.gutconfig.json`).

func test_xr_boot_scene_loads():
	var packed: PackedScene = load("res://scenes/XRBoot.tscn")
	assert_not_null(packed, "XRBoot.tscn must be loadable")
	var root: Node3D = packed.instantiate()
	assert_not_null(root, "XRBoot.tscn must instantiate")
	assert_eq(root.name, "XRBoot", "root node name")
	# XRBoot must contain an XROrigin3D (per scene definition).
	assert_not_null(root.get_node_or_null("XROrigin3D"), "XROrigin3D child")
	# XR cameras + controller children under the origin.
	var origin := root.get_node_or_null("XROrigin3D")
	assert_not_null(origin.get_node_or_null("XRCamera3D"), "XRCamera3D child")
	assert_not_null(origin.get_node_or_null("LeftController"), "LeftController child")
	assert_not_null(origin.get_node_or_null("RightController"), "RightController child")
	root.queue_free()

func test_graph_scene_loads():
	var packed: PackedScene = load("res://scenes/GraphScene.tscn")
	assert_not_null(packed, "GraphScene.tscn must be loadable")
	var root: Node3D = packed.instantiate()
	assert_not_null(root, "GraphScene.tscn must instantiate")
	assert_eq(root.name, "GraphScene", "root node name")
	# Graph scene also hosts an XR origin + camera (player rig).
	assert_not_null(root.get_node_or_null("XROrigin3D"), "XROrigin3D child")
	root.queue_free()

func test_hud_scene_loads():
	var packed: PackedScene = load("res://scenes/HUD.tscn")
	assert_not_null(packed, "HUD.tscn must be loadable")
	var root: Node3D = packed.instantiate()
	assert_not_null(root, "HUD.tscn must instantiate")
	assert_eq(root.name, "HUD", "root node name")
	# HUD hosts a SubViewport so the panel can render UI offscreen.
	assert_not_null(root.get_node_or_null("HudViewport"), "HudViewport child")
	root.queue_free()

func test_avatar_scene_loads():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	assert_not_null(packed, "Avatar.tscn must be loadable")
	var root: Node3D = packed.instantiate()
	assert_not_null(root, "Avatar.tscn must instantiate")
	assert_eq(root.name, "Avatar", "root node name")
	# Avatar geometry: head + (hidden) hand mesh instances.
	assert_not_null(root.get_node_or_null("Head"), "Head child")
	assert_not_null(root.get_node_or_null("LeftHand"), "LeftHand child")
	assert_not_null(root.get_node_or_null("RightHand"), "RightHand child")
	# M1 (PRD-023 WP-9): the peer avatar carries a DID badge below the nameplate.
	assert_not_null(root.get_node_or_null("Head/DidBadge"), "DidBadge child")
	root.queue_free()

func test_agent_avatar_scene_loads():
	var packed: PackedScene = load("res://scenes/AgentAvatar.tscn")
	assert_not_null(packed, "AgentAvatar.tscn must be loadable")
	var root: Node3D = packed.instantiate()
	assert_not_null(root, "AgentAvatar.tscn must instantiate")
	assert_eq(root.name, "AgentAvatar", "root node name")
	# M3 geometric embodiment: core + billboard + gaze cone + DID badge.
	assert_not_null(root.get_node_or_null("Core"), "Core child")
	assert_not_null(root.get_node_or_null("CoreBillboard"), "CoreBillboard child")
	assert_not_null(root.get_node_or_null("GazeCone"), "GazeCone child")
	assert_not_null(root.get_node_or_null("Badge"), "Badge child")
	root.queue_free()

func test_all_scenes_have_attached_scripts():
	# Every top-level scene must wire a script -- the gdext extension is
	# loaded but the GDScript glue lives in `xr-client/scripts/`.
	var scene_paths := [
		"res://scenes/XRBoot.tscn",
		"res://scenes/GraphScene.tscn",
		"res://scenes/HUD.tscn",
		"res://scenes/Avatar.tscn",
	]
	for path in scene_paths:
		var packed = load(path)
		assert_not_null(packed, "scene %s must load" % path)
		var root = packed.instantiate()
		var script = root.get_script()
		assert_not_null(script, "scene %s must attach a script" % path)
		root.queue_free()

func test_scene_uids_are_unique():
	# Each scene declares a `uid://` tag in its tscn header; collisions cause
	# Godot import failures. We verify by loading each scene and checking
	# resource_path differs.
	var paths := [
		"res://scenes/XRBoot.tscn",
		"res://scenes/GraphScene.tscn",
		"res://scenes/HUD.tscn",
		"res://scenes/Avatar.tscn",
	]
	var seen := {}
	for p in paths:
		var pkg = load(p)
		assert_not_null(pkg, "scene %s must load" % p)
		var rp = pkg.resource_path
		assert_false(seen.has(rp), "duplicate resource_path %s" % rp)
		seen[rp] = true


# ---------------------------------------------------------------------------
# Avatar unit tests
# ---------------------------------------------------------------------------

func test_avatar_set_display_name():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame

	avatar.set_display_name("TestUser")
	var nameplate: Label3D = avatar.get_node_or_null("Head/Nameplate")
	assert_not_null(nameplate, "Nameplate node must exist")
	assert_eq(nameplate.text, "TestUser", "display name must update nameplate text")

	avatar.queue_free()
	await get_tree().process_frame


func test_avatar_apply_pose_updates_head_transform():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame

	var target_pos := Vector3(1.0, 2.0, 3.0)
	var target_rot := Quaternion(Vector3.UP, deg_to_rad(90.0))
	avatar.apply_pose(target_pos, target_rot, false, false)

	# Interpolation weight is INTERPOLATION_SPEED * delta, so convergence is a
	# function of elapsed time, not frame count: 120 frames is ~2 s at 60 fps but a
	# small fraction of a second in an uncapped GL window (CI's Xvfb run), where the
	# head reached only ~48 % of the way. Wait real time instead (1 s at speed 12
	# leaves a residual of ~e^-12).
	await wait_seconds(1.0)

	var head: MeshInstance3D = avatar.get_node("Head")
	assert_almost_eq(head.transform.origin, target_pos, Vector3(0.05, 0.05, 0.05), "head position must converge to target")

	avatar.queue_free()
	await get_tree().process_frame


# At high frame rates (tiny delta, many frames) repeated Basis.slerp drifted off
# orthonormal and Godot logged "Basis ... must be normalized in order to be casted
# to a Quaternion" every frame (seen in the uncapped GL GUT run, 2026-10-07).
func test_avatar_rotation_stays_normalised_at_high_frame_rate():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame
	avatar.set_process(false)  # drive _process by hand with an uncapped-rate delta
	avatar.apply_pose(Vector3(1, 2, 3), Quaternion(Vector3.UP, deg_to_rad(90.0)), true, true)
	for i in range(3000):
		avatar._process(0.0005)
	for part in ["Head", "LeftHand", "RightHand"]:
		var b: Basis = (avatar.get_node(part) as Node3D).transform.basis
		assert_true(b.is_equal_approx(b.orthonormalized()), "%s basis stays orthonormal" % part)
	var head_q: Quaternion = (avatar.get_node("Head") as Node3D).transform.basis.get_rotation_quaternion()
	assert_almost_eq(head_q.angle_to(Quaternion(Vector3.UP, deg_to_rad(90.0))), 0.0, 0.01, "head converges to the target rotation")
	avatar.queue_free()
	await get_tree().process_frame


func test_avatar_apply_pose_shows_hands_when_tracked():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame

	avatar.apply_pose(Vector3.ZERO, Quaternion.IDENTITY, true, true)
	await get_tree().process_frame

	var left: MeshInstance3D = avatar.get_node("LeftHand")
	var right: MeshInstance3D = avatar.get_node("RightHand")
	assert_true(left.visible, "left hand visible when has_left=true")
	assert_true(right.visible, "right hand visible when has_right=true")

	avatar.apply_pose(Vector3.ZERO, Quaternion.IDENTITY, false, false)
	await get_tree().process_frame

	assert_false(left.visible, "left hand hidden when has_left=false")
	assert_false(right.visible, "right hand hidden when has_right=false")

	avatar.queue_free()
	await get_tree().process_frame


func test_avatar_lod_level_high():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame

	avatar.apply_pose(Vector3.ZERO, Quaternion.IDENTITY, true, true)
	avatar.set_lod_level(0)
	await get_tree().process_frame

	assert_true(avatar.visible, "avatar visible at LOD High")
	var nameplate: Label3D = avatar.get_node("Head/Nameplate")
	assert_true(nameplate.visible, "nameplate visible at LOD High")
	assert_true(avatar.get_node("LeftHand").visible, "left hand visible at LOD High")

	avatar.queue_free()
	await get_tree().process_frame


func test_avatar_lod_level_medium_hides_nameplate():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame

	avatar.apply_pose(Vector3.ZERO, Quaternion.IDENTITY, true, true)
	avatar.set_lod_level(1)
	await get_tree().process_frame

	assert_true(avatar.visible, "avatar visible at LOD Medium")
	var nameplate: Label3D = avatar.get_node("Head/Nameplate")
	assert_false(nameplate.visible, "nameplate hidden at LOD Medium")
	assert_true(avatar.get_node("LeftHand").visible, "hands still visible at LOD Medium")

	avatar.queue_free()
	await get_tree().process_frame


func test_avatar_lod_level_low_hides_hands():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame

	avatar.apply_pose(Vector3.ZERO, Quaternion.IDENTITY, true, true)
	avatar.set_lod_level(2)
	await get_tree().process_frame

	assert_true(avatar.visible, "avatar visible at LOD Low")
	assert_false(avatar.get_node("Head/Nameplate").visible, "nameplate hidden at LOD Low")
	assert_false(avatar.get_node("LeftHand").visible, "left hand hidden at LOD Low")
	assert_false(avatar.get_node("RightHand").visible, "right hand hidden at LOD Low")

	avatar.queue_free()
	await get_tree().process_frame


func test_avatar_lod_level_culled_hides_avatar():
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame

	avatar.set_lod_level(3)
	await get_tree().process_frame

	assert_false(avatar.visible, "avatar hidden at LOD Culled")

	avatar.queue_free()
	await get_tree().process_frame


# ---------------------------------------------------------------------------
# HUD unit tests
# ---------------------------------------------------------------------------

func test_hud_set_avatar_count():
	var packed: PackedScene = load("res://scenes/HUD.tscn")
	var hud: Node3D = packed.instantiate()
	add_child(hud)
	await get_tree().process_frame

	hud.set_avatar_count(5)
	assert_eq(hud._avatar_count, 5, "avatar count stored")

	# Let _process run to update the label.
	await get_tree().process_frame

	var debug_stats: Label = hud.get_node("HudViewport/HudControl/Root/Tabs/SessionPage/DebugStats")
	assert_true(debug_stats.text.contains("Avatars: 5"), "debug stats must show avatar count")

	hud.queue_free()
	await get_tree().process_frame


func test_hud_set_mtp_ms():
	var packed: PackedScene = load("res://scenes/HUD.tscn")
	var hud: Node3D = packed.instantiate()
	add_child(hud)
	await get_tree().process_frame

	hud.set_mtp_ms(12.5)
	assert_almost_eq(hud._mtp_ms, 12.5, 0.01, "mtp_ms stored")

	await get_tree().process_frame

	var debug_stats: Label = hud.get_node("HudViewport/HudControl/Root/Tabs/SessionPage/DebugStats")
	assert_true(debug_stats.text.contains("MTP: 12.5ms"), "debug stats must show MTP value")

	hud.queue_free()
	await get_tree().process_frame


func test_hud_connection_status():
	var packed: PackedScene = load("res://scenes/HUD.tscn")
	var hud: Node3D = packed.instantiate()
	add_child(hud)
	await get_tree().process_frame

	hud._on_connection_status(true)
	await get_tree().process_frame

	var debug_stats: Label = hud.get_node("HudViewport/HudControl/Root/Tabs/SessionPage/DebugStats")
	assert_true(debug_stats.text.contains("Net: OK"), "connected status shows OK")

	hud._on_connection_status(false)
	await get_tree().process_frame

	assert_true(debug_stats.text.contains("Net: OFF"), "disconnected status shows OFF")

	hud.queue_free()
	await get_tree().process_frame


# The scene dials a server that is not there, and the refusal, which comes when the other thread
# gets to it, takes every avatar away. Held still, the scene never hears it.
func _hold(scene: Node3D) -> void:
	scene.set_physics_process(false)


# ---------------------------------------------------------------------------
# GraphScene avatar lifecycle tests
# ---------------------------------------------------------------------------

func test_graph_scene_avatar_join_adds_child():
	var packed: PackedScene = load("res://scenes/GraphScene.tscn")
	var scene: Node3D = packed.instantiate()
	add_child(scene)
	_hold(scene)
	await get_tree().process_frame

	var spawner: Node3D = scene.get_node("PeersRoot/AvatarSpawner")
	var before_count: int = spawner.get_child_count()

	scene._on_avatar_joined("did:nostr:abc123", "Alice", "avatar_001")
	await get_tree().process_frame

	assert_eq(spawner.get_child_count(), before_count + 1, "avatar join adds child to spawner")
	assert_true(scene._avatars.has("avatar_001"), "avatar tracked in dictionary")

	scene.queue_free()
	await get_tree().process_frame


func test_graph_scene_avatar_leave_removes_child():
	var packed: PackedScene = load("res://scenes/GraphScene.tscn")
	var scene: Node3D = packed.instantiate()
	add_child(scene)
	_hold(scene)
	await get_tree().process_frame

	scene._on_avatar_joined("did:nostr:abc123", "Bob", "avatar_002")
	await get_tree().process_frame

	var spawner: Node3D = scene.get_node("PeersRoot/AvatarSpawner")
	var count_after_join: int = spawner.get_child_count()

	scene._on_avatar_left("avatar_002")
	await get_tree().process_frame
	# queue_free is deferred, so wait another frame.
	await get_tree().process_frame

	assert_eq(spawner.get_child_count(), count_after_join - 1, "avatar leave removes child from spawner")
	assert_false(scene._avatars.has("avatar_002"), "avatar removed from dictionary")

	scene.queue_free()
	await get_tree().process_frame


func _scene_with_peer() -> Node3D:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child(scene)
	_hold(scene)
	await get_tree().process_frame
	# As in a headset; headless, the flat camera is the current one.
	(scene.get_node("XROrigin3D/XRCamera3D") as Camera3D).current = true
	scene._on_avatar_joined("did:nostr:abc123", "Alice", "avatar_001")
	return scene


# Stands in for the presence client, to see what the scene offers it.
class PoseSink extends RefCounted:
	var calls: Array = []

	func poll() -> void:
		pass

	func send_pose(head_pos: Vector3, head_rot: Quaternion, left_pos: Vector3, left_rot: Quaternion,
			right_pos: Vector3, right_rot: Quaternion, has_left: bool, has_right: bool) -> bool:
		calls.append([head_pos, head_rot, left_pos, left_rot, right_pos, right_rot, has_left, has_right])
		return true


# What one headset sends, another draws at the same place in the room, wherever the sender has
# walked or been teleported to and however the graph is arranged in either.
func test_the_scene_sends_its_head_where_another_draws_it():
	var scene: Node3D = await _scene_with_peer()
	var sink := PoseSink.new()
	scene._presence_client = sink
	scene.graph_root.scale = Vector3.ONE * 0.03
	var origin: XROrigin3D = scene.get_node("XROrigin3D")
	origin.global_transform = Transform3D(Basis(Vector3.UP, PI / 2.0), Vector3(3, 0, -4))
	var cam: Node3D = scene._find_xr_camera()
	cam.position = Vector3(0.1, 1.7, 0.2)
	scene._send_own_pose()
	assert_eq(sink.calls.size(), 1)
	var sent: Array = sink.calls[0]
	assert_almost_eq(sent[0], cam.global_position, Vector3.ONE * 0.001, "locomotion is included")
	assert_false(sent[6], "an untracked controller is no hand")
	scene._on_avatar_pose_updated("avatar_001", sent[0], sent[1], sent[6], sent[7], sent[2], sent[3], sent[4], sent[5])
	var head: Node3D = scene._avatars["avatar_001"].get_node("Head")
	assert_almost_eq(head.global_position, cam.global_position, Vector3.ONE * 0.001, "the same place")
	assert_almost_eq(head.global_transform.basis.z, cam.global_transform.basis.z, Vector3.ONE * 0.001, "facing the same way")
	scene._physics_process(0.011)
	assert_eq(sink.calls.size(), 2, "offered on every physics tick")
	scene.queue_free()
	await get_tree().process_frame


func test_a_peer_keeps_their_size_and_place_whatever_the_graph_does():
	var scene: Node3D = await _scene_with_peer()
	scene.graph_root.transform = Transform3D(Basis().scaled(Vector3.ONE * 0.03), Vector3(0, 1.3, -1.6))
	scene._on_avatar_pose_updated("avatar_001", Vector3(2, 1.6, -1), Quaternion.IDENTITY,
			false, false, Vector3.ZERO, Quaternion.IDENTITY, Vector3.ZERO, Quaternion.IDENTITY)
	var head: Node3D = scene._avatars["avatar_001"].get_node("Head")
	assert_almost_eq(head.global_transform.basis.get_scale(), Vector3.ONE, Vector3.ONE * 0.001, "life size")
	assert_almost_eq(head.global_position, Vector3(2, 1.6, -1), Vector3.ONE * 0.001, "where they said, at once")
	scene.queue_free()
	await get_tree().process_frame


# The LOD pass measures the head. The avatar node itself stays at the room's origin.
func test_detail_follows_the_head_and_a_very_close_one_fades():
	var scene: Node3D = await _scene_with_peer()
	var av: Node3D = scene._avatars["avatar_001"]
	var cam: Vector3 = scene._find_xr_camera().global_position
	var at := func(offset: Vector3) -> void:
		scene._on_avatar_pose_updated("avatar_001", cam + offset, Quaternion.IDENTITY,
				false, false, Vector3.ZERO, Quaternion.IDENTITY, Vector3.ZERO, Quaternion.IDENTITY)
		av._ease(1.0)
		# The pass runs on every second call.
		scene._update_lod()
		scene._update_lod()
	scene._update_lod()
	scene._update_lod()
	assert_false(av.visible, "nobody is drawn before they have said where they are")
	at.call(Vector3(0, 0, -2))
	assert_true(av.visible)
	assert_eq(av._lod_level, 0, "near")
	assert_eq(av._solidity, 1.0, "solid at 2 m")
	assert_false(av.get_node("NearRing").visible)
	at.call(Vector3(0, 0, -20))
	assert_eq(av._lod_level, 2, "far")
	at.call(Vector3(0, 0, -100))
	assert_false(av.visible, "culled")
	at.call(Vector3(0, 0, -0.7))
	assert_true(av.visible)
	assert_between(av._solidity, 0.1, 0.9, "fading")
	at.call(Vector3(0, 0, -0.3))
	assert_eq(av._solidity, 0.0, "gone")
	assert_eq(av.get_node("Head").material_override.albedo_color.a, 0.0)
	assert_false(av.get_node("Head/Nameplate").visible, "no name across the view")
	var ring: Node3D = av.get_node("NearRing")
	assert_true(ring.visible, "a ring marks where they stand")
	assert_almost_eq(ring.global_position, Vector3(cam.x, 0.02, cam.z - 0.3), Vector3.ONE * 0.001, "on the floor")
	scene.queue_free()
	await get_tree().process_frame


func test_avatars_fade_one_at_a_time():
	var scene: Node3D = await _scene_with_peer()
	scene._on_avatar_joined("did:nostr:def456", "Bob", "avatar_002")
	scene._avatars["avatar_001"].set_viewer_distance(0.1)
	assert_eq(scene._avatars["avatar_002"].get_node("Head").material_override.albedo_color.a, 1.0)
	scene.queue_free()
	await get_tree().process_frame


func test_joining_twice_leaves_one_avatar():
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child(scene)
	_hold(scene)
	await get_tree().process_frame
	scene._on_avatar_joined("did:nostr:abc123", "Alice", "avatar_001")
	scene._on_avatar_joined("did:nostr:abc123", "Alice B", "avatar_001")
	await get_tree().process_frame
	await get_tree().process_frame
	assert_eq(scene.avatar_spawner.get_child_count(), 1, "one body for one person")
	assert_eq(scene._avatars["avatar_001"].get_node("Head/Nameplate").text, "Alice B", "the newer name")
	scene.queue_free()
	await get_tree().process_frame


func test_a_lost_connection_or_a_new_session_leaves_no_avatars():
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child(scene)
	_hold(scene)
	await get_tree().process_frame
	watch_signals(scene)
	for end: Callable in [
		func() -> void: scene._presence_client.emit_signal("connection_changed", false),
		func() -> void: scene._presence_client.emit_signal("roster_reset"),
		func() -> void: scene._connect_presence(),
	]:
		scene._on_avatar_joined("did:nostr:abc123", "Alice", "avatar_001")
		scene._on_avatar_joined("did:nostr:def456", "Bob", "avatar_002")
		end.call()
		await get_tree().process_frame
		await get_tree().process_frame
		assert_true(scene._avatars.is_empty(), "nobody is listed")
		assert_eq(scene.avatar_spawner.get_child_count(), 0, "nobody is drawn")
		assert_signal_emitted_with_parameters(scene, "avatar_count_changed", [0])
	scene.queue_free()
	await get_tree().process_frame


func test_a_replaced_session_does_not_go_back_in_and_a_dropped_one_does():
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	scene._on_presence_connection_changed(false)
	assert_gt(scene._presence_reconnect_timer, 0.0, "a dropped connection is tried again")
	scene._reset_reconnect_state()
	scene._on_presence_kicked(4403, "not admitted to this room")
	scene._on_presence_connection_changed(false)
	assert_gt(scene._presence_reconnect_timer, 0.0, "a role may be given later")
	scene._reset_reconnect_state()
	scene._on_presence_kicked(4410, "replaced")
	scene._on_presence_connection_changed(false)
	assert_lt(scene._presence_reconnect_timer, 0.0, "the newer session is left alone")
	scene._reset_reconnect_state()
	assert_false(scene._presence_replaced, "joining again is the user's to ask for")
	scene.free()


func test_a_refusal_is_told_once_and_again_after_a_good_session():
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene._on_presence_kicked(4403, "not admitted to this room")
	assert_string_contains(scene.hud._notice_text, "XR_NOSTR_SECRET", "a headset without a key is told so")
	scene.hud._notice_text = ""
	scene._on_presence_kicked(4403, "not admitted to this room")
	assert_eq(scene.hud._notice_text, "", "each retry does not repeat it")
	scene._on_presence_connection_changed(true)
	scene._nostr_secret_hex = "ab".repeat(32)
	scene._on_presence_kicked(4403, "no longer admitted to this room")
	assert_string_contains(scene.hud._notice_text, "role", "a key without a role is told so")
	scene.queue_free()
	await get_tree().process_frame


func test_graph_scene_avatar_leave_nonexistent_is_safe():
	var packed: PackedScene = load("res://scenes/GraphScene.tscn")
	var scene: Node3D = packed.instantiate()
	add_child(scene)
	_hold(scene)
	await get_tree().process_frame

	# Leaving a nonexistent avatar should not error.
	scene._on_avatar_left("avatar_nonexistent")
	await get_tree().process_frame

	assert_true(true, "no crash on removing nonexistent avatar")

	scene.queue_free()
	await get_tree().process_frame
