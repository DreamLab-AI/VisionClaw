extends "res://addons/gut/test.gd"
const GraphScene := preload("res://scripts/graph_scene.gd")

# The real GraphScene frame loop driven by scripted XR controller trackers (no XR
# runtime, no backend). Shared by the press and hand-safety tests.

const LEFT := 0
const RIGHT := 1
const NAMES := [&"left_hand", &"right_hand"]

var _trackers: Array = []


func before_each() -> void:
	_trackers = []
	for n: StringName in NAMES:
		var t := XRControllerTracker.new()
		t.name = n
		XRServer.add_tracker(t)
		_trackers.append(t)


func after_each() -> void:
	for t: XRControllerTracker in _trackers:
		XRServer.remove_tracker(t)


func _make_scene() -> Node3D:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)  # the tests step it
	# It has dialled the default server. A refusal that came late, on a loaded machine, would
	# take the graph offline in the middle of a test, and with it the room one is in.
	for conn: Node in scene._conns.values():
		conn.close()
	return scene


func _free(scene: Node3D) -> void:
	scene.queue_free()
	await get_tree().process_frame


# Points `hand`'s wand from `from` at `at` (both in the XR origin's space, here world).
func _aim(scene: Node3D, hand: int, from: Vector3, at: Vector3) -> void:
	var up := Vector3.UP if absf((at - from).normalized().y) < 0.99 else Vector3.RIGHT
	var world := Transform3D(Basis.looking_at(at - from, up), from)
	var origin: Transform3D = (scene.get_node("XROrigin3D") as Node3D).global_transform
	(_trackers[hand] as XRControllerTracker).set_pose(&"aim", origin.affine_inverse() * world,
		Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)


func _lose(hand: int) -> void:
	(_trackers[hand] as XRControllerTracker).invalidate_pose(&"aim")


func _trigger(hand: int, v: float) -> void:
	(_trackers[hand] as XRControllerTracker).set_input(&"trigger", v)


func _grip(hand: int, v: float) -> void:
	(_trackers[hand] as XRControllerTracker).set_input(&"grip", v)


func _step(scene: Node3D, n: int = 1) -> void:
	for i: int in n:
		scene._vc_conn._open = false
		scene._vc_conn._connected = true
		scene._physics_process(0.016)


# --- the HUD, by button -----------------------------------------------------------

# World point of the centre of a HUD control.
func _hud_point(scene: Node3D, c: Control) -> Vector3:
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var vp: SubViewport = scene.hud.get_node("HudViewport")
	var uv: Vector2 = c.get_global_rect().get_center() / Vector2(vp.size)
	return panel.global_transform * Vector3((uv.x - 0.5) * GraphScene.HUD_QUAD_W, (0.5 - uv.y) * GraphScene.HUD_QUAD_H, 0.0)


func _hud_normal(scene: Node3D) -> Vector3:
	return (scene.hud.get_node("HudPanel") as Node3D).global_transform.basis.z.normalized()


func _aim_hud(scene: Node3D, hand: int, c: Control) -> void:
	var p := _hud_point(scene, c)
	_aim(scene, hand, p + _hud_normal(scene) * 0.8, p)


# From the same place, away from the panel and everything else.
func _aim_off(scene: Node3D, hand: int) -> void:
	_aim(scene, hand, Vector3(0.0, 1.4, 0.0), Vector3(0.0, 9.0, 0.5))


# The case panel open, with its Approve button and a count of its presses.
func _open_case(scene: Node3D) -> Array:
	scene.hud.show_case("case-1", "approve me")
	await get_tree().process_frame
	await get_tree().process_frame
	var b: Button = scene.hud.get_node("HudViewport/HudControl/InterventionPanel/IVBox/Buttons/ApproveButton")
	var presses := []
	b.pressed.connect(func() -> void: presses.append(1))
	return [b, presses]


# A knowledge node (id 5) and an ontology node (id 7), drawn; returns their world points.
func _seed(scene: Node3D) -> Dictionary:
	var client: RefCounted = scene._vc_conn.client
	var b := PackedByteArray([3])
	for sp: Array in [[0x40000000 | 5, Vector3(3.0, 2.0, -1.5)], [0x40000000 | 6, Vector3(-3.0, 2.0, 1.5)],
			[0x04000000 | 7, Vector3(-2.0, 1.0, 4.0)], [0x04000000 | 8, Vector3(2.0, 1.0, -4.0)]]:
		var rec := PackedByteArray()
		rec.resize(52)
		rec.encode_u32(0, int(sp[0]))
		for k: int in 3:
			rec.encode_float(4 + 4 * k, (sp[1] as Vector3)[k])
		b.append_array(rec)
	client.ingest(b)
	for vid: StringName in scene._sources:
		scene._sources[vid].invalidate()
	(scene.get_node("FlatFallbackCamera") as Camera3D).current = true
	_step(scene, 40)
	return {
		5: scene._content_xf(&"knowledge") * scene._vc_conn.node_position(5),
		7: scene._content_xf(&"ontology") * scene._vc_conn.node_position(7),
	}


func _aim_node(scene: Node3D, hand: int, at: Vector3) -> void:
	_aim(scene, hand, Vector3(0.0, 1.4, 0.0), at)
